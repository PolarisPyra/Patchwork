//! Whether the computer can reach the internet at all.

/// `RTF_UP` in the kernel's route flags: the route is in use.
#[cfg(target_os = "linux")]
const ROUTE_UP: u32 = 0x0001;
/// `RTF_REJECT` in the kernel's route flags: the route refuses packets, as IPv6's default on `lo`.
#[cfg(target_os = "linux")]
const ROUTE_REJECT: u32 = 0x0200;

/// Whether the computer has no route off it, so no agent's API can be reached.
///
/// True only when that is certain: on Linux, when neither the IPv4 nor the IPv6 route table has a
/// working default route, as in a network namespace of its own or with every network down. Where
/// the tables can't be read, and on other systems, the computer counts as online and a failure
/// shows up as the agent's own error.
#[must_use]
pub fn offline() -> bool {
    #[cfg(target_os = "linux")]
    {
        let (Ok(v4), Ok(v6)) = (
            std::fs::read_to_string("/proc/net/route"),
            std::fs::read_to_string("/proc/net/ipv6_route"),
        ) else {
            return false;
        };
        !has_default_v4(&v4) && !has_default_v6(&v6)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Whether `/proc/net/route` holds a default route that is up.
///
/// Its columns are `Iface Destination Gateway Flags ... Mask ...`, in hex, after a header line.
#[cfg(target_os = "linux")]
fn has_default_v4(table: &str) -> bool {
    table.lines().skip(1).any(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let flags = cols
            .get(3)
            .and_then(|f| u32::from_str_radix(f, 16).ok())
            .unwrap_or(0);
        cols.get(1) == Some(&"00000000")
            && cols.get(7) == Some(&"00000000")
            && flags & ROUTE_UP != 0
            && flags & ROUTE_REJECT == 0
    })
}

/// Whether `/proc/net/ipv6_route` holds a default route that is up and not on loopback.
///
/// Its columns are `dest prefix_len src src_len next_hop metric refcnt use flags iface`, with no
/// header.
#[cfg(target_os = "linux")]
fn has_default_v6(table: &str) -> bool {
    table.lines().any(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let flags = cols
            .get(8)
            .and_then(|f| u32::from_str_radix(f, 16).ok())
            .unwrap_or(0);
        cols.first()
            .is_some_and(|dest| dest.bytes().all(|b| b == b'0'))
            && cols.get(1) == Some(&"00")
            && cols.get(9).is_some_and(|iface| *iface != "lo")
            && flags & ROUTE_UP != 0
            && flags & ROUTE_REJECT == 0
    })
}
