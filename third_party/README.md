# 第三方来源与许可

FreeDrive 保留 NetMount 的 AGPL-3.0 许可证和历史署名。仓库初始化只公开源码基线，不发布应用安装包。

- [sources.json](manifests/sources.json)：NetMount、CPUI 候选版本、字体和外部程序的来源与状态
- [assets.json](manifests/assets.json)：当前公开二进制资产的精确路径、字节数、SHA-256 和许可证
- [dependency-baseline.json](manifests/dependency-baseline.json)：上游全部 Cargo 锁定包和 pnpm 锁文件摘要；尚未作为 FreeDrive 分发清单验收
- `licenses/`：随附许可与归属原文；NetMount 正文保留在根 [LICENSE](../LICENSE)

当前源码界面使用 HarmonyOS Sans，Copyright 2021 Huawei Device Co., Ltd. 字体保持上游原始字节，按 [HarmonyOS Sans Fonts License Agreement](licenses/HarmonyOS-Sans.txt) 随软件使用，不单独分发或修改。

CPUI 使用 Apache-2.0，包含源自 Winc 的渲染实现。此阶段仅登记候选版本并保存许可及 NOTICE，没有将 CPUI 源码或库接入应用。名称、Logo 不随代码许可转让。

NetMount 图标和安装器图片只保留为上游迁移参考。FreeDrive 发布前需要独立品牌资产。Rclone 图标沿用其 MIT 许可，OpenList 图形沿用其 AGPL-3.0 来源。

上游 OpenList SVG 被误存为 Brotli 数据，本次只解压还原 SVG，不改变绘图内容。许可副本统一换行并去除多余尾部空行，保留原文。

## 发布前待完成

- 根据实际使用的 Cargo、pnpm 依赖重新生成含直接和传递依赖的完整 notices；当前锁文件不能代替许可核对
- 对实际下载的 Rclone、OpenList、WinFsp 包核对来源、字节数、SHA-256 和分发义务；当前只保存上游版本及校验表，没有下载或打包
- 在 CPUI 接入时更新精确版本、锁文件和对应许可证；保留 Apache NOTICE
- 在最终软件中提供字体使用声明，或经验证移除这些字体

这些未完成项阻止应用版本发布，不将仓库卫生检查视为完整许可审查。
