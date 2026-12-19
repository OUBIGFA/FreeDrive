use freedrive::{
    backup,
    config::{self, Config, Paths},
};
use std::{fs, io::Write};

#[test]
fn backup_roundtrip_keeps_configuration_and_excludes_runtime_files() {
    let source = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let restored = tempfile::tempdir().unwrap();
    let paths = Paths::at(source.path().into()).unwrap();
    config::save(&paths, &Config::default()).unwrap();
    fs::write(source.path().join("rclone.conf"), "[disk]\ntype=local\n").unwrap();
    fs::write(source.path().join("private-runtime.log"), "runtime").unwrap();
    let archive = out.path().join("backup.zip");
    backup::export_zip(&paths, &archive).unwrap();
    backup::unpack_zip(&archive, restored.path()).unwrap();
    assert!(restored.path().join("config.json").is_file());
    assert!(!restored.path().join("private-runtime.log").exists());
    assert_eq!(
        fs::read(restored.path().join("rclone.conf")).unwrap(),
        fs::read(source.path().join("rclone.conf")).unwrap()
    );
}

#[test]
fn archive_traversal_and_duplicate_entries_are_rejected() {
    for names in [
        vec!["../outside.txt"],
        vec!["config.json", "./config.json"],
        vec!["C:/config.json"],
        vec!["openlist/../../outside"],
    ] {
        let out = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let path = out.path().join("bad.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for name in names {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"{}").unwrap();
            }
            zip.finish().unwrap();
        }
        assert!(backup::unpack_zip(&path, dest.path()).is_err());
    }
}

#[test]
fn diagnostic_export_omits_credentials_and_sensitive_lines() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().into()).unwrap();
    let config = Config::default();
    fs::create_dir(paths.logs(&config)).unwrap();
    fs::write(
        paths.logs(&config).join("rclone.log"),
        format!(
            "ready\npassword={}\naccess_token=some-value\n",
            config.framework.rclone.password
        ),
    )
    .unwrap();
    let out = dir.path().join("diagnostics.json");
    backup::diagnostics(&paths, &config, &out).unwrap();
    let text = fs::read_to_string(out).unwrap();
    assert!(text.contains("ready"));
    assert!(!text.contains(&config.framework.rclone.password));
    assert!(!text.contains("some-value"));
}
