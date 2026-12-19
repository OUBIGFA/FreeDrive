# FreeDrive 项目工作约定

本地项目规则只在此维护，不将项目规则复制到全局。架构、迁移与仓库边界细节以 `references/` 中对应文档为准，本文件只记录跨任务约束。`AGENTS.md` 是公开项目约定，机器配置、代理状态、凭据和用户数据不得写入。

FreeDrive 基于 NetMount 深度二次开发，产品名称固定为 FreeDrive。原作者归属、许可证（[LICENSE](LICENSE)）、兼容标识和上游来源不得被品牌替换覆盖。

## 文案与发布说明

- 面向用户的文案采用 ASD-STE100 的受控表达原则：先写结论，使用常用词、主动句和短句；一句表达一件事，同一概念固定名称。中文按自然语序表达。
- 只保留用户需要的变化、操作、条件和限制；删除重复、背景铺陈、内部实现和无依据评价。技术说明仅保留核查结论所需的依据。
- 发布草稿简列版本、标签、源码范围、附件和验证状态；正文按主要功能归并，每项一至两句，不罗列全部参数和修复细节。默认值、兼容变化及必要限制不得因精简而遗漏。

## 仓库边界

- 公开跟踪范围见 [仓库边界](references/repository.md)，上游基线和许可见 [第三方清单](third_party/README.md)。本地约定、代理状态、凭据、私有配置与本机路径不入库。公开二进制须在 [资产清单](third_party/manifests/assets.json) 登记，有意例外须在 [例外清单](references/repository-exceptions.json) 逐文件登记；第三方内容许可未核清前不纳入仓库或发布包。
- 可复用本地输入放 `.local/`，本机工具链路径只放被忽略的 `.local/build-config.json`，不改系统 PATH；构建与测试产物放 `output/` 或 `dist/`，单次过程文件放 `_temp/<任务>/`。先确认忽略规则，根 `.gitignore` 最后一条有效规则保持 `**/_temp/`。不强制暂存忽略项；仅停止跟踪用 `git rm --cached`，不删磁盘文件。上游阶段性报告和旧版参考只在本地 `docs/` 或 `.local/` 保留。
- 在现有 `main` 上工作，保留已有未提交改动，默认不启用子代理；未经授权不创建分支（含 worktree 工作分支）。`origin` 只指向 FreeDrive；`upstream` 只读，仅用于获取 NetMount，不改写历史或把上游分支、标签和发布流程迁移为 FreeDrive 版本。
- 修改后同步更新相关文档并移除陈旧描述。默认采用最小充分方案，不为预期需求增加新层次。

## 实现约束

### 架构与 CPUI 跟进

- 生产入口为根 Cargo 工作区与 `native/`，使用纯 Rust + CPUI 原生界面和 CPU 渲染，不再使用 Tauri、React、JavaScript 或 WebView；界面只处理输入和展示，网络请求、配置、调度和组件进程管理放在后台工作线程（见 [架构说明](references/architecture.md)）。
- 随时跟进 CPUI 最新稳定版：Rust 工具链与当前 CPUI 版本以 `native/Cargo.toml` 和 `Cargo.lock` 为准。每次代码、界面、依赖或打包任务开头核对 `https://github.com/DEEIX-AI/cpui` tags 与 crates.io 最新稳定版，发现新正式版即主动跟进升级，不以缩小改动范围、故障修复优先或旧补丁无法直接应用为由停留旧版（不跟随预发布版本，也不在任务中途追新）。
- 升级 CPUI 时同步更新 `Cargo.toml`、`native/Cargo.toml`、`Cargo.lock`、`third_party/cpui/`、[CPUI 补丁说明](third_party/cpui/PATCHES.md)、[第三方清单](third_party/README.md)、`third_party/manifests/`、[例外清单](references/repository-exceptions.json)、[架构说明](references/architecture.md) 及关于页与多语言文案中的 CPUI 版本；升级后核对 API、重新运行 `scripts/record-sources.py` 及 `scripts/native.ps1 metadata` + `scripts/record-native-dependencies.py`，并完成全量原生检查、测试与仓库卫生验证。
- `third_party/cpui/` 仅保留最小必要补丁（当前为统一图标绘制回调，范围见 [CPUI 补丁说明](third_party/cpui/PATCHES.md)）。旧补丁无法直接应用不能作为停留旧版的理由：升级时必须主动适配必要补丁；上游已原生实现的能力移除重复补丁并验证原行为；仅在确认存在已证实的阻塞缺陷时才暂缓并记录依据。
- 不得把 CPUI 上游示例性能数据当作 FreeDrive 实测结果。

### 品牌与图标

