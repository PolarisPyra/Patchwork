//! Network interface enumeration for pairing addresses.
//!
//! The server listens on `0.0.0.0` (every IPv4 interface) when network access is on, so phones
//! and other computers can reach it over LAN, Wi-Fi, Tailscale, `WireGuard`, or any other routed
//! IPv4 interface. This module discovers active IPv4 interfaces on Linux, macOS, and Windows,
//! gives them human-readable names, filters out local container/VM bridges, and orders them with
//! the default route first and VPN/mesh interfaces right after.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::super::NetworkAddress;

struct CachedAddresses {
    network: bool,
    port: u16,
    fetched_at: Instant,
    addresses: Vec<NetworkAddress>,
}

const ADDRESS_CACHE_TTL: Duration = Duration::from_secs(5);
static ADDRESS_CACHE: Mutex<Option<CachedAddresses>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KindHint {
    Unknown,
    Wifi,
    Ethernet,
    Tunnel,
}

/// An active IPv4 address discovered from the operating system before display formatting and
/// ranking.
#[derive(Debug)]
struct RawInterface {
    /// Stable OS identifier (kernel name on Unix, adapter friendly name or GUID on Windows).
    id: String,
    /// Primary display name from the OS.
    name: String,
    /// Secondary OS description (Windows adapter description) for classification and fallback.
    detail: String,
    ip: Ipv4Addr,
    kind: KindHint,
}

/// The address this computer has on its default route, as other devices see it. A UDP socket
/// "connected" to an outside address sends nothing; it only makes the system pick the interface
/// it would route through.
pub(super) fn lan_ip() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if is_usable_ipv4(ip) => Some(ip),
        _ => None,
    }
}

/// Like [`network_addresses`], reusing a short-lived snapshot so bursts of incoming requests do
/// not re-enumerate OS interfaces on every connection while interface changes still surface quickly.
pub(super) fn cached_network_addresses(network: bool, port: u16) -> Vec<NetworkAddress> {
    if !network {
        return Vec::new();
    }
    let now = Instant::now();
    let cached = ADDRESS_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|entry| {
            entry.network == network
                && entry.port == port
                && now.duration_since(entry.fetched_at) < ADDRESS_CACHE_TTL
        })
        .map(|entry| entry.addresses.clone());
    if let Some(addresses) = cached {
        return addresses;
    }
    let addresses = network_addresses(network, port);
    *ADDRESS_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(CachedAddresses {
        network,
        port,
        fetched_at: Instant::now(),
        addresses: addresses.clone(),
    });
    addresses
}

/// Reachable IPv4 network interfaces the running server can be paired over, in display order.
/// Empty when network access is disabled.
pub(super) fn network_addresses(network: bool, port: u16) -> Vec<NetworkAddress> {
    if !network {
        return Vec::new();
    }
    let default_ip = lan_ip();
    let mut ranked: Vec<(u8, String, String, Ipv4Addr)> = platform_interfaces()
        .into_iter()
        .filter(|raw| {
            let is_default = Some(raw.ip) == default_ip;
            is_usable_ipv4(raw.ip)
                && !is_ignored_interface(&raw.id)
                && !is_virtual_only(raw, is_default)
        })
        .map(|raw| {
            let is_default = Some(raw.ip) == default_ip;
            let priority = rank(&raw, is_default);
            let label = base_display_name(&raw);
            (priority, raw.id, label, raw.ip)
        })
        .collect();

    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.2.to_ascii_lowercase().cmp(&b.2.to_ascii_lowercase()))
            .then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()))
            .then_with(|| a.3.octets().cmp(&b.3.octets()))
    });

    let mut seen_ips = HashSet::new();
    let mut deduped = Vec::new();
    for (_, id, label, ip) in ranked {
        if seen_ips.insert(ip) {
            deduped.push((id, label, ip));
        }
    }

    // Disambiguate duplicate human-friendly labels (such as two Ethernet ports or two WireGuard
    // tunnels) by appending the raw interface identifier only when needed.
    let mut label_counts: HashMap<String, usize> = HashMap::new();
    for (_, label, _) in &deduped {
        *label_counts.entry(label.to_ascii_lowercase()).or_insert(0) += 1;
    }

    let mut out = Vec::with_capacity(deduped.len());
    for (id, label, ip) in deduped {
        let count = label_counts
            .get(&label.to_ascii_lowercase())
            .copied()
            .unwrap_or(0);
        let name = if count > 1
            && !id.is_empty()
            && !label
                .to_ascii_lowercase()
                .contains(&id.to_ascii_lowercase())
        {
            format!("{label} ({id})")
        } else {
            label
        };
        out.push(NetworkAddress {
            id: if id.is_empty() { name.clone() } else { id },
            name,
            url: format!("http://{ip}:{port}"),
        });
    }

    if out.is_empty()
        && let Some(ip) = default_ip
    {
        out.push(NetworkAddress {
            id: "default".into(),
            name: "Network".into(),
            url: format!("http://{ip}:{port}"),
        });
    }

    out
}

