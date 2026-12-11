# WhaleTalk desktop backend IPC contract

本轮仅修改 `desktop/src-tauri/`。所有命令已在 `src/lib.rs` 注册。
Tauri `invoke` 的顶层参数使用 **camelCase**；JSON 文档内部字段保持后端原名。
`Result<T, String>` 成功 resolve 为 `T`，失败 reject 为脱敏后的字符串；`()` resolve 为 `null`。
以下参数表省略 Tauri 自动注入的 `State<AppState>` / `AppHandle`。

## 本轮新增命令

| Command | invoke 参数 | 成功返回 |
| --- | --- | --- |
| `studio_bot_request` | `{method: string, path: string, payload?: JSON \| null}` | AstrBot 响应的 `data`，可为对象、数组或 null |
| `studio_bot_upload` | `{path: string, filePath: string, fieldName?: string \| null, extraFields?: Record<string,string> \| null}` | AstrBot 响应的 `data` |
| `studio_bot_login` | `{username: string, password: string, code?: string \| null}` | `{authenticated: true, change_pwd_hint: boolean, password_upgrade_required: boolean}` |
| `studio_bot_initial_credentials` | `{}` | `{username: string, password: string, change_pwd_hint: true}`；用户已改密时失败 |
| `studio_bot_reset_credentials` | `{}` | `{username: string, password: string, change_pwd_hint: true}`；需先停止服务 |
| `studio_snowluma_request` | `{method: string, path: string, payload?: JSON \| null}` | SnowLuma 完整原始 JSON 响应，包括 `success` / `list` / `retcode` 等实际字段 |
| `studio_tavern_library` | `{}` | `{schema: 1, items: TavernEntry[]}` |
| `studio_save_tavern_card` | `{card: TavernEntry \| CharacterCard}` | 保存后的完整 `TavernEntry` |
| `studio_delete_tavern_card` | `{id: string}` | null；删除本地卡，或将内置卡标为隐藏 |
| `studio_fish_letters_list` | `{}` | `{owner: string, items: FishLetter[], status: WorkbenchStatus \| null}` |
| `studio_fish_discover` | `{platform: "bilibili" \| "douyin"}` | `{owner: string, platform: string, items: JSON[], history: string[]}`；仅真实已保存的记录 |
| `backup_export` | `{kind: "portable" \| "shared", destination: string}` | `BackupExport` |
| `backup_list_snapshots` | `{}` | `{items: Snapshot[], rejected: {path:string,error:string}[], retention: 5}` |
| `backup_create_snapshot` | `{}` | `BackupExport`；共享格式，自动保留最近 5 份有效快照 |
| `system_get_prefs` | `{}` | `DesktopPrefs` |
| `system_set_prefs` | `{prefs: DesktopPrefs, deferApplication?: boolean}` | 保存后的 `DesktopPrefs`；发出 `system:prefs` 事件。`deferApplication` 默认 false；true 时运行配置留待下次启动同步，窗口外观仍立即更新 |
| `system_autostart_get` | `{}` | boolean：实际系统开机自启注册状态 |
| `system_autostart_set` | `{enabled: boolean}` | boolean：修改后重新查询的系统自启状态 |
| `system_open_folder` | `{path: string}` | 实际交给 Explorer 的绝对目录路径 |
| `system_open_external` | `{url: string}` | null；交给系统默认浏览器 |

`method` 仅接受 `GET` / `POST` / `PUT` / `PATCH` / `DELETE`。
API 路径必须以 `/api/` 开头，拒绝控制字符、换行、反斜杠、片段、路径穿越及其编码形式。
路由中的正常中文、空格、会话标识可使用 URL 编码。查询值应使用 `URLSearchParams` 编码。
主机固定为 AstrBot `127.0.0.1:6185`、SnowLuma `127.0.0.1:5099`，不接受前端传入主机。
无代理、不跟随重定向、响应上限 4 MiB；只有 401 会重新认证并重试一次，传输失败不重试。
AstrBot 原有只读命令仍返回完整 `{status, data, ...}` 包装，新通用命令返回 `data`，勿混用。

上传本机常规文件上限 64 MiB，`fieldName` 默认 `file`；使用真实标准 multipart/form-data。

