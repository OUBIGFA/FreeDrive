//! Click the production CPUI components through their measured layout rectangles.
use crate::{
    forms::Editor,
    ui::{DriveApp, Page},
};
use cpui::{Context, Offscreen, Theme};
use freedrive::{
    config::{Config, Mount, Paths, Task},
    service::{FileEntry, Storage},
};
use serde_json::json;

#[test]
fn native_pages_and_editors_render_in_each_language_and_theme() {
    crate::icons::install();
    let dir = tempfile::tempdir().unwrap();
    let mut app = DriveApp::new(
        None,
        Paths::at(dir.path().into()).unwrap(),
        Config::default(),
    );
    app.snapshot.storages.push(Storage {
        name: "界面测试存储".into(),
        engine: "rclone".into(),
        kind: "local".into(),
        id: None,
        status: String::new(),
    });
    app.storage = "界面测试存储".into();
    app.files = vec![
        FileEntry {
            path: "中文目录".into(),
            name: "中文目录".into(),
            size: -1,
            is_dir: true,
            mod_time: "2026-12-07T10:00:00".into(),
        },
        FileEntry {
            path: "readme.txt".into(),
            name: "readme.txt".into(),
            size: 1024,
            is_dir: false,
            mod_time: "2026-12-07T10:00:00".into(),
        },
    ];
    app.config.mount.lists.push(Mount {
        storage_name: app.storage.clone(),
        mount_path: "T:".into(),
        ..Default::default()
    });
    app.config.task.push(Task {
        name: "界面测试任务".into(),
        ..Default::default()
    });
    for language in ["zh-CN", "zh-TW", "en"] {
        for mode in ["light", "dark"] {
            app.settings.language = language.into();
            app.settings.theme_mode = mode.into();
            let mut context = Context::new(Theme {
                motion: 0.0,
                ..Theme::light()
            });
            let mut renderer = Offscreen::new(960.0, 640.0, 1.0).unwrap();
            for page in [
                Page::Storage,
                Page::Files,
                Page::Mounts,
                Page::Transfers,
                Page::Tasks,
                Page::Settings,
                Page::About,
            ] {
                app.page = page;
                context.frame(&mut renderer, &mut app);
                context.frame(&mut renderer, &mut app);
                assert!(!renderer.snapshot().pixels.is_empty());
            }
            for editor in [
                Editor::mount(Mount::default(), None),
                Editor::task(Task::default(), None),
                Editor::bisync_task(Some(app.storage.clone())),
                Editor::storage_picker(),
                Editor::webdav(),
                Editor::storage(app.snapshot.storages[0].clone(), json!({}), true),
            ] {
                app.editor = editor;
                app.open_editor = true;
                context.frame(&mut renderer, &mut app);
                context.frame(&mut renderer, &mut app);
                app.close_editor = true;
                context.frame(&mut renderer, &mut app);
            }
        }
    }
}

#[test]
fn measured_navigation_and_add_button_open_real_forms() {
    crate::icons::install();
    let dir = tempfile::tempdir().unwrap();
    let mut app = DriveApp::new(
        None,
        Paths::at(dir.path().into()).unwrap(),
        Config::default(),
    );
    let mut context = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut renderer = Offscreen::new(1120.0, 760.0, 1.0).unwrap();
    context.frame(&mut renderer, &mut app);
    context.frame(&mut renderer, &mut app);
    for (name, expected) in [
        ("任务", Page::Tasks),
        ("挂载", Page::Mounts),
        ("存储", Page::Storage),
    ] {
        click(&mut context, &mut renderer, &mut app, name);
        assert_eq!(app.page, expected);
    }
    click(&mut context, &mut renderer, &mut app, "添加存储");
    assert!(matches!(
        app.editor,
        Editor::Storage {
            existing: false,
            ..
        }
    ));
}

fn click(context: &mut Context, renderer: &mut Offscreen, app: &mut DriveApp, name: &str) {
    let rect = app.ui_rects[name];
    click_point(
        context,
        renderer,
        app,
        rect.x + rect.w / 2.0,
        rect.y + rect.h / 2.0,
    );
}

