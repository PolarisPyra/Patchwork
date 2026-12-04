use patchwork_storage::devices::{
    add_pair_code, device, device_by_token_hash, paired_device, paired_devices, take_pair_code,
};
use patchwork_storage::migrations;
use rusqlite::Connection;

#[test]
fn device_insert_and_update_keep_pairing_data() -> Result<(), Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    migrations::run(&mut db)?;
    let paired = patchwork_model::device::PairedDevice {
        device: patchwork_model::device::Device {
            id: "one".into(),
            name: "phone".into(),
            platform: "android".into(),
            scopes: vec!["read".into()],
            created_at_ms: 12,
            last_seen_ms: None,
            about: patchwork_model::device::DeviceAbout::default(),
            capabilities: None,
        },
        token_hint: "hint".into(),
    };
    patchwork_storage::devices::add_device(&db, &paired, "hash")?;
    assert_eq!(device_by_token_hash(&db, "hash")?, Some(paired));
    patchwork_storage::devices::update_device(
        &db,
        "one",
        Some("renamed"),
        Some(&["write".into()]),
    )?;
    let changed = paired_device(&db, "one")?.ok_or("missing device")?;
    assert_eq!(changed.device.name, "renamed");
    assert_eq!(changed.device.scopes, ["write"]);
    assert_eq!(changed.token_hint, "hint");
    Ok(())
}

#[test]
fn device_updates_preserve_missing_details_and_throttle_seen_time()
-> Result<(), Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    migrations::run(&mut db)?;
    db.execute("INSERT INTO devices (id, name, platform, scopes, token_hash, token_hint, created_at, model) VALUES ('a', 'phone', 'android', '[]', 'hash', 'hint', 1, 'model')", [])?;
    patchwork_storage::devices::touch_device(&db, "a", 100_000)?;
    patchwork_storage::devices::touch_device(&db, "a", 100_001)?;
    patchwork_storage::devices::describe_device(
        &db,
        "a",
        &patchwork_model::device::DeviceAbout {
            os: Some("Android".into()),
            ..Default::default()
        },
    )?;
    let device = paired_device(&db, "a")?.ok_or("missing device")?;
    assert_eq!(device.device.last_seen_ms, Some(100_000));
    assert_eq!(device.device.about.model.as_deref(), Some("model"));
    assert_eq!(device.device.about.os.as_deref(), Some("Android"));
    assert!(patchwork_storage::devices::remove_device(&db, "a")?);
    assert!(!patchwork_storage::devices::remove_device(&db, "a")?);
    Ok(())
}

#[test]
fn pairing_codes_expire_and_can_only_be_used_once() -> Result<(), Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    migrations::run(&mut db)?;
    let scopes = vec!["read".to_string()];
    add_pair_code(&mut db, "valid", &scopes, Some("phone"), 100, 10)?;
    assert_eq!(
        take_pair_code(&mut db, "valid", 99)?,
        Some((scopes.clone(), Some("phone".into())))
    );
    assert_eq!(take_pair_code(&mut db, "valid", 99)?, None);
    add_pair_code(&mut db, "expired", &scopes, None, 100, 10)?;
    assert_eq!(take_pair_code(&mut db, "expired", 100)?, None);
    assert_eq!(take_pair_code(&mut db, "expired", 10)?, None);
    Ok(())
}

#[test]
fn invalid_scopes_do_not_grant_permissions() -> rusqlite::Result<()> {
    let db = Connection::open_in_memory()?;
    let paired = db.query_row(
        "SELECT 'id', 'name', 'android', 'invalid', 1, NULL, 'hint', NULL, NULL, NULL, NULL, NULL, NULL",
        [],
        device,
    )?;
    assert!(paired.device.scopes.is_empty());
    assert_eq!(paired.token_hint, "hint");
    Ok(())
}

#[test]
fn lookups_find_devices_and_keep_newest_first() -> Result<(), Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    migrations::run(&mut db)?;
    db.execute("INSERT INTO devices (id, name, platform, scopes, token_hash, token_hint, created_at) VALUES ('a', 'old', 'android', '[]', 'hash-a', 'a', 1)", [])?;
    db.execute("INSERT INTO devices (id, name, platform, scopes, token_hash, token_hint, created_at) VALUES ('b', 'new', 'android', '[]', 'hash-b', 'b', 2)", [])?;
    let devices = paired_devices(&db)?;
    assert_eq!(
        devices
            .iter()
            .map(|d| d.device.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert_eq!(
        paired_device(&db, "a")?.map(|d| d.device.name),
        Some("old".into())
    );
    assert_eq!(
        device_by_token_hash(&db, "hash-b")?.map(|d| d.device.name),
        Some("new".into())
    );
    assert!(paired_device(&db, "missing")?.is_none());
    Ok(())
}
