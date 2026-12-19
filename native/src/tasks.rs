//! Transfer request mapping and scheduling, preserving NetMount path semantics.
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Days, Duration, Local, TimeZone};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const OPENLIST_REMOTE: &str = ".netmount-openlist.";
/// Rclone reports Precision = 100 years (3.1536e18 ns) when a backend cannot set modification times.
const MODTIME_NOT_SUPPORTED_NS: i64 = 3_000_000_000_000_000_000;
/// Maximum baseline entries for which an `"all files were changed"` safety abort can auto-retry
/// with `force: true` when neither side deleted any baseline entry.
const SMALL_BASELINE_AUTO_FORCE_MAX: usize = 3;

pub const DEFAULT_TEMP_EXCLUDES: &[&str] = &[
    "- .DS_Store",
    "- Thumbs.db",
    "- desktop.ini",
    "- ~$*",
    "- *.tmp",
    "- *.part",
];

#[derive(Clone, Debug)]
pub struct RemotePath {
    pub fs: String,
    pub remote: String,
    pub directory: bool,
}

impl RemotePath {
    pub fn storage(name: &str, path: &str, openlist: bool) -> Result<Self> {
        ensure!(!name.is_empty(), "请选择存储");
        let normalized = path.replace('\\', "/");
        ensure!(
            !normalized.split('/').any(|p| matches!(p, ".." | ".")),
            "路径不能包含上级目录"
        );
        let directory = normalized.ends_with('/') || normalized.is_empty();
        let remote = normalized
            .split('/')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        if openlist {
            Ok(Self {
                fs: format!("{OPENLIST_REMOTE}:"),
                remote: format!("{}/{}", name.trim_matches('/'), remote)
                    .trim_end_matches('/')
                    .into(),
                directory,
            })
        } else {
            Ok(Self {
                fs: format!("{name}:"),
                remote,
                directory,
            })
        }
    }
    /// Resolves a storage path guaranteed to represent a directory (no trailing slash required).
    pub fn storage_dir(name: &str, path: &str, openlist: bool) -> Result<Self> {
        let trimmed = path.replace('\\', "/");
        let normalized = if trimmed.is_empty() || trimmed.ends_with('/') {
            trimmed
        } else {
            format!("{trimmed}/")
        };
        Self::storage(name, &normalized, openlist)
    }
    pub fn local(path: &std::path::Path, directory: bool) -> Result<Self> {
        ensure!(path.is_absolute(), "本地路径必须为绝对路径");
        ensure!(
            !path
                .components()
                .any(|p| p == std::path::Component::ParentDir),
            "路径不能包含上级目录"
        );
        if directory && path.file_name().is_none() {
            Ok(Self {
                fs: path.to_string_lossy().replace('\\', "/"),
                remote: String::new(),
                directory: true,
            })
        } else {
            Ok(Self {
                fs: path
                    .parent()
                    .context("文件缺少父目录")?
                    .to_string_lossy()
                    .replace('\\', "/"),
                remote: path
                    .file_name()
                    .context("缺少文件名")?
                    .to_string_lossy()
                    .into(),
                directory,
            })
        }
    }
    pub fn local_dir(path: &Path) -> Result<Self> {
        Self::local(path, true)
    }
    pub fn full(&self) -> String {
        if self.remote.is_empty() {
            return self.fs.clone();
        }
        if self.fs.ends_with(':') {
            format!("{}{}", self.fs, self.remote)
        } else {
            format!("{}/{}", self.fs.trim_end_matches('/'), self.remote)
        }
    }
}

/// Compare path components (not string prefixes), including Windows aliases for existing folders.
pub fn overlaps(left: &str, right: &str) -> bool {
    fn key(value: &str) -> (String, String) {
        if Path::new(value).is_absolute() {
            let path = std::fs::canonicalize(value).unwrap_or_else(|_| PathBuf::from(value));
            let path = path.to_string_lossy().replace('\\', "/");
            let path = path.trim_start_matches("//?/").trim_end_matches('/');
            return (
                String::new(),
                if cfg!(windows) {
                    path.to_lowercase()
                } else {
                    path.into()
                },
            );
        }
        let (name, path) = value.split_once(':').unwrap_or((value, ""));
        (name.into(), path.trim_matches('/').into())
    }
    let (a, left) = key(left);
    let (b, right) = key(right);
    let within = |parent: &str, child: &str| {
        parent.is_empty()
            || child == parent
            || child
                .strip_prefix(parent)
                .is_some_and(|tail| tail.starts_with('/'))
    };
    a == b && (within(&left, &right) || within(&right, &left))
}

