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
  runtime_snapshot: () => command('runtime_snapshot'), runtime_prepare: () => command('runtime_prepare'),
  runtime_start: () => command('runtime_start'), runtime_stop: () => command('runtime_stop'),
  runtime_restart: (service: CommandMap['runtime_restart'][0]['service']) => command('runtime_restart', { service }),
  runtime_service_status: (service: CommandMap['runtime_service_status'][0]['service']) => command('runtime_service_status', { service }),
  runtime_wake_qq: () => command('runtime_wake_qq'), runtime_health_once: () => command('runtime_health_once'),
  config_read: () => command('config_read'), config_write: (document: CommandMap['config_write'][0]['document']) => command('config_write', { document }),
  config_preview_onebot: (document: CommandMap['config_preview_onebot'][0]['document']) => command('config_preview_onebot', { document }),
  config_validate_model: (request: CommandMap['config_validate_model'][0]['request']) => command('config_validate_model', { request }),
  config_preview_reply_rule: (request: CommandMap['config_preview_reply_rule'][0]['request']) => command('config_preview_reply_rule', { request }),
  chat_sessions: () => command('chat_sessions'), chat_history: (session: string) => command('chat_history', { session }),
  chat_create_session: (title: string) => command('chat_create_session', { title }), chat_delete_session: (session: string) => command('chat_delete_session', { session }),
  chat_send: (session: string, message: string) => command('chat_send', { session, message }), chat_cancel: (session: string) => command('chat_cancel', { session }),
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
