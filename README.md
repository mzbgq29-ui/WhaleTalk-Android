<div align="center">

<img src="app/src/main/res/drawable-nodpi/whale_girl.png" alt="鲸语 WhaleTalk" width="120" style="border-radius: 28px;" />

# 鲸语 · WhaleTalk

**在 Android 和 Windows 上和角色聊天，按需接入 QQ**

[![Release](https://img.shields.io/github/v/release/mzbgq29-ui/WhaleTalk-Android?label=Release&color=0066D6&style=flat-square)](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest)
[![Platform](https://img.shields.io/badge/Android-8.0%2B%20ARM64-1D8A6E?style=flat-square)](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest)
[![Windows](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square)](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/mzbgq29-ui/WhaleTalk-Android/ci.yml?branch=main&label=Source%20Checks&style=flat-square)](https://github.com/mzbgq29-ui/WhaleTalk-Android/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/mzbgq29-ui/WhaleTalk-Android?color=4E5D73&style=flat-square)](LICENSE)
[![Stars](https://img.shields.io/github/stars/mzbgq29-ui/WhaleTalk-Android?style=flat-square)](https://github.com/mzbgq29-ui/WhaleTalk-Android/stargazers)

[立即下载（Releases）](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest) · [手机上手](docs/INSTALL.md) · [Windows 上手](docs/INSTALL-WINDOWS.md) · [更新日志](docs/CHANGELOG.md) · [排障指南](docs/TROUBLESHOOTING.md) · [源码构建](docs/BUILD.md) · [Windows 构建](docs/BUILD-WINDOWS.md)

</div>

---

## 下载安装包

**[打开最新版下载页](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest)**，向下找到 **Assets**。如果列表折叠，点 **Assets** 或 **Show all assets** 展开。每台设备只需下载下表中的一个文件。

| 设备 | 找到这个文件结尾 | 下载后怎么做 |
| --- | --- | --- |
| [Android 8.0+ ARM64 手机](docs/INSTALL.md) | `arm64-v8a.apk` | 点开安装，预留至少 6 GB 空间 |
| Android 浏览器拦截了 APK | `arm64-v8a.zip` | 解压后点里面的 APK |
| [Windows 10/11 x64 电脑](docs/INSTALL-WINDOWS.md) | `x64-setup.exe` | 双击运行安装向导 |
| Windows 便携版 | `x64-portable.zip` | 完整解压到可写目录，运行 `WhaleTalk.exe` |

仓库首页展示源码。下载页里的 `Source code`、`source.zip` 和 `SHA256.txt` 用于开发或校验，无法安装。暂不支持 iPhone、iPad 和 macOS。

> [!TIP]
> **鲸语 v2.2.0** 手机端加快了引擎启动，首次打开有四步引导和离线试聊。底栏原来的「工具」已改为「管理」，可以分别查看思考引擎和 QQ 的状态，也能自定义常用入口。查看[更新日志](docs/CHANGELOG.md)。

## 核心特性

- 手机端采用 Jetpack Compose 和 Material 3 实现的**液态玻璃导航**。从底栏切换「运行」「聊天」「管理」「设置」。在「管理」或「设置」顶部搜「字号」「密钥」「掉线」即可打开对应页面。修改模型配置时可选择立即应用或下次启动时生效。
- **开箱即用，免 Root 本机运行**：完整安装包内置 PRoot、Ubuntu 运行层、AstrBot 与 SnowLuma（Linux QQ）；文字模型直连你配置的云端 Chat Completions API，默认无需额外向量/嵌入或语音服务费用。
- **Windows 原生桌面版**：Rust + Tauri v2 液态玻璃桌面壳，嵌入式 Python/AstrBot、SnowLuma Win64 与独立托管官方 NTQQ；安装版和绿色便携版共用备份格式。
- **酒馆角色卡与陪伴增强**：内置角色仓库与离线酒馆卡导入（支持 V1 / V2 / V3 PNG 与 JSON，静态适配开场与世界书，不执行外部脚本）；随包提供长期记忆与拟人分段回复增强。
- **精细控制与规则试算**：可配置主人 QQ、好友与群允许名单、唤醒词、@ 回复及引用样式，并支持在页面内直接试算消息是否会被回复。
- **掉线守护与完整备份**：内置退避自动重连（5s / 15s / 60s）、运行状态监控、实时脱敏日志检索、诊断包导出以及加密分享备份导入/导出。
- **鱼鱼热门发现**：从 B 站热门视频中挑选作品；从抖音公开热榜中挑选话题并打开原站搜索。推荐记录按主人和平台分别保存，当前榜单候选耗尽时不会重复推荐。

## 安装后，先试发「你好」

1. 手机上先跟着新手引导试发「你好」，这一步离线完成。点「开始设置 → 准备环境」，保持应用在前台直至解压完成。电脑从「运行 → 初次设置」开始。
2. 打开「云端模型」，填服务商的 API 地址、聊天模型名称和 API Key。**首次只用本机对话可以留空主人 QQ**。已绑定的用户请保留原号码。手机点「查看改动 → 现在应用」，电脑点「预览改动 → 确认保存」。
3. 回到「初次设置」，按第 3 步打开本机对话，发送「你好」。收到文字回复即可继续聊天。模型请求会使用服务商的 API 额度。
4. **按需接入 QQ**。在「云端模型」填写并保存主人 QQ。手机点「设置 → QQ 登录」，电脑回到初次设置的第 4 步。启动 QQ 服务，登录**机器人小号**。等消息通道连通，用主人 QQ 私聊小号。遇到问题先看[不回复怎么办](docs/TROUBLESHOOTING.md#qq-登录了但机器人不回复)。

[手机操作说明](docs/INSTALL.md) · [Windows 操作说明](docs/INSTALL-WINDOWS.md) · [图片、表情、人设与插件排障](docs/TROUBLESHOOTING.md)

## 系统要求

> [!NOTE]
> - **设备要求**：Android 8.0 及以上、ARM64 (`arm64-v8a`) 手机，**无需 Root**。
> - **存储空间**：完整 APK 约 1 GB，解压并运行环境建议预留 **至少 6 GB** 可用空间。
> - **包名与升级**：鲸语使用独立包名 `dev.whaletalk.android`，从 2.1.0 升级到 2.2.0 时，先导出备份，再用同签名 APK 覆盖安装。若从 1.3.9 或更早的版本迁移，请先在旧版导出备份，再导入新版。
> - **Windows 10/11 x64**：需要可写磁盘和 WebView2 Runtime；安装版写入 `%LOCALAPPDATA%\WhaleTalk\`，便携版把数据写入程序同级 `data/`。完整 bundled 运行层还需按发布清单预留空间。

## 运行组件

| 组件 | 作用说明 | 版本 / 备注 |
| :--- | :--- | :--- |
| **Android 壳体** | 原生 Compose 操作台、服务守护、备份与诊断 | WhaleTalk 2.2.0（MIT） |
| **思考引擎** | 对话管理、人设、知识库、插件与模型调度 | AstrBot（本机运行） |
| **QQ 连接层** | 协议接入、OneBot 消息通道与版本锁定守护 | SnowLuma 2.4.2 · Linux QQ 3.2.35-54395 |
| **容器运行层** | 免 Root 本机隔离用户态运行环境 | PRoot + Ubuntu ARM64 |
| **内置增强** | 长期记忆、拟人分段、群聊空气读取（按需开启） | Memory Companion / Chat Plus |
| **Windows 桌面版** | Rust + Tauri v2 液态玻璃、嵌入式 Python/AstrBot、SnowLuma Win64、独立托管官方 NTQQ | Windows 10/11 x64；setup.exe 或 portable.zip |
| **跨端备份** | 手机 ↔ 电脑双向备份与迁移，沿用 Portable/Shared 清单和 SHA-256 校验 | 导入前停止运行服务，QQ 登录会话按清单单独处理 |

## 文档导航

| 文档 | 内容说明 |
| :--- | :--- |
| [安装与上手教程](docs/INSTALL.md) | 安装、环境准备、QQ 登录、模型配置、人设与后台保活设置 |
| [常见问题与排障](docs/TROUBLESHOOTING.md) | QQ 在线但不回复、模型连接异常、环境准备失败排查 |
| [更新日志](docs/CHANGELOG.md) | 各版本功能迭代与变更记录 |
| [源码构建与签名](docs/BUILD.md) | 开发环境配置、内置运行时打包、构建命令与签名验证 |
| [Windows 安装与上手](docs/INSTALL-WINDOWS.md) | Windows 下载选择、SmartScreen、四步引导、托盘保活与排障 |
| [Windows 源码构建](docs/BUILD-WINDOWS.md) | Windows 云端编译、安装包验证与运行层锁定 |
| [Rust 迁移验证版](docs/Rust迁移.md) | 自研核心迁移范围、GitHub 云编译与模拟器验证 |
| [消息通道说明](docs/消息通道.md) | 本机 OneBot IPC 通道发现与重连机制说明 |
| [历史验证范围](VALIDATION.md) | 测试覆盖范围与真机/模拟器验证记录 |
| [第三方依赖与许可](THIRD_PARTY.md) | 随包分发组件的开源许可与完整声明 |

## 参与与反馈

欢迎在阅读 [贡献指南](.github/CONTRIBUTING.md) 后提交 Issue 或 Pull Request。

- 提交反馈前建议先查看 [排障指南](docs/TROUBLESHOOTING.md)，或使用应用内「导出诊断包」（已内置脱敏），切勿直接贴出真实账号、聊天记录、API Key 或密码。
- 如发现安全漏洞，请遵循 [SECURITY.md](SECURITY.md) 指引私密报告。

## 开源许可

本仓库自研 Android 应用源码采用 [MIT 许可](LICENSE) 开源。第三方开源组件、字体、素材及角色卡各自的来源与许可协议见 [THIRD_PARTY.md](THIRD_PARTY.md) 与 [`docs/legal/`](docs/legal/) 目录；QQ 及 SnowLuma 等专有二进制依赖归各自版权方所有，请遵守其对应使用条款。