fn click_point(
    context: &mut Context,
    renderer: &mut Offscreen,
    app: &mut DriveApp,
    x: f32,
    y: f32,
) {
    context.input.pointer = Some((x, y));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(renderer, app);
    context.input.pressed = false;
    context.input.down = false;
    context.input.released = true;
    context.frame(renderer, app);
    context.input.released = false;
    context.frame(renderer, app);
}

fn settle_frames<A: cpui::App>(context: &mut Context, renderer: &mut Offscreen, app: &mut A) {
    for _ in 0..45 {
        let out = context.frame(renderer, app);
        if !out.repaint {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
}

#[test]
fn failed_webdav_task_edits_the_matching_storage_and_submits_the_new_password() {
    use cpui::accesskit::Role;
    use freedrive::worker::{Action, Event};
    let dir = tempfile::tempdir().unwrap();
    crate::icons::install();
    let mut app = DriveApp::new(
        None,
        Paths::at(dir.path().into()).unwrap(),
        Config::default(),
    );
    let (send, requests) = std::sync::mpsc::channel();
    let (reply, events) = std::sync::mpsc::channel();
    app.sender = Some(send);
    app.events = Some(events);
    app.page = Page::Tasks;
    app.settings.language = "zh-CN".into();
    app.snapshot.storages.push(Storage {
        name: "WebDAV".into(),
        engine: "rclone".into(),
        kind: "webdav".into(),
        id: None,
        status: String::new(),
    });
    let mut task = Task {
        name: "文档同步".into(),
        task_type: "bisync".into(),
        run_info: json!({"error":true, "rawError":"unchunked simple update failed: 401 Unauthorized", "needsResync":true}),
        ..Default::default()
    };
    task.source.storage_name = "@local".into();
    task.target.storage_name = "WebDAV".into();
    task.target.path = "/docs".into();
    app.config.task.push(task);
    app.providers.insert(
        "rclone".into(),
        json!([{"Name":"webdav","Prefix":"webdav","Options":[{"Name":"pass","IsPassword":true}]}]),
    );
    let mut context = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut renderer = Offscreen::new(960.0, 640.0, 1.0).unwrap();
    let bounds = |context: &mut Context, role, label: &str| {
        context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == role && (label.is_empty() || node.label() == Some(label))
            })
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    for (language, theme, delete) in [
        ("en", "dark", "Delete"),
        ("zh-TW", "light", "刪除"),
        ("zh-CN", "light", "删除"),
    ] {
        app.settings.language = language.into();
        app.settings.theme_mode = theme.into();
        settle_frames(&mut context, &mut renderer, &mut app);
        assert!(bounds(&mut context, Role::Button, delete).x1 <= 932.0);
    }
    let edit = bounds(&mut context, Role::Button, "改密码");
    let verify = bounds(&mut context, Role::Button, "验证写入");
    let rebuild = bounds(&mut context, Role::Button, "重建基线");
    assert!(edit.x1 <= verify.x0 && verify.x1 <= rebuild.x0);
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        verify.x0 as f32 + 8.0,
        verify.y0 as f32 + 8.0,
    );
    assert!(
        matches!(&app.confirm, Some((message, Action::TestWebdavWrite(name))) if name == "文档同步" && message.contains("WebDAV:/docs"))
    );
    assert!(requests.try_recv().is_err());
    let cancel = bounds(&mut context, Role::Button, "取消");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        cancel.x0 as f32 + 8.0,
        cancel.y0 as f32 + 8.0,
    );
    settle_frames(&mut context, &mut renderer, &mut app);
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        edit.x0 as f32 + 8.0,
        edit.y0 as f32 + 8.0,
    );
    let request = requests.try_recv().unwrap();
    assert!(matches!(request.action, Action::StorageParams(storage) if storage.name == "WebDAV"));
    reply
        .send(Event::Result(
            request.id,
            Ok(json!({"user":"demo","pass":"stored-placeholder","url":"https://example.com/dav/"})),
        ))
        .unwrap();
    settle_frames(&mut context, &mut renderer, &mut app);
    assert!(matches!(&app.editor, Editor::Storage { params, .. } if params.get("pass").is_none()));
    context.input.text = "new test value".into();
    context.frame(&mut renderer, &mut app);
    context.input.text.clear();
    let save = bounds(&mut context, Role::Button, "保存存储");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        save.x0 as f32 + 8.0,
        save.y0 as f32 + 8.0,
    );
    assert!(
        matches!(requests.try_recv().unwrap().action, Action::SaveStorage(storage, params, true)
        if storage.name == "WebDAV" && params["pass"] == "new test value")
    );
}

