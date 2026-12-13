import { object,string } from './config';
import type { ChatEvent,Json } from './types';

/** A transport close and a partial tool/agent result are never a model reply. */
export class ChatTurn {
  text=''; ended=false; model=false; failed=false;
  constructor(readonly session:string,readonly id:string,readonly trial:boolean) {}
  accept(event:ChatEvent): 'ignored'|'text'|'done'|'failed' {
    if(event.session!==this.session || event.requestId!==this.id || this.failed)return 'ignored';
    if(event.error || event.cancelled){this.failed=true;return 'failed';}
    if(event.done){this.failed=!this.ended;return this.failed?'failed':'done';}
    let raw=event.data;
    if(typeof raw==='string'){try{raw=JSON.parse(raw) as Json;}catch{return 'ignored';}}
    const data=object(raw);
    if(data.type==='error'||(data.type==='session_id'&&data.session_id!==this.session)){
      this.failed=true;return 'failed';
    }
    if(this.ended)return 'ignored';
    if(data.type==='end'){this.ended=true;this.model=data.modelReply===true;return 'ignored';}
    if(data.type!=='plain'||['reasoning','think','tool_call','tool_call_result','agent_stats'].includes(string(data.chain_type)))return 'ignored';
    const chunk=string(data.data);if(!chunk)return 'ignored';
    this.text=data.streaming?this.text+chunk:chunk;
    return 'text';
  }
  get verified(){return this.trial && this.ended && this.model && !this.failed && !!this.text.trim();}
}

export function ownsSession(session:Json, expected:string, creator:string) {
  const info=object(session);
  return !!expected && !!creator && info.creator===creator && info.session_id===expected && info.platform_id==='webchat' && (info.is_group===0 || info.is_group===false);
}

/** Hiding search must always restore the unfiltered transcript. */
export function searchMessages<T extends {content:string}>(messages:T[], open:boolean, query:string):T[] {
  const keyword = open ? query.trim().toLowerCase() : '';
  return keyword ? messages.filter(m => m.content.toLowerCase().includes(keyword)) : messages;
}

export function commandDraft(command:string, draft:string) {
  const takesText = command === '记下' || command === '查资料';
  if (!takesText && draft.trim()) return null;
  const prefix = '/鲸语 ' + command;
  const text = takesText ? prefix + ' ' + draft : command === '接着' ? prefix + ' ' : prefix;
  return text.length <= 32000 ? text : null;
}
