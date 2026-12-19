# 仓库边界与检查

FreeDrive 保留 NetMount 完整可达 Git 历史。工作分支为 `main`；`origin` 指向 FreeDrive，`upstream` 只获取 NetMount。应用版本独立从 0.1.0 起步，上游 1.2.8 仅表示迁移基线。

| 内容 | 跟踪位置 |
| --- | --- |
| 原生源码与可复现测试 | `native/` |
| 构建与验证 | 根 Cargo 文件、`scripts/`、`tests/`、`.github/` |
| 品牌原图、各尺寸图标与 Solar SVG | `assets/`，摘要登记在 `third_party/manifests/` |
| 上游 CPUI 库源码与补丁 | `third_party/cpui/` |
| 许可证、来源、依赖登记 | `LICENSE`、`third_party/` |
| 长期说明 | `references/` |

下载、旧版源码参考、本机工具链配置放 `.local/`；构建和测试输出放 `output/`；单次过程内容放 `_temp/<任务>/`。任意层级 `_temp/` 都不入库，忽略规则位于 `.gitignore` 最后。

旧 React/Tauri 源码已退出生产树，本地副本在 `.local/legacy-netmount-ui/`，历史版本也可由 Git 基线读取。根 `package.json` 只提供常用检查别名，不声明 Node 应用依赖。

## 检查

```powershell
pnpm run check:repo
pnpm run test:repo
python -X utf8 scripts/check_repository.py --worktree
```

Python 脚本默认检查暂存树；`pnpm run check:repo` 使用 `--worktree` 创建临时索引检查当前文件，不改变用户暂存状态。检查范围包括目录边界、文本编码、凭据模式、Markdown 目标、二进制摘要与来源记录。CPUI 上游示例路径按准确文件摘要和已知示例前缀摘要放行，源码改变后必须重新核查。

原生检查和构建见 [architecture.md](architecture.md)。生成品牌后使用 `scripts/record-sources.py` 更新资产登记；当前 Windows 依赖许可在 `third_party/manifests/native-dependencies.json`。

本地测试包入口为 `scripts/package.ps1`（`pnpm run package:test`），版本号自动取自 `native/Cargo.toml`，交付到固定目录 `output/release/`（包含 `FreeDrive-<版本>-Setup.exe`、`FreeDrive-<版本>-windows-x64.zip`、各自 `.sha256` 与 `build-info.json`），校验通过后自动清理旧版本号残留包并替换。Windows 安装器由 `scripts/installer/FreeDrive.iss` 和 `assets/installer/languages/` 编译，按系统显示语言自动选择中文或英文。公开源码、生成本地测试包均不自动授权安装、推送、打 tag 或发布 Release。