#[test]
fn storage_preset_picker_and_sheet_select_dropdowns_work() {
    crate::icons::install();
    let dir = tempfile::tempdir().unwrap();
    let mut app = DriveApp::new(
        None,
        Paths::at(dir.path().into()).unwrap(),
        Config::default(),
    );
    app.providers.insert(
        "rclone".into(),
        json!([
            {"Prefix": "local", "Name": "local", "Description": "Local Disk", "Options": []},
            {"Prefix": "webdav", "Name": "webdav", "Description": "WebDAV", "Options": []},
            {"Prefix": "s3", "Name": "s3", "Description": "Amazon S3", "Options": []},
            {"Prefix": "onedrive", "Name": "onedrive", "Description": "Microsoft OneDrive", "Options": []}
        ]),
    );
    app.providers.insert(
        "openlist".into(),
        json!({
            "Onedrive": {
                "config": {"name": "Onedrive"},
                "common": [
                    {"name": "mount_path", "type": "string", "required": true, "default": ""},
                    {"name": "webdav_policy", "type": "select", "required": true, "default": "302_redirect"}
                ],
                "additional": [
                    {"name": "root_folder_path", "type": "string", "required": true, "default": "/"},
                    {"name": "region", "type": "select", "required": true, "default": "global", "options": "global,cn,us,de"},
                    {"name": "refresh_token", "type": "string", "required": true, "default": ""}
                ]
            },
            "AliyundriveOpen": {"config": {"name": "AliyundriveOpen"}, "common": [], "additional": []},
            "BaiduNetdisk": {"config": {"name": "BaiduNetdisk"}, "common": [], "additional": []}
        }),
    );
    let mut context = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut renderer = Offscreen::new(1120.0, 760.0, 1.0).unwrap();
    context.frame(&mut renderer, &mut app);
    context.frame(&mut renderer, &mut app);
    click(&mut context, &mut renderer, &mut app, "添加存储");
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(12));
        context.frame(&mut renderer, &mut app);
    }
    let tree = context.accessibility();
    let button_labels: Vec<String> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == cpui::accesskit::Role::Button)
        .filter_map(|(_, n)| n.label().map(String::from))
        .collect();
    for expected in [
        "OneDrive",
        "阿里云盘 Open",
        "百度网盘",
        "WebDAV",
        "S3 对象存储",
    ] {
        assert!(
            button_labels.iter().any(|label| label == expected),
            "missing preset button {expected}; got {button_labels:?}"
        );
    }

    let onedrive_bounds = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("OneDrive"))
        .and_then(|(_, n)| n.bounds())
        .expect("OneDrive preset button");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((onedrive_bounds.x0 + onedrive_bounds.x1) / 2.0) as f32,
        ((onedrive_bounds.y0 + onedrive_bounds.y1) / 2.0) as f32,
    );
    let next_bounds = context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("下一步"))
        .and_then(|(_, n)| n.bounds())
        .expect("Next button");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((next_bounds.x0 + next_bounds.x1) / 2.0) as f32,
        ((next_bounds.y0 + next_bounds.y1) / 2.0) as f32,
    );

    // Verify Step 2 shows OneDrive fields and the "服务" dropdown opens and switches engine.
    let step2_tree = context.accessibility();
    let region_combo = step2_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::ComboBox && n.label() == Some("region"))
        .and_then(|(_, n)| n.bounds())
        .expect("OneDrive region select bounds");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((region_combo.x0 + region_combo.x1) / 2.0) as f32,
        ((region_combo.y0 + region_combo.y1) / 2.0) as f32,
    );
    let cn_option = context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::ListBoxOption && n.label() == Some("cn"))
        .and_then(|(_, n)| n.bounds())
        .expect("OneDrive region dropdown should open and list cn");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((cn_option.x0 + cn_option.x1) / 2.0) as f32,
        ((cn_option.y0 + cn_option.y1) / 2.0) as f32,
    );
    assert!(matches!(
        &app.editor,
        Editor::Storage { fields, .. } if fields.get("addition.region").map(String::as_str) == Some("cn")
    ));

    let engine_combo = step2_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::ComboBox && n.label() == Some("服务"))
        .and_then(|(_, n)| n.bounds())
        .expect("服务 select bounds");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((engine_combo.x0 + engine_combo.x1) / 2.0) as f32,
        ((engine_combo.y0 + engine_combo.y1) / 2.0) as f32,
    );
    let open_tree = context.accessibility();
    let rclone_option = open_tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == cpui::accesskit::Role::ListBoxOption && n.label() == Some("Rclone")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("Rclone option should open when clicking 服务 select");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((rclone_option.x0 + rclone_option.x1) / 2.0) as f32,
        ((rclone_option.y0 + rclone_option.y1) / 2.0) as f32,
    );
    assert!(matches!(
        &app.editor,
        Editor::Storage { storage, .. } if storage.engine == "rclone"
    ));
}

