//! Explicit integration suite: uses only test data and owned helper processes.
use freedrive::{
    config::Paths,
    service::{Service, Storage},
    tasks::RemotePath,
};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires verified Rclone/OpenList binaries in FREEDRIVE_TEST_COMPONENTS"]
fn actual_sidecars_create_list_copy_and_stop() {
    let binaries = PathBuf::from(
        std::env::var_os("FREEDRIVE_TEST_COMPONENTS").expect("set FREEDRIVE_TEST_COMPONENTS"),
    );
    let data = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let mut service = Service::new(Paths::at(data.path().into()).unwrap(), binaries).unwrap();
    service.start().unwrap();
    assert!(service.snapshot.rclone_online);
    assert!(
        service.snapshot.openlist_online,
        "{:?}",
        service.snapshot.errors
    );
    let storage = Storage {
        name: "测试存储".into(),
        engine: "rclone".into(),
        kind: "alias".into(),
        id: None,
        status: String::new(),
    };
    service
        .save_storage(
            &storage,
            json!({"remote":files.path().to_string_lossy()}),
            false,
        )
        .unwrap();
    service.mkdir(&storage.name, "目录").unwrap();
    fs::write(files.path().join("目录/中文.txt"), "FreeDrive 原生传输").unwrap();
    let list = service.files(&storage.name, "目录").unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "中文.txt");
    let source = service.remote(&storage.name, "目录/中文.txt").unwrap();
    let target = RemotePath::storage(&storage.name, "copy/", false).unwrap();
    let id = service
        .transfer("copy", &source, &target, &json!({}))
        .unwrap();
    let start = Instant::now();
    loop {
        let job = service.rc("job/status", json!({"jobid":id})).unwrap();
        if job["finished"] == true {
            assert_eq!(job["success"], true, "{job}");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        fs::read_to_string(files.path().join("copy/中文.txt")).unwrap(),
        "FreeDrive 原生传输"
    );
    let ol = service.providers("openlist").unwrap();
    assert!(ol.is_object() || ol.is_array());
    let local = Storage {
        name: "OpenList本地".into(),
        engine: "openlist".into(),
        kind: "Local".into(),
        id: None,
        status: String::new(),
    };
    service.save_storage(&local,json!({"addition":{"root_folder_path":files.path().to_string_lossy()},"cache_expiration":0,"webdav_policy":"native_proxy"}),false).unwrap();
    let through_bridge = service.files(&local.name, "copy").unwrap();
    assert!(through_bridge.iter().any(|f| f.name == "中文.txt"));
    let stored = service
        .snapshot
        .storages
        .iter()
        .find(|s| s.name == local.name)
        .unwrap()
        .clone();
    service.delete_storage(&stored).unwrap();
    let webdav = Storage {
        name: "credentials".into(),
        engine: "rclone".into(),
        kind: "webdav".into(),
        id: None,
        status: String::new(),
    };
    service.save_storage(&webdav,json!({"url":"http://127.0.0.1:1","vendor":"other","user":"test","pass":"Test-password-For-Regression"}),false).unwrap();
    let before = service.storage_params(&webdav).unwrap();
    assert!(
        service
            .save_storage(&webdav, json!({"url":"http://127.0.0.1:3"}), false)
            .is_err()
    );
    assert_eq!(
        service.storage_params(&webdav).unwrap()["pass"],
        before["pass"]
    );
    let mut edited = before.clone();
    edited["url"] = json!("http://127.0.0.1:2");
    service.save_storage(&webdav, edited.clone(), true).unwrap();
    assert_eq!(
        service.storage_params(&webdav).unwrap()["pass"],
        before["pass"]
    );
    let renamed = Storage {
        name: "credentials-renamed".into(),
        ..webdav.clone()
    };
    service
        .rename_storage(&webdav.name, &renamed, edited)
        .unwrap();
    assert_eq!(
        service.storage_params(&renamed).unwrap()["pass"],
        before["pass"]
    );
    service.delete_storage(&renamed).unwrap();
    let task = freedrive::config::Task {
        name: "scheduled-copy".into(),
        source: freedrive::config::TaskPath {
            storage_name: storage.name.clone(),
            path: "目录/中文.txt".into(),
            ..Default::default()
        },
        target: freedrive::config::TaskPath {
            storage_name: storage.name.clone(),
            path: "scheduled/".into(),
            ..Default::default()
        },
        run: json!({"mode":"disposable"}),
        ..Default::default()
    };
    service.save_task(task, None).unwrap();
    let start = Instant::now();
    loop {
        service.tick();
        if !service
            .config
            .task
            .iter()
            .find(|t| t.name == "scheduled-copy")
            .unwrap()
            .enable
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        fs::read_to_string(files.path().join("scheduled/中文.txt")).unwrap(),
        "FreeDrive 原生传输"
    );
    service.delete_task("scheduled-copy").unwrap();
    service.delete_storage(&storage).unwrap();
    assert!(
        service
            .snapshot
            .storages
            .iter()
            .all(|s| s.name != "测试存储")
    );
    service.shutdown().unwrap();
    assert!(!service.snapshot.rclone_online && !service.snapshot.openlist_online);
}

