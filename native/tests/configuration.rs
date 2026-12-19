use freedrive::{
    config::{
        CachePreset, Config, Paths, WindowState, apply_cache_preset, default_mount_parameters,
        import_netmount, infer_cache_preset, load, normalize_mount_parameters, save,
        verify_password,
    },
    platform::{ScreenRect, resolve_window_geometry_in_bounds},
};
use serde_json::json;
use std::fs;

#[test]
fn saved_unknown_settings_survive_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().to_owned()).unwrap();
    fs::write(paths.config(), serde_json::to_vec(&json!({
        "settings":{"themeMode":"dark","futureOption":{"x":7}},
        "framework":{"rclone":{"user":"u","password":"p"},"openlist":{"user":"admin","password":"p"}},
        "unknownTop":[1,2,3]
    })).unwrap()).unwrap();
    let mut config = load(&paths).unwrap();
    config.settings.theme_mode = "light".into();
    save(&paths, &config).unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.config()).unwrap()).unwrap();
    assert_eq!(raw["settings"]["futureOption"]["x"], 7);
    assert_eq!(raw["unknownTop"], json!([1, 2, 3]));
    assert_eq!(load(&paths).unwrap().settings.theme_mode, "light");
}

#[test]
fn invalid_config_is_reported_and_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().to_owned()).unwrap();
    fs::write(paths.config(), b"{broken").unwrap();
    assert!(load(&paths).is_err());
    assert_eq!(fs::read(paths.config()).unwrap(), b"{broken");
}

