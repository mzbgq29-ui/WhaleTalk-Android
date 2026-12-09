import { buildConfig, defaultModel, defaultOptions, evaluateRule, validateModel } from './config';
import { loadLibrary } from './files';
import type { BackupManifest, CommandMap, EventMap, Json, JsonObject, Message, RuntimeSnapshot, Session, TavernItem } from './types';

const listeners = new Map<string, Set<(payload: never) => void>>();
export function mockListen<K extends keyof EventMap>(name: K, handler: (payload: EventMap[K]) => void): () => void {
  const set = listeners.get(name) ?? new Set(); listeners.set(name, set); set.add(handler as (payload: never) => void);
  return () => { set.delete(handler as (payload: never) => void); };
}
function emit<K extends keyof EventMap>(name: K, payload: EventMap[K]) { listeners.get(name)?.forEach(fn => fn(structuredClone(payload) as never)); }
function restore<T>(key: string, fallback: T): T { try { return JSON.parse(localStorage.getItem(`whaletalk-demo-${key}`) ?? 'null') as T ?? fallback; } catch { return fallback; } }
function persist(key: string, value: unknown) { try { localStorage.setItem(`whaletalk-demo-${key}`, JSON.stringify(value)); } catch { /* Private mode / quota: continue in memory. */ } }
const pause = (ms = 220) => new Promise<void>(resolve => setTimeout(resolve, ms));
let prepared = restore('prepared', false), running = false;
let config: JsonObject = restore('config', buildConfig({}, { ...defaultModel, owner: '100001', key: 'demo-local-key', friends: '100002', groups: '123456789', options: defaultOptions }));
let activePersona = restore('persona', 'tavern-deepsea');
let sessions: Session[] = restore('sessions', [{ id: 'welcome', title: '和鲸鱼娘的第一段对话', updated: '刚刚' }]);
let histories: Record<string, Message[]> = restore('histories', { welcome: [{ id: 'hello', role: 'assistant', content: '嗨，欢迎回到鲸语。\n\n我是藏在深海图书馆里的鲸鱼娘。今天有什么想聊的，或者想一起完成的小事吗？' }] });
const streams = new Map<string, { timer: ReturnType<typeof setInterval>; text: string }>();
const imported = new Map<string, TavernItem>();
const logs: Record<string, string[]> = {
  manager: ['10:08:21 INFO 鲸语 Windows 管理器已就绪', '10:08:21 INFO 加载独立数据目录，账号数据隔离完成', '10:08:22 INFO 凭据已脱敏：api_key=[已隐藏]'],
  astrbot: ['10:08:22 INFO AstrBot 4.29.3 配置载入完成', '10:08:23 INFO Memory Companion · 本地记忆检索已就绪'],
  snowluma: ['10:08:23 INFO SnowLuma 2.4.2 WebUI: http://127.0.0.1:5099', '10:08:24 INFO OneBot reverse WS configured'],
  qq: ['10:08:23 INFO Windows NTQQ · 独立账号目录', '10:08:24 INFO 版本锁定守护已启用'],
};
function log(service: string, text: string) {
  const line = `${new Date().toLocaleTimeString('zh-CN', { hour12: false })} ${text}`;
  (logs[service] ??= []).push(line); logs[service] = logs[service].slice(-400);
  emit('log:line', { service, text: line });
}
export function demoSnapshot(): RuntimeSnapshot {
  return {
    astrbot: { version: '4.29.3', prepared, running, ready: running, observation: null, configPath: 'C:\\WhaleTalk\\data\\persistent\\astrbot\\data\\cmd_config.json' },
    snowluma: { version: '2.4.2', prepared, running, qq: running ? 'ONLINE' : 'LOGGED_OUT', account: running ? '208866001' : null, versionLock: true, webui: 'http://127.0.0.1:5099' },
    metrics: { runningProcesses: running ? 3 : 0, processIds: running ? [18420, 18624, 19108] : [] },
    services: (['ASTRBOT', 'SNOWLUMA', 'QQ'] as const).map(id => ({ id, desiredRunning: running, process: running ? 'RUNNING' : 'STOPPED', health: running ? 'AVAILABLE' : 'UNKNOWN', qq: running ? 'ONLINE' : 'LOGGED_OUT', oneBot: running ? 'CONNECTED' : 'UNKNOWN', checkedAtMillis: Date.now(), detail: '', processGeneration: 1, history: { lastAnomaly: null, lastRecovery: null } })),
  };
}
function publish() { emit('runtime:state', demoSnapshot()); }
function saveChats() { persist('sessions', sessions); persist('histories', histories); }
async function card(path: string) { const item = imported.get(path) ?? (await loadLibrary()).find(x => x.id === path); if (!item) throw new Error('请先选择一张角色卡'); return item; }
export function registerDemoCard(item: TavernItem): string { imported.set(item.id, item); return item.id; }
export function getDemoPersona() { return activePersona; }
export function mutateDemo(collection: 'plugins' | 'knowledge' | 'tasks', rows: Json[]) { persist(collection, rows); }