#[test]
#[ignore = "requires verified components and WinFsp; mounts only a fresh test directory"]
fn actual_mount_reads_fixture_and_unmounts() {
    assert!(freedrive::platform::winfsp_available(), "WinFsp required");
    let binaries = PathBuf::from(std::env::var_os("FREEDRIVE_TEST_COMPONENTS").unwrap());
    let data = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let targets = tempfile::tempdir().unwrap();
    fs::write(files.path().join("挂载测试.txt"), "mounted fixture").unwrap();
    let mut service = Service::new(Paths::at(data.path().into()).unwrap(), binaries).unwrap();
    service.start().unwrap();
    let storage = Storage {
        name: "mount-test".into(),
        engine: "rclone".into(),
        kind: "alias".into(),
        id: None,
        status: String::new(),
    };
    service
        .save_storage(
            &storage,
            json!({"remote":files.path().to_string_lossy()}),
            false,
        )
        .unwrap();
    let mount_path = targets.path().join("mount");
    let mount = freedrive::config::Mount {
        storage_name: storage.name,
        mount_path: mount_path.to_string_lossy().into(),
        ..Default::default()
    };
    service.mount(&mount).unwrap();
    assert_eq!(
        fs::read_to_string(mount_path.join("挂载测试.txt")).unwrap(),
        "mounted fixture"
    );
    service.unmount(&mount.mount_path).unwrap();
    let mounts = service.rc("mount/listmounts", json!({})).unwrap();
    assert!(
        mounts["mountPoints"].as_array().unwrap().is_empty(),
        "{mounts}"
    );
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires verified Rclone/OpenList binaries in FREEDRIVE_TEST_COMPONENTS"]
fn actual_idle_service_reports_zero_jobs_and_generic_webdav_bisync_works() {
    let binaries = PathBuf::from(
        std::env::var_os("FREEDRIVE_TEST_COMPONENTS").expect("set FREEDRIVE_TEST_COMPONENTS"),
    );
    let data = tempfile::tempdir().unwrap();
    let local_sync = tempfile::tempdir().unwrap();
    let remote_root = tempfile::tempdir().unwrap();
    fs::create_dir_all(remote_root.path().join("sync-box")).unwrap();

    let mut service =
        Service::new(Paths::at(data.path().into()).unwrap(), binaries.clone()).unwrap();
    service.start().unwrap();
    assert!(
        service.snapshot.rclone_version.starts_with("v1.76"),
        "unexpected rclone version: {}",
        service.snapshot.rclone_version
    );

    // Repeated idle ticks must never fabricate completed transfer jobs.
    for _ in 0..8 {
        service.tick();
        assert!(
            service.snapshot.jobs.is_empty(),
            "idle service must have zero tracked jobs, found: {:?}",
            service.snapshot.jobs
        );
    }

    // Start a real generic WebDAV server backed by a temporary directory.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let rclone_bin = binaries.join(format!("rclone{}", std::env::consts::EXE_SUFFIX));
    let dav_log = data.path().join("webdav-server.log");
    let _dav_server = freedrive::process::Helper::start(
        &rclone_bin,
        &[
            "serve".into(),
            "webdav".into(),
            remote_root.path().to_string_lossy().into_owned(),
            format!("--addr=127.0.0.1:{port}"),
            "--user=davuser".into(),
            "--pass=davpass".into(),
            "--dir-cache-time=10ms".into(),
        ],
        remote_root.path(),
        &dav_log,
    )
    .unwrap();
    let dav_url = format!("http://127.0.0.1:{port}/");
    let wait_start = Instant::now();
    loop {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        assert!(
            wait_start.elapsed() < Duration::from_secs(10),
            "webdav test server did not listen"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let webdav = Storage {
        name: "通用WebDAV".into(),
        engine: "rclone".into(),
        kind: "webdav".into(),
        id: None,
        status: String::new(),
    };
    let webdav_params = json!({
        "url": dav_url,
        "vendor": "other",
        "user": "davuser",
        "pass": "davpass"
    });
    let probe = service
        .test_storage(&webdav, webdav_params.clone(), false)
        .unwrap();
    assert_eq!(probe["ok"], true, "{probe}");

    service.save_storage(&webdav, webdav_params, false).unwrap();

    fs::write(local_sync.path().join("local-init.txt"), "hello from local").unwrap();
    fs::write(
        remote_root.path().join("sync-box/remote-init.txt"),
        "hello from webdav",
    )
    .unwrap();

    let task = freedrive::config::Task {
        name: "webdav-bisync".into(),
        task_type: "bisync".into(),
        source: freedrive::config::TaskPath {
            storage_name: "@local".into(),
            path: local_sync.path().to_string_lossy().into_owned(),
            ..Default::default()
        },
        target: freedrive::config::TaskPath {
            storage_name: webdav.name.clone(),
            path: "/sync-box".into(),
            ..Default::default()
        },
        parameters: json!({
            "compare": "auto",
            "conflictMode": "keep_both",
            "skipTempFiles": true,
            "maxDelete": 50
        }),
        enable: true,
        run: json!({"mode": "manual"}),
        run_info: json!({}),
        ..Default::default()
    };
    service.save_task(task, None).unwrap();

    // First run automatically builds baseline without any CLI --resync step.
    service.run_task("webdav-bisync").unwrap();
    assert_eq!(service.snapshot.jobs.len(), 1);
    let start = Instant::now();
    loop {
        service.tick();
        if service.snapshot.jobs[0].finished {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "initial bisync timed out"
        );
        std::thread::sleep(Duration::from_millis(80));
    }
    let first_job = &service.snapshot.jobs[0];
    assert!(first_job.success, "initial bisync failed: {first_job:?}");
    assert_eq!(
        fs::read_to_string(local_sync.path().join("remote-init.txt")).unwrap(),
        "hello from webdav"
    );
    assert_eq!(
        fs::read_to_string(remote_root.path().join("sync-box/local-init.txt")).unwrap(),
        "hello from local"
    );

    // Second incremental run: new files on both sides + one deletion propagation.
    fs::write(local_sync.path().join("local-second.txt"), "local round 2").unwrap();
    fs::write(
        remote_root.path().join("sync-box/remote-second.txt"),
        "webdav round 2",
    )
    .unwrap();
    fs::remove_file(local_sync.path().join("remote-init.txt")).unwrap();

    service.run_task("webdav-bisync").unwrap();
    let start = Instant::now();
    loop {
        service.tick();
        if service.snapshot.jobs[0].finished {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "incremental bisync timed out"
        );
        std::thread::sleep(Duration::from_millis(80));
    }
    let second_job = &service.snapshot.jobs[0];
    assert!(
        second_job.success,
        "incremental bisync failed: {second_job:?}"
    );
    assert_eq!(
        fs::read_to_string(remote_root.path().join("sync-box/local-second.txt")).unwrap(),
        "local round 2"
    );
    assert_eq!(
        fs::read_to_string(local_sync.path().join("remote-second.txt")).unwrap(),
        "webdav round 2"
    );
    assert!(
        !remote_root.path().join("sync-box/remote-init.txt").exists(),
        "deletion should propagate to WebDAV"
    );

    service.clear_finished_jobs();
    assert!(service.snapshot.jobs.is_empty());

    // Regression: a single-file directory (e.g. archive/sample.zip) trips Rclone's
    // "all files were changed" safety abort on every normal update. FreeDrive must auto-retry
    // once with `force: true` while preserving baseline sync direction in both directions.
    let single_local = tempfile::tempdir().unwrap();
    fs::create_dir_all(remote_root.path().join("single-box")).unwrap();
    fs::write(single_local.path().join("sample.zip"), vec![b'a'; 128]).unwrap();
    let single_task = freedrive::config::Task {
        name: "single-file-bisync".into(),
        task_type: "bisync".into(),
        source: freedrive::config::TaskPath {
            storage_name: "@local".into(),
            path: single_local.path().to_string_lossy().into_owned(),
            ..Default::default()
        },
        target: freedrive::config::TaskPath {
            storage_name: webdav.name.clone(),
            path: "/single-box".into(),
            ..Default::default()
        },
        parameters: json!({
            "compare": "auto",
            "conflictMode": "newer",
            "skipTempFiles": true,
            "maxDelete": 50
        }),
        enable: true,
        run: json!({"mode": "manual"}),
        run_info: json!({}),
        ..Default::default()
    };
    service.save_task(single_task, None).unwrap();

    let wait_latest_job = |service: &mut Service, label: &str| {
        let start = Instant::now();
        loop {
            service.tick();
            if let Some(job) = service.snapshot.jobs.first()
                && job.finished
            {
                return job.clone();
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{label} timed out"
            );
            std::thread::sleep(Duration::from_millis(80));
        }
    };

    service.run_task("single-file-bisync").unwrap();
    let init_single = wait_latest_job(&mut service, "single-file initial bisync");
    assert!(
        init_single.success,
        "single-file initial bisync failed: {init_single:?}"
    );
    assert_eq!(
        fs::read(remote_root.path().join("single-box/sample.zip"))
            .unwrap()
            .len(),
        128
    );

    // Local side updates the sole file -> must auto-recover and upload to WebDAV.
    service.clear_finished_jobs();
    fs::write(single_local.path().join("sample.zip"), vec![b'b'; 96]).unwrap();
    service.run_task("single-file-bisync").unwrap();
    let local_edit_job = wait_latest_job(&mut service, "single-file local update bisync");
    assert!(
        local_edit_job.success,
        "single-file local update failed: {local_edit_job:?}"
    );
    assert_eq!(service.snapshot.jobs.len(), 1);
    assert_eq!(
        fs::read(remote_root.path().join("single-box/sample.zip")).unwrap(),
        vec![b'b'; 96]
    );

    // Remote side updates the sole file -> must auto-recover and download to local (not overwrite with Path1).
    service.clear_finished_jobs();
    fs::write(
        remote_root.path().join("single-box/sample.zip"),
        vec![b'c'; 200],
    )
    .unwrap();
    service.run_task("single-file-bisync").unwrap();
    let remote_edit_job = wait_latest_job(&mut service, "single-file remote update bisync");
    assert!(
        remote_edit_job.success,
        "single-file remote update failed: {remote_edit_job:?}"
    );
    assert_eq!(
        fs::read(single_local.path().join("sample.zip")).unwrap(),
        vec![b'c'; 200]
    );

    fs::write(single_local.path().join("sample.zip"), vec![b'd'; 200]).unwrap();
    service.run_task("single-file-bisync").unwrap();
    let equal_length = wait_latest_job(&mut service, "same length local update");
    assert!(equal_length.success, "{equal_length:?}");
    assert_eq!(
        fs::read(remote_root.path().join("single-box/sample.zip")).unwrap(),
        vec![b'd'; 200]
    );
    fs::write(
        remote_root.path().join("single-box/sample.zip"),
        vec![b'e'; 200],
    )
    .unwrap();
    service.run_task("single-file-bisync").unwrap();
    let equal_length = wait_latest_job(&mut service, "same length remote update");
    assert!(equal_length.success, "{equal_length:?}");
    assert_eq!(
        fs::read(single_local.path().join("sample.zip")).unwrap(),
        vec![b'e'; 200]
    );

    let single_path = remote_root.path().join("single-box");
    fs::write(single_path.join("sample.zip"), vec![b'f'; 200]).unwrap();
    service.resync_task("single-file-bisync").unwrap();
    let rebuilt = wait_latest_job(&mut service, "resync preserve conflicts");
    assert!(rebuilt.success, "{rebuilt:?}");
    assert_eq!(
        fs::read(single_path.join("sample.zip")).unwrap(),
        vec![b'e'; 200]
    );
    let conflict = fs::read_dir(&single_path)
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().contains(".conflict-"))
        .expect("keep replaced file on resync");
    assert_eq!(fs::read(conflict.path()).unwrap(), vec![b'f'; 200]);
    service.run_task("single-file-bisync").unwrap();
    let after_rebuild = wait_latest_job(&mut service, "increment after conflict");
    assert!(after_rebuild.success, "{after_rebuild:?}");
    assert_eq!(
        fs::read(single_local.path().join(conflict.file_name())).unwrap(),
        vec![b'f'; 200]
    );

    // Legacy picker saved a local folder without a trailing separator and an exact remote path.
    let mut directory_task = service
        .config
        .task
        .iter()
        .find(|t| t.name == "single-file-bisync")
        .unwrap()
        .clone();
    directory_task.task_type = "copy".into();
    directory_task.name = "legacy-folder".into();
    directory_task.target.path = "/mirror".into();
    directory_task.parameters = json!({"filterRules":["- *.keep"]});
    directory_task.run_info = json!({});
    fs::create_dir(single_local.path().join("empty")).unwrap();
    service.save_task(directory_task.clone(), None).unwrap();
    service.run_task("legacy-folder").unwrap();
    assert!(service.run_task("single-file-bisync").is_err());
    let copied = wait_latest_job(&mut service, "folder copy");
    assert!(copied.success, "{copied:?}");
    let mirror = remote_root.path().join("mirror");
    assert!(mirror.join("empty").is_dir());
    assert!(mirror.join("sample.zip").is_file());
    fs::write(single_local.path().join("sample.zip"), vec![b'h'; 200]).unwrap();
    service.run_task("legacy-folder").unwrap();
    let recopied = wait_latest_job(&mut service, "copy equal length");
    assert!(recopied.success, "{recopied:?}");
    assert_eq!(
        fs::read(mirror.join("sample.zip")).unwrap(),
        vec![b'h'; 200]
    );
    fs::write(mirror.join("private.keep"), b"do not delete").unwrap();
    fs::write(mirror.join("extra"), b"extra").unwrap();
    fs::write(single_local.path().join("sample.zip"), vec![b'g'; 200]).unwrap();
    directory_task.task_type = "sync".into();
    directory_task.name = "mirror".into();
    service.save_task(directory_task.clone(), None).unwrap();
    service.run_task("mirror").unwrap();
    service.stop_task("mirror").unwrap();
    let cancelled = wait_latest_job(&mut service, "cancelled preflight");
    assert!(!cancelled.success);
    assert!(mirror.join("extra").exists());
    service.run_task("mirror").unwrap();
    let synced = wait_latest_job(&mut service, "one-way sync");
    assert!(synced.success, "{synced:?}");
    assert!(!mirror.join("extra").exists());
    assert!(mirror.join("private.keep").exists());
    assert_eq!(
        fs::read(mirror.join("sample.zip")).unwrap(),
        vec![b'g'; 200]
    );
    let empty = tempfile::tempdir().unwrap();
    directory_task.source.path = empty.path().to_string_lossy().into_owned();
    service
        .save_task(directory_task.clone(), Some("mirror".into()))
        .unwrap();
    service.run_task("mirror").unwrap();
    let blocked = wait_latest_job(&mut service, "excessive deletes");
    assert!(
        !blocked.success && blocked.error.contains("50%"),
        "{blocked:?}"
    );
    assert!(mirror.join("sample.zip").is_file());
    directory_task.name = "filtered-delete".into();
    directory_task.task_type = "delete".into();
    directory_task.source = directory_task.target.clone();
    directory_task.source.path.push('/');
    service.save_task(directory_task, None).unwrap();
    service.run_task("filtered-delete").unwrap();
    let deleted = wait_latest_job(&mut service, "filtered delete");
    assert!(deleted.success, "{deleted:?}");
    assert!(mirror.join("private.keep").is_file());
    assert!(!mirror.join("sample.zip").exists());

    let moved = tempfile::tempdir().unwrap();
    let mut move_task = service
        .config
        .task
        .iter()
        .find(|t| t.name == "legacy-folder")
        .unwrap()
        .clone();
    move_task.name = "move-tree".into();
    move_task.task_type = "move".into();
    move_task.source = move_task.target.clone();
    move_task.source.path.push('/');
    move_task.target.storage_name = "@local".into();
    move_task.target.path = moved.path().to_string_lossy().into_owned();
    fs::write(mirror.join("transfer.txt"), b"move").unwrap();
    service.save_task(move_task, None).unwrap();
    service.run_task("move-tree").unwrap();
    let completed = wait_latest_job(&mut service, "filtered move");
    assert!(completed.success, "{completed:?}");
    assert_eq!(
        fs::read(moved.path().join("transfer.txt")).unwrap(),
        b"move"
    );
    assert!(!mirror.join("transfer.txt").exists());
    assert!(mirror.join("private.keep").is_file());

    // Safety guard: when a larger directory (4 files) has all files modified at once,
    // FreeDrive must NOT auto-force; it must surface `needsForce` and succeed only when forced.
    service.clear_finished_jobs();
    let large_local = tempfile::tempdir().unwrap();
    fs::create_dir_all(remote_root.path().join("large-box")).unwrap();
    for idx in 1..=4 {
        fs::write(large_local.path().join(format!("f{idx}.txt")), "v1").unwrap();
    }
    let large_task = freedrive::config::Task {
        name: "large-all-changed-bisync".into(),
        task_type: "bisync".into(),
        source: freedrive::config::TaskPath {
            storage_name: "@local".into(),
            path: large_local.path().to_string_lossy().into_owned(),
            ..Default::default()
        },
        target: freedrive::config::TaskPath {
            storage_name: webdav.name.clone(),
            path: "/large-box".into(),
            ..Default::default()
        },
        parameters: json!({
            "compare": "auto",
            "conflictMode": "newer",
            "skipTempFiles": true,
            "maxDelete": 50
        }),
        enable: true,
        run: json!({"mode": "manual"}),
        run_info: json!({}),
        ..Default::default()
    };
    service.save_task(large_task, None).unwrap();

    service.run_task("large-all-changed-bisync").unwrap();
    let large_init = wait_latest_job(&mut service, "large initial bisync");
    assert!(
        large_init.success,
        "large initial bisync failed: {large_init:?}"
    );

    service.clear_finished_jobs();
    for idx in 1..=4 {
        fs::write(
            large_local.path().join(format!("f{idx}.txt")),
            "version-two",
        )
        .unwrap();
    }
    service.run_task("large-all-changed-bisync").unwrap();
    let large_aborted = wait_latest_job(&mut service, "large all-changed abort");
    assert!(
        !large_aborted.success,
        "4-file all-changed must not auto-force"
    );
    let saved_large = service
        .config
        .task
        .iter()
        .find(|t| t.name == "large-all-changed-bisync")
        .unwrap();
    assert_eq!(saved_large.run_info["needsForce"], true);
    assert_eq!(saved_large.run_info["needsResync"], false);
    assert!(
        saved_large.run_info["msg"]
            .as_str()
            .unwrap_or("")
            .contains("强制同步")
    );
    assert_eq!(
        fs::read_to_string(remote_root.path().join("large-box/f1.txt")).unwrap(),
        "v1"
    );

    service.clear_finished_jobs();
    service
        .force_bisync_task("large-all-changed-bisync")
        .unwrap();
    let large_forced = wait_latest_job(&mut service, "large manual force bisync");
    assert!(
        large_forced.success,
        "manual force bisync failed: {large_forced:?}"
    );
    assert_eq!(
        fs::read_to_string(remote_root.path().join("large-box/f1.txt")).unwrap(),
        "version-two"
    );

    // Regression: editing an existing Rclone storage without re-entering its password
    // (omitting `pass` from the update payload) must keep the stored password intact and
    // never double-obscure it.
    let before_pass = service.storage_params(&webdav).unwrap()["pass"]
        .as_str()
        .unwrap()
        .to_string();
    service
        .save_storage(
            &webdav,
            json!({
                "url": dav_url,
                "vendor": "other",
                "user": "davuser",
                "pacer_min_sleep": "15ms"
            }),
            true,
        )
        .unwrap();
    let after_pass = service.storage_params(&webdav).unwrap()["pass"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        before_pass, after_pass,
        "password must not be re-obscured on edit"
    );
    let recheck = service
        .test_storage(
            &webdav,
            json!({
                "url": dav_url,
                "vendor": "other",
                "user": "davuser"
            }),
            true,
        )
        .unwrap();
    assert_eq!(recheck["ok"], true, "{recheck}");

    // Regression: when bisync fails with a real WebDAV 401 Unauthorized, FreeDrive must extract
    // the underlying auth error from RC `output.output` instead of showing opaque "bisync aborted"
    // or falsely asking for `--resync`.
    service.clear_finished_jobs();
    let bad_auth = Storage {
        name: "错误凭据WebDAV".into(),
        engine: "rclone".into(),
        kind: "webdav".into(),
        id: None,
        status: String::new(),
    };
    service
        .save_storage(
            &bad_auth,
            json!({
                "url": dav_url,
                "vendor": "other",
                "user": "davuser",
                "pass": "wrong-password"
            }),
            false,
        )
        .unwrap();
    let auth_local = tempfile::tempdir().unwrap();
    fs::write(auth_local.path().join("doc.txt"), "hello").unwrap();
    let auth_task = freedrive::config::Task {
        name: "bad-auth-bisync".into(),
        task_type: "bisync".into(),
        source: freedrive::config::TaskPath {
            storage_name: "@local".into(),
            path: auth_local.path().to_string_lossy().into_owned(),
            ..Default::default()
        },
        target: freedrive::config::TaskPath {
            storage_name: bad_auth.name.clone(),
            path: "/sync-box".into(),
            ..Default::default()
        },
        parameters: json!({
            "compare": "auto",
            "conflictMode": "newer",
            "skipTempFiles": true,
            "maxDelete": 50
        }),
        enable: true,
        run: json!({"mode": "manual"}),
        run_info: json!({}),
        ..Default::default()
    };
    service.save_task(auth_task, None).unwrap();
    // The listing already rejects authentication. Do not submit a mutation after a failed read.
    let failure = service.run_task("bad-auth-bisync").unwrap_err();
    assert!(failure.to_string().contains("认证失败"), "{failure}");
    assert!(service.snapshot.jobs.is_empty());
    let saved_auth = service
        .config
        .task
        .iter()
        .find(|t| t.name == "bad-auth-bisync")
        .unwrap();
    assert_eq!(saved_auth.run_info["needsResync"], false);
    assert!(
        saved_auth.run_info["rawError"]
            .as_str()
            .unwrap_or("")
            .contains("401"),
        "expected extracted 401 error, got: {}",
        saved_auth.run_info["rawError"]
    );

    assert!(
        service
            .test_webdav_write("bad-auth-bisync")
            .unwrap_err()
            .to_string()
            .contains("认证失败")
    );
    check_public_read_requires_write_auth(&mut service, &bad_auth);
    service
        .save_storage(&bad_auth, json!({"url": dav_url}), true)
        .unwrap();
    let workdir = service
        .paths
        .data
        .join("bisync")
        .join(freedrive::tasks::bisync_workdir_key(
            &RemotePath::local_dir(auth_local.path()).unwrap().full(),
            &format!("{}:sync-box", bad_auth.name),
        ));
    for side in [1, 2] {
        fs::write(workdir.join(format!("prior.path{side}.lst-err")), "old").unwrap();
    }
    service
        .config
        .task
        .iter_mut()
        .find(|task| task.name == "bad-auth-bisync")
        .unwrap()
        .run = json!({"mode":"start"});
    service.restart().unwrap();
    service.tick();
    let failed = service
        .config
        .task
        .iter()
        .find(|task| task.name == "bad-auth-bisync")
        .unwrap();
    assert_eq!(failed.run_info["needsResync"], true);
    assert!(service.snapshot.webdav_auth_failure(failed).is_some());
    assert!(service.run_task("bad-auth-bisync").is_err());
    service
        .save_storage(&bad_auth, json!({"pass": "davpass"}), true)
        .unwrap();
    let contents = || {
        fs::read_dir(remote_root.path().join("sync-box"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let initial_files = contents();
    service.test_webdav_write("bad-auth-bisync").unwrap();
    assert_eq!(contents(), initial_files);
    service.restart().unwrap();
    service.tick();
    assert!(service.snapshot.jobs.is_empty());
    service.test_webdav_write("bad-auth-bisync").unwrap();
    assert_eq!(contents(), initial_files);
    assert!(!remote_root.path().join("sync-box/doc.txt").exists());
    service.resync_task("bad-auth-bisync").unwrap();
    let repaired = wait_latest_job(&mut service, "updated WebDAV password");
    assert!(repaired.success, "{repaired:?}");
    assert_eq!(
        fs::read(remote_root.path().join("sync-box/doc.txt")).unwrap(),
        b"hello"
    );
    let saved = service
        .config
        .task
        .iter()
        .find(|task| task.name == "bad-auth-bisync")
        .unwrap();
    assert_eq!(saved.run_info["error"], false);
    assert_eq!(saved.run_info["rawError"], "");
    assert_eq!(saved.run_info["needsResync"], false);
    assert!(service.snapshot.webdav_auth_failure(saved).is_none());

    service.shutdown().unwrap();
}

fn check_public_read_requires_write_auth(service: &mut Service, storage: &Storage) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut attempted_upload = false;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&stream);
            let mut line = String::new();
            if request.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap();
            let path = parts.next().unwrap();
            let mut size = 0;
            for header in request.by_ref().lines() {
                let header = header.unwrap();
                if header.is_empty() {
                    break;
                }
                if let Some(length) = header.strip_prefix("Content-Length: ") {
                    size = length.parse::<u64>().unwrap();
                }
            }
            std::io::copy(&mut request.take(size), &mut std::io::sink()).unwrap();
            let (status, body) = match method {
                "PROPFIND" if matches!(path, "/" | "/sync-box" | "/sync-box/") => (
                    "207 Multi-Status",
                    format!(
                        r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>{path}</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#
                    ),
                ),
                "PUT" => {
                    attempted_upload =
                        path.starts_with("/sync-box/FreeDrive-") && path.ends_with(".tmp");
                    ("401 Unauthorized", "Unauthorized".into())
                }
                _ => ("404 Not Found", String::new()),
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        attempted_upload
    });
    let params = json!({"url": format!("http://{address}/")});
    service.save_storage(storage, params.clone(), true).unwrap();
    let listing = service.test_storage(storage, params, true);
    let write = service.test_webdav_write("bad-auth-bisync");
    drop(TcpStream::connect(address).unwrap());
    let uploaded = server.join().unwrap();
    assert_eq!(listing.unwrap()["ok"], true);
    assert!(
        uploaded,
        "the write check must reach PUT in the selected folder: {write:?}"
    );
    assert!(write.unwrap_err().to_string().contains("上传认证失败"));
}
