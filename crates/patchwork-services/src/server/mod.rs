//! The server inside the app, which lets a phone, a browser, or another computer follow and
//! drive Patchwork's chats.
//!
//! Clients speak JSON requests over `POST /rpc` or a WebSocket at `/ws`, and receive push frames
//! over the socket as chats change. Every connection carries a token: the server's own token
//! (generated on start) or one a paired device received via pairing, restricted to its scopes.
//!
//! - `listener`, `http`: the sockets, and HTTP and WebSocket framing.
//! - `rpc`: who is calling, pairing and device methods, and the [`Handler`] the app answers with.
//! - `pairing`, `scopes`: pairing codes and tokens, and what each scope may call.
//! - `sends`: the answers to recent sends, so one tried again is not posted twice.
//! - `requests`: the app's methods, answered by the core.
//! - `events`: the pushes a chat event becomes.
//! - `wire`: the core's chats and messages in the protocol's shapes.

mod events;
mod http;
mod listener;
pub mod pairing;
mod requests;
mod rpc;
pub mod scopes;
mod sends;
mod wire;

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, Once, Weak};

use crate::platform::Locked;
use patchwork_protocol::pushes::Push;

use listener::NEARBY_PORTS;
pub use listener::{DEFAULT_PORT, Options};
pub use rpc::Touched;

pub use crate::core::persistence::{CodeGrant, Device, PairedDevice};
use crate::core::Core;
use crate::core::events::Signal;
use crate::core::persistence::Store;
use crate::platform::Error;

/// Sentinel prefix for interface identifiers persisted when the user pairs via a custom base URL.
pub const CUSTOM_PAIR_INTERFACE_ID: &str = "custom";

/// Builds the stable interface identifier for a saved custom pairing base URL.
#[must_use]
pub fn custom_interface_id(url: &str) -> String {
    format!("{CUSTOM_PAIR_INTERFACE_ID}:{url}")
}

/// One reachable network interface and the URL devices use to reach the server on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkAddress {
    /// Stable interface identifier for remembering the user's pick (e.g. `tailscale0`, `en0`, or
    /// the Windows adapter name).
    pub id: String,
    /// Human-readable display label, such as `Wi-Fi`, `Ethernet`, `Tailscale`, or `WireGuard`.
    pub name: String,
    /// The base URL on this interface, such as `http://100.127.127.68:7703`.
    pub url: String,
}

/// Status and connection details for a running RPC server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    /// The loopback address this machine reaches the server at, such as `http://127.0.0.1:7703`.
    pub address: String,
    /// The addresses other devices on the network reach it at; empty while network access is off.
    pub urls: Vec<String>,
    /// Named network interfaces matching [`Self::urls`], ordered with the default route first.
    pub interfaces: Vec<NetworkAddress>,
    /// The last interface identifier chosen for pairing, or a custom identifier from
    /// [`custom_interface_id`].
    pub preferred_interface: Option<String>,
    /// Saved custom pairing base URLs (such as Tailscale `MagicDNS` or reverse-proxy URLs).
    pub custom_urls: Vec<String>,
    /// The token every admin connection must carry.
    pub token: String,
    /// Whether devices on the network may connect (the saved setting).
    pub network: bool,
    /// Whether the saved network setting differs from what the running server listens on.
    pub restart_needed: bool,
    /// Why the server is not running, when it is not.
    pub error: Option<String>,
}

/// Builds the one-step pairing URL for `code` on `base_url`.
#[must_use]
pub fn pair_link_for(base_url: &str, code: &str) -> String {
    format!("{}/pair?code={code}", base_url.trim_end_matches('/'))
}

/// Validates and normalizes a user-supplied custom pairing base URL. Accepts `http://` or
/// `https://` URLs with a host and strips any trailing slash.
#[must_use]
pub fn normalize_custom_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return None;
    }
    Some(trimmed.trim_end_matches('/').to_string())
}

