//! Native forms use visual presets for beginners while preserving full provider schemas.
use crate::{
    providers::{
        apply_schema_defaults, build_catalog, field_list, find_provider_schema,
        matches_provider_filter, preset_tip, storage_display_name, typed_value, value_text,
    },
    ui::{DriveApp, Pending},
};
use cpui::{FileDialog, IconName, Ui};
use freedrive::{
    config::{
        CachePreset, Framework, Mount, Task, apply_cache_preset, infer_cache_preset,
        normalize_mount_parameters,
    },
    platform,
    service::{FileEntry, Storage},
    worker::Action,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MountPathMode {
    Desktop,
    AutoDrive,
    DriveLetter,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StorageStep {
    SelectPreset,
    Configure,
}

#[derive(Clone)]
pub enum Editor {
    None,
    Storage {
        storage: Storage,
        original: String,
        existing: bool,
        step: StorageStep,
        engine_filter: String,
        show_all_presets: bool,
        params: Value,
        fields: BTreeMap<String, String>,
        preserved_secrets: BTreeSet<String>,
        advanced: bool,
        raw: bool,
        json: String,
        filter: String,
    },
    Mount {
        mount: Mount,
        old: Option<String>,
        path_mode: MountPathMode,
        drive_letter: String,
        custom_path: String,
        show_advanced: bool,
        raw: bool,
        advanced: String,
    },
    Task {
        task: Task,
        old: Option<String>,
        interval: u32,
        h: u32,
        m: u32,
        s: u32,
        days: u32,
        filters: String,
        resync: bool,
        skip_temp_files: bool,
        compare_mode: String,
        conflict_mode: String,
        max_delete: u32,
        show_filters: bool,
    },
    NewFolder(String),
    Rename(FileEntry, String),
    Transfer {
        kind: String,
        target: String,
        path: String,
        files: Vec<FileEntry>,
    },
    Password(String, String),
    Components(Framework),
    OAuth {
        name: String,
        response: Value,
        answer: String,
    },
}
impl Editor {
    pub fn storage_picker() -> Self {
        Self::Storage {
            storage: Storage {
                name: String::new(),
                engine: "openlist".into(),
                kind: String::new(),
                id: None,
                status: String::new(),
            },
            original: String::new(),
            existing: false,
            step: StorageStep::SelectPreset,
            engine_filter: "all".into(),
            show_all_presets: false,
            params: json!({}),
            fields: BTreeMap::new(),
            preserved_secrets: BTreeSet::new(),
            advanced: false,
            raw: false,
            json: "{}".into(),
            filter: String::new(),
        }
    }
    pub fn webdav() -> Self {
        let mut params = json!({"vendor": "other"});
        if let Some(map) = params.as_object_mut() {
            map.insert("url".into(), json!(""));
            map.insert("user".into(), json!(""));
            map.insert("pass".into(), json!(""));
        }
        Self::storage(
            Storage {
                name: String::new(),
                engine: "rclone".into(),
                kind: "webdav".into(),
                id: None,
                status: String::new(),
            },
            params,
            false,
        )
    }
    pub fn storage(storage: Storage, mut params: Value, existing: bool) -> Self {
        let mut fields = BTreeMap::new();
        let mut preserved_secrets = BTreeSet::new();
        // Never pre-fill Rclone's obscured password ciphertext into editable text inputs:
        // keep them blank on edit and omit them from updates unless the user enters a new value.
        if existing
            && storage.engine == "rclone"
            && let Some(map) = params.as_object_mut()
        {
            for key in ["pass", "password", "pass2", "proxy_pass", "key_file_pass"] {
                if map
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.is_empty())
                {
                    preserved_secrets.insert(key.to_string());
                    map.remove(key);
                }
            }
        }
        for (key, value) in params.as_object().into_iter().flatten() {
            if key == "addition" {
                let addition = if let Some(text) = value.as_str() {
                    serde_json::from_str(text).unwrap_or_else(|_| json!({}))
                } else {
                    value.clone()
                };
                for (k, v) in addition.as_object().into_iter().flatten() {
                    fields.insert(format!("addition.{k}"), value_text(v));
                }
            } else {
                fields.insert(key.clone(), value_text(value));
            }
        }
        if storage.engine == "rclone" && storage.kind == "webdav" {
            fields
                .entry("vendor".into())
                .or_insert_with(|| "other".into());
        }
        Self::Storage {
            original: storage.name.clone(),
            storage,
            existing,
            step: StorageStep::Configure,
            engine_filter: "all".into(),
            show_all_presets: false,
            params: params.clone(),
            fields,
            preserved_secrets,
            advanced: false,
            raw: false,
            json: serde_json::to_string_pretty(&params).unwrap_or("{}".into()),
            filter: String::new(),
        }
    }
    pub fn mount(mut mount: Mount, old: Option<String>) -> Self {
        mount.parameters = normalize_mount_parameters(&mount.parameters);
        let (path_mode, drive_letter, custom_path) = classify_mount_path(&mount.mount_path);
        if old.is_none() && mount.mount_path.is_empty() && !mount.storage_name.is_empty() {
            mount.mount_path = format!("~/Desktop/{}", mount.storage_name);
        }
        let advanced = serde_json::to_string_pretty(&mount.parameters).unwrap_or("{}".into());
        Self::Mount {
            mount,
            old,
            path_mode,
            drive_letter,
            custom_path,
            show_advanced: false,
            raw: false,
            advanced,
        }
    }
    pub fn task(task: Task, old: Option<String>) -> Self {
        let read = |key: &str| task.run["time"][key].as_u64().unwrap_or(0) as u32;
        let is_new = old.is_none();
        let skip_temp_files = task
            .parameters
            .get("skipTempFiles")
            .and_then(Value::as_bool)
            .unwrap_or(is_new && task.task_type == "bisync");
        let compare_mode = task
            .parameters
            .get("compare")
            .and_then(Value::as_str)
            .unwrap_or("auto")
            .to_string();
        let conflict_mode = task
            .parameters
            .get("conflictMode")
            .and_then(Value::as_str)
            .unwrap_or("keep_both")
            .to_string();
        let max_delete = task
            .parameters
            .get("maxDelete")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 100) as u32;
        let filters = task.parameters["filterRules"]
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();

        Self::Task {
            interval: (task.run["interval"].as_u64().unwrap_or(3600000) / 1000) as u32,
            h: read("h"),
            m: read("m"),
            s: read("s"),
            days: read("intervalDays"),
            show_filters: !filters.is_empty(),
            filters,
            resync: task.parameters["resync"].as_bool().unwrap_or(false),
            skip_temp_files,
            compare_mode,
            conflict_mode,
            max_delete,
            task,
            old,
        }
    }
    pub fn bisync_task(default_remote: Option<String>) -> Self {
        let mut task = Task {
            name: String::new(),
            task_type: "bisync".into(),
            source: freedrive::config::TaskPath {
                storage_name: "@local".into(),
                path: String::new(),
                ..Default::default()
            },
            target: freedrive::config::TaskPath {
                storage_name: default_remote.unwrap_or_default(),
                path: "/".into(),
                ..Default::default()
            },
            parameters: json!({
                "compare": "auto",
                "conflictMode": "keep_both",
                "skipTempFiles": true,
                "maxDelete": 50
            }),
            enable: true,
            run: json!({"mode": "interval", "interval": 900000}),
            run_info: json!({}),
            ..Default::default()
        };
        if !task.target.storage_name.is_empty() {
            task.name = format!("{} 双向同步", task.target.storage_name);
        }
        Self::task(task, None)
    }
    pub fn oauth(name: String, response: Value) -> Self {
        Self::OAuth {
            name,
            response,
            answer: String::new(),
        }
    }
    fn title(&self) -> &str {
        match self {
            Self::Storage { existing, .. } => {
                if *existing {
                    crate::i18n::tr("编辑存储")
                } else {
                    crate::i18n::tr("添加存储")
                }
            }
            Self::Mount { .. } => crate::i18n::tr("挂载设置"),
            Self::Task { .. } => crate::i18n::tr("任务设置"),
            Self::NewFolder(_) => crate::i18n::tr("新建文件夹"),
            Self::Rename(..) => crate::i18n::tr("重命名"),
            Self::Transfer { kind, .. } => {
                if kind == "move" {
                    crate::i18n::tr("移动文件")
                } else {
                    crate::i18n::tr("复制文件")
                }
            }
            Self::Password(..) => crate::i18n::tr("设置密码"),
            Self::Components(_) => crate::i18n::tr("组件高级设置"),
            Self::OAuth { .. } => crate::i18n::tr("存储授权"),
            Self::None => "",
        }
    }
}

