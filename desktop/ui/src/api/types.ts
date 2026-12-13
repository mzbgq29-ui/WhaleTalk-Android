/** Wire DTOs mirror serde field names, including the intentionally snake_case ImportResult. */
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type JsonObject = { [key: string]: Json };
export type ServiceId = 'ASTRBOT' | 'SNOWLUMA' | 'QQ';
export type QqState = 'UNKNOWN' | 'LOGGED_OUT' | 'ONLINE' | 'OFFLINE' | 'VERIFICATION_REQUIRED';
export interface ServiceStatus {
  id: ServiceId; desiredRunning: boolean;
  process: 'STOPPED' | 'STARTING' | 'RUNNING' | 'STOPPING' | 'CRASHED';
  health: 'UNKNOWN' | 'WAITING' | 'AVAILABLE' | 'RECHECKING' | 'UNRESPONSIVE' | 'DISABLED';
  qq: QqState; oneBot: 'UNKNOWN' | 'UNCONFIGURED' | 'CONNECTING' | 'CONNECTED' | 'DISCONNECTED';
  checkedAtMillis: number | null; detail: string; processGeneration: number;
  history: { lastAnomaly: { atMillis: number; summary: string } | null; lastRecovery: { atMillis: number; summary: string } | null };
}
export interface RuntimeSnapshot {
  astrbot: { version: string; prepared: boolean; running: boolean; ready: boolean; configPath: string;
    observation: { schema: number; nonce: string; migration: string; version: string; logPolicy: string; restartPolicy: string; runtimePatches: Record<string, string>; launchId: string } | null };
  snowluma: { version: string; prepared: boolean; running: boolean; qq: QqState; account: string | null; versionLock: boolean; webui: string };
  metrics: { runningProcesses: number; processIds: number[] };
  services: ServiceStatus[];
}
export interface RuntimeActionResult { snapshot: RuntimeSnapshot; message: string }
export interface BigFishOptions {
  mode: 'LIGHT' | 'BALANCED' | 'LONG'; wakeWord: string; friendNeedsWake: boolean;
  groupMentionOnly: boolean; replyWithQuote: boolean; replyWithMention: boolean; vision: boolean; groupMemberIdentity: boolean;
}
export interface ModelConfigRequest {
  owner: string; endpoint: string; model: string; key: string; friends: string; groups: string;
  options: BigFishOptions; customHeaders: [string, string][];
}
export interface ConfigDocument { value: JsonObject; revision?: string; pending?: boolean; scope?: string; model_revision?: string }
export interface ConfigDiffPreview { files: { name: string; created: boolean; changes: { path: string; before: Json | null; after: Json | null }[] }[] }
export interface ReplyRuleRequest {
  owner: string; friends: string; groups: string; options: BigFishOptions;
  recipient: string; group: boolean; mentionsBot: boolean; message: string;
}
export type ReplyRuleResult = 'ALLOWED' | 'NOT_ALLOWED' | 'NOT_AWAKENED';
export interface PersonaSummary { id: string; name: string; source: string }
export interface ImportResult { persona_id: string; system_prompt: string; begin_dialogs: string[] }
export interface CharacterPreview { personaId: string; opening: string | null; promptLength: number }
export interface BackupRequest { archive: string; destination: string; kind: 'portable' | 'shared' }
export interface BackupEntry { name: string; kind: 'file' | 'directory' | 'symlink'; bytes: number; sha256: string; executable: boolean; target: string }
export interface BackupManifest {
  schema: 1 | 2; format: 'whaletalk-shared-v1' | 'bigfish-portable-v2'; id: string; createdAt: number; versions: Record<string, string>;
  scopes: string[]; qqSessionsIncluded: boolean; cachesExcluded?: boolean; automatic?: boolean; entries: BackupEntry[];
}
export interface LogTail { service: string; lines: number; text: string }
export interface StorageStats { root: string; portable: boolean; runtimeBytes: number; persistentBytes: number; logBytes: number; backupBytes: number; totalBytes: number; files: number }
export interface UpdateResult { current: string; available: boolean; release: { tag_name: string; name: string; html_url: string; body: string } | null }
export interface ChatEvent { session: string; requestId: string; data?: Json; error?: string; done?: boolean; cancelled?: boolean }
export interface LogEvent { service: string; stream?: string; text: string }
export interface EventMap { 'system:prefs': DesktopPrefs; 'runtime:state': RuntimeSnapshot; 'chat:event': ChatEvent; 'log:line': LogEvent; 'runtime:log': LogEvent; 'runtime:recovery': { service: string; success: boolean; attempt: number } }

