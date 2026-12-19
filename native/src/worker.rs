//! A single owner serializes service mutations; UI messages never perform network I/O.
use crate::{
    config::{Config, Mount, Settings, Task, WindowState},
    service::{Service, Snapshot, Storage},
    tasks::RemotePath,
};
use anyhow::Result;
use cpui::Waker;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub enum Action {
    Refresh,
    Files(String, String),
    BrowseFolder(String, String),
    Providers(String),
    StorageParams(Storage),
    SaveStorage(Storage, Value, bool),
    TestStorage(Storage, Value, bool),
    TestWebdavWrite(String),
    DeleteStorage(Storage),
    Mkdir(String, String),
    Transfer(String, RemotePath, RemotePath, Value),
    Mount(Mount),
    Unmount(String),
    SaveMount(Mount, Option<String>),
    SaveAndMount(Mount, Option<String>),
    DeleteMount(String),
    SaveTask(Task, Option<String>),
    RunTask(String),
    ResyncTask(String),
    ForceBisyncTask(String),
    StopTask(String),
    DeleteTask(String),
    StopJob(i64),
    ClearFinishedJobs,
    Settings(Settings),
    SaveWindowState(WindowState),
    Restart,
    Export(PathBuf),
    Import(PathBuf),
    ExportZip(PathBuf),
    ImportZip(PathBuf),
    ImportAlist(PathBuf),
    Diagnostics(PathBuf),
    VfsRefresh,
    VfsQueue,
    VfsExpedite(String, i64),
    ConfigContinue(Value),
    Batch(Vec<Action>),
    Framework(crate::config::Framework),
    RenameStorage(String, Storage, Value),
    RenameFile(RemotePath, RemotePath),
    Shutdown,
}
pub struct Request {
    pub id: u64,
    pub action: Action,
}
pub enum Event {
    State(Box<Snapshot>, Box<Config>),
    Result(u64, Result<Value, String>),
    Stopped,
}

pub fn spawn(
    mut service: Service,
    waker: Waker,
) -> (Sender<Request>, Receiver<Event>, thread::JoinHandle<()>) {
    let (send, requests) = mpsc::channel::<Request>();
    let (events, receive) = mpsc::channel();
    let handle = thread::spawn(move || {
        if let Err(e) = service.start() {
            service.record_error(format!("启动失败：{e:#}"));
        }
        let publish = |service: &Service| {
            let _ = events.send(Event::State(
                Box::new(service.snapshot.clone()),
                Box::new(service.config.clone()),
            ));
            waker.wake();
        };
        publish(&service);
        let mut last_tick = Instant::now();
        loop {
            match requests.recv_timeout(Duration::from_secs(2).saturating_sub(last_tick.elapsed()))
            {
                Ok(request) => {
                    if matches!(request.action, Action::Shutdown) {
                        let _ = service.shutdown();
                        let _ = events.send(Event::Stopped);
                        waker.wake();
                        break;
                    }
                    let result =
                        execute(&mut service, request.action).map_err(|e| format!("{e:#}"));
                    let _ = events.send(Event::Result(request.id, result));
                    if last_tick.elapsed() >= Duration::from_secs(2) {
                        service.tick();
                        last_tick = Instant::now();
                    }
                    publish(&service);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    service.tick();
                    last_tick = Instant::now();
                    publish(&service);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = service.shutdown();
                    break;
                }
            }
        }
    });
    (send, receive, handle)
}

