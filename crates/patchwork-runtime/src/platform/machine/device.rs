//! What kind of computer a machine is, a desktop or a laptop, read from what its system reports
//! about its case and battery.

use crate::platform::files::browse::Machine;

/// What kind of computer a machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Desktop,
    Laptop,
    /// A server, a virtual machine, or a machine that could not be reached or did not say.
    Other,
}

/// What kind of computer `machine` is: this computer read here, an SSH host asked over SSH.
///
/// Reaching a host can take a while, so call this off the UI thread.
#[must_use]
pub fn kind(machine: &Machine) -> Kind {
    // This computer does not change kind while Patchwork runs, so it is asked once.
    static LOCAL: std::sync::OnceLock<Kind> = std::sync::OnceLock::new();
    if !machine.local {
        return crate::platform::ssh::kind(&machine.name).unwrap_or_else(|e| {
            log::warn!(host:% = machine.name, error:% = e; "could not tell what {{host}} is: {{error}}");
            Kind::Other
        });
    }
    *LOCAL.get_or_init(local)
}

/// What kind of computer this one is.
fn local() -> Kind {
    #[cfg(windows)]
    {
        win::kind()
    }
    #[cfg(target_os = "linux")]
    {
        let chassis = std::fs::read_to_string("/sys/class/dmi/id/chassis_type").unwrap_or_default();
        let supplies = std::fs::read_dir("/sys/class/power_supply")
            .map(|dir| {
                dir.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        from_linux(&format!("{chassis}\n{supplies}"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let said = std::process::Command::new("pmset")
            .args(["-g", "batt"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        from_pmset(&said)
    }
}

/// This Windows computer's kind, read from the firmware's SMBIOS table and its battery.
///
/// Asking WMI through PowerShell took seconds on a slow laptop, before the window could show
/// which kind of machine it is.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "Windows reports the firmware table and the battery only through its C API"
)]
mod win {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{FIRMWARE_TABLE_PROVIDER, GetSystemFirmwareTable};

    use super::{Kind, chassis_from_smbios, from_chassis};

    /// The raw SMBIOS provider, `'RSMB'`.
    const RSMB: FIRMWARE_TABLE_PROVIDER = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    /// `BatteryFlag` when the system has no battery, and when it cannot tell.
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;

    pub(super) fn kind() -> Kind {
        let by_case = smbios()
            .and_then(|raw| chassis_from_smbios(&raw))
            .map_or(Kind::Other, |chassis| from_chassis(&chassis.to_string()));
        if by_case != Kind::Other {
            return by_case;
        }
        // A case that does not say, with a battery, is a laptop.
        let mut power = SYSTEM_POWER_STATUS::default();
        // SAFETY: `power` is a valid, writable SYSTEM_POWER_STATUS for the call's duration.
        let read = unsafe { GetSystemPowerStatus(&raw mut power) }.is_ok();
        if read && !matches!(power.BatteryFlag, NO_BATTERY | UNKNOWN) {
            Kind::Laptop
        } else {
            Kind::Other
        }
    }

    /// The raw SMBIOS data, as `GetSystemFirmwareTable` gives it.
    fn smbios() -> Option<Vec<u8>> {
        // SAFETY: with no buffer the call only reports the size the table needs.
        let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0_u8; usize::try_from(size).ok()?];
        // SAFETY: `buffer` is writable and as long as the size passed with it.
        let wrote = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut buffer)) };
        let wrote = usize::try_from(wrote).ok()?;
        (wrote > 0 && wrote <= buffer.len()).then(|| {
            buffer.truncate(wrote);
            buffer
        })
    }
}

/// The chassis type in raw SMBIOS data, as Windows' `GetSystemFirmwareTable('RSMB')` returns it.
///
/// The data is an 8-byte header, then the structures. The System Enclosure (type 3) holds the
/// chassis type in the low seven bits of its byte 5.
#[must_use]
pub fn chassis_from_smbios(raw: &[u8]) -> Option<u32> {
    let length = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?);
    let end = 8_usize
        .checked_add(usize::try_from(length).ok()?)?
        .min(raw.len());
    let table = raw.get(8..end)?;
    let mut at = 0;
    while at + 4 <= table.len() {
        let (kind, formatted) = (table[at], usize::from(table[at + 1]));
        if formatted < 4 {
            return None;
        }
        if kind == 3 && formatted > 5 {
            return table.get(at + 5).map(|chassis| u32::from(chassis & 0x7f));
        }
        if kind == 127 {
            return None;
        }
        // The strings follow the formatted area and end with two zero bytes.
        let strings = at + formatted;
        let tail = table.get(strings..)?;
        let gap = tail.windows(2).position(|pair| pair == [0, 0])?;
        at = strings + gap + 2;
    }
    None
}