| 用途 | path | extraFields |
| --- | --- | --- |
| 知识库文档 | `/api/kb/document/upload` | `{kb_id: "实际知识库ID"}` |
| 插件 ZIP | `/api/v1/plugins/install/upload` | `{ignore_version_check: "false"}` |
| 技能 ZIP | `/api/v1/skills` | `{}` |

登录仅在内存缓存 Token；用户填写的新密码不会另存到桌面偏好。
初始账号辅助通过随包 Python 的标准库完成 MD5/PBKDF2，与手机版存储字段兼容；
脚本嵌入 Rust 可执行文件，以 `-I -B` 启动，不落地脚本或 pycache，不依赖额外 crate。
重置保留业务配置、生成随机密码和 JWT secret，并写入 `password_change_required` 等实际字段。

## 数据结构

```ts
interface DesktopPrefs {
  theme: "system" | "light" | "dark"; // 默认 system
  glass: boolean; // 默认 true
  minimize_to_tray: boolean; // 默认 true
  status_command_enabled: boolean; // 默认 true
  version_lock_enabled: boolean; // 默认 true
  companion_memory_enabled: boolean; // 默认 true
  companion_group_chat_enabled: boolean; // 默认 false
  segmented_reply_enabled: boolean; // 默认 true
  group_speaker_identity_enabled: boolean; // 默认 true
}
interface TavernEntry {
  id?: string; // 新卡不填时生成 local-UUID；已保存数据始终有 id
  name?: string; // 保存时从 card 名称规范化
  card: Record<string, unknown>; // V1/V2/V3 原始角色卡 JSON
  favorite?: boolean; // 默认 false
  selected_greeting?: number; // 0 = 原始 first_mes；1..N = 备用开场
  source?: string;
  description?: string;
  tags?: string[];
  [metadata: string]: unknown;
}
interface FishLetter {
  schema: 1 | 2;
  id: string;
  owner: string;
  platform: "bilibili" | "douyin";
  contentType?: "video" | "hot_topic";
  contentId?: string;
  videoId?: string;
  topicId?: string;
  url: string;
  title: string;
  author: string;
  body: string;
  createdAtMs: number;
  thumbnail: boolean;
  thumbnailPath?: string; // 通过常规文件/大小校验后才提供
  visual: string;
  delivery: string;
}
interface WorkbenchStatus {
  id: string;
  state: string;
  letterOwner?: string;
  updatedAtMs: number;
}
interface BackupExport {
  path: string;
  bytes: number; // 实际归档大小
  manifest: BackupManifest;
}
interface BackupManifest {
  schema: 1 | 2;
  format: "whaletalk-shared-v1" | "bigfish-portable-v2";
  id: string;
  createdAt: number;
  versions: Record<string, string>;
  scopes: string[];
  qqSessionsIncluded: boolean;
  cachesExcluded?: boolean;
  automatic?: boolean;
  entries: {
    name: string;
    kind: "directory" | "file" | "symlink";
    bytes: number;
    sha256: string;
    executable: boolean;
    target: string;
  }[];
}
interface Snapshot {
  path: string;
  id: string;
  createdAt: number;
  bytes: number;
  automatic: boolean;
  manifest: BackupManifest;
}
```

偏好原子保存在 `%LOCALAPPDATA%\WhaleTalk\manager\desktop-prefs.json`；
便携版为程序旁 `data/manager/desktop-prefs.json`。
`minimize_to_tray` 控制真实 CloseRequested；false 时关闭窗口并通过退出流程停止服务。
主题实时控制 Windows 原生 Mica/Acrylic 深浅色，system 监听系统主题变化。
`status_command_enabled` 同步全局和账号 onebot 配置的 `statusCommand.enabled`。
QQ 版本锁在同步、启动及健康巡检时处理托管 QQ 版本配置；关闭后不继续回写固定版本。
关闭版本锁不会绕过运行层来源校验，也不会删除已有 QQ 登录数据。
四个陪伴偏好同步真实 AstrBot 与插件配置；运行时通过配置 API 应用，停机时原子写盘。
启用群聊增强前需有允许的群号和正常文字唤醒词，避免空列表被插件解释为所有群。

