# 常见问题与排障

## 升级后看到了引导，找不到原来的设置

手机上第一次打开 v2.2.0 需要完成一次新手引导。离线演示不会调用模型。已保存模型的用户点「进入鲸语」即可回到运行页。

- 原来的「工具」已改为「管理」。如果常用入口中找不到某个功能，在「管理」或「设置」顶部搜索名称即可。
- 运行日志、引擎设置、本机管理账号和终端在「设置 → 高级管理」里。调大界面文字请打开「设置 → 外观与字号」。

## 图片或表情消息收到后回答“看不到”

1. 在「设置 → 云端模型」开启「云端识图」。
2. 确认聊天模型本身支持图片/视觉输入。服务商的文字连接测试不会检查图片能力。
3. Android 点「查看改动 → 现在应用」，Windows 点「预览改动 → 确认保存」。若选择了下次启动生效，先重启思考引擎。重新打开模型页，确认开关仍然开启，再用主人 QQ 私聊小号，发一张普通静态图片测试。
4. 图片会发送给你配置的云端服务商，可能产生费用。QQ 表情、动态贴图可能以不同格式转发。若静态图片能识别而表情不行，请改发静态图片或截图。

若普通图片仍被当作空白，检查服务商模型 ID 是否为视觉模型，并查看 AstrBot 日志中的图片或模型错误。不要在公开反馈中附上私人图片或 API Key。

## 插件市场打不开，或不知道去哪里找人设