#[test]
fn scroll_areas_reserve_scrollbar_gutter_across_axes_and_tables() {
    use cpui::{App, TableColumn, Ui};

    const EXPECTED_GUTTER: f32 = 14.0;

    struct ScrollHarness {
        v_count: usize,
        h_count: usize,
        both_wide: bool,
        table_rows: usize,
        sort: Option<cpui::Sort>,
        select_val: String,
        combo_val: String,
        options: Vec<(String, String)>,
        v_item_rect: cpui::Rect,
        h_item_rect: cpui::Rect,
        both_item_rect: cpui::Rect,
        table_rect: cpui::Rect,
        table_first_row_action_rect: cpui::Rect,
        combo_rect: cpui::Rect,
    }

    impl App for ScrollHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().p(12).gap(12).children(|ui| {
                ui.scroll().w(260).h(120).children(|ui| {
                    ui.column().w_fill().gap(4).children(|ui| {
                        for index in 0..self.v_count {
                            let resp = ui.button(format!("VItem-{index}")).w_fill().response();
                            if index == 0 {
                                self.v_item_rect = resp.rect();
                            }
                        }
                    });
                });

                ui.scroll().flex_row().w(260).h(64).gap(6).children(|ui| {
                    for index in 0..self.h_count {
                        ui.column().w(90).h_fill().children(|ui| {
                            ui.spacer();
                            let resp = ui.button(format!("H-{index}")).w_fill().response();
                            if index == 0 {
                                self.h_item_rect = resp.rect();
                            }
                        });
                    }
                });

                ui.scroll().both_axes().w(220).h(96).children(|ui| {
                    let width = if self.both_wide { 360 } else { 120 };
                    let rows = if self.both_wide { 8 } else { 1 };
                    for index in 0..rows {
                        let resp = ui.button(format!("Both-{index}")).w(width).response();
                        if index == 0 {
                            self.both_item_rect = resp.rect();
                        }
                    }
                });

                let columns = [
                    TableColumn::new("Name").sortable(),
                    TableColumn::new("Action").w(100).sortable(),
                ];
                ui.column().w(360).children(|ui| {
                    let table = ui
                        .table(&columns, self.table_rows)
                        .h(140)
                        .row_height(32)
                        .sort(&mut self.sort)
                        .show(|row, index| {
                            row.text(format!("Row-{index}"));
                            row.cell(|ui| {
                                let resp = ui.button(format!("Act-{index}")).w_fill().response();
                                if index == 0 {
                                    self.table_first_row_action_rect = resp.rect();
                                }
                            });
                        });
                    self.table_rect = table.response().rect();
                });

                ui.row().gap(12).children(|ui| {
                    ui.select(&mut self.select_val, &self.options)
                        .aria_label("LongSelect")
                        .w(200);
                    self.combo_rect = ui
                        .combobox(&mut self.combo_val, &self.options)
                        .aria_label("LongCombo")
                        .w(200)
                        .response()
                        .rect();
                });
            });
        }
    }

    crate::icons::install();
    let options: Vec<(String, String)> = (0..30)
        .map(|index| (format!("opt-{index}"), format!("Option {index:02}")))
        .collect();
    let mut app = ScrollHarness {
        v_count: 10,
        h_count: 6,
        both_wide: true,
        table_rows: 20,
        sort: None,
        select_val: "opt-0".into(),
        combo_val: "opt-0".into(),
        options,
        v_item_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
        h_item_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
        both_item_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
        table_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
        table_first_row_action_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
        combo_rect: cpui::Rect::new(0.0, 0.0, 0.0, 0.0),
    };
    let mut context = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut renderer = Offscreen::new(900.0, 620.0, 1.0).unwrap();

    // Outer column has p(12), gap(12):
    // v_scroll: x=12, y=12, w=260, h=120 -> right=272
    // h_scroll: x=12, y=144, w=260, h=64 -> bottom=208
    // both_scroll: x=12, y=220, w=220, h=96 -> right=232
    let v_scroll_right = 12.0 + 260.0;
    let h_scroll_bottom = 12.0 + 120.0 + 12.0 + 64.0;
    let both_scroll_x = 12.0;
    let both_scroll_y = 12.0 + 120.0 + 12.0 + 64.0 + 12.0;
    let both_scroll_right = both_scroll_x + 220.0;

    // One frame settles overflow + gutter via same-frame relayout.
    context.frame(&mut renderer, &mut app);
    context.frame(&mut renderer, &mut app);

    // 1. Vertical scroll reserves right gutter while overflowing.
    let v_right_gap = v_scroll_right - app.v_item_rect.right();
    assert!(
        (v_right_gap - EXPECTED_GUTTER).abs() <= 0.5,
        "vertical scroll should reserve {EXPECTED_GUTTER}px right gutter, got {v_right_gap}"
    );

    // 2. Horizontal scroll reserves bottom gutter while overflowing.
    let h_bottom_gap = h_scroll_bottom - app.h_item_rect.bottom();
    assert!(
        (h_bottom_gap - EXPECTED_GUTTER).abs() <= 0.5,
        "horizontal scroll should reserve {EXPECTED_GUTTER}px bottom gutter, got {h_bottom_gap}"
    );

    // 3. Two-axis scroll reserves both right and bottom gutters when scrolled to the far edges.
    context.input.pointer = Some((both_scroll_x + 20.0, both_scroll_y + 20.0));
    context.input.scroll_x = 1000.0;
    context.frame(&mut renderer, &mut app);
    context.input.scroll_x = 0.0;
    context.frame(&mut renderer, &mut app);
    let both_right_gap = both_scroll_right - app.both_item_rect.right();
    assert!(
        both_right_gap >= EXPECTED_GUTTER - 1.0,
        "both-axes scroll scrolled to far right should stay clear of vertical bar, gap={both_right_gap}"
    );

    // 4. Table reserves scrollbar gutter on body and keeps header columns aligned with rows.
    let tree = context.accessibility();
    let action_header = tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == cpui::accesskit::Role::ColumnHeader && n.label() == Some("Action")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("Action table column header");
    let header_row_diff = (action_header.x1 as f32 - app.table_first_row_action_rect.right()).abs();
    assert!(
        header_row_diff <= 0.5,
        "table header and body action column must stay aligned, diff={header_row_diff}"
    );
    // Table frame has 1px border + 1px padding, row has 12px horizontal padding, virtual_list has 14px gutter.
    let table_action_right_gap =
        app.table_rect.right() - 1.0 - app.table_first_row_action_rect.right();
    assert!(
        table_action_right_gap >= EXPECTED_GUTTER + 11.0,
        "table row action column must stay clear of scrollbar, gap={table_action_right_gap}"
    );

    // 5. Shrinking content so it no longer overflows releases the gutter on the same frame.
    app.v_count = 1;
    app.h_count = 1;
    app.table_rows = 1;
    context.frame(&mut renderer, &mut app);
    let fit_tree = context.accessibility();
    let v_fit_bounds = fit_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("VItem-0"))
        .and_then(|(_, n)| n.bounds())
        .expect("VItem-0 bounds after shrink");
    let v_fit_gap = v_scroll_right - v_fit_bounds.x1 as f32;
    assert!(
        v_fit_gap.abs() <= 0.5,
        "non-overflowing vertical scroll should not reserve extra gutter, got {v_fit_gap}"
    );
    let h_fit_bounds = fit_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("H-0"))
        .and_then(|(_, n)| n.bounds())
        .expect("H-0 bounds after shrink");
    let h_fit_gap = h_scroll_bottom - h_fit_bounds.y1 as f32;
    assert!(
        h_fit_gap.abs() <= 0.5,
        "non-overflowing horizontal scroll should not reserve extra gutter, got {h_fit_gap}"
    );

    // 6. Overflowing combobox dropdown reserves right gutter for all options.
    let combo_rect = app.combo_rect;
    assert!(combo_rect.w > 0.0, "LongCombo rect should be measured");
    context.input.pointer = Some((
        combo_rect.x + combo_rect.w / 2.0,
        combo_rect.y + combo_rect.h / 2.0,
    ));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut renderer, &mut app);
    context.input.pressed = false;
    context.input.down = false;
    context.input.released = true;
    context.frame(&mut renderer, &mut app);
    context.input.released = false;
    context.frame(&mut renderer, &mut app);
    let combo_tree = context.accessibility();
    let combo_options: Vec<_> = combo_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == cpui::accesskit::Role::ListBoxOption)
        .filter_map(|(_, n)| n.bounds())
        .collect();
    assert!(
        !combo_options.is_empty(),
        "LongCombo should open overflowing listbox options"
    );
    for bounds in &combo_options {
        // Dropdown panel has width == anchor width; scroll_area fills panel width and reserves 14px right gutter.
        let clearance = combo_rect.right() - bounds.x1 as f32;
        assert!(
            clearance >= EXPECTED_GUTTER - 0.5,
            "combobox dropdown option must stay clear of scrollbar, clearance={clearance}"
        );
    }

    // 7. Overflowing select dropdown also reserves right gutter for all options.
    let select_bounds = context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == cpui::accesskit::Role::ComboBox && n.label() == Some("LongSelect")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("LongSelect bounds");
    context.input.pointer = Some((
        ((select_bounds.x0 + select_bounds.x1) / 2.0) as f32,
        ((select_bounds.y0 + select_bounds.y1) / 2.0) as f32,
    ));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut renderer, &mut app);
    context.input.pressed = false;
    context.input.down = false;
    context.input.released = true;
    context.frame(&mut renderer, &mut app);
    context.input.released = false;
    context.frame(&mut renderer, &mut app);
    let select_tree = context.accessibility();
    let select_options: Vec<_> = select_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == cpui::accesskit::Role::ListBoxOption)
        .filter_map(|(_, n)| n.bounds())
        .collect();
    assert!(
        !select_options.is_empty(),
        "LongSelect should open overflowing listbox options"
    );
    for bounds in &select_options {
        let clearance = select_bounds.x1 as f32 - bounds.x1 as f32;
        assert!(
            clearance >= EXPECTED_GUTTER - 0.5,
            "select dropdown option must stay clear of scrollbar, clearance={clearance}"
        );
    }
}