fn execute(service: &mut Service, action: Action) -> Result<Value> {
    match action {
        Action::Refresh => service.refresh()?,
        Action::Files(name, path) => {
            return Ok(serde_json::to_value(service.files(&name, &path)?)?);
        }
        Action::BrowseFolder(name, path) => {
            let entries: Vec<_> = service
                .files(&name, &path)?
                .into_iter()
                .filter(|entry| entry.is_dir)
                .collect();
            return Ok(serde_json::to_value(entries)?);
        }
        Action::Providers(engine) => return service.providers(&engine),
        Action::StorageParams(storage) => return service.storage_params(&storage),
        Action::SaveStorage(storage, params, existing) => {
            return service.save_storage(&storage, params, existing);
        }
        Action::TestStorage(storage, params, existing) => {
            return service.test_storage(&storage, params, existing);
        }
        Action::TestWebdavWrite(name) => service.test_webdav_write(&name)?,
        Action::DeleteStorage(storage) => service.delete_storage(&storage)?,
        Action::Mkdir(name, path) => service.mkdir(&name, &path)?,
        Action::Transfer(kind, source, target, params) => {
            return Ok(json!({"jobid":service.transfer(&kind,&source,&target,&params)?}));
        }
        Action::Mount(mount) => {
            service.mount(&mount)?;
            service.refresh_activity()?;
        }
        Action::Unmount(path) => {
            service.unmount(&path)?;
            service.refresh_activity()?;
        }
        Action::SaveMount(mount, old) => service.save_mount(mount, old)?,
        Action::SaveAndMount(mount, old) => {
            let mounted = service.save_and_mount(mount, old)?;
            return Ok(json!({"mountedPath": mounted}));
        }
        Action::DeleteMount(path) => service.delete_mount(&path)?,
        Action::SaveTask(task, old) => service.save_task(task, old)?,
        Action::RunTask(name) => {
            return service.run_task(&name).map(|_| json!({"taskStarted":true}));
        }
        Action::ResyncTask(name) => {
            return service
                .resync_task(&name)
                .map(|_| json!({"taskStarted":true}));
        }
        Action::ForceBisyncTask(name) => {
            return service
                .force_bisync_task(&name)
                .map(|_| json!({"taskStarted":true}));
        }
        Action::StopTask(name) => service.stop_task(&name)?,
        Action::DeleteTask(name) => service.delete_task(&name)?,
        Action::StopJob(id) => service.stop_job(id)?,
        Action::ClearFinishedJobs => service.clear_finished_jobs(),
        Action::Settings(settings) => service.update_settings(settings)?,
        Action::SaveWindowState(window) => service.save_window_state(window)?,
        Action::Restart => service.restart()?,
        Action::Export(path) => crate::config::export_profile(&service.paths, &path)?,
        Action::Import(path) => service.import(&path)?,
        Action::ExportZip(path) => crate::backup::export_zip(&service.paths, &path)?,
        Action::ImportZip(path) => {
            let stage = tempfile::tempdir()?;
            crate::backup::unpack_zip(&path, stage.path())?;
            service.import(stage.path())?;
        }
        Action::ImportAlist(path) => {
            return service.import_alist(serde_json::from_slice(&std::fs::read(path)?)?);
        }
        Action::Diagnostics(path) => {
            crate::backup::diagnostics(&service.paths, &service.config, &path)?
        }
        Action::VfsRefresh => {
            service.rc("vfs/forget", json!({}))?;
            service.refresh_activity()?;
        }
        Action::VfsQueue => {
            let mut result = Vec::new();
            let mounts = service.rc("mount/listmounts", json!({}))?;
            let mut seen = std::collections::BTreeSet::new();
            for m in mounts["mountPoints"].as_array().into_iter().flatten() {
                if let Some(fs) = m["fs"].as_str()
                    && seen.insert(fs.to_string())
                {
                    let queue = service.rc("vfs/queue", json!({"fs":fs}))?;
                    result.push(json!({"fs":fs,"queue":queue["queue"]}));
                }
            }
            return Ok(json!(result));
        }
        Action::VfsExpedite(fs, id) => {
            service.rc(
                "vfs/queue-set-expiry",
                json!({"fs":fs,"id":id,"expiry":-1000000000i64}),
            )?;
        }
        Action::ConfigContinue(body) => return service.rc("config/update", body),
        Action::Batch(actions) => {
            let mut jobs = Vec::new();
            for action in actions {
                let result = execute(service, action)?;
                if let Some(id) = result.get("jobid") {
                    jobs.push(id.clone());
                }
            }
            return Ok(json!({"jobid":jobs}));
        }
        Action::Framework(framework) => {
            let mut config = service.config.clone();
            config.framework = framework;
            crate::config::save(&service.paths, &config)?;
            service.config = config;
            service.restart()?;
        }
        Action::RenameStorage(old, storage, params) => {
            service.rename_storage(&old, &storage, params)?
        }
        Action::RenameFile(source, target) => {
            return service.rename_file(&source, &target);
        }
        Action::Shutdown => {}
    }
    Ok(Value::Null)
}
