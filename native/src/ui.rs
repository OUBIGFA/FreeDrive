//! Native CPUI shell; the same components are used for interactive and offscreen validation.
use crate::forms::Editor;
use cpui::{App, AppControl, Appearance, Bitmap, Color, IconName, Options, Ui, Window};
use freedrive::{
    config::{Config, Paths, Settings, WindowState},
    service::{FileEntry, Service, Snapshot, Storage},
    tasks::RemotePath,
    worker::{self, Action, Event, Request},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Storage,
    Files,
    Mounts,
    Transfers,
    Tasks,
    Settings,
    About,
}
#[derive(Clone)]
pub enum Pending {
    Quiet,
    Silent,
    Files(String, String),
    BrowseFolder(bool, String, String),
    PickerMkdir(String),
    Providers(String),
    EditStorage(Storage),
    TestStorage,
    TestWebdavWrite(String),
    Save,
    Queue,
}

#[derive(Clone, Debug)]
pub struct FolderPicker {
    pub is_target: bool,
    pub storage: String,
    pub path: String,
    pub entries: Vec<FileEntry>,
    pub loading: bool,
    pub error: String,
}

pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (1120.0, 760.0);
pub const MIN_WINDOW_SIZE: (f32, f32) = (960.0, 640.0);

pub struct DriveApp {
    pub service: Option<Service>,
    pub sender: Option<Sender<Request>>,
    pub events: Option<Receiver<Event>>,
    pub worker: Option<std::thread::JoinHandle<()>>,
    pub pending: BTreeMap<u64, Pending>,
    pub next_id: u64,
    pub config: Config,
    pub settings: Settings,
    pub paths: Paths,
    pub snapshot: Snapshot,
    pub page: Page,
    pub files: Vec<FileEntry>,
    pub selected: BTreeSet<usize>,
    pub storage: String,
    pub path: String,
    pub search: String,
    pub editor: Editor,
    pub open_editor: bool,
    pub close_editor: bool,
    pub message: String,
    pub error: bool,
    pub confirm: Option<(String, Action)>,
    pub confirm_open: bool,
    pub providers: BTreeMap<String, Value>,
    pub provider_errors: BTreeMap<String, String>,
    pub logo: Bitmap,
    pub queue: Value,
    pub locked: bool,
    pub password: String,
    pub last_activity: Instant,
    pub autostart: String,
    pub tray: Option<tray_icon::TrayIcon>,
    pub tray_events: Option<Receiver<bool>>,
    pub exiting: bool,
    pub stopped: bool,
    pub offline: bool,
    pub startup_done: bool,
    pub file_generation: u64,
    pub ui_rects: BTreeMap<String, cpui::Rect>,
    pub power: Option<freedrive::platform::PowerMonitor>,
    pub last_pointer: Option<(f32, f32)>,
    pub refresh_jobs: BTreeSet<i64>,
    pub window_state: WindowState,
    pub window_dirty_since: Option<Instant>,
    pub restore_maximized_frames: u8,
    pub storage_test_status: Option<(bool, String)>,
    pub folder_picker: Option<FolderPicker>,
    pub folder_picker_open: bool,
    pub folder_picker_new_name: String,
}

/// Builds window options using remembered bounds when visible, otherwise centered on screen.
pub fn options(saved: &WindowState) -> Options {
    let geometry =
        freedrive::platform::resolve_window_geometry(saved, DEFAULT_WINDOW_SIZE, MIN_WINDOW_SIZE);
    let mut opts = Options::new("FreeDrive")
        .size(geometry.width, geometry.height)
        .min_size(MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1)
        .locale(cpui::Locale::zh_cn())
        .icon(
            Bitmap::from_png(include_bytes!("../../assets/brand/icon-256.png")).expect("brand PNG"),
        );
    if let (Some(pos_x), Some(pos_y)) = (geometry.x, geometry.y) {
        opts = opts.position(pos_x, pos_y);
    }
    opts
}