- 品牌原图固定为 `assets/brand/logo.png`，通过 `scripts/prepare-branding.py` 生成各尺寸，并运行 `scripts/record-sources.py` 更新资产摘要。
- 界面图标全面使用 Solar Linear，包括 CPUI 控件内部图标；映射源为 `scripts/prepare-solar.py`。

### 数据兼容与安全

- 功能迁移与扩展按模块逐步实施。先调查现有存储、挂载、传输、任务和配置行为；对已有 NetMount 配置、Rclone 配置和 OpenList 数据库（含 WAL）的兼容导入必须使用隔离目录单独验证，不能仅做全局名称替换，也不得自动接管或改写 NetMount 原目录。
- Rclone 与 OpenList 仅绑定 `127.0.0.1` 并使用独立随机凭据，受应用生命周期监管；组件下载与打包前必须核对 `assets/components/integrity.json` 中的 SHA-256。

## 验证与本地交付

- 仓库卫生检查与行为测试（以 Git 索引为准，检查器测试使用隔离临时仓库）：
  - `pnpm run check:repo`（或 `python -X utf8 scripts/check_repository.py --worktree`）
  - `pnpm run test:repo`（或 `python -X utf8 -m unittest discover -s tests -p test_repository.py`）
- `Cargo.toml`、`Cargo.lock`、`third_party/cpui/` 或品牌/图标资源变更后，先运行 `scripts/native.ps1 metadata | Set-Content -LiteralPath .local/native-metadata.json -Encoding utf8NoBOM`，再运行 `python -X utf8 scripts/record-sources.py` 和 `python -X utf8 scripts/record-native-dependencies.py .local/native-metadata.json` 刷新登记并核对许可，不留未审查项。
- 原生检查、格式、静态检查、测试与构建：
  - `scripts/native.ps1 fmt`、`scripts/native.ps1 clippy`、`scripts/native.ps1 check`、`scripts/native.ps1 test`、`scripts/native.ps1 build -Release`
  - 真实组件测试显式设置 `FREEDRIVE_TEST_COMPONENTS` 指向已校验的隔离目录。
- 界面截图与真机验收使用 `scripts/native.ps1 snapshot` 和 `scripts/test-native-desktop.ps1`，在隔离测试实例和私有桌面中运行，不操作用户正在使用的程序或真实数据；未执行构建或界面验收时必须明确说明。
- 本地测试包更新方式：代码、界面、依赖或构建任务通过验证后，运行 `scripts/package.ps1`（或 `pnpm run package:test`）更新固定目录 `output/release/` 下的 Windows x64 本地测试包。
  - 产品版本号自动取自 `native/Cargo.toml` 的 `version`，不写死占位版本号；中间构建目录放 `dist/test-package/`。
  - 打包过程串行加锁并在构建前后校验 `HEAD` 与非忽略源码树摘要；生成 `output/release/FreeDrive-<版本>-Setup.exe`、`output/release/FreeDrive-<版本>-windows-x64.zip`、各自 `.sha256` 和 `output/release/build-info.json`（含产品版本、构建号、基础提交、`sourceTreeSha256`、`workingTreeDirty`、CPUI 版本、安装器与便携包摘要）。
  - Windows 安装器（`scripts/installer/FreeDrive.iss`）使用 Inno Setup 6 编译，按 Windows 显示语言（`LanguageDetectionMethod=uilanguage`）自动切换简体中文、繁体中文或英文（非中文系统回退英文），不弹出语言选择框，不沿用旧安装语言。
  - 校验通过后原子替换当前版本并自动删除 `output/release/` 中旧版本号的残留包及校验文件，确保固定目录始终只保留最新单一版本。这不授权自动安装或对外分发。

## 提交与发布

- 提交与推送前检查状态、暂存差异、跟踪边界及凭据，并运行两项仓库检查；提交格式为 `type(scope): 摘要`，保留人类作者。推送前核对远端 heads/tags；验证失败、分叉或有覆盖风险时停止，不强推。只推送 `main`，上游 tag 不作为 FreeDrive 版本推送。
- 创建公开源码仓库或生成本地测试包不等于发布应用版本。未经明确要求，不打 tag、不建 Release、不上传安装包。CPUI 迁移、独立应用标识、数据目录、更新通道、图标及发布依赖许可完成验证前，不生成 FreeDrive 正式 Release。
- 需要发布时，先核对目标提交、工作区、全量测试、本地构建、产物校验及第三方许可，提供包含版本、标签、类型、目标提交、公开附件、正文及验证状态的 Release 草稿。用户确认草稿后，才创建 annotated tag、只推指定标签（不用 `git push --tags`）并上传草稿列明的已核对附件。
