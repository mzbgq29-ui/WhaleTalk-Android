import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import { listen as tauriListen } from '@tauri-apps/api/event';
import type { CommandMap, EventMap } from './types';

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

/** No native failure ever silently falls back to demo data. */
export async function command<K extends keyof CommandMap>(name: K, ...args: CommandMap[K][0] extends undefined ? [] : [CommandMap[K][0]]): Promise<CommandMap[K][1]> {
  if (isTauri) return tauriInvoke<CommandMap[K][1]>(name, args[0] as Record<string, unknown> | undefined);
  const { mockInvoke } = await import('./mock');
  return mockInvoke(name, args[0]);
}

export async function subscribe<K extends keyof EventMap>(name: K, handler: (payload: EventMap[K]) => void): Promise<() => void> {
  if (isTauri) return tauriListen<EventMap[K]>(name, event => handler(event.payload));
  const { mockListen } = await import('./mock');
  return mockListen(name, handler);
}

// Named exports make every registered host command discoverable at its call site.
export const api = {
  studio_bot_request: (method: CommandMap['studio_bot_request'][0]['method'], path: string, payload?: CommandMap['studio_bot_request'][0]['payload']) => command('studio_bot_request', {method, path, payload}),
  studio_bot_upload: (path: string, filePath: string, extraFields: Record<string,string> = {}, fieldName = 'file') => command('studio_bot_upload', {path, filePath, fieldName, extraFields}),
  studio_bot_login: (username: string, password: string, code?: string) => command('studio_bot_login', {username, password, code}),
  studio_bot_initial_credentials: () => command('studio_bot_initial_credentials'), studio_bot_reset_credentials: () => command('studio_bot_reset_credentials'),
  studio_snowluma_request: (method: CommandMap['studio_snowluma_request'][0]['method'], path: string, payload?: CommandMap['studio_snowluma_request'][0]['payload']) => command('studio_snowluma_request', {method, path, payload}),
  studio_tavern_library: () => command('studio_tavern_library'),
  studio_save_tavern_card: (card: CommandMap['studio_save_tavern_card'][0]['card']) => command('studio_save_tavern_card', {card}),
  studio_delete_tavern_card: (id: string) => command('studio_delete_tavern_card', {id}),
  studio_fish_letters_list: () => command('studio_fish_letters_list'), studio_fish_discover: (platform: 'bilibili' | 'douyin') => command('studio_fish_discover', {platform}),
  backup_export: (kind: 'portable' | 'shared', destination: string) => command('backup_export', {kind, destination}),
  backup_list_snapshots: () => command('backup_list_snapshots'), backup_create_snapshot: () => command('backup_create_snapshot'),
  system_get_prefs: () => command('system_get_prefs'), system_set_prefs: (prefs: CommandMap['system_set_prefs'][0]['prefs'], deferApplication = false) => command('system_set_prefs', {prefs, deferApplication}),
  system_autostart_get: () => command('system_autostart_get'), system_autostart_set: (enabled: boolean) => command('system_autostart_set', {enabled}),
  system_open_folder: (path: string) => command('system_open_folder', {path}), system_open_external: (url: string) => command('system_open_external', {url}),
  runtime_snapshot: () => command('runtime_snapshot'), runtime_prepare: () => command('runtime_prepare'),
  runtime_start: () => command('runtime_start'), runtime_stop: () => command('runtime_stop'),
  runtime_restart: (service: CommandMap['runtime_restart'][0]['service']) => command('runtime_restart', { service }),
  runtime_service_status: (service: CommandMap['runtime_service_status'][0]['service']) => command('runtime_service_status', { service }),
  runtime_wake_qq: () => command('runtime_wake_qq'), runtime_health_once: () => command('runtime_health_once'),
  config_transaction: (action:'begin'|'confirm',base:CommandMap['config_transaction'][0]['base']={},target:CommandMap['config_transaction'][0]['target']={}) => command('config_transaction',{action,base,target}),
  config_read: () => command('config_read'), config_write: (document: CommandMap['config_write'][0]['document']) => command('config_write', { document }),
  config_preview_onebot: (document: CommandMap['config_preview_onebot'][0]['document']) => command('config_preview_onebot', { document }),
  config_validate_model: (request: CommandMap['config_validate_model'][0]['request']) => command('config_validate_model', { request }),
  config_preview_reply_rule: (request: CommandMap['config_preview_reply_rule'][0]['request']) => command('config_preview_reply_rule', { request }),
  chat_sessions: () => command('chat_sessions'), chat_history: (session: string) => command('chat_history', { session }),
  chat_create_session: (title: string) => command('chat_create_session', { title }), chat_delete_session: (session: string) => command('chat_delete_session', { session }),
  chat_send: (session: string, message: string, requestId:string) => command('chat_send', { session, message, requestId }), chat_cancel: (session: string,requestId:string) => command('chat_cancel', { session,requestId }),
  studio_builtin_personas: () => command('studio_builtin_personas'), studio_import_character: (path: string) => command('studio_import_character', { path }),
  studio_preview_character: (path: string) => command('studio_preview_character', { path }), studio_apply_persona: (id: string) => command('studio_apply_persona', { id }),
  studio_export_persona: (id: string, destination: string) => command('studio_export_persona', { id, destination }),
  studio_list_plugins: () => command('studio_list_plugins'), studio_list_knowledge: () => command('studio_list_knowledge'),
  studio_list_tasks: () => command('studio_list_tasks'), studio_usage: () => command('studio_usage'),
  backup_preview: (request: CommandMap['backup_preview'][0]['request']) => command('backup_preview', { request }),
  backup_import: (request: CommandMap['backup_import'][0]['request']) => command('backup_import', { request }), backup_verify: (path: string) => command('backup_verify', { path }),
  system_log_tail: (request: CommandMap['system_log_tail'][0]['request']) => command('system_log_tail', { request }), system_storage: () => command('system_storage'),
  system_open_path: (path: string) => command('system_open_path', { path }), system_update_check: () => command('system_update_check'),
  system_bootstrap_password: () => command('system_bootstrap_password'), diagnostics_export: (destination: string) => command('diagnostics_export', { destination }),
};
