# Android 云端构建与双端发布

## GitHub Actions 检查

[Source checks](../.github/workflows/ci.yml) 在 GitHub 托管环境中完成 Rust、Kotlin、引擎和 Python 检查，再在 Android 35 x86_64 模拟器上加载 JNI，执行归档、备份恢复和迁移测试。独立测试包还会检查新装和已有配置用户的新手引导、搜索与大字模式，保留浅色和小屏深色截图。Rust 迁移背景见 [Rust 迁移](Rust迁移.md)。

[Android release candidate](../.github/workflows/release.yml) 在云端为当前提交重新编译 ARM64 JNI 库和原生进程管理程序。它按上一版 v2.1.0 清单校验 ZIP 和 APK，提取固定的运行资源，验证完整运行环境并打包。签名文件来自 GitHub Actions Secrets，临时写在云端构建目录。工作流会核对包名、版本代码、证书、签名方案、ABI、第三方材料和应用内运行文件。

[Windows release candidate](../.github/workflows/release-windows.yml) 生成完整 Windows 安装版与便携版，流程见 [Windows 构建](BUILD-WINDOWS.md)。单独运行任一候选工作流只生成构建产物。

## 双端统一发布

1. 准备版本提交。核对 `gradle.properties`、桌面端和锁文件版本，递增 Android 版本代码，在 [更新记录](CHANGELOG.md) 中只保留一个匹配版本的二级标题及对应版本代码。
2. 将候选提交推到 `verify/v2.2.0` 这样的验证分支。[WhaleTalk release](../.github/workflows/publish.yml) 在同一提交上并行运行两端检查和完整构建。任一任务失败都不会公开。修复后重新推送并等待全部通过。成功候选保留 3 天。
3. 复核候选后将同一提交快进到 `main`。正式发布时把该提交推到 `release/v2.2.0` 这样的发布分支。工作流复用同仓库、同提交、成功的验证记录，不重新编译。请勿提前创建标签。
4. [发布检查](../tools/build_support/release_gate.py) 再次校验版本和七个附件。草稿只允许补齐同一提交缺少的文件，已存在的文件必须匹配。所有远端大小和 SHA-256 通过后才将版本公开并标记为 Latest。工作流最后从公开下载地址重新读取七个附件并核对摘要。

如果发布任务中断，先检查正式标签和公开状态。版本已经公开时仅复核下载，保留原始标签和附件。未公开且只有同提交的有效草稿时，可使用带数字后缀的发布分支重试，例如 `release/v2.2.0-2`。请勿覆盖已公开的旧版本。真实账号登录、物理设备的安装体验和长时间运行表现需要单独验证。

第三方资源许可见 [THIRD_PARTY.md](../THIRD_PARTY.md)。
