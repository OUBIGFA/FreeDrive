# 仓库边界与检查

## 初始化决定

- 产品：FreeDrive；公开源码仓库：<https://github.com/OUBIGFA/FreeDrive>
- 历史策略：保留 NetMount `main` 的完整可达历史，共 390 个上游提交；基线为 v1.2.8 / `e3c78455ced4d773495eea104766a7e83814ec50`
- 工作分支：`main`；`origin` 指向 FreeDrive；`upstream` 指向 NetMount
- 不导入上游 tag，不创建 FreeDrive tag 或 Release
- 基线没有子模块或 Git LFS 指针
- 初始化前工作目录为空，没有用户文件需要合并

## 跟踪范围

| 类别 | Git 跟踪 | 位置及理由 |
| --- | --- | --- |
| 上游源码与测试 | 是 | `src/`、`src-tauri/`，用于逐项迁移和比对 |
| 依赖锁与构建输入 | 是 | 根 `pnpm-lock.yaml`、`src-tauri/Cargo.lock` 等，保留可复现输入 |
| 长期文档与项目约定 | 是 | `README.md`、`AGENTS.md`、`references/`，供贡献者使用 |
| 第三方许可证和资产摘要 | 是 | `third_party/`，保留来源和版权 |
| 上游阶段性报告、重复锁、旧发布工作流 | 否 | `.local/upstream/NetMount-e3c78455/`，仅作本地参考；历史提交仍可查阅 |
| 上游镜像配置和未配置依赖的 Git hook | 否 | 同上；公共仓库不强制使用地区镜像或失效 hook |
| 根 `docs/` | 否 | 保留为旧参考资料边界，正式文档放 `references/` |
| 代理状态、私有配置、数据库、日志 | 否 | 对应忽略目录，不收集真实账户数据 |
| 下载、缓存、工具链 | 否 | `.local/` 或工具专用缓存目录 |
| 构建输出、安装包 | 否 | `output/`、`dist/`、`target/`、`src-tauri/binaries/` |
| 单次过程文件 | 否 | 任意层级 `_temp/`，必须是 `.gitignore` 最后一个有效规则 |

上游字体、应用图标和安装器图片暂留作源码基线，逐文件登记摘要；它们不是 FreeDrive 新品牌资产。字体许可证已补齐。原有更新公钥是公开验证材料，不是私钥，也不是 FreeDrive 的更新信任配置。

上游 `public/img/framework/openlist.svg` 实际是 Brotli 压缩数据，本次无损还原为 UTF-8 SVG，并验证 XML 可解析；原始字节留在本地上游参考目录。许可证副本仅统一换行和文件末尾空行，正文不变。

## 验证入口

要求 Python 3.11+、Git；检查器只用 Python 标准库，不依赖 Node 包安装。

```text
python scripts/check_repository.py
python -m unittest discover -s tests -p test_repository.py
```

同样可用 `pnpm run check:repo` 和 `pnpm run test:repo`。检查器读取暂存索引和 blob，校验本地边界、路径、文本、凭据模式、Markdown 链接、二进制登记及来源记录。提交前先暂存准备公开的文件。

只读 CI 在 `main` 推送和拉取请求时执行以上两个入口，不创建 Release、不读取签名密钥、不上传产物。

若修改上游界面代码，使用 pnpm 9.15.9 按锁文件安装，再运行：

```text
pnpm install --frozen-lockfile
pnpm run check:i18n
pnpm run lint
pnpm run typecheck
pnpm run test:run
pnpm run build
```

当前 `package.json`、Cargo 清单中的 1.2.8 仍表示 NetMount 基线版本。旧桌面构建、签名、更新端点及便携包脚本不能直接用于发布 FreeDrive。

仓库检查通过不代表应用可运行，也不代表全部运行时依赖已完成分发审查。正式发布前应以实际保留的依赖锁和交付物重新生成完整直接、传递依赖许可清单。

## 初始化验证记录（2026-12-07）

- 暂存仓库检查、来源和资产摘要检查通过；真实 Git 索引行为测试 22 项通过
- 保留历史中的 2,122 个 blob 已扫描高置信凭据模式，未发现匹配；这不是完整安全审计
- `check:i18n`、`lint`、`typecheck` 通过；16 个前端测试文件共 194 项通过
- `build` 通过；仍提示上游 Browserslist 数据过期和部分产物大于 500 kB
- 本次实际环境为 Python 3.11.9、Node 24.22.3、宿主 pnpm 11.25.0；使用原有锁文件，未更新依赖版本。前端入口加 `--config.verify-deps-before-run=false`，避免宿主自动安装步骤生成无效的工作区配置
- 项目声明 pnpm 9.15.9；此版本的独立安装验证未完成。宿主首次安装的 esbuild 构建脚本被跳过，但现有平台包已支持上述实际构建
- 没有进行 Rust/Tauri 桌面构建、实际挂载、数据迁移或界面验收；本机未发现 PATH 可用的 Rust 工具链
- CPUI 只完成技术路线和候选来源登记，没有下载、编译或运行原生 FreeDrive 应用
