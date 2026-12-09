# Windows 版安装与上手

鲸语 Windows 版支持 Windows 10/11 x64。安装前请安装 Microsoft Edge WebView2 Runtime，并预留可写空间。普通用户优先选择安装版，需要随身携带时选择绿色便携版。

## 下载哪一个

1. 打开 [GitHub Releases 最新版](https://github.com/mzbgq29-ui/WhaleTalk-Android/releases/latest)，展开 **Assets**。
2. 安装版下载 `WhaleTalk-Windows-x.x.x-x64-setup.exe`，按向导安装；它是当前用户安装，不需要管理员权限。
3. 便携版下载 `WhaleTalk-Windows-x.x.x-x64-portable.zip`，完整解压到有写权限的文件夹，确认 `WhaleTalk.exe` 与 `portable.flag` 在同一层后启动。数据保存在同级 `data/`。

不要下载 `source.zip`、`Source code` 或 `SHA256.txt`。`SHA256.txt` 只用于校验下载文件完整性。

如果 Windows Defender SmartScreen 显示“Windows 已保护你的电脑”，先点 **更多信息**，确认文件名后点 **仍要运行**。预览包可能未包含 Authenticode 发布者签名；请从项目 Releases 下载，并按发布页 SHA-256 清单核对。

## 首次启动：三步完成

1. **准备运行层**：等待鲸语校验 Python、AstrBot、SnowLuma 和共享资源。
2. **连接模型与主人 QQ**：在「设置 → 云端模型」填写 API 地址、模型 ID、API Key 和主人 QQ。主人 QQ 不等于机器人登录的小号。
3. **登录独立托管 QQ**：在「设置 → QQ 登录与托管」唤起专用 QQ 窗口并扫码。它使用 `persistent/qq-home/`，不读取或覆盖日常 QQ；登录完成后回到首页启动服务。

请使用专门的机器人小号，并遵守 QQ、SnowLuma 与模型服务商的条款。

## 托盘、保活与自启动

关闭窗口会隐藏到系统托盘，托管服务继续运行；右键托盘图标可打开窗口、查看状态或完全退出。当前桌面宿主固定采用托盘保活；开机自启开关仍在接入系统权限，预览版本不会修改 Windows 启动项。

## 手机 ↔ 电脑备份迁移

手机端在「备份与恢复」导出 Portable 或 Shared ZIP，复制到电脑后，在 Windows 版选择「设置 → 备份与恢复」进行清单和 SHA-256 校验，再导入到新的恢复目录。导入前停止 AstrBot、SnowLuma 和 QQ；确认配置、角色、人设和记忆后再启动服务。电脑产生的兼容备份也可复制回手机导入。

备份不等于 QQ 登录授权。迁移后通常需要在独立托管 QQ 窗口重新扫码。不要把备份上传到公开网盘或 Issue。

## 常见排障

- **端口占用**：6185（AstrBot）、6199（OneBot）或 5099（SnowLuma）被占用时，退出占用程序，再从托盘完全退出鲸语后重试。
- **杀毒软件误报**：从 Releases 重新下载并核对 SHA-256；确认来源后再将程序目录加入信任排除项。
- **SmartScreen 仍阻止**：右键文件 → 属性，确认来源是本项目 Releases；勾选“解除锁定”后再按“更多信息 → 仍要运行”。
- **模型不回复**：检查 API 地址、模型 ID、密钥和主人 QQ，查看 AstrBot 脱敏日志。
- **导出诊断包**：打开「设置 → 运行日志与诊断」，导出诊断 ZIP。发送前确认其中没有账号、聊天内容或 API Key。