impl DriveApp {
    pub fn new(service: Option<Service>, paths: Paths, config: Config) -> Self {
        let offline = service.is_none();
        let locked = config
            .settings
            .security
            .startup_password
            .as_ref()
            .is_some_and(|p| !p.is_empty());
        let window_state = config.settings.window.clone();
        let restore_maximized_frames = if window_state.maximized { 3 } else { 0 };
        Self {
            service,
            sender: None,
            events: None,
            worker: None,
            pending: BTreeMap::new(),
            next_id: 1,
            settings: config.settings.clone(),
            config,
            paths,
            snapshot: Snapshot::default(),
            page: Page::Storage,
            files: Vec::new(),
            selected: BTreeSet::new(),
            storage: String::new(),
            path: "/".into(),
            search: String::new(),
            editor: Editor::None,
            open_editor: false,
            close_editor: false,
            message: String::new(),
            error: false,
            confirm: None,
            confirm_open: false,
            providers: BTreeMap::new(),
            provider_errors: BTreeMap::new(),
            logo: Bitmap::from_png(include_bytes!("../../assets/brand/icon-96.png")).unwrap(),
            queue: Value::Null,
            locked,
            password: String::new(),
            last_activity: Instant::now(),
            autostart: if offline {
                "none".into()
            } else {
                freedrive::platform::autostart_mode()
            },
            tray: None,
            tray_events: None,
            exiting: false,
            stopped: false,
            offline,
            startup_done: false,
            file_generation: 0,
            ui_rects: BTreeMap::new(),
            power: None,
            last_pointer: None,
            refresh_jobs: BTreeSet::new(),
            window_state,
            window_dirty_since: None,
            restore_maximized_frames,
            storage_test_status: None,
            folder_picker: None,
            folder_picker_open: false,
            folder_picker_new_name: String::new(),
        }
    }
    pub fn open_folder_picker(&mut self, is_target: bool, storage: String, path: String) {
        let normalized = {
            let trimmed = path.replace('\\', "/");
            let clean = trimmed.trim_matches('/');
            if clean.is_empty() {
                "/".into()
            } else {
                format!("/{clean}/")
            }
        };
        self.folder_picker = Some(FolderPicker {
            is_target,
            storage: storage.clone(),
            path: normalized.clone(),
            entries: Vec::new(),
            loading: true,
            error: String::new(),
        });
        self.folder_picker_open = true;
        self.folder_picker_new_name.clear();
        self.send(
            Action::BrowseFolder(storage.clone(), normalized.clone()),
            Pending::BrowseFolder(is_target, storage, normalized),
        );
    }
    pub fn load_picker_folder(&mut self, path: String) {
        if let Some(picker) = &mut self.folder_picker {
            picker.path = path.clone();
            picker.loading = true;
            picker.error.clear();
            let is_target = picker.is_target;
            let storage = picker.storage.clone();
            self.send(
                Action::BrowseFolder(storage.clone(), path.clone()),
                Pending::BrowseFolder(is_target, storage, path),
            );
        }
    }
    pub fn flush_window_state(&mut self) {
        if self.window_dirty_since.take().is_some() && self.sender.is_some() {
            self.send(
                Action::SaveWindowState(self.window_state.clone()),
                Pending::Silent,
            );
        }
    }
    pub fn send(&mut self, action: Action, pending: Pending) {
        if let Some(sender) = &self.sender {
            let id = self.next_id;
            self.next_id += 1;
            if sender.send(Request { id, action }).is_ok() {
                self.pending.insert(id, pending);
            } else {
                self.fail(crate::i18n::tr("后台服务已停止"));
            }
        } else if !self.offline {
            self.fail(crate::i18n::tr("后台服务尚未启动"));
        }
    }
    pub fn fail(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.error = true;
    }
    pub fn request_confirm(&mut self, message: impl Into<String>, action: Action) {
        self.confirm = Some((message.into(), action));
        self.confirm_open = true;
    }
    pub fn browse(&mut self, name: String, path: String) {
        self.storage = name;
        self.path = path;
        self.page = Page::Files;
        self.search.clear();
        self.selected.clear();
        self.load_files();
    }
    pub fn load_files(&mut self) {
        if !self.storage.is_empty() {
            self.file_generation += 1;
            self.send(
                Action::Files(self.storage.clone(), self.path.clone()),
                Pending::Files(self.storage.clone(), self.path.clone()),
            );
        }
    }
    pub fn remote(&self, name: &str, path: &str) -> anyhow::Result<RemotePath> {
        if name == "@local" {
            return RemotePath::local(
                std::path::Path::new(path),
                path.ends_with('/') || path.ends_with('\\'),
            );
        }
        let openlist = self
            .snapshot
            .storages
            .iter()
            .find(|s| s.name == name)
            .is_some_and(|s| s.engine == "openlist");
        RemotePath::storage(name, path, openlist)
    }
    pub fn choose_storage(&self) -> Vec<(String, String)> {
        self.snapshot
            .storages
            .iter()
            .map(|s| (s.name.clone(), s.name.clone()))
            .collect()
    }
    pub fn ensure_providers_loaded(&mut self) {
        let mut to_fetch = Vec::new();
        for (engine, online) in [
            ("openlist", self.snapshot.openlist_online),
            ("rclone", self.snapshot.rclone_online),
        ] {
            let cached = self.providers.contains_key(engine);
            let pending = self
                .pending
                .values()
                .any(|item| matches!(item, Pending::Providers(e) if e == engine));
            if online && !cached && !pending {
                to_fetch.push(engine.to_string());
            }
        }
        for engine in to_fetch {
            self.provider_errors.remove(&engine);
            self.send(
                Action::Providers(engine.clone()),
                Pending::Providers(engine),
            );
        }
    }
    fn receive(&mut self) {
        let events: Vec<_> = self
            .events
            .as_ref()
            .map(|r| r.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            match event {
                Event::State(snapshot, config) => {
                    if serde_json::to_value(&self.settings).ok()
                        == serde_json::to_value(&self.config.settings).ok()
                    {
                        self.settings = config.settings.clone();
                    }
                    self.snapshot = *snapshot;
                    self.config = *config;
                    self.ensure_providers_loaded();
                    let finished: Vec<_> = self
                        .refresh_jobs
                        .iter()
                        .copied()
                        .filter(|id| {
                            self.snapshot
                                .jobs
                                .iter()
                                .any(|job| job.id == *id && job.finished)
                        })
                        .collect();
                    if !finished.is_empty() {
                        for id in finished {
                            self.refresh_jobs.remove(&id);
                        }
                        if self.page == Page::Files {
                            self.load_files();
                        }
                    }
                }
                Event::Result(id, result) => {
                    let pending = self.pending.remove(&id).unwrap_or(Pending::Quiet);
                    match result {
                        Err(e) => match pending {
                            Pending::Silent => {}
                            Pending::TestStorage => {
                                self.storage_test_status = Some((false, e));
                            }
                            Pending::BrowseFolder(is_target, storage, path) => {
                                if let Some(picker) = &mut self.folder_picker
                                    && picker.is_target == is_target
                                    && picker.storage == storage
                                    && picker.path == path
                                {
                                    picker.loading = false;
                                    picker.error = e;
                                }
                            }
                            Pending::PickerMkdir(_) => {
                                if let Some(picker) = &mut self.folder_picker {
                                    picker.error = e;
                                }
                            }
                            Pending::Providers(engine) => {
                                self.provider_errors.insert(engine, e);
                            }
                            _ => self.fail(e),
                        },
                        Ok(value) => match pending {
                            Pending::Silent => {}
                            Pending::TestWebdavWrite(name) => {
                                self.error = false;
                                self.message = crate::i18n::formatted(
                                    "{} 的写入验证通过，测试文件已清理。请核对两端文件后同步",
                                    "Write test passed for {}. Test file removed. Check both folders before syncing",
                                    "{} 的寫入驗證通過，測試檔案已清理。請核對兩端檔案後同步",
                                    &[name],
                                );
                            }
                            Pending::TestStorage => {
                                let summary = if let Some(text) = value["summary"].as_str() {
                                    text.to_string()
                                } else {
                                    let count = value["itemCount"].as_u64().unwrap_or(0);
                                    let compare = value["compare"].as_str().unwrap_or("size");
                                    let compare_label = match compare {
                                        "size,modtime" => crate::i18n::tr("按大小与修改时间比对"),
                                        "size,checksum" => crate::i18n::tr("按大小与校验比对"),
                                        _ => crate::i18n::tr("按文件大小比对（兼容通用 WebDAV）"),
                                    };
                                    crate::i18n::formatted(
                                        "根目录可读（{} 项）· 未验证写入权限 · {}",
                                        "Root readable ({} items) · Write access untested · {}",
                                        "根目錄可讀（{} 項）· 未驗證寫入權限 · {}",
                                        &[count.to_string(), compare_label.to_string()],
                                    )
                                };
                                self.storage_test_status = Some((true, summary));
                            }
                            Pending::BrowseFolder(is_target, storage, path) => {
                                if let Some(picker) = &mut self.folder_picker
                                    && picker.is_target == is_target
                                    && picker.storage == storage
                                    && picker.path == path
                                {
                                    picker.loading = false;
                                    match serde_json::from_value(value) {
                                        Ok(entries) => {
                                            picker.entries = entries;
                                            picker.error.clear();
                                        }
                                        Err(e) => picker.error = e.to_string(),
                                    }
                                }
                            }
                            Pending::PickerMkdir(next_path) => {
                                self.folder_picker_new_name.clear();
                                self.load_picker_folder(next_path);
                            }
                            Pending::Files(name, path) => {
                                if name == self.storage && path == self.path {
                                    match serde_json::from_value(value) {
                                        Ok(files) => {
                                            self.files = files;
                                            self.selected.clear();
                                        }
                                        Err(e) => self.fail(e.to_string()),
                                    }
                                }
                            }
                            Pending::Providers(engine) => {
                                self.provider_errors.remove(&engine);
                                self.providers.insert(engine, value);
                            }
                            Pending::EditStorage(storage) => {
                                self.editor = Editor::storage(storage.clone(), value, true);
                                self.storage_test_status = None;
                                self.open_editor = true;
                                if !self.providers.contains_key(&storage.engine) {
                                    self.send(
                                        Action::Providers(storage.engine.clone()),
                                        Pending::Providers(storage.engine),
                                    );
                                }
                            }
                            Pending::Queue => self.queue = value,
                            Pending::Save => {
                                if value["State"]
                                    .as_str()
                                    .is_some_and(|state| !state.is_empty())
                                {
                                    self.editor = Editor::oauth(self.storage_editor_name(), value);
                                    self.open_editor = true;
                                } else {
                                    self.close_editor = true;
                                    self.storage_test_status = None;
                                    self.folder_picker = None;
                                    self.message = if value.get("jobid").is_some()
                                        || value["taskStarted"] == true
                                    {
                                        crate::i18n::tr("已加入传输队列").to_string()
                                    } else if let Some(path) = value["mountedPath"].as_str() {
                                        crate::i18n::formatted(
                                            "已挂载到 {}",
                                            "Mounted at {}",
                                            "已掛載到 {}",
                                            &[path.to_string()],
                                        )
                                    } else {
                                        crate::i18n::tr("已完成").to_string()
                                    };
                                    self.error = false;
                                    if let Some(id) = value["jobid"].as_i64() {
                                        self.refresh_jobs.insert(id);
                                    } else if let Some(ids) = value["jobid"].as_array() {
                                        self.refresh_jobs
                                            .extend(ids.iter().filter_map(Value::as_i64));
                                    }
                                    if self.page == Page::Files && value.get("jobid").is_none() {
                                        self.load_files();
                                    }
                                }
                            }
                            Pending::Quiet => {
                                self.message = if let Some(total) = value["total"].as_u64() {
                                    crate::i18n::formatted(
                                        "共 {} 项，导入 {} 项，跳过 {} 项",
                                        "{} total, {} imported, {} skipped",
                                        "共 {} 項，匯入 {} 項，略過 {} 項",
                                        &[
                                            total.to_string(),
                                            value["success"].to_string(),
                                            value["skipped"].to_string(),
                                        ],
                                    )
                                } else if value.get("jobid").is_some()
                                    || value["taskStarted"] == true
                                {
                                    crate::i18n::tr("已加入传输队列").into()
                                } else {
                                    crate::i18n::tr("已完成").into()
                                };
                                self.error = false;
                                if let Some(errors) =
                                    value["errors"].as_array().filter(|e| !e.is_empty())
                                {
                                    self.error = true;
                                    self.message.push_str(&format!(
                                        "\n{}",
                                        errors
                                            .iter()
                                            .filter_map(Value::as_str)
                                            .collect::<Vec<_>>()
                                            .join("\n")
                                    ));
                                }
                            }
                        },
                    }
                }
                Event::Stopped => self.stopped = true,
            }
        }
    }
    fn setup_tray(&mut self, waker: cpui::Waker) -> anyhow::Result<()> {
        use tray_icon::{
            Icon, TrayIconBuilder,
            menu::{Menu, MenuEvent, MenuItem},
        };
        let menu = Menu::new();
        let show = MenuItem::with_id("show", crate::i18n::tr("打开 FreeDrive"), true, None);
        let quit = MenuItem::with_id("quit", crate::i18n::tr("退出"), true, None);
        menu.append_items(&[&show, &quit])?;
        let (_, _, rgba) =
            cpui_render::png::decode(include_bytes!("../../assets/brand/icon-32.png"), 1024)
                .map_err(anyhow::Error::msg)?;
        let icon = Icon::from_rgba(rgba, 32, 32)?;
        self.tray = Some(
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("FreeDrive")
                .with_icon(icon)
                .with_menu_on_left_click(false)
                .build()?,
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let click = tx.clone();
        let wake = waker.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = click.send(false);
                wake.wake();
            }
        }));
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = tx.send(event.id.as_ref() == "quit");
            waker.wake();
        }));
        self.tray_events = Some(rx);
        Ok(())
    }
    fn quit(&mut self) {
        if self.exiting {
            return;
        }
        self.flush_window_state();
        self.exiting = true;
        self.send(Action::Shutdown, Pending::Quiet);
        if self.sender.is_none() {
            self.stopped = true;
        }
    }
}