/// A pairing code a new device types or scans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairCode {
    /// The code, such as `K7M-QX2`.
    pub code: String,
    /// When it stops working, in milliseconds since the Unix epoch.
    pub expires_at_ms: i64,
    /// The link that pairs a device in one step, such as `http://192.168.1.5:7703/pair?code=K7M-QX2`.
    pub link: String,
}

/// Current time in milliseconds since the Unix epoch, as device tables store it.
#[must_use]
pub fn now_ms() -> i64 {
    i64::try_from(crate::platform::now_ms()).unwrap_or(i64::MAX)
}

/// The QR code for `text`, as rows of dark (`true`) and light modules, without the quiet zone.
/// Returns `None` when the text is too long for a QR code.
#[must_use]
pub fn qr_modules(text: &str) -> Option<Vec<Vec<bool>>> {
    // High correction reads with nearly a third of the code lost, so the logo can cover its
    // middle, and a pairing link still fits in a small code.
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::High).ok()?;
    let size = qr.size();
    Some(
        (0..size)
            .map(|y| (0..size).map(|x| qr.get_module(x, y)).collect())
            .collect(),
    )
}

/// The middle rows and columns of a QR code `size` modules wide that a logo may cover.
///
/// About a fifth of its width, an odd count so it sits centered. None for codes of version 7
/// and up, whose middle holds an alignment pattern that readers need.
#[must_use]
pub fn qr_logo_space(size: usize) -> Option<std::ops::Range<usize>> {
    // Version 6 is 41 modules wide; from version 7 an alignment pattern sits at the center.
    if !(21..=41).contains(&size) {
        return None;
    }
    let mut width = size * 22 / 100;
    if width.is_multiple_of(2) {
        width += 1;
    }
    let start = (size - width) / 2;
    Some(start..start + width)
}

/// The variable that names a folder of web files to serve beside the API, such as the web app's
/// build, so a browser that opens the server's address gets the app.
const WEB_DIR_VAR: &str = "PATCHWORK_WEB_DIR";

/// The saved port the system chose for the server when [`DEFAULT_PORT`] and the ones right after
/// it could not be had.
const FALLBACK_PORT_KEY: &str = "server-fallback-port";

/// The last network interface identifier chosen in Settings → Devices for pairing.
const PAIR_INTERFACE_KEY: &str = "server-pair-interface";

/// Legacy single saved custom pairing base URL key, read as a fallback if the list key is absent.
const PAIR_CUSTOM_URL_KEY: &str = "server-pair-custom-url";

/// Saved list of custom pairing base URLs (JSON array of strings).
const PAIR_CUSTOM_URLS_KEY: &str = "server-pair-custom-urls";

/// What a local client is handed each push with: one that runs in this process, without a
/// socket between it and the core.
pub type PushSink = Box<dyn Fn(&Push) + Send + Sync>;

/// The listener, with the local clients that take pushes in-process. Turns each chat event into
/// pushes, without building them when nobody listens.
#[derive(Default)]
struct Server {
    listener: listener::Server,
    local: Mutex<Vec<PushSink>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("listener", &self.listener)
            .field("local", &self.local.locked().len())
            .finish()
    }
}

impl Server {
    fn start(&self, handler: Weak<Core>, options: Options) -> Result<u16, Error> {
        self.listener.start(handler, options)
    }

    fn info(&self, saved_network: bool, owns_data: bool) -> ServerInfo {
        self.listener.info(saved_network, owns_data)
    }

    fn pair_link(&self, code: &str, base_url: Option<&str>) -> String {
        self.listener.pair_link(code, base_url)
    }

    fn revoke(&self, store: &Store, id: &str) -> Result<(), Error> {
        self.listener.revoke(store, id)
    }

    /// Passes what the core signals on to the open sockets and the local clients: a chat event,
    /// or a message the window saved without one.
    fn observe(&self, core: &Core, signal: &Signal<'_>) {
        let touched = match *signal {
            Signal::Event(envelope) => events::touched_by(&envelope.chat_id, &envelope.event),
            Signal::MessageAdded {
                chat_id,
                message_id,
            } => Touched {
                chat_id: chat_id.to_string(),
                messages: vec![message_id.to_string()],
                ..Touched::default()
            },
        };
        self.push(core, touched);
    }

