<div align="center">
  <h1>FreeDrive</h1>
  <p>统一管理云存储，让远程文件更容易访问</p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
  <a href="https://github.com/OUBIGFA/FreeDrive/actions/workflows/repository.yml"><img src="https://github.com/OUBIGFA/FreeDrive/actions/workflows/repository.yml/badge.svg" alt="仓库检查"></a>
</div>

## 界面预览

FreeDrive 正在准备首个版本，专属图标和界面截图尚未提供。

## 项目说明

FreeDrive 是基于 [NetMount](https://github.com/VirtualHotBar/NetMount) 开展深度二次开发的独立项目，目标是集中管理云存储、访问远程文件和管理挂载。

当前已建立开发仓库，保留上游基础。FreeDrive 新界面和可安装版本尚未完成。

## 可以用来做什么

计划逐步提供以下功能，具体以首个可用版本为准：

- 在一个窗口中管理多个云存储
- 浏览远程文件，管理复制和传输
- 将支持的存储挂载为本机目录或磁盘
- 管理同步任务和应用设置

## 下载与上手

当前没有 FreeDrive 安装包。请在 [发布页](https://github.com/OUBIGFA/FreeDrive/releases) 查看后续版本；空列表表示尚未发布。

## 按需使用

使用说明会随可用版本补充。现阶段可通过 [问题反馈](https://github.com/OUBIGFA/FreeDrive/issues) 提交需求。

## 注意

- 当前仓库中的旧界面和旧名称来自 NetMount，不代表 FreeDrive 已完成改版
- 尚未验证 FreeDrive 对已有账户、配置和挂载的迁移，请勿将开发版本用于重要数据
- FreeDrive 是独立项目，与 NetMount 原作者没有官方隶属关系

## 来源与许可

感谢 NetMount 原作者 VirtualHotBar 及贡献者。FreeDrive 保留上游的 [AGPL-3.0 许可证](LICENSE)；第三方资源按各自许可证使用。

当前上游界面使用 HarmonyOS Sans 字体，版权归 Huawei Device Co., Ltd. 所有，随附 [字体许可](third_party/licenses/HarmonyOS-Sans.txt)。

感谢上游项目使用的 [Rclone](https://rclone.org/) 和 [OpenList](https://github.com/OpenListTeam/OpenList)，以及曾支持 NetMount 的缤纷云 Bitiful 和 Tokeness.io。

开发者请参阅 [技术路线](references/architecture.md)、[仓库边界与检查方法](references/repository.md) 和 [第三方来源记录](third_party/README.md)。
