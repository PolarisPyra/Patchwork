//! Pairing a device: the short code a person types or scans, trading it for a token of the
//! device's own, and telling a token apart from the rest.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use chacha20poly1305::aead::OsRng;
use chacha20poly1305::aead::rand_core::RngCore;
use crate::platform::{Error, Locked};
use patchwork_protocol::Capabilities;
use patchwork_protocol::devices::DeviceAbout;
use sha2::{Digest, Sha256};

use crate::core::persistence::Store;
use super::{Device, PairedDevice, scopes};

/// How long a pairing code lasts: long enough to walk to a phone and type it, short enough that
/// a code seen over a shoulder is soon useless.
pub const CODE_LIFETIME_MS: i64 = 5 * 60_000;

/// What a code is made of: no vowels, so it cannot spell a word, and no 0, 1, O or I, which read
/// alike.
const ALPHABET: &[u8] = b"23456789BCDFGHJKLMNPQRSTVWXZ";

/// How many random bytes a device token holds: 256 bits, which no one guesses.
const TOKEN_BYTES: usize = 32;

/// How many characters of a token are kept to tell devices apart. Six base64 characters give
/// away 36 of its 256 bits.
const HINT_CHARS: usize = 6;

/// How many wrong codes one address may try in `GUESS_WINDOW` before its claims are refused
/// until the window passes. A code is one of 28^6 (about 480 million) for five minutes, so at
/// this rate guessing one is hopeless, while a person who mistypes a few times is not locked out.
const MAX_WRONG_CODES: usize = 10;

/// How many wrong codes every address together may try in `GUESS_WINDOW`, so guessing from many
/// addresses at once stays hopeless while one guesser cannot lock out everyone else.
const MAX_WRONG_CODES_ALL: usize = 100;

/// The window `MAX_WRONG_CODES` counts over.
const GUESS_WINDOW: Duration = Duration::from_secs(60);

/// The scopes a device gets when its code was made without any.
pub const DEFAULT_SCOPES: [&str; 2] = [scopes::READ, scopes::WRITE];

/// Fills `bytes` from the system's random source.
fn random(bytes: &mut [u8]) {
    OsRng.fill_bytes(bytes);
}

/// A new token: random bytes as unpadded base64url, safe in a URL's query.
pub(crate) fn new_token(bytes: usize) -> String {
    let mut raw = vec![0u8; bytes];
    random(&mut raw);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
}

/// A new pairing code, such as `K7M-QX2`.
pub(crate) fn new_code() -> String {
    // Bytes at or above the largest multiple of the alphabet's length are drawn again, so every
    // letter is as likely as the others.
    let limit = 256 - 256 % ALPHABET.len();
    let mut code = String::with_capacity(7);
    while code.len() < 7 {
        let mut byte = [0u8; 1];
        random(&mut byte);
        let b = usize::from(byte[0]);
        if b >= limit {
            continue;
        }
        if code.len() == 3 {
            code.push('-');
        }
        code.push(char::from(ALPHABET[b % ALPHABET.len()]));
    }
    code
}

/// What a code typed by a person should be compared as: no spaces, upper case, and the dash in
/// its place, so `k7mqx2` and `K7M-QX2` are the same code.
pub(crate) fn normalize_code(typed: &str) -> String {
    let letters: String = typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if letters.len() == 6 {
        format!("{}-{}", &letters[..3], &letters[3..])
    } else {
        letters
    }
}

/// A token's SHA-256, as lowercase hex: what the database keeps in its place.
pub(crate) fn hash(token: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(token.as_bytes()) {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0xf)]));
    }
    out
}

