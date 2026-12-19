//! Native orchestration of the same Rclone RC and OpenList HTTP protocols used by NetMount.
use crate::{
    config::{self, Config, Mount, Paths, Task, TaskPath, WindowState},
    platform,
    process::{Helper, run_once},
    tasks::{self, BisyncBaseline, RemotePath},
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Storage {
    pub name: String,
    pub engine: String,
    pub kind: String,
    pub id: Option<i64>,
    pub status: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub size: i64,
    pub is_dir: bool,
    #[serde(default)]
    pub mod_time: String,
}

/// User-initiated async transfer or sync job (never populated from internal RC polling calls).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackedJob {
    pub id: i64,
    pub label: String,
    pub kind: String,
    pub source: String,
    pub target: String,
    pub task_name: Option<String>,
    pub finished: bool,
    pub success: bool,
    pub error: String,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Clone, Debug)]
struct RunningTask {
    job_id: i64,
    used_resync: bool,
    used_force: bool,
    workdir: Option<PathBuf>,
    compare: Option<String>,
    preflight: Option<SyncCheck>,
    cancelled: bool,
}

#[derive(Clone, Debug)]
struct SyncCheck {
    request: Value,
    delete_percent: u64,
    download: bool,
}

impl SyncCheck {
    fn checked_request(mut self, output: &Value) -> Result<Value> {
        let count = |key: &str| -> Result<u64> {
            Ok(output[key].as_array().context("同步预检结果不完整")?.len() as u64)
        };
        let deletes = count("missingOnSrc")?;
        let changed = count("differ")?;
        let target_count = count("match")? + changed + deletes;
        let differences = deletes + changed + count("missingOnDst")?;
        let status = output["status"].as_str().unwrap_or("未知错误");
        ensure!(
            count("error")? == 0
                && (output["success"] == true
                    || status == format!("{differences} differences found")),
            "同步预检失败：{status}"
        );
        let limit = target_count * self.delete_percent / 100;
        ensure!(
            deletes <= limit,
            "单向同步已停止：将删除目标中的 {deletes}/{target_count} 个文件，超过 {}% 限制",
            self.delete_percent
        );
        // Also enforce the count in the actual job if files change after the check.
        self.request["_config"]["MaxDelete"] = json!(limit);
        if self.download && changed > 0 {
            self.request["_config"]["IgnoreTimes"] = json!(true);
        }
        Ok(self.request)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub storages: Vec<Storage>,
    pub mounts: Value,
    pub stats: Value,
    pub jobs: Vec<TrackedJob>,
    pub queue: Value,
    pub rclone_online: bool,
    pub openlist_online: bool,
    pub rclone_version: String,
    pub errors: Vec<String>,
    pub openlist_url: String,
}

impl Snapshot {
    pub fn webdav_auth_failure<'a>(&self, task: &'a Task) -> Option<(&Storage, &'a TaskPath)> {
        if !matches!(task.task_type.as_str(), "sync" | "bisync")
            || task.run_info["error"] != true
            || !authentication_failed(task.run_info["rawError"].as_str()?)
        {
            return None;
        }
        let endpoint = match (
            task.source.storage_name.as_str(),
            task.target.storage_name.as_str(),
        ) {
            ("@local", _) => &task.target,
            (_, "@local") if task.task_type == "bisync" => &task.source,
            _ => return None,
        };
        let storage = self.storages.iter().find(|item| {
            item.name == endpoint.storage_name && item.engine == "rclone" && item.kind == "webdav"
        })?;
        Some((storage, endpoint))
    }
}

pub struct Service {
    pub config: Config,
    pub paths: Paths,
    pub binaries: PathBuf,
    pub snapshot: Snapshot,
    client: Client,
    rclone: Option<Helper>,
    openlist: Option<Helper>,
    rc_url: String,
    ol_url: String,
    token: String,
    schedule: BTreeMap<String, chrono::DateTime<chrono::Local>>,
    running: BTreeMap<String, RunningTask>,
    tracked_jobs: Vec<TrackedJob>,
    started: bool,
    last_recovery: Instant,
}