/// Forgets what the SSH host `machine` said about itself, so [`kind`] asks it again.
pub fn forget(machine: &Machine) {
    if !machine.local {
        crate::platform::ssh::forget(&machine.name);
    }
}

/// The PowerShell line that prints a Windows machine's chassis types, one per line.
pub const WINDOWS_QUERY: &str = "(Get-CimInstance Win32_SystemEnclosure).ChassisTypes";

/// The kind a list of SMBIOS chassis types names, from the first one that says.
#[must_use]
pub fn from_chassis(said: &str) -> Kind {
    said.split_whitespace()
        .filter_map(|word| word.parse::<u32>().ok())
        .map(|chassis| match chassis {
            // Desktop, low-profile desktop, pizza box, mini tower, tower, all in one, space-saving,
            // lunch box, mini PC and stick PC.
            3..=7 | 13 | 15 | 16 | 35 | 36 => Kind::Desktop,
            // Portable, laptop, notebook, hand held, sub notebook, tablet, convertible and
            // detachable.
            8..=11 | 14 | 30..=32 => Kind::Laptop,
            _ => Kind::Other,
        })
        .find(|kind| *kind != Kind::Other)
        .unwrap_or(Kind::Other)
}

/// A Linux machine's kind from its chassis type, then the names in `/sys/class/power_supply`:
/// a machine whose case does not say but that has a battery is a laptop.
#[must_use]
pub fn from_linux(said: &str) -> Kind {
    let mut lines = said.lines();
    match from_chassis(lines.next().unwrap_or_default()) {
        Kind::Other if lines.any(|l| l.trim().starts_with("BAT")) => Kind::Laptop,
        kind => kind,
    }
}

/// A Mac's kind from `pmset -g batt`, which names an internal battery only on a laptop.
#[must_use]
pub fn from_pmset(said: &str) -> Kind {
    if said.contains("InternalBattery") {
        Kind::Laptop
    } else if said.trim().is_empty() {
        Kind::Other
    } else {
        Kind::Desktop
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, chassis_from_smbios, from_chassis};

    /// Raw SMBIOS as Windows returns it: the 8-byte header, then `table`.
    fn raw(table: &[u8]) -> Vec<u8> {
        let mut out = vec![0, 3, 4, 0];
        out.extend_from_slice(&u32::try_from(table.len()).unwrap_or_default().to_le_bytes());
        out.extend_from_slice(table);
        out
    }

    #[test]
    fn finds_the_chassis_after_other_structures() {
        let table = [
            // Type 0 (BIOS), 4 formatted bytes, one string "A".
            0,
            4,
            0,
            0,
            b'A',
            0,
            0,
            // Type 3 (enclosure), 6 formatted bytes, chassis 10 (notebook) with the lock bit, no strings.
            3,
            6,
            1,
            0,
            1,
            0x80 | 0x0a,
            0,
            0,
            127,
            4,
            2,
            0,
            0,
            0,
        ];
        let chassis = chassis_from_smbios(&raw(&table));
        assert_eq!(chassis, Some(10));
        assert_eq!(
            from_chassis(&chassis.unwrap_or_default().to_string()),
            Kind::Laptop
        );
    }

    #[test]
    fn a_table_without_an_enclosure_says_nothing() {
        let table = [0, 4, 0, 0, 0, 0, 127, 4, 1, 0, 0, 0];
        assert_eq!(chassis_from_smbios(&raw(&table)), None);
        assert_eq!(chassis_from_smbios(&[1, 2, 3]), None);
        assert_eq!(chassis_from_smbios(&raw(&[3, 1, 0, 0])), None);
    }
}