/// Backend comparison capabilities inferred from Rclone `operations/fsinfo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BisyncCapabilities {
    pub supports_modtime: bool,
    pub common_hash: bool,
}

impl Default for BisyncCapabilities {
    fn default() -> Self {
        Self {
            supports_modtime: true,
            common_hash: false,
        }
    }
}

impl BisyncCapabilities {
    pub fn from_fsinfo(info1: &Value, info2: &Value) -> Self {
        let has_modtime = |info: &Value| {
            info["Precision"]
                .as_i64()
                .is_some_and(|precision| precision > 0 && precision < MODTIME_NOT_SUPPORTED_NS)
        };
        let hashes1: std::collections::BTreeSet<&str> = info1["Hashes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let common_hash = info2["Hashes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|hash| hashes1.contains(hash));
        Self {
            supports_modtime: has_modtime(info1) && has_modtime(info2),
            common_hash,
        }
    }

    /// Picks the best comparison mode supported by both ends (critical for generic WebDAV).
    pub fn negotiated_compare(self, preference: &str) -> &'static str {
        match preference {
            "size" => "size",
            "size,checksum" => "size,checksum",
            _ => {
                if self.supports_modtime {
                    "size,modtime"
                } else {
                    "size,checksum"
                }
            }
        }
    }
}

/// Deterministic per-pair directory key so changing synced paths cleanly triggers a fresh baseline.
pub fn bisync_workdir_key(path1: &str, path2: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(format!("{path1}\0{path2}")));
    digest[..16].into()
}

#[derive(Debug, PartialEq, Eq)]
pub enum BisyncBaseline {
    Initial,
    Ready,
    Invalid,
}

pub fn bisync_baseline(workdir: &Path) -> Result<BisyncBaseline> {
    let mut first = None;
    let mut second = None;
    let mut history = false;
    for entry in std::fs::read_dir(workdir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("无法识别同步记录文件名")?;
        if let Some(prefix) = name.strip_suffix(".path1.lst") {
            if first.replace(prefix.to_owned()).is_some() {
                return Ok(BisyncBaseline::Invalid);
            }
        } else if let Some(prefix) = name.strip_suffix(".path2.lst") {
            if second.replace(prefix.to_owned()).is_some() {
                return Ok(BisyncBaseline::Invalid);
            }
        } else if name.ends_with(".lst-err")
            || name.ends_with(".lst-old")
            || name.ends_with(".lst-new")
        {
            history = true;
        }
    }
    Ok(match (first, second) {
        (Some(left), Some(right)) if left == right => BisyncBaseline::Ready,
        (None, None) if !history => BisyncBaseline::Initial,
        _ => BisyncBaseline::Invalid,
    })
}

fn next_space_token<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let trimmed = rest.trim_start_matches(' ');
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.find(' ') {
        Some(idx) => {
            *rest = &trimmed[idx..];
            Some(&trimmed[..idx])
        }
        None => {
            *rest = "";
            Some(trimmed)
        }
    }
}

/// Parses one Rclone bisync listing entry line and returns its Go-quoted relative path token.
fn parse_bisync_listing_entry(line: &str) -> Option<&str> {
    let mut rest = line.trim_end_matches(['\r', '\n']);
    let flags = next_space_token(&mut rest)?;
    if flags != "-" && flags != "d" {
        return None;
    }
    let size = next_space_token(&mut rest)?;
    size.parse::<i64>().ok()?;
    let _hash = next_space_token(&mut rest)?;
    let _id = next_space_token(&mut rest)?;
    let _time = next_space_token(&mut rest)?;
    let quoted = rest.trim_start_matches(' ');
    if quoted.len() >= 2 && quoted.starts_with('"') && quoted.ends_with('"') {
        Some(quoted)
    } else {
        None
    }
}

fn read_bisync_listing_entries(path: &Path) -> Option<BTreeSet<String>> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut entries = BTreeSet::new();
    for line in content.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let quoted_name = parse_bisync_listing_entry(line)?;
        entries.insert(quoted_name.to_string());
    }
    Some(entries)
}

fn listing_new_path(old_path: &Path) -> PathBuf {
    let mut os = old_path.as_os_str().to_os_string();
    os.push("-new");
    PathBuf::from(os)
}

