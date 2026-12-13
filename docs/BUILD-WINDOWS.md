# Windows GitHub 云端构建

桌面端使用独立的 `desktop/` 工作区与 `desktop/Cargo.lock`。所有正式构建都由 GitHub Actions 的 Windows 托管环境完成。

## 检查和候选包

- [Windows Desktop CI](../.github/workflows/ci-windows.yml) 使用 Node 22、Python 3.13 和 Rust 1.85.1。先做 TypeScript、配置行为、通信接口和前端构建检查，再校验锁文件、Rust 格式与警告、单元测试、程序链接及 Python 启动逻辑。它从 1.9.10 提交读取原始观察插件，分别测试安装版、便携版的数据布局。浏览器预览使用模拟数据。
- [Windows release candidate](../.github/workflows/release-windows.yml) 固定使用 `bundled` 完整模式。使用包内 Python 和 AstrBot 检查本机对话、模拟 QQ 消息及模型流程，再构建当前用户安装的 NSIS 程序。校验程序解出安装包，核对主程序和运行清单中的每个文件。整个过程不会登录 QQ。
- 产物包括 `x64-setup.exe`、`x64-portable.zip` 和 Windows SHA-256 清单。便携版额外包含 `portable.flag`。程序目前没有 Authenticode 发布者签名。

## 运行层与正式发布

[runtime/windows-sources.lock.json](../runtime/windows-sources.lock.json) 记录来源、目标位置及期望文件。固定归档会校验字节数和 SHA-256。Python 依赖按引擎的依赖清单从 PyPI 安装，随后验证导入并对实际文件生成摘要。依赖解析结果可能随时间变化，因此正式发布直接复用同一批已验收产物。

候选验证和正式发布由 [统一工作流](../.github/workflows/publish.yml) 管理，详见[双端统一发布](BUILD.md#双端统一发布)。普通 CI 的 `bootstrap` 联调包不进入公开版本。不要把运行缓存、登录数据或个人备份提交到 Git。