impl DriveApp {
    pub fn storage_editor_name(&self) -> String {
        match &self.editor {
            Editor::Storage { storage, .. } => storage.name.clone(),
            Editor::OAuth { name, .. } => name.clone(),
            _ => String::new(),
        }
    }
    pub fn open_transfer(&mut self, kind: &str) {
        self.editor = Editor::Transfer {
            kind: kind.into(),
            target: self.storage.clone(),
            path: "/".into(),
            files: self
                .selected
                .iter()
                .filter_map(|i| self.files.get(*i).cloned())
                .collect(),
        };
        self.open_editor = true;
    }
    pub fn dialogs(&mut self, ui: &mut Ui<'_>) {
        if std::mem::take(&mut self.open_editor) {
            ui.open_dialog("editor");
        }
        if std::mem::take(&mut self.close_editor) {
            ui.close_dialog("editor");
        }
        if std::mem::take(&mut self.confirm_open) {
            ui.open_dialog("confirm");
        }
        if let Some((message, action)) = self.confirm.clone() {
            ui.dialog("confirm")
                .title(crate::i18n::tr("确认操作"))
                .children(|ui| {
                    ui.text(message);
                    ui.row().gap(12).children(|ui| {
                        if ui.button(crate::i18n::tr("取消")).clicked() {
                            ui.close_dialog("confirm");
                        }
                        if ui.button(crate::i18n::tr("确认")).danger().clicked() {
                            let pending = match &action {
                                Action::TestWebdavWrite(name) => {
                                    self.message.clear();
                                    self.error = false;
                                    Pending::TestWebdavWrite(name.clone())
                                }
                                _ => Pending::Save,
                            };
                            self.send(action, pending);
                            ui.close_dialog("confirm");
                        }
                    });
                });
        }
        let mut editor = std::mem::replace(&mut self.editor, Editor::None);
        let title = if self.folder_picker.is_some() {
            crate::i18n::tr("选择云端目录").to_string()
        } else {
            editor.title().to_string()
        };
        let mut action = None;
        let mut test_action = None;
        let mut picker_open: Option<(bool, String, String)> = None;
        let mut picker_navigate: Option<String> = None;
        let mut picker_mkdir: Option<(String, String, String)> = None;
        let mut picker_confirm: Option<(bool, String)> = None;
        let mut picker_close = false;
        let mut error = None;
        let mut cancel = false;
        let mut next_engine = None;
        let mut retry_providers = false;
        let existing_mount_paths: Vec<String> = self
            .config
            .mount
            .lists
            .iter()
            .map(|item| item.mount_path.clone())
            .collect();
        let available_drives = platform::available_drive_letters(&existing_mount_paths);
        let sheet_width = if matches!(editor, Editor::Storage { .. }) {
            660
        } else {
            580
        };
        ui.sheet("editor").title(title).size(sheet_width).children(|ui|{
            if let Some(picker) = &self.folder_picker {
                let storage = picker.storage.clone();
                let current_path = picker.path.clone();
                let is_target = picker.is_target;
                let entries = picker.entries.clone();
                let loading = picker.loading;
                let picker_error = picker.error.clone();
                ui.column().fill().gap(16).children(|ui| {
                    ui.text(format!("{storage} · {current_path}")).muted();
                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui
                            .button(crate::i18n::tr("上一级"))
                            .icon(IconName::ArrowUp)
                            .disabled(current_path == "/")
                            .clicked()
                        {
                            let trimmed = current_path.trim_matches('/');
                            let parent = trimmed
                                .rsplit_once('/')
                                .map(|(parent, _)| format!("/{parent}/"))
                                .unwrap_or_else(|| "/".into());
                            picker_navigate = Some(parent);
                        }
                        if ui
                            .button(crate::i18n::tr("刷新"))
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            picker_navigate = Some(current_path.clone());
                        }
                        ui.spacer();
                        if ui.button(crate::i18n::tr("返回")).clicked() {
                            picker_close = true;
                        }
                    });
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text_input(&mut self.folder_picker_new_name)
                            .placeholder(crate::i18n::tr("输入新文件夹名称"))
                            .w_fill();
                        if ui
                            .button(crate::i18n::tr("新建文件夹"))
                            .icon(IconName::FolderPlus)
                            .clicked()
                        {
                            if invalid_filename(&self.folder_picker_new_name) {
                                error = Some(crate::i18n::tr("请输入不含路径分隔符的名称").into());
                            } else {
                                let base = current_path.trim_matches('/');
                                let created = if base.is_empty() {
                                    self.folder_picker_new_name.trim().to_string()
                                } else {
                                    format!("{base}/{}", self.folder_picker_new_name.trim())
                                };
                                let next_dir = format!("/{created}/");
                                picker_mkdir = Some((storage.clone(), created, next_dir));
                            }
                        }
                    });
                    if !picker_error.is_empty() {
                        let danger = ui.theme().danger;
                        ui.text(picker_error).text_color(danger);
                    }
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(8).children(|ui| {
                            if loading {
                                ui.text(crate::i18n::tr("正在读取目录")).muted();
                            } else if entries.is_empty() {
                                ui.text(crate::i18n::tr("当前目录下没有子文件夹")).muted();
                            } else {
                                for entry in &entries {
                                    let next = format!("/{}/", entry.path.trim_matches('/'));
                                    if ui
                                        .button(&entry.name)
                                        .icon(IconName::Folder)
                                        .ghost()
                                        .clicked()
                                    {
                                        picker_navigate = Some(next);
                                    }
                                }
                            }
                        });
                    });
                    ui.row().w_fill().gap(12).children(|ui| {
                        if ui
                            .button(crate::i18n::tr("选择当前目录"))
                            .primary()
                            .clicked()
                        {
                            picker_confirm = Some((is_target, current_path));
                        }
                        if ui.button(crate::i18n::tr("取消")).clicked() {
                            picker_close = true;
                        }
                    });
                });
                return;
            }
            if let Editor::Storage {
                storage,
                existing: false,
                step: step @ StorageStep::SelectPreset,
                engine_filter,
                show_all_presets,
                params,
                fields,
                advanced,
                raw,
                json: raw_json,
                filter,
                ..
            } = &mut editor
            {
                let lang = crate::i18n::current_lang();
                let rclone_data = self.providers.get("rclone");
                let openlist_data = self.providers.get("openlist");
                let loading_providers = self
                    .pending
                    .values()
                    .any(|p| matches!(p, Pending::Providers(_)));
                let catalog = build_catalog(
                    rclone_data,
                    openlist_data,
                    lang,
                    engine_filter,
                    *show_all_presets,
                );
                let query = filter.trim().to_lowercase();
                let filtered: Vec<_> = catalog
                    .iter()
                    .filter(|preset| query.is_empty() || preset.search_haystack.contains(&query))
                    .collect();

                if !filtered
                    .iter()
                    .any(|p| p.engine == storage.engine && p.key == storage.kind)
                    && let Some(first) = filtered.first()
                {
                    storage.engine = first.engine.clone();
                    storage.kind = first.key.clone();
                }

                ui.column().fill().gap(12).children(|ui| {
                    ui.text(crate::i18n::tr("选择网盘或存储预设"))
                        .muted()
                        .text_sm();
                    ui.text_input(filter)
                        .placeholder(crate::i18n::tr(
                            "搜索网盘或存储预设，例如：OneDrive、阿里云盘、百度网盘、WebDAV、S3",
                        ))
                        .icon(IconName::Search)
                        .w_fill()
                        .autofocus()
                        .aria_label(crate::i18n::tr("搜索存储预设"));

                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.text(crate::i18n::tr("服务"));
                        let filter_choices = [
                            ("all".to_string(), crate::i18n::tr("全部服务")),
                            ("openlist".to_string(), "OpenList"),
                            ("rclone".to_string(), "Rclone"),
                        ];
                        if ui
                            .select(engine_filter, &filter_choices)
                            .aria_label(crate::i18n::tr("服务来源"))
                            .changed()
                        {
                            storage.kind.clear();
                        }
                        ui.checkbox(show_all_presets, crate::i18n::tr("显示全部类型"));
                        ui.spacer();
                        ui.text(crate::i18n::formatted(
                            "{} 项预设",
                            "{} presets",
                            "{} 項預設",
                            &[filtered.len().to_string()],
                        ))
                        .muted()
                        .text_sm();
                    });

                    if !self.provider_errors.is_empty() {
                        let danger = ui.theme().danger;
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            let details = self
                                .provider_errors
                                .iter()
                                .map(|(engine, msg)| format!("{engine}: {msg}"))
                                .collect::<Vec<_>>()
                                .join(" · ");
                            ui.text(details).text_color(danger).text_sm();
                            ui.spacer();
                            if ui.button(crate::i18n::tr("重试")).small().clicked() {
                                retry_providers = true;
                            }
                        });
                    }

                    let mut advance_to_config = false;
                    let surface = ui.theme().muted;
                    let border = ui.theme().border;
                    ui.scroll()
                        .fill()
                        .p(10)
                        .bg(surface)
                        .border(1, border)
                        .rounded(8)
                        .children(|ui| {
                            ui.column().w_fill().gap(8).children(|ui| {
                                if filtered.is_empty() {
                                    let empty_text = if loading_providers
                                        || (rclone_data.is_none() && openlist_data.is_none())
                                    {
                                        crate::i18n::tr("正在读取存储预设列表")
                                    } else {
                                        crate::i18n::tr("没有匹配的存储类型")
                                    };
                                    ui.text(empty_text).muted();
                                    if query.contains("nfs") {
                                        ui.text(crate::i18n::tr(
                                            "提示：可先在系统中挂载 NFS，再选择“本地存储”指向该挂载目录",
                                        ))
                                        .muted()
                                        .text_sm();
                                    }
                                } else {
                                    for chunk in filtered.chunks(3) {
                                        ui.row().w_fill().gap(8).children(|ui| {
                                            for preset in chunk {
                                                let selected = storage.engine == preset.engine
                                                    && storage.kind == preset.key;
                                                let button =
                                                    ui.button(&preset.display_label).w_fill();
                                                let response = if selected {
                                                    button.primary().response()
                                                } else {
                                                    button.outline().response()
                                                };
                                                if response.clicked() {
                                                    let changed = storage.engine != preset.engine
                                                        || storage.kind != preset.key;
                                                    storage.engine = preset.engine.clone();
                                                    storage.kind = preset.key.clone();
                                                    if changed {
                                                        fields.clear();
                                                        *params = json!({});
                                                        *advanced = false;
                                                        *raw = false;
                                                        self.storage_test_status = None;
                                                    }
                                                    if response.clicks() >= 2 {
                                                        advance_to_config = true;
                                                    }
                                                }
                                            }
                                            for _ in chunk.len()..3 {
                                                ui.column().w_fill().children(|_| {});
                                            }
                                        });
                                    }
                                }
                            });
                        });

                    let selected_preset = catalog
                        .iter()
                        .find(|preset| {
                            preset.engine == storage.engine && preset.key == storage.kind
                        })
                        .cloned();

                    if let Some(preset) = &selected_preset {
                        ui.column()
                            .w_fill()
                            .p(12)
                            .gap(6)
                            .bg(surface)
                            .border(1, border)
                            .rounded(8)
                            .children(|ui| {
                                let engine_name = if preset.engine == "openlist" {
                                    "OpenList"
                                } else {
                                    "Rclone"
                                };
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.text(&preset.label).font_semibold();
                                    ui.text(format!("{engine_name} · {}", preset.key))
                                        .muted()
                                        .text_sm();
                                });
                                if !preset.description.is_empty() {
                                    ui.text(&preset.description).muted().text_sm();
                                }
                                if let Some(tip) = preset_tip(&preset.engine, &preset.key) {
                                    ui.text(tip).text_sm();
                                }
                            });
                    }

                    ui.row().w_fill().gap(12).children(|ui| {
                        if ui
                            .button(crate::i18n::tr("下一步"))
                            .primary()
                            .disabled(selected_preset.is_none())
                            .clicked()
                        {
                            advance_to_config = true;
                        }
                        if ui.button(crate::i18n::tr("取消")).clicked() {
                            cancel = true;
                        }
                    });

                    if advance_to_config && let Some(preset) = selected_preset {
                        apply_schema_defaults(
                            &preset.engine,
                            &preset.key,
                            &preset.schema,
                            fields,
                            params,
                        );
                        if preset.engine == "rclone" && preset.key == "webdav" {
                            fields
                                .entry("vendor".into())
                                .or_insert_with(|| "other".into());
                            params["vendor"] = json!(
                                fields.get("vendor").map(String::as_str).unwrap_or("other")
                            );
                        }
                        *raw_json =
                            serde_json::to_string_pretty(params).unwrap_or_else(|_| "{}".into());
                        *step = StorageStep::Configure;
                    }
                });
                return;
            }
            ui.scroll().fill().children(|ui|{ui.column().w_fill().gap(16).children(|ui|{match &mut editor {
                Editor::Storage{
                    storage,
                    original,
                    existing,
                    step,
                    params,
                    fields,
                    preserved_secrets,
                    advanced,
                    raw,
                    json:raw_json,
                    ..
                }=>{
                    let lang = crate::i18n::current_lang();
                    let rclone_data = self.providers.get("rclone");
                    let openlist_data = self.providers.get("openlist");

                    let schema =
                        find_provider_schema(&self.providers, &storage.engine, &storage.kind);
                    apply_schema_defaults(&storage.engine, &storage.kind, &schema, fields, params);

                    if !*existing {
                        ui.row().w_fill().gap(12).items_center().children(|ui| {
                            ui.text(storage_display_name(&storage.kind)).font_semibold();
                            ui.text(format!(
                                "{} · {}",
                                if storage.engine == "openlist" {
                                    "OpenList"
                                } else {
                                    "Rclone"
                                },
                                storage.kind
                            ))
                            .muted()
                            .text_sm();
                            ui.spacer();
                            if ui
                                .button(crate::i18n::tr("更换存储类型"))
                                .outline()
                                .small()
                                .clicked()
                            {
                                *step = StorageStep::SelectPreset;
                            }
                        });
                        ui.row().w_fill().gap(12).items_center().children(|ui| {
                            ui.text(crate::i18n::tr("服务")).w(72);
                            if ui
                                .select(
                                    &mut storage.engine,
                                    &[
                                        ("openlist".into(), "OpenList"),
                                        ("rclone".into(), "Rclone"),
                                    ],
                                )
                                .aria_label(crate::i18n::tr("服务"))
                                .changed()
                            {
                                let engine_catalog = build_catalog(
                                    rclone_data,
                                    openlist_data,
                                    lang,
                                    &storage.engine,
                                    true,
                                );
                                storage.kind = engine_catalog
                                    .first()
                                    .map(|p| p.key.clone())
                                    .unwrap_or_default();
                                fields.clear();
                                *params = json!({});
                                self.storage_test_status = None;
                                if !self.providers.contains_key(&storage.engine) {
                                    next_engine = Some(storage.engine.clone());
                                }
                            }
                        });
                        let engine_catalog = build_catalog(
                            rclone_data,
                            openlist_data,
                            lang,
                            &storage.engine,
                            true,
                        );
                        let choices: Vec<(String, String)> = engine_catalog
                            .iter()
                            .map(|p| (p.key.clone(), format!("{} ({})", p.label, p.key)))
                            .collect();
                        if !choices.is_empty() {
                            ui.row().w_fill().gap(12).items_center().children(|ui| {
                                ui.text(crate::i18n::tr("存储类型")).w(72);
                                if ui
                                    .combobox(&mut storage.kind, &choices)
                                    .placeholder(crate::i18n::tr("搜索存储类型"))
                                    .w_fill()
                                    .aria_label(crate::i18n::tr("存储类型"))
                                    .changed()
                                {
                                    fields.clear();
                                    *params = json!({});
                                    self.storage_test_status = None;
                                }
                            });
                        } else {
                            ui.text(if !self.providers.contains_key(&storage.engine) {
                                crate::i18n::tr("正在读取存储类型")
                            } else {
                                crate::i18n::tr("没有匹配的存储类型")
                            })
                            .muted();
                        }
                    }
                    let auth_failed = *existing && self.config.task.iter().any(|task| {
                        self.snapshot.webdav_auth_failure(task).is_some_and(|(item, _)| item.name == *original)
                    });
                    if auth_failed {
                        let danger = ui.theme().danger;
                        ui.text(crate::i18n::tr("上次同步认证失败。请核对用户名，重新输入密码并保存，再回到任务验证写入权限")).text_color(danger);
                    } else if let Some(tip) = preset_tip(&storage.engine, &storage.kind) {
                        ui.text(tip).muted().text_sm();
                    }
                    ui.text(crate::i18n::tr("存储名称"));
                    let name_input = ui.text_input(&mut storage.name)
                        .placeholder(crate::i18n::tr("例如：我的网盘"))
                        .w_fill()
                        .aria_label(crate::i18n::tr("存储名称"));
                    if !auth_failed { name_input.autofocus(); } else { name_input.response(); }
                    let schema =
                        find_provider_schema(&self.providers, &storage.engine, &storage.kind);
                    let is_rclone_webdav = storage.engine == "rclone" && storage.kind == "webdav";
                    if *raw {ui.textarea(raw_json).w_fill().multiline(12);}
                    else if is_rclone_webdav {
                        let url_val = fields.entry("url".into()).or_default();
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(crate::i18n::tr("服务器地址 (URL) *"));
                            ui.text_input(url_val)
                                .placeholder(crate::i18n::tr("例如：https://dav.example.com/dav/"))
                                .w_fill();
                        });
                        params["url"] = json!(url_val.trim());

                        let vendor_val = fields
                            .entry("vendor".into())
                            .or_insert_with(|| "other".into());
                        let vendor_choices = vec![
                            ("other".into(), crate::i18n::tr("通用 WebDAV（推荐）")),
                            ("nextcloud".into(), "Nextcloud"),
                            ("owncloud".into(), "OwnCloud"),
                            ("rclone".into(), "Rclone WebDAV"),
                            ("sharepoint".into(), "SharePoint"),
                            ("sharepoint-ntlm".into(), "SharePoint (NTLM)"),
                            ("fastmail".into(), "Fastmail"),
                        ];
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(crate::i18n::tr("服务商类型"));
                            ui.select(vendor_val, &vendor_choices).w_fill();
                        });
                        params["vendor"] = json!(vendor_val.as_str());

                        let user_val = fields.entry("user".into()).or_default();
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(crate::i18n::tr("用户名"));
                            ui.text_input(user_val)
                                .placeholder(crate::i18n::tr("WebDAV 账号（公开访问可留空）"))
                                .w_fill();
                        });
                        params["user"] = json!(user_val.as_str());

                        let pass_val = fields.entry("pass".into()).or_default();
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(crate::i18n::tr("密码 / 应用专用密码"));
                            let password = ui.text_input(pass_val)
                                .password()
                                .placeholder(if *existing && !auth_failed {
                                    crate::i18n::tr("留空则保留原密码")
                                } else {
                                    crate::i18n::tr("输入密码或应用专用密码")
                                })
                                .w_fill();
                            if auth_failed { password.autofocus(); } else { password.response(); }
                        });
                        if !*existing || !pass_val.is_empty() {
                            params["pass"] = json!(pass_val.as_str());
                        } else if let Some(map) = params.as_object_mut() {
                            map.remove("pass");
                        }

                        if *advanced {
                            for field in field_list(&storage.engine, &storage.kind, &schema) {
                                if matches!(field.name.as_str(), "type" | "url" | "vendor" | "user" | "pass") {
                                    continue;
                                }
                                if *existing
                                    && field.secret
                                    && !preserved_secrets.contains(&field.name)
                                    && params
                                        .get(&field.name)
                                        .and_then(Value::as_str)
                                        .is_some_and(|v| !v.is_empty())
                                {
                                    preserved_secrets.insert(field.name.clone());
                                    fields.remove(&field.name);
                                    if let Some(map) = params.as_object_mut() {
                                        map.remove(&field.name);
                                    }
                                }
                                let default = field.default.clone();
                                let value = fields.entry(field.name.clone()).or_insert(default);
                                ui.column().w_fill().gap(8).children(|ui| {
                                    ui.text(&field.name);
                                    if field.kind == "bool" {
                                        let mut checked = value == "true";
                                        if ui.checkbox(&mut checked, crate::i18n::tr("启用")).changed() {
                                            *value = checked.to_string();
                                        }
                                    } else {
                                        let input = ui.text_input(value).w_fill();
                                        if field.secret {
                                            let input = input.password();
                                            if *existing {
                                                input.placeholder(crate::i18n::tr("留空则保留原密码"));
                                            }
                                        } else {
                                            input.response();
                                        }
                                    }
                                    if !field.help.is_empty() {
                                        ui.text(&field.help).muted().text_sm();
                                    }
                                });
                                if *existing && field.secret && value.is_empty() {
                                    if let Some(map) = params.as_object_mut() {
                                        map.remove(&field.name);
                                    }
                                } else {
                                    params[&field.name] = typed_value(value, &field.kind);
                                }
                            }
                        }
                    }
                    else {
                        let options = field_list(&storage.engine, &storage.kind, &schema);
                        for field in options {
                            if field.name=="mount_path"||field.name=="type" {continue}
                            if *existing
                                && storage.engine == "rclone"
                                && field.secret
                                && !preserved_secrets.contains(&field.name)
                                && params
                                    .get(&field.name)
                                    .and_then(Value::as_str)
                                    .is_some_and(|v| !v.is_empty())
                            {
                                preserved_secrets.insert(field.name.clone());
                                fields.remove(&field.name);
                                if let Some(map) = params.as_object_mut() {
                                    map.remove(&field.name);
                                }
                            }
                            let default=field.default.clone();let value=fields.entry(field.name.clone()).or_insert(default);
                            if field.advanced&&!*advanced {continue}
                            let selected_provider = fields_provider(params).to_string();
                            if !matches_provider_filter(&field.provider, &selected_provider) {
                                continue;
                            }
                            let filtered_choices: Vec<(String, String)> = field
                                .choices
                                .iter()
                                .filter(|(_, _, ex_provider)| {
                                    matches_provider_filter(ex_provider, &selected_provider)
                                })
                                .map(|(v, label, _)| (v.clone(), label.clone()))
                                .collect();
                            ui.column().w_fill().gap(8).children(|ui|{
                                ui.text(format!("{}{}",field.name.trim_start_matches("addition."),if field.required{" *"}else{""}));
                                if field.kind=="bool" {let mut checked=value=="true";if ui.checkbox(&mut checked,crate::i18n::tr("启用")).changed(){*value=checked.to_string();}}
                                else if field.fixed_select && !filtered_choices.is_empty() {
                                    ui.select(value, &filtered_choices)
                                        .aria_label(field.name.trim_start_matches("addition."))
                                        .w_fill();
                                }
                                else if !filtered_choices.is_empty() {
                                    if filtered_choices.len() > 10 {
                                        ui.combobox(value, &filtered_choices)
                                            .aria_label(field.name.trim_start_matches("addition."))
                                            .w_fill();
                                    } else {
                                        ui.select(value, &filtered_choices)
                                            .aria_label(field.name.trim_start_matches("addition."))
                                            .w_fill();
                                    }
                                    ui.text_input(value).w_fill();
                                }
                                else {
                                    let input = ui.text_input(value).w_fill();
                                    if field.secret {
                                        let input = input.password();
                                        if *existing && storage.engine == "rclone" {
                                            input.placeholder(crate::i18n::tr("留空则保留原密码"));
                                        }
                                    } else {
                                        input.response();
                                    }
                                }
                                if !field.help.is_empty(){ui.text(&field.help).muted().text_sm();}
                            });
                            if *existing
                                && storage.engine == "rclone"
                                && field.secret
                                && value.is_empty()
                            {
                                if let Some(map) = params.as_object_mut() {
                                    map.remove(&field.name);
                                }
                            } else {
                                let typed=typed_value(value,&field.kind);
                                if let Some(key)=field.name.strip_prefix("addition."){if !params["addition"].is_object(){params["addition"]=json!({});}params["addition"][key]=typed;}else{params[&field.name]=typed;}
                            }
                        }
                    }
                    ui.row().gap(16).children(|ui|{
                        ui.checkbox(advanced,crate::i18n::tr("显示高级选项"));
                        if *advanced
                            && ui.checkbox(raw, crate::i18n::tr("编辑原始参数")).changed()
                        {
                            if *raw {
                                *raw_json = serde_json::to_string_pretty(params)
                                    .unwrap_or_else(|_| "{}".into());
                            } else {
                                match serde_json::from_str::<Value>(raw_json) {
                                    Ok(value) => {
                                        *params = value;
                                        fields.clear();
                                        for (k, v) in params.as_object().into_iter().flatten() {
                                            fields.insert(k.clone(), value_text(v));
                                        }
                                    }
                                    Err(e) => {
                                        *raw = true;
                                        error = Some(e.to_string());
                                    }
                                }
                            }
                        }
                    });
                    if let Some((ok, text)) = &self.storage_test_status {
                        let color = if *ok { ui.theme().accent } else { ui.theme().danger };
                        ui.text(text).text_color(color);
                    }
                },
                Editor::Mount{mount,old,path_mode,drive_letter,custom_path,show_advanced,raw,advanced}=>{
                    let storage_choices = self.choose_storage();
                    if mount.storage_name.is_empty()
                        && let Some((first, _)) = storage_choices.first()
                    {
                        mount.storage_name = first.clone();
                        if *path_mode == MountPathMode::Desktop {
                            mount.mount_path = format!("~/Desktop/{}", mount.storage_name);
                        }
                    }
                    ui.text(crate::i18n::tr("选择存储"));
                    let previous_storage = mount.storage_name.clone();
                    if ui.select(&mut mount.storage_name, &storage_choices).w_fill().changed()
                        && old.is_none()
                    {
                        if *path_mode == MountPathMode::Desktop {
                            mount.mount_path = format!("~/Desktop/{}", mount.storage_name);
                        }
                        let vol = mount.parameters["mountOpt"]["VolumeName"].as_str().unwrap_or("");
                        if vol.is_empty() || vol == previous_storage {
                            mount.parameters["mountOpt"]["VolumeName"] = json!(mount.storage_name);
                        }
                        let is_network_fs = self.snapshot.storages.iter().any(|s| {
                            s.name == mount.storage_name
                                && matches!(s.kind.to_ascii_lowercase().as_str(), "smb" | "nfs")
                        });
                        if is_network_fs {
                            mount.parameters["mountOpt"]["NetworkMode"] = json!(true);
                        }
                    }

                    ui.text(crate::i18n::tr("挂载位置预设"));
                    ui.row().gap(8).children(|ui| {
                        let modes: &[(MountPathMode, &str)] = if cfg!(windows) {
                            &[
                                (MountPathMode::Desktop, crate::i18n::tr("桌面文件夹（推荐）")),
                                (MountPathMode::AutoDrive, crate::i18n::tr("自动分配盘符")),
                                (MountPathMode::DriveLetter, crate::i18n::tr("指定盘符")),
                                (MountPathMode::Custom, crate::i18n::tr("自定义路径")),
                            ]
                        } else {
                            &[
                                (MountPathMode::Desktop, crate::i18n::tr("桌面文件夹（推荐）")),
                                (MountPathMode::Custom, crate::i18n::tr("自定义路径")),
                            ]
                        };
                        for (mode, label) in modes {
                            let active = *path_mode == *mode;
                            let button = ui.button(*label);
                            let clicked = if active {
                                button.primary().clicked()
                            } else {
                                button.clicked()
                            };
                            if clicked {
                                *path_mode = *mode;
                                match mode {
                                    MountPathMode::Desktop => {
                                        mount.mount_path = format!("~/Desktop/{}", mount.storage_name);
                                    }
                                    MountPathMode::AutoDrive => {
                                        mount.mount_path = "*".into();
                                        if mount.parameters["mountOpt"]["VolumeName"]
                                            .as_str()
                                            .unwrap_or("")
                                            .is_empty()
                                        {
                                            mount.parameters["mountOpt"]["VolumeName"] =
                                                json!(mount.storage_name);
                                        }
                                    }
                                    MountPathMode::DriveLetter => {
                                        if drive_letter.is_empty()
                                            && let Some(first) = available_drives.first()
                                        {
                                            *drive_letter = first.clone();
                                        }
                                        mount.mount_path = drive_letter.clone();
                                        if mount.parameters["mountOpt"]["VolumeName"]
                                            .as_str()
                                            .unwrap_or("")
                                            .is_empty()
                                        {
                                            mount.parameters["mountOpt"]["VolumeName"] =
                                                json!(mount.storage_name);
                                        }
                                    }
                                    MountPathMode::Custom => {
                                        mount.mount_path = custom_path.clone();
                                    }
                                }
                            }
                        }
                    });

                    match *path_mode {
                        MountPathMode::Desktop => {
                            let target_name = if mount.storage_name.is_empty() {
                                "FreeDrive"
                            } else {
                                &mount.storage_name
                            };
                            mount.mount_path = format!("~/Desktop/{target_name}");
                            let preview = platform::desktop_dir()
                                .map(|dir| dir.join(target_name).display().to_string())
                                .unwrap_or_else(|| mount.mount_path.clone());
                            ui.text(preview).muted().text_sm();
                        }
                        MountPathMode::AutoDrive => {
                            mount.mount_path = "*".into();
                            let hint = available_drives
                                .first()
                                .map(|letter| {
                                    crate::i18n::formatted(
                                        "保存时将自动分配空闲盘符（当前优先 {}）",
                                        "Automatically assigns a free drive letter (next: {})",
                                        "儲存時將自動分配空閒磁碟代號（目前優先 {}）",
                                        std::slice::from_ref(letter),
                                    )
                                })
                                .unwrap_or_else(|| crate::i18n::tr("没有可用的空闲盘符").into());
                            ui.text(hint).muted().text_sm();
                        }
                        MountPathMode::DriveLetter => {
                            let mut drive_choices: Vec<(String, String)> = available_drives
                                .iter()
                                .map(|letter| (letter.clone(), letter.clone()))
                                .collect();
                            if !drive_letter.is_empty()
                                && !drive_choices.iter().any(|(val, _)| val == drive_letter)
                            {
                                drive_choices.insert(0, (drive_letter.clone(), drive_letter.clone()));
                            }
                            if drive_letter.is_empty()
                                && let Some((first, _)) = drive_choices.first()
                            {
                                *drive_letter = first.clone();
                            }
                            ui.select(drive_letter, &drive_choices).w_fill();
                            mount.mount_path = drive_letter.clone();
                        }
                        MountPathMode::Custom => {
                            ui.row().w_fill().gap(8).children(|ui| {
                                ui.text_input(custom_path)
                                    .placeholder(crate::i18n::tr("输入或选择本地挂载路径"))
                                    .w_fill();
                                if ui
                                    .button(crate::i18n::tr("选择文件夹"))
                                    .icon(IconName::Folder)
                                    .clicked()
                                {
                                    ui.show_file_dialog(
                                        "mount-folder",
                                        FileDialog::open_folder()
                                            .title(crate::i18n::tr("选择挂载目录")),
                                    );
                                }
                            });
                            mount.mount_path = custom_path.clone();
                        }
                    }

                    let is_drive_mount = cfg!(windows)
                        && matches!(*path_mode, MountPathMode::AutoDrive | MountPathMode::DriveLetter);
                    if is_drive_mount {
                        let mut volume_name = mount.parameters["mountOpt"]["VolumeName"]
                            .as_str()
                            .unwrap_or("")
                            .to_string();
                        ui.text(crate::i18n::tr("卷标名称（可选）"));
                        if ui
                            .text_input(&mut volume_name)
                            .placeholder(crate::i18n::tr("在“此电脑”中显示的名称"))
                            .w_fill()
                            .changed()
                        {
                            mount.parameters["mountOpt"]["VolumeName"] = json!(volume_name);
                        }
                    }

                    ui.text(crate::i18n::tr("缓存策略预设"));
                    let current_preset = infer_cache_preset(&mount.parameters);
                    ui.row().gap(8).children(|ui| {
                        for (preset, label) in [
                            (CachePreset::Balanced, crate::i18n::tr("均衡推荐")),
                            (CachePreset::Performance, crate::i18n::tr("性能优先")),
                            (CachePreset::LowDisk, crate::i18n::tr("省空间")),
                            (CachePreset::Compatibility, crate::i18n::tr("兼容模式")),
                        ] {
                            let button = ui.button(label);
                            let clicked = if current_preset == preset {
                                button.primary().clicked()
                            } else {
                                button.clicked()
                            };
                            if clicked {
                                apply_cache_preset(&mut mount.parameters, preset);
                                *advanced = serde_json::to_string_pretty(&mount.parameters)
                                    .unwrap_or_else(|_| "{}".into());
                            }
                        }
                    });
                    ui.text(cache_preset_description(current_preset))
                        .muted()
                        .text_sm();

                    let mut read_only = mount.parameters["vfsOpt"]["ReadOnly"]
                        .as_bool()
                        .unwrap_or(false);
                    let mut simulate_hard_drive = !mount.parameters["mountOpt"]["NetworkMode"]
                        .as_bool()
                        .unwrap_or(false);
                    ui.row().gap(16).children(|ui| {
                        ui.checkbox(&mut mount.auto_mount, crate::i18n::tr("启动时自动挂载"));
                        if ui.checkbox(&mut read_only, crate::i18n::tr("只读挂载")).changed() {
                            mount.parameters["vfsOpt"]["ReadOnly"] = json!(read_only);
                        }
                        if is_drive_mount
                            && ui
                                .checkbox(
                                    &mut simulate_hard_drive,
                                    crate::i18n::tr("模拟本地硬盘"),
                                )
                                .changed()
                        {
                            mount.parameters["mountOpt"]["NetworkMode"] =
                                json!(!simulate_hard_drive);
                        }
                    });

                    ui.row().gap(16).children(|ui| {
                        ui.checkbox(show_advanced, crate::i18n::tr("显示高级选项"));
                        if *show_advanced
                            && ui.checkbox(raw, crate::i18n::tr("编辑原始 JSON")).changed()
                        {
                            if *raw {
                                *advanced = serde_json::to_string_pretty(&mount.parameters)
                                    .unwrap_or_else(|_| "{}".into());
                            } else {
                                match serde_json::from_str::<Value>(advanced) {
                                    Ok(parsed) => {
                                        mount.parameters = normalize_mount_parameters(&parsed);
                                    }
                                    Err(err) => {
                                        *raw = true;
                                        error = Some(err.to_string());
                                    }
                                }
                            }
                        }
                    });

                    if *show_advanced {
                        if *raw {
                            ui.textarea(advanced).w_fill().multiline(10);
                        } else {
                            let mut cache_gb = (mount.parameters["vfsOpt"]["CacheMaxSize"]
                                .as_i64()
                                .unwrap_or(10_737_418_240)
                                .max(0)
                                / 1_073_741_824) as u32;
                            let mut write_back_sec = (mount.parameters["vfsOpt"]["WriteBack"]
                                .as_i64()
                                .unwrap_or(5_000_000_000)
                                .max(0)
                                / 1_000_000_000) as u32;
                            let mut dir_cache_sec = (mount.parameters["vfsOpt"]["DirCacheTime"]
                                .as_i64()
                                .unwrap_or(120_000_000_000)
                                .max(0)
                                / 1_000_000_000) as u32;
                            let mut read_ahead_mb = (mount.parameters["vfsOpt"]["ReadAhead"]
                                .as_i64()
                                .unwrap_or(33_554_432)
                                .max(0)
                                / 1_048_576) as u32;
                            ui.row().gap(16).children(|ui| {
                                ui.column().gap(4).children(|ui| {
                                    ui.text(crate::i18n::tr("最大缓存（GB）")).text_sm();
                                    if ui.number_input(&mut cache_gb, 0..=1024).changed() {
                                        mount.parameters["vfsOpt"]["CacheMaxSize"] =
                                            json!(i64::from(cache_gb) * 1_073_741_824_i64);
                                    }
                                });
                                ui.column().gap(4).children(|ui| {
                                    ui.text(crate::i18n::tr("回写延迟（秒）")).text_sm();
                                    if ui.number_input(&mut write_back_sec, 0..=3600).changed() {
                                        mount.parameters["vfsOpt"]["WriteBack"] =
                                            json!(i64::from(write_back_sec) * 1_000_000_000_i64);
                                    }
                                });
                            });
                            ui.row().gap(16).children(|ui| {
                                ui.column().gap(4).children(|ui| {
                                    ui.text(crate::i18n::tr("目录缓存（秒）")).text_sm();
                                    if ui.number_input(&mut dir_cache_sec, 1..=86400).changed() {
                                        mount.parameters["vfsOpt"]["DirCacheTime"] =
                                            json!(i64::from(dir_cache_sec) * 1_000_000_000_i64);
                                    }
                                });
                                ui.column().gap(4).children(|ui| {
                                    ui.text(crate::i18n::tr("顺序预读（MB）")).text_sm();
                                    if ui.number_input(&mut read_ahead_mb, 0..=2048).changed() {
                                        mount.parameters["vfsOpt"]["ReadAhead"] =
                                            json!(i64::from(read_ahead_mb) * 1_048_576_i64);
                                    }
                                });
                            });
                        }
                    }

                    let saving = self.pending.values().any(|p| matches!(p, Pending::Save));
                    ui.row().gap(12).children(|ui| {
                        if ui
                            .button(if old.is_none() {
                                crate::i18n::tr("保存并挂载")
                            } else {
                                crate::i18n::tr("保存并重新挂载")
                            })
                            .primary()
                            .disabled(saving)
                            .clicked()
                        {
                            let parsed = if *raw {
                                serde_json::from_str::<Value>(advanced)
                                    .map(|value| normalize_mount_parameters(&value))
                                    .map_err(|err| err.to_string())
                            } else {
                                Ok(normalize_mount_parameters(&mount.parameters))
                            };
                            match parsed {
                                Ok(params) => {
                                    mount.parameters = params;
                                    action = Some(Action::SaveAndMount(mount.clone(), old.clone()));
                                }
                                Err(err) => error = Some(err),
                            }
                        }
                        if ui
                            .button(crate::i18n::tr("仅保存"))
                            .disabled(saving)
                            .clicked()
                        {
                            let parsed = if *raw {
                                serde_json::from_str::<Value>(advanced)
                                    .map(|value| normalize_mount_parameters(&value))
                                    .map_err(|err| err.to_string())
                            } else {
                                Ok(normalize_mount_parameters(&mount.parameters))
                            };
                            match parsed {
                                Ok(params) => {
                                    mount.parameters = params;
                                    action = Some(Action::SaveMount(mount.clone(), old.clone()));
                                }
                                Err(err) => error = Some(err),
                            }
                        }
                    });
                },
                Editor::Task{task,old,interval,h,m,s,days,filters,resync,skip_temp_files,compare_mode,conflict_mode,max_delete,show_filters}=>{
                    ui.text(crate::i18n::tr("任务名称"));
                    ui.text_input(&mut task.name)
                        .placeholder(crate::i18n::tr("例如：文档双向同步"))
                        .w_fill();
                    ui.text(crate::i18n::tr("同步或传输方式"));
                    if ui
                        .select(
                            &mut task.task_type,
                            &[
                                ("bisync".into(), crate::i18n::tr("双向同步")),
                                ("sync".into(), crate::i18n::tr("单向同步")),
                                ("copy".into(), crate::i18n::tr("复制")),
                                ("move".into(), crate::i18n::tr("移动")),
                                ("delete".into(), crate::i18n::tr("删除")),
                            ],
                        )
                        .w_fill()
                        .changed()
                        && task.task_type == "bisync"
                    {
                        *skip_temp_files = true;
                        if task.source.storage_name.is_empty() {
                            task.source.storage_name = "@local".into();
                        }
                        if task.target.path.is_empty() {
                            task.target.path = "/".into();
                        }
                    }
                    let mut choices = vec![("@local".into(), crate::i18n::tr("本地文件夹").to_string())];
                    for storage in &self.snapshot.storages {
                        choices.push((
                            storage.name.clone(),
                            format!("{} ({})", storage.name, storage.kind),
                        ));
                    }
                    let is_dir_task = matches!(task.task_type.as_str(), "sync" | "bisync");
                    ui.text(if task.task_type == "bisync" {
                        crate::i18n::tr("目录一（通常选本地文件夹）")
                    } else {
                        crate::i18n::tr("来源")
                    });
                    if ui.select(&mut task.source.storage_name, &choices).w_fill().changed() {
                        task.source.path = if task.source.storage_name == "@local" {
                            String::new()
                        } else {
                            "/".into()
                        };
                    }
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text_input(&mut task.source.path)
                            .placeholder(if task.source.storage_name == "@local" {
                                crate::i18n::tr("点击右侧按钮选择本地文件夹")
                            } else if is_dir_task {
                                crate::i18n::tr("根目录填 /，或点击浏览选择目录")
                            } else {
                                crate::i18n::tr("文件路径或目录路径")
                            })
                            .w_fill();
                        if task.source.storage_name == "@local" {
                            if ui
                                .button(crate::i18n::tr("选择文件夹"))
                                .icon(IconName::Folder)
                                .clicked()
                            {
                                ui.show_file_dialog(
                                    "task-source-local",
                                    FileDialog::open_folder()
                                        .title(crate::i18n::tr("选择本地来源文件夹")),
                                );
                            }
                        } else if !task.source.storage_name.is_empty()
                            && ui
                                .button(crate::i18n::tr("浏览目录"))
                                .icon(IconName::Folder)
                                .clicked()
                        {
                            picker_open = Some((
                                false,
                                task.source.storage_name.clone(),
                                task.source.path.clone(),
                            ));
                        }
                    });

                    if task.task_type != "delete" {
                        ui.text(if task.task_type == "bisync" {
                            crate::i18n::tr("目录二（通常选 WebDAV 或云端存储）")
                        } else {
                            crate::i18n::tr("目标")
                        });
                        if ui.select(&mut task.target.storage_name, &choices).w_fill().changed() {
                            task.target.path = if task.target.storage_name == "@local" {
                                String::new()
                            } else {
                                "/".into()
                            };
                        }
                        ui.row().w_fill().gap(8).children(|ui| {
                            ui.text_input(&mut task.target.path)
                                .placeholder(if task.target.storage_name == "@local" {
                                    crate::i18n::tr("点击右侧按钮选择本地文件夹")
                                } else if is_dir_task {
                                    crate::i18n::tr("根目录填 /，或点击浏览选择目录")
                                } else {
                                    crate::i18n::tr("目标目录路径")
                                })
                                .w_fill();
                            if task.target.storage_name == "@local" {
                                if ui
                                    .button(crate::i18n::tr("选择文件夹"))
                                    .icon(IconName::Folder)
                                    .clicked()
                                {
                                    ui.show_file_dialog(
                                        "task-target-local",
                                        FileDialog::open_folder()
                                            .title(crate::i18n::tr("选择本地目标文件夹")),
                                    );
                                }
                            } else if !task.target.storage_name.is_empty()
                                && ui
                                    .button(crate::i18n::tr("浏览目录"))
                                    .icon(IconName::Folder)
                                    .clicked()
                            {
                                picker_open = Some((
                                    true,
                                    task.target.storage_name.clone(),
                                    task.target.path.clone(),
                                ));
                            }
                        });
                    }

                    if matches!(task.task_type.as_str(),"copy"|"move") {
                        ui.text(crate::i18n::tr("目标以 / 结尾时保留来源名称，否则使用填写的完整路径")).text_sm().muted();
                    }
                    if task.task_type == "bisync" {
                        ui.text(crate::i18n::tr("冲突处理方式"));
                        ui.select(
                            conflict_mode,
                            &[
                                ("keep_both".into(), crate::i18n::tr("保留双方文件（最安全，推荐）")),
                                ("newer".into(), crate::i18n::tr("保留较新修改的文件")),
                                ("path1".into(), crate::i18n::tr("以目录一为准")),
                                ("path2".into(), crate::i18n::tr("以目录二为准")),
                            ],
                        )
                        .w_fill();

                        ui.text(crate::i18n::tr("变更比对方式"));
                        ui.select(
                            compare_mode,
                            &[
                                ("auto".into(), crate::i18n::tr("自动适配（推荐，兼容通用 WebDAV）")),
                                ("size,modtime".into(), crate::i18n::tr("按大小与修改时间")),
                                ("size".into(), crate::i18n::tr("仅按文件大小")),
                                ("size,checksum".into(), crate::i18n::tr("按大小与校验和")),
                            ],
                        )
                        .w_fill();

                    }
                    if is_dir_task {
                        if task.task_type == "sync" || *compare_mode != "size" {
                            ui.text(crate::i18n::tr("存储不支持校验时，可能下载文件比对内容")).text_sm().muted();
                        } else {
                            let danger = ui.theme().danger;
                            ui.text(crate::i18n::tr("仅按大小比对会漏掉大小不变的修改")).text_color(danger);
                        }
                        ui.checkbox(
                            skip_temp_files,
                            crate::i18n::tr("自动跳过临时与系统文件（Thumbs.db / .DS_Store / *.tmp）"),
                        );
                        ui.row().gap(12).items_center().children(|ui| {
                            ui.text(crate::i18n::tr("单次最大删除保护（%）"));
                            ui.number_input(max_delete, 1..=100);
                        });
                    }
                    if task.task_type == "bisync" {
                        ui.checkbox(
                            resync,
                            crate::i18n::tr("下次运行重建基线（首次运行会自动建立，平时无需勾选）"),
                        );
                    }

                    ui.text(crate::i18n::tr("执行计划"));
                    let mut mode = task.run["mode"].as_str().unwrap_or("interval").to_string();
                    ui.select(
                        &mut mode,
                        &[
                            ("manual".into(), crate::i18n::tr("手动运行")),
                            ("interval".into(), crate::i18n::tr("间隔自动运行")),
                            ("time".into(), crate::i18n::tr("每天定时运行")),
                            ("start".into(), crate::i18n::tr("软件启动时运行")),
                            ("disposable".into(), crate::i18n::tr("只运行一次")),
                        ],
                    )
                    .w_fill();
                    task.run["mode"] = json!(mode);
                    if mode == "interval" {
                        ui.row().gap(8).children(|ui| {
                            for (secs, label) in [
                                (300u32, crate::i18n::tr("每 5 分钟")),
                                (900, crate::i18n::tr("每 15 分钟")),
                                (1800, crate::i18n::tr("每 30 分钟")),
                                (3600, crate::i18n::tr("每小时")),
                            ] {
                                let button = ui.button(label);
                                let clicked = if *interval == secs {
                                    button.primary().clicked()
                                } else {
                                    button.clicked()
                                };
                                if clicked {
                                    *interval = secs;
                                }
                            }
                        });
                        ui.row().gap(12).items_center().children(|ui| {
                            ui.text(crate::i18n::tr("自定义间隔（秒）"));
                            ui.number_input(interval, 10..=31536000);
                        });
                        task.run["interval"] = json!(u64::from(*interval) * 1000);
                    }
                    if mode == "time" {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.number_input(h, 0..=23);
                            ui.text(":");
                            ui.number_input(m, 0..=59);
                            ui.text(":");
                            ui.number_input(s, 0..=59);
                        });
                        ui.row().gap(12).items_center().children(|ui| {
                            ui.text(crate::i18n::tr("间隔天数"));
                            ui.number_input(days, 0..=365);
                        });
                        task.run["time"] = json!({"h":h,"m":m,"s":s,"intervalDays":days});
                    }

                    ui.row().gap(16).children(|ui| {
                        ui.checkbox(&mut task.enable, crate::i18n::tr("启用任务"));
                        ui.checkbox(show_filters, crate::i18n::tr("自定义筛选规则"));
                    });
                    if *show_filters {
                        ui.text(crate::i18n::tr("筛选规则（每行一条，例如 - *.log）"))
                            .muted()
                            .text_sm();
                        ui.textarea(filters).w_fill().multiline(4);
                    }
                    if matches!(task.task_type.as_str(), "delete" | "sync" | "bisync") {
                        let danger = ui.theme().danger;
                        ui.text(crate::i18n::tr("此操作可能删除或覆盖文件，请核对两端目录"))
                            .text_color(danger);
                    }
                    if ui.button(crate::i18n::tr("保存任务")).primary().disabled(self.pending.values().any(|p|matches!(p,Pending::Save))).clicked() {
                        task.parameters["filterRules"] = json!(
                            (if *show_filters { filters.as_str() } else { "" })
                                .lines()
                                .filter(|s| !s.trim().is_empty())
                                .collect::<Vec<_>>()
                        );
                        task.parameters["resync"] = json!(task.task_type == "bisync" && *resync);
                        task.parameters["skipTempFiles"] = json!(is_dir_task && *skip_temp_files);
                        if is_dir_task { task.parameters["maxDelete"] = json!(*max_delete); }
                        if task.task_type == "bisync" {
                            task.parameters["compare"] = json!(compare_mode.as_str());
                            task.parameters["conflictMode"] = json!(conflict_mode.as_str());
                        }
                        action = Some(Action::SaveTask(task.clone(), old.clone()));
                    }
                },
                Editor::NewFolder(name)=>{ui.text(crate::i18n::tr("名称"));ui.text_input(name).w_fill();if ui.button(crate::i18n::tr("创建")).primary().clicked(){if invalid_filename(name){error=Some(crate::i18n::tr("请输入不含路径分隔符的名称").into());}else{action=Some(Action::Mkdir(self.storage.clone(),format!("{}/{}",self.path.trim_end_matches('/'),name)));}}},
                Editor::Rename(file,name)=>{ui.text(crate::i18n::tr("名称"));ui.text_input(name).w_fill();if ui.button(crate::i18n::tr("保存")).primary().clicked(){if invalid_filename(name){error=Some(crate::i18n::tr("请输入不含路径分隔符的名称").into());}else{let source=self.remote(&self.storage,&format!("{}{}",file.path,if file.is_dir{"/"}else{""}));let target_path=format!("{}/{}",file.path.rsplit_once('/').map(|(p,_)|p).unwrap_or(""),name);let target=self.remote(&self.storage,&format!("{target_path}{}",if file.is_dir{"/"}else{""}));match(source,target){(Ok(source),Ok(target))=>action=Some(Action::RenameFile(source,target)),(Err(e),_)|(_,Err(e))=>error=Some(e.to_string())}}}},
                Editor::Transfer{kind,target,path,files}=>{ui.text(crate::i18n::formatted("已选择 {} 项","{} selected","已選擇 {} 項",&[files.len().to_string()]));ui.text(crate::i18n::tr("目标存储"));ui.select(target,&self.choose_storage()).w_fill();ui.text(crate::i18n::tr("目标文件夹"));ui.text_input(path).w_fill();
                    if ui.button(crate::i18n::tr("开始")).primary().clicked(){let destination=self.remote(target,&format!("{}/",path.trim_end_matches('/')));match destination{Ok(destination)=>{let mut actions=Vec::new();for file in files.iter(){match self.remote(&self.storage,&format!("{}{}",file.path,if file.is_dir{"/"}else{""})){Ok(source)=>actions.push(Action::Transfer(kind.clone(),source,destination.clone(),json!({}))),Err(e)=>{error=Some(e.to_string());break}}}if error.is_none(){action=Some(Action::Batch(actions));}},Err(e)=>error=Some(e.to_string())}}
                },
                Editor::Password(password,confirm)=>{ui.text(crate::i18n::tr("新密码（留空可取消密码）"));ui.text_input(password).password().w_fill();ui.text(crate::i18n::tr("再次输入"));ui.text_input(confirm).password().w_fill();if ui.button(crate::i18n::tr("保存密码")).primary().clicked(){if password!=confirm{error=Some(crate::i18n::tr("两次密码不一致").into());}else if !password.is_empty()&&password.chars().count()<4{error=Some(crate::i18n::tr("密码至少需要 4 个字符").into());}else{self.settings.security.startup_password=if password.is_empty(){None}else{Some(freedrive::config::password_hash(password))};action=Some(Action::Settings(self.settings.clone()));}}},
                Editor::Components(framework)=>{
                    for (name,component) in [("Rclone",&mut framework.rclone),("OpenList",&mut framework.openlist)] {ui.heading(name);ui.text(crate::i18n::tr("用户名"));ui.text_input(&mut component.user).w_fill();ui.text(crate::i18n::tr("密码"));ui.text_input(&mut component.password).password().w_fill();ui.text(crate::i18n::tr("附加启动参数"));ui.textarea(&mut component.extra_args).w_fill().multiline(3);}
                    let mut io=framework.rclone.io_timeout_sec.unwrap_or(300);let mut connection=framework.rclone.connect_timeout_sec.unwrap_or(60);
                    ui.text(crate::i18n::tr("传输空闲超时（秒）"));if ui.number_input(&mut io,0..=3600).changed(){framework.rclone.io_timeout_sec=Some(io);}
                    ui.text(crate::i18n::tr("连接超时（秒）"));if ui.number_input(&mut connection,0..=3600).changed(){framework.rclone.connect_timeout_sec=Some(connection);}
                    ui.text(crate::i18n::tr("保存后重启组件，当前传输和挂载会中断")).muted();
                    if ui.button(crate::i18n::tr("保存并重启")).primary().clicked(){action=Some(Action::Framework(framework.clone()));}
                },
                Editor::OAuth{name,response,answer}=>{
                    let option=&response["Option"];ui.text(option["Help"].as_str().unwrap_or(crate::i18n::tr("请完成存储授权")));
                    let input=ui.text_input(answer).w_fill();if option["IsPassword"]==true{input.password();}else{input.response();}
                    for example in option["Examples"].as_array().into_iter().flatten(){let value=example["Value"].as_str().unwrap_or("");if ui.button(format!("{}  {}",value,example["Help"].as_str().unwrap_or(""))).clicked(){*answer=value.into();}}
                    if ui.button(crate::i18n::tr("继续")).primary().clicked(){action=Some(Action::ConfigContinue(json!({"name":name,"parameters":{},"opt":{"nonInteractive":true,"continue":true,"state":response["State"],"result":answer}})));}
                },Editor::None=>{},
            }})});
            if self.error&&!self.message.is_empty(){let danger=ui.theme().danger;ui.text(&self.message).text_color(danger);}
            if let Editor::Storage {
                storage,
                original,
                existing,
                step,
                params,
                fields,
                preserved_secrets,
                raw,
                json: raw_json,
                ..
            } = &mut editor
            {
                let schema = find_provider_schema(&self.providers, &storage.engine, &storage.kind);
                let is_rclone_webdav = storage.engine == "rclone" && storage.kind == "webdav";
                let testing = self
                    .pending
                    .values()
                    .any(|p| matches!(p, Pending::TestStorage));
                let saving = self.pending.values().any(|p| matches!(p, Pending::Save));
                ui.row().w_fill().gap(12).children(|ui| {
                    if !*existing
                        && ui
                            .button(crate::i18n::tr("上一步"))
                            .disabled(testing || saving)
                            .clicked()
                    {
                        *step = StorageStep::SelectPreset;
                    }
                    if ui
                        .button(if testing {
                            crate::i18n::tr("正在测试连接")
                        } else {
                            crate::i18n::tr("测试连接")
                        })
                        .disabled(testing || saving)
                        .clicked()
                    {
                        let parsed = if *raw {
                            serde_json::from_str(raw_json).map_err(|e| e.to_string())
                        } else {
                            Ok(params.clone())
                        };
                        match parsed {
                            Ok(body) => {
                                if is_rclone_webdav
                                    && body["url"]
                                        .as_str()
                                        .is_none_or(|url| url.trim().is_empty())
                                {
                                    error = Some(crate::i18n::tr("请填写服务器地址 (URL)").into());
                                } else {
                                    self.storage_test_status = None;
                                    test_action = Some(Action::TestStorage(
                                        storage.clone(),
                                        body,
                                        *existing,
                                    ));
                                }
                            }
                            Err(e) => {
                                error = Some(crate::i18n::formatted(
                                    "参数不是有效 JSON：{}",
                                    "Invalid JSON parameters: {}",
                                    "參數不是有效 JSON：{}",
                                    std::slice::from_ref(&e),
                                ))
                            }
                        }
                    }
                    if ui
                        .button(crate::i18n::tr("保存存储"))
                        .primary()
                        .disabled(saving || testing)
                        .clicked()
                    {
                        let parsed = if *raw {
                            serde_json::from_str(raw_json).map_err(|e| e.to_string())
                        } else {
                            Ok(params.clone())
                        };
                        match parsed {
                            Ok(mut body) => {
                                if !body.is_object() {
                                    error =
                                        Some(crate::i18n::tr("存储参数必须是 JSON 对象").into());
                                    return;
                                }
                                if is_rclone_webdav
                                    && !*raw
                                    && body["url"]
                                        .as_str()
                                        .is_none_or(|url| url.trim().is_empty())
                                {
                                    error = Some(crate::i18n::tr("请填写服务器地址 (URL)").into());
                                    return;
                                }
                                let selected_provider = fields_provider(&body).to_string();
                                let missing: Vec<_> =
                                    field_list(&storage.engine, &storage.kind, &schema)
                                        .into_iter()
                                        .filter(|f| {
                                            f.required
                                                && matches_provider_filter(
                                                    &f.provider,
                                                    &selected_provider,
                                                )
                                        })
                                        .filter(|f| {
                                            if *existing
                                                && storage.engine == "rclone"
                                                && f.secret
                                                && preserved_secrets.contains(&f.name)
                                            {
                                                return false;
                                            }
                                            fields
                                                .get(&f.name)
                                                .is_none_or(|v| v.trim().is_empty())
                                        })
                                        .map(|f| {
                                            f.name.trim_start_matches("addition.").to_string()
                                        })
                                        .collect();
                                if !*raw && !missing.is_empty() {
                                    error = Some(crate::i18n::formatted(
                                        "请填写：{}",
                                        "Required: {}",
                                        "請填寫：{}",
                                        &[missing.join(", ")],
                                    ));
                                    return;
                                }
                                if storage.engine == "openlist" {
                                    if body.get("webdav_policy").is_none() {
                                        body["webdav_policy"] = json!("native_proxy");
                                    }
                                    if body.get("cache_expiration").is_none() {
                                        body["cache_expiration"] = json!(0);
                                    }
                                }
                                if *existing && storage.name != *original {
                                    action = Some(Action::RenameStorage(
                                        original.clone(),
                                        storage.clone(),
                                        body,
                                    ));
                                } else {
                                    action = Some(Action::SaveStorage(
                                        storage.clone(),
                                        body,
                                        *existing,
                                    ));
                                }
                            }
                            Err(e) => {
                                error = Some(crate::i18n::formatted(
                                    "参数不是有效 JSON：{}",
                                    "Invalid JSON parameters: {}",
                                    "參數不是有效 JSON：{}",
                                    std::slice::from_ref(&e),
                                ))
                            }
                        }
                    }
                    ui.spacer();
                    if ui.button(crate::i18n::tr("取消")).clicked() {
                        cancel = true;
                    }
                });
            } else if ui.button(crate::i18n::tr("取消")).clicked() {
                cancel = true;
            }
        });
        self.editor = editor;
        if let Some((is_target, storage, path)) = picker_open {
            self.open_folder_picker(is_target, storage, path);
        }
        if let Some(next_path) = picker_navigate {
            self.load_picker_folder(next_path);
        }
        if let Some((storage, created, next_dir)) = picker_mkdir {
            self.send(
                Action::Mkdir(storage, created),
                Pending::PickerMkdir(next_dir),
            );
        }
        if let Some((is_target, chosen_path)) = picker_confirm {
            if let Editor::Task { task, .. } = &mut self.editor {
                if is_target {
                    task.target.path = chosen_path;
                } else {
                    task.source.path = chosen_path;
                }
            }
            self.folder_picker = None;
        }
        if picker_close {
            self.folder_picker = None;
        }
        if let Some(engine) = next_engine {
            self.send(
                Action::Providers(engine.clone()),
                Pending::Providers(engine),
            );
        }
        if retry_providers {
            self.provider_errors.clear();
            self.ensure_providers_loaded();
        }
        if let Some(error) = error {
            self.fail(error);
        }
        if let Some(test_action) = test_action {
            self.send(test_action, Pending::TestStorage);
        }
        if let Some(action) = action {
            self.send(action, Pending::Save);
        }
        if cancel {
            self.folder_picker = None;
            self.storage_test_status = None;
            ui.close_dialog("editor");
        }
    }
}