Windows 用户请看 [图片、人设与插件](INSTALL-WINDOWS.md#图片人设与插件)。Android 用户按下面的路径操作。

- 想更换聊天性格，进入「管理 → 人设仓库」浏览或导入角色卡。
- 想增加机器人功能，进入「管理 → 插件」。先启动思考引擎并确认手机联网，再打开「发现社区插件」。
- 市场仍打不开时，可在「插件」页使用「从 GitHub 安装插件」或「从手机 ZIP 安装插件」，安装后检查插件加载状态。

## AstrBot 初始密码找不到，或重置后无法登录

在「设置 → 高级管理 → 本机管理账号」点击「填入初始密码」。密码默认隐藏，可在密码框内查看。若已修改过密码，请使用设置过的用户名和密码。忘记密码时，在同一页面选择「重置后台密码」，等 AstrBot 恢复运行后重新填入初始密码。开启过两步验证的账号仍需填写验证码。

### 仍在使用 1.7.1

1.7.1 的账号页没有初始密码和重置按钮。可先在「运行详情」停止 **AstrBot**。若曾在终端另行启动 AstrBot，也请退出那个实例。终端命令按当前目录寻找配置，鲸语实际使用的是 `/persistent/astrbot/data/cmd_config.json`，而运行中的 AstrBot 会继续使用它启动时加载的凭据。

打开「工具 → 终端」，新建终端并执行以下代码。它会提示输入并确认新密码，输入时屏幕不会回显。代码只更新 AstrBot 管理密码和会话签名，保留用户名、两步验证和机器人数据。

```bash
/opt/astrbot-venv/bin/python - <<'PY'
import getpass, json, os, runpy, secrets, tempfile, warnings
from pathlib import Path

path = Path('/persistent/astrbot/data/cmd_config.json')
config = json.loads(path.read_text(encoding='utf-8-sig'))
dashboard = config['dashboard']
auth = runpy.run_path('/opt/astrbot/astrbot/core/utils/auth_password.py')
with warnings.catch_warnings():
    warnings.simplefilter('error', getpass.GetPassWarning)
    password = getpass.getpass('新管理密码：')
    if password != getpass.getpass('再次输入：'):
        raise SystemExit('两次密码不一致，配置未修改。')
auth['validate_dashboard_password'](password)
dashboard.update(
    password=auth['hash_md5_dashboard_password'](password),
    pbkdf2_password=auth['hash_dashboard_password'](password),
    password_storage_upgraded=True,
    password_change_required=False,
    jwt_secret=secrets.token_hex(32),
)
with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=path.parent, delete=False) as output:
    staged = Path(output.name)
    try:
        json.dump(config, output, ensure_ascii=False, indent=2)
        output.flush()
        os.fsync(output.fileno())
        staged.replace(path)
    finally:
        staged.unlink(missing_ok=True)
print('密码已重置。当前用户名：' + dashboard.get('username', 'astrbot'))
PY
```

回到「运行详情」重新启动 AstrBot，再用终端显示的用户名和刚设置的密码登录。请保留日志中的密码遮蔽。

## 本机对话中找不到刚存的书签

回到保存时的管理账号、会话和角色，发 `/鲸语 书签` 查编号。手机可用 `/鲸语 最近对话` 和 `/鲸语 打开 2` 切换，电脑从左侧列表切换。主人 QQ 私聊里的书签要回原来的私聊查看。找不到编号时，先确认当时收到过保存成功的回执。详细步骤见[书签命令示例](../WHALETALK.md#用书签接着聊)。

## QQ 登录了，但机器人不回复

手机上先打开「管理」，分别看思考引擎和 QQ 连接状态。需要单独启停服务时，点「运行详情」。

思考引擎运行时，**在鲸语的本机对话中发 `/鲸语 为什么没回`**。它会检查最近 10 分钟、最多 50 条主人私聊的处理状态。诊断记录只放在内存中，重启后清空，不留消息正文。查询不会向 QQ 发消息，也不调用模型。引擎停机时请直接查看运行日志。

| 看到的结果 | 下一步 |
| --- | --- |
| 未观察到入站 | 确认登录的是预期的小号，当前账号消息通道已连通。刚重启、记录过期或账号无法确认时也可能出现此提示 |
| 未唤醒、名单未放行或关闭回应 | 分别检查唤醒词、允许名单和会话管理里的回应开关 |
| 专属配置无法确认 | 重新选择有效的配置、人设和模型，或在会话设置中恢复默认 |
| 限流、空正文或生成中断 | 核对服务商状态、余额和模型权限，查看本机日志 |
| 发送回执未知 | 先核对 QQ 聊天记录，避免重复发送。已收到回执也不能证明对方已读 |

如果还没定位到问题，按下面的顺序检查。

1. 确认是用**另一个 QQ 账号**发消息；应用默认不处理机器人自己的消息。
2. 查看「QQ 登录」中 QQ 和消息通道的状态。扫码成功只表示登录过程完成，不代表消息通道已经连通。
3. 在「回复规则」核对主人、好友和群的范围，可先用试算检查唤醒条件。群聊测试时按当前预设 @ 机器人。
4. 在「云端模型」测试 API，并确认模型 ID、账户余额和服务权限。如果服务商不支持获取列表，可手动填模型 ID。
5. 发送 `#sl` 查看状态；在「运行日志」分别查看 SnowLuma、运行环境、桌面和 AstrBot 的错误。先停止并重新启动服务，再观察状态。

当前版本修复了一种因 PRoot 路径过长导致 QQ 画面已打开而本机通道无法被发现的问题，详见 [修复说明](消息通道.md)。这不能证明所有不回复都是同一原因；QQ 登录、消息通道、回复规则和模型服务任何一环失败都可能没有回复。


## 一直停在「正在准备 SnowLuma ARM64 运行层」

首页进度条如果只是来回扫、没有百分比，是旧版本的动画，不代表完成了一半。1.4.0 起会显示真实进度（校验、解压文件名和已写容量）。

- 完整运行环境已包含在 APK 中，不需要额外网络下载。等 1 到 3 分钟通常仍在校验或解压约 143 MB 的 SnowLuma 运行层，属于正常。
- 超过约 10 分钟仍无进度变化：查看「运行日志」，或在「设置 → 高级管理 → 运行日志」导出诊断包。常见原因是存储空间不足、写入过慢，或上次取消留下的半成品正在清理。
- 1.4.0 会在解压前检查剩余空间；取消后会保留已解压的文件，下次继续，不必从头再来。整段准备超过 15 分钟会超时并说明原因。
- 有 KernelSU 时也可检查 `/data/user/0/dev.whaletalk.android/files/manager/extensions/snowluma/`：存在 `runtime.installing` 且体积在增加，说明仍在解压。

## 环境准备失败

确认手机架构、Android 版本及可用空间，查看「运行日志」的最近失败记录和运行环境、桌面分类。首次准备资源较多，保持应用运行；如果是升级，先用「重新检查环境」或重试，不要先清除数据。

## 扫码画面空白或太小

等待 QQ 窗口启动，尝试刷新、放大画面或全屏登录；QQ 要求安全验证时在 QQ 窗口完成。若画面持续空白，查看桌面与 SnowLuma 日志。QQ 版本或系统环境变化也可能影响启动。

## 模型测试失败

核对服务地址、API Key、模型 ID、网络与账户余额。地址一般以服务商文档为准；确认服务商是否支持 OpenAI 兼容接口及模型列表接口。不要把完整 API Key、请求头或账号信息公开。

## 如何安全反馈

提交 Issue 时写明应用版本、Android 版本、手机架构、私聊还是群聊、服务状态和重现步骤。分享日志前移除 QQ 号、API Key、Cookie、密码、二维码和其他隐私数据。不要上传完整备份、账号数据库或登录目录。