fn is_usable_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_link_local()
        && !ip.is_multicast()
        && !ip.is_broadcast()
}

/// RFC 6598 shared address space (`100.64.0.0/10`), used by Tailscale and similar mesh overlays.
fn is_cgnat(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

fn is_ignored_interface(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower == "lo"
        || lower == "lo0"
        || lower.starts_with("veth")
        || lower.starts_with("awdl")
        || lower.starts_with("llw")
        || lower.starts_with("anpi")
        || lower.starts_with("gif")
        || lower.starts_with("stf")
        || has_numbered_prefix(&lower, "ap")
}

fn is_virtual_only(raw: &RawInterface, is_default: bool) -> bool {
    if is_default {
        return false;
    }
    let id = raw.id.to_ascii_lowercase();
    let name = raw.name.to_ascii_lowercase();
    let detail = raw.detail.to_ascii_lowercase();
    if is_known_vpn(&id, &name, &detail) || is_cgnat(raw.ip) {
        return false;
    }
    is_virtual_bridge(&id, &name, &detail)
}

fn rank(raw: &RawInterface, is_default: bool) -> u8 {
    if is_default {
        return 0;
    }
    let id = raw.id.to_ascii_lowercase();
    let name = raw.name.to_ascii_lowercase();
    let detail = raw.detail.to_ascii_lowercase();
    if is_known_vpn(&id, &name, &detail) || is_cgnat(raw.ip) {
        return 1;
    }
    if raw.kind == KindHint::Tunnel {
        return 1;
    }
    2
}

fn base_display_name(raw: &RawInterface) -> String {
    let id_lower = raw.id.to_ascii_lowercase();
    let name_trimmed = raw.name.trim();
    let name_lower = name_trimmed.to_ascii_lowercase();
    let detail_lower = raw.detail.to_ascii_lowercase();

    // On Windows, FriendlyName is already user-facing (e.g. "Wi-Fi", "Ethernet", "Tailscale").
    // Only synthesize a brand name when Windows fell back to a generic placeholder.
    #[cfg(windows)]
    {
        let generic_windows = name_trimmed.is_empty()
            || name_lower.starts_with("local area connection")
            || name_lower == id_lower && id_lower.starts_with('{');
        if !generic_windows {
            return name_trimmed.into();
        }
        if let Some(brand) = known_vpn_brand(&id_lower, &name_lower, &detail_lower, raw.ip) {
            return brand.into();
        }
        if let Some(brand) = known_bridge_brand(&id_lower, &name_lower, &detail_lower) {
            return brand.into();
        }
        match raw.kind {
            KindHint::Wifi => "Wi-Fi".into(),
            KindHint::Ethernet => "Ethernet".into(),
            KindHint::Tunnel => "VPN".into(),
            KindHint::Unknown => {
                if raw.detail.trim().is_empty() {
                    "Network".into()
                } else {
                    raw.detail.trim().into()
                }
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(brand) = known_vpn_brand(&id_lower, &name_lower, &detail_lower, raw.ip) {
            return brand.into();
        }
        if let Some(brand) = known_bridge_brand(&id_lower, &name_lower, &detail_lower) {
            return brand.into();
        }
        // On macOS, `networksetup` populates `raw.name` with the localized Apple hardware port
        // name (e.g. "Wi-Fi", "USB 10/100/1000 LAN", "Thunderbolt Bridge", "iPhone USB").
        if !name_trimmed.is_empty() && name_trimmed != raw.id {
            return name_trimmed.into();
        }
        match raw.kind {
            KindHint::Wifi => "Wi-Fi".into(),
            KindHint::Ethernet => "Ethernet".into(),
            KindHint::Tunnel => "VPN".into(),
            KindHint::Unknown => {
                if id_lower.starts_with("usb") {
                    "USB Network".into()
                } else if id_lower.starts_with("wwan") || id_lower.starts_with("wwp") {
                    "Cellular".into()
                } else if !name_trimmed.is_empty() {
                    name_trimmed.into()
                } else {
                    "Network".into()
                }
            }
        }
    }
}

fn known_vpn_brand(id: &str, name: &str, detail: &str, ip: Ipv4Addr) -> Option<&'static str> {
    let any =
        |needle: &str| id.contains(needle) || name.contains(needle) || detail.contains(needle);
    if any("tailscale") || (has_numbered_prefix(id, "utun") && is_cgnat(ip)) {
        return Some("Tailscale");
    }
    if any("wireguard") || has_numbered_prefix(id, "wg") {
        return Some("WireGuard");
    }
    if any("zerotier") || id.starts_with("zt") {
        return Some("ZeroTier");
    }
    if any("nordlynx") {
        return Some("NordVPN");
    }
    if any("mullvad") {
        return Some("Mullvad");
    }
    if any("proton") {
        return Some("Proton VPN");
    }
    if any("cloudflare") || any("warp") {
        return Some("Cloudflare WARP");
    }
    if any("netbird") || id == "wt0" {
        return Some("NetBird");
    }
    if any("nebula") {
        return Some("Nebula");
    }
    if any("openvpn") {
        return Some("OpenVPN");
    }
    if any("headscale") {
        return Some("Headscale");
    }
    if any("twingate") {
        return Some("Twingate");
    }
    if any("hamachi") {
        return Some("Hamachi");
    }
    if any("radmin") {
        return Some("Radmin VPN");
    }
    if is_cgnat(ip) {
        return Some("Tailscale");
    }
    None
}

fn known_bridge_brand(id: &str, name: &str, detail: &str) -> Option<&'static str> {
    let any =
        |needle: &str| id.contains(needle) || name.contains(needle) || detail.contains(needle);
    if id.starts_with("docker") || id.starts_with("br-") || any("docker") {
        return Some("Docker");
    }
    if id.starts_with("podman") || any("podman") {
        return Some("Podman");
    }
    if id.starts_with("virbr") {
        return Some("Libvirt");
    }
    if id.starts_with("vboxnet") || any("virtualbox") || any("vbox") {
        return Some("VirtualBox");
    }
    if id.starts_with("vmnet") || any("vmware") {
        return Some("VMware");
    }
    if id.starts_with("lxc") || id.starts_with("lxd") || id.starts_with("incus") {
        return Some("LXC");
    }
    if id.starts_with("waydroid") || id.starts_with("anbox") {
        return Some("Waydroid");
    }
    if id.starts_with("cni") || id.starts_with("flannel") || id.starts_with("kube") {
        return Some("Container");
    }
    if any("wsl") {
        return Some("WSL");
    }
    if any("hyper-v") {
        return Some("Hyper-V");
    }
    None
}

fn has_numbered_prefix(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn is_known_vpn(id: &str, name: &str, detail: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "tailscale",
        "wireguard",
        "zerotier",
        "nordlynx",
        "mullvad",
        "proton",
        "cloudflare",
        "warp",
        "openvpn",
        "nebula",
        "wintun",
        "headscale",
        "netbird",
        "twingate",
        "hamachi",
        "radmin",
        "vpn",
    ];
    if KEYWORDS
        .iter()
        .any(|kw| id.contains(kw) || name.contains(kw) || detail.contains(kw))
    {
        return true;
    }
    has_numbered_prefix(id, "wg")
        || has_numbered_prefix(id, "tun")
        || has_numbered_prefix(id, "utun")
        || has_numbered_prefix(id, "tap")
        || has_numbered_prefix(id, "ppp")
        || id.starts_with("zt")
        || id.starts_with("cscotun")
        || id.starts_with("ipsec")
        || id == "wt0"
}

fn is_virtual_bridge(id: &str, name: &str, detail: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "docker",
        "br-",
        "virbr",
        "podman",
        "cni",
        "flannel",
        "lxc",
        "lxd",
        "vmnet",
        "vmenet",
        "vboxnet",
        "vethernet",
        "bridge",
        "kube",
        "incus",
        "anbox",
        "waydroid",
        "feth",
    ];
    const SUBSTRINGS: &[&str] = &[
        "hyper-v",
        "wsl",
        "vmware",
        "virtualbox",
        "vbox",
        "default switch",
        "docker",
        "vethernet",
        "orbstack",
        "colima",
        "parallels",
    ];
    // Thunderbolt Bridge is a physical peer-to-peer link, not a container bridge.
    if name.contains("thunderbolt") {
        return false;
    }
    PREFIXES.iter().any(|p| id.starts_with(p))
        || SUBSTRINGS
            .iter()
            .any(|s| id.contains(s) || name.contains(s) || detail.contains(s))
}

