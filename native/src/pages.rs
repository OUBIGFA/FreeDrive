use crate::{
    forms::{Editor, MountPathMode, cache_preset_label},
    ui::{DriveApp, Pending, bytes},
};
use cpui::{FileDialog, IconName, TableColumn, Ui};
use freedrive::{
    config::{Mount, Task, infer_cache_preset},
    tasks::RemotePath,
    worker::Action,
};
use serde_json::json;
impl DriveApp {
    pub fn storage_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(crate::i18n::tr("存储"));
            ui.spacer();
            ui.text_input(&mut self.search)
                .placeholder(crate::i18n::tr("搜索存储"))
                .icon(IconName::Search)
                .w(220);
            if ui
                .button(crate::i18n::tr("刷新"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.send(Action::Refresh, Pending::Quiet);
            }
            if ui
                .button(crate::i18n::tr("添加 WebDAV"))
                .icon(IconName::Cloud)
                .clicked()
            {
                self.editor = Editor::webdav();
                self.storage_test_status = None;
                self.open_editor = true;
                self.ensure_providers_loaded();
            }
            let add = ui
                .button(crate::i18n::tr("添加存储"))
                .icon(IconName::Plus)
                .primary()
                .response();
            self.ui_rects
                .insert(crate::i18n::tr("添加存储").into(), add.rect());
            if add.clicked() {
                self.editor = Editor::storage_picker();
                self.storage_test_status = None;
                self.open_editor = true;
                self.ensure_providers_loaded();
            }
        });
        let list: Vec<_> = self
            .snapshot
            .storages
            .iter()
            .filter(|s| {
                let query = self.search.to_lowercase();
                query.is_empty()
                    || s.name.to_lowercase().contains(&query)
                    || s.kind.to_lowercase().contains(&query)
                    || crate::providers::storage_display_name(&s.kind)
                        .to_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect();
        if list.is_empty() {
            ui.column().p(32).gap(12).children(|ui| {
                ui.text(if self.search.is_empty() {
                    crate::i18n::tr("尚未添加存储")
                } else {
                    crate::i18n::tr("没有匹配的存储")
                })
                .muted();
            });
            return;
        }
        let columns = [
            TableColumn::new(crate::i18n::tr("名称")),
            TableColumn::new(crate::i18n::tr("类型")).w(160),
            TableColumn::new(crate::i18n::tr("状态")).w(140),
            TableColumn::new("").w(208),
        ];
        let response = ui
            .table(&columns, list.len())
            .h_fill()
            .row_height(56)
            .show(|row, index| {
                let storage = &list[index];
                row.cell(|ui| {
                    ui.row().items_center().gap(12).children(|ui| {
                        ui.icon(IconName::Cloud);
                        ui.text(&storage.name);
                    });
                });
                let engine_label = if storage.engine == "openlist" {
                    "OpenList"
                } else {
                    "Rclone"
                };
                row.text(format!(
                    "{} · {engine_label}",
                    crate::providers::storage_display_name(&storage.kind)
                ))
                .muted();
                row.text(if storage.status.is_empty() {
                    crate::i18n::tr("已配置")
                } else {
                    &storage.status
                })
                .muted();
                row.cell(|ui| {
                    ui.row().gap(4).children(|ui| {
                        if ui.button(crate::i18n::tr("打开")).ghost().clicked() {
                            self.browse(storage.name.clone(), "/".into());
                        }
                        if ui.button(crate::i18n::tr("编辑")).ghost().clicked() {
                            self.send(
                                Action::StorageParams(storage.clone()),
                                Pending::EditStorage(storage.clone()),
                            );
                        }
                        if ui.button(crate::i18n::tr("删除")).ghost().clicked() {
                            self.request_confirm(
                                crate::i18n::formatted(
                                    "删除存储“{}”的配置？云端文件会保留",
                                    "Delete storage configuration for {}? Remote files are kept",
                                    "刪除儲存「{}」的設定？雲端檔案會保留",
                                    std::slice::from_ref(&storage.name),
                                ),
                                Action::DeleteStorage(storage.clone()),
                            );
                        }
                    });
                });
            });
        if let Some(index) = response.activated() {
            self.browse(list[index].name.clone(), "/".into());
        }
    }

    pub fn files_view(&mut self, ui: &mut Ui<'_>) {
        let storages = self.choose_storage();
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(crate::i18n::tr("文件"));
            ui.spacer();
            if ui.select(&mut self.storage, &storages).w(220).changed() {
                self.path = "/".into();
                self.load_files();
            }
            if ui
                .button(crate::i18n::tr("刷新"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.load_files();
            }
        });
        if self.storage.is_empty() {
            ui.text(crate::i18n::tr("选择一个存储以浏览文件")).muted();
            return;
        }
        ui.row().w_fill().gap(8).children(|ui| {
            if ui
                .button(crate::i18n::tr("上一级"))
                .icon(IconName::ArrowUp)
                .disabled(self.path == "/")
                .clicked()
            {
                let path = self.path.trim_matches('/');
                self.path = path
                    .rsplit_once('/')
                    .map(|(p, _)| format!("/{p}/"))
                    .unwrap_or("/".into());
                self.load_files();
            }
            if ui
                .text_input(&mut self.path)
                .w_fill()
                .placeholder(crate::i18n::tr("路径"))
                .submitted()
            {
                self.load_files();
            }
        });
        ui.row().w_fill().gap(8).children(|ui| {
            if ui
                .button(crate::i18n::tr("上传"))
                .icon(IconName::Upload)
                .clicked()
            {
                ui.show_file_dialog(
                    "upload",
                    FileDialog::open_files().title(crate::i18n::tr("选择上传文件")),
                );
            }
            if ui
                .button(crate::i18n::tr("新建文件夹"))
                .icon(IconName::FolderPlus)
                .clicked()
            {
                self.editor = Editor::NewFolder(String::new());
                self.open_editor = true;
            }
            let enabled = !self.selected.is_empty();
            if ui
                .button(crate::i18n::tr("下载"))
                .icon(IconName::Download)
                .disabled(!enabled)
                .clicked()
            {
                ui.show_file_dialog(
                    "download",
                    FileDialog::open_folder().title(crate::i18n::tr("选择下载目录")),
                );
            }
            if ui
                .button(crate::i18n::tr("复制"))
                .icon(IconName::Copy)
                .disabled(!enabled)
                .clicked()
            {
                self.open_transfer("copy");
            }
            if ui
                .button(crate::i18n::tr("移动"))
                .disabled(!enabled)
                .clicked()
            {
                self.open_transfer("move");
            }
            if ui
                .button(crate::i18n::tr("重命名"))
                .disabled(self.selected.len() != 1)
                .clicked()
                && let Some(&index) = self.selected.first()
                && let Some(file) = self.files.get(index)
            {
                self.editor = Editor::Rename(file.clone(), file.name.clone());
                self.open_editor = true;
            }
            if ui
                .button(crate::i18n::tr("删除"))
                .icon(IconName::Trash)
                .disabled(!enabled)
                .clicked()
            {
                let mut actions = Vec::new();
                for index in &self.selected {
                    if let Some(file) = self.files.get(*index)
                        && let Ok(source) = self.remote(
                            &self.storage,
                            &format!("{}{}", file.path, if file.is_dir { "/" } else { "" }),
                        )
                    {
                        actions.push(Action::Transfer(
                            "delete".into(),
                            source.clone(),
                            source,
                            json!({}),
                        ));
                    }
                }
                self.request_confirm(
                    crate::i18n::formatted(
                        "永久删除选中的 {} 项？此操作无法撤销",
                        "Permanently delete {} selected items? This cannot be undone",
                        "永久刪除選取的 {} 項？此操作無法復原",
                        &[actions.len().to_string()],
                    ),
                    Action::Batch(actions),
                );
            }
        });
        let columns = [
            TableColumn::new(crate::i18n::tr("名称")),
            TableColumn::new(crate::i18n::tr("大小")).w(108),
            TableColumn::new(crate::i18n::tr("修改时间")).w(220),
        ];
        let response = ui
            .table(&columns, self.files.len())
            .selection(&mut self.selected)
            .row_height(44)
            .h_fill()
            .show(|row, index| {
                let file = &self.files[index];
                row.cell(|ui| {
                    ui.row().gap(12).items_center().children(|ui| {
                        ui.icon(if file.is_dir {
                            IconName::Folder
                        } else {
                            IconName::File
                        });
                        ui.text(&file.name);
                    });
                });
                row.text(if file.is_dir {
                    "—".into()
                } else {
                    bytes(file.size as f64)
                })
                .muted();
                row.text(
                    file.mod_time
                        .replace('T', " ")
                        .chars()
                        .take(19)
                        .collect::<String>(),
                )
                .muted();
            });
        if let Some(index) = response.activated() {
            let file = &self.files[index];
            if file.is_dir {
                self.path = format!("/{}/", file.path.trim_matches('/'));
                self.load_files();
            } else {
                self.selected.clear();
                self.selected.insert(index);
                ui.show_file_dialog(
                    "download",
                    FileDialog::open_folder().title(crate::i18n::tr("选择下载目录")),
                );
            }
        }
        if self.files.is_empty() {
            ui.text(crate::i18n::tr("此目录为空")).muted();
        }
        ui.text(crate::i18n::formatted(
            "{} 项 · 已选择 {} 项",
            "{} items · {} selected",
            "{} 項 · 已選擇 {} 項",
            &[
                self.files.len().to_string(),
                self.selected.len().to_string(),
            ],
        ))
        .muted();
    }

    pub fn mounts_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(crate::i18n::tr("挂载"));
            ui.spacer();
            if ui
                .button(crate::i18n::tr("刷新缓存"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.send(Action::VfsRefresh, Pending::Quiet);
            }
            if ui
                .button(crate::i18n::tr("添加挂载"))
                .icon(IconName::Plus)
                .primary()
                .clicked()
            {
                if self.snapshot.storages.is_empty() {
                    self.fail(crate::i18n::tr("请先在“存储”页面添加网盘或 WebDAV"));
                } else {
                    let mut mount = Mount::default();
                    if let Some(first) = self.snapshot.storages.first() {
                        mount.storage_name = first.name.clone();
                        mount.mount_path = format!("~/Desktop/{}", first.name);
                        mount.parameters["mountOpt"]["VolumeName"] = json!(first.name);
                        if matches!(first.kind.to_ascii_lowercase().as_str(), "smb" | "nfs") {
                            mount.parameters["mountOpt"]["NetworkMode"] = json!(true);
                        }
                    }
                    self.editor = Editor::mount(mount, None);
                    self.open_editor = true;
                }
            }
        });
        if !freedrive::platform::winfsp_available() {
            ui.text(crate::i18n::tr("挂载需要 WinFsp")).muted();
            if ui.button(crate::i18n::tr("打开 WinFsp 下载页")).clicked()
                && let Err(e) = webbrowser::open("https://winfsp.dev/rel/")
            {
                self.fail(e.to_string());
            }
        }
        let mounts = self.config.mount.lists.clone();
        let columns = [
            TableColumn::new(crate::i18n::tr("存储")),
            TableColumn::new(crate::i18n::tr("挂载位置")).w(180),
            TableColumn::new(crate::i18n::tr("缓存策略")).w(110),
            TableColumn::new(crate::i18n::tr("状态")).w(100),
            TableColumn::new("").w(240),
        ];
        ui.table(&columns, mounts.len())
            .h_fill()
            .row_height(52)
            .show(|row, index| {
                let m = &mounts[index];
                let mounted = self.snapshot.mounts["mountPoints"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|x| {
                        x["mountPoint"].as_str().is_some_and(|p| {
                            freedrive::service::mount_key(p)
                                == freedrive::service::mount_key(&m.mount_path)
                        })
                    });
                row.text(&m.storage_name);
                row.text(&m.mount_path);
                row.text(cache_preset_label(infer_cache_preset(&m.parameters)))
                    .muted();
                row.text(if mounted {
                    crate::i18n::tr("已挂载")
                } else {
                    crate::i18n::tr("未挂载")
                })
                .muted();
                row.cell(|ui| {
                    ui.row().gap(4).children(|ui| {
                        if ui
                            .button(if mounted {
                                crate::i18n::tr("卸载")
                            } else {
                                crate::i18n::tr("挂载")
                            })
                            .ghost()
                            .clicked()
                        {
                            self.send(
                                if mounted {
                                    Action::Unmount(m.mount_path.clone())
                                } else {
                                    Action::Mount(m.clone())
                                },
                                Pending::Quiet,
                            );
                        }
                        if ui
                            .button(crate::i18n::tr("打开"))
                            .ghost()
                            .disabled(!mounted)
                            .clicked()
                            && let Err(e) =
                                freedrive::platform::open_path(std::path::Path::new(&m.mount_path))
                        {
                            self.fail(e.to_string());
                        }
                        if ui.button(crate::i18n::tr("编辑")).ghost().clicked() {
                            self.editor = Editor::mount(m.clone(), Some(m.mount_path.clone()));
                            self.open_editor = true;
                        }
                        if ui.button(crate::i18n::tr("删除")).ghost().clicked() {
                            self.request_confirm(
                                crate::i18n::tr("卸载并删除此挂载配置？"),
                                Action::DeleteMount(m.mount_path.clone()),
                            );
                        }
                    });
                });
            });
        if mounts.is_empty() {
            ui.text(crate::i18n::tr("尚未添加挂载")).muted();
        }
    }

    pub fn transfers_view(&mut self, ui: &mut Ui<'_>) {
        let has_finished = self.snapshot.jobs.iter().any(|job| job.finished);
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(crate::i18n::tr("传输"));
            ui.spacer();
            if has_finished && ui.button(crate::i18n::tr("清除已完成")).ghost().clicked() {
                self.send(Action::ClearFinishedJobs, Pending::Silent);
            }
            if ui.button(crate::i18n::tr("挂载上传队列")).clicked() {
                self.send(Action::VfsQueue, Pending::Queue);
            }
            if ui
                .button(crate::i18n::tr("刷新"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.send(Action::Refresh, Pending::Quiet);
            }
        });
        let stats = &self.snapshot.stats;
        ui.row().w_fill().gap(48).children(|ui| {
            for (label, value) in [
                (
                    crate::i18n::tr("速度"),
                    format!("{}/s", bytes(stats["speed"].as_f64().unwrap_or(0.0))),
                ),
                (
                    crate::i18n::tr("已传输"),
                    bytes(stats["bytes"].as_f64().unwrap_or(0.0)),
                ),
                (
                    crate::i18n::tr("传输完成"),
                    stats["transfers"].as_u64().unwrap_or(0).to_string(),
                ),
            ] {
                ui.column().gap(8).children(|ui| {
                    ui.text(label).muted();
                    ui.text(value).text_size(24);
                });
            }
        });
        ui.scroll().fill().children(|ui| {
            for item in self.snapshot.stats["transferring"]
                .as_array()
                .into_iter()
                .flatten()
            {
                ui.column().w_fill().gap(8).pb(16).children(|ui| {
                    ui.row().w_fill().children(|ui| {
                        ui.text(item["name"].as_str().unwrap_or(crate::i18n::tr("传输中")));
                        ui.spacer();
                        ui.text(format!(
                            "{}/s",
                            bytes(item["speed"].as_f64().unwrap_or(0.0))
                        ))
                        .muted();
                    });
                    ui.progress(item["percentage"].as_f64().unwrap_or(0.0) / 100.0)
                        .w_fill();
                });
            }
            let jobs = self.snapshot.jobs.clone();
            if jobs.is_empty() {
                ui.text(crate::i18n::tr("暂无传输任务")).muted();
            }
            for job in jobs {
                let id = job.id;
                let finished = job.finished;
                ui.column().w_fill().gap(4).pb(12).children(|ui| {
                    ui.row().w_fill().gap(16).items_center().children(|ui| {
                        ui.text(if job.label.is_empty() {
                            crate::i18n::formatted(
                                "任务 {}",
                                "Job {}",
                                "任務 {}",
                                &[id.to_string()],
                            )
                        } else {
                            job.label.clone()
                        });
                        ui.text(if !finished {
                            crate::i18n::tr("运行中")
                        } else if job.success {
                            crate::i18n::tr("已完成")
                        } else {
                            crate::i18n::tr("失败")
                        })
                        .muted();
                        ui.spacer();
                        if !finished
                            && ui
                                .button(crate::i18n::tr("停止"))
                                .icon(IconName::Stop)
                                .ghost()
                                .clicked()
                        {
                            self.send(Action::StopJob(id), Pending::Quiet);
                        }
                    });
                    if !job.source.is_empty() {
                        let route = if job.target.is_empty() || job.source == job.target {
                            job.source.clone()
                        } else {
                            format!("{} -> {}", job.source, job.target)
                        };
                        ui.text(route).muted().text_sm();
                    }
                    if !job.error.is_empty() {
                        let danger = ui.theme().danger;
                        ui.text(&job.error).text_color(danger).text_sm();
                    }
                });
            }
            for group in self.queue.as_array().cloned().unwrap_or_default() {
                let fs = group["fs"].as_str().unwrap_or("");
                ui.heading(fs);
                for item in group["queue"].as_array().into_iter().flatten() {
                    ui.row().w_fill().gap(12).children(|ui| {
                        ui.text(item["name"].as_str().unwrap_or(""));
                        ui.text(bytes(item["size"].as_f64().unwrap_or(0.0))).muted();
                        ui.spacer();
                        if ui
                            .button(crate::i18n::tr("立即上传"))
                            .disabled(item["uploading"] == true)
                            .clicked()
                            && let Some(id) = item["id"].as_i64()
                        {
                            self.send(Action::VfsExpedite(fs.into(), id), Pending::Quiet);
                        }
                    });
                }
            }
        });
    }

    pub fn tasks_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(crate::i18n::tr("任务"));
            ui.spacer();
            if ui
                .button(crate::i18n::tr("新建双向同步"))
                .icon(IconName::ArrowLeftRight)
                .clicked()
            {
                let preferred = self
                    .snapshot
                    .storages
                    .iter()
                    .find(|s| s.kind == "webdav")
                    .or_else(|| self.snapshot.storages.first())
                    .map(|s| s.name.clone());
                self.editor = Editor::bisync_task(preferred);
                self.open_editor = true;
            }
            if ui
                .button(crate::i18n::tr("添加任务"))
                .icon(IconName::Plus)
                .primary()
                .clicked()
            {
                self.editor = Editor::task(Task::default(), None);
                self.open_editor = true;
            }
        });
        let tasks = self.config.task.clone();
        let compact = ui.window_size().0 < 1080.0;
        let mut columns = vec![
            TableColumn::new(crate::i18n::tr("名称")),
            TableColumn::new(crate::i18n::tr("操作")).w(100),
        ];
        if !compact {
            columns.push(TableColumn::new(crate::i18n::tr("计划")).w(98));
        }
        columns.push(TableColumn::new(crate::i18n::tr("上次结果")).w(226));
        columns.push(TableColumn::new("").w(232));
        ui.table(&columns, tasks.len())
            .h_fill()
            .row_height(52)
            .show(|row, index| {
                let task = &tasks[index];
                let running = self.snapshot.jobs.iter().any(|job| {
                    !job.finished && job.task_name.as_deref() == Some(task.name.as_str())
                });
                let needs_resync = task.task_type == "bisync"
                    && task.run_info["needsResync"].as_bool().unwrap_or(false);
                let testing = self.pending.values().any(|pending| {
                    matches!(pending, Pending::TestWebdavWrite(name) if name == &task.name)
                });
                let needs_force = task.task_type == "bisync"
                    && (task.run_info["needsForce"].as_bool().unwrap_or(false)
                        || (!needs_resync
                            && task.run_info["error"].as_bool().unwrap_or(false)
                            && task.run_info["rawError"]
                                .as_str()
                                .is_some_and(freedrive::service::error_needs_force)));
                row.text(&task.name);
                let schedule = if task.enable {
                    schedule_label(task.run["mode"].as_str().unwrap_or(""))
                } else {
                    crate::i18n::tr("已停用")
                };
                let operation = operation_label(&task.task_type);
                if compact {
                    row.cell(|ui| {
                        ui.column().gap(2).children(|ui| {
                            ui.text(operation);
                            ui.text(schedule).text_sm().muted();
                        });
                    });
                } else {
                    row.text(operation);
                    row.text(schedule).muted();
                }
                let status_text = if running {
                    task.run_info["msg"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(crate::i18n::tr("运行中"))
                } else {
                    task.run_info["msg"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(crate::i18n::tr("等待运行"))
                };
                if let Some((storage, endpoint)) = self.snapshot.webdav_auth_failure(task) {
                    let storage = storage.clone();
                    row.cell(|ui| {
                        ui.row().gap(4).items_center().children(|ui| {
                            let danger = ui.theme().danger;
                            ui.text(crate::i18n::tr("认证失败")).text_color(danger);
                            if ui.button(crate::i18n::tr("改密码")).small().outline().disabled(testing).clicked() {
                                self.send(Action::StorageParams(storage.clone()), Pending::EditStorage(storage));
                            }
                            let label = if testing { crate::i18n::tr("验证中") } else { crate::i18n::tr("验证写入") };
                            if ui.button(label).small().outline().disabled(testing).clicked() {
                                self.request_confirm(
                                    crate::i18n::formatted(
                                        "在 {} 中上传一个临时文件并将其删除，验证写入权限？",
                                        "Upload and remove a temporary file in {} to check write access?",
                                        "在 {} 中上傳一個暫存檔並將其刪除，驗證寫入權限？",
                                        &[format!("{}:{}", endpoint.storage_name, endpoint.path)],
                                    ),
                                    Action::TestWebdavWrite(task.name.clone()),
                                );
                            }
                        });
                    });
                } else if !running && task.run_info["error"] == true {
                    row.cell(|ui| {
                        if ui.button(crate::i18n::tr("查看失败原因")).small().outline().clicked() {
                            self.fail(format!("{}：{}",task.name,status_text));
                        }
                    });
                } else {
                    let status = match status_text {
                        "正在核对文件和删除数量" => crate::i18n::tr("正在核对文件和删除数量"),
                        "正在建立基线并同步" => crate::i18n::tr("正在建立基线并同步"),
                        "运行中" => crate::i18n::tr("运行中"),
                        "已完成" => crate::i18n::tr("已完成"),
                        _ => status_text,
                    };
                    row.text(status).muted();
                }
                row.cell(|ui| {
                    ui.row().gap(4).children(|ui| {
                        if running {
                            if ui.button(crate::i18n::tr("停止")).small().ghost().clicked() {
                                self.send(Action::StopTask(task.name.clone()), Pending::Quiet);
                            }
                        } else if needs_resync {
                            if ui.button(crate::i18n::tr("重建基线")).small().ghost().disabled(testing).clicked() {
                                self.request_confirm(
                                    crate::i18n::tr("重建基线会合并两个目录，可能覆盖同名文件。已核对两端文件并确认同步？"),
                                    Action::ResyncTask(task.name.clone()),
                                );
                            }
                        } else if ui.button(crate::i18n::tr("运行")).small().ghost().disabled(testing).clicked() {
                            if matches!(task.task_type.as_str(), "delete" | "sync" | "bisync") {
                                self.request_confirm(
                                    crate::i18n::tr("此任务可能删除或覆盖目标文件，确认立即运行？"),
                                    Action::RunTask(task.name.clone()),
                                );
                            } else {
                                self.send(Action::RunTask(task.name.clone()), Pending::Quiet);
                            }
                        }
                        if !running
                            && needs_force
                            && ui.button(crate::i18n::tr("强制同步")).small().ghost().clicked()
                        {
                            self.request_confirm(
                                crate::i18n::tr("已核对两端文件，跳过本次安全保护并继续双向同步？"),
                                Action::ForceBisyncTask(task.name.clone()),
                            );
                        }
                        if ui.button(crate::i18n::tr("编辑")).small().ghost().disabled(testing).clicked() {
                            self.editor = Editor::task(task.clone(), Some(task.name.clone()));
                            self.open_editor = true;
                        }
                        if ui.button(crate::i18n::tr("删除")).small().ghost().disabled(testing).clicked() {
                            self.request_confirm(
                                crate::i18n::tr("删除此任务配置？"),
                                Action::DeleteTask(task.name.clone()),
                            );
                        }
                    });
                });
            });
        if tasks.is_empty() {
            ui.text(crate::i18n::tr("尚未添加任务")).muted();
        }
    }

    pub fn settings_view(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().children(|ui| {
            ui.heading(crate::i18n::tr("设置"));
            ui.spacer();
            if ui
                .button(crate::i18n::tr("保存设置"))
                .icon(IconName::Save)
                .primary()
                .clicked()
            {
                self.send(Action::Settings(self.settings.clone()), Pending::Save);
            }
        });
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(20).children(|ui| {
                ui.heading(crate::i18n::tr("外观与启动"));
                ui.row().gap(16).items_center().children(|ui| {
                    ui.text(crate::i18n::tr("语言")).w(160);
                    ui.select(
                        &mut self.settings.language,
                        &[
                            ("zh-CN".into(), "简体中文"),
                            ("zh-TW".into(), "繁體中文"),
                            ("en".into(), "English"),
                        ],
                    );
                });
                ui.row().gap(16).items_center().children(|ui| {
                    ui.text(crate::i18n::tr("主题")).w(160);
                    ui.select(
                        &mut self.settings.theme_mode,
                        &[
                            ("auto".into(), crate::i18n::tr("跟随系统")),
                            ("light".into(), crate::i18n::tr("浅色")),
                            ("dark".into(), crate::i18n::tr("深色")),
                        ],
                    );
                });
                ui.checkbox(
                    &mut self.settings.start_hide,
                    crate::i18n::tr("启动时隐藏窗口"),
                );
                ui.checkbox(
                    &mut self.settings.close_to_tray,
                    crate::i18n::tr("关闭窗口后保留托盘"),
                );
                ui.checkbox(
                    &mut self.settings.auto_recover_components,
                    crate::i18n::tr("自动恢复意外停止的组件"),
                );
                ui.row().gap(16).items_center().children(|ui| {
                    ui.text(crate::i18n::tr("开机启动")).w(160);
                    if ui
                        .select(
                            &mut self.autostart,
                            &[
                                ("none".into(), crate::i18n::tr("关闭")),
                                ("registry".into(), crate::i18n::tr("登录时启动")),
                                ("task_scheduler".into(), crate::i18n::tr("任务计划程序")),
                            ],
                        )
                        .changed()
                        && let Err(e) = freedrive::platform::set_autostart(&self.autostart)
                    {
                        self.fail(format!("{e:#}"));
                        self.autostart = freedrive::platform::autostart_mode();
                    }
                });
                ui.heading(crate::i18n::tr("数据与目录"));
                ui.text(self.paths.data.display()).muted();
                ui.row().gap(8).children(|ui| {
                    if ui.button(crate::i18n::tr("打开数据目录")).clicked()
                        && let Err(e) = freedrive::platform::open_path(&self.paths.data)
                    {
                        self.fail(e.to_string());
                    }
                    if ui.button(crate::i18n::tr("导入 NetMount 数据")).clicked() {
                        ui.show_file_dialog(
                            "import",
                            FileDialog::open_folder()
                                .title(crate::i18n::tr("选择 NetMount 数据目录")),
                        );
                    }
                    if ui.button(crate::i18n::tr("导出数据")).clicked() {
                        ui.show_file_dialog(
                            "export-zip",
                            FileDialog::save_file()
                                .title(crate::i18n::tr("导出数据"))
                                .file_name("FreeDrive-backup.zip")
                                .filter("ZIP", &["zip"]),
                        );
                    }
                });
                ui.row().gap(8).children(|ui| {
                    if ui.button(crate::i18n::tr("恢复备份")).clicked() {
                        ui.show_file_dialog(
                            "import-zip",
                            FileDialog::open_file()
                                .title(crate::i18n::tr("选择 FreeDrive 或 NetMount 备份"))
                                .filter("ZIP", &["zip"]),
                        );
                    }
                    if ui
                        .button(crate::i18n::tr("导入 AList/OpenList 存储"))
                        .clicked()
                    {
                        ui.show_file_dialog(
                            "import-alist",
                            FileDialog::open_file()
                                .title(crate::i18n::tr("选择存储配置"))
                                .filter("JSON", &["json"]),
                        );
                    }
                });
                for (label, value) in [
                    (
                        crate::i18n::tr("缓存目录"),
                        &mut self.settings.path.cache_dir,
                    ),
                    (crate::i18n::tr("日志目录"), &mut self.settings.path.log_dir),
                    (
                        crate::i18n::tr("传输临时目录"),
                        &mut self.settings.path.transfer_dir,
                    ),
                ] {
                    ui.row().w_fill().gap(16).items_center().children(|ui| {
                        ui.text(label).w(160);
                        ui.text_input(value.get_or_insert_with(String::new))
                            .placeholder(crate::i18n::tr("使用默认目录"))
                            .w_fill();
                    });
                }
                ui.heading(crate::i18n::tr("锁定"));
                if ui.button(crate::i18n::tr("设置或更改密码")).clicked() {
                    self.editor = Editor::Password(String::new(), String::new());
                    self.open_editor = true;
                }
                ui.checkbox(
                    &mut self.settings.security.lock_on_sleep,
                    crate::i18n::tr("从休眠恢复后锁定"),
                );
                ui.row().gap(16).items_center().children(|ui| {
                    ui.text(crate::i18n::tr("空闲锁定（分钟，0 为关闭）"));
                    ui.number_input(&mut self.settings.security.idle_timeout_minutes, 0..=1440);
                });
                ui.heading(crate::i18n::tr("网络代理"));
                let mut kind = self.settings.proxy["type"]
                    .as_str()
                    .unwrap_or("no_proxy")
                    .to_string();
                if ui
                    .select(
                        &mut kind,
                        &[
                            ("no_proxy".into(), crate::i18n::tr("不使用代理")),
                            ("http".into(), "HTTP"),
                            ("socks5".into(), "SOCKS5"),
                        ],
                    )
                    .changed()
                {
                    self.settings.proxy["type"] = json!(kind);
                }
                if kind != "no_proxy" {
                    for (key, label) in [
                        ("host", crate::i18n::tr("主机")),
                        ("username", crate::i18n::tr("用户名")),
                        ("password", crate::i18n::tr("密码")),
                    ] {
                        let mut value = self.settings.proxy[key].as_str().unwrap_or("").to_string();
                        ui.row().w_fill().gap(16).children(|ui| {
                            ui.text(label).w(160);
                            let input = ui.text_input(&mut value).w_fill();
                            if key == "password" {
                                input.password();
                            } else {
                                input.response();
                            }
                        });
                        self.settings.proxy[key] = json!(value);
                    }
                    let mut port = self.settings.proxy["port"].as_u64().unwrap_or(8080) as u32;
                    ui.number_input(&mut port, 1..=65535);
                    self.settings.proxy["port"] = json!(port);
                }
                ui.heading(crate::i18n::tr("组件"));
                let rclone_ver = if self.snapshot.rclone_version.is_empty() {
                    "v1.76.1"
                } else {
                    self.snapshot.rclone_version.as_str()
                };
                ui.text(format!(
                    "Rclone ({rclone_ver})：{}    OpenList：{}",
                    if self.snapshot.rclone_online {
                        crate::i18n::tr("运行中")
                    } else {
                        crate::i18n::tr("已停止")
                    },
                    if self.snapshot.openlist_online {
                        crate::i18n::tr("运行中")
                    } else {
                        crate::i18n::tr("已停止")
                    }
                ));
                ui.row().gap(8).children(|ui| {
                    if ui.button(crate::i18n::tr("重启组件")).clicked() {
                        self.request_confirm(
                            crate::i18n::tr("重启会中断当前挂载和传输，继续？"),
                            Action::Restart,
                        );
                    }
                    if ui.button(crate::i18n::tr("查看日志")).clicked()
                        && let Err(e) =
                            freedrive::platform::open_path(&self.paths.logs(&self.config))
                    {
                        self.fail(e.to_string());
                    }
                    if ui.button(crate::i18n::tr("导出诊断")).clicked() {
                        ui.show_file_dialog(
                            "diagnostics",
                            FileDialog::save_file()
                                .title(crate::i18n::tr("导出诊断"))
                                .file_name("FreeDrive-diagnostics.json")
                                .filter("JSON", &["json"]),
                        );
                    }
                    if ui
                        .button(crate::i18n::tr("打开 OpenList"))
                        .disabled(!self.snapshot.openlist_online)
                        .clicked()
                        && let Err(e) = webbrowser::open(&self.snapshot.openlist_url)
                    {
                        self.fail(e.to_string());
                    }
                });
                if ui.button(crate::i18n::tr("组件高级设置")).clicked() {
                    self.editor = Editor::Components(self.config.framework.clone());
                    self.open_editor = true;
                }
            });
        });
    }

    pub fn about_view(&mut self, ui: &mut Ui<'_>) {
        ui.heading(crate::i18n::tr("关于"));
        ui.row().items_center().gap(24).children(|ui| {
            ui.image(&self.logo).w(80).h(80);
            ui.column().gap(8).children(|ui| {
                ui.heading("FreeDrive");
                ui.text(crate::i18n::formatted(
                    "{} · 原生桌面版",
                    "{} · Native desktop",
                    "{} · 原生桌面版",
                    &[env!("CARGO_PKG_VERSION").into()],
                ))
                .muted();
            });
        });
        ui.text(crate::i18n::tr("FreeDrive 基于 NetMount 开发"));
        ui.text(crate::i18n::tr("原作者：VirtualHotBar 与 NetMount 贡献者"))
            .muted();
        ui.text(crate::i18n::tr("界面：CPUI 0.4.0 · Apache-2.0"))
            .muted();
        let rclone_ver = if self.snapshot.rclone_version.is_empty() {
            "v1.76.1"
        } else {
            self.snapshot.rclone_version.as_str()
        };
        ui.text(crate::i18n::formatted(
            "底层引擎：Rclone {} · MIT",
            "Core engine: Rclone {} · MIT",
            "底層引擎：Rclone {} · MIT",
            &[rclone_ver.into()],
        ))
        .muted();
        ui.text(crate::i18n::tr("Solar Linear 图标：480 Design · CC BY 4.0"))
            .muted();
        ui.text(crate::i18n::tr("Solar Icons 项目：Hakim Saoudi · MIT"))
            .muted();
        ui.text(crate::i18n::tr(
            "FreeDrive 与 OpenList：AGPL-3.0 · Rclone：MIT",
        ))
        .muted();
        ui.row().gap(12).children(|ui| {
            for (label, url) in [
                (
                    crate::i18n::tr("项目主页"),
                    "https://github.com/OUBIGFA/FreeDrive",
                ),
                (
                    crate::i18n::tr("查看版本"),
                    "https://github.com/OUBIGFA/FreeDrive/releases",
                ),
                ("NetMount", "https://github.com/VirtualHotBar/NetMount"),
                (
                    crate::i18n::tr("图标来源"),
                    "https://github.com/saoudi-h/solar-icons",
                ),
            ] {
                if ui.button(label).clicked()
                    && let Err(e) = webbrowser::open(url)
                {
                    self.fail(e.to_string());
                }
            }
        });
    }

    pub fn file_dialogs(&mut self, ui: &mut Ui<'_>) {
        for key in [
            "upload",
            "download",
            "import",
            "export",
            "export-zip",
            "import-zip",
            "import-alist",
            "diagnostics",
            "mount-folder",
            "task-source-local",
            "task-target-local",
        ] {
            let paths = ui.file_dialog_result(key).map(|p| p.to_vec());
            if let Some(paths) = paths {
                match key {
                    "mount-folder" => {
                        if let Some(path) = paths.first()
                            && let Editor::Mount {
                                mount,
                                path_mode,
                                custom_path,
                                ..
                            } = &mut self.editor
                        {
                            let chosen = path.to_string_lossy().into_owned();
                            *path_mode = MountPathMode::Custom;
                            *custom_path = chosen.clone();
                            mount.mount_path = chosen;
                        }
                    }
                    "task-source-local" => {
                        if let Some(path) = paths.first()
                            && let Editor::Task { task, .. } = &mut self.editor
                        {
                            task.source.storage_name = "@local".into();
                            task.source.path = format!(
                                "{}/",
                                path.to_string_lossy().trim_end_matches(['/', '\\'])
                            );
                        }
                    }
                    "task-target-local" => {
                        if let Some(path) = paths.first()
                            && let Editor::Task { task, .. } = &mut self.editor
                        {
                            task.target.storage_name = "@local".into();
                            task.target.path = format!(
                                "{}/",
                                path.to_string_lossy().trim_end_matches(['/', '\\'])
                            );
                        }
                    }
                    "upload" => {
                        for path in paths {
                            let source = RemotePath::local(&path, false);
                            let target = self.remote(
                                &self.storage,
                                &format!("{}/", self.path.trim_end_matches('/')),
                            );
                            match (source, target) {
                                (Ok(source), Ok(target)) => self.send(
                                    Action::Transfer("copy".into(), source, target, json!({})),
                                    Pending::Save,
                                ),
                                (Err(e), _) | (_, Err(e)) => self.fail(e.to_string()),
                            }
                        }
                    }
                    "download" => {
                        if let Some(path) = paths.first() {
                            for index in self.selected.clone() {
                                if let Some(file) = self.files.get(index) {
                                    let source = self.remote(
                                        &self.storage,
                                        &format!(
                                            "{}{}",
                                            file.path,
                                            if file.is_dir { "/" } else { "" }
                                        ),
                                    );
                                    let target = RemotePath::local(path, true);
                                    match (source, target) {
                                        (Ok(source), Ok(target)) => self.send(
                                            Action::Transfer(
                                                "copy".into(),
                                                source,
                                                target,
                                                json!({}),
                                            ),
                                            Pending::Quiet,
                                        ),
                                        (Err(e), _) | (_, Err(e)) => self.fail(e.to_string()),
                                    }
                                }
                            }
                        }
                    }
                    "import" => {
                        if let Some(path) = paths.first() {
                            self.request_confirm(crate::i18n::tr("从所选目录复制 NetMount 数据？当前 FreeDrive 配置会先备份，源数据保留"),Action::Import(path.clone()));
                        }
                    }
                    "export" => {
                        if let Some(path) = paths.first() {
                            self.send(Action::Export(path.clone()), Pending::Quiet);
                        }
                    }
                    "export-zip" => {
                        if let Some(path) = paths.first() {
                            self.send(Action::ExportZip(path.clone()), Pending::Quiet);
                        }
                    }
                    "import-zip" => {
                        if let Some(path) = paths.first() {
                            self.request_confirm(
                                crate::i18n::tr(
                                    "恢复此备份？当前配置会先备份，正在运行的传输将停止",
                                ),
                                Action::ImportZip(path.clone()),
                            );
                        }
                    }
                    "import-alist" => {
                        if let Some(path) = paths.first() {
                            self.request_confirm(
                                crate::i18n::tr("导入所选文件中的存储？同名存储会跳过"),
                                Action::ImportAlist(path.clone()),
                            );
                        }
                    }
                    "diagnostics" => {
                        if let Some(path) = paths.first() {
                            self.send(Action::Diagnostics(path.clone()), Pending::Quiet);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

pub fn operation_label(kind: &str) -> &str {
    match kind {
        "copy" => crate::i18n::tr("复制"),
        "move" => crate::i18n::tr("移动"),
        "delete" => crate::i18n::tr("删除"),
        "sync" => crate::i18n::tr("单向同步"),
        "bisync" => crate::i18n::tr("双向同步"),
        _ => kind,
    }
}
fn schedule_label(kind: &str) -> &str {
    match kind {
        "start" => crate::i18n::tr("启动时"),
        "disposable" => crate::i18n::tr("执行一次"),
        "interval" => crate::i18n::tr("间隔执行"),
        "time" => crate::i18n::tr("定时执行"),
        "manual" => crate::i18n::tr("手动"),
        _ => kind,
    }
}