    /// Sends what `touched` changed to the local clients now, and to the sockets through the
    /// listener's pusher, which gathers changes that come close together.
    fn push(&self, core: &Core, touched: Touched) {
        {
            let local = self.local.locked();
            if !local.is_empty() {
                for push in events::client_pushes(core, &touched) {
                    for sink in local.iter() {
                        sink(&push);
                    }
                }
            }
        }
        if self.listener.has_sockets() {
            self.listener.touch(touched);
        }
    }
}

/// The one server in this process, which every core's methods below share.
static SERVER: LazyLock<Server> = LazyLock::new(Server::default);

/// Whether the server already hears the core's signals, so a second start adds no second observer.
static OBSERVING: Once = Once::new();

/// Has `core` hand the server its signals, once.
fn observe(core: &Core) {
    OBSERVING.call_once(|| {
        core.observe(Box::new(|core, signal| SERVER.observe(core, signal)));
    });
}

impl Core {
    /// Tells the open sockets where updating stands, so a paired device hears of a release at
    /// once.
    pub(crate) fn push_update(&self) {
        if SERVER.listener.has_sockets() {
            let update = requests::desktop_update(self.update_status());
            SERVER.listener.broadcast(&Push::UpdateChanged(update));
        }
    }

    /// Starts the server, when this is the Patchwork that owns the data folder: a second one
    /// beside it would answer for chats the first one runs. Listens on this computer only, or on
    /// the network when Settings → Devices allows it.
    pub fn start_server(self: &Arc<Self>) {
        if !self.store().owns_data() {
            log::info!("not starting the server: another Patchwork owns the data folder");
            return;
        }
        observe(self);
        let fallback = self
            .store()
            .state(FALLBACK_PORT_KEY)
            .and_then(|port| port.parse().ok());
        let options = Options {
            port: DEFAULT_PORT,
            fallback,
            network: self.store().settings().devices_on_network,
            web_dir: std::env::var_os(WEB_DIR_VAR).map(PathBuf::from),
        };
        // The error is kept for Settings → Devices to show, and logged where it happened.
        let Ok(port) = SERVER.start(Arc::downgrade(self), options) else {
            return;
        };
        // A port the system chose is kept for the next launch, which tries it before letting the
        // system choose again.
        if !(DEFAULT_PORT..=DEFAULT_PORT + NEARBY_PORTS).contains(&port)
            && fallback != Some(port)
            && let Err(e) = self.store().set_state(FALLBACK_PORT_KEY, &port.to_string())
        {
            log::warn!(error:% = e; "could not keep the server's port: {{error}}");
        }
    }

    /// The running server's addresses and token.
    #[must_use]
    pub fn server_info(&self) -> ServerInfo {
        let mut info = SERVER.info(
            self.store().settings().devices_on_network,
            self.store().owns_data(),
        );
        info.preferred_interface = self
            .store()
            .state(PAIR_INTERFACE_KEY)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        info.custom_urls = self.load_pair_custom_urls();
        // Migrate the legacy single-custom sentinel if present.
        if info.preferred_interface.as_deref() == Some(CUSTOM_PAIR_INTERFACE_ID)
            && let Some(first) = info.custom_urls.first()
        {
            info.preferred_interface = Some(custom_interface_id(first));
        }
        info
    }

    pub(crate) fn load_pair_custom_urls(&self) -> Vec<String> {
        let mut urls = Vec::new();
        let raw = self.store().state(PAIR_CUSTOM_URLS_KEY);
        if let Some(json) = raw
            && let Ok(parsed) = serde_json::from_str::<Vec<String>>(&json)
        {
            for entry in parsed {
                if let Some(norm) = normalize_custom_url(&entry)
                    && !urls.contains(&norm)
                {
                    urls.push(norm);
                }
            }
            return urls;
        }
        if let Some(legacy) = self.store().state(PAIR_CUSTOM_URL_KEY)
            && let Some(norm) = normalize_custom_url(&legacy)
        {
            urls.push(norm);
        }
        urls
    }