#[test]
fn imports_config_and_live_sqlite_without_touching_source() {
    let old = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    fs::create_dir_all(old.path().join("openlist/data")).unwrap();
    let config = Config::default();
    let bytes = serde_json::to_vec(&config).unwrap();
    fs::write(old.path().join("config.json"), &bytes).unwrap();
    fs::write(old.path().join("rclone.conf"), "[remote]\ntype = local\n").unwrap();
    fs::write(
        old.path().join("openlist/config.json"),
        r#"{"database":{"db_file":"data/data.db"}}"#,
    )
    .unwrap();
    let db = rusqlite::Connection::open(old.path().join("openlist/data/data.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE storage(name TEXT); INSERT INTO storage VALUES('中文网盘');").unwrap();
    let paths = Paths::at(target.path().join("new")).unwrap();
    import_netmount(old.path(), &paths).unwrap();
    assert_eq!(fs::read(old.path().join("config.json")).unwrap(), bytes);
    let copied = rusqlite::Connection::open(paths.data.join("openlist/data/data.db")).unwrap();
    let name: String = copied
        .query_row("SELECT name FROM storage", [], |row| row.get(0))
        .unwrap();
    assert_eq!(name, "中文网盘");
    assert!(paths.data.join("rclone.conf").is_file());
    assert!(import_netmount(old.path(), &paths).is_err());
}

#[test]
fn legacy_passwords_include_utf16_and_negative_hashes() {
    assert!(verify_password("abc", "22ci"));
    assert!(!verify_password("wrong", "22ci"));
    let encoded = freedrive::config::password_hash("中文🔒");
    assert!(verify_password("中文🔒", &encoded));
    assert!(!verify_password("中文", &encoded));
}

#[test]
fn old_backup_absolute_database_path_uses_the_archived_database() {
    let old = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    fs::create_dir_all(old.path().join("openlist/data")).unwrap();
    fs::write(old.path().join("config.json"), "{}").unwrap();
    fs::write(old.path().join("openlist/config.json"),serde_json::to_vec(&json!({"database":{"type":"sqlite3","db_file":target.path().join("unavailable-profile/data.db")}})).unwrap()).unwrap();
    let db = rusqlite::Connection::open(old.path().join("openlist/data/data.db")).unwrap();
    db.execute_batch("CREATE TABLE storage(name TEXT); INSERT INTO storage VALUES('archive');")
        .unwrap();
    drop(db);
    let paths = Paths::at(target.path().join("restored")).unwrap();
    import_netmount(old.path(), &paths).unwrap();
    let db = rusqlite::Connection::open(paths.data.join("openlist/data/data.db")).unwrap();
    let value: String = db
        .query_row("SELECT name FROM storage", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, "archive");
}

#[test]
fn window_geometry_centers_when_unsaved_and_remembers_valid_user_bounds() {
    let work_area = ScreenRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    let centered = resolve_window_geometry_in_bounds(
        &WindowState::default(),
        (1120.0, 760.0),
        (960.0, 640.0),
        Some(work_area),
        Some(work_area),
    );
    assert_eq!(centered.width, 1120.0);
    assert_eq!(centered.height, 760.0);
    assert_eq!(centered.x, Some(400.0));
    assert_eq!(centered.y, Some(124.0));

    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().to_owned()).unwrap();
    let mut config = Config::default();
    config.settings.window = WindowState {
        x: Some(260.0),
        y: Some(140.0),
        width: Some(1280.0),
        height: Some(820.0),
        maximized: false,
    };
    save(&paths, &config).unwrap();
    let reloaded = load(&paths).unwrap();
    let restored = resolve_window_geometry_in_bounds(
        &reloaded.settings.window,
        (1120.0, 760.0),
        (960.0, 640.0),
        Some(work_area),
        Some(work_area),
    );
    assert_eq!(restored.x, Some(260.0));
    assert_eq!(restored.y, Some(140.0));
    assert_eq!(restored.width, 1280.0);
    assert_eq!(restored.height, 820.0);

    // Off-screen coordinates (disconnected monitor or Win32 minimized -32000) re-center cleanly.
    for invalid in [
        WindowState {
            x: Some(4000.0),
            y: Some(100.0),
            width: Some(1120.0),
            height: Some(760.0),
            maximized: false,
        },
        WindowState {
            x: Some(-32000.0),
            y: Some(-32000.0),
            width: Some(1120.0),
            height: Some(760.0),
            maximized: false,
        },
    ] {
        let fallback = resolve_window_geometry_in_bounds(
            &invalid,
            (1120.0, 760.0),
            (960.0, 640.0),
            Some(work_area),
            Some(work_area),
        );
        assert_eq!(fallback.x, Some(400.0));
        assert_eq!(fallback.y, Some(124.0));
    }
}

#[test]
fn mount_cache_presets_match_upstream_netmount_and_normalize_legacy_modes() {
    let mut params = default_mount_parameters();
    assert_eq!(infer_cache_preset(&params), CachePreset::Balanced);

    apply_cache_preset(&mut params, CachePreset::Performance);
    assert_eq!(params["vfsOpt"]["CacheMode"], "full");
    assert_eq!(params["vfsOpt"]["CacheMaxSize"], 21_474_836_480_i64);
    assert_eq!(params["vfsOpt"]["ReadAhead"], 134_217_728_i64);
    assert_eq!(infer_cache_preset(&params), CachePreset::Performance);

    apply_cache_preset(&mut params, CachePreset::LowDisk);
    assert_eq!(params["vfsOpt"]["CacheMode"], "minimal");
    assert_eq!(params["vfsOpt"]["CacheMaxSize"], 1_073_741_824_i64);
    assert_eq!(infer_cache_preset(&params), CachePreset::LowDisk);

    apply_cache_preset(&mut params, CachePreset::Compatibility);
    assert_eq!(params["vfsOpt"]["CacheMode"], "off");
    assert_eq!(infer_cache_preset(&params), CachePreset::Compatibility);

    let migrated = normalize_mount_parameters(&json!({"vfsOpt":{"CacheMode":3}}));
    assert_eq!(migrated["vfsOpt"]["CacheMode"], "full");
    assert!(migrated["mountOpt"]["AsyncRead"].as_bool().unwrap());
}
