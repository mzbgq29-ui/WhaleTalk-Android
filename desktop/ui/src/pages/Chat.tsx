import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowUp, Download, History, MessageCircle, PanelLeft, Plus, RefreshCw, Search, Settings2, Sparkles, Square, Trash2, UserRound, Users } from 'lucide-react';
import { ChatTurn, ownsSession, commandDraft, searchMessages } from '../api/chat';
import { api, subscribe } from '../api/bridge';
import { array, object, payload, readModel, rows, string } from '../api/config';
import { download } from '../api/files';
import type { ChatEvent, Json, JsonObject, Message, Session } from '../api/types';
import { useApp } from '../state/AppContext';
import { bot, idOf, Reload, ResourceError, useResource } from '../components/Resource';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidModal } from '../components/glass/LiquidModal';
import { LiquidSwitch } from '../components/glass/LiquidSwitch';
import { CopyButton, Empty, Field, PageHeader, SearchField } from '../components/ui';
import { Markdown } from '../components/Markdown';

function messageText(value: Json | undefined): string {
  if(typeof value==='string')return value;
  if(Array.isArray(value))return value.map(part=>{
    if(typeof part==='string')return part;
    const item=object(part);
    return item.type==='plain'||item.type==='text'||!item.type?string(item.text,string(item.data,string(item.content))):'';
  }).join('');
  const content=object(value);
  if(Array.isArray(content.message))return messageText(content.message);
  return string(content.text,string(content.content));
}
function historyMessages(value: Json): Message[] {
  const data=payload(value);let list:Json=Array.isArray(data)?data:object(data).history??object(data).messages??[];
  if(typeof list==='string'){try{list=JSON.parse(list) as Json;}catch{list=[];}}
  return array(list).map((raw,i)=>{
    const message=object(raw),content=object(message.content);
    return {id:string(message.id,`history-${i}`),role:message.role==='user'||message.mine===true||content.type==='user'?'user' as const:'assistant' as const,content:messageText(message.content??message.message??message.text??message.chain),stopped:message.stopped===true};
  }).filter(message=>!!message.content);
}
/** AstrBot v4.29.3 build_webchat_unified_msg_origin; every segment comes from the host. */
function sessionOrigin(session:JsonObject):string {
  const existing=string(session.umo);if(existing)return existing;
  const platform=string(session.platform_id),creator=string(session.creator),id=string(session.session_id);
  if(!platform||!creator||!id)return '';
  return `${platform}:${session.is_group===true||session.is_group===1?'GroupMessage':'FriendMessage'}:${platform}!${creator}!${id}`;
}
const titleOf=(item:JsonObject)=>string(item.display_name,string(item.title,string(item.umo,string(item.user_id,'未命名会话'))));

