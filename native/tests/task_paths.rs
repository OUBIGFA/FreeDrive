use chrono::{Local, TimeZone};
use freedrive::{
    service::{error_needs_force, extract_job_error, friendly_rclone_error},
    tasks::{
        BisyncBaseline, BisyncCapabilities, RemotePath, bisync_baseline,
        bisync_can_auto_force_all_changed, bisync_request, next_run, transfer_request,
    },
};
use serde_json::json;

#[test]
fn local_directory_copy_keeps_directory_name_and_drive_root() {
    let root = tempfile::tempdir().unwrap();
    let source = RemotePath::local(&root.path().join("source"), true).unwrap();
    let target = RemotePath::local(&root.path().join("backup"), true).unwrap();
    let (_, body) = transfer_request("copy", &source, &target, &json!({})).unwrap();
    assert!(body["dstFs"].as_str().unwrap().ends_with("/backup/source"));
    #[cfg(windows)]
    assert_eq!(
        RemotePath::local(std::path::Path::new("C:/"), true)
            .unwrap()
            .full(),
        "C:/"
    );
}

#[test]
fn openlist_and_local_paths_keep_their_meaning() {
    let remote = RemotePath::storage("网盘", "/相册/图.png", true).unwrap();
    assert_eq!(remote.fs, ".netmount-openlist.:");
    assert_eq!(remote.remote, "网盘/相册/图.png");
    assert!(RemotePath::storage("", "a", false).is_err());
    assert!(RemotePath::storage("disk", "../a", false).is_err());
}

#[test]
fn file_copy_to_folder_appends_filename_once() {
    let (endpoint, body) = transfer_request(
        "copy",
        &RemotePath::storage("a", "one/two.txt", false).unwrap(),
        &RemotePath::storage("b", "/out/", false).unwrap(),
        &json!({}),
    )
    .unwrap();
    assert_eq!(endpoint, "operations/copyfile");
    assert_eq!(body["srcFs"], "a:");
    assert_eq!(body["srcRemote"], "one/two.txt");
    assert_eq!(body["dstRemote"], "out/two.txt");
}

#[test]
fn directory_copy_appends_directory_but_sync_uses_destination_itself() {
    let source = RemotePath::storage("a", "/folder/", false).unwrap();
    let target = RemotePath::storage("b", "/backup/", false).unwrap();
    let (_, copy) = transfer_request(
        "copy",
        &source,
        &target,
        &json!({"filterRules":["- *.tmp"]}),
    )
    .unwrap();
    let (_, sync) = transfer_request("sync", &source, &target, &json!({})).unwrap();
    assert_eq!(copy["dstFs"], "b:backup/folder");
    assert_eq!(copy["_filter"]["FilterRule"], json!(["- *.tmp"]));
    assert_eq!(sync["dstFs"], "b:backup");
    assert!(
        transfer_request(
            "copy",
            &source,
            &RemotePath::storage("b", "file", false).unwrap(),
            &json!({})
        )
        .is_err()
    );
}

#[test]
fn invalid_paths_and_filtered_deletion_are_safe() {
    let dir = RemotePath::storage_dir("disk", "/folder", false).unwrap();
    let sub = RemotePath::storage_dir("disk", "//folder///sub/", false).unwrap();
    assert!(transfer_request("sync", &dir, &sub, &json!({})).is_err());
    assert!(transfer_request("sync", &sub, &dir, &json!({})).is_err());
    assert!(transfer_request("move", &dir, &sub, &json!({})).is_err());
    assert!(RemotePath::storage_dir("disk", "/./", false).is_err());
    let root = RemotePath::storage_dir("disk", "/", true).unwrap();
    assert!(transfer_request("delete", &root, &root, &json!({})).is_err());
    let sibling = RemotePath::storage_dir("disk", "folder-other", false).unwrap();
    transfer_request("sync", &dir, &sibling, &json!({})).unwrap();
    let (endpoint, body) =
        transfer_request("delete", &dir, &dir, &json!({"filterRules":["- *.keep"]})).unwrap();
    assert_eq!(endpoint, "operations/delete");
    assert_eq!(body["fs"], "disk:folder");
}

