import { array,object,string } from './config';
import type { HttpMethod,Json,JsonObject } from './types';
const tables:Record<string,JsonObject[]>={
 plugins:[{name:'astrbot_plugin_memory_companion',display_name:'Memory Companion',desc:'本地长期记忆与自动召回',version:'2.6.6',activated:true},{name:'astrbot_plugin_group_chat_plus',display_name:'Group Chat Plus',desc:'群聊语境与拟人分段回复',version:'1.2.3.hotfix.2',activated:false}],
 personas:[{persona_id:'深海鲸鱼娘',system_prompt:'你是温和、真诚的鲸鱼娘，清晰地回答问题。',begin_dialogs:['assistant','你好，今天想聊什么？']}],
 kb:[{kb_id:'kb-guide',kb_name:'鲸语使用指南',description:'本机服务与功能手册',embedding_provider_id:'',rerank_provider_id:'',doc_count:1}],
 jobs:[{job_id:'morning',name:'每日计划',enabled:false,cron_expression:'0 8 * * *',run_once:false,session:'',note:'梳理今天的计划',timezone:'Asia/Shanghai'}],
 tools:[{name:'memory_search',description:'检索当前会话的长期记忆',enabled:true}],skills:[],servers:[],
};
const profiles:Record<string,JsonObject>={},configs:Record<string,JsonObject>={};
const docs:Record<string,JsonObject[]>={'kb-guide':[{doc_id:'doc-guide',doc_name:'快速开始.md',chunk_count:3,file_type:'md'}]};
const chunks:Record<string,JsonObject[]>={'doc-guide':[{content:'准备运行层，填写云端模型，登录独立托管 QQ。'},{content:'回复规则控制哪些好友与群能够唤醒鲸语。'},{content:'会话可以独立绑定模型与人设配置。'}]};
const routes:Record<string,string>={};const enabledSessions:Record<string,boolean>={};
type PersistConfig = (config: JsonObject) => void;
/** A running AstrBot retains its own config even when config_write changes the disk. */
export function mockStartBot(base:JsonObject):void { profiles.default=structuredClone(base); }
function defaultConfig(base:JsonObject):JsonObject { return profiles.default??=structuredClone(base); }
function persistDefault(onPersist?:PersistConfig):void { onPersist?.(structuredClone(profiles.default)); }
export function mockUpload(path:string,filePath:string,extraFields:Record<string,string>={}):Json {
 if(path==='/api/kb/document/upload'){const kb=extraFields.kb_id;if(!kb)throw new Error('缺少 kb_id');const id=crypto.randomUUID();(docs[kb]??=[]).push({doc_id:id,doc_name:filePath.split(/[\\/]/u).at(-1)??filePath,chunk_count:0,file_type:filePath.split('.').at(-1)??''});return {doc_id:id};}
 if(path==='/api/v1/plugins/install/upload'){tables.plugins.push({name:filePath.split(/[\\/]/u).at(-1)??filePath,activated:true,version:'本地 ZIP'});return {installed:true};}
 if(path==='/api/v1/skills'){tables.skills.push({name:filePath.split(/[\\/]/u).at(-1)??filePath,enabled:false});return {installed:true};}
 throw new Error(`未支持的预览上传路径 ${path}`);
}
export function mockBotRequest(method:HttpMethod,path:string,value:Json|undefined,base:JsonObject,onPersist?:PersistConfig):Json {
 const url=new URL(path,'http://localhost'),p=url.pathname,q=url.searchParams,b=object(value),live=defaultConfig(base);
 const ok:JsonObject={success:true};
 const change=(table:string,idKey:string,id:string,patch:JsonObject,remove=false)=>{const list=tables[table];const n=list.findIndex(x=>x[idKey]===id);if(remove){if(n>=0)list.splice(n,1);}else if(n>=0)list[n]={...list[n],...patch};else list.push({...patch,[idKey]:id});return ok;};
 const values=(key:string)=>array(live[key]).map(object);
 const mutateConfig=(key:string,id:string,config:JsonObject,action:'new'|'update'|'upsert'|'delete')=>{
  if(!id)throw new Error('配置 ID 不能为空');
  const list=values(key),index=list.findIndex(item=>item.id===id);
  if(action==='new'&&index>=0)throw new Error(`配置 ID ${id} 已存在`);
  if(action==='update'&&index<0)throw new Error(`配置 ID ${id} 不存在`);
  if(action==='delete')live[key]=list.filter(item=>item.id!==id);
  else if(index<0)live[key]=[...list,structuredClone({...config,id})];
  else live[key]=list.map((item,i)=>i===index?structuredClone({...config,id}):item);
  persistDefault(onPersist);return ok;
 };
 const providerId=q.get('provider_id')??q.get('id')??string(b.provider_id,string(b.id));
 if((p==='/api/config/provider/list'||p==='/api/v1/providers')&&method==='GET'){
  const roles=q.get('provider_type')?.split(',');
  return {providers:structuredClone(values('provider').map(provider=>({...values('provider_sources').find(source=>source.id===provider.provider_source_id),...provider})).filter(provider=>!roles||roles.includes(string(provider.provider_type))))};
 }
 if(p==='/api/v1/providers/by-id'&&method==='GET')return {provider:structuredClone(values('provider').find(x=>x.id===providerId)??{})};
 if(p==='/api/config/provider/model_list')return {models:['deepseek-chat','deepseek-reasoner','qwen-plus']};
 if(p==='/api/config/provider/check_one'){
  const provider=values('provider').find(item=>item.id===providerId),source=values('provider_sources').find(item=>item.id===provider?.provider_source_id);
  return provider&&provider.enable!==false&&(!provider.provider_source_id||source&&source.enable!==false)?{status:'available'}:{status:'unavailable',error:'未找到已启用的模型或模型来源'};
 }
 if(p==='/api/v1/providers'&&method==='POST')return mutateConfig('provider',string(b.id),b,'new');
 if(p==='/api/v1/providers/by-id'&&method==='PUT')return mutateConfig('provider',providerId,object(b.config),'update');
 if(p==='/api/v1/providers/by-id'&&method==='DELETE')return mutateConfig('provider',providerId,{},'delete');
 if(p.startsWith('/api/config/provider/')&&method==='POST'){
  const action=p.split('/').at(-1);
  if(action==='new'||action==='update'||action==='delete')return mutateConfig('provider',string(b.id),action==='update'?object(b.config):b,action);
 }
 const sourceId=q.get('source_id')??string(b.source_id);
 if(p==='/api/v1/provider-sources'){
  if(method==='GET')return {sources:structuredClone(values('provider_sources'))};
  if(method==='POST'){const config=b.config?object(b.config):b;return mutateConfig('provider_sources',string(config.id),config,'new');}
 }
 if(p==='/api/v1/provider-sources/by-id'){
  if(method==='GET')return {source:structuredClone(values('provider_sources').find(source=>source.id===sourceId)??{})};
  if(method==='PUT')return mutateConfig('provider_sources',sourceId,object(b.config),'upsert');
  if(method==='DELETE')return mutateConfig('provider_sources',sourceId,{},'delete');
 }
 const botId=q.get('bot_id')??string(b.bot_id,string(b.id));
 if(p==='/api/v1/bots'){
  if(method==='GET')return {bots:structuredClone(values('platform'))};
  if(method==='POST'){const config=object(b.config);return mutateConfig('platform',string(config.id),config,'new');}
 }
 if(p==='/api/v1/bots/by-id'){
  if(method==='GET')return {bot:structuredClone(values('platform').find(bot=>bot.id===botId)??{})};
  if(method==='PUT')return mutateConfig('platform',botId,object(b.config),'update');
  if(method==='DELETE')return mutateConfig('platform',botId,{},'delete');
 }
 if(p.startsWith('/api/config/platform/')&&method==='POST'){
  const action=p.split('/').at(-1);
  if(action==='new'||action==='update'||action==='delete')return mutateConfig('platform',string(b.id),action==='update'?object(b.config):b,action);
 }
 if(p==='/api/plugin/get')return {plugins:tables.plugins};
 if(p==='/api/plugin/market_list')return {memory:{name:'astrbot_plugin_memory_companion',display_name:'Memory Companion',desc:'本地长期记忆',author:'menglimi',repo:'https://github.com/menglimi/astrbot_plugin_memory_companion'},group:{name:'astrbot_plugin_group_chat_plus',display_name:'Group Chat Plus',desc:'群聊增强',author:'Him666233',repo:'https://github.com/Him666233/astrbot_plugin_group_chat_plus'}};
 if(p.startsWith('/api/plugin/')){const action=p.split('/').at(-1);if(action==='install'){const name=string(b.url).split('/').at(-1)??'plugin';return change('plugins','name',name,{name,activated:true,version:'本地预览'});}return change('plugins','name',string(b.name),{activated:action==='on'},action==='uninstall');}
 if(p==='/api/v1/plugins/config'){const id=q.get('plugin_id')??string(b.plugin_id);if(method==='GET')return {config:configs[id]??{enable:true,summary_enabled:false,summary_events:24,memory_prompt:'提取值得长期保留的偏好与约定。'},metadata:{}};configs[id]=object(b.config);return ok;}
 if(p==='/api/persona/list')return {items:tables.personas};
 if(p.startsWith('/api/persona/'))return change('personas','persona_id',string(b.persona_id),b,p.endsWith('/delete'));
 if(p==='/api/kb/list')return {items:tables.kb,total:tables.kb.length};
 if(['/api/kb/create','/api/kb/update','/api/kb/delete'].includes(p)){const id=string(b.kb_id,crypto.randomUUID());change('kb','kb_id',id,b,p.endsWith('/delete'));return {kb_id:id};}
 if(p==='/api/kb/document/list'){const list=docs[q.get('kb_id')??'']??[],page=Number(q.get('page')??1);return {items:list.slice((page-1)*20,page*20),total:list.length};}
 if(p==='/api/kb/chunk/list')return {items:(chunks[q.get('doc_id')??'']??[]).slice(0,20)};
 if(p==='/api/kb/document/delete'){docs[string(b.kb_id)]=(docs[string(b.kb_id)]??[]).filter(x=>x.doc_id!==b.doc_id);return ok;}
 if(p.includes('/documents/import-url')){const kb=decodeURIComponent(p.split('/')[4]);return mockUpload('/api/kb/document/upload',string(b.url),{kb_id:kb});}
 if(p==='/api/cron/jobs'){if(method==='GET')return {jobs:tables.jobs};const id=crypto.randomUUID();change('jobs','job_id',id,b);return {job_id:id};}
 if(p.startsWith('/api/cron/jobs/'))return change('jobs','job_id',decodeURIComponent(p.slice('/api/cron/jobs/'.length)),b,method==='DELETE');
 if(p==='/api/v1/config-profiles'){if(method==='GET')return {info_list:Object.keys(profiles).map(id=>({id,conf_id:id,name:string(profiles[id]._name,id)}))};const id=crypto.randomUUID();profiles[id]={...object(b.config),_name:b.name??id};return {id,conf_id:id};}
 if(p.startsWith('/api/v1/config-profiles/')){
  const id=decodeURIComponent(p.slice('/api/v1/config-profiles/'.length));
  if(method==='GET')return {config:structuredClone(profiles[id]??{}),metadata:{}};
  if(method==='DELETE')delete profiles[id];
  else if(method==='PATCH')profiles[id]={...profiles[id],_name:b.name??id};
  else {
   const config=structuredClone(b);
   // AstrBot 4.29.3 update_profile owns these arrays in default_conf, not the payload.
   if(id==='default')for(const key of ['provider_sources','provider','platform'])config[key]=structuredClone(array(live[key]));
   profiles[id]=config;
  }
  if(id==='default'&&method!=='DELETE')persistDefault(onPersist);
  return ok;
 }
 if(p==='/api/v1/config-routes'&&method==='GET')return {routing:{...routes}};
 if(p.startsWith('/api/v1/config-routes/')){const id=decodeURIComponent(p.slice('/api/v1/config-routes/'.length));if(method==='DELETE')delete routes[id];else routes[id]=string(b.config_id);return ok;}
 if(p==='/api/session/list-all-with-status')return {sessions:[{umo:'qq:FriendMessage:100001',session:'qq:FriendMessage:100001',name:'主人 QQ',session_enabled:enabledSessions['qq:FriendMessage:100001']??true,config_id:routes['qq:FriendMessage:100001']??'default'}]};
 if(p==='/api/session/batch-update-service'){for(const v of array(b.umos))enabledSessions[string(v)]=b.session_enabled===true;return ok;}
 if(p==='/api/conversation/list')return {items:[{user_id:'100001',cid:'welcome',title:'第一段对话'}]};
 if(p==='/api/conversation/detail')return {history:[{role:'user',content:'你好'},{role:'assistant',content:'你好，今天想聊什么？'}]};
 if(p==='/api/v1/tools')return {tools:tables.tools};
 if(p.startsWith('/api/v1/tools/'))return change('tools','name',decodeURIComponent(p.split('/')[4]),b);
 if(p==='/api/v1/skills')return {skills:tables.skills};
 if(p==='/api/v1/skills/by-name')return change('skills','name',method==='DELETE'?q.get('skill_name')??'':string(b.skill_name),b,method==='DELETE');
 if(p==='/api/v1/mcp/servers'){if(method==='GET')return {servers:tables.servers};return change('servers','name',string(b.name),object(b.config));}
 if(p==='/api/v1/mcp/servers/by-name')return change('servers','name',method==='DELETE'?q.get('server_name')??'':string(b.server_name),object(b.config),method==='DELETE');
 if(p==='/api/v1/mcp/servers/enabled')return change('servers','name',string(b.server_name),{enabled:b.enabled??false,active:b.enabled??false});
 if(p==='/api/v1/mcp/servers/test')return {connected:true};
 if(p==='/api/stat/get')return {message_count:128,platform_count:1,plugin_count:tables.plugins.length,memory:{process:416},running:true};
 if(p==='/api/qq-list')return {success:true,list:[]};
 throw new Error(`预览适配器尚未支持 ${method} ${p}`);
}
export function previewPersonas(){return tables.personas;}
export function mockDefaultPersona(id:string,base:JsonObject,onPersist?:PersistConfig){const live=defaultConfig(base),runner=object(live.agent_runner),config=object(runner.config);live.agent_runner={...runner,config:{...config,persona:{...object(config.persona),persona_id:id}}};persistDefault(onPersist);}
export function mockLegacy(kind:'plugins'|'kb'|'jobs'):Json{return tables[kind];}
export function previewSetPrefs(memory:boolean,group:boolean){for(const p of tables.plugins){if(p.name==='astrbot_plugin_memory_companion')p.activated=memory;if(p.name==='astrbot_plugin_group_chat_plus')p.activated=group;}}
export function mockRows(value:Json):JsonObject[]{return array(value).map(object);}