/// Returns true when an Rclone bisync `"all files were changed"` abort came from a small baseline
/// (1..=3 tracked entries, such as a single-file folder) with zero deletions on either side.
/// In this case Rclone's `foundSame` check trips on every normal edit, so one incremental
/// `force: true` retry is safe while keeping baseline direction and conflict rules intact.
pub fn bisync_can_auto_force_all_changed(workdir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(workdir) else {
        return false;
    };
    let mut path1_old = None;
    let mut path2_old = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".path1.lst") {
            if path1_old.replace(path).is_some() {
                return false;
            }
        } else if name.ends_with(".path2.lst") && path2_old.replace(path).is_some() {
            return false;
        }
    }
    let (Some(old1_path), Some(old2_path)) = (path1_old, path2_old) else {
        return false;
    };
    let (Some(old1), Some(new1), Some(old2), Some(new2)) = (
        read_bisync_listing_entries(&old1_path),
        read_bisync_listing_entries(&listing_new_path(&old1_path)),
        read_bisync_listing_entries(&old2_path),
        read_bisync_listing_entries(&listing_new_path(&old2_path)),
    ) else {
        return false;
    };
    !old1.is_empty()
        && !old2.is_empty()
        && !new1.is_empty()
        && !new2.is_empty()
        && old1.len() <= SMALL_BASELINE_AUTO_FORCE_MAX
        && old2.len() <= SMALL_BASELINE_AUTO_FORCE_MAX
        && old1.is_subset(&new1)
        && old2.is_subset(&new2)
}

fn combined_filter_rules(parameters: &Value) -> Option<Vec<String>> {
    let mut rules = Vec::new();
    if parameters["skipTempFiles"].as_bool().unwrap_or(false) {
        rules.extend(DEFAULT_TEMP_EXCLUDES.iter().map(|rule| (*rule).to_string()));
    }
    if let Some(custom) = parameters.get("filterRules").and_then(Value::as_array) {
        for item in custom {
            if let Some(rule) = item.as_str()
                && !rule.trim().is_empty()
            {
                rules.push(rule.to_string());
            }
        }
    }
    if rules.is_empty() { None } else { Some(rules) }
}

/// Builds an Rclone `sync/bisync` RC request adapted to both remotes' actual capabilities.
pub fn bisync_request(
    source: &RemotePath,
    target: &RemotePath,
    parameters: &Value,
    capabilities: BisyncCapabilities,
    workdir: &Path,
    auto_resync: bool,
    force: bool,
) -> Result<(&'static str, Value)> {
    ensure!(source.directory && target.directory, "双向同步需要两个目录");
    let path1 = source.full();
    let path2 = target.full();
    ensure!(
        !overlaps(&path1, &path2),
        "来源目录和目标目录不能相同或互相包含"
    );

    let compare_pref = parameters["compare"].as_str().unwrap_or("auto");
    let compare = capabilities.negotiated_compare(compare_pref);
    let conflict_mode = parameters["conflictMode"].as_str().unwrap_or("keep_both");
    let conflict_resolve = match conflict_mode {
        "newer" if capabilities.supports_modtime => "newer",
        "path1" => "path1",
        "path2" => "path2",
        _ => "none",
    };
    let resync = auto_resync || parameters["resync"].as_bool().unwrap_or(false);
    let max_delete = parameters["maxDelete"].as_u64().unwrap_or(50).clamp(1, 100);

    let mut body = json!({
        "path1": path1,
        "path2": path2,
        "compare": compare,
        "conflictResolve": conflict_resolve,
        "conflictLoser": "num",
        "createEmptySrcDirs": true,
        "resilient": true,
        "recover": true,
        "maxLock": "15m",
        "maxDelete": max_delete,
        "workdir": workdir.to_string_lossy(),
        "resync": resync,
        "_async": true
    });
    if compare.contains("checksum") && !capabilities.common_hash {
        body["downloadHash"] = json!(true);
    } else if !compare.contains("checksum") {
        body["ignoreListingChecksum"] = json!(true);
    }
    if resync {
        let resync_mode = match conflict_mode {
            "path1" => "path1",
            "path2" => "path2",
            "newer" if capabilities.supports_modtime => "newer",
            _ => "path1",
        };
        body["resyncMode"] = json!(resync_mode);
        // Rclone resync has no "none" mode. Preserve the replaced version in-place.
        if conflict_resolve == "none" {
            body["_config"] = json!({"Suffix":format!(".conflict-{}",crate::config::random(12))});
        }
    } else if force {
        body["force"] = json!(true);
    }
    if let Some(rules) = combined_filter_rules(parameters) {
        body["_filter"] = json!({"FilterRule": rules});
    }
    Ok(("sync/bisync", body))
}

