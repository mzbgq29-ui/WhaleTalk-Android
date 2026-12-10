import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { LiquidModal } from '../components/glass/LiquidModal';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { useApp } from '../state/AppContext';
import type { Json, JsonObject } from '../api/types';
import { object, rows, string } from '../api/config';

export function ConfirmAction({title,description,onClose,onConfirm,label='确认',danger=true}:{title:string;description:string;onClose:()=>void;onConfirm:()=>Promise<unknown>;label?:string;danger?:boolean}) {
  const {run,busy}=useApp();
  return <LiquidModal open title={title} onClose={onClose}><p className="muted">{description}</p><div className="modal-actions"><LiquidOutlinedButton disabled={!!busy} onClick={onClose}>取消</LiquidOutlinedButton><LiquidButton danger={danger} disabled={!!busy} onClick={()=>void run(title,async()=>{await onConfirm();onClose();},'操作完成')}>{label}</LiquidButton></div></LiquidModal>;
}
export function SelectField({label,value,onChange,children,hint}:{label:string;value:string;onChange:(value:string)=>void;children:ReactNode;hint?:string}) {return <label className="field"><span className="field-label">{label}</span><select value={value} onChange={event=>onChange(event.target.value)}>{children}</select>{hint&&<span className="field-hint">{hint}</span>}</label>;}
export const text = (value:Json|undefined, fallback='') => typeof value==='number'?String(value):string(value,fallback);
export const titleOf = (item:JsonObject) => text(item.display_name ?? item.title ?? item.kb_name ?? item.name ?? item.persona_id ?? item.id,'未命名');
export function parsedObject(raw:string,label='配置'):JsonObject {let value:Json;try{value=JSON.parse(raw) as Json;}catch{throw new Error(`${label} JSON 格式有误`);}if(!value||Array.isArray(value)||typeof value!=='object')throw new Error(`${label}需要是 JSON 对象`);return object(value);}
export function ConfigDraft({initial,onChange,label='完整配置 JSON'}:{initial:JsonObject;onChange:(value:string)=>void;label?:string}) {const [raw,setRaw]=useState(()=>JSON.stringify(initial,null,2));return <label className="field"><span className="field-label">{label}</span><textarea rows={11} spellCheck={false} className="mono" value={raw} onChange={e=>{setRaw(e.target.value);onChange(e.target.value);}}/></label>;}
export function validateUpload(path:string,file:File|undefined,zip=false) {if(file&&file.size>64*1024*1024)throw new Error('文件不能超过 64 MiB');if(zip&&!path.toLowerCase().endsWith('.zip'))throw new Error('请选择 ZIP 文件');}

/** Legacy Rust list commands keep their response envelope; unwrap only when adapting rows. */
export function useCommandResource(loader:()=>Promise<Json>,...keys:string[]) {
  const [data,setData]=useState<Json>(null),[error,setError]=useState(''),[loading,setLoading]=useState(true),generation=useRef(0);
  const reload=useCallback(async()=>{const request=++generation.current;setLoading(true);setError('');try{const value=await loader();if(request===generation.current)setData(value);}catch(e){if(request===generation.current)setError(String(e));}finally{if(request===generation.current)setLoading(false);}},[loader]);
  useEffect(()=>{setData(null);void reload();return()=>{generation.current++;};},[reload]);
  return {data,items:rows(data,...keys,'items','list','records','info_list'),error,loading,reload};
}
