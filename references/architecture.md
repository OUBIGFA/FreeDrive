# FreeDrive 技术路线

2026-12-07 确定：基于 NetMount 深度二次开发，产品品牌为 FreeDrive，采用 Rust + CPUI 原生桌面路线。

## 当前基础

- NetMount v1.2.8：`e3c78455ced4d773495eea104766a7e83814ec50`，来源 [VirtualHotBar/NetMount](https://github.com/VirtualHotBar/NetMount/tree/e3c78455ced4d773495eea104766a7e83814ec50)
- 现有界面为 React + TypeScript，桌面宿主为 Tauri + Rust；入口分别为 [src/main.tsx](../src/main.tsx) 和 [src-tauri/src/main.rs](../src-tauri/src/main.rs)
- 存储和挂载通过 Rclone、OpenList 等外部程序协作；[sidecar-integrity.json](../src-tauri/sidecar-integrity.json) 固定了上游下载版本和摘要
- 本次保留这些源码和测试作为迁移基线，没有实现新的 CPUI 应用

## 已选路线

CPUI 是使用 CPU 渲染的 Rust 原生界面框架。初始候选为 [v0.1.4](https://github.com/DEEIX-AI/cpui/releases/tag/v0.1.4)，对应提交 `ab9f1504a087748611b6c0405467c4d383aa3cce`，上游声明 Rust 最低版本 1.89、Windows 最低版本 10。FreeDrive 的最终系统要求和性能仍需实测。

| 范围 | 当前基线 | 迁移方向 |
| --- | --- | --- |
| 桌面界面 | React、Tauri WebView | CPUI 原生界面 |
| 业务状态与操作 | TypeScript 控制器、服务、仓库 | 按功能迁移到 Rust，界面不承担外部进程管理 |
| 云存储和挂载 | Rclone、OpenList；Windows 使用 WinFsp | 先核对并复用已有行为和协议 |
| 配置与兼容 | NetMount 数据目录与格式 | 定义 FreeDrive 独立目录，验证旧数据导入 |
| 品牌与更新 | NetMount 名称、资源、更新地址 | FreeDrive 独立标识、图标和更新渠道 |

不能通过简单替换界面依赖完成迁移：现有 TypeScript 业务实现与 Tauri 调用需要逐项核对。上游 Tauri 构建脚本会下载外部程序，初始化检查不运行该构建。

## 后续实施顺序

1. 盘点现有存储、挂载、传输、任务、设置和托盘行为，并确定兼容要求
2. 锁定 CPUI 版本，验证 Windows 输入法、文件选择、列表、托盘协作和后台任务
3. 建立可运行的 FreeDrive 原生入口，再按已核对的功能迁移
4. 核对品牌、数据目录、更新地址、签名和许可证，完成构建与实际功能验收后准备首个版本

这份文件记录用户已选技术路线，不代表完整交互设计或迁移验收已经完成。