impl Service {
    pub fn new(paths: Paths, binaries: PathBuf) -> Result<Self> {
        let config = config::load(&paths)?;
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            config,
            paths,
            binaries,
            snapshot: Snapshot::default(),
            client,
            rclone: None,
            openlist: None,
            rc_url: String::new(),
            ol_url: String::new(),
            token: String::new(),
            schedule: BTreeMap::new(),
            running: BTreeMap::new(),
            tracked_jobs: Vec::new(),
            started: false,
            last_recovery: Instant::now(),
        })
    }
    fn binary(&self, name: &str) -> PathBuf {
        self.binaries
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }
    pub fn start(&mut self) -> Result<()> {
        // Legacy no-auth profiles receive credentials only in the new FreeDrive copy.
        if self.config.framework.rclone.user.is_empty() {
            self.config.framework.rclone.user = config::random(24);
        }
        if self.config.framework.rclone.password.is_empty() {
            self.config.framework.rclone.password = config::random(48);
        }
        config::save(&self.paths, &self.config)?;
        self.start_rclone()?;
        if let Err(e) = self.start_openlist() {
            self.openlist.take();
            self.token.clear();
            self.snapshot.errors.push(format!("OpenList：{e:#}"));
        }
        self.refresh()?;
        for mount in self
            .config
            .mount
            .lists
            .clone()
            .into_iter()
            .filter(|m| m.auto_mount)
        {
            if let Err(e) = self.mount(&mount) {
                self.snapshot
                    .errors
                    .push(format!("{}：{e:#}", mount.mount_path));
            }
        }
        self.reset_schedule()?;
        self.started = true;
        Ok(())
    }
    fn start_rclone(&mut self) -> Result<()> {
        let port = available_port()?;
        self.rc_url = format!("http://127.0.0.1:{port}");
        let cache = self.paths.cache(&self.config);
        let temp = self
            .config
            .settings
            .path
            .transfer_dir
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| cache.join("transfers"));
        fs::create_dir_all(&cache)?;
        fs::create_dir_all(&temp)?;
        let component = &self.config.framework.rclone;
        let mut args = vec![
            "rcd".into(),
            format!("--rc-addr=127.0.0.1:{port}"),
            format!("--rc-user={}", component.user),
            format!("--rc-pass={}", component.password),
            format!("--config={}", self.paths.data.join("rclone.conf").display()),
            format!("--cache-dir={}", cache.display()),
            format!("--temp-dir={}", temp.display()),
        ];
        ensure!(
            !component.user.is_empty() && !component.password.is_empty(),
            "Rclone 访问凭据不能为空"
        );
        for (flag, value) in [
            ("timeout", component.io_timeout_sec),
            ("contimeout", component.connect_timeout_sec),
        ] {
            if let Some(seconds) = value {
                args.push(format!("--{flag}={}s", seconds.min(3600)));
            }
        }
        if let Some(proxy) = proxy_url(&self.config.settings.proxy)? {
            args.push(format!("--http-proxy={proxy}"));
        }
        args.extend(extra_args(
            &component.extra_args,
            &[
                "--rc-addr",
                "--rc-no-auth",
                "--rc-user",
                "--rc-pass",
                "--config",
                "--rc-serve",
                "--rc-web-gui",
            ],
        )?);
        let helper = Helper::start(
            &self.binary("rclone"),
            &args,
            &self.paths.data,
            &self.paths.logs(&self.config).join("rclone.log"),
        )?;
        self.rclone = Some(helper);
        let begin = Instant::now();
        loop {
            if self.rc("rc/noop", json!({})).is_ok() {
                break;
            }
            ensure!(
                self.rclone.as_mut().unwrap().running()?,
                "Rclone 启动后退出，请查看组件日志"
            );
            ensure!(begin.elapsed() < Duration::from_secs(20), "Rclone 启动超时");
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Ok(version) = self.rc("core/version", json!({}))
            && let Some(text) = version["version"].as_str()
        {
            self.snapshot.rclone_version = text.into();
        }
        self.snapshot.rclone_online = true;
        Ok(())
    }
    fn start_openlist(&mut self) -> Result<()> {
        let dir = self.paths.data.join("openlist");
        fs::create_dir_all(dir.join("data"))?;
        let path = dir.join("config.json");
        let mut config: Value = if path.exists() {
            serde_json::from_slice(&fs::read(&path)?)?
        } else {
            json!({"force":true,"database":{"type":"sqlite3","db_file":"data/data.db","table_prefix":"x_"},"log":{"enable":true,"name":"log/log.log"},"bleve_dir":"bleve","temp_dir":"temp","jwt_secret":config::random(48)})
        };
        let port = available_port()?;
        config["scheme"] = json!({"address":"127.0.0.1","http_port":port,"https_port":-1});
        config::write_json(&path, &config)?;
        self.ol_url = format!("http://127.0.0.1:{port}");
        let mut args = vec![
            "server".into(),
            "--data".into(),
            dir.to_string_lossy().into(),
        ];
        args.extend(extra_args(
            &self.config.framework.openlist.extra_args,
            &["--data", "--config"],
        )?);
        self.openlist = Some(Helper::start(
            &self.binary("openlist"),
            &args,
            &dir,
            &self.paths.logs(&self.config).join("openlist.log"),
        )?);
        let begin = Instant::now();
        loop {
            if self
                .client
                .get(format!("{}/ping", self.ol_url))
                .send()
                .is_ok_and(|r| r.status().is_success())
            {
                break;
            }
            ensure!(
                self.openlist.as_mut().unwrap().running()?,
                "OpenList 启动后退出，请查看组件日志"
            );
            ensure!(
                begin.elapsed() < Duration::from_secs(25),
                "OpenList 启动超时"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let component = &self.config.framework.openlist;
        run_once(
            &self.binary("openlist"),
            &[
                "--data".into(),
                dir.to_string_lossy().into(),
                "admin".into(),
                "set".into(),
                component.password.clone(),
            ],
            &dir,
        )?;
        let response: Value = self
            .client
            .post(format!("{}/api/auth/login", self.ol_url))
            .json(&json!({"username":component.user,"password":component.password}))
            .send()?
            .error_for_status()?
            .json()?;
        self.token = response
            .pointer("/data/token")
            .and_then(Value::as_str)
            .or_else(|| response["data"].as_str())
            .context("OpenList 登录失败")?
            .into();
        let users = self.ol_get("/api/admin/user/list", &[])?;
        if let Some(user) = users["content"].as_array().and_then(|list| {
            list.iter()
                .find(|u| u["username"].as_str() == Some(&component.user))
        }) {
            let mut user = user.clone();
            let permission = user["permission"].as_u64().unwrap_or(0);
            if permission & 768 != 768 {
                user["permission"] = json!(permission | 768);
                self.ol_post("/api/admin/user/update", user)?;
                // Updating an OpenList user invalidates the previous login token.
                let response:Value=self.client.post(format!("{}/api/auth/login",self.ol_url)).json(&json!({"username":self.config.framework.openlist.user,"password":self.config.framework.openlist.password})).send()?.error_for_status()?.json()?;
                self.token = response
                    .pointer("/data/token")
                    .and_then(Value::as_str)
                    .context("OpenList 重新登录失败")?
                    .into();
            }
        }
        self.connect_openlist_bridge()?;
        self.snapshot.openlist_online = true;
        self.snapshot.openlist_url = self.ol_url.clone();
        Ok(())
    }
    fn connect_openlist_bridge(&self) -> Result<()> {
        let dump = self.rc("config/dump", json!({}))?;
        let exists = dump.get(tasks::OPENLIST_REMOTE).is_some();
        self.rc(if exists{"config/update"}else{"config/create"},json!({"name":tasks::OPENLIST_REMOTE,"type":"webdav","parameters":{"url":format!("{}/dav",self.ol_url),"vendor":"other","user":self.config.framework.openlist.user,"pass":self.config.framework.openlist.password},"opt":{"obscure":true,"nonInteractive":true}}))?;
        Ok(())
    }
    pub fn rc(&self, endpoint: &str, body: Value) -> Result<Value> {
        ensure!(!self.rc_url.is_empty(), "Rclone 未启动");
        let component = &self.config.framework.rclone;
        let response = self
            .client
            .post(format!(
                "{}/{}",
                self.rc_url,
                endpoint.trim_start_matches('/')
            ))
            .basic_auth(&component.user, Some(&component.password))
            .json(&body)
            .send()
            .context("Rclone 请求失败")?;
        let status = response.status();
        let mut value: Value = response.json().context("Rclone 返回无效数据")?;
        ensure!(
            status.is_success(),
            "Rclone {endpoint}：{}",
            value["error"].as_str().unwrap_or("请求失败")
        );
        if endpoint.trim_start_matches('/') == "mount/listmounts" {
            for mount in value["mountPoints"].as_array_mut().into_iter().flatten() {
                if let Some(fields) = mount.as_object_mut() {
                    for (old, new) in [
                        ("Fs", "fs"),
                        ("MountPoint", "mountPoint"),
                        ("MountedOn", "mountedOn"),
                    ] {
                        if let Some(value) = fields.remove(old) {
                            fields.insert(new.into(), value);
                        }
                    }
                }
            }
        }
        Ok(value)
    }
    pub fn ol_get(&self, endpoint: &str, query: &[(&str, String)]) -> Result<Value> {
        let v: Value = self
            .client
            .get(format!("{}{endpoint}", self.ol_url))
            .header("Authorization", &self.token)
            .query(query)
            .send()?
            .error_for_status()?
            .json()?;
        openlist_data(v)
    }
    pub fn ol_post(&self, endpoint: &str, body: Value) -> Result<Value> {
        let v: Value = self
            .client
            .post(format!("{}{endpoint}", self.ol_url))
            .header("Authorization", &self.token)
            .json(&body)
            .send()?
            .error_for_status()?
            .json()?;
        openlist_data(v)
    }
    pub fn refresh(&mut self) -> Result<()> {
        let dump = self.rc("config/dump", json!({}))?;
        let mut storages = Vec::new();
        for (name, data) in dump.as_object().context("无效的存储列表")? {
            if name.starts_with(".netmount-") || name.starts_with(".freedrive-") {
                continue;
            }
            storages.push(Storage {
                name: name.clone(),
                engine: "rclone".into(),
                kind: data["type"].as_str().unwrap_or("unknown").into(),
                id: None,
                status: String::new(),
            });
        }
        if self.snapshot.openlist_online {
            match self.ol_get("/api/admin/storage/list", &[("per_page", "0".into())]) {
                Ok(result) => {
                    for item in result["content"].as_array().into_iter().flatten() {
                        storages.push(Storage {
                            name: item["mount_path"]
                                .as_str()
                                .unwrap_or("")
                                .trim_start_matches('/')
                                .into(),
                            engine: "openlist".into(),
                            kind: item["driver"].as_str().unwrap_or("").into(),
                            id: item["id"].as_i64(),
                            status: item["status"].as_str().unwrap_or("").into(),
                        });
                    }
                }
                Err(e) => self.record_error(format!("OpenList：{e:#}")),
            }
        }
        self.snapshot.storages = storages;
        self.refresh_activity()
    }
    pub fn refresh_activity(&mut self) -> Result<()> {
        self.snapshot.stats = self.rc("core/stats", json!({}))?;
        self.snapshot.mounts = self.rc("mount/listmounts", json!({}))?;
        // Poll only active user-initiated jobs; global `job/list` includes internal RC polls.
        let active_ids: Vec<i64> = self
            .tracked_jobs
            .iter()
            .filter(|job| !job.finished)
            .map(|job| job.id)
            .collect();
        let mut completed_tasks = Vec::new();
        let mut poll_error = None;
        for id in active_ids {
            match self.rc("job/status", json!({"jobid": id})) {
                Ok(result) => {
                    if result["finished"].as_bool() == Some(true) {
                        let mut success = result["success"].as_bool() == Some(true);
                        let mut raw_error = if success {
                            String::new()
                        } else {
                            extract_job_error(&result)
                        };
                        if let Some((name, running)) = self
                            .running
                            .iter_mut()
                            .find(|(_, running)| running.job_id == id)
                        {
                            if running.cancelled && running.preflight.is_some() {
                                success = false;
                                raw_error = "已停止同步预检".into();
                            } else if success && let Some(check) = running.preflight.take() {
                                let name = name.clone();
                                let start =
                                    check.checked_request(&result["output"]).and_then(|body| {
                                        self.rc("sync/sync", body)?["jobid"]
                                            .as_i64()
                                            .context("组件没有返回任务编号")
                                    });
                                match start {
                                    Ok(next) => {
                                        self.running.get_mut(&name).unwrap().job_id = next;
                                        if let Some(job) =
                                            self.tracked_jobs.iter_mut().find(|job| job.id == id)
                                        {
                                            job.id = next;
                                        }
                                        if let Some(task) = self
                                            .config
                                            .task
                                            .iter_mut()
                                            .find(|task| task.name == name)
                                        {
                                            task.run_info["jobid"] = json!(next);
                                            task.run_info["msg"] = json!("运行中");
                                        }
                                        continue;
                                    }
                                    Err(err) => {
                                        success = false;
                                        raw_error = format!("{err:#}");
                                    }
                                }
                            }
                        }
                        let finished_at = chrono::Local::now().to_rfc3339();
                        if let Some(job) = self.tracked_jobs.iter_mut().find(|item| item.id == id) {
                            job.finished = true;
                            job.success = success;
                            job.error = if success {
                                String::new()
                            } else {
                                friendly_rclone_error(&raw_error)
                            };
                            job.finished_at = Some(finished_at.clone());
                            if let Some(task_name) = job.task_name.clone() {
                                completed_tasks.push((
                                    id,
                                    task_name,
                                    success,
                                    raw_error,
                                    finished_at,
                                ));
                            }
                        }
                    }
                }
                Err(err) => {
                    let text = format!("{err:#}");
                    if text.contains("job not found") {
                        let finished_at = chrono::Local::now().to_rfc3339();
                        if let Some(job) = self.tracked_jobs.iter_mut().find(|item| item.id == id) {
                            job.finished = true;
                            job.success = false;
                            job.error = "任务状态已过期或组件已重启".into();
                            job.finished_at = Some(finished_at.clone());
                            if let Some(task_name) = job.task_name.clone() {
                                completed_tasks.push((
                                    id,
                                    task_name,
                                    false,
                                    job.error.clone(),
                                    finished_at,
                                ));
                            }
                        }
                    } else {
                        poll_error = Some(err);
                    }
                }
            }
        }
        if !completed_tasks.is_empty() {
            let mut needs_save = false;
            for (job_id, name, success, raw_error, finished_at) in completed_tasks {
                let running = self.running.remove(&name);
                let can_auto_force = !success
                    && error_is_all_files_changed(&raw_error)
                    && running.as_ref().is_some_and(|item| {
                        !item.cancelled
                            && !item.used_resync
                            && !item.used_force
                            && item
                                .workdir
                                .as_deref()
                                .is_some_and(tasks::bisync_can_auto_force_all_changed)
                    })
                    && self
                        .config
                        .task
                        .iter()
                        .any(|item| item.name == name && item.task_type == "bisync");
                if can_auto_force && self.run_task_internal(&name, false, true).is_ok() {
                    self.tracked_jobs.retain(|job| job.id != job_id);
                    continue;
                }
                if let Some(task) = self.config.task.iter_mut().find(|item| item.name == name) {
                    let needs_force =
                        !success && task.task_type == "bisync" && error_needs_force(&raw_error);
                    let needs_resync = !success
                        && task.task_type == "bisync"
                        && !needs_force
                        && (error_needs_resync(&raw_error)
                            || running
                                .as_ref()
                                .and_then(|item| item.workdir.as_deref())
                                .is_some_and(|dir| {
                                    matches!(
                                        tasks::bisync_baseline(dir),
                                        Ok(BisyncBaseline::Invalid)
                                    )
                                }));
                    let friendly = if success {
                        "已完成".to_string()
                    } else {
                        friendly_rclone_error(&raw_error)
                    };
                    task.run_info = json!({
                        "error": !success,
                        "msg": friendly,
                        "rawError": raw_error,
                        "finishedAt": finished_at,
                        "needsResync": needs_resync,
                        "needsForce": needs_force,
                        "compare": running.as_ref().and_then(|item| item.compare.clone())
                    });
                    if success && task.run["mode"] == "disposable" {
                        task.enable = false;
                    }
                    needs_save = true;
                }
            }
            if needs_save {
                config::save(&self.paths, &self.config)?;
            }
        }
        self.snapshot.jobs = self.tracked_jobs.clone();
        if let Some(err) = poll_error {
            return Err(err);
        }
        Ok(())
    }

    pub fn clear_finished_jobs(&mut self) {
        self.tracked_jobs.retain(|job| !job.finished);
        self.snapshot.jobs = self.tracked_jobs.clone();
    }

    fn record_job(
        &mut self,
        id: i64,
        label: String,
        kind: &str,
        source: &RemotePath,
        target: &RemotePath,
        task_name: Option<String>,
    ) {
        self.tracked_jobs.insert(
            0,
            TrackedJob {
                id,
                label,
                kind: kind.into(),
                source: source.full(),
                target: target.full(),
                task_name,
                finished: false,
                success: false,
                error: String::new(),
                started_at: chrono::Local::now().to_rfc3339(),
                finished_at: None,
            },
        );
        // History limits must never discard jobs which still need polling.
        let mut finished = 0;
        self.tracked_jobs.retain(|job| {
            finished += usize::from(job.finished);
            !job.finished || finished <= 100
        });
        self.snapshot.jobs = self.tracked_jobs.clone();
    }

    // NetMount saves WebDAV via config/create. Rclone replaces the section, so merge
    // edits before sending and explicitly distinguish stored and freshly typed passwords.
    fn configure_webdav(
        &self,
        name: &str,
        storage: &Storage,
        params: &Value,
        existing: bool,
    ) -> Result<Value> {
        let mut merged = if existing {
            self.storage_params(storage)?
        } else {
            json!({})
        };
        if existing && merged["type"] != "webdav" {
            bail!("存储类型已改变，请重新打开设置");
        }
        let new_password = params
            .get("pass")
            .is_some_and(|pass| pass != &merged["pass"]);
        for (key, value) in params.as_object().context("存储参数必须是对象")? {
            if key != "type" {
                merged[key] = value.clone();
            }
        }
        merged
            .as_object_mut()
            .context("无效的 WebDAV 配置")?
            .remove("type");
        let url = merged["url"]
            .as_str()
            .and_then(|s| reqwest::Url::parse(s.trim()).ok())
            .context("请填写有效的 WebDAV 地址")?;
        ensure!(
            matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
            "请填写有效的 WebDAV 地址"
        );
        if let Some(user) = merged["user"].as_str() {
            ensure!(!user.contains(['\r', '\n']), "用户名不能包含换行符");
        }
        self.rc(
            "config/create",
            json!({
                "name": name, "type": "webdav", "parameters": merged,
                "opt":{"obscure":new_password,"noObscure":!new_password,"nonInteractive":true}
            }),
        )
    }

    /// Tests a storage configuration without modifying saved remotes; temporary probe is always removed.
    pub fn test_storage(&self, storage: &Storage, params: Value, existing: bool) -> Result<Value> {
        if storage.engine == "openlist" {
            ensure!(self.snapshot.openlist_online, "OpenList 服务未连接");
            ensure!(!storage.kind.trim().is_empty(), "请选择存储类型");
            return Ok(json!({
                "ok": true,
                "engine": "openlist",
                "summary": "OpenList 服务正常，保存后即可浏览此存储"
            }));
        }
        ensure!(!storage.kind.trim().is_empty(), "请选择存储类型");
        ensure!(params.is_object(), "存储参数必须是对象");
        let probe_name = format!(".freedrive-test-{}", config::random(8));
        let probe_result = (|| -> Result<Value> {
            let created = if storage.kind == "webdav" {
                self.configure_webdav(&probe_name, storage, &params, existing)?
            } else if existing
                && !storage.name.is_empty()
                && let Ok(previous) = self.rc("config/get", json!({"name": storage.name}))
            {
                // Clone stored config with noObscure, then apply only changed keys with obscure=true
                // so unchanged obscured secrets are never double-obscured when another field changes.
                let mut created = self.rc(
                    "config/create",
                    json!({
                        "name": probe_name,
                        "type": storage.kind,
                        "parameters": previous,
                        "opt": {"noObscure": true, "nonInteractive": true}
                    }),
                )?;
                let mut diff = params;
                if let Some(map) = diff.as_object_mut() {
                    map.retain(|key, value| {
                        key != "type" && !same_parameter(value, &previous[key])
                    });
                    if !map.is_empty() {
                        created = self.rc(
                            "config/update",
                            json!({
                                "name": probe_name,
                                "type": storage.kind,
                                "parameters": diff,
                                "opt": {"obscure": true, "nonInteractive": true}
                            }),
                        )?;
                    }
                }
                created
            } else {
                self.rc(
                    "config/create",
                    json!({
                        "name": probe_name,
                        "type": storage.kind,
                        "parameters": params,
                        "opt": {"obscure": true, "nonInteractive": true}
                    }),
                )?
            };
            if created["State"]
                .as_str()
                .is_some_and(|state| !state.is_empty())
            {
                return Ok(json!({
                    "ok": true,
                    "needsAuth": true,
                    "summary": "参数格式有效，保存后按提示完成网页授权即可使用"
                }));
            }
            let fs_name = format!("{probe_name}:");
            let info = self.rc("operations/fsinfo", json!({"fs": fs_name}))?;
            let list = self.rc("operations/list", json!({"fs": fs_name, "remote": ""}))?;
            let count = list["list"]
                .as_array()
                .map(|items| items.len())
                .unwrap_or(0);
            let caps = tasks::BisyncCapabilities::from_fsinfo(&info, &info);
            let compare = caps.negotiated_compare("auto");
            Ok(json!({
                "ok": true,
                "itemCount": count,
                "supportsModTime": caps.supports_modtime,
                "commonHash": caps.common_hash,
                "compare": compare
            }))
        })();
        self.rc("config/delete", json!({"name": probe_name}))
            .context("清理测试连接失败")?;
        probe_result
            .map_err(|err| anyhow::anyhow!("{}", friendly_rclone_error(&format!("{err:#}"))))
    }
    pub fn providers(&self, engine: &str) -> Result<Value> {
        if engine == "rclone" {
            Ok(self.rc("config/providers", json!({}))?["providers"].clone())
        } else {
            self.ol_get("/api/admin/driver/list", &[])
        }
    }
    pub fn storage_params(&self, storage: &Storage) -> Result<Value> {
        if storage.engine == "rclone" {
            self.rc("config/get", json!({"name":storage.name}))
        } else {
            self.ol_get(
                "/api/admin/storage/get",
                &[("id", storage.id.context("缺少存储编号")?.to_string())],
            )
        }
    }
    pub fn save_storage(
        &mut self,
        storage: &Storage,
        params: Value,
        existing: bool,
    ) -> Result<Value> {
        config::validate_storage_name(&storage.name)?;
        ensure!(
            existing
                || !self
                    .snapshot
                    .storages
                    .iter()
                    .any(|item| item.name == storage.name),
            "存储名称已经存在"
        );
        if storage.engine == "rclone" {
            if storage.kind == "webdav" {
                let result = self.configure_webdav(&storage.name, storage, &params, existing)?;
                self.refresh()?;
                return Ok(result);
            }
            let mut params = params;
            ensure!(params.is_object(), "存储参数必须是对象");
            if existing {
                let previous = self.rc("config/get", json!({"name":storage.name}))?;
                // Config/get returns obscured passwords. Never obscure unchanged secrets again.
                params
                    .as_object_mut()
                    .unwrap()
                    .retain(|key, value| key != "type" && !same_parameter(value, &previous[key]));
                if params.as_object().unwrap().is_empty() {
                    return Ok(Value::Null);
                }
            }
            let result=self.rc(if existing{"config/update"}else{"config/create"},json!({"name":storage.name,"type":storage.kind,"parameters":params,"opt":{"obscure":true,"nonInteractive":true}}))?;
            self.refresh()?;
            Ok(result)
        } else {
            let mut body = params;
            body["driver"] = json!(storage.kind);
            body["mount_path"] = json!(format!("/{}", storage.name));
            if let Some(id) = storage.id {
                body["id"] = json!(id);
            }
            if body["addition"].is_object() {
                body["addition"] = json!(serde_json::to_string(&body["addition"])?);
            }
            let result = self.ol_post(
                if existing {
                    "/api/admin/storage/update"
                } else {
                    "/api/admin/storage/create"
                },
                body,
            )?;
            self.refresh()?;
            Ok(result)
        }
    }
    pub fn delete_storage(&mut self, storage: &Storage) -> Result<()> {
        ensure!(
            !self
                .config
                .task
                .iter()
                .any(|t| t.source.storage_name == storage.name
                    || t.target.storage_name == storage.name),
            "请先删除引用此存储的任务"
        );
        for m in self
            .config
            .mount
            .lists
            .clone()
            .into_iter()
            .filter(|m| m.storage_name == storage.name)
        {
            self.unmount(&m.mount_path)?;
        }
        if storage.engine == "rclone" {
            self.rc("config/delete", json!({"name":storage.name}))?;
        } else {
            let v: Value = self
                .client
                .post(format!("{}/api/admin/storage/delete", self.ol_url))
                .header("Authorization", &self.token)
                .query(&[("id", storage.id.context("缺少存储编号")?)])
                .send()?
                .error_for_status()?
                .json()?;
            openlist_data(v)?;
        }
        self.config
            .mount
            .lists
            .retain(|m| m.storage_name != storage.name);
        config::save(&self.paths, &self.config)?;
        self.refresh()
    }
    pub fn rename_storage(&mut self, old: &str, storage: &Storage, params: Value) -> Result<()> {
        config::validate_storage_name(&storage.name)?;
        ensure!(
            !self
                .snapshot
                .storages
                .iter()
                .any(|s| s.name == storage.name),
            "存储名称已经存在"
        );
        let referenced: Vec<_> = self
            .config
            .mount
            .lists
            .iter()
            .filter(|m| m.storage_name == old)
            .cloned()
            .collect();
        for mount in &referenced {
            self.unmount(&mount.mount_path)?;
        }
        if storage.engine == "rclone" {
            let previous = self.rc("config/get", json!({"name":old}))?;
            self.rc("config/create",json!({"name":storage.name,"type":storage.kind,"parameters":previous,"opt":{"noObscure":true,"nonInteractive":true}}))?;
            let result = self.save_storage(storage, params, true)?;
            ensure!(
                !result["State"]
                    .as_str()
                    .is_some_and(|state| !state.is_empty()),
                "新存储需要完成授权，旧存储已保留"
            );
            self.rc("config/delete", json!({"name":old}))?;
        } else {
            self.save_storage(storage, params, true)?;
        }
        for mount in &mut self.config.mount.lists {
            if mount.storage_name == old {
                mount.storage_name = storage.name.clone();
            }
        }
        for task in &mut self.config.task {
            if task.source.storage_name == old {
                task.source.storage_name = storage.name.clone();
            }
            if task.target.storage_name == old {
                task.target.storage_name = storage.name.clone();
            }
        }
        config::save(&self.paths, &self.config)?;
        self.refresh()
    }
    pub fn remote(&self, name: &str, path: &str) -> Result<RemotePath> {
        if name == "@local" {
            return RemotePath::local(Path::new(path), path.ends_with('/') || path.ends_with('\\'));
        }
        let storage = self
            .snapshot
            .storages
            .iter()
            .find(|s| s.name == name)
            .context("找不到存储")?;
        RemotePath::storage(name, path, storage.engine == "openlist")
    }
    pub fn remote_dir(&self, name: &str, path: &str) -> Result<RemotePath> {
        if name == "@local" {
            ensure!(!path.trim().is_empty(), "请选择本地文件夹");
            return RemotePath::local_dir(Path::new(path.trim()));
        }
        let storage = self
            .snapshot
            .storages
            .iter()
            .find(|item| item.name == name)
            .context("找不到存储")?;
        RemotePath::storage_dir(name, path, storage.engine == "openlist")
    }
    pub fn fsinfo(&self, remote: &RemotePath) -> Result<Value> {
        let fs = if !remote.directory || remote.fs.ends_with(':') {
            remote.fs.clone()
        } else {
            remote.full()
        };
        self.rc("operations/fsinfo", json!({"fs": fs}))
    }
    pub fn files(&self, name: &str, path: &str) -> Result<Vec<FileEntry>> {
        let remote = self.remote(name, path)?;
        let result = self.rc(
            "operations/list",
            json!({"fs":remote.fs,"remote":remote.remote}),
        )?;
        let mut files: Vec<FileEntry> =
            serde_json::from_value(result["list"].clone()).context("文件列表格式无效")?;
        if remote.fs == format!("{}:", tasks::OPENLIST_REMOTE) {
            let prefix = format!("{}/", name.trim_matches('/'));
            for file in &mut files {
                if let Some(path) = file.path.trim_start_matches('/').strip_prefix(&prefix) {
                    file.path = path.into();
                }
            }
        }
        files.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(files)
    }
    pub fn mkdir(&self, name: &str, path: &str) -> Result<()> {
        let p = self.remote(name, path)?;
        ensure!(!p.remote.is_empty(), "请输入文件夹名称");
        self.rc("operations/mkdir", json!({"fs":p.fs,"remote":p.remote}))?;
        Ok(())
    }
    pub fn transfer(
        &mut self,
        kind: &str,
        source: &RemotePath,
        target: &RemotePath,
        parameters: &Value,
    ) -> Result<i64> {
        let label = default_transfer_label(kind, source, target);
        self.transfer_labeled(kind, source, target, parameters, label, None)
    }
    fn transfer_labeled(
        &mut self,
        kind: &str,
        source: &RemotePath,
        target: &RemotePath,
        parameters: &Value,
        label: String,
        task_name: Option<String>,
    ) -> Result<i64> {
        ensure!(
            matches!(kind, "copy" | "move" | "delete"),
            "请通过同步任务运行同步"
        );
        let (endpoint, mut body) = transfer_plan(kind, source, target, parameters)?;
        if task_name.is_none() {
            self.ensure_not_syncing(source, target)?;
        }
        // On generic WebDAV equal length alone is not sufficient to overwrite or remove a source.
        if matches!(kind, "copy" | "move")
            && [source, target].iter().any(|path| {
                path.fs == format!("{}:", tasks::OPENLIST_REMOTE)
                    || self
                        .snapshot
                        .storages
                        .iter()
                        .any(|s| s.kind == "webdav" && path.fs.strip_suffix(':') == Some(&s.name))
            })
        {
            let caps = tasks::BisyncCapabilities::from_fsinfo(
                &self.fsinfo(source)?,
                &self.fsinfo(target)?,
            );
            if !caps.common_hash && !caps.supports_modtime {
                body["_config"] = json!({"IgnoreTimes":true});
            }
        }
        let id = self.rc(endpoint, body)?["jobid"]
            .as_i64()
            .context("组件没有返回任务编号")?;
        self.record_job(id, label, kind, source, target, task_name);
        Ok(id)
    }
    fn ensure_not_syncing(&self, source: &RemotePath, target: &RemotePath) -> Result<()> {
        ensure!(
            !self
                .tracked_jobs
                .iter()
                .filter(|job| !job.finished && job.task_name.is_some())
                .any(|job| paths_in_use(job, source, target)),
            "任务正在使用此路径，请稍后再试"
        );
        Ok(())
    }
    pub fn rename_file(&mut self, source: &RemotePath, target: &RemotePath) -> Result<Value> {
        self.ensure_not_syncing(source, target)?;
        ensure!(
            !tasks::overlaps(&source.full(), &target.full()),
            "来源和目标不能相同或互相包含"
        );
        let (endpoint, body) = if source.directory {
            (
                "sync/move",
                json!({"srcFs":source.full(),"dstFs":target.full(),"createEmptySrcDirs":true,"deleteEmptySrcDirs":true,"_async":true}),
            )
        } else {
            (
                "operations/movefile",
                json!({"srcFs":source.fs,"srcRemote":source.remote,"dstFs":target.fs,"dstRemote":target.remote,"_async":true}),
            )
        };
        let result = self.rc(endpoint, body)?;
        if let Some(id) = result["jobid"].as_i64() {
            let label = format!("重命名 · {}", source.full());
            self.record_job(id, label, "move", source, target, None);
        }
        Ok(result)
    }
    pub fn stop_job(&mut self, id: i64) -> Result<()> {
        if let Some(running) = self.running.values_mut().find(|r| r.job_id == id) {
            running.cancelled = true;
        }
        self.rc("job/stop", json!({"jobid": id}))?;
        self.refresh_activity()
    }
    pub fn stop_task(&mut self, name: &str) -> Result<()> {
        if let Some(running) = self.running.get(name) {
            let id = running.job_id;
            return self.stop_job(id);
        }
        Ok(())
    }
    pub fn mount(&self, m: &Mount) -> Result<()> {
        let resolved_path = self.resolve_mount_path(&m.mount_path)?;
        let remote = self.remote(&m.storage_name, "/")?;
        let normalized = config::normalize_mount_parameters(&m.parameters);
        let mut options = normalized["mountOpt"].clone();
        let mount_type = options.as_object_mut().and_then(|o| o.remove("MountType"));
        let path = if cfg!(windows) && resolved_path.len() == 2 && resolved_path.ends_with(':') {
            format!("{resolved_path}\\")
        } else {
            resolved_path
        };
        let mut body = json!({
            "fs": remote.full(),
            "mountPoint": path,
            "vfsOpt": normalized["vfsOpt"],
            "mountOpt": options
        });
        if let Some(kind) = mount_type.and_then(|value| {
            value
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(String::from)
        }) {
            body["mountType"] = json!(if matches!(kind.as_str(), "fuse-t" | "macfuse") {
                "mount"
            } else {
                &kind
            });
        }
        self.rc("mount/mount", body)?;
        Ok(())
    }
    fn resolve_mount_path(&self, raw: &str) -> Result<String> {
        let trimmed = raw.trim();
        ensure!(!trimmed.is_empty(), "请输入挂载位置");
        if trimmed == "*" {
            let used: Vec<String> = self
                .config
                .mount
                .lists
                .iter()
                .map(|item| item.mount_path.clone())
                .collect();
            return platform::available_drive_letters(&used)
                .into_iter()
                .next()
                .context("没有可用的空闲盘符");
        }
        if let Some(rest) = trimmed.strip_prefix("~/Desktop/") {
            let desktop = platform::desktop_dir().context("无法获取系统桌面目录")?;
            return Ok(desktop.join(rest).to_string_lossy().into_owned());
        }
        Ok(trimmed.into())
    }
    pub fn unmount(&self, path: &str) -> Result<()> {
        let mounts = self.rc("mount/listmounts", json!({}))?;
        if let Some(actual) = mounts["mountPoints"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["mountPoint"].as_str())
            .find(|p| mount_key(p) == mount_key(path))
        {
            self.rc("mount/unmount", json!({"mountPoint":actual}))?;
        }
        Ok(())
    }
    pub fn save_mount(&mut self, m: Mount, old: Option<String>) -> Result<()> {
        self.remote(&m.storage_name, "/")?;
        let mut mount = m;
        mount.mount_path = self.resolve_mount_path(&mount.mount_path)?;
        mount.parameters = config::normalize_mount_parameters(&mount.parameters);
        ensure!(
            !self
                .config
                .mount
                .lists
                .iter()
                .any(
                    |existing| mount_key(&existing.mount_path) == mount_key(&mount.mount_path)
                        && old.as_deref().map(mount_key) != Some(mount_key(&existing.mount_path))
                ),
            "挂载位置已经存在"
        );
        if let Some(old) = old {
            self.unmount(&old)?;
            self.config.mount.lists.retain(|x| x.mount_path != old);
        }
        self.config.mount.lists.push(mount);
        config::save(&self.paths, &self.config)
    }
    pub fn save_and_mount(&mut self, mount: Mount, old: Option<String>) -> Result<String> {
        self.save_mount(mount, old)?;
        let saved = self
            .config
            .mount
            .lists
            .last()
            .cloned()
            .context("保存挂载失败")?;
        self.mount(&saved)?;
        self.refresh_activity()?;
        Ok(saved.mount_path)
    }
    pub fn delete_mount(&mut self, path: &str) -> Result<()> {
        self.unmount(path)?;
        self.config.mount.lists.retain(|m| m.mount_path != path);
        config::save(&self.paths, &self.config)
    }
    pub fn save_task(&mut self, mut task: Task, old: Option<String>) -> Result<()> {
        ensure!(!task.name.trim().is_empty(), "请输入任务名称");
        ensure!(
            !self
                .config
                .task
                .iter()
                .any(|t| t.name == task.name && old.as_deref() != Some(t.name.as_str())),
            "任务名称已经存在"
        );
        tasks::next_run(&task.run, chrono::Local::now())?;
        let (source, target) = self.resolve_task_endpoints(&task)?;
        if task.task_type == "bisync" {
            tasks::bisync_request(
                &source,
                &target,
                &task.parameters,
                Default::default(),
                &self.paths.data,
                false,
                false,
            )?;
        } else {
            transfer_plan(&task.task_type, &source, &target, &task.parameters)?;
        }
        if let Some(previous) = self
            .config
            .task
            .iter()
            .find(|t| Some(&t.name) == old.as_ref())
        {
            if previous.task_type != task.task_type
                || previous.source.path != task.source.path
                || previous.target.path != task.target.path
                || previous.source.storage_name != task.source.storage_name
                || previous.target.storage_name != task.target.storage_name
            {
                task.run_info = json!({});
            } else if task.task_type == "bisync"
                && (previous.parameters["compare"] != task.parameters["compare"]
                    || previous.parameters["filterRules"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .ne(task.parameters["filterRules"]
                            .as_array()
                            .into_iter()
                            .flatten())
                    || previous.parameters["skipTempFiles"] != task.parameters["skipTempFiles"])
            {
                mark_invalid_baseline(&mut task);
            }
        }
        if let Some(old) = old {
            ensure!(!self.running.contains_key(&old), "请先停止正在运行的任务");
            self.config.task.retain(|t| t.name != old);
            self.schedule.remove(&old);
        }
        if task.enable
            && task.run["mode"] != "start"
            && let Some(next) = tasks::next_run(&task.run, chrono::Local::now())?
        {
            self.schedule.insert(task.name.clone(), next);
        }
        self.config.task.push(task);
        config::save(&self.paths, &self.config)
    }
    fn resolve_task_endpoints(&self, task: &Task) -> Result<(RemotePath, RemotePath)> {
        let dir_only = matches!(task.task_type.as_str(), "sync" | "bisync");
        let transfer = matches!(task.task_type.as_str(), "copy" | "move");
        // Native folder dialogs used to save paths without a directory separator.
        let local_folder = |path: &TaskPath| {
            transfer && path.storage_name == "@local" && Path::new(&path.path).is_dir()
        };
        let source = if dir_only || local_folder(&task.source) {
            self.remote_dir(&task.source.storage_name, &task.source.path)?
        } else {
            self.remote(&task.source.storage_name, &task.source.path)?
        };
        let target = if task.task_type == "delete" {
            source.clone()
        } else if dir_only || (!source.directory && local_folder(&task.target)) {
            self.remote_dir(&task.target.storage_name, &task.target.path)?
        } else {
            self.remote(&task.target.storage_name, &task.target.path)?
        };
        Ok((source, target))
    }
    pub fn test_webdav_write(&self, name: &str) -> Result<()> {
        ensure!(!self.running.contains_key(name), "任务正在运行");
        let task = self
            .config
            .task
            .iter()
            .find(|task| task.name == name)
            .context("找不到任务")?;
        let (storage, endpoint) = self
            .snapshot
            .webdav_auth_failure(task)
            .context("请重新检查任务状态")?;
        let folder = self.remote_dir(&storage.name, &endpoint.path)?;
        self.rc(
            "operations/list",
            json!({"fs":folder.fs,"remote":folder.remote,"opt":{"dirsOnly":true}}),
        )
        .map_err(|err| anyhow::anyhow!("{}", friendly_rclone_error(&err.to_string())))?;
        let staging = tempfile::tempdir_in(&self.paths.data)?;
        let filename = format!("FreeDrive-{}.tmp", config::random(24));
        fs::write(staging.path().join(&filename), b"FreeDrive")?;
        let remote = folder.full();
        self.rc(
            "operations/copyfile",
            json!({
                "srcFs": staging.path(), "srcRemote": filename,
                "dstFs": remote, "dstRemote": filename,
                "_config": {"Immutable": true}
            }),
        )
        .map_err(|err| {
            anyhow::anyhow!("写入验证失败：{}", friendly_rclone_error(&err.to_string()))
        })?;
        self.rc(
            "operations/deletefile",
            json!({"fs":remote, "remote":filename}),
        )
        .with_context(|| format!("写入成功，清理失败，请检查 {remote}/{filename}"))?;
        Ok(())
    }
    fn task_busy(&self, source: &RemotePath, target: &RemotePath) -> bool {
        self.tracked_jobs
            .iter()
            .any(|job| !job.finished && paths_in_use(job, source, target))
    }
    pub fn run_task(&mut self, name: &str) -> Result<()> {
        self.launch_task(name, false, false)
    }
    pub fn resync_task(&mut self, name: &str) -> Result<()> {
        self.launch_task(name, true, false)
    }
    pub fn force_bisync_task(&mut self, name: &str) -> Result<()> {
        self.launch_task(name, false, true)
    }
    fn launch_task(&mut self, name: &str, resync: bool, force: bool) -> Result<()> {
        ensure!(!self.running.contains_key(name), "任务正在运行");
        if let Some(task) = self.config.task.iter().find(|t| t.name == name)
            && let Ok((source, target)) = self.resolve_task_endpoints(task)
        {
            ensure!(
                !self.task_busy(&source, &target),
                "另一个任务正在使用相同目录，请稍后再运行"
            );
        }
        let Err(err) = self.run_task_internal(name, resync, force) else {
            return Ok(());
        };
        let raw = format!("{err:#}");
        let message = friendly_rclone_error(&raw);
        if let Some(task) = self.config.task.iter_mut().find(|task| task.name == name)
            && (task.run_info["needsResync"] != true || resync || task.parameters["resync"] == true)
        {
            let rebuild = task.run_info["needsResync"] == true;
            task.run_info = json!({"error":true,"rawError":raw,"msg":message,"needsResync":rebuild,"finishedAt":chrono::Local::now().to_rfc3339()});
            config::save(&self.paths, &self.config)?;
        }
        bail!("{message}")
    }
    fn run_task_internal(
        &mut self,
        name: &str,
        force_resync: bool,
        force_safety_override: bool,
    ) -> Result<()> {
        ensure!(!self.running.contains_key(name), "任务正在运行");
        let t = self
            .config
            .task
            .iter()
            .find(|t| t.name == name)
            .context("找不到任务")?
            .clone();
        let (source, target) = self.resolve_task_endpoints(&t)?;
        if matches!(t.task_type.as_str(), "sync" | "bisync") {
            for endpoint in [&t.source, &t.target] {
                if endpoint.storage_name == "@local" {
                    let local_path = Path::new(endpoint.path.trim());
                    ensure!(
                        local_path.is_dir(),
                        "本地文件夹不存在：{}",
                        local_path.display()
                    );
                }
            }
        }
        let label = format!("{} · {}", task_kind_label(&t.task_type), t.name);
        let mut preflight = None;
        let (id, used_resync, used_force, workdir, compare) = if t.task_type == "bisync" {
            let workdir = self
                .paths
                .data
                .join("bisync")
                .join(tasks::bisync_workdir_key(&source.full(), &target.full()));
            fs::create_dir_all(&workdir)?;
            let baseline = tasks::bisync_baseline(&workdir)?;
            let explicit = force_resync || t.parameters["resync"] == true;
            if (baseline == BisyncBaseline::Invalid || t.run_info["needsResync"] == true)
                && !explicit
            {
                let task = self
                    .config
                    .task
                    .iter_mut()
                    .find(|task| task.name == name)
                    .unwrap();
                mark_invalid_baseline(task);
                config::save(&self.paths, &self.config)?;
                bail!("同步记录已失效，请核对两端文件后重建基线");
            }
            let info1 = self.fsinfo(&source).context("无法读取目录一的存储能力")?;
            let info2 = self.fsinfo(&target).context("无法读取目录二的存储能力")?;
            let caps = tasks::BisyncCapabilities::from_fsinfo(&info1, &info2);
            let compare =
                caps.negotiated_compare(t.parameters["compare"].as_str().unwrap_or("auto"));
            if !explicit
                && baseline == BisyncBaseline::Ready
                && t.run_info["compare"]
                    .as_str()
                    .is_some_and(|old| old != compare)
            {
                let task = self
                    .config
                    .task
                    .iter_mut()
                    .find(|task| task.name == name)
                    .unwrap();
                mark_invalid_baseline(task);
                config::save(&self.paths, &self.config)?;
                bail!("比对方式已改变，请核对两端文件后重建基线");
            }
            let auto_resync = explicit || baseline == BisyncBaseline::Initial;
            if auto_resync {
                // Ensure newly specified remote subfolders exist before the first WebDAV bisync.
                for (endpoint, resolved) in [(&t.source, &source), (&t.target, &target)] {
                    if endpoint.storage_name != "@local" && !resolved.remote.is_empty() {
                        let listing = self.rc("operations/list",json!({"fs":resolved.fs,"remote":resolved.remote,"opt":{"dirsOnly":true}}));
                        if let Err(err) = listing {
                            let reason = err.to_string().to_ascii_lowercase();
                            if !reason.contains("directory not found") && !reason.contains("404") {
                                return Err(err);
                            }
                            self.rc(
                                "operations/mkdir",
                                json!({"fs": resolved.fs, "remote": resolved.remote}),
                            )
                            .context("无法创建或访问同步目录")?;
                        }
                    }
                }
            }
            let (endpoint, body) = tasks::bisync_request(
                &source,
                &target,
                &t.parameters,
                caps,
                &workdir,
                auto_resync,
                force_safety_override,
            )?;
            let compare_used = body["compare"].as_str().map(String::from);
            let used_resync = body["resync"].as_bool().unwrap_or(false);
            let used_force = body["force"].as_bool().unwrap_or(false);
            let id = self.rc(endpoint, body)?["jobid"]
                .as_i64()
                .context("组件没有返回任务编号")?;
            self.record_job(
                id,
                label,
                &t.task_type,
                &source,
                &target,
                Some(t.name.clone()),
            );
            (id, used_resync, used_force, Some(workdir), compare_used)
        } else if t.task_type == "sync" {
            let (_, mut request) =
                tasks::transfer_request("sync", &source, &target, &t.parameters)?;
            let caps = tasks::BisyncCapabilities::from_fsinfo(
                &self.fsinfo(&source)?,
                &self.fsinfo(&target)?,
            );
            let download = !caps.common_hash && !caps.supports_modtime;
            if caps.common_hash {
                request["_config"] = json!({"CheckSum":true});
            }
            let mut check = json!({"srcFs":source.full(),"dstFs":target.full(),"match":true,"download":download,"_async":true});
            if let Some(filter) = request.get("_filter") {
                check["_filter"] = filter.clone();
            }
            let id = self.rc("operations/check", check)?["jobid"]
                .as_i64()
                .context("组件没有返回任务编号")?;
            self.record_job(
                id,
                label,
                &t.task_type,
                &source,
                &target,
                Some(t.name.clone()),
            );
            preflight = Some(SyncCheck {
                request,
                download,
                delete_percent: t.parameters["maxDelete"].as_u64().unwrap_or(50).min(100),
            });
            (id, false, false, None, None)
        } else {
            let id = self.transfer_labeled(
                &t.task_type,
                &source,
                &target,
                &t.parameters,
                label,
                Some(t.name.clone()),
            )?;
            (id, false, false, None, None)
        };
        self.running.insert(
            name.into(),
            RunningTask {
                job_id: id,
                used_resync,
                used_force,
                workdir,
                compare,
                preflight,
                cancelled: false,
            },
        );
        if let Some(t) = self.config.task.iter_mut().find(|t| t.name == name) {
            if used_resync {
                t.parameters["resync"] = json!(false);
            }
            t.run_info = json!({
                "jobid": id,
                "msg": if t.task_type == "sync" {"正在核对文件和删除数量"} else if used_resync { "正在建立基线并同步" } else { "运行中" },
                "error": false,
                "needsResync": false,
                "needsForce": false
            });
        }
        config::save(&self.paths, &self.config)
    }
    pub fn delete_task(&mut self, name: &str) -> Result<()> {
        ensure!(!self.running.contains_key(name), "请先停止正在运行的任务");
        self.config.task.retain(|t| t.name != name);
        self.schedule.remove(name);
        config::save(&self.paths, &self.config)
    }
    fn reset_schedule(&mut self) -> Result<()> {
        self.schedule.clear();
        for index in 0..self.config.task.len() {
            let task = &self.config.task[index];
            if task.task_type != "bisync" {
                continue;
            }
            if let Ok((source, target)) = self.resolve_task_endpoints(task) {
                let dir = self
                    .paths
                    .data
                    .join("bisync")
                    .join(tasks::bisync_workdir_key(&source.full(), &target.full()));
                if matches!(tasks::bisync_baseline(&dir), Ok(BisyncBaseline::Invalid)) {
                    mark_invalid_baseline(&mut self.config.task[index]);
                }
            }
        }
        for task in self.config.task.clone().into_iter().filter(|t| t.enable) {
            match tasks::next_run(&task.run, chrono::Local::now()) {
                Ok(Some(next)) => {
                    self.schedule.insert(task.name, next);
                }
                Ok(None) => {}
                Err(error) => {
                    self.record_error(format!("任务 {} 的计划无效：{error:#}", task.name))
                }
            }
        }
        Ok(())
    }
    pub fn tick(&mut self) {
        if !self.started {
            return;
        }
        if !self
            .rclone
            .as_mut()
            .is_some_and(|p| p.running().unwrap_or(false))
        {
            if self.snapshot.rclone_online {
                self.interrupt_jobs();
                if let Err(err) = config::save(&self.paths, &self.config) {
                    self.record_error(format!("保存任务结果失败：{err:#}"));
                }
            }
            self.snapshot.rclone_online = false;
        }
        let now = chrono::Local::now();
        let due: Vec<_> = self
            .schedule
            .iter()
            .filter(|(_, due)| **due <= now)
            .map(|(name, _)| name.clone())
            .collect();
        for name in due {
            if self.running.contains_key(&name) {
                if let Some(task) = self.config.task.iter().find(|t| t.name == name)
                    && matches!(task.run["mode"].as_str(), Some("interval" | "time"))
                    && let Ok(Some(next)) = tasks::next_run(&task.run, now)
                {
                    self.schedule.insert(name, next);
                } else {
                    self.schedule.remove(&name);
                }
                continue;
            }
            if !self.snapshot.rclone_online {
                continue;
            }
            let Some(task) = self
                .config
                .task
                .iter()
                .find(|task| task.name == name && task.enable)
            else {
                self.schedule.remove(&name);
                continue;
            };
            if self
                .resolve_task_endpoints(task)
                .is_ok_and(|(src, dst)| self.task_busy(&src, &dst))
            {
                continue;
            }
            let awaiting_rebuild = task.run_info["needsForce"] == true
                || task.run_info["needsResync"] == true && task.parameters["resync"] != true
                || task.run_info["rawError"]
                    .as_str()
                    .is_some_and(authentication_failed);
            if !awaiting_rebuild && let Err(e) = self.run_task(&name) {
                self.record_error(format!("{name}：{e:#}"));
            }
            self.schedule.remove(&name);
            if let Some(task) = self.config.task.iter().find(|t| t.name == name)
                && matches!(task.run["mode"].as_str(), Some("time" | "interval"))
                && let Ok(Some(next)) = tasks::next_run(&task.run, now)
            {
                self.schedule.insert(name, next);
            }
            if let Err(e) = config::save(&self.paths, &self.config) {
                self.record_error(format!("保存任务结果失败：{e:#}"));
            }
        }
        let rc_alive = self.snapshot.rclone_online;
        let ol_alive = self
            .openlist
            .as_mut()
            .is_some_and(|p| p.running().unwrap_or(false));
        self.snapshot.openlist_online = ol_alive;
        if self.config.settings.auto_recover_components
            && self.last_recovery.elapsed() > Duration::from_secs(15)
            && (!rc_alive || !ol_alive)
        {
            self.last_recovery = Instant::now();
            if !rc_alive {
                self.rclone.take();
                if let Err(e) = self.start_rclone() {
                    self.record_error(format!("恢复 Rclone 失败：{e:#}"));
                } else {
                    // A restarted RC server may reuse job IDs from the previous process.
                    self.tracked_jobs.clear();
                    self.snapshot.jobs.clear();
                    if ol_alive && let Err(err) = self.connect_openlist_bridge() {
                        self.record_error(format!("恢复 OpenList 连接失败：{err:#}"));
                    }
                    if let Err(err) = self.refresh() {
                        self.record_error(format!("刷新存储失败：{err:#}"));
                    }
                }
            }
            if !ol_alive {
                self.openlist.take();
                if let Err(e) = self.start_openlist() {
                    self.openlist.take();
                    self.token.clear();
                    self.record_error(format!("恢复 OpenList 失败：{e:#}"));
                }
            }
        }
        if rc_alive && let Err(e) = self.refresh_activity() {
            self.record_error(format!("读取活动失败：{e:#}"));
        }
    }
    pub fn update_settings(&mut self, settings: config::Settings) -> Result<()> {
        let mut next = self.config.clone();
        // Preserve live window bounds when other settings are saved from the Settings page.
        let window = next.settings.window.clone();
        next.settings = settings;
        if next.settings.window == WindowState::default() && window != WindowState::default() {
            next.settings.window = window;
        }
        config::save(&self.paths, &next)?;
        self.config = next;
        Ok(())
    }
    pub fn save_window_state(&mut self, window: WindowState) -> Result<()> {
        if self.config.settings.window == window {
            return Ok(());
        }
        self.config.settings.window = window;
        config::save(&self.paths, &self.config)
    }
    pub fn import(&mut self, source: &Path) -> Result<()> {
        let staging = tempfile::tempdir_in(&self.paths.data)?;
        let imported = Paths::at(staging.path().join("import"))?;
        config::import_netmount(source, &imported)?;
        self.shutdown()?;
        // Retain the previous profile as a dated local backup for rollback.
        let backup = self.paths.data.join(format!(
            "before-import-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
        ));
        fs::create_dir(&backup)?;
        let mut backed_up = Vec::new();
        let mut installed = Vec::new();
        let result = (|| -> Result<()> {
            for name in ["config.json", "rclone.conf", "openlist"] {
                let from = self.paths.data.join(name);
                if from.exists() {
                    fs::rename(&from, backup.join(name))?;
                    backed_up.push(name);
                }
            }
            for name in ["rclone.conf", "openlist", "config.json"] {
                let from = imported.data.join(name);
                if from.exists() {
                    fs::rename(from, self.paths.data.join(name))?;
                    installed.push(name);
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            for name in installed {
                fs::rename(self.paths.data.join(name), imported.data.join(name))
                    .context("导入失败且无法回退新文件，请从 before-import 目录恢复")?;
            }
            for name in backed_up {
                fs::rename(backup.join(name), self.paths.data.join(name))
                    .context("导入失败且无法恢复备份")?;
            }
            self.start()?;
            return Err(error).context("导入失败，已恢复原配置");
        }
        self.config = config::load(&self.paths)?;
        self.start()
    }
    pub fn import_alist(&mut self, input: Value) -> Result<Value> {
        let items = input
            .as_array()
            .or_else(|| input["content"].as_array())
            .or_else(|| input.pointer("/data/content").and_then(Value::as_array))
            .context("不支持的 AList/OpenList 导出格式")?;
        let mut success = 0;
        let mut skipped = 0;
        let mut errors = Vec::new();
        for item in items {
            let name = item["mount_path"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches('/');
            let driver = item["driver"].as_str().unwrap_or("");
            if name.is_empty() || driver.is_empty() {
                errors.push("存储缺少名称或驱动".to_string());
                continue;
            }
            if self.snapshot.storages.iter().any(|s| s.name == name) {
                skipped += 1;
                continue;
            }
            let storage = Storage {
                name: name.into(),
                engine: "openlist".into(),
                kind: driver.into(),
                id: None,
                status: String::new(),
            };
            let mut params = item.clone();
            if let Some(map) = params.as_object_mut() {
                map.remove("id");
                map.remove("status");
                map.remove("modified");
            }
            if params.get("webdav_policy").is_none() {
                params["webdav_policy"] = json!("native_proxy");
            }
            match self.save_storage(&storage, params, false) {
                Ok(_) => success += 1,
                Err(e) => errors.push(format!("{name}：{e:#}")),
            }
        }
        Ok(json!({"total":items.len(),"success":success,"skipped":skipped,"errors":errors}))
    }
    pub fn restart(&mut self) -> Result<()> {
        self.shutdown()?;
        self.tracked_jobs.clear();
        self.snapshot.jobs.clear();
        self.snapshot.errors.clear();
        self.start()
    }
    pub fn shutdown(&mut self) -> Result<()> {
        self.started = false;
        if self.rclone.is_some() {
            let _ = self.rc("mount/unmountall", json!({}));
            let _ = self.rc("core/quit", json!({}));
        }
        self.rclone.take();
        self.openlist.take();
        self.interrupt_jobs();
        self.schedule.clear();
        self.snapshot.rclone_online = false;
        self.snapshot.openlist_online = false;
        config::save(&self.paths, &self.config)?;
        Ok(())
    }
    fn interrupt_jobs(&mut self) {
        for task in &mut self.config.task {
            if self.running.contains_key(&task.name) {
                task.run_info = json!({"error":true,"msg":"组件已停止，任务已中断"});
            }
        }
        self.running.clear();
        for job in &mut self.tracked_jobs {
            if !job.finished {
                job.finished = true;
                job.success = false;
                job.error = "组件已停止，任务已中断".into();
            }
        }
        self.snapshot.jobs = self.tracked_jobs.clone();
    }
    pub fn record_error(&mut self, message: String) {
        if !self.snapshot.errors.contains(&message) {
            self.snapshot.errors.push(message);
            if self.snapshot.errors.len() > 20 {
                self.snapshot.errors.remove(0);
            }
        }
    }
}

fn paths_in_use(job: &TrackedJob, source: &RemotePath, target: &RemotePath) -> bool {
    [source.full(), target.full()]
        .iter()
        .any(|path| tasks::overlaps(path, &job.source) || tasks::overlaps(path, &job.target))
}

fn transfer_plan(
    kind: &str,
    source: &RemotePath,
    target: &RemotePath,
    parameters: &Value,
) -> Result<(&'static str, Value)> {
    if matches!(kind, "copy" | "move") && source.directory && !target.directory {
        // A path without a trailing slash denotes the exact destination, not its parent.
        let dest = RemotePath {
            directory: true,
            ..target.clone()
        };
        return tasks::directory_transfer_request(kind, source, &dest, parameters);
    }
    tasks::transfer_request(kind, source, target, parameters)
}

fn available_port() -> Result<u16> {
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn task_kind_label(kind: &str) -> &'static str {
    match kind {
        "copy" => "复制",
        "move" => "移动",
        "delete" => "删除",
        "sync" => "单向同步",
        "bisync" => "双向同步",
        _ => "任务",
    }
}

fn default_transfer_label(kind: &str, source: &RemotePath, target: &RemotePath) -> String {
    let name = source
        .remote
        .rsplit('/')
        .next()
        .filter(|text| !text.is_empty())
        .unwrap_or(&source.fs);
    if kind == "delete" {
        format!("删除 · {name}")
    } else if target.fs.ends_with(':') {
        format!("{} · {name}", task_kind_label(kind))
    } else {
        format!("下载 · {name}")
    }
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Extracts the actionable root error from an Rclone RC `job/status` response.
/// `sync/bisync` often sets `error` to `"bisync aborted"` while placing the real
/// underlying cause (such as `401 Unauthorized` or missing prior listings) in `output.output`.
pub fn extract_job_error(result: &Value) -> String {
    let base = result["error"].as_str().unwrap_or("").trim();
    if !base.is_empty() && !base.eq_ignore_ascii_case("bisync aborted") {
        return base.to_string();
    }
    let output = result
        .pointer("/output/output")
        .and_then(Value::as_str)
        .unwrap_or("");
    if output.is_empty() {
        return base.to_string();
    }
    let cleaned = strip_ansi(output);
    let lines: Vec<&str> = cleaned
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    for line in lines.iter().rev() {
        if let Some((_, detail)) = line.split_once("Bisync critical error:") {
            let detail = detail.trim();
            if !detail.is_empty() {
                return detail.to_string();
            }
        }
    }
    for line in lines.iter().rev() {
        if let Some((_, detail)) = line.split_once("Safety abort:") {
            let detail = detail.trim();
            if !detail.is_empty() {
                return detail.to_string();
            }
        }
    }
    for line in lines.iter().rev() {
        if let Some((_, detail)) = line.split_once("ERROR :") {
            let detail = detail.trim();
            let lower = detail.to_ascii_lowercase();
            if !detail.is_empty()
                && !lower.starts_with("bisync aborted")
                && !lower.contains("not deleting files as there were io errors")
                && !lower.contains("not deleting directories as there were io errors")
            {
                return detail.to_string();
            }
        }
    }
    base.to_string()
}

fn mark_invalid_baseline(task: &mut Task) {
    if task.run_info["error"] != true {
        task.run_info = json!({"error": true, "msg": "同步记录已失效，请核对两端文件"});
    }
    task.run_info["needsResync"] = json!(true);
    task.run_info["needsForce"] = json!(false);
}

fn authentication_failed(error: &str) -> bool {
    error.to_ascii_lowercase().contains("unauthorized")
        || error
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|word| word == "401")
}

fn error_is_all_files_changed(error: &str) -> bool {
    error
        .to_ascii_lowercase()
        .contains("all files were changed")
}

pub fn error_needs_force(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("all files were changed")
        || lower.contains("too many deletes")
        || lower.contains("max-delete")
        || lower.contains("--force")
}

fn error_needs_resync(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("--resync")
        || lower.contains("prior path")
        || (lower.contains("empty ") && lower.contains("listing"))
}

pub fn friendly_rclone_error(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if authentication_failed(error) {
        if lower.contains("update failed") || lower.contains("failed to upload") {
            return "上传认证失败（401），请核对存储账号、密码和写入权限".into();
        }
        return "认证失败：请检查账号、密码或应用专用密码是否正确".into();
    }
    if lower.contains("403") || lower.contains("forbidden") {
        return "服务器拒绝访问：请检查账号权限或 WebDAV 目录权限".into();
    }
    if lower.contains("404") || lower.contains("not found") {
        return "目标路径不存在：请确认服务器地址或云端目录名称".into();
    }
    if lower.contains("all files were changed") {
        return "安全保护已触发：本次检测到目录内所有文件均发生变化，核对文件无误后可点击“强制同步”".into();
    }
    if lower.contains("too many deletes") || lower.contains("max-delete") {
        return "安全保护已触发：本次待删除文件超过阈值，核对文件无误后可点击“强制同步”".into();
    }
    if lower.contains("empty ") && lower.contains("listing") {
        return "同步目录为空或基线为空，请确认目录内有文件后点击“重建基线”".into();
    }
    if lower.contains("--resync") || lower.contains("prior path") {
        return "同步基线已失效，请点击“重建基线”重新同步".into();
    }
    if lower.contains("connection refused")
        || lower.contains("no such host")
        || lower.contains("timeout")
    {
        return format!("无法连接服务器，请检查地址与网络（{error}）");
    }
    error.to_string()
}
fn same_parameter(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    a.as_str()
        .map(String::from)
        .unwrap_or_else(|| a.to_string())
        == b.as_str()
            .map(String::from)
            .unwrap_or_else(|| b.to_string())
}
pub fn mount_key(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("//?/").trim_end_matches('/');
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.into()
    }
}
fn openlist_data(value: Value) -> Result<Value> {
    ensure!(
        value["code"].as_i64() == Some(200),
        "OpenList：{}",
        value["message"].as_str().unwrap_or("请求失败")
    );
    Ok(value["data"].clone())
}
fn extra_args(text: &str, reserved: &[&str]) -> Result<Vec<String>> {
    let args = shell_words::split(text).context("附加参数的引号未闭合")?;
    for arg in &args {
        let key = arg.split('=').next().unwrap_or(arg);
        ensure!(
            !reserved.contains(&key),
            "附加参数不能覆盖应用管理的选项 {key}"
        );
    }
    Ok(args)
}
fn proxy_url(value: &Value) -> Result<Option<String>> {
    let kind = value["type"].as_str().unwrap_or("no_proxy");
    if kind == "no_proxy" {
        return Ok(None);
    }
    let host = value["host"].as_str().context("请输入代理主机")?;
    let port = value["port"]
        .as_u64()
        .filter(|p| *p > 0 && *p <= 65535)
        .context("代理端口无效")?;
    let protocol = match kind {
        "http" => "http",
        "socks5" => "socks5",
        _ => bail!("未知代理类型"),
    };
    let mut url = reqwest::Url::parse(&format!("{protocol}://{host}:{port}"))?;
    if let Some(user) = value["username"].as_str() {
        url.set_username(user)
            .map_err(|_| anyhow::anyhow!("代理用户名无效"))?;
    }
    if let Some(pass) = value["password"].as_str() {
        url.set_password(Some(pass))
            .map_err(|_| anyhow::anyhow!("代理密码无效"))?;
    }
    Ok(Some(url.into()))
}