const plugins: Json[] = [
  { name: 'Memory Companion', id: 'astrbot_plugin_memory_companion', desc: '记住相处的细节，让每次对话自然接续。', version: '1.6.0', enabled: true, author: '鲸语内置' },
  { name: 'Group Chat Plus', id: 'astrbot_plugin_group_chat_plus', desc: '读懂群聊语境，在合适的时刻加入话题。', version: '2.1.0', enabled: false, author: '鲸语内置' },
  { name: '鱼鱼工作台', id: 'whaletalk_workbench', desc: '热门发现、鱼鱼来信与每日话题。', version: '1.9.7', enabled: true, author: 'WhaleTalk' },
];
const knowledge: Json[] = [{ id: 'kb-welcome', name: '鲸语使用指南', documents: 3, chunks: 18, content: '鲸语将云端模型、AstrBot 思考引擎和 SnowLuma 托管 QQ 连接在一起。\n\n配置模型后，准备运行层并登录独立托管 QQ。\n\n回复规则决定哪些好友或群聊能够唤醒鲸语。', bound: true }];
const tasks: Json[] = [{ id: 'morning', name: '早安问候', cron: '0 8 * * *', message: '早安，新的一天也一起慢慢来。', enabled: true, next: '明天 08:00' }, { id: 'weekly', name: '周末回顾', cron: '0 20 * * 0', message: '这周有什么值得记住的小事？', enabled: false, next: '周日 20:00' }];
const manifest = (kind: 'portable' | 'shared'): BackupManifest => ({
  schema: kind === 'portable' ? 2 : 1, format: kind === 'portable' ? 'bigfish-portable-v2' : 'whaletalk-shared-v1', id: 'preview-20261210', createdAt: Date.now(), versions: { astrbot: '4.29.3', snowluma: '2.4.2', compatibilityKey: 'windows-1.9.7' }, scopes: ['astrbot', 'personas', 'memory'], qqSessionsIncluded: false, cachesExcluded: true,
  entries: [{ name: 'astrbot/data/cmd_config.json', kind: 'file', bytes: 4280, sha256: 'a'.repeat(64), executable: false, target: '' }, { name: 'astrbot/data/personas/whale.json', kind: 'file', bytes: 6032, sha256: 'b'.repeat(64), executable: false, target: '' }],
});
export async function mockInvoke<K extends keyof CommandMap>(name: K, args: CommandMap[K][0]): Promise<CommandMap[K][1]> {
  const a = args as Record<string, unknown> | undefined;
  let result: unknown;
  switch (name) {
    case 'runtime_snapshot': case 'runtime_health_once': result = demoSnapshot(); break;
    case 'runtime_prepare': await pause(850); prepared = true; persist('prepared', true); log('manager', 'INFO 运行层校验通过，准备完成'); publish(); result = demoSnapshot(); break;
    case 'runtime_start': prepared = true; await pause(1100); running = true; persist('prepared', true); log('astrbot', 'INFO 引擎就绪 · OneBot 6199 已连接'); log('qq', 'INFO QQ 208866001 已在线'); publish(); result = { snapshot: demoSnapshot(), message: '运行服务已启动' }; break;
    case 'runtime_stop': await pause(450); running = false; publish(); log('manager', 'INFO 运行服务已停止'); result = '运行服务已停止'; break;
    case 'runtime_restart': await pause(700); running = true; publish(); log('manager', `INFO ${String(a?.service)} 已重启`); result = { snapshot: demoSnapshot(), message: '服务已重启' }; break;
    case 'runtime_service_status': result = a?.service === 'ASTRBOT' ? demoSnapshot().astrbot : a?.service === 'SNOWLUMA' ? demoSnapshot().snowluma : { running }; break;
    case 'runtime_wake_qq': await pause(600); prepared = true; running = true; publish(); result = '演示 QQ 已登录 · 208866001'; break;
    case 'config_read': result = { value: structuredClone(config) }; break;
    case 'config_write': config = structuredClone((args as CommandMap['config_write'][0]).document.value); { const safe = structuredClone(config); if (Array.isArray(safe.provider_sources)) safe.provider_sources = safe.provider_sources.map(x => ({ ...(x as JsonObject), key: ['demo-local-key'], custom_headers: {} })); persist('config', safe); } log('manager', 'INFO 设置已保存'); break;
    case 'config_validate_model': validateModel((args as CommandMap['config_validate_model'][0]).request); await pause(650); break;
    case 'config_preview_reply_rule': result = evaluateRule((args as CommandMap['config_preview_reply_rule'][0]).request); break;
    case 'config_preview_onebot': result = { files: [{ name: 'onebot.json', created: false, changes: [{ path: '/ws/uri', before: null, after: 'ws://127.0.0.1:6199/ws' }] }] }; break;
    case 'chat_sessions': result = { status: 'ok', data: { sessions: sessions.map(s => ({ session_id: s.id, display_name: s.title, updated_at: s.updated })) } }; break;
    case 'chat_history': result = { status: 'ok', data: { history: histories[String(a?.session)] ?? [] } }; break;
    case 'chat_create_session': { const id = crypto.randomUUID(); sessions.unshift({ id, title: String(a?.title), updated: '刚刚' }); histories[id] = []; saveChats(); result = { status: 'ok', data: { session_id: id } }; break; }
    case 'chat_delete_session': sessions = sessions.filter(s => s.id !== a?.session); delete histories[String(a?.session)]; saveChats(); break;
    case 'chat_send': {
      const { session, message } = args as CommandMap['chat_send'][0];
      if (!message.trim() || message.length > 32000) throw new Error('消息不能为空且不得超过 32000 字符');
      if (streams.has(session)) throw new Error('此会话仍在生成回复');
      const list = histories[session] ??= [];
      list.push({ id: crypto.randomUUID(), role: 'user', content: message }, { id: crypto.randomUUID(), role: 'assistant', content: '' });
      const text = /代码|code|python/iu.test(message) ? '当然可以。我们从一个简单的小例子开始：\n\n```python\ndef greet(name: str) -> str:\n    return f"你好，{name}。今天也一起慢慢来。"\n\nprint(greet("鲸语"))\n```\n\n**试试看**，点击代码块右上角就能复制。如果你有具体的想法，我们还可以一起把它补充完整。' : `（把手边的书轻轻合上，向你这边靠近了一点）\n\n${message.includes('累') ? '辛苦啦。今天已经走了很远了，允许自己在这里停一停吧。' : '我在听。你刚才说的这件事，我想和你一起慢慢梳理。'}\n\n**我们可以从这里开始：**\n\n- 先把此刻最在意的一件事写下来。\n- 不用急着找到答案，先聊聊它为什么让你在意。\n- 如果愿意，我们一起想一个今天就能做到的小行动。\n\n海很大，故事也很长。你可以慢慢讲，我会在这里。`;
      let cursor = 0;
      const timer = setInterval(() => {
        const chunk = text.slice(cursor, cursor + 3); cursor += 3;
        list[list.length - 1].content += chunk;
        emit('chat:event', { session, data: { type: 'plain', data: chunk, streaming: true, chain_type: 'normal' } });
        if (cursor >= text.length) { clearInterval(timer); streams.delete(session); saveChats(); emit('chat:event', { session, done: true, cancelled: false }); log('astrbot', 'INFO 本机对话生成完成'); }
      }, 32);
      streams.set(session, { timer, text }); result = { session, accepted: true, event: 'chat:event' }; saveChats(); break;
    }
    case 'chat_cancel': { const session = String(a?.session), stream = streams.get(session); if (stream) { clearInterval(stream.timer); streams.delete(session); const last = histories[session]?.at(-1); if (last) last.stopped = true; saveChats(); } emit('chat:event', { session, done: true, cancelled: true }); result = !!stream; break; }
    case 'studio_builtin_personas': result = (await loadLibrary()).map(({ id, name, source }) => ({ id, name, source })); break;
    case 'studio_import_character': { const item = await card(String(a?.path)), d = item.card.data; result = { persona_id: item.id, system_prompt: [d.description, d.personality, d.scenario, d.system_prompt].filter(Boolean).join('\n\n'), begin_dialogs: ['assistant', d.first_mes] }; break; }
    case 'studio_preview_character': { const item = await card(String(a?.path)); result = { personaId: item.id, opening: item.card.data.first_mes, promptLength: item.card.data.description.length + item.card.data.personality.length }; break; }
    case 'studio_apply_persona': activePersona = String(a?.id); persist('persona', activePersona); break;
    case 'studio_export_persona': result = String(a?.destination); break;
    case 'studio_list_plugins': result = { status: 'ok', data: { plugins: restore('plugins', plugins) } }; break;
    case 'studio_list_knowledge': result = { status: 'ok', data: { items: restore('knowledge', knowledge) } }; break;
    case 'studio_list_tasks': result = { status: 'ok', data: { jobs: restore('tasks', tasks) } }; break;
    case 'studio_usage': result = { status: 'ok', data: { requests: 128, tokens: 48620, input: 32410, output: 16210, daily: [22, 38, 31, 49, 27, 61, 45], models: [{ name: 'deepseek-chat', requests: 104, tokens: 40120 }, { name: 'qwen-plus', requests: 24, tokens: 8500 }] } }; break;
    case 'backup_verify': result = !!a?.path; break;
    case 'backup_preview': case 'backup_import': await pause(350); result = manifest((args as CommandMap['backup_preview'][0]).request.kind); break;
    case 'system_log_tail': { const request = (args as CommandMap['system_log_tail'][0]).request; result = { ...request, text: (logs[request.service] ?? []).slice(-request.lines).join('\n') }; break; }
    case 'system_storage': result = { root: 'C:\\WhaleTalk\\data', portable: true, runtimeBytes: 1503238554, persistentBytes: 82412216, logBytes: 4194304, backupBytes: 62914560, totalBytes: 1652759634, files: 1628 }; break;
    case 'system_open_path': result = String(a?.path); break;
    case 'system_update_check': await pause(600); result = { current: '1.9.7', available: false, release: null }; break;
    case 'system_bootstrap_password': result = 'WhaleTalk-Demo-Only-2026'; break;
    case 'diagnostics_export': await pause(400); result = String(a?.destination); break;
    default: { const exhaustive: never = name; throw new Error(`未实现命令 ${exhaustive}`); }
  }
  return result as CommandMap[K][1];
}