/// Whether `given` is `expected`, taking as long whichever byte differs. Both are hashed first,
/// so the comparison is over equal lengths and says nothing about the token's own.
pub(crate) fn same_token(given: &str, expected: &str) -> bool {
    let (a, b) = (
        Sha256::digest(given.as_bytes()),
        Sha256::digest(expected.as_bytes()),
    );
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// The wrong codes tried lately, by the address that tried them, to slow down anyone guessing.
#[derive(Debug, Default)]
pub(crate) struct Guesses {
    wrong: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
}

impl Guesses {
    /// Whether too many wrong codes were tried lately, from `from` or from everywhere, for another
    /// claim from `from` to be taken.
    fn too_many(&self, from: IpAddr, now: Instant) -> bool {
        let mut wrong = self.wrong.locked();
        wrong.retain(|_, times| {
            while times
                .front()
                .is_some_and(|at| now.duration_since(*at) > GUESS_WINDOW)
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let all: usize = wrong.values().map(VecDeque::len).sum();
        all >= MAX_WRONG_CODES_ALL || wrong.get(&from).is_some_and(|t| t.len() >= MAX_WRONG_CODES)
    }

    fn note_wrong(&self, from: IpAddr, now: Instant) {
        self.wrong.locked().entry(from).or_default().push_back(now);
    }
}

/// A code a device can be paired with, as [`start`] made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub code: String,
    pub expires_at_ms: i64,
    pub scopes: Vec<String>,
}

/// Makes and saves a pairing code for a device with `scopes` (the default ones when empty),
/// named `name` when the person gave one.
///
/// # Errors
///
/// Returns an error if any scope is unknown or if saving the code fails.
pub fn start(
    store: &Store,
    scopes: Vec<String>,
    name: Option<&str>,
    network: Option<(&str, &str)>,
    now_ms: i64,
) -> Result<Made, Error> {
    if !scopes::known(&scopes) {
        return Err("A device can only be given the scopes read, write, terminal and admin".into());
    }
    let scopes = if scopes.is_empty() {
        DEFAULT_SCOPES.iter().map(ToString::to_string).collect()
    } else {
        scopes
    };
    let code = new_code();
    let expires_at_ms = now_ms + CODE_LIFETIME_MS;
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let network = network.and_then(|(n, u)| {
        let n = n.trim();
        let u = u.trim().trim_end_matches('/');
        (!n.is_empty() && !u.is_empty()).then_some((n, u))
    });
    store.add_pair_code(&code, &scopes, name, network, expires_at_ms, now_ms)?;
    log::info!(
        expires_at_ms = expires_at_ms;
        "made a pairing code that expires at {{expires_at_ms}}"
    );
    Ok(Made {
        code,
        expires_at_ms,
        scopes,
    })
}

/// Details describing the device claiming a pairing code.
pub(crate) struct ClaimingDevice<'a> {
    pub name: &'a str,
    pub platform: &'a str,
    pub about: DeviceAbout,
    pub capabilities: Option<Capabilities>,
    /// Resolved `(network_name, network_url)` of the incoming pairing request, when known.
    pub network: Option<(String, String)>,
}

/// Trades a pairing code for a new device and its token. The code works once.
pub(crate) fn claim(
    store: &Store,
    guesses: &Guesses,
    from: IpAddr,
    code: &str,
    claiming: ClaimingDevice<'_>,
    now_ms: i64,
) -> Result<(String, PairedDevice), Error> {
    let now = Instant::now();
    let from = from.to_canonical();
    if guesses.too_many(from, now) {
        log::warn!("refused a pairing claim: too many wrong codes in the last minute");
        return Err("Too many wrong codes were tried. Wait a minute and try again.".into());
    }
    let Some(grant) = store.take_pair_code(&normalize_code(code), now_ms)? else {
        guesses.note_wrong(from, now);
        log::warn!("refused a pairing claim: the code is wrong or has expired");
        return Err("That code is wrong or has expired".into());
    };
    let token = new_token(TOKEN_BYTES);
    let name = grant
        .name
        .or_else(|| Some(claiming.name.trim().to_string()).filter(|n| !n.is_empty()))
        .unwrap_or_else(|| "Device".into());
    let platform = Some(claiming.platform.trim().to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let (network, network_url) = match claiming.network {
        Some((net_name, net_url)) => (Some(net_name), Some(net_url)),
        None => (grant.network, grant.network_url),
    };
    let paired = PairedDevice {
        device: Device {
            id: crate::platform::new_id(),
            name,
            platform,
            scopes: grant.scopes,
            created_at_ms: now_ms,
            last_seen_ms: None,
            about: claiming.about,
            capabilities: claiming.capabilities,
            network,
            network_url,
        },
        token_hint: token.chars().take(HINT_CHARS).collect(),
    };
    store.add_device(&paired, &hash(&token))?;
    log::info!(
        device:% = paired.device.id,
        platform:% = paired.device.platform;
        "paired device {{device}} ({{platform}})"
    );
    Ok((token, paired))
}
