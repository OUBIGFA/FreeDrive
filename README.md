<div align="center">
  <img src="assets/brand/icon-128.png" width="80" alt="FreeDrive">
  <h1>FreeDrive</h1>
  <p>统一管理云存储，让远程文件更容易访问</p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
  <a href="https://github.com/OUBIGFA/FreeDrive/actions/workflows/repository.yml"><img src="https://github.com/OUBIGFA/FreeDrive/actions/workflows/repository.yml/badge.svg" alt="仓库检查"></a>
</div>

## 界面预览

FreeDrive 已有原生桌面测试版。界面包含存储、文件、挂载、传输、任务与设置；公开截图将在首个正式版本提供。

## 项目说明

FreeDrive 是基于 [NetMount](https://github.com/VirtualHotBar/NetMount) 开展深度二次开发的独立项目，目标是集中管理云存储、访问远程文件和管理挂载。

当前提供本地测试构建，尚未发布正式安装包。

## 可以用来做什么

目前可用的主要功能：

- 在一个窗口中管理多个云存储
- 浏览远程文件，管理复制和传输
- 将支持的存储挂载为本机目录或磁盘
- 管理同步任务和应用设置

## 下载与上手

当前没有 FreeDrive 安装包。请在 [发布页](https://github.com/OUBIGFA/FreeDrive/releases) 查看后续版本；空列表表示尚未发布。

## 按需使用

首次使用和可选设置见 [使用说明](references/user-guide.md)。可通过 [问题反馈](https://github.com/OUBIGFA/FreeDrive/issues) 提交问题。

## 注意

- 当前是本地测试版，云端账户授权和各存储服务仍需继续验证
- 已验证配置导入、本地文件传输和 Windows 目录挂载；不要用开发版本的同步或删除任务处理唯一副本
- FreeDrive 是独立项目，与 NetMount 原作者没有官方隶属关系

## 来源与许可

感谢 NetMount 原作者 VirtualHotBar 及贡献者。FreeDrive 保留上游的 [AGPL-3.0 许可证](LICENSE)；第三方资源按各自许可证使用。

界面图标采用 480 Design 的 Solar Linear，使用 [CC BY 4.0](third_party/licenses/Solar-CC-BY-4.0.txt)；Solar Icons 项目由 Hakim Saoudi 维护。原生界面采用 [CPUI](https://github.com/DEEIX-AI/cpui)，使用 [Apache-2.0](third_party/licenses/CPUI-Apache-2.0.txt)。

感谢上游项目使用的 [Rclone](https://rclone.org/) 和 [OpenList](https://github.com/OpenListTeam/OpenList)，以及曾支持 NetMount 的缤纷云 Bitiful 和 Tokeness.io。

开发者请参阅 [技术路线](references/architecture.md)、[仓库边界与检查方法](references/repository.md) 和 [第三方来源记录](third_party/README.md)。
