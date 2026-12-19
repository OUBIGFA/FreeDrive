//! NetMount-compatible settings with atomic writes and explicit, isolated imports.
use anyhow::{Context, Result, bail, ensure};
use rand::distr::{Alphanumeric, SampleString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

type Extra = BTreeMap<String, Value>;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub framework: Framework,
    pub mount: Mounts,
    pub task: Vec<Task>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme_mode: String,
    pub start_hide: bool,
    pub close_to_tray: bool,
    pub auto_recover_components: bool,
    pub language: String,
    pub path: PathSettings,
    pub security: Security,
    pub proxy: Value,
    pub window: WindowState,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Persisted main window bounds in logical pixels (matching CPUI Options/Ui coordinates).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowState {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_mode: "auto".into(),
            start_hide: false,
            close_to_tray: true,
            auto_recover_components: true,
            language: "zh-CN".into(),
            path: PathSettings::default(),
            security: Security::default(),
            proxy: json!({"type":"no_proxy"}),
            window: WindowState::default(),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PathSettings {
    pub cache_dir: Option<String>,
    pub log_dir: Option<String>,
    pub transfer_dir: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Security {
    pub startup_password: Option<String>,
    pub lock_on_sleep: bool,
    pub idle_timeout_minutes: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Framework {
    pub rclone: Component,
    pub openlist: Component,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Framework {
    fn default() -> Self {
        Self {
            rclone: Component::default(),
            openlist: Component {
                user: "admin".into(),
                ..Component::default()
            },
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Component {
    pub user: String,
    pub password: String,
    pub extra_args: String,
    pub io_timeout_sec: Option<u32>,
    pub connect_timeout_sec: Option<u32>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Component {
    fn default() -> Self {
        Self {
            user: random(24),
            password: random(48),
            extra_args: String::new(),
            io_timeout_sec: None,
            connect_timeout_sec: None,
            extra: Extra::new(),
        }
    }
}

pub fn random(len: usize) -> String {
    Alphanumeric.sample_string(&mut rand::rng(), len)
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Mounts {
    pub lists: Vec<Mount>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mount {
    pub storage_name: String,
    pub mount_path: String,
    pub parameters: Value,
    pub auto_mount: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Upstream NetMount-compatible VFS cache presets so beginners do not edit raw JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CachePreset {
    Balanced,
    Performance,
    LowDisk,
    Compatibility,
}

impl CachePreset {
    pub fn cache_mode(self) -> &'static str {
        match self {
            Self::Balanced => "writes",
            Self::Performance => "full",
            Self::LowDisk => "minimal",
            Self::Compatibility => "off",
        }
    }
}

/// Default VFS options aligned with upstream NetMount (`writes` balanced strategy).
pub fn default_vfs_config() -> Value {
    json!({
        "ReadOnly": false,
        "CacheMaxAge": 3_600_000_000_000_i64,
        "CacheMaxSize": 10_737_418_240_i64,
        "CacheMode": "writes",
        "CachePollInterval": 10_000_000_000_i64,
        "CaseInsensitive": false,
        "ChunkSize": 67_108_864_i64,
        "ChunkSizeLimit": -1,
        "DirCacheTime": 120_000_000_000_i64,
        "NoChecksum": false,
        "NoModTime": false,
        "NoSeek": false,
        "PollInterval": 10_000_000_000_i64,
        "ReadAhead": 33_554_432_i64,
        "ReadWait": 20_000_000_i64,
        "WriteBack": 5_000_000_000_i64,
        "WriteWait": 1_000_000_000_i64,
        "Refresh": false,
        "BlockNormDupes": false,
        "UsedIsSize": false,
        "FastFingerprint": false,
        "DiskSpaceTotalSize": -1
    })
}

/// Default mount options aligned with upstream NetMount.
pub fn default_mount_config() -> Value {
    let mut options = json!({
        "VolumeName": "",
        "AllowNonEmpty": false,
        "AllowOther": false,
        "AllowRoot": false,
        "AsyncRead": true,
        "AttrTimeout": 1_000_000_000_i64,
        "Daemon": false,
        "DaemonTimeout": 0,
        "DebugFUSE": false,
        "DefaultPermissions": true,
        "ExtraFlags": [],
        "ExtraOptions": [],
        "MaxReadAhead": 1_048_576_i64,
        "NoAppleDouble": true,
        "NoAppleXattr": false,
        "WritebackCache": false,
        "DaemonWait": 0,
        "DeviceName": "",
        "MountType": "",
        "NetworkMode": false
    });
    if cfg!(target_os = "macos") {
        options["MountType"] = json!("nfsmount");
    }
    options
}

pub fn default_mount_parameters() -> Value {
    json!({
        "vfsOpt": default_vfs_config(),
        "mountOpt": default_mount_config()
    })
}

/// Normalizes mount parameters from legacy or partial configs (including numeric CacheMode 0..=3).
pub fn normalize_mount_parameters(parameters: &Value) -> Value {
    let mut normalized = default_mount_parameters();
    for section in ["vfsOpt", "mountOpt"] {
        if let Some(source) = parameters.get(section).and_then(Value::as_object)
            && let Some(target) = normalized[section].as_object_mut()
        {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    // Legacy FreeDrive/rclone configs may store CacheMode as 0..=3 instead of strings.
    if let Some(mode_num) = normalized["vfsOpt"]["CacheMode"].as_i64() {
        let mode_str = match mode_num {
            0 => "off",
            1 => "minimal",
            2 => "writes",
            _ => "full",
        };
        normalized["vfsOpt"]["CacheMode"] = json!(mode_str);
    }
    normalized
}

pub fn apply_cache_preset(parameters: &mut Value, preset: CachePreset) {
    if !parameters["vfsOpt"].is_object() {
        parameters["vfsOpt"] = default_vfs_config();
    }
    let vfs = &mut parameters["vfsOpt"];
    vfs["CacheMode"] = json!(preset.cache_mode());
    match preset {
        CachePreset::Compatibility | CachePreset::LowDisk => {
            vfs["CacheMaxSize"] = json!(1_073_741_824_i64);
            vfs["WriteBack"] = json!(1_000_000_000_i64);
            vfs["ReadAhead"] = json!(4_194_304_i64);
            vfs["DirCacheTime"] = json!(30_000_000_000_i64);
        }
        CachePreset::Balanced => {
            vfs["CacheMaxSize"] = json!(10_737_418_240_i64);
            vfs["WriteBack"] = json!(5_000_000_000_i64);
            vfs["ReadAhead"] = json!(33_554_432_i64);
            vfs["DirCacheTime"] = json!(120_000_000_000_i64);
        }
        CachePreset::Performance => {
            vfs["CacheMaxSize"] = json!(21_474_836_480_i64);
            vfs["WriteBack"] = json!(15_000_000_000_i64);
            vfs["ReadAhead"] = json!(134_217_728_i64);
            vfs["DirCacheTime"] = json!(300_000_000_000_i64);
        }
    }
}

pub fn infer_cache_preset(parameters: &Value) -> CachePreset {
    let mode = &parameters["vfsOpt"]["CacheMode"];
    if let Some(text) = mode.as_str() {
        match text.to_ascii_lowercase().as_str() {
            "off" => CachePreset::Compatibility,
            "minimal" => CachePreset::LowDisk,
            "full" => CachePreset::Performance,
            _ => CachePreset::Balanced,
        }
    } else if let Some(number) = mode.as_i64() {
        match number {
            0 => CachePreset::Compatibility,
            1 => CachePreset::LowDisk,
            3 => CachePreset::Performance,
            _ => CachePreset::Balanced,
        }
    } else {
        CachePreset::Balanced
    }
}

impl Default for Mount {
    fn default() -> Self {
        Self {
            storage_name: String::new(),
            mount_path: String::new(),
            auto_mount: true,
            parameters: default_mount_parameters(),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskPath {
    pub storage_name: String,
    pub path: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Task {
    pub name: String,
    pub task_type: String,
    pub source: TaskPath,
    pub target: TaskPath,
    pub parameters: Value,
    pub enable: bool,
    pub run: Value,
    pub run_info: Value,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            name: String::new(),
            task_type: "copy".into(),
            source: TaskPath::default(),
            target: TaskPath::default(),
            parameters: json!({}),
            enable: true,
            run: json!({"mode":"interval","interval":3600000}),
            run_info: json!({}),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    pub fn at(data: PathBuf) -> Result<Self> {
        fs::create_dir_all(&data)
            .with_context(|| format!("无法创建数据目录 {}", data.display()))?;
        Ok(Self {
            data: fs::canonicalize(data)?,
        })
    }
    pub fn resolve(explicit: Option<PathBuf>) -> Result<Self> {
        if let Some(data) = explicit {
            return Self::at(data);
        }
        let exe = std::env::current_exe()?;
        let parent = exe.parent().context("无法读取程序目录")?;
        if parent.join(".portable").is_file() {
            return Self::at(parent.join("data"));
        }
        let base = directories::ProjectDirs::from("org", "FreeDrive", "FreeDrive")
            .context("无法读取用户数据目录")?;
        Self::at(base.data_local_dir().to_path_buf())
    }
    pub fn config(&self) -> PathBuf {
        self.data.join("config.json")
    }
    pub fn cache(&self, config: &Config) -> PathBuf {
        config
            .settings
            .path
            .cache_dir
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.data.join("cache"))
    }
    pub fn logs(&self, config: &Config) -> PathBuf {
        config
            .settings
            .path
            .log_dir
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.data.join("log"))
    }
}

pub fn load(paths: &Paths) -> Result<Config> {
    match fs::read(paths.config()) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("配置文件无法解析，原文件已保留"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e).context("无法读取配置文件"),
    }
}

/// Persist through a same-directory temporary file; a failed save leaves the last version intact.
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("缺少父目录")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(path)
        .map_err(|e| e.error)
        .context("保存失败，原文件已保留")?;
    Ok(())
}

pub fn save(paths: &Paths, config: &Config) -> Result<()> {
    write_json(&paths.config(), config)
}

/// Imports only application data into a fresh destination. SQLite's backup API includes live WAL.
pub fn import_netmount(source: &Path, target: &Paths) -> Result<()> {
    let source = fs::canonicalize(source).context("找不到导入目录")?;
    ensure!(
        !target.data.starts_with(&source) && !source.starts_with(&target.data),
        "导入目录不能包含源目录或位于源目录内"
    );
    ensure!(
        !target.config().exists()
            && !target.data.join("rclone.conf").exists()
            && !target.data.join("openlist").exists(),
        "目标已有数据，请选择空目录"
    );
    let bytes = fs::read(source.join("config.json")).context("源目录缺少 config.json")?;
    let mut config: Config = serde_json::from_slice(&bytes).context("源配置格式无效")?;
    // Imported cache/log paths must not keep writing into the source application's profile.
    for path in [
        &mut config.settings.path.cache_dir,
        &mut config.settings.path.log_dir,
        &mut config.settings.path.transfer_dir,
    ] {
        if let Some(value) = path
            && fs::canonicalize(&*value).is_ok_and(|p| p.starts_with(&source))
        {
            *path = None;
        }
    }
    let staging = tempfile::tempdir_in(&target.data)?;
    if source.join("rclone.conf").exists() {
        fs::copy(
            source.join("rclone.conf"),
            staging.path().join("rclone.conf"),
        )?;
    }
    let old_open = source.join("openlist");
    if old_open.join("config.json").exists() {
        let mut open: Value = serde_json::from_slice(&fs::read(old_open.join("config.json"))?)?;
        ensure!(
            open.pointer("/database/type")
                .and_then(Value::as_str)
                .is_none_or(|kind| kind == "sqlite3" || kind == "sqlite"),
            "此导入仅支持 OpenList 本地 SQLite 数据库"
        );
        let db_file = open
            .pointer("/database/db_file")
            .and_then(Value::as_str)
            .unwrap_or("data/data.db");
        let db_source = if Path::new(db_file).is_absolute() {
            let original = PathBuf::from(db_file);
            if original.starts_with(&old_open) {
                original
            } else {
                // Older ZIP backups may retain the original machine's absolute db_file.
                // Prefer the database carried by that backup, never an unrelated live profile.
                let local = old_open.join("data/data.db");
                ensure!(
                    local.is_file(),
                    "备份中的 OpenList 数据库路径已失效，且未找到 data/data.db"
                );
                local
            }
        } else {
            ensure!(
                !Path::new(db_file)
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir)),
                "OpenList 数据库路径不能位于导入目录外"
            );
            old_open.join(db_file)
        };
        let dest = staging.path().join("openlist/data/data.db");
        fs::create_dir_all(dest.parent().unwrap())?;
        if db_source.exists() {
            let source_db = rusqlite::Connection::open_with_flags(
                db_source,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            source_db.backup("main", &dest, None)?;
        }
        open["database"]["db_file"] = json!("data/data.db");
        open["log"]["name"] = json!("log/log.log");
        open["bleve_dir"] = json!("bleve");
        open["temp_dir"] = json!("temp");
        write_json(&staging.path().join("openlist/config.json"), &open)?;
    }
    // Validate everything before exposing the new profile. The config is the commit marker.
    for name in ["rclone.conf", "openlist"] {
        let path = staging.path().join(name);
        if path.exists() {
            fs::rename(&path, target.data.join(name))?;
        }
    }
    save(target, &config)
}

pub fn export_profile(source: &Paths, destination: &Path) -> Result<()> {
    let target = Paths::at(destination.to_path_buf())?;
    import_netmount(&source.data, &target)
}

pub fn password_hash(password: &str) -> String {
    let salt = random(24);
    format!(
        "sha256:{salt}:{:x}",
        Sha256::digest(format!("{salt}:{password}"))
    )
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    if let Some(rest) = stored.strip_prefix("sha256:") {
        return rest.split_once(':').is_some_and(|(salt, hash)| {
            format!("{:x}", Sha256::digest(format!("{salt}:{password}"))) == hash
        });
    }
    // Compatibility with JavaScript's 32-bit hash over UTF-16 code units.
    let hash = password
        .encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32));
    let mut value = (hash as i64).unsigned_abs();
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % 36) as usize] as char);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    if hash < 0 {
        digits.push('-');
    }
    digits.iter().rev().collect::<String>() == stored
}

pub fn validate_storage_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.contains([':', '/', '\\', '[', ']', '\n', '\r']) {
        bail!("存储名称不能为空，且不能包含路径或配置分隔符");
    }
    ensure!(
        !name.starts_with(".netmount-") && !name.starts_with(".freedrive-"),
        "该名称保留给内部存储"
    );
    Ok(())
}