function SessionConfiguration({session,onClose,onApplied}:{session:Session;onClose:()=>void;onApplied:(profile:string,persona?:string,origin?:string)=>void}) {
  const {run,busy,notify}=useApp();
  const routes=useResource('/api/v1/config-routes');
  const profiles=useResource('/api/v1/config-profiles','info_list'),origins=useResource('/api/session/list-all-with-status?page_size=50','sessions');
  const providers=useResource('/api/config/provider/list?provider_type=chat_completion','providers'),personas=useResource('/api/persona/list','items','personas');
  const fixedOrigin=session.umo||'',locked=!!fixedOrigin;
  const [profile,setProfile]=useState(session.profile||''),[origin,setOrigin]=useState(fixedOrigin),[model,setModel]=useState(''),[persona,setPersona]=useState('');
  const [name,setName]=useState(`${session.title} · 专属配置`);
  useEffect(()=>{if(origin&&routes.data!==null&&!routes.error)setProfile(string(object(object(routes.data).routing)[origin],'default'));},[origin,routes.data,routes.error]);
  useEffect(()=>{if(origin)return;const matched=origins.items.find(x=>x.session_id===session.id||string(x.umo)===session.umo);if(matched?.umo)setOrigin(string(matched.umo));},[origins.items,origin,session.id]);
  const save=()=>run('应用会话专属配置',async()=>{
    if(!origin.trim())throw new Error('请选择实际会话标识，或填写 QQ /sid 返回的完整标识');
    if(!profile)throw new Error('请选择要绑定的 Profile');
    let configId=profile;
    if(model||persona){
      if(!name.trim())throw new Error('请填写专属配置名称');
      const detail=object(await bot(`/api/v1/config-profiles/${encodeURIComponent(profile)}`));
      if(!detail.config||typeof detail.config!=='object'||Array.isArray(detail.config))throw new Error('引擎未返回可复制配置');
      const config=structuredClone(object(detail.config)),runner=object(config.agent_runner),runnerConfig=object(runner.config);
      if(runner.runner_type&&runner.runner_type!=='local')throw new Error('此配置使用远程执行器，请先在引擎设置中选择本机执行器');
      if(model)runnerConfig.model={...object(runnerConfig.model),provider_id:model};
      if(persona)runnerConfig.persona={...object(runnerConfig.persona),persona_id:persona};
      config.agent_runner={...runner,runner_type:'local',config:runnerConfig};
      const created=object(await bot('/api/v1/config-profiles','POST',{name:name.trim(),config}));
      configId=string(created.conf_id,string(created.id));if(!configId)throw new Error('引擎未返回新配置 ID');
    }
    await bot(`/api/v1/config-routes/${encodeURIComponent(origin.trim())}`,'PUT',{config_id:configId});
    onApplied(configId,persona||undefined,origin.trim());notify('专属模型 / 人设配置已应用','success');onClose();
  });
  return <LiquidModal open title="会话专属配置" onClose={onClose} wide><div className="stack"><p className="muted">绑定完整 Profile；也可从现有 Profile 复制，只为此会话更换模型或人设。</p><ResourceError error={profiles.error||routes.error||(!locked?origins.error:'')||providers.error||personas.error} loading={profiles.loading} count={profiles.items.length}/>{locked?<div className="notice"><div><strong>绑定目标：{session.title}</strong><p className="mono">{fixedOrigin}</p></div></div>:<><div className="notice"><p>此旧版会话尚未提供平台元数据，请明确选择实际绑定目标。配置只应用到所选目标。</p></div><label className="field"><span className="field-label">实际绑定目标</span><select value={origin} onChange={e=>setOrigin(e.target.value)}><option value="">选择好友、群或本机聊天会话</option>{origins.items.map(s=><option key={string(s.umo)} value={string(s.umo)}>{titleOf(s)} · {string(s.umo)}</option>)}</select></label><Field label="会话标识 UMO" value={origin} onChange={setOrigin} hint="使用引擎上报的标识；QQ 中可用 /sid 查看。"/></>}<label className="field"><span className="field-label">基础 Profile</span><select value={profile} onChange={e=>setProfile(e.target.value)}><option value="">选择要绑定的 Profile</option>{!profiles.items.length&&<option value="default">默认配置</option>}{profiles.items.map(p=><option key={idOf(p)} value={idOf(p)}>{string(p.name,idOf(p))}</option>)}</select></label><div className="form-grid"><label className="field"><span className="field-label">独立模型</span><select value={model} onChange={e=>setModel(e.target.value)}><option value="">使用 Profile 的模型</option>{providers.items.map(p=><option key={idOf(p)} value={idOf(p)}>{string(p.model,idOf(p))} · {idOf(p)}</option>)}</select></label><label className="field"><span className="field-label">独立人设</span><select value={persona} onChange={e=>setPersona(e.target.value)}><option value="">使用 Profile 的人设</option>{personas.items.map(p=><option key={string(p.persona_id)} value={string(p.persona_id)}>{string(p.persona_id)}</option>)}</select></label></div>{(model||persona)&&<Field label="新建配置名称" value={name} onChange={setName} maxLength={100}/>}</div><div className="modal-actions"><LiquidOutlinedButton disabled={!!busy||!origin.trim()} onClick={()=>void run('恢复默认会话配置',async()=>{await bot(`/api/v1/config-routes/${encodeURIComponent(origin.trim())}`,'DELETE');onApplied('default',undefined,origin.trim());onClose();},'已恢复默认配置')}>恢复默认</LiquidOutlinedButton><LiquidButton disabled={!!busy||profiles.loading||!profile} onClick={()=>void save()}>应用专属配置</LiquidButton></div></LiquidModal>;
}
function ManagedSessions({configure}:{configure:(session:Session)=>void}) {
  const resource=useResource('/api/session/list-all-with-status?page_size=50','sessions'),routes=useResource('/api/v1/config-routes'),{run,busy}=useApp();const [search,setSearch]=useState('');
  const filtered=resource.items.filter(x=>JSON.stringify(x).toLowerCase().includes(search.toLowerCase()));
  return <div className="page"><PageHeader title="会话管理" description="好友、群与平台会话的独立配置" actions={<Reload onClick={()=>void resource.reload()}/>}/><div className="page-body stack"><SearchField value={search} onChange={setSearch} placeholder="搜索会话标识、平台或名称"/><ResourceError error={resource.error} loading={resource.loading} count={resource.items.length}/><LiquidPanel>{filtered.map(s=>{const umo=string(s.umo),profile=routes.data!==null&&!routes.error?string(object(object(routes.data).routing)[umo],'default'):'';return <div className="item-row" key={umo}><span className="item-icon"><Users size={17}/></span><div className="grow"><h3>{titleOf(s)}</h3><small className="mono muted">{umo}</small><div><span className="badge">{profile==='default'?'默认配置':profile||'配置未读取'}</span></div></div><button className="text-button" disabled={!!busy} onClick={()=>configure({id:string(s.session_id,umo),umo,title:titleOf(s),updated:'',profile})}>专属配置</button><LiquidSwitch title="回应" checked={s.session_enabled!==false} disabled={!!busy} onChange={enabled=>void run('调整会话回应',async()=>{await bot('/api/session/batch-update-service','POST',{umos:[umo],session_enabled:enabled});await resource.reload();},'会话回应已更新')}/></div>;})}</LiquidPanel><small className="muted">显示引擎返回的最近 50 条会话；关闭回应会保留历史与配置。</small></div></div>;
}
function ConversationHistory() {
  const resource=useResource('/api/conversation/list?page_size=50','conversations'),{run,busy}=useApp();
  const [search,setSearch]=useState(''),[detail,setDetail]=useState<{title:string;messages:Message[]}|null>(null);
  const list=resource.items.filter(x=>JSON.stringify(x).toLowerCase().includes(search.toLowerCase()));
  return <div className="page"><PageHeader title="聊天记录" description="检索本机引擎保存的真实会话" actions={<Reload onClick={()=>void resource.reload()}/>}/><div className="page-body stack"><SearchField value={search} onChange={setSearch} placeholder="搜索标题、用户或会话标识"/><ResourceError error={resource.error} loading={resource.loading} count={resource.items.length}/><LiquidPanel>{list.map((item,i)=><div className="item-row" key={string(item.cid,string(item.conversation_id,String(i)))}><span className="item-icon"><History size={17}/></span><div className="grow"><h3>{titleOf(item)}</h3><small className="muted">{string(item.user_id)} · {string(item.updated_at,string(item.created_at))}</small></div><LiquidOutlinedButton small disabled={!!busy} onClick={()=>void run('读取聊天记录',async()=>{const value=await bot('/api/conversation/detail','POST',{user_id:string(item.user_id),cid:string(item.cid,string(item.conversation_id))});setDetail({title:titleOf(item),messages:historyMessages(value)});})}>查看记录</LiquidOutlinedButton></div>)}</LiquidPanel></div><LiquidModal open={!!detail} title={detail?.title??'聊天记录'} onClose={()=>setDetail(null)} wide>{detail&&<><div className="row between"><small className="muted">{detail.messages.length} 条文字消息</small><button className="text-button" onClick={()=>download(`${detail.title}.json`,JSON.stringify(detail.messages,null,2))}><Download size={13}/>导出 JSON</button></div><div className="conversation-search stack">{detail.messages.length?detail.messages.map(m=><article key={m.id}><small className="primary-text">{m.role==='user'?'用户':'鲸语'}</small><Markdown text={m.content}/></article>):<Empty title="暂无文字记录" description="此会话可能仅包含附件或尚未保存文字消息。"/>}</div></>}</LiquidModal></div>;
}
export function Chat({collapsed=false,drafts,onBusyChange}:{
  collapsed?:boolean;
  drafts:Map<string,string>;
  onBusyChange:(busy:boolean)=>void;
}) {
  const {notify,navigate,runtime,config,section,workspace,setReceivedChatReply}=useApp();const model=readModel(config.value),routes=useResource('/api/v1/config-routes');
  const [sessions,setSessions]=useState<Session[]>([]),[selected,setSelected]=useState(''),[messages,setMessages]=useState<Message[]>([]),[error,setError]=useState('');
  const [generating,setGenerating]=useState(false),[working,setWorking]=useState(false),[stopping,setStopping]=useState(false);
  const [deleteId,setDeleteId]=useState(''),[newOpen,setNewOpen]=useState(false),[title,setTitle]=useState('新会话'),[search,setSearch]=useState(''),[messageSearch,setMessageSearch]=useState(''),[searchOpen,setSearchOpen]=useState(false),[configure,setConfigure]=useState<Session|null>(null),[sessionRevision,setSessionRevision]=useState(0);
  const current=useRef(''),activeStream=useRef<ChatTurn|null>(null),messagesEnd=useRef<HTMLDivElement>(null),scroller=useRef<HTMLDivElement>(null),follow=useRef(true);
  const listenerReady=useRef<Promise<void>>(Promise.resolve()),generation=useRef(0);
  const creator=string(object(config.value.dashboard).username,config.scope==='preview'?'admin':'');
  const locationKey='whaletalk-chat-'+(config.scope??'');
  // Keep the active stream alive while another workspace is visible. Drafts never go to disk.
  useEffect(()=>{onBusyChange(generating || working || stopping);},[generating,working,stopping,onBusyChange]);
  const [,refreshDraft]=useState(0);
  const draft=drafts.get(selected)??'';
  const setDraft=(value:string, id=selected)=>{
    if(value) drafts.set(id,value); else drafts.delete(id);
    refreshDraft(n=>n+1);
  };
  const closeSearch=()=>{setMessageSearch('');setSearchOpen(false);};
  useEffect(()=>{setSearchOpen(false);setMessageSearch('');},[selected,drafts]);
  const loadSessions=useCallback(async()=>{
    const value=await api.chat_sessions();
    const list=rows(value,'sessions').filter(s=>ownsSession(s,string(s.session_id),creator)).map(s=>({id:string(s.session_id),title:string(s.display_name,string(s.title,'新会话')),updated:String(s.updated_at??s.updated??''),preview:string(s.last_message,string(s.preview)),profile:string(s.config_id,string(s.profile_id)),persona:string(s.persona_id),umo:sessionOrigin(s)}));
    setSessions(list);setError('');return list;
  },[creator]);
  const loadHistory=useCallback(async(id:string)=>{
    const stamp=++generation.current;setWorking(true);current.current='';setSelected('');setMessages([]);
    try{
      const value=await api.chat_history(id);
      if(stamp!==generation.current)return;
      const info=object(object(payload(value)).session),umo=sessionOrigin(info);
      if(!ownsSession(info,id,creator))throw new Error('无法确认此会话的归属，请重新选择');
      current.current=id;setSelected(id);localStorage.setItem(locationKey,id);setMessages(historyMessages(value));
      if(umo)setSessions(old=>old.map(s=>s.id===id?{...s,umo}:s));follow.current=true;setError('');
    }catch(e){if(stamp===generation.current){setError(String(e));notify(String(e),'error');}}
    finally{if(stamp===generation.current)setWorking(false);}
  },[notify,creator,locationKey]);
  useEffect(()=>{
    let disposed=false,off:(()=>void)|undefined;
    const start=++generation.current;
    current.current='';setSelected('');setMessages([]);setSessions([]);setGenerating(false);setStopping(false);
    if(!creator || !config.scope){setWorking(false);return;}
    listenerReady.current=subscribe('chat:event',(event:ChatEvent)=>{
      const turn=activeStream.current;if(!turn||disposed||current.current!==turn.session)return;
      const result=turn.accept(event);
      if(result==='ignored')return;
      if(result==='text'){
        const text=turn.text;
        setMessages(old=>old.map((m,i)=>i===old.length-1&&m.role==='assistant'?{...m,content:text}:m));return;
      }
      if(result==='failed'&&!event.cancelled)notify(event.error||string(object(event.data).data,'回复中断，已保留收到的内容，请先核对聊天记录'),'error');
      if(result==='done'&&turn.verified)setReceivedChatReply(true);
      activeStream.current=null;setGenerating(false);setStopping(false);
      setMessages(old=>old.map((m,i)=>i===old.length-1?{...m,stopped:event.cancelled}:m));void loadSessions().catch(()=>{});
    }).then(fn=>{if(disposed)fn();else off=fn;});
    listenerReady.current.catch(e=>notify(String(e),'error'));
    setWorking(true);
    loadSessions().then(async()=>{
      if(disposed||start!==generation.current)return;
      const last=localStorage.getItem(locationKey);
      if(last)await loadHistory(last);
    }).catch(e=>{if(!disposed){setError(String(e));notify(String(e),'error');}}).finally(()=>{if(!disposed&&start===generation.current)setWorking(false);});
    return()=>{disposed=true;generation.current++;off?.();const turn=activeStream.current;activeStream.current=null;if(turn)void api.chat_cancel(turn.session,turn.id).catch(()=>{});};
  },[loadHistory,loadSessions,notify,setReceivedChatReply,creator,locationKey,config.scope,runtime?.astrbot.ready]);
  useEffect(()=>{if(follow.current)messagesEnd.current?.scrollIntoView({behavior:'instant',block:'end'});},[messages,generating,workspace]);
  const newSession=async(name:string)=>{
    const result=await api.chat_create_session(name);const id=string(object(payload(result)).session_id);
    if(!id)throw new Error('服务未返回会话 ID');
    generation.current++;current.current=id;setSelected(id);setMessages([]);localStorage.setItem(locationKey,id);
    await loadSessions();return id;
  };
  const create=async()=>{if(!title.trim())return;setWorking(true);try{await newSession(title.trim());setNewOpen(false);navigate('chat');}catch(e){notify(String(e),'error');}finally{setWorking(false);}};
  const send=async()=>{
    if(!draft.trim()||generating||working||stopping||activeStream.current)return;
    const text=draft.trim();setWorking(true);let turn:ChatTurn|undefined;
    try{
      if(!creator || !config.scope)throw new Error('请先确认本机管理账号和思考引擎已就绪');
      await listenerReady.current;
      const id=current.current||await newSession(text.startsWith('/鲸语')?'新会话':text.slice(0,28));
      turn=new ChatTurn(id,crypto.randomUUID(),!text.startsWith('/')&&!config.pending);
      activeStream.current=turn;setGenerating(true);setDraft('');closeSearch();follow.current=true;
      setMessages(old=>[...old,{id:crypto.randomUUID(),role:'user',content:text},{id:crypto.randomUUID(),role:'assistant',content:''}]);
      await api.chat_send(id,text,turn.id);
    }catch(e){if(!turn||activeStream.current===turn){setGenerating(false);activeStream.current=null;setDraft(text,turn?.session??selected);notify(String(e),'error');}}
    finally{setWorking(false);}
  };
  const cancel=async()=>{
    const turn=activeStream.current;if(!turn||stopping)return;
    setStopping(true);activeStream.current=null;
    try{if(!await api.chat_cancel(turn.session,turn.id))throw new Error('没有确认正在运行的请求');}
    catch(e){current.current='';setSelected('');localStorage.removeItem(locationKey);notify(`未确认远端已停止：${String(e)}`,'error');}
    finally{setGenerating(false);setStopping(false);setMessages(old=>old.map((m,i)=>i===old.length-1?{...m,stopped:true}:m));}
  };
  const currentSession=sessions.find(s=>s.id===selected);
  const profileFor=(session:Session|undefined)=>session?.umo&&routes.data!==null&&!routes.error?string(object(object(routes.data).routing)[session.umo],'default'):session?.profile||'';
  const activeProfile=profileFor(currentSession);
  const profileDetail=useResource(`/api/v1/config-profiles/${encodeURIComponent(activeProfile||'default')}`);
  const runnerConfig=object(object(object(profileDetail.data).config).agent_runner);
  const selectedConfig=object(runnerConfig.config),actualPersona=activeProfile&&!profileDetail.error?string(object(selectedConfig.persona).persona_id):'',actualModel=activeProfile&&!profileDetail.error?string(object(selectedConfig.model).provider_id):'';
  const exportMessages=()=>download(`${currentSession?.title??'鲸语对话'}.md`,messages.map(m=>`### ${m.role==='user'?'用户':actualPersona||'鲸语'}\n\n${m.content}`).join('\n\n'),'text/markdown');
  const filtered=sessions.filter(s=>`${s.title} ${s.preview??''}`.toLowerCase().includes(search.toLowerCase()));
  const query = searchOpen ? messageSearch.trim().toLowerCase() : '';
  const visibleMessages = searchMessages(messages,searchOpen,messageSearch);
  return <div className="workspace chat-workspace" hidden={workspace !== 'chat'}>{!collapsed&&<aside className="sidebar chat-sidebar" aria-label="对话侧栏"><div className="sidebar-heading"><h2>对话</h2><span className="badge">{sessions.length}</span></div><SearchField value={search} onChange={setSearch} placeholder="搜索会话"/><LiquidButton small disabled={generating||working} onClick={()=>{setTitle('新会话');setNewOpen(true);}}><Plus size={14}/>新建会话</LiquidButton><div className="sidebar-group-label">工作区</div><button className={`side-link ${section==='sessions'?'active':''}`} disabled={generating} onClick={()=>navigate('chat','sessions')}><Users size={15}/>会话管理</button><button className={`side-link ${section==='history'?'active':''}`} disabled={generating} onClick={()=>navigate('chat','history')}><History size={15}/>聊天记录</button><div className="sidebar-group-label">最近会话</div><div className="session-list">{filtered.map(s=><div className={`session-item ${selected===s.id&&section!=='sessions'&&section!=='history'?'selected':''}`} key={s.id}><button disabled={generating||working} onClick={()=>{navigate('chat');void loadHistory(s.id);}}><strong>{s.title}</strong><small>{s.preview||s.updated||'暂无消息'}</small><span className="row"><span className="badge">{profileFor(s)==='default'?'默认配置':profileFor(s)||'配置未读取'}</span>{s.persona&&<span className="badge">{s.persona}</span>}</span></button><div className="session-actions"><button className="icon-button" aria-label={`会话设置 ${s.title}`} disabled={generating||working} onClick={()=>setConfigure(s)}><Settings2 size={12}/></button><button className="icon-button" aria-label={`删除会话 ${s.title}`} disabled={generating||working} onClick={()=>setDeleteId(s.id)}><Trash2 size={12}/></button></div></div>)}</div><div className="sidebar-bottom"><button className="service-health" onClick={()=>navigate('home','services')}><span className={`health-dot ${runtime?.astrbot.ready?'online':''}`}/><span className="grow"><strong>AstrBot {runtime?.astrbot.ready?'已就绪':'未启动'}</strong><small>{runtime?.astrbot.ready?'本地回环引擎已连接':'点击前往服务工作台'}</small></span><ChevronRightIcon/></button></div></aside>}
    {section==='sessions'?<ManagedSessions key={sessionRevision} configure={setConfigure}/>:section==='history'?<ConversationHistory/>:<section className="chat-area"><div className="chat-header"><div className="row"><button className="icon-button" aria-label="折叠或展开会话栏" onClick={()=>window.dispatchEvent(new CustomEvent('whaletalk:toggle-sidebar'))}><PanelLeft size={16}/></button><div><h2>{currentSession?.title??'新会话'}</h2><small className="muted">{generating?'正在生成回复':runtime?.astrbot.ready?'本机对话 · 已连接':'AstrBot 服务未启动'}</small></div></div><div className="row"><button className="icon-button" aria-label="搜索当前聊天记录" aria-expanded={searchOpen} onClick={()=>searchOpen?closeSearch():setSearchOpen(true)}><Search size={16}/></button><button className="icon-button" aria-label="导出当前聊天记录" disabled={!messages.length} onClick={exportMessages}><Download size={16}/></button><button className="icon-button" aria-label="会话专属配置" disabled={!currentSession||generating} onClick={()=>currentSession&&setConfigure(currentSession)}><Settings2 size={16}/></button><button className="icon-button" aria-label="重新载入聊天记录" disabled={generating||working||!selected} onClick={()=>void loadHistory(selected)}><RefreshCw size={15}/></button></div></div>{searchOpen&&<div className="conversation-search"><SearchField value={messageSearch} onChange={setMessageSearch} placeholder="搜索当前聊天内容"/>
      {query && <span className="muted" role="status">{visibleMessages.length} 条匹配</span>}
      <button className="text-button" onClick={closeSearch}>关闭搜索</button>
    </div>}{error&&<div className="notice error-text"><span className="grow">{error}</span><button className="text-button" onClick={()=>navigate('home')}>运行服务</button><button className="text-button" onClick={()=>navigate('settings','account')}>本机账号</button></div>}<div className="chat-messages" ref={scroller} onScroll={()=>{const el=scroller.current!;follow.current=el.scrollHeight-el.scrollTop-el.clientHeight<100;}}>{messages.length===0?<div className="empty-state"><div className="chat-welcome-avatar"><img src="/whale_girl.png" alt="鲸鱼娘"/></div><h3>{working?'正在读取会话…':`${actualPersona||'深海鲸鱼娘'} · 随时待命`}</h3><p>发送消息，与当前云端模型和专属人设自由对话。</p><div className="chat-suggestions">{['介绍一下你自己','写一段晚安问候','/鲸语 帮助'].map(t=><LiquidOutlinedButton small key={t} disabled={working||!!draft.trim()} onClick={()=>setDraft(t)}>{t}</LiquidOutlinedButton>)}</div></div>:!visibleMessages.length ? <div className="empty-state">
      <p>没有匹配的消息</p>
      <button className="text-button" onClick={closeSearch}>查看全部消息</button>
    </div> :visibleMessages.map(m=><article key={m.id} className={`message ${m.role}`}><div className="message-avatar">{m.role==='user'?<UserRound size={16}/>:<img src="/whale_girl.png" alt="鲸语"/>}</div><div className="message-content">{m.role==='assistant'&&<div className="message-label">{actualPersona||'鲸语'}{generating&&m===messages.at(-1)?' · 正在回复':''}</div>}{m.role==='user'?m.content:m.content?<Markdown text={m.content}/>:generating?<div className="typing-dots" aria-label="正在生成"><i/><i/><i/></div>:<p className="muted">未收到文字回复，请检查模型或插件设置。</p>}{m.stopped&&<small className="muted">已停止生成</small>}{m.content&&<div className="message-actions"><CopyButton text={m.content}/></div>}</div></article>)}<div ref={messagesEnd}/></div><LiquidPanel className="chat-composer"><textarea aria-label="聊天消息" placeholder="输入消息，Ctrl + Enter 发送" value={working&&!selected?'':draft} disabled={working} maxLength={32000} onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{if(e.ctrlKey&&e.key==='Enter'&&!e.nativeEvent.isComposing){e.preventDefault();void send();}}}/><div className="composer-toolbar"><div className="row">
      <select className="chat-tools" value="" aria-label="对话工具" disabled={working} onChange={e=>{
        const command = e.target.value;
        if (!command) return;
        const next = commandDraft(command,draft);
        if (next === null) notify('请先缩短或清空当前草稿，再使用这条命令','info');
        else setDraft(next);
      }}>
        <option value="" disabled>对话工具</option>
        <option value="记下">记下进度</option>
        <option value="书签">我的书签</option>
        <option value="接着">接着聊</option>
        <option value="查资料">查资料（可能计费）</option>
        <option value="为什么没回">为什么没回</option>
      </select>
      <button className="badge" onClick={()=>currentSession?setConfigure(currentSession):navigate('settings','model')}><MessageCircle size={11}/>{actualModel||(activeProfile==='default'?model.model:activeProfile||model.model||'选择模型')}</button><button className="badge" onClick={()=>currentSession?setConfigure(currentSession):navigate('characters','personas')}><Sparkles size={11}/>{actualPersona||'默认人设'}</button></div>{generating?<LiquidButton small loading={stopping} onClick={()=>void cancel()}><Square size={12}/>停止生成</LiquidButton>:<LiquidButton small disabled={!draft.trim()||working} onClick={()=>void send()}>发送 <ArrowUp size={15}/></LiquidButton>}</div></LiquidPanel><div className="chat-disclaimer">Ctrl + Enter 发送 · 回复由当前云端模型生成</div></section>}
    <LiquidModal open={newOpen} title="新建会话" onClose={()=>setNewOpen(false)}><Field label="会话名称" value={title} onChange={setTitle} maxLength={120}/><div className="modal-actions"><LiquidButton loading={working} disabled={!title.trim()} onClick={()=>void create()}>创建会话</LiquidButton></div></LiquidModal><LiquidModal open={!!deleteId} title="删除会话" onClose={()=>setDeleteId('')}><p className="muted">删除后，此会话的历史记录无法恢复。</p><div className="modal-actions"><LiquidOutlinedButton onClick={()=>setDeleteId('')}>取消</LiquidOutlinedButton><LiquidButton danger loading={working} onClick={()=>{setWorking(true);api.chat_delete_session(deleteId).then(async()=>{drafts.delete(deleteId);if(deleteId===selected){localStorage.removeItem(locationKey);generation.current++;current.current='';setSelected('');setMessages([]);}await loadSessions();setDeleteId('');notify('会话已删除','success');}).catch(e=>notify(String(e),'error')).finally(()=>setWorking(false));}}>删除会话</LiquidButton></div></LiquidModal>{configure&&<SessionConfiguration session={configure} onClose={()=>setConfigure(null)} onApplied={(profile,personaId,origin)=>{setSessionRevision(n=>n+1);void routes.reload();void profileDetail.reload();setSessions(old=>old.map(s=>origin&&s.umo===origin?{...s,profile,persona:profile==='default'?undefined:personaId??s.persona}:s));}}/>}</div>;
}
function ChevronRightIcon(){return <span aria-hidden="true">›</span>;}