#[test]
fn freedrive_editors_tables_and_settings_never_overlap_scrollbars() {
    crate::icons::install();
    let dir = tempfile::tempdir().unwrap();
    let mut app = DriveApp::new(
        None,
        Paths::at(dir.path().into()).unwrap(),
        Config::default(),
    );
    // Populate enough providers to make both the preset picker and OneDrive config form scroll.
    let mut openlist_drivers = serde_json::Map::new();
    openlist_drivers.insert(
        "Onedrive".into(),
        json!({
            "config": {"name": "Onedrive"},
            "common": [
                {"name": "mount_path", "type": "string", "required": true, "default": ""},
                {"name": "webdav_policy", "type": "select", "required": true, "default": "302_redirect"}
            ],
            "additional": [
                {"name": "root_folder_path", "type": "string", "required": true, "default": "/"},
                {"name": "region", "type": "select", "required": true, "default": "global", "options": "global,cn,us,de"},
                {"name": "is_sharepoint", "type": "bool", "required": false, "default": "false"},
                {"name": "use_online_api", "type": "bool", "required": false, "default": "true"},
                {"name": "api_url_address", "type": "string", "required": false, "default": "https://api.oplist.org/onedrive/renewapi"},
                {"name": "client_id", "type": "string", "required": false, "default": ""},
                {"name": "client_secret", "type": "string", "required": false, "default": ""},
                {"name": "redirect_uri", "type": "string", "required": true, "default": ""},
                {"name": "refresh_token", "type": "string", "required": true, "default": ""},
                {"name": "site_id", "type": "string", "required": false, "default": ""},
                {"name": "chunk_size", "type": "number", "required": false, "default": "5"}
            ]
        }),
    );
    for index in 0..36 {
        openlist_drivers.insert(
            format!("CloudProvider{index:02}"),
            json!({
                "config": {"name": format!("CloudProvider{index:02}")},
                "common": [],
                "additional": []
            }),
        );
    }
    app.providers.insert(
        "openlist".into(),
        serde_json::Value::Object(openlist_drivers),
    );
    app.providers.insert(
        "rclone".into(),
        json!([
            {"Prefix": "local", "Name": "local", "Description": "Local Disk", "Options": []},
            {"Prefix": "webdav", "Name": "webdav", "Description": "WebDAV", "Options": []},
            {"Prefix": "s3", "Name": "s3", "Description": "Amazon S3", "Options": []}
        ]),
    );

    // Populate enough rows to overflow production tables.
    for index in 0..24 {
        let name = format!("测试存储-{index:02}");
        app.snapshot.storages.push(Storage {
            name: name.clone(),
            engine: "rclone".into(),
            kind: "local".into(),
            id: None,
            status: String::new(),
        });
        app.config.mount.lists.push(Mount {
            storage_name: name.clone(),
            mount_path: format!("{}:", (b'D' + (index % 20) as u8) as char),
            ..Default::default()
        });
        app.config.task.push(Task {
            name: format!("同步任务-{index:02}"),
            ..Default::default()
        });
        app.files.push(FileEntry {
            path: format!("file-{index:02}.bin"),
            name: format!("file-{index:02}.bin"),
            size: 1024 * (index as i64 + 1),
            is_dir: false,
            mod_time: "2026-12-08T15:00:00".into(),
        });
    }
    app.storage = "测试存储-00".into();

    let mut context = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut renderer = Offscreen::new(1120.0, 760.0, 1.0).unwrap();

    // 1. Add Storage Step 1 (preset picker): rightmost preset buttons stay clear of scrollbar.
    app.editor = Editor::storage_picker();
    app.open_editor = true;
    settle_frames(&mut context, &mut renderer, &mut app);
    let step1_tree = context.accessibility();
    let dialog = step1_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Dialog)
        .and_then(|(_, n)| n.bounds())
        .expect("Add storage sheet bounds");
    // Sheet has 20px padding (t.spacing * 2.5); inner preset scroll box spans dialog.x1 - 20.0.
    let sheet_content_right = dialog.x1 as f32 - 20.0;
    // Scrollbar sits at [sheet_content_right - 8.0, sheet_content_right - 2.0].
    let step1_bar_left = sheet_content_right - 8.0;
    let preset_buttons: Vec<_> = step1_tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.role() == cpui::accesskit::Role::Button
                && n.label()
                    .is_some_and(|label| label.starts_with("CloudProvider"))
        })
        .filter_map(|(_, n)| n.bounds())
        .collect();
    assert!(
        !preset_buttons.is_empty(),
        "preset picker should list providers"
    );
    for bounds in &preset_buttons {
        assert!(
            bounds.x1 as f32 <= step1_bar_left - 5.0,
            "preset button x1={} must stay well left of scrollbar left={step1_bar_left}",
            bounds.x1
        );
    }

    // 2. Add Storage Step 2 (OneDrive OpenList config form — exact user screenshot case).
    let onedrive_bounds = step1_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("OneDrive"))
        .and_then(|(_, n)| n.bounds())
        .expect("OneDrive preset button");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((onedrive_bounds.x0 + onedrive_bounds.x1) / 2.0) as f32,
        ((onedrive_bounds.y0 + onedrive_bounds.y1) / 2.0) as f32,
    );
    let next_bounds = context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("下一步"))
        .and_then(|(_, n)| n.bounds())
        .expect("Next button");
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((next_bounds.x0 + next_bounds.x1) / 2.0) as f32,
        ((next_bounds.y0 + next_bounds.y1) / 2.0) as f32,
    );
    // Hover over the form scroll area so the scrollbar is active.
    context.input.pointer = Some((sheet_content_right - 40.0, 260.0));
    settle_frames(&mut context, &mut renderer, &mut app);
    let step2_tree = context.accessibility();
    let change_btn = step2_tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == cpui::accesskit::Role::Button && n.label() == Some("更换存储类型")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("更换存储类型 button");
    let region_select = step2_tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::ComboBox && n.label() == Some("region"))
        .and_then(|(_, n)| n.bounds())
        .expect("region select");
    let kind_combo = step2_tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == cpui::accesskit::Role::ComboBox && n.value() == Some("OneDrive (Onedrive)")
        })
        .and_then(|(_, n)| n.bounds())
        .expect("存储类型 combobox");
    for (name, bounds) in [
        ("更换存储类型", change_btn),
        ("region", region_select),
        ("存储类型", kind_combo),
    ] {
        assert!(
            bounds.x1 as f32 <= step1_bar_left - 5.0,
            "{name} x1={} must stay well left of scrollbar left={step1_bar_left}",
            bounds.x1
        );
    }

    // Open the 存储类型 combobox dropdown (37+ providers -> scrolls) and verify option clearance.
    click_point(
        &mut context,
        &mut renderer,
        &mut app,
        ((kind_combo.x0 + kind_combo.x1) / 2.0) as f32,
        ((kind_combo.y0 + kind_combo.y1) / 2.0) as f32,
    );
    settle_frames(&mut context, &mut renderer, &mut app);
    let combo_dropdown_tree = context.accessibility();
    let combo_options: Vec<_> = combo_dropdown_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == cpui::accesskit::Role::ListBoxOption)
        .filter_map(|(_, n)| n.bounds())
        .collect();
    assert!(
        !combo_options.is_empty(),
        "存储类型 combobox should open overflowing options"
    );
    // Dropdown width matches the full combobox field right edge (same right edge as region_select).
    let combo_bar_left = region_select.x1 as f32 - 8.0;
    for bounds in &combo_options {
        assert!(
            bounds.x1 as f32 <= combo_bar_left - 5.0,
            "存储类型 option x1={} must stay clear of dropdown scrollbar left={combo_bar_left}",
            bounds.x1
        );
    }

    // Close sheet and inspect production Tables and Settings page.
    app.close_editor = true;
    settle_frames(&mut context, &mut renderer, &mut app);

    // 3. Overflowing Storage, Mounts, Tasks tables keep row action buttons clear of scrollbar.
    for page in [Page::Storage, Page::Mounts, Page::Tasks] {
        app.page = page;
        context.input.pointer = Some((600.0, 300.0));
        settle_frames(&mut context, &mut renderer, &mut app);
        let tree = context.accessibility();
        let table = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == cpui::accesskit::Role::Table)
            .and_then(|(_, n)| n.bounds())
            .expect("table bounds");
        let table_bar_left = table.x1 as f32 - 1.0 - 8.0;
        let delete_buttons: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.label() == Some("删除"))
            .filter_map(|(_, n)| n.bounds())
            .collect();
        assert!(
            !delete_buttons.is_empty(),
            "{page:?} should render delete buttons"
        );
        for bounds in &delete_buttons {
            assert!(
                bounds.x1 as f32 <= table_bar_left - 5.0,
                "{page:?} delete button x1={} must stay well left of scrollbar left={table_bar_left}",
                bounds.x1
            );
        }
    }

    // 4. Settings page keeps full-width text inputs clear of the right scrollbar.
    app.page = Page::Settings;
    context.input.pointer = Some((600.0, 300.0));
    settle_frames(&mut context, &mut renderer, &mut app);
    let settings_tree = context.accessibility();
    // Main content column ends at window_width - 28.0 (outer p(28)).
    let settings_bar_left = 1120.0 - 28.0 - 8.0;
    let settings_inputs: Vec<_> = settings_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == cpui::accesskit::Role::TextInput)
        .filter_map(|(_, n)| n.bounds().map(|b| (n.value(), n.placeholder(), b)))
        .collect();
    assert!(
        !settings_inputs.is_empty(),
        "Settings should have text inputs"
    );
    for (value, placeholder, bounds) in &settings_inputs {
        assert!(
            bounds.x1 as f32 <= settings_bar_left - 5.0,
            "Settings input value={value:?} placeholder={placeholder:?} bounds={bounds:?} must stay well left of scrollbar left={settings_bar_left}"
        );
    }
}
