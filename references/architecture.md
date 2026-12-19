# FreeDrive 原生架构

FreeDrive 源自 NetMount v1.2.8，基线提交为 `e3c78455ced4d773495eea104766a7e83814ec50`。现有生产入口为 [native/src/main.rs](../native/src/main.rs)，使用纯 Rust 与 CPUI（版本以 `native/Cargo.toml` 和 `Cargo.lock` 为准，当前为 0.4.0，随时跟进最新稳定版）。程序不启动 Tauri、React、JavaScript 或 WebView。

```mermaid
flowchart LR
    UI[CPUI 原生界面] -->|操作消息| Worker[后台工作线程]
    Worker -->|状态消息| UI
    Worker -->|读写| Config[FreeDrive 配置]
    Worker -->|回环 HTTP| Rclone[Rclone]
    Worker -->|回环 HTTP| OpenList[OpenList]
    Rclone -->|WebDAV| OpenList
    Rclone --> WinFsp[Windows WinFsp]
```

图中关系依据 [worker.rs](../native/src/worker.rs)、[service.rs](../native/src/service.rs) 和 [process.rs](../native/src/process.rs)。Mermaid 语法未单独渲染验收。界面仅处理输入和展示，网络请求、配置、调度和组件生命周期由后台线程处理。

## 模块

| 位置 | 职责 |
| --- | --- |
| `native/src/ui.rs`、`pages.rs`、`forms.rs` | 导航、数据表、原生输入与表单、托盘 |
| `native/src/service.rs` | 存储、文件、挂载、任务与组件协作 |
| `native/src/config.rs`、`backup.rs` | 配置兼容、原子保存、SQLite 在线备份、ZIP 导入导出 |
| `native/src/tasks.rs` | 路径语义、传输参数与时间调度 |
| `native/src/process.rs`、`platform.rs` | 受监管子进程、应用标识、开机启动与休眠事件 |
| `native/src/icons.rs`、`assets/solar-linear/` | 原始 Solar Linear SVG 的 CPU 栅格化与缓存 |
| `third_party/cpui/` | 同步跟进最新正式版的 CPUI 源码及最小必要图标回调补丁 |

Rclone 和 OpenList 绑定 `127.0.0.1`，使用独立随机凭据。每个实例只关闭自己创建的子进程；Windows Job Object 在应用退出时关闭组件进程。应用标识为 `org.freedrive.desktop`。

## 同步链路与上游差异

FreeDrive 使用 Rclone 1.76.1 的 RC 接口。下表记录对照的实现和本项目采用的行为。其他客户端只用于行为对照。

| 环节 | 对照实现 | FreeDrive 的处理 |
| --- | --- | --- |
| WebDAV 保存 | [NetMount 表单](https://github.com/VirtualHotBar/NetMount/blob/e3c78455/src/page/storage/add.tsx)、[创建存储](https://github.com/VirtualHotBar/NetMount/blob/e3c78455/src/controller/storage/create.ts)、[Rclone 配置](https://github.com/rclone/rclone/blob/v1.76.1/fs/config/config.go) | 复用 config/create。它会替换原节，所以先合并未改字段。测试和保存使用同一方法，旧密码按原值保留，新密码只处理一次。创建和更新都会清除 Rclone 缓存，不能据此推断服务器拒绝写入的原因。 |
| 传输 | [NetMount TransferService](https://github.com/VirtualHotBar/NetMount/blob/e3c78455/src/services/storage/TransferService.ts) | 文件和目录分流。选择文件夹保留目录标记，兼容旧的本地目录路径。带筛选的目录删除用 operations/delete，禁止使用忽略筛选的 purge。 |
| 调度 | [NetMount 调度](https://github.com/VirtualHotBar/NetMount/blob/e3c78455/src/controller/task/scheduler.ts)、[Nextcloud Desktop 35.0.6](https://github.com/nextcloud/desktop/blob/v35.0.6/src/libsync/syncengine.cpp) | 除任务名外，核对运行中任务使用的路径。重叠计划排队，跳过同一任务运行时错过的周期。任务列表只跟踪用户作业，历史上限不截断活动作业。 |
| 单向同步 | [Rclone operations/check](https://github.com/rclone/rclone/blob/v1.76.1/fs/operations/rc.go)、Nextcloud 的批量删除保护 | 先异步核对两端。按相同筛选范围统计目标文件，超过删除比例或预检失败时停止。实际同步复用筛选和删除数量上限。取消预检不会启动写入。 |
| 双向同步 | [Rclone bisync](https://github.com/rclone/rclone/blob/v1.76.1/docs/content/bisync.md)、[Syncthing 2.2.0](https://github.com/syncthing/syncthing/blob/v2.2.0/lib/model/folder_sendrecv.go) | 在缺少修改时间和共同校验算法时用 downloadHash。重建没有“保留双方”模式，用 Rclone Suffix 保存被替换的版本。修改比对规则、筛选条件或记录不完整时，要求核对后重建。 |

## 数据兼容

普通模式使用系统用户本地数据目录下的 FreeDrive 目录；`--data-dir` 可指定隔离目录；程序旁存在 `.portable` 时使用旁边的 `data/`。不自动读取或修改 NetMount 数据。

兼容旧 `config.json`、`rclone.conf`、OpenList 数据库及 `.netmount-openlist.` 内部远端名称。旧配置中的未知字段会保留。导入先验证并复制到暂存目录，使用 SQLite 备份 API 包含 WAL 中的数据，之后备份当前数据并切换；失败时尝试恢复原配置。旧缓存与日志路径指向源目录时改用 FreeDrive 默认位置。

启动密码保留旧 UTF-16 整数哈希的核对能力；新密码使用带随机盐的 SHA-256。该锁仅控制应用访问，不代表磁盘数据加密。

## 构建与验证

Windows 构建使用 Rust 1.93+ 和 MSVC/Windows SDK。依赖由根 `Cargo.lock` 固定；具体本机位置只保存在 `.local/build-config.json`。

```powershell
./scripts/native.ps1 check
./scripts/native.ps1 test
./scripts/native.ps1 build -Release
./scripts/native.ps1 snapshot
./scripts/test-native-desktop.ps1
./scripts/package.ps1
```

真实组件测试需设置 `FREEDRIVE_TEST_COMPONENTS` 指向经摘要校验的组件目录，再运行 `scripts/native.ps1 -Action test -Extra @('--test','sidecars','--','--ignored')`。这些测试仅使用新建的临时数据与挂载目录。

Rclone/OpenList 版本和摘要见 [integrity.json](../assets/components/integrity.json)。FreeDrive 的性能、各云服务授权和跨平台支持不引用上游示例数据作为验收结果。
