import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { api, subscribe } from '../api/bridge';
import type { ConfigDocument, RuntimeSnapshot, DesktopPrefs } from '../api/types';

export type Workspace = 'home' | 'chat' | 'characters' | 'extensions' | 'knowledge' | 'discover' | 'rules' | 'logs' | 'backup' | 'settings' | 'tools';
export type Theme = 'system' | 'light' | 'dark';
export interface Preferences extends DesktopPrefs { tray: boolean; autostart: boolean }
export interface Toast { id: number; message: string; tone: 'success' | 'error' | 'info' }
export const defaultPrefs: Preferences = { theme:'system', glass:true, tray:true, autostart:false, minimize_to_tray:true, status_command_enabled:true, version_lock_enabled:true, companion_memory_enabled:true, companion_group_chat_enabled:false, segmented_reply_enabled:true, group_speaker_identity_enabled:true };
function storedPrefs(): Preferences { return defaultPrefs; }
export function redact(text: string) { return text.replace(/(Bearer\s+)[^\s"']+/giu, '$1[已隐藏]').replace(/\bsk-[A-Za-z0-9_-]+/gu, '[已隐藏]').replace(/((?:api[_-]?key|password|token|secret)\s*[=:]\s*)[^\s,;]+/giu, '$1[已隐藏]'); }
interface Context {
  workspace: Workspace; section: string; navigate: (workspace: Workspace, section?: string) => void;
  runtime: RuntimeSnapshot | null; config: ConfigDocument; refresh: () => Promise<void>; refreshConfig: () => Promise<void>;
  busy: string; run: <T>(label: string, task: () => Promise<T>, success?: string) => Promise<T | undefined>;
  notify: (message: string, tone?: Toast['tone']) => void; toasts: Toast[]; dismiss: (id: number) => void;
  prefs: Preferences; setPrefs: (patch: Partial<Preferences>) => void; dark: boolean;
  receivedChatReply: boolean; setReceivedChatReply: (value: boolean) => void;
  persona: string; setPersona: (name: string) => void; pending: boolean; setPending: (value: boolean) => void; reconnects: number;
}
const AppContext = createContext<Context | null>(null);
export function AppProvider({ children }: { children: ReactNode }) {
  const [workspace, setWorkspace] = useState<Workspace>('home'), [section, setSection] = useState('overview');
  const [runtime, setRuntime] = useState<RuntimeSnapshot | null>(null), [config, setConfig] = useState<ConfigDocument>({ value: {} });
  const [busy, setBusy] = useState(''), busyRef = useRef(false);
  const [toasts, setToasts] = useState<Toast[]>([]), toastCounter = useRef(0);
  const [prefs, updatePrefs] = useState(storedPrefs), [systemDark, setSystemDark] = useState(() => matchMedia('(prefers-color-scheme: dark)').matches);
  const [trial, setTrial] = useState('');
  const trialKey = 'whaletalk-trial-' + (config.scope ?? '');
  const receivedChatReply = !config.pending && !!config.model_revision && trial===config.model_revision;
  useEffect(()=>{setTrial(localStorage.getItem(trialKey) ?? '');},[trialKey,config.model_revision]);
  const setReceivedChatReply = useCallback((value:boolean)=>{
    const revision=value&&!config.pending?config.model_revision??'':'';
    if(revision)localStorage.setItem(trialKey,revision);else localStorage.removeItem(trialKey);
    setTrial(revision);
  },[trialKey,config.model_revision,config.pending]);
  const [persona, updatePersona] = useState(() => localStorage.getItem('whaletalk-persona-label') ?? '深海鲸鱼娘');
  const [pending, updatePending] = useState(false), [reconnects, setReconnects] = useState(0);
  const pendingRef = useRef(pending); pendingRef.current = pending;
  const notify = useCallback((message: string, tone: Toast['tone'] = 'info') => { const id = ++toastCounter.current; setToasts(list => [...list.slice(-3), { id, message: redact(message).slice(0, 400), tone }]); }, []);
  const dismiss = useCallback((id: number) => setToasts(list => list.filter(t => t.id !== id)), []);
  const refresh = useCallback(async () => { setRuntime(await api.runtime_snapshot()); }, []);
  const refreshConfig = useCallback(async () => {
    const value=await api.config_read();
    if(value.pending!==undefined) { pendingRef.current=value.pending;updatePending(value.pending); }
    setConfig(value);
  }, []);
  const run = useCallback(async <T,>(label: string, task: () => Promise<T>, success?: string): Promise<T | undefined> => {
    if (busyRef.current) { notify('请等待当前操作完成'); return undefined; }
    busyRef.current = true; setBusy(label);
    try { const result = await task(); if (success) notify(success, 'success'); return result; }
    catch (error) { notify(error instanceof Error ? error.message : String(error), 'error'); return undefined; }
    finally { busyRef.current = false; setBusy(''); }
  }, [notify]);
  useEffect(() => {
    let disposed = false; const unlisteners: (() => void)[] = [];
    Promise.allSettled([refresh(), refreshConfig(), api.system_get_prefs().then(p => updatePrefs(old => ({...old,...p,tray:p.minimize_to_tray}))), api.system_autostart_get().then(autostart => updatePrefs(old => ({...old,autostart})))]).then(results => results.forEach(r => {if(r.status==='rejected'&&!disposed) notify(String(r.reason),'error');}));
    const listen = async () => {
      const prefOff = await subscribe('system:prefs', p => updatePrefs(old => ({...old,...p,tray:p.minimize_to_tray}))); if(disposed) prefOff(); else unlisteners.push(prefOff);
      const off = await subscribe('runtime:state', setRuntime); if (disposed) off(); else unlisteners.push(off);
      const recovery = await subscribe('runtime:recovery', event => { if (event.success) setReconnects(n => n + 1); }); if (disposed) recovery(); else unlisteners.push(recovery);
    };
    listen().catch(error => notify(String(error), 'error'));
    // Current Phase 2 host has an internal event bus; polling also handles tray actions.
    const timer = setInterval(() => { if (document.visibilityState === 'visible') refresh().catch(() => {}); }, 5000);
    return () => { disposed = true; unlisteners.forEach(off => off()); clearInterval(timer); };
  }, [notify, refresh, refreshConfig]);
  useEffect(() => { const query = matchMedia('(prefers-color-scheme: dark)'); const change = () => setSystemDark(query.matches); query.addEventListener('change', change); return () => query.removeEventListener('change', change); }, []);
  const dark = prefs.theme === 'dark' || (prefs.theme === 'system' && systemDark);
  useEffect(() => { document.documentElement.dataset.theme = dark ? 'dark' : 'light'; document.documentElement.dataset.glass = prefs.glass ? 'full' : 'reduced'; document.documentElement.style.colorScheme = dark ? 'dark' : 'light'; }, [dark, prefs.glass]);
  const prefsRef = useRef(prefs); prefsRef.current = prefs;
  const prefQueue = useRef(Promise.resolve());
  const setPrefs = useCallback((patch: Partial<Preferences>) => {
    prefQueue.current = prefQueue.current.then(async () => {
      const {autostart: requestedAutostart, tray, ...nativePatch} = patch;
      if(tray !== undefined) nativePatch.minimize_to_tray = tray;
      if(Object.keys(nativePatch).length) {
        const {autostart: _autostart, tray: _tray, ...nativePrefs} = prefsRef.current;
        const saved = await api.system_set_prefs({...nativePrefs,...nativePatch}, pendingRef.current);
        prefsRef.current = {...prefsRef.current,...saved,tray:saved.minimize_to_tray}; updatePrefs(prefsRef.current);
      }
      if(requestedAutostart !== undefined) {const actual = await api.system_autostart_set(requestedAutostart); prefsRef.current = {...prefsRef.current,autostart:actual}; updatePrefs(prefsRef.current);}
    }).catch(error => notify(String(error),'error'));
  }, [notify]);
  const navigate = useCallback((next: Workspace, sub = 'overview') => {
    if(next === 'tools') {
      if(['tavern','personas','companions'].includes(sub)) next='characters';
      else if(['plugins','market','skills','engine'].includes(sub)) next='extensions';
      else if(sub==='knowledge') next='knowledge';
      else if(['discover','letters','tasks','usage'].includes(sub)) next='discover';
      else if(sub==='rules') next='rules';
      else next='extensions';
    }
    if(next==='settings' && ['logs','backup'].includes(sub)) next=sub as Workspace;
    setWorkspace(next); setSection(sub);
  }, []);
  const setPersona = useCallback((name: string) => { updatePersona(name); localStorage.setItem('whaletalk-persona-label', name); }, []);
  const setPending = useCallback((value: boolean) => { pendingRef.current = value; updatePending(value); }, []);
  return <AppContext.Provider value={{ workspace, section, navigate, runtime, config, refresh, refreshConfig, busy, run, notify, toasts, dismiss, prefs, setPrefs, dark, persona, setPersona, receivedChatReply, setReceivedChatReply, pending, setPending, reconnects }}>{children}</AppContext.Provider>;
}
export function useApp() { const value = useContext(AppContext); if (!value) throw new Error('AppProvider missing'); return value; }
