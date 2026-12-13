import { version } from '../../package.json';
import { array, buildConfig, defaultModel, defaultOptions, evaluateRule, object, validateModel } from './config';
import { loadLibrary,download } from './files';
import { mockBotRequest,mockUpload,mockDefaultPersona,mockLegacy,previewSetPrefs,mockStartBot } from './mockBot';
import type { BackupManifest, CommandMap, EventMap, Json, JsonObject, Message, RuntimeSnapshot, Session, TavernItem, DesktopPrefs, TavernEntry, Snapshot } from './types';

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
mockStartBot(config);
function saveConfig(next:JsonObject) {
  config=structuredClone(next);
  const safe=structuredClone(config);
  if(Array.isArray(safe.provider_sources))safe.provider_sources=safe.provider_sources.map(value=>({...object(value),key:['demo-local-key'],custom_headers:{}}));
  if(Array.isArray(safe.provider))safe.provider=safe.provider.map(value=>{const provider={...object(value)};if(provider.key)provider.key=['demo-local-key'];if(provider.embedding_api_key)provider.embedding_api_key='demo-local-key';if(provider.rerank_api_key)provider.rerank_api_key='demo-local-key';if(provider.custom_headers)provider.custom_headers={};return provider;});
  persist('config',safe);
}
const onebotBridge=(document:JsonObject)=>array(document.platform).map(object).find(platform=>platform.type==='aiocqhttp'&&(platform.id==='qq'||platform.id==='napcat'));
let syncedBridge:JsonObject|undefined;
let activePersona = restore('persona', 'tavern-deepsea');
let sessions: Session[] = restore('sessions', [{ id: 'welcome', title: '和鲸鱼娘的第一段对话', updated: '刚刚' }]);
let histories: Record<string, Message[]> = restore('histories', { welcome: [{ id: 'hello', role: 'assistant', content: '嗨，欢迎回到鲸语。\n\n我是藏在深海图书馆里的鲸鱼娘。今天有什么想聊的，或者想一起完成的小事吗？' }] });
const streams = new Map<string, { requestId:string; timer: ReturnType<typeof setInterval>; text: string }>();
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