    /// Remembers the network interface identifier (or a [`custom_interface_id`]) picked for
    /// pairing in Settings → Devices.
    ///
    /// # Errors
    /// When the state cannot be written.
    pub fn set_pair_interface(&self, id: &str) -> Result<(), Error> {
        self.store().set_state(PAIR_INTERFACE_KEY, id.trim())
    }

    /// Saves the custom pairing base URLs entered in Settings → Devices.
    ///
    /// # Errors
    /// When the state cannot be written.
    pub fn set_pair_custom_urls(&self, urls: &[String]) -> Result<(), Error> {
        let mut clean = Vec::new();
        for entry in urls {
            if let Some(norm) = normalize_custom_url(entry)
                && !clean.contains(&norm)
            {
                clean.push(norm);
            }
        }
        let encoded = serde_json::to_string(&clean).unwrap_or_else(|_| "[]".into());
        self.store().set_state(PAIR_CUSTOM_URLS_KEY, &encoded)
    }

    /// Makes a pairing code that lasts five minutes, using the server's preferred network URL.
    ///
    /// # Errors
    /// When the code cannot be saved.
    pub fn pair_start(&self, name: Option<&str>) -> Result<PairCode, Error> {
        self.pair_start_for(name, None)
    }

    /// Makes a pairing code that lasts five minutes, pointing its pairing link at `base_url` when
    /// provided (for example, a VPN or Tailscale interface chosen by the user).
    ///
    /// # Errors
    /// When the code cannot be saved.
    pub fn pair_start_for(
        &self,
        name: Option<&str>,
        base_url: Option<&str>,
    ) -> Result<PairCode, Error> {
        // A device paired from the app can use it as the window does, but not pair others.
        let scopes = [scopes::READ, scopes::WRITE, scopes::TERMINAL]
            .map(String::from)
            .to_vec();
        let resolved = base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|url| self.resolve_network_for_url(url));
        let made = pairing::start(
            self.store(),
            scopes,
            name,
            resolved.as_ref().map(|(n, u)| (n.as_str(), u.as_str())),
            now_ms(),
        )?;
        Ok(PairCode {
            link: SERVER.pair_link(&made.code, base_url),
            code: made.code,
            expires_at_ms: made.expires_at_ms,
        })
    }

    /// Updates the fallback network name and URL recorded on an active pairing code when the user
    /// switches networks in Settings → Devices while the code is still live.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn set_pair_code_network(&self, code: &str, base_url: &str) -> Result<(), Error> {
        let (net_name, net_url) = self.resolve_network_for_url(base_url);
        self.store()
            .set_pair_code_network(code, Some(&net_name), Some(&net_url))
    }

    fn resolve_network_for_url(&self, base_url: &str) -> (String, String) {
        let clean = base_url.trim().trim_end_matches('/');
        let info = SERVER.info(
            self.store().settings().devices_on_network,
            self.store().owns_data(),
        );
        if let Some(iface) = info
            .interfaces
            .iter()
            .find(|iface| iface.url.trim_end_matches('/').eq_ignore_ascii_case(clean))
        {
            return (iface.name.clone(), iface.url.clone());
        }
        ("Custom".into(), clean.to_string())
    }

    /// The paired devices, newest first.
    ///
    /// # Errors
    /// When the database cannot be read.
    pub fn devices(&self) -> Result<Vec<Device>, Error> {
        Ok(self
            .store()
            .paired_devices()?
            .into_iter()
            .map(|p| p.device)
            .collect())
    }

    /// Revokes a device's token; it is cut off at once.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn revoke_device(&self, id: &str) -> Result<(), Error> {
        SERVER.revoke(self.store(), id)
    }

    /// Saves whether devices on the network may connect. Takes effect after a restart.
    ///
    /// # Errors
    /// When the setting cannot be saved.
    pub fn set_server_network(&self, on: bool) -> Result<(), Error> {
        self.update_settings(|s| s.devices_on_network = on)
    }
}