pub fn transfer_request(
    kind: &str,
    source: &RemotePath,
    target: &RemotePath,
    parameters: &Value,
) -> Result<(&'static str, Value)> {
    let filter = combined_filter_rules(parameters);
    let (endpoint, mut body) = match kind {
        "delete" => {
            ensure!(
                !source.remote.is_empty()
                    && !(source.fs == format!("{OPENLIST_REMOTE}:")
                        && !source.remote.contains('/')),
                "不能删除存储根目录"
            );
            if filter.is_some() {
                ensure!(source.directory, "单个文件不能使用目录筛选规则");
                // purge ignores filters, even when _filter is supplied.
                ("operations/delete", json!({"fs":source.full()}))
            } else {
                (
                    if source.directory {
                        "operations/purge"
                    } else {
                        "operations/deletefile"
                    },
                    json!({"fs":source.fs,"remote":source.remote}),
                )
            }
        }
        "copy" | "move" => {
            ensure!(
                !source.directory || target.directory,
                "目录不能复制或移动到文件"
            );
            ensure!(
                source.directory || filter.is_none(),
                "单个文件不能使用目录筛选规则"
            );
            let name = source
                .remote
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .context("请选择文件或子目录")?;
            let destination = if target.directory {
                [target.remote.as_str(), name]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("/")
            } else {
                target.remote.clone()
            };
            let dest = RemotePath {
                remote: destination,
                ..target.clone()
            };
            if source.directory {
                return directory_transfer_request(kind, source, &dest, parameters);
            } else {
                ensure!(
                    !overlaps(&source.full(), &dest.full()),
                    "来源和目标不能相同或互相包含"
                );
                (
                    if kind == "copy" {
                        "operations/copyfile"
                    } else {
                        "operations/movefile"
                    },
                    json!({"srcFs":source.fs,"srcRemote":source.remote,"dstFs":target.fs,"dstRemote":dest.remote}),
                )
            }
        }
        "sync" => {
            ensure!(source.directory && target.directory, "同步需要两个目录");
            ensure!(
                !overlaps(&source.full(), &target.full()),
                "来源目录和目标目录不能相同或互相包含"
            );
            (
                "sync/sync",
                json!({"srcFs":source.full(),"dstFs":target.full(),"createEmptySrcDirs":true}),
            )
        }
        _ => bail!("未知任务类型：{kind}"),
    };
    if let Some(filter) = filter {
        body["_filter"] = json!({"FilterRule":filter});
    }
    body["_async"] = json!(true);
    Ok((endpoint, body))
}

pub fn directory_transfer_request(
    kind: &str,
    source: &RemotePath,
    dest: &RemotePath,
    parameters: &Value,
) -> Result<(&'static str, Value)> {
    ensure!(
        matches!(kind, "copy" | "move") && source.directory && dest.directory,
        "目录传输需要两个目录"
    );
    ensure!(
        !overlaps(&source.full(), &dest.full()),
        "来源和目标不能相同或互相包含"
    );
    let mut body =
        json!({"srcFs":source.full(),"dstFs":dest.full(),"createEmptySrcDirs":true,"_async":true});
    if kind == "move" {
        body["deleteEmptySrcDirs"] = json!(true);
    }
    if let Some(rules) = combined_filter_rules(parameters) {
        body["_filter"] = json!({"FilterRule":rules});
    }
    Ok((
        if kind == "move" {
            "sync/move"
        } else {
            "sync/copy"
        },
        body,
    ))
}

pub fn next_run(run: &Value, now: DateTime<Local>) -> Result<Option<DateTime<Local>>> {
    match run["mode"].as_str().unwrap_or("") {
        "start" | "disposable" => Ok(Some(now)),
        "manual" => Ok(None),
        "interval" => {
            let millis = run["interval"].as_i64().context("请输入有效的任务间隔")?;
            ensure!(millis >= 1000, "任务间隔至少为 1 秒");
            Ok(Some(
                now.checked_add_signed(Duration::milliseconds(millis))
                    .context("任务间隔过大")?,
            ))
        }
        "time" => {
            let time = &run["time"];
            let read = |name: &str| -> Result<u32> {
                time[name]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .with_context(|| format!("无效时间字段：{name}"))
            };
            let days = time["intervalDays"].as_u64().unwrap_or(0);
            let date = now
                .date_naive()
                .checked_add_days(Days::new(days))
                .context("日期超出范围")?;
            let naive = date
                .and_hms_opt(read("h")?, read("m")?, read("s")?)
                .context("时间超出范围")?;
            let mut date = Local
                .from_local_datetime(&naive)
                .earliest()
                .context("该时间在本地时区不存在")?;
            if date <= now {
                date = date
                    .checked_add_days(Days::new(1))
                    .context("日期超出范围")?;
            }
            Ok(Some(date))
        }
        _ => bail!("未知任务计划"),
    }
}