#[cfg(target_os = "linux")]
fn linux_kind_hint(iface: &str) -> KindHint {
    use std::path::Path;

    let base = Path::new("/sys/class/net").join(iface);
    if base.join("wireless").exists() {
        return KindHint::Wifi;
    }
    if base.join("tun_flags").exists() {
        return KindHint::Tunnel;
    }
    if let Ok(uevent) = std::fs::read_to_string(base.join("uevent")) {
        for line in uevent.lines() {
            if line.strip_prefix("DEVTYPE=") == Some("wlan") {
                return KindHint::Wifi;
            }
        }
    }
    let lower = iface.to_ascii_lowercase();
    if lower.starts_with("wl") {
        KindHint::Wifi
    } else if lower.starts_with("en") || lower.starts_with("eth") {
        KindHint::Ethernet
    } else {
        KindHint::Unknown
    }
}

#[cfg(target_os = "macos")]
fn macos_hardware_ports() -> HashMap<String, String> {
    use std::process::Command;
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    const CACHE_TTL: Duration = Duration::from_secs(30);
    static CACHE: LazyLock<Mutex<Option<(Instant, HashMap<String, String>)>>> =
        LazyLock::new(|| Mutex::new(None));

    if let Ok(guard) = CACHE.lock()
        && let Some((at, map)) = guard.as_ref()
        && at.elapsed() < CACHE_TTL
    {
        return map.clone();
    }

    let mut ports = HashMap::new();
    if let Ok(output) = Command::new("/usr/sbin/networksetup")
        .arg("-listallhardwareports")
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut current_port: Option<String> = None;
        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some(port) = trimmed.strip_prefix("Hardware Port:") {
                current_port = Some(port.trim().to_string());
            } else if let Some(dev) = trimmed.strip_prefix("Device:")
                && let Some(port) = current_port.take()
            {
                let dev = dev.trim();
                if !dev.is_empty() && !port.is_empty() {
                    ports.insert(dev.to_string(), port);
                }
            }
        }
    }

    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), ports.clone()));
    }
    ports
}