酒馆卡读取 `resources/shared/tavern-library.json`，本地覆盖/收藏/隐藏记录保存在
`persistent/astrbot/data/whaletalk-tavern-cards.json`。
编辑文字时修改 `card.data`（V1 为 card 本身），再调用保存命令；不会执行角色卡扩展脚本。
选择备用开场只影响应用/导出的副本，保留原始开场。

鱼鱼记录读取 `persistent/astrbot/data/plugin_data/astrbot_plugin_whaletalk_workbench/`
及其 `workbench/` 子目录，同时兼容旧 `persistent/manager/workbench/` 和 `manager/workbench/`。
按主人隔离，来信依据真实 `letters/*.json`；发现历史依据 `watch-history/*.json`，
并读取存在的 `discover/{platform}.json` 或 `{platform}-discover.json` 缓存。
没有记录时返回空列表，不编造热门内容；发现接口不启动远程抓取。
`status` 是最后一条真实活动记录，UI 应结合 updatedAtMs 判断是否仍在运行。

共享备份映射隔离的 Windows `persistent/qq-home` 至标准传输范围 `home/.config/QQ`，
排除缓存/日志/媒体；便携备份仅含 astrbot 与 snowluma。
导入仍是 core 的已验证传输树，不自动覆盖正在使用的目录，不自动激活跨平台 QQ 登录。
兼容标识继续使用现有 `windows-1.9.7`；不伪造 Android 的 SDK/架构兼容身份。
导出、导入、建快照、重置凭据使用生命周期锁，要求先停止全部相关服务。

## 本轮升级的原有命令

| Command | invoke 参数 | 成功返回 / 新行为 |
| --- | --- | --- |
| `studio_import_character` | `{path:string}` | `{persona_id:string,system_prompt:string,begin_dialogs:string[]}`；有限读取 PNG/JSON 并真实保存角色卡 |
| `studio_preview_character` | `{path:string}` | `{personaId:string,opening:string\|null,promptLength:number}`；有限读取 |
| `studio_apply_persona` | `{id:string}` | null；仓库/内置 ID 或现有 AstrBot persona_id；真实创建/更新人设，再 PUT 默认 profile 的 `agent_runner.config.persona.persona_id` |
| `studio_export_persona` | `{id:string,destination:string}` | 导出路径；仓库 ID 或真实 AstrBot persona_id，输出标准 Character Card V2 JSON |
| `backup_preview` | `{request:{archive:string,destination:string,kind:"portable"\|"shared"}}` | BackupManifest；校验实际种类和兼容身份 |
| `backup_import` | 同上 | BackupManifest；安全路径、停止服务锁、完整 core 校验 |
| `backup_verify` | `{path:string}` | true；完整解包并验证 SHA-256/完成记录/传输树，失败 reject，验证临时目录自动清理 |
| `system_open_path` | `{path:string}` | 保留旧签名，实际打开受控目录 |
| `system_bootstrap_password` | `{}` | SnowLuma 初始密码 string，增加安全路径和大小校验 |
| `config_preview_onebot` | `{document:{value:JSON}}` | 原 ConfigDiffPreview，尊重保存的状态指令开关 |

以下原有网络命令也共享新的自动登录/401 单次刷新：
`studio_list_plugins()`、`studio_list_knowledge()`、`studio_list_tasks()`、`studio_usage()`、
`chat_sessions()`、`chat_history({session})`、`chat_create_session({title})`、
`chat_delete_session({session})`、`chat_send({session,message})`、`chat_cancel({session})`。
旧成功返回结构不变；聊天 SSE 也只在收到 401、开始流式回复之前重试。

## 通用 AstrBot 代理对应的手机版真实 API

下列路径和字段来自手机版源码，使用 `studio_bot_request`，不需要新增前端专用 Rust 桩。
动态 path 段使用 encodeURIComponent；查询字段使用 URLSearchParams。

