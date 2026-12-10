import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Upload, RefreshCw } from 'lucide-react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { api, isTauri } from '../api/bridge';
import { object, rows } from '../api/config';
import type { Json, JsonObject } from '../api/types';
import { useApp } from '../state/AppContext';
import { choosePath } from '../api/files';
import { LiquidModal } from './glass/LiquidModal';
import { LiquidButton } from './glass/LiquidButton';
import { Field } from './ui';
export const bot = (path: string, method: 'GET'|'POST'|'PUT'|'PATCH'|'DELETE' = 'GET', payload?: Json) => api.studio_bot_request(method,path,payload);
export const query = (path: string, values: Record<string,string|number>) => `${path}?${new URLSearchParams(Object.entries(values).map(([k,v])=>[k,String(v)]))}`;
export const idOf = (item: JsonObject) => String(item.id ?? item.conf_id ?? item.kb_id ?? item.job_id ?? item.name ?? '');
export function useResource(path: string, ...keys: string[]) {
  const [data,setData]=useState<Json>(null),[error,setError]=useState(''),[loading,setLoading]=useState(true);
  const reload=useCallback(async()=>{setLoading(true);setError('');try{setData(await bot(path));}catch(e){setError(String(e));}finally{setLoading(false);}},[path]);
  useEffect(()=>{let alive=true;setData(null);setLoading(true);setError('');bot(path).then(d=>{if(alive)setData(d);}).catch(e=>{if(alive)setError(String(e));}).finally(()=>{if(alive)setLoading(false);});return()=>{alive=false;};},[path]);
  const values=rows(data,...keys,'items','list','info_list');
  return {data,items:values,error,loading,reload};
}
export function ResourceError({error,loading,count}:{error:string;loading:boolean;count:number}) {
  const {navigate}=useApp();return error?<div className="notice error-text"><div className="grow">{error}</div><button className="text-button" onClick={()=>navigate('home','services')}>运行服务</button><button className="text-button" onClick={()=>navigate('settings','account')}>本机账号</button></div>:loading?<p className="muted">正在读取…</p>:count===0?<p className="empty-state">暂无项目</p>:null;
}
export function Reload({onClick}:{onClick:()=>void}) {return <button className="icon-button" aria-label="刷新列表" onClick={onClick}><RefreshCw size={15}/></button>;}
export function JsonEditor({title,value,onClose,onSave,children}:{title:string;value:Json;onClose:()=>void;onSave:(value:JsonObject)=>Promise<unknown>;children?:ReactNode}) {
  const [text,setText]=useState(JSON.stringify(value,null,2)),[error,setError]=useState('');const {run,busy}=useApp();
  return <LiquidModal open title={title} onClose={onClose} wide>{children}<Field label="配置 JSON" value={text} onChange={setText} multiline rows={16}/>{error&&<p className="error-text">{error}</p>}<div className="modal-actions"><LiquidButton disabled={!!busy} onClick={()=>{let parsed:JsonObject;try{const v=JSON.parse(text) as Json;if(!v||Array.isArray(v)||typeof v!=='object')throw new Error('请填写 JSON 对象');parsed=object(v);setError('');}catch(e){setError(String(e));return;}void run('保存配置',async()=>{await onSave(parsed);onClose();},'已保存并应用');}}>保存并应用</LiquidButton></div></LiquidModal>;
}
/** Tauri drops expose real absolute paths; HTML File objects do not. */
export function FileDrop({extensions,onFile,label='选择文件或拖入此处',children}:{extensions:string[];onFile:(path:string,file?:File)=>Promise<unknown>;label?:string;children?:ReactNode}) {
  const element=useRef<HTMLDivElement>(null),input=useRef<HTMLInputElement>(null),handler=useRef(onFile);handler.current=onFile;
  const {notify}=useApp();const queue=useRef(Promise.resolve());const execute=(path:string,file?:File)=>{queue.current=queue.current.then(()=>handler.current(path,file)).then(()=>{}).catch(e=>notify(String(e),'error'));};
  useEffect(()=>{if(!isTauri)return;let disposed=false,off:(()=>void)|undefined;getCurrentWebview().onDragDropEvent(event=>{if(event.payload.type!=='drop')return;const rect=element.current?.getBoundingClientRect();const p=event.payload.position;const scale=window.devicePixelRatio||1;if(rect&&p.x/scale>=rect.left&&p.x/scale<=rect.right&&p.y/scale>=rect.top&&p.y/scale<=rect.bottom){for(const path of event.payload.paths)execute(path);}}).then(f=>{if(disposed)f();else off=f;}).catch(e=>notify(String(e),'error'));return()=>{disposed=true;off?.();};},[notify]);
  const select=async()=>{if(isTauri){const path=await choosePath(extensions);if(path)execute(path);}else input.current?.click();};
  return <div className="drop-zone" ref={element} onDragOver={e=>e.preventDefault()} onDrop={e=>{e.preventDefault();if(!isTauri)Array.from(e.dataTransfer.files).forEach(f=>execute(f.name,f));}}><input hidden ref={input} type="file" accept={extensions.map(x=>'.'+x).join(',')} onChange={e=>{Array.from(e.target.files??[]).forEach(f=>execute(f.name,f));e.target.value='';}}/><button className="text-button" onClick={()=>void select().catch(e=>notify(String(e),'error'))}><Upload size={16}/>{label}</button>{children}</div>;
}