fn classify_mount_path(path: &str) -> (MountPathMode, String, String) {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.starts_with("~/Desktop/") {
        return (MountPathMode::Desktop, String::new(), String::new());
    }
    if trimmed == "*" {
        return (MountPathMode::AutoDrive, String::new(), String::new());
    }
    if cfg!(windows) {
        let normalized = trimmed.trim_end_matches(['\\', '/']);
        if normalized.len() == 2 && normalized.ends_with(':') {
            return (
                MountPathMode::DriveLetter,
                normalized.to_ascii_uppercase(),
                String::new(),
            );
        }
        if let Some(desktop) = platform::desktop_dir() {
            let desktop_norm = desktop.to_string_lossy().replace('\\', "/");
            let path_norm = trimmed.replace('\\', "/");
            if path_norm.to_ascii_lowercase().starts_with(&format!(
                "{}/",
                desktop_norm.trim_end_matches('/').to_ascii_lowercase()
            )) {
                return (MountPathMode::Desktop, String::new(), String::new());
            }
        }
    }
    (MountPathMode::Custom, String::new(), trimmed.into())
}

pub fn cache_preset_label(preset: CachePreset) -> &'static str {
    match preset {
        CachePreset::Balanced => crate::i18n::tr("均衡推荐"),
        CachePreset::Performance => crate::i18n::tr("性能优先"),
        CachePreset::LowDisk => crate::i18n::tr("省空间"),
        CachePreset::Compatibility => crate::i18n::tr("兼容模式"),
    }
}

fn cache_preset_description(preset: CachePreset) -> &'static str {
    match preset {
        CachePreset::Balanced => {
            crate::i18n::tr("读写缓存 10GB · 回写 5 秒 · 适合日常办公与文档浏览")
        }
        CachePreset::Performance => {
            crate::i18n::tr("完整缓存 20GB · 预读 128MB · 适合大文件与影音播放，占用更多本地空间")
        }
        CachePreset::LowDisk => {
            crate::i18n::tr("最小缓存 1GB · 仅缓存必要写入 · 适合系统盘空间紧张时")
        }
        CachePreset::Compatibility => {
            crate::i18n::tr("关闭本地缓存 · 不占磁盘空间 · 部分软件直接编辑文件可能受限")
        }
    }
}

fn invalid_filename(name: &str) -> bool {
    name.trim().is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0'])
}
fn fields_provider(params: &Value) -> &str {
    params["provider"].as_str().unwrap_or("")
}