| 功能 | 实际路径与方法 | 关键字段 |
| --- | --- | --- |
| 模型列表/原始配置/测试 | GET `/api/config/provider/list?provider_type=chat_completion,embedding,rerank`、GET `/api/v1/providers/by-id?provider_id=...`、GET `/api/config/provider/check_one?id=...` | 详情 `provider`；列表 providers；检查结果 status/error |
| 模型增改删 | POST `/api/config/provider/new`、`/api/config/provider/update`、`/api/config/provider/delete` | 新建为原始配置；更新 `{id,config}`；删除 `{id}` |
| 插件市场/列表 | GET `/api/plugin/market_list`、`/api/plugin/get` | 市场可能是数组或名称到对象的映射；插件 name/activated/error/fail_reason |
| 插件安装/开关/卸载 | POST `/api/plugin/install`、`/api/plugin/on`、`/api/plugin/off`、`/api/plugin/uninstall` | 安装 `{url}`；其他 `{name}` |
| 插件配置 | GET `/api/v1/plugins/config?plugin_id=...`；PUT `/api/v1/plugins/config` | 返回 config/metadata；保存 `{plugin_id,config}` |
| 知识库 CRUD | GET `/api/kb/list?page_size=50`；POST `/api/kb/create`、`update`、`delete` | kb_id/kb_name/description/embedding_provider_id/rerank_provider_id |
| 文档分页/删除 | GET `/api/kb/document/list?kb_id=...&page=1&page_size=20`；POST `/api/kb/document/delete` | 删除 `{kb_id,doc_id}`；列表 total |
| 文档前 20 段 | GET `/api/kb/chunk/list?kb_id=...&doc_id=...&page_size=20` | content/text |
| URL 导入 | POST `/api/v1/knowledge-bases/{kb_id}/documents/import-url` | `{url}` |
| 绑定默认知识库 | GET/PUT `/api/v1/config-profiles/default` | 保留原 config，修改 kb_names 数组 |
| 定时任务 | GET/POST `/api/cron/jobs`；PATCH/DELETE `/api/cron/jobs/{job_id}` | name/enabled/cron_expression/run_once/run_at/session/note/timezone；兼容已有 payload |
| Profiles | GET/POST `/api/v1/config-profiles`；GET/PUT/PATCH/DELETE `/api/v1/config-profiles/{id}` | 新建/复制 `{name,config}`，重命名 PATCH `{name}`，编辑 PUT 完整 config |
| 工具开关 | GET `/api/v1/tools`；PATCH `/api/v1/tools/{name}/enabled` | `{enabled}` |
| 技能开关/删除 | GET `/api/v1/skills`；PATCH `/api/v1/skills/by-name`；DELETE `/api/v1/skills/by-name?skill_name=...` | PATCH `{skill_name,enabled}` |
| MCP | GET/POST `/api/v1/mcp/servers`；PUT/DELETE `/api/v1/mcp/servers/by-name`；PATCH `/api/v1/mcp/servers/enabled`；POST `/api/v1/mcp/servers/test` | 新建 `{name,config}`；编辑 `{server_name,config}`；测试 `{server_name}`；开关 `{server_name,enabled}`；删除 query server_name |
| 会话列表/开关 | GET `/api/session/list-all-with-status?page_size=50`；POST `/api/session/batch-update-service` | `{umos:[umo],session_enabled}` |
| 专属配置 | PUT/DELETE `/api/v1/config-routes/{umo}` | PUT `{config_id}` |
| 记录检索/详情 | GET `/api/conversation/list?page_size=50`；POST `/api/conversation/detail` | `{user_id,cid}`；真实 history 数组或 JSON 字符串 |
| 人设 CRUD | GET `/api/persona/list`；POST `/api/persona/create`、`update`、`delete` | persona_id/system_prompt/begin_dialogs；删除 `{persona_id}` |
| 统计 | GET `/api/stat/get` | message_count/platform_count/plugin_count/memory/running |

服务未启动、登录失效或业务错误都会 reject；前端应呈现错误并提供运行服务/本机账号入口。
本轮未修改 `desktop/ui/`；新能力的界面接入留给下一轮。

## 验证范围

本机执行 Python 单元测试与源码静态核对，未下载 Rust 工具链，未进行 Rust 编译。
Rust 新增测试覆盖路径编码/上传头校验、401 并发刷新、偏好配置映射、群聊允许名单、
角色卡收藏与备用开场、共享备份 QQ 范围；应由既有 Windows Desktop CI 执行。
Rustfmt 1.85.1、clippy 和 Rust 测试的最终机器结果以 GitHub Actions `windows-latest` 为准。