#[cfg(target_os = "macos")]
fn macos_kind_hint(iface: &str, port_name: Option<&str>) -> KindHint {
    if let Some(port) = port_name {
        let lower = port.to_ascii_lowercase();
        if lower.contains("wi-fi") || lower.contains("airport") || lower.contains("wireless") {
            return KindHint::Wifi;
        }
        if lower.contains("ethernet") || lower.contains("lan") {
            return KindHint::Ethernet;
        }
    }
    let lower = iface.to_ascii_lowercase();
    if has_numbered_prefix(&lower, "utun")
        || has_numbered_prefix(&lower, "ppp")
        || lower.starts_with("ipsec")
    {
        KindHint::Tunnel
    } else if has_numbered_prefix(&lower, "en") {
        KindHint::Ethernet
    } else {
        KindHint::Unknown
    }
}

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "getifaddrs/freeifaddrs is the standard POSIX interface enumeration API"
)]
fn platform_interfaces() -> Vec<RawInterface> {
    use std::ffi::CStr;
    use std::ptr;

    #[cfg(target_os = "macos")]
    let mac_ports = macos_hardware_ports();

    let mut head: *mut libc::ifaddrs = ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer for POSIX `getifaddrs`.
    if unsafe { libc::getifaddrs(&raw mut head) } != 0 || head.is_null() {
        return Vec::new();
    }

    let up_flag = u32::try_from(libc::IFF_UP).unwrap_or(0);
    let loopback_flag = u32::try_from(libc::IFF_LOOPBACK).unwrap_or(0);
    let mut out = Vec::new();
    let mut cur = head;

    while !cur.is_null() {
        // SAFETY: `cur` is a non-null node from the linked list returned by `getifaddrs`.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;

        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        if (ifa.ifa_flags & up_flag) == 0 || (ifa.ifa_flags & loopback_flag) != 0 {
            continue;
        }
        // SAFETY: `ifa_addr` was checked non-null and points to a valid `sockaddr` header.
        let family = i32::from(unsafe { (*ifa.ifa_addr).sa_family });
        if family != libc::AF_INET {
            continue;
        }
        // SAFETY: `sa_family == AF_INET` guarantees `ifa_addr` holds a `sockaddr_in`; unaligned
        // read avoids alignment assumptions on `sockaddr`.
        let addr_in: libc::sockaddr_in =
            unsafe { ptr::read_unaligned(ifa.ifa_addr.cast::<libc::sockaddr_in>()) };
        let ip = Ipv4Addr::from(u32::from_be(addr_in.sin_addr.s_addr));
        // SAFETY: `ifa_name` is a non-null NUL-terminated C string owned by `getifaddrs`.
        let id = unsafe { CStr::from_ptr(ifa.ifa_name) }
            .to_string_lossy()
            .into_owned();

        #[cfg(target_os = "linux")]
        let (name, kind) = (id.clone(), linux_kind_hint(&id));

        #[cfg(target_os = "macos")]
        let (name, kind) = {
            let port = mac_ports.get(&id).cloned();
            let kind = macos_kind_hint(&id, port.as_deref());
            (port.unwrap_or_else(|| id.clone()), kind)
        };

        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let (name, kind) = (id.clone(), KindHint::Unknown);

        out.push(RawInterface {
            id,
            name,
            detail: String::new(),
            ip,
            kind,
        });
    }

    // SAFETY: `head` was allocated by `getifaddrs` above and is freed once here.
    unsafe { libc::freeifaddrs(head) };
    out
}

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "GetAdaptersAddresses is the standard Win32 interface enumeration API"
)]
fn platform_interfaces() -> Vec<RawInterface> {
    use std::ffi::CStr;
    use std::ptr;

    use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_PROP_VIRTUAL,
        IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let family = u32::from(AF_INET.0);
    let mut required = 15_000_u32;
    let mut buf: Vec<u64> = Vec::new();
    let mut ok = false;

    for _ in 0..3 {
        let Ok(bytes) = usize::try_from(required) else {
            return Vec::new();
        };
        let words = bytes.div_ceil(size_of::<u64>()).max(1);
        buf.resize(words, 0);
        let mut cap = u32::try_from(buf.len() * size_of::<u64>()).unwrap_or(u32::MAX);
        // SAFETY: `buf` is 8-byte aligned and holds at least `cap` writable bytes; `cap` is a
        // valid in/out length pointer.
        let status = unsafe {
            GetAdaptersAddresses(
                family,
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &raw mut cap,
            )
        };
        if status == ERROR_SUCCESS.0 {
            ok = true;
            break;
        }
        if status == ERROR_BUFFER_OVERFLOW.0 && cap > required {
            required = cap;
            continue;
        }
        return Vec::new();
    }

    if !ok {
        return Vec::new();
    }

    let min_sockaddr_len = i32::try_from(size_of::<SOCKADDR_IN>()).unwrap_or(i32::MAX);
    let mut out = Vec::new();
    let mut cur: *const IP_ADAPTER_ADDRESSES_LH = buf.as_ptr().cast();

    while !cur.is_null() {
        // SAFETY: `cur` points into `buf`, populated by a successful `GetAdaptersAddresses` call.
        let adapter = unsafe { &*cur };
        cur = adapter.Next;

        if adapter.OperStatus != IfOperStatusUp || adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
            continue;
        }

        let friendly = if adapter.FriendlyName.is_null() {
            String::new()
        } else {
            // SAFETY: `FriendlyName` is a non-null NUL-terminated UTF-16 string in `buf`.
            unsafe { adapter.FriendlyName.to_string() }.unwrap_or_default()
        };
        let detail = if adapter.Description.is_null() {
            String::new()
        } else {
            // SAFETY: `Description` is a non-null NUL-terminated UTF-16 string in `buf`.
            unsafe { adapter.Description.to_string() }.unwrap_or_default()
        };
        let adapter_guid = if adapter.AdapterName.is_null() {
            String::new()
        } else {
            // SAFETY: `AdapterName` is a non-null NUL-terminated ANSI string in `buf`.
            unsafe { CStr::from_ptr(adapter.AdapterName.0.cast()) }
                .to_string_lossy()
                .into_owned()
        };
        let name = if friendly.trim().is_empty() {
            detail.clone()
        } else {
            friendly.clone()
        };
        // Prefer FriendlyName as the stable ID on Windows because Wintun adapters (Tailscale,
        // WireGuard) can allocate a fresh GUID on reconnect while keeping the same FriendlyName.
        let id = if !friendly.trim().is_empty() {
            friendly
        } else if !adapter_guid.trim().is_empty() {
            adapter_guid
        } else {
            detail.clone()
        };
        let kind = match adapter.IfType {
            IF_TYPE_IEEE80211 => KindHint::Wifi,
            IF_TYPE_ETHERNET_CSMACD => KindHint::Ethernet,
            IF_TYPE_TUNNEL | IF_TYPE_PROP_VIRTUAL => KindHint::Tunnel,
            _ => KindHint::Unknown,
        };

        let mut unicast = adapter.FirstUnicastAddress;
        while !unicast.is_null() {
            // SAFETY: `unicast` points to a valid node in the adapter's unicast list inside `buf`.
            let entry = unsafe { &*unicast };
            unicast = entry.Next;

            let sock = entry.Address.lpSockaddr;
            if sock.is_null() || entry.Address.iSockaddrLength < min_sockaddr_len {
                continue;
            }
            // SAFETY: `sock` is non-null and its length covers `SOCKADDR_IN`.
            let addr_in: SOCKADDR_IN = unsafe { ptr::read_unaligned(sock.cast::<SOCKADDR_IN>()) };
            if addr_in.sin_family != AF_INET {
                continue;
            }
            // SAFETY: `sin_family == AF_INET` guarantees `S_addr` holds the IPv4 address bytes.
            let raw_addr = unsafe { addr_in.sin_addr.S_un.S_addr };
            let ip = Ipv4Addr::from(u32::from_be(raw_addr));
            out.push(RawInterface {
                id: id.clone(),
                name: name.clone(),
                detail: detail.clone(),
                ip,
                kind,
            });
        }
    }

    out
}

#[cfg(not(any(unix, windows)))]
fn platform_interfaces() -> Vec<RawInterface> {
    Vec::new()
}