#[test]
fn scheduling_only_uses_valid_future_times() {
    let now = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
    assert!(next_run(&json!({"mode":"interval","interval":0}), now).is_err());
    let next = next_run(
        &json!({"mode":"time","time":{"intervalDays":0,"h":11,"m":0,"s":0}}),
        now,
    )
    .unwrap()
    .unwrap();
    assert_eq!((next - now).num_hours(), 23);
    assert!(next_run(&json!({"mode":"unknown"}), now).is_err());
}

#[test]
fn generic_webdav_bisync_negotiates_compare_mode_and_builds_safe_request() {
    // Generic WebDAV (`vendor=other`) exposes no hashes and Precision >= 100 years (no modtime).
    let local_info = json!({"Precision": 100, "Hashes": ["md5", "sha1"]});
    let generic_dav = json!({"Precision": 3_153_600_000_000_000_000_i64, "Hashes": []});
    let caps = BisyncCapabilities::from_fsinfo(&local_info, &generic_dav);
    assert!(!caps.supports_modtime);
    assert!(!caps.common_hash);
    assert_eq!(caps.negotiated_compare("auto"), "size,checksum");
    assert_eq!(caps.negotiated_compare("size,checksum"), "size,checksum");

    let modtime_dav = json!({"Precision": 1_000_000_000_i64, "Hashes": []});
    let mod_caps = BisyncCapabilities::from_fsinfo(&local_info, &modtime_dav);
    assert!(mod_caps.supports_modtime);
    assert_eq!(mod_caps.negotiated_compare("auto"), "size,modtime");

    let workdir = tempfile::tempdir().unwrap();
    assert_eq!(
        bisync_baseline(workdir.path()).unwrap(),
        BisyncBaseline::Initial
    );

    let source = RemotePath::local_dir(workdir.path()).unwrap();
    let target = RemotePath::storage_dir("my-webdav", "notes", false).unwrap();
    let (endpoint, body) = bisync_request(
        &source,
        &target,
        &json!({"compare":"auto","conflictMode":"keep_both","skipTempFiles":true,"maxDelete":40}),
        caps,
        workdir.path(),
        true,
        false,
    )
    .unwrap();
    assert_eq!(endpoint, "sync/bisync");
    assert_eq!(body["compare"], "size,checksum");
    assert_eq!(body["downloadHash"], true);
    assert!(body.get("ignoreListingChecksum").is_none());
    assert_eq!(body["resync"], true);
    assert_eq!(body["resyncMode"], "path1");
    assert!(body.get("force").is_none());
    assert_eq!(body["conflictResolve"], "none");
    assert_eq!(body["conflictLoser"], "num");
    assert_eq!(body["resilient"], true);
    assert_eq!(body["recover"], true);
    assert_eq!(body["maxDelete"], 40);
    assert!(
        body["_filter"]["FilterRule"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule == "- *.tmp")
    );

    let (_, forced) = bisync_request(
        &source,
        &target,
        &json!({"compare":"auto","conflictMode":"newer","maxDelete":50}),
        caps,
        workdir.path(),
        false,
        true,
    )
    .unwrap();
    assert_eq!(forced["resync"], false);
    assert_eq!(forced["force"], true);
    assert!(forced.get("resyncMode").is_none());
}

