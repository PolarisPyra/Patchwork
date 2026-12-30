use patchwork_domain::capability::{Capabilities, CapabilityVersion, Features};
use patchwork_domain::device::{CodeGrant, Device, DeviceAbout, PairedDevice};
use rusqlite::{Connection, OptionalExtension, Row, params};

macro_rules! columns {
    () => {
        "id, name, platform, scopes, created_at, last_seen_at, token_hint, model, os, app_version, cap_current, cap_min, cap_features, network, network_url"
    };
}
pub const SEEN_EVERY_MS: i64 = 60_000;

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn add_device(
    conn: &Connection,
    paired: &PairedDevice,
    token_hash: &str,
) -> rusqlite::Result<()> {
    let d = &paired.device;
    let cap_current = d.capabilities.map(|c| i64::from(c.current.number()));
    let cap_min = d.capabilities.map(|c| i64::from(c.min.number()));
    let cap_features = d.capabilities.map(|c| c.features.bits().cast_signed());
    conn.execute("INSERT INTO devices (id, name, platform, scopes, token_hash, token_hint, created_at, last_seen_at, model, os, app_version, cap_current, cap_min, cap_features, network, network_url) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)", params![d.id, d.name, d.platform, serde_json::to_string(&d.scopes).unwrap_or_else(|_| "[]".into()), token_hash, paired.token_hint, d.created_at_ms, d.last_seen_ms, d.about.model, d.about.os, d.about.app_version, cap_current, cap_min, cap_features, d.network, d.network_url])?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn update_device(
    conn: &Connection,
    id: &str,
    name: Option<&str>,
    scopes: Option<&[String]>,
) -> rusqlite::Result<()> {
    if name.is_none() && scopes.is_none() {
        return Ok(());
    }
    let scopes = scopes.map(|scopes| serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into()));
    conn.execute(
        "UPDATE devices SET name = COALESCE(?2, name), scopes = COALESCE(?3, scopes) WHERE id = ?1",
        params![id, name, scopes],
    )?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn remove_device(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM devices WHERE id = ?1", [id])? > 0)
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn touch_device(conn: &Connection, id: &str, now_ms: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE devices SET last_seen_at = ?1 WHERE id = ?2 AND (last_seen_at IS NULL OR last_seen_at < ?1 - ?3)", params![now_ms, id, SEEN_EVERY_MS])?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn describe_device(conn: &Connection, id: &str, about: &DeviceAbout) -> rusqlite::Result<()> {
    conn.execute("UPDATE devices SET model = COALESCE(?2, model), os = COALESCE(?3, os), app_version = COALESCE(?4, app_version) WHERE id = ?1", params![id, about.model, about.os, about.app_version])?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn set_device_capabilities(
    conn: &Connection,
    id: &str,
    caps: Capabilities,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE devices SET cap_current = ?2, cap_min = ?3, cap_features = ?4 WHERE id = ?1",
        params![
            id,
            i64::from(caps.current.number()),
            i64::from(caps.min.number()),
            caps.features.bits().cast_signed()
        ],
    )?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn set_device_network(
    conn: &Connection,
    id: &str,
    network: Option<&str>,
    network_url: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE devices SET network = COALESCE(?2, network), network_url = COALESCE(?3, network_url) WHERE id = ?1",
        params![id, network, network_url],
    )?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn add_pair_code(
    conn: &mut Connection,
    code: &str,
    scopes: &[String],
    name: Option<&str>,
    network: Option<(&str, &str)>,
    expires_at_ms: i64,
    now_ms: i64,
) -> rusqlite::Result<()> {
    let (net_name, net_url) = network.unzip();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM pair_codes WHERE expires_at <= ?1", [now_ms])?;
    tx.execute("INSERT INTO pair_codes (code, scopes, name, network, network_url, expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (code) DO UPDATE SET scopes = excluded.scopes, name = excluded.name, network = excluded.network, network_url = excluded.network_url, expires_at = excluded.expires_at", params![code, serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into()), name, net_name, net_url, expires_at_ms])?;
    tx.commit()
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn set_pair_code_network(
    conn: &Connection,
    code: &str,
    network: Option<&str>,
    network_url: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE pair_codes SET network = ?2, network_url = ?3 WHERE code = ?1",
        params![code, network, network_url],
    )?;
    Ok(())
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn take_pair_code(
    conn: &mut Connection,
    code: &str,
    now_ms: i64,
) -> rusqlite::Result<Option<CodeGrant>> {
    let tx = conn.transaction()?;
    let found: Option<(CodeGrant, i64)> = tx
        .query_row(
            "SELECT scopes, name, network, network_url, expires_at FROM pair_codes WHERE code = ?1",
            [code],
            |r| {
                let scopes: String = r.get(0)?;
                Ok((
                    CodeGrant {
                        scopes: serde_json::from_str(&scopes).unwrap_or_default(),
                        name: r.get(1)?,
                        network: r.get(2)?,
                        network_url: r.get(3)?,
                    },
                    r.get(4)?,
                ))
            },
        )
        .optional()?;
    tx.execute("DELETE FROM pair_codes WHERE code = ?1", [code])?;
    tx.commit()?;
    Ok(found
        .filter(|(_, expires_at)| *expires_at > now_ms)
        .map(|(grant, _)| grant))
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn paired_devices(conn: &Connection) -> rusqlite::Result<Vec<PairedDevice>> {
    let mut stmt = conn.prepare(concat!(
        "SELECT ",
        columns!(),
        " FROM devices ORDER BY created_at DESC, id"
    ))?;
    let rows = stmt.query_map([], device)?;
    rows.collect()
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn device_by_token_hash(
    conn: &Connection,
    token_hash: &str,
) -> rusqlite::Result<Option<PairedDevice>> {
    conn.query_row(
        concat!("SELECT ", columns!(), " FROM devices WHERE token_hash = ?1"),
        [token_hash],
        device,
    )
    .optional()
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn paired_device(conn: &Connection, id: &str) -> rusqlite::Result<Option<PairedDevice>> {
    conn.query_row(
        concat!("SELECT ", columns!(), " FROM devices WHERE id = ?1"),
        [id],
        device,
    )
    .optional()
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn device_scopes(conn: &Connection, id: &str) -> rusqlite::Result<Option<Vec<String>>> {
    conn.prepare_cached("SELECT scopes FROM devices WHERE id = ?1")?
        .query_row([id], |row| {
            let raw = row.get::<_, String>(0)?;
            Ok(serde_json::from_str(&raw).unwrap_or_default())
        })
        .optional()
}

#[expect(
    clippy::missing_errors_doc,
    reason = "project rules prohibit new code comments"
)]
pub fn device(row: &Row<'_>) -> rusqlite::Result<PairedDevice> {
    let cap_current: Option<i64> = row.get(10)?;
    let cap_min: Option<i64> = row.get(11)?;
    let cap_features: Option<i64> = row.get(12)?;
    let capabilities = cap_current.and_then(|current| {
        let current = u32::try_from(current).ok()?;
        let min = cap_min.and_then(|m| u32::try_from(m).ok()).unwrap_or(0);
        let features = cap_features
            .map(i64::cast_unsigned)
            .map_or(Features::EMPTY, Features::from_bits);
        Some(Capabilities {
            current: CapabilityVersion(current),
            min: CapabilityVersion(min),
            features,
        })
    });
    Ok(PairedDevice {
        device: Device {
            id: row.get(0)?,
            name: row.get(1)?,
            platform: row.get(2)?,
            // Scopes that cannot be read grant nothing, rather than everything.
            scopes: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
            created_at_ms: row.get(4)?,
            last_seen_ms: row.get(5)?,
            about: DeviceAbout {
                model: row.get(7)?,
                os: row.get(8)?,
                app_version: row.get(9)?,
            },
            capabilities,
            network: row.get(13)?,
            network_url: row.get(14)?,
        },
        token_hint: row.get(6)?,
    })
}