const manifest = (kind: 'portable' | 'shared'): BackupManifest => ({
  schema: kind === 'portable' ? 2 : 1, format: kind === 'portable' ? 'bigfish-portable-v2' : 'whaletalk-shared-v1', id: 'preview-20261210', createdAt: Date.now(), versions: { astrbot: '4.29.3', snowluma: '2.4.2', compatibilityKey: 'windows-1.9.7' }, scopes: ['astrbot', 'personas', 'memory'], qqSessionsIncluded: false, cachesExcluded: true,
  entries: [{ name: 'astrbot/data/cmd_config.json', kind: 'file', bytes: 4280, sha256: 'a'.repeat(64), executable: false, target: '' }, { name: 'astrbot/data/personas/whale.json', kind: 'file', bytes: 6032, sha256: 'b'.repeat(64), executable: false, target: '' }],
});
let desktopPrefs:DesktopPrefs=restore('prefs',{theme:'system',glass:true,minimize_to_tray:true,status_command_enabled:true,version_lock_enabled:true,companion_memory_enabled:true,companion_group_chat_enabled:false,segmented_reply_enabled:true,group_speaker_identity_enabled:true});
let autostart=restore('autostart',false);
let savedCards:TavernEntry[]=restore('cards',[]);const hiddenCards=new Set<string>(restore('hiddenCards',[]));
let snapshots:Snapshot[]=restore('snapshots',[]);
export async function mockInvoke<K extends keyof CommandMap>(name: K, args: CommandMap[K][0]): Promise<CommandMap[K][1]> {
  const a = args as Record<string, unknown> | undefined;
  let result: unknown;
  switch (name) {
    case 'studio_bot_request': {const r=args as CommandMap['studio_bot_request'][0];result=mockBotRequest(r.method,r.path,r.payload??undefined,config,saveConfig);break;}
    case 'studio_bot_upload': {const r=args as CommandMap['studio_bot_upload'][0];result=mockUpload(r.path,r.filePath,r.extraFields??{});break;}
    case 'studio_bot_login': if(!a?.username||!a?.password)throw new Error('请填写用户名和密码');result={authenticated:true,change_pwd_hint:false,password_upgrade_required:false};break;
    case 'studio_bot_initial_credentials': case 'studio_bot_reset_credentials': if(name==='studio_bot_reset_credentials'&&running)throw new Error('请先停止服务');result={username:'astrbot',password:'Preview-Initial-Password',change_pwd_hint:true};break;
    case 'studio_snowluma_request': {const r=args as CommandMap['studio_snowluma_request'][0];result=r.path==='/api/qq-list'?{success:true,list:running?[{uin:'208866001',online:true}]:[]}:mockBotRequest(r.method,r.path,r.payload??undefined,config,saveConfig);break;}
    case 'studio_tavern_library': {const builtin=(await loadLibrary()).filter(x=>!hiddenCards.has(x.id));result={schema:1,items:[...builtin.filter(x=>!savedCards.some(y=>y.id===x.id)),...savedCards]};break;}
    case 'studio_save_tavern_card': {const raw=(args as CommandMap['studio_save_tavern_card'][0]).card;const entry:TavernEntry='card' in raw?structuredClone(raw as TavernEntry):{card:structuredClone(raw)};entry.id??=`local-${crypto.randomUUID()}`;const data=entry.card.data as Record<string,unknown>|undefined;entry.name=String(data?.name??entry.card.name??entry.name??'角色');savedCards=[...savedCards.filter(x=>x.id!==entry.id),entry];persist('cards',savedCards);result=entry;break;}
    case 'studio_delete_tavern_card': savedCards=savedCards.filter(x=>x.id!==a?.id);hiddenCards.add(String(a?.id));persist('cards',savedCards);persist('hiddenCards',[...hiddenCards]);break;
    case 'studio_fish_letters_list': result={owner:String(Array.isArray(config.admins_id)?config.admins_id[0]??'':''),items:[],status:null};break;
    case 'studio_fish_discover': result={owner:String(Array.isArray(config.admins_id)?config.admins_id[0]??'':''),platform:a?.platform,items:[],history:[]};break;
    case 'system_get_prefs': result=desktopPrefs;break;
    case 'system_set_prefs': {const request=args as CommandMap['system_set_prefs'][0];desktopPrefs=structuredClone(request.prefs);persist('prefs',desktopPrefs);if(!request.deferApplication)previewSetPrefs(desktopPrefs.companion_memory_enabled,desktopPrefs.companion_group_chat_enabled);emit('system:prefs',desktopPrefs);result=desktopPrefs;break;}
    case 'system_autostart_get': result=autostart;break;
    case 'system_autostart_set': autostart=Boolean(a?.enabled);persist('autostart',autostart);result=autostart;break;
    case 'system_open_folder': result=String(a?.path);break;
    case 'system_open_external': {const url=new URL(String(a?.url));if(!['https:','http:'].includes(url.protocol))throw new Error('无效网址');window.open(url.href,'_blank','noopener,noreferrer');break;}
    case 'backup_export': {const r=args as CommandMap['backup_export'][0];if(running)throw new Error('请先停止服务');const m=manifest(r.kind);download(r.destination,JSON.stringify(m,null,2));result={path:r.destination,bytes:JSON.stringify(m).length,manifest:m};break;}
    case 'backup_list_snapshots': result={items:snapshots,rejected:[],retention:5};break;
    case 'backup_create_snapshot': {if(running)throw new Error('请先停止服务');const m=manifest('shared'),path=`C:\\WhaleTalk\\data\\backups\\snapshots\\${Date.now()}.zip`;snapshots=[{path,id:crypto.randomUUID(),createdAt:Date.now(),bytes:14592,automatic:true,manifest:m},...snapshots].slice(0,5);persist('snapshots',snapshots);result={path,bytes:14592,manifest:m};break;}
    case 'runtime_snapshot': case 'runtime_health_once': result = demoSnapshot(); break;
    case 'runtime_prepare': await pause(850); prepared = true; persist('prepared', true); log('manager', 'INFO 运行层校验通过，准备完成'); publish(); result = demoSnapshot(); break;
    case 'runtime_start': prepared = true; await pause(1100); if(!running){mockStartBot(config);syncedBridge=structuredClone(onebotBridge(config));} running = true; persist('prepared', true); log('astrbot', 'INFO 引擎就绪 · OneBot 6199 已连接'); log('qq', 'INFO QQ 208866001 已在线'); publish(); result = { snapshot: demoSnapshot(), message: '运行服务已启动' }; break;
    case 'runtime_stop': await pause(450); running = false; publish(); log('manager', 'INFO 运行服务已停止'); result = '运行服务已停止'; break;
    case 'runtime_restart': await pause(700); if(a?.service==='ASTRBOT')mockStartBot(config);if(a?.service==='SNOWLUMA')syncedBridge=structuredClone(onebotBridge(config));running = true; publish(); log('manager', `INFO ${String(a?.service)} 已重启`); result = { snapshot: demoSnapshot(), message: '服务已重启' }; break;
    case 'runtime_service_status': result = a?.service === 'ASTRBOT' ? demoSnapshot().astrbot : a?.service === 'SNOWLUMA' ? demoSnapshot().snowluma : { running }; break;
    case 'runtime_wake_qq': await pause(600); prepared = true; running = true; publish(); result = '演示 QQ 已登录 · 208866001'; break;
    case 'config_transaction': break;
    case 'config_read': result = { value: structuredClone(config),scope:'preview',model_revision:'preview' }; break;
    case 'config_write': saveConfig((args as CommandMap['config_write'][0]).document.value); log('manager', 'INFO 设置已保存'); break;
    case 'config_validate_model': validateModel((args as CommandMap['config_validate_model'][0]).request); await pause(650); break;
    case 'config_preview_reply_rule': result = evaluateRule((args as CommandMap['config_preview_reply_rule'][0]).request); break;
    case 'config_preview_onebot': {
      const next=onebotBridge((args as CommandMap['config_preview_onebot'][0]).document.value);
      if(!next){result={files:[]};break;}
      const fields=['id','enable','ws_reverse_port','ws_reverse_token'];
      const changes=fields.filter(key=>JSON.stringify(syncedBridge?.[key])!==JSON.stringify(next[key])).map(key=>({path:`/networks/wsClients/0/${key}`,before:key==='ws_reverse_token'?'[已隐藏]':syncedBridge?.[key]??null,after:key==='ws_reverse_token'?'[已隐藏]':next[key]??null}));
      result={files:changes.length?[{name:'onebot.json',created:!syncedBridge,changes}]:[]};break;
    }
    case 'chat_sessions': result = { status: 'ok', data: { sessions: sessions.map(s => ({ session_id: s.id, display_name: s.title, updated_at: s.updated,platform_id:'webchat',creator:'admin',is_group:false })) } }; break;
    case 'chat_history': result = { status: 'ok', data: { session:{session_id:String(a?.session),platform_id:'webchat',creator:'admin',is_group:false},history: (histories[String(a?.session)]??[]).map(m=>({id:m.id,stopped:m.stopped,content:{type:m.role==='user'?'user':'bot',message:[{type:'plain',text:m.content}]}})) } }; break;
    case 'chat_create_session': { const id = crypto.randomUUID(); sessions.unshift({ id, title: String(a?.title), updated: '刚刚' }); histories[id] = []; saveChats(); result = { status: 'ok', data: { session_id: id } }; break; }
    case 'chat_delete_session': sessions = sessions.filter(s => s.id !== a?.session); delete histories[String(a?.session)]; saveChats(); break;
    case 'chat_send': {
      const { session, message, requestId } = args as CommandMap['chat_send'][0];
      if (!message.trim() || message.length > 32000) throw new Error('消息不能为空且不得超过 32000 字符');
      if (streams.has(session)) throw new Error('此会话仍在生成回复');
      const list = histories[session] ??= [];
      list.push({ id: crypto.randomUUID(), role: 'user', content: message }, { id: crypto.randomUUID(), role: 'assistant', content: '' });
      const text = /代码|code|python/iu.test(message) ? '当然可以。我们从一个简单的小例子开始：\n\n```python\ndef greet(name: str) -> str:\n    return f"你好，{name}。今天也一起慢慢来。"\n\nprint(greet("鲸语"))\n```\n\n**试试看**，点击代码块右上角就能复制。如果你有具体的想法，我们还可以一起把它补充完整。' : `（把手边的书轻轻合上，向你这边靠近了一点）\n\n${message.includes('累') ? '辛苦啦。今天已经走了很远了，允许自己在这里停一停吧。' : '我在听。你刚才说的这件事，我想和你一起慢慢梳理。'}\n\n**我们可以从这里开始：**\n\n- 先把此刻最在意的一件事写下来。\n- 不用急着找到答案，先聊聊它为什么让你在意。\n- 如果愿意，我们一起想一个今天就能做到的小行动。\n\n海很大，故事也很长。你可以慢慢讲，我会在这里。`;
      let cursor = 0;
      const timer = setInterval(() => {
        const chunk = text.slice(cursor, cursor + 3); cursor += 3;
        list[list.length - 1].content += chunk;
        emit('chat:event', { session,requestId, data: { type: 'plain', data: chunk, streaming: true, chain_type: 'normal' } });
        if (cursor >= text.length) { clearInterval(timer); streams.delete(session); saveChats(); emit('chat:event', { session, requestId, data:{type:'end',modelReply:!message.startsWith('/')} }); emit('chat:event', { session,requestId, done: true, cancelled: false }); log('astrbot', 'INFO 本机对话生成完成'); }
      }, 32);
      streams.set(session, { requestId, timer, text }); result = { session, accepted: true, event: 'chat:event' }; saveChats(); break;
    }
    case 'chat_cancel': { const session = String(a?.session), stream = streams.get(session), requestId=String(a?.requestId); if(stream?.requestId!==requestId){result=false;break;} if (stream) { clearInterval(stream.timer); streams.delete(session); const last = histories[session]?.at(-1); if (last) last.stopped = true; saveChats(); } emit('chat:event', { session,requestId, done: true, cancelled: true }); result = !!stream; break; }
    case 'studio_builtin_personas': result = (await loadLibrary()).map(({ id, name, source }) => ({ id, name, source })); break;
    case 'studio_import_character': { const item = await card(String(a?.path)), d = item.card.data; result = { persona_id: item.id, system_prompt: [d.description, d.personality, d.scenario, d.system_prompt].filter(Boolean).join('\n\n'), begin_dialogs: ['assistant', d.first_mes] }; break; }
    case 'studio_preview_character': { const item = await card(String(a?.path)); result = { personaId: item.id, opening: item.card.data.first_mes, promptLength: item.card.data.description.length + item.card.data.personality.length }; break; }
    case 'studio_apply_persona': {const items=[...(await loadLibrary()),...savedCards];const entry=items.find(x=>x.id===a?.id);const d=entry?(entry.card.data??entry.card) as Record<string,unknown>:undefined;const id=String(d?.name??a?.id);if(d){mockBotRequest('POST','/api/persona/update',{persona_id:id,system_prompt:[d.description,d.personality,d.scenario,d.system_prompt].filter(Boolean).join('\n\n'),begin_dialogs:['assistant',String(d.first_mes??'')]},config,saveConfig);}mockDefaultPersona(id,config,saveConfig);activePersona=id;persist('persona',activePersona);break;}
    case 'studio_export_persona': result=String(a?.destination);break;
    case 'studio_list_plugins': result = { status: 'ok', data: { plugins: mockLegacy('plugins') } }; break;
    case 'studio_list_knowledge': result = { status: 'ok', data: { items: mockLegacy('kb') } }; break;
    case 'studio_list_tasks': result = { status: 'ok', data: { jobs: mockLegacy('jobs') } }; break;
    case 'studio_usage': result = { status: 'ok', data: { requests: 128, tokens: 48620, input: 32410, output: 16210, daily: [22, 38, 31, 49, 27, 61, 45], models: [{ name: 'deepseek-chat', requests: 104, tokens: 40120 }, { name: 'qwen-plus', requests: 24, tokens: 8500 }] } }; break;
    case 'backup_verify': result = !!a?.path; break;
    case 'backup_preview': case 'backup_import': await pause(350); result = manifest((args as CommandMap['backup_preview'][0]).request.kind); break;
    case 'system_log_tail': { const request = (args as CommandMap['system_log_tail'][0]).request; result = { ...request, text: (logs[request.service] ?? []).slice(-request.lines).join('\n') }; break; }
    case 'system_storage': result = { root: 'C:\\WhaleTalk\\data', portable: true, runtimeBytes: 1503238554, persistentBytes: 82412216, logBytes: 4194304, backupBytes: 62914560, totalBytes: 1652759634, files: 1628 }; break;
    case 'system_open_path': result = String(a?.path); break;
    case 'system_update_check': await pause(600); result = { current: version, available: false, release: null }; break;
    case 'system_bootstrap_password': result = 'WhaleTalk-Demo-Only-2026'; break;
    case 'diagnostics_export': await pause(400); result = String(a?.destination); break;
    default: { const exhaustive: never = name; throw new Error(`未实现命令 ${exhaustive}`); }
  }
  return result as CommandMap[K][1];
}