impl App for DriveApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.startup_done {
            self.startup_done = true;
            if let Some(service) = self.service.take() {
                let (tx, rx, handle) = worker::spawn(service, app.waker());
                self.sender = Some(tx);
                self.events = Some(rx);
                self.worker = Some(handle);
            }
            if !self.offline
                && let Err(e) = self.setup_tray(app.waker())
            {
                self.fail(crate::i18n::formatted(
                    "托盘初始化失败：{}",
                    "Tray initialization failed: {}",
                    "系統匣初始化失敗：{}",
                    &[format!("{e:#}")],
                ));
            }
            if !self.offline {
                match freedrive::platform::PowerMonitor::new() {
                    Ok(monitor) => self.power = Some(monitor),
                    Err(e) => self.fail(format!("{e:#}")),
                }
            }
        }
        self.receive();
        let commands: Vec<_> = self
            .tray_events
            .as_ref()
            .map(|r| r.try_iter().collect())
            .unwrap_or_default();
        for quit in commands {
            if quit {
                self.quit()
            } else {
                if !app.windows().contains(&Window::MAIN) && self.window_state.maximized {
                    self.restore_maximized_frames = 3;
                }
                app.open_window(Window::MAIN, options(&self.window_state));
                app.focus_window(Window::MAIN);
            }
        }
        let focus = self.paths.data.join("focus.request");
        if focus.exists() {
            match std::fs::read(&focus) {
                Ok(_) => {
                    let _ = std::fs::remove_file(&focus);
                    if !app.windows().contains(&Window::MAIN) && self.window_state.maximized {
                        self.restore_maximized_frames = 3;
                    }
                    app.open_window(Window::MAIN, options(&self.window_state));
                    app.focus_window(Window::MAIN);
                }
                Err(e) => self.fail(e.to_string()),
            }
        }
        if self.exiting && self.stopped {
            app.quit();
        } else if app.windows().is_empty()
            && (!self.config.settings.close_to_tray || self.tray.is_none())
        {
            self.quit();
        }
    }
    fn close_requested(&mut self, _: Window) -> bool {
        self.flush_window_state();
        if !self.config.settings.close_to_tray || self.tray.is_none() {
            self.quit();
        }
        true
    }
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.offline {
            let maximized = ui.window_maximized();
            if self.restore_maximized_frames > 0 {
                if self.restore_maximized_frames == 3 {
                    ui.set_window_maximized(true);
                }
                if maximized {
                    self.restore_maximized_frames = 0;
                } else {
                    self.restore_maximized_frames -= 1;
                    ui.request_repaint_after(Duration::from_millis(50));
                }
            } else {
                let (width, height) = ui.window_size();
                let position = ui.window_position();
                let mut next_window = self.window_state.clone();
                next_window.maximized = maximized;
                // Skip minimized/invalid bounds (-32000 on Windows) and preserve normal size while maximized.
                if !maximized
                    && width >= MIN_WINDOW_SIZE.0 * 0.5
                    && height >= MIN_WINDOW_SIZE.1 * 0.5
                {
                    next_window.width = Some(width.round());
                    next_window.height = Some(height.round());
                    if let Some((pos_x, pos_y)) = position
                        && pos_x.is_finite()
                        && pos_y.is_finite()
                        && pos_x > -16_000.0
                        && pos_y > -16_000.0
                    {
                        next_window.x = Some(pos_x.round());
                        next_window.y = Some(pos_y.round());
                    }
                }
                if next_window != self.window_state {
                    self.window_state = next_window;
                    self.settings.window = self.window_state.clone();
                    self.window_dirty_since = Some(Instant::now());
                }
            }
            if let Some(dirty_at) = self.window_dirty_since {
                if dirty_at.elapsed() >= Duration::from_millis(800) {
                    self.flush_window_state();
                } else {
                    ui.request_repaint_after(Duration::from_millis(850));
                }
            }
        }
        crate::i18n::set_language(&self.settings.language);
        ui.set_locale(match self.settings.language.as_str() {
            "en" | "en-US" => cpui::Locale::en(),
            "tw" | "zh-TW" | "zh-Hant" => cpui::Locale::zh_tw(),
            _ => cpui::Locale::zh_cn(),
        });
        let theme = self.settings.theme_mode.as_str();
        ui.set_themes(
            cpui::Theme::light()
                .with_accent(Color::hex(0x237A58))
                .with_font_size(15),
            cpui::Theme::dark()
                .with_accent(Color::hex(0x7ECBA5))
                .with_font_size(15),
        );
        ui.set_appearance(match theme {
            "dark" => Appearance::Dark,
            "light" => Appearance::Light,
            _ => Appearance::System,
        });
        self.receive();
        if ui.input().pressed
            || !ui.input().text.is_empty()
            || !ui.input().keys.is_empty()
            || ui.input().scroll != 0.0
            || ui.input().pointer != self.last_pointer
        {
            self.last_activity = Instant::now();
        }
        self.last_pointer = ui.input().pointer;
        let security = &self.config.settings.security;
        if security.startup_password.is_some() {
            if security.idle_timeout_minutes > 0
                && self.last_activity.elapsed().as_secs()
                    >= u64::from(security.idle_timeout_minutes) * 60
            {
                self.locked = true;
            }
            if security.lock_on_sleep
                && self
                    .power
                    .as_ref()
                    .is_some_and(|monitor| monitor.take_event())
            {
                self.locked = true;
            }
        }
        if self.locked {
            ui.column().fill().p(48).gap(20).children(|ui| {
                ui.image(&self.logo).w(64).h(64);
                ui.heading("FreeDrive");
                ui.text(crate::i18n::tr("输入密码以解锁"));
                let enter = ui
                    .text_input(&mut self.password)
                    .password()
                    .w(320)
                    .submitted();
                if ui.button(crate::i18n::tr("解锁")).primary().clicked() || enter {
                    if self
                        .config
                        .settings
                        .security
                        .startup_password
                        .as_ref()
                        .is_some_and(|hash| {
                            freedrive::config::verify_password(&self.password, hash)
                        })
                    {
                        self.locked = false;
                        self.password.clear();
                        self.last_activity = Instant::now();
                        self.message.clear();
                    } else {
                        self.fail(crate::i18n::tr("密码不正确"));
                    }
                }
                if self.error {
                    let danger = ui.theme().danger;
                    ui.text(&self.message).text_color(danger);
                }
            });
            return;
        }
        ui.row().fill().children(|ui| {
            let surface = ui.theme().muted;
            ui.column()
                .w(200)
                .h_fill()
                .p(20)
                .gap(8)
                .bg(surface)
                .children(|ui| {
                    ui.row().gap(12).items_center().pb(24).children(|ui| {
                        ui.image(&self.logo).w(36).h(36);
                        ui.text("FreeDrive").font_bold().text_size(19);
                    });
                    for (page, label, icon) in [
                        (Page::Storage, crate::i18n::tr("存储"), IconName::Cloud),
                        (Page::Files, crate::i18n::tr("文件"), IconName::Folder),
                        (Page::Mounts, crate::i18n::tr("挂载"), IconName::HardDrive),
                        (
                            Page::Transfers,
                            crate::i18n::tr("传输"),
                            IconName::ArrowLeftRight,
                        ),
                        (Page::Tasks, crate::i18n::tr("任务"), IconName::Clock),
                    ] {
                        let response = ui
                            .sidebar_item(&mut self.page, page, label)
                            .icon(icon)
                            .response();
                        self.ui_rects.insert(label.into(), response.rect());
                    }
                    ui.spacer();
                    ui.sidebar_item(&mut self.page, Page::Settings, crate::i18n::tr("设置"))
                        .icon(IconName::Settings);
                    ui.sidebar_item(&mut self.page, Page::About, crate::i18n::tr("关于"))
                        .icon(IconName::Info);
                    ui.text(if self.exiting {
                        crate::i18n::tr("正在退出")
                    } else if self.snapshot.rclone_online {
                        crate::i18n::tr("服务已连接")
                    } else {
                        crate::i18n::tr("服务未连接")
                    })
                    .muted()
                    .text_sm();
                });
            ui.column().fill().p(28).gap(20).children(|ui| {
                if self.exiting {
                    ui.text(crate::i18n::tr("正在关闭挂载和后台组件"));
                    return;
                }
                match self.page {
                    Page::Storage => self.storage_view(ui),
                    Page::Files => self.files_view(ui),
                    Page::Mounts => self.mounts_view(ui),
                    Page::Transfers => self.transfers_view(ui),
                    Page::Tasks => self.tasks_view(ui),
                    Page::Settings => self.settings_view(ui),
                    Page::About => self.about_view(ui),
                }
                if !self.message.is_empty() {
                    let color = if self.error {
                        ui.theme().danger
                    } else {
                        ui.theme().muted_foreground
                    };
                    ui.text(&self.message).text_color(color);
                }
                if let Some(error) = self.snapshot.errors.last() {
                    let danger = ui.theme().danger;
                    ui.text(error).text_color(danger);
                }
            });
        });
        self.dialogs(ui);
        self.file_dialogs(ui);
        if self.config.settings.security.idle_timeout_minutes > 0
            || self.config.settings.security.lock_on_sleep
        {
            ui.request_repaint_after(Duration::from_secs(5));
        }
    }
}

impl Drop for DriveApp {
    fn drop(&mut self) {
        if let Some(tx) = self.sender.take() {
            let _ = tx.send(Request {
                id: 0,
                action: Action::Shutdown,
            });
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn bytes(value: f64) -> String {
    if value < 0.0 {
        return "—".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = value;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{v:.0} {}", units[i])
    } else {
        format!("{v:.1} {}", units[i])
    }
}
