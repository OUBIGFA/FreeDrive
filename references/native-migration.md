# FreeDrive 原生迁移

FreeDrive 保留 NetMount 的存储、挂载、传输、任务与配置能力，将界面及运行时改为 Rust + CPUI 0.4.0。CPU 渲染，不嵌入 WebView、React 或 JavaScript 运行时。

## 实施边界

- `native/`：原生入口、业务、配置和测试；根 Cargo 工作区是新的构建入口
- `assets/`：FreeDrive 品牌和本轮实际使用的 Solar Linear 图标
- `third_party/cpui/`：CPUI 0.4.0，图标绘制与滚动条占位见 [补丁说明](../third_party/cpui/PATCHES.md)
- `.local/`：下载、第三方源码参考、本机编译配置；`output/`：编译与验收产物
- 旧 `src/`、`src-tauri/` 及前端构建输入已移到 `.local/legacy-netmount-ui/`，仅作本地对照；Git 历史保留上游基线

## 数据与运行

FreeDrive 使用独立数据目录，支持显式 `--data-dir` 和便携模式。旧 NetMount 数据只能由用户选目录导入，不自动接管原程序。导入保留未知配置项、兼容内部存储名，复制 Rclone 配置并通过 SQLite 备份读取 OpenList 数据；不得写入源目录。

网络请求、进程和调度在后台执行，CPUI 仅发送操作并显示结果。Rclone、OpenList 只绑定回环地址，并使用随机凭据。任务执行和存储变更失败必须保留错误，不把失败显示成完成。

## 验收顺序

1. 配置保存、导入与路径转换：使用临时目录和脱敏旧格式数据验证
2. 原生服务：通过真实 Rclone/OpenList 实例验证列表、创建、文件操作、任务和关闭
3. 原生界面：真实 CPUI 离屏渲染检查，界面操作在隔离桌面执行
4. 品牌：从指定 logo 原图生成 PNG、ICO、ICNS，校验尺寸和透明边界
5. 检查依赖、许可证、旧品牌调用及默认构建入口；根据实际结果更新迁移清单

## 验证范围

- 原生入口已构建，不依赖 WebView/Node 运行时
- 原生测试覆盖未知配置字段、损坏配置保护、SQLite/WAL 导入、旧绝对路径备份、ZIP 备份、路径转换、调度、语言切换和真实 CPUI 控件
- 真实组件集成测试覆盖通用 WebDAV 单向与双向同步、等长修改、认证恢复、删除保护、 Rclone/OpenList 启动、存储增删、OpenList WebDAV 桥接、中文文件复制、一次性任务、密码编码保留及 WinFsp 目录挂载/卸载
- 私有桌面中使用 agent-desktop 完成原生窗口读取、添加存储、挂载/任务表单、设置/关于页和正常退出；没有切换用户桌面
- 简体中文、繁体中文、英文与浅色/深色的页面及表单渲染测试通过
- 原图 310 × 310，生成 16–1024 px PNG、多尺寸 ICO 与 ICNS；大于原图的尺寸为比例放大
- Solar Linear SVG 保留原始几何，56 个语义映射包含默认控件的图标
- 原生 Clippy 无警告；24 项真实 Git 索引行为测试及当前工作树卫生检查通过
- Windows 实际依赖 233 项，版本、许可证与文本摘要已登记；本地包附完整许可文本

## 尚未覆盖的验收

- 各云服务的真实账户授权、限流与错误恢复，需要测试账户，不能由本地存储测试代替
- 托盘在真实 Explorer 中的菜单交互、系统休眠/唤醒、开机启动的系统注册和多显示器 DPI 尚未做人工验收
- 当前仅交付 Windows x64 本地测试构建；macOS、Linux 没有构建或界面验收
- 更新入口指向 FreeDrive 发布页；正式自动更新与签名发布通道尚未建立，本轮不发布正式版本
- CPUI 上游性能数字未用作 FreeDrive 实测值；本轮没有进行性能基准比较

## 本地交付

Windows x64 安装器、便携包、SHA-256 和构建信息位于 `output/release/`。版本取自 `native/Cargo.toml`。生成和核对方法见[仓库边界](repository.md)。
