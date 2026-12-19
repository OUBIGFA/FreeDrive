# 第三方来源

- NetMount：FreeDrive 的原始代码和行为基线，原作者为 VirtualHotBar 及贡献者，保留根 AGPL-3.0 许可证及 Git 历史
- CPUI 0.4.0：原生 CPU 渲染界面，Apache-2.0；源码位于 `cpui/`，本地改动见 [PATCHES.md](cpui/PATCHES.md)
- Solar Linear：480 Design 的图标，CC BY 4.0；saoudi-h/solar-icons 代码为 MIT，界面“关于”页显示署名
- Rclone 1.76.1：MIT，组件摘要由 `assets/components/integrity.json` 固定
- OpenList 4.1.10：AGPL-3.0，同上
- WinFsp 2.1：用户自行安装的 Windows 挂载前提；此测试包不包含安装器
- Inno Setup 6 中文翻译：`assets/installer/languages/`，来自 `jrsoftware/issrc`（提交 `120f38ddd48097cedb6752f0f8137b2786ac74c1`），英文使用 Inno Setup 6 内置 `Default.isl`，许可证见 [Inno-Setup.txt](licenses/Inno-Setup.txt)

来源、版本、许可证文本和摘要见 [sources.json](manifests/sources.json)。实际 Windows 依赖版本和许可见 [native-dependencies.json](manifests/native-dependencies.json)。本地测试包包含这些依赖随 crate 分发的许可证文本；AccessKit 缺失的文本从对应上游提交补齐。

品牌原图由项目维护者提供，许可边界见 [NOTICE](../assets/brand/NOTICE.txt)。CPUI 的商标和原作者归属不用于 FreeDrive 品牌替换。