#[test]
fn small_baseline_all_changed_auto_force_guard_enforces_size_and_zero_deletes() {
    let write_listings = |dir: &std::path::Path,
                          old1: &[(&str, i64)],
                          new1: &[(&str, i64)],
                          old2: &[(&str, i64)],
                          new2: &[(&str, i64)]| {
        let fmt = |items: &[(&str, i64)]| {
            let mut out =
                String::from("# bisync listing v1 from 2026-12-17T06:16:46.284562100+0000\n");
            for (name, size) in items {
                out.push_str(&format!(
                    "- {size:>8} - - 0001-01-01T00:00:00.000000000+0000 \"{name}\"\n"
                ));
            }
            out
        };
        std::fs::write(dir.join("pair.path1.lst"), fmt(old1)).unwrap();
        std::fs::write(dir.join("pair.path1.lst-new"), fmt(new1)).unwrap();
        std::fs::write(dir.join("pair.path2.lst"), fmt(old2)).unwrap();
        std::fs::write(dir.join("pair.path2.lst-new"), fmt(new2)).unwrap();
    };

    // Single-file update (matches sample.zip 2048 -> 1024): safe to auto-force.
    let single = tempfile::tempdir().unwrap();
    write_listings(
        single.path(),
        &[("sample.zip", 2048)],
        &[("sample.zip", 1024)],
        &[("sample.zip", 2048)],
        &[("sample.zip", 2048)],
    );
    assert!(bisync_can_auto_force_all_changed(single.path()));

    // Small baseline (3 files) updated plus a new file added, zero deletions: safe.
    let small = tempfile::tempdir().unwrap();
    write_listings(
        small.path(),
        &[("a.zip", 10), ("b.txt", 20), ("sub/c d.json", 30)],
        &[
            ("a.zip", 11),
            ("b.txt", 21),
            ("sub/c d.json", 31),
            ("new.txt", 5),
        ],
        &[("a.zip", 10), ("b.txt", 20), ("sub/c d.json", 30)],
        &[("a.zip", 10), ("b.txt", 20), ("sub/c d.json", 30)],
    );
    assert!(bisync_can_auto_force_all_changed(small.path()));

    // Larger baseline (4 files) all modified: must NOT auto-force.
    let large = tempfile::tempdir().unwrap();
    write_listings(
        large.path(),
        &[("f1", 10), ("f2", 10), ("f3", 10), ("f4", 10)],
        &[("f1", 11), ("f2", 11), ("f3", 11), ("f4", 11)],
        &[("f1", 10), ("f2", 10), ("f3", 10), ("f4", 10)],
        &[("f1", 10), ("f2", 10), ("f3", 10), ("f4", 10)],
    );
    assert!(!bisync_can_auto_force_all_changed(large.path()));

    // Baseline entry deleted/replaced: must NOT auto-force.
    let deleted = tempfile::tempdir().unwrap();
    write_listings(
        deleted.path(),
        &[("sample.zip", 2048)],
        &[("Other.zip", 1024)],
        &[("sample.zip", 2048)],
        &[("sample.zip", 2048)],
    );
    assert!(!bisync_can_auto_force_all_changed(deleted.path()));

    // Missing `-new` listing or empty current listing: must fail closed.
    let missing_new = tempfile::tempdir().unwrap();
    write_listings(
        missing_new.path(),
        &[("sample.zip", 2048)],
        &[],
        &[("sample.zip", 2048)],
        &[("sample.zip", 2048)],
    );
    assert!(!bisync_can_auto_force_all_changed(missing_new.path()));
}

#[test]
fn safety_abort_errors_map_to_force_recovery_and_localized_messages() {
    assert!(error_needs_force("all files were changed"));
    assert!(error_needs_force("too many deletes"));
    assert!(!error_needs_force(
        "cannot find prior Path1 or Path2 listings"
    ));
    assert!(friendly_rclone_error("all files were changed").contains("强制同步"));
    assert!(friendly_rclone_error("too many deletes").contains("强制同步"));
}

#[test]
fn extract_job_error_unwraps_bisync_critical_error_and_strips_ansi() {
    let auth_abort = json!({
        "error": "bisync aborted",
        "output": {
            "output": "2025/01/01 12:00:00 ERROR : sample.zip: Failed to copy: unchunked simple update failed: Unauthorized: 401 Unauthorized\n2025/01/01 12:00:00 ERROR : \u{1b}[31mBisync critical error: unchunked simple update failed: Unauthorized: 401 Unauthorized\u{1b}[0m\n2025/01/01 12:00:00 ERROR : \u{1b}[31mBisync aborted. Must run --resync to recover.\u{1b}[0m\n"
        }
    });
    let extracted = extract_job_error(&auth_abort);
    assert_eq!(
        extracted,
        "unchunked simple update failed: Unauthorized: 401 Unauthorized"
    );
    assert!(friendly_rclone_error(&extracted).contains("认证失败"));

    let missing_prior = json!({
        "error": "bisync aborted",
        "output": {
            "output": "2026/12/19 21:18:34 ERROR : \u{1b}[31mBisync critical error: cannot find prior Path1 or Path2 listings, likely due to critical error on prior run\u{1b}[0m\n"
        }
    });
    let prior_err = extract_job_error(&missing_prior);
    assert!(prior_err.contains("prior Path1"));
    assert!(friendly_rclone_error(&prior_err).contains("重建基线"));

    let direct = json!({ "error": "all files were changed" });
    assert_eq!(extract_job_error(&direct), "all files were changed");
}