/** serde_json::Value endpoints deliberately stay Json; adapters validate their envelopes. */
export interface DesktopPrefs {
  theme: 'system' | 'light' | 'dark'; glass: boolean; minimize_to_tray: boolean;
  status_command_enabled: boolean; version_lock_enabled: boolean; companion_memory_enabled: boolean;
  companion_group_chat_enabled: boolean; segmented_reply_enabled: boolean; group_speaker_identity_enabled: boolean;
}
export interface TavernEntry { id?: string; name?: string; card: Record<string, unknown>; favorite?: boolean; selected_greeting?: number; source?: string; description?: string; tags?: string[]; [metadata: string]: unknown }
export interface FishLetter { schema: 1 | 2; id: string; owner: string; platform: 'bilibili' | 'douyin'; contentType?: 'video' | 'hot_topic'; contentId?: string; videoId?: string; topicId?: string; url: string; title: string; author: string; body: string; createdAtMs: number; thumbnail: boolean; thumbnailPath?: string; visual: string; delivery: string }
export interface WorkbenchStatus { id: string; state: string; letterOwner?: string; updatedAtMs: number }
export interface BackupExport { path: string; bytes: number; manifest: BackupManifest }
export interface Snapshot { path: string; id: string; createdAt: number; bytes: number; automatic: boolean; manifest: BackupManifest }
export interface Credentials { username: string; password: string; change_pwd_hint: true }
export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';
export interface CommandMap {
  studio_bot_request: [{method: HttpMethod; path: string; payload?: Json | null}, Json];
  studio_bot_upload: [{path: string; filePath: string; fieldName?: string | null; extraFields?: Record<string,string> | null}, Json];
  studio_bot_login: [{username: string; password: string; code?: string | null}, {authenticated: true; change_pwd_hint: boolean; password_upgrade_required: boolean}];
  studio_bot_initial_credentials: [undefined, Credentials];
  studio_bot_reset_credentials: [undefined, Credentials];
  studio_snowluma_request: [{method: HttpMethod; path: string; payload?: Json | null}, Json];
  studio_tavern_library: [undefined, {schema: 1; items: TavernEntry[]}];
  studio_save_tavern_card: [{card: TavernEntry | Record<string, unknown>}, TavernEntry];
  studio_delete_tavern_card: [{id: string}, void];
  studio_fish_letters_list: [undefined, {owner: string; items: FishLetter[]; status: WorkbenchStatus | null}];
  studio_fish_discover: [{platform: 'bilibili' | 'douyin'}, {owner: string; platform: string; items: Json[]; history: string[]}];
  backup_export: [{kind: 'portable' | 'shared'; destination: string}, BackupExport];
  backup_list_snapshots: [undefined, {items: Snapshot[]; rejected: {path: string; error: string}[]; retention: 5}];
  backup_create_snapshot: [undefined, BackupExport];
  system_get_prefs: [undefined, DesktopPrefs];
  system_set_prefs: [{prefs: DesktopPrefs; deferApplication?: boolean}, DesktopPrefs];
  system_autostart_get: [undefined, boolean];
  system_autostart_set: [{enabled: boolean}, boolean];
  system_open_folder: [{path: string}, string];
  system_open_external: [{url: string}, void];
  runtime_snapshot: [undefined, RuntimeSnapshot];
  runtime_prepare: [undefined, RuntimeSnapshot];
  runtime_start: [undefined, RuntimeActionResult];
  runtime_stop: [undefined, string];
  runtime_restart: [{ service: ServiceId }, RuntimeActionResult];
  runtime_service_status: [{ service: ServiceId }, Json];
  runtime_wake_qq: [undefined, string];
  runtime_health_once: [undefined, RuntimeSnapshot];
  config_read: [undefined, ConfigDocument];
  config_transaction: [{action:'begin'|'confirm'; base:JsonObject; target:JsonObject},void];
  config_write: [{ document: ConfigDocument }, void];
  config_preview_onebot: [{ document: ConfigDocument }, ConfigDiffPreview];
  config_validate_model: [{ request: ModelConfigRequest }, void];
  config_preview_reply_rule: [{ request: ReplyRuleRequest }, ReplyRuleResult];
  chat_sessions: [undefined, Json];
  chat_history: [{ session: string }, Json];
  chat_create_session: [{ title: string }, Json];
  chat_delete_session: [{ session: string }, void];
  chat_send: [{ session: string; message: string; requestId:string }, { session: string; accepted: boolean; event: string }];
  chat_cancel: [{ session: string; requestId:string }, boolean];
  studio_builtin_personas: [undefined, PersonaSummary[]];
  studio_import_character: [{ path: string }, ImportResult];
  studio_preview_character: [{ path: string }, CharacterPreview];
  studio_apply_persona: [{ id: string }, void];
  studio_export_persona: [{ id: string; destination: string }, string];
  studio_list_plugins: [undefined, Json];
  studio_list_knowledge: [undefined, Json];
  studio_list_tasks: [undefined, Json];
  studio_usage: [undefined, Json];
  backup_preview: [{ request: BackupRequest }, BackupManifest];
  backup_import: [{ request: BackupRequest }, BackupManifest];
  backup_verify: [{ path: string }, boolean];
  system_log_tail: [{ request: LogTail }, LogTail];
  system_storage: [undefined, StorageStats];
  system_open_path: [{ path: string }, string];
  system_update_check: [undefined, UpdateResult];
  system_bootstrap_password: [undefined, string];
  diagnostics_export: [{ destination: string }, string];
}
export interface CharacterData {
  name: string; description: string; personality: string; scenario: string; first_mes: string;
  mes_example?: string; system_prompt?: string; alternate_greetings?: string[];
  character_book?: { entries?: { keys?: string[]; content?: string; enabled?: boolean }[] };
  tags?: string[];
}
export interface TavernItem { id: string; name: string; description: string; tags: string[]; source: string; license: string; sourceUrl?: string; card: { spec?: string; spec_version?: string; data: CharacterData } }
export interface Session { id: string; title: string; updated: string; preview?: string; profile?: string; persona?: string; umo?: string }
export interface Message { id: string; role: 'user' | 'assistant'; content: string; stopped?: boolean }
