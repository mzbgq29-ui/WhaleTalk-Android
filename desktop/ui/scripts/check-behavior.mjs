import fs from 'node:fs';
import vm from 'node:vm';
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import ts from 'typescript';
const base=new URL('../src/',import.meta.url);
function module(path,dependencies={},globals={}){const code=ts.transpileModule(fs.readFileSync(new URL(path,base),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;const exports={};vm.runInNewContext(code,{exports,require:name=>{assert(name in dependencies,`Missing dependency ${name}`);return dependencies[name];},crypto:webcrypto,URL,URLSearchParams,structuredClone,...globals});return exports;}
const config=module('api/config.ts'),updates=module('api/configUpdates.ts',{'./config':config});
const input={...config.defaultModel,owner:'100001',key:'synthetic-test-key',friends:'100002',groups:'123456789'};
const samples=fs.readFileSync(new URL('../../../core/src/test/resources/reply-rules.txt',import.meta.url),'utf8').trimEnd().split(/\r?\n/).slice(1);
assert(samples.length);
for(const row of samples){
  const [recipient,group,mentions,needsWake,mentionOnly,message,expected]=row.split('\t');
  const options={...input.options,friendNeedsWake:needsWake==='1',groupMentionOnly:mentionOnly==='1'};
  const request={...input,groups:'200001',recipient,group:group==='1',mentionsBot:mentions==='1',options,message};
  assert.equal(config.evaluateRule(request),expected,row);
  const applied=config.buildConfig({},request);
  assert.deepEqual(Array.from(applied.wake_prefix),options.groupMentionOnly?['/']:['鲸语','/']);
  assert.equal(applied.platform_settings.friend_message_needs_wake_prefix,options.friendNeedsWake);
}
const original=config.buildConfig({},input);original.kb_names=['book'];original.agent_runner.config.persona={persona_id:'real-live-persona'};original.agent_runner.config.misc.extra='retained';original.extra={keep:true};
const changed=updates.applyModelFields(original,{...input,model:'new-model'});
assert.equal(changed.provider.find(x=>x.id==='bigfish-chat').model,'new-model');
assert.equal(changed.agent_runner.config.persona.persona_id,'real-live-persona');assert.equal(changed.agent_runner.config.misc.extra,'retained');assert.deepEqual(changed.kb_names,['book']);assert.deepEqual(changed.extra,{keep:true});
const rules=updates.applyRuleFields(original,{...input,options:{...input.options,groupMemberIdentity:false}});
assert.equal(rules.provider_settings.identifier,false);assert.deepEqual(rules.agent_runner,original.agent_runner);assert.deepEqual(rules.provider,original.provider);assert.deepEqual(rules.provider_sources,original.provider_sources);
const calls=[];let fail=false;
const api={studio_bot_request:async(method,path,payload)=>{calls.push({method,path,payload});if(path.includes('model_list')){if(fail)throw new Error('synthetic upstream failure');return {models:['z','a']};}if(path.includes('check_one'))return {status:'available'};return null;}};
const models=module('api/models.ts',{'./bridge':{api},'./config':config});
assert.deepEqual(Array.from(await models.discoverModels(input.endpoint,input.key,'')),['a','z']);assert.equal(calls[0].path,'/api/config/provider/new');assert.equal(calls.at(-1).path,'/api/config/provider/delete');assert.equal(calls[0].payload.id,calls.at(-1).payload.id);
fail=true;await assert.rejects(()=>models.discoverModels(input.endpoint,input.key,''),/synthetic upstream failure/);assert.equal(calls.at(-1).path,'/api/config/provider/delete','Temporary provider must also be removed after an upstream failure');
const mock=module('api/mockBot.ts',{'./config':config});
mock.mockBotRequest('POST','/api/v1/mcp/servers',{name:'test',config:{active:false}},original);mock.mockBotRequest('PATCH','/api/v1/mcp/servers/enabled',{server_name:'test',enabled:true},original);assert.equal(mock.mockBotRequest('GET','/api/v1/mcp/servers',undefined,original).servers[0].active,true);
mock.mockBotRequest('POST','/api/session/batch-update-service',{umos:['qq:FriendMessage:100001'],session_enabled:false},original);assert.equal(mock.mockBotRequest('GET','/api/session/list-all-with-status',undefined,original).sessions[0].session_enabled,false);
mock.mockBotRequest('PUT','/api/v1/config-routes/exact-umo',{config_id:'independent-profile'},original);assert.equal(mock.mockBotRequest('GET','/api/v1/config-routes',undefined,original).routing['exact-umo'],'independent-profile');

const {applyConfigUpdate}=module('api/configApply.ts',{'./bridge':{api:{}},'./config':config});
const options={deferred:false,pending:false,reloadModel:true};
const profilePath='/api/v1/config-profiles/default';
const patch=baseline=>updates.applyModelFields(baseline,input);
const normalize=value=>JSON.parse(JSON.stringify(value));
const equal=(actual,expected,message)=>assert.deepEqual(normalize(actual),normalize(expected),message);
const modelOf=doc=>doc.provider.find(p=>p.id==='bigfish-chat');
const sourceOf=doc=>doc.provider_sources.find(p=>p.id==='bigfish-source');
const bridgeOf=doc=>doc.platform.find(p=>p.type==='aiocqhttp'&&['qq','napcat'].includes(p.id));
function fixture(base={},settings={}) {
  const bot=module('api/mockBot.ts',{'./config':config});
  let disk=structuredClone(base);
  const history=[];
  const state={running:true,snowRunning:true,onebotChanged:false,failPath:'',failAfter:false,restartFail:false,invalidProfile:false,...settings};
  bot.mockStartBot(settings.live??base);
  const request=(method,path,payload)=>{
    history.push({method,path,payload:structuredClone(payload)});
    if(state.invalidProfile&&method==='GET'&&path===profilePath)return {config:[]};
    if(state.failPath===path&&!state.failAfter)throw new Error('synthetic hot failure');
    const result=bot.mockBotRequest(method,path,payload,disk,next=>{disk=next;});
    if(state.failPath===path&&state.failAfter)throw new Error('synthetic load failure after persist');
    return result;
  };
  const host={
    config_transaction: async()=>{},
    runtime_snapshot:async()=>{history.push({path:'runtime_snapshot'});return {astrbot:{running:state.running},snowluma:{running:state.snowRunning}};},
    config_read:async()=>{history.push({path:'config_read'});return {value:structuredClone(disk)};},
    config_write:async doc=>{history.push({path:'config_write'});disk=structuredClone(doc.value);},
    studio_bot_request:async(...args)=>request(...args),
    config_preview_onebot:async()=>{history.push({path:'config_preview_onebot'});if(state.failPath==='preview')throw new Error('synthetic preview failure');return {files:state.onebotChanged?[{name:'onebot.json',created:false,changes:[{path:'/ws/uri',before:null,after:'synthetic'}]}]:[]};},
    runtime_restart:async service=>{history.push({path:'runtime_restart',service});if(state.restartFail)throw new Error('synthetic restart failure');state.onebotChanged=false;},
  };
  return {bot,host,history,state,request,disk:()=>disk,live:()=>request('GET',profilePath).config};
}

// The model form owns vision. A stale form must not revert newer reply rules, or vice versa.
const latestRules=config.buildConfig(original,{
  ...input,friends:'100003',groups:'200002',options:{...input.options,friendNeedsWake:true,wakeWord:'小海鲸',replyWithQuote:true},
});
for(const mode of ['hot','deferred','offline']){
  const target=fixture(latestRules,{running:mode!=='offline'});
  for(const vision of [true,false]){
    const draft={...input,options:{...input.options,vision}};
    const result=await applyConfigUpdate(base=>updates.applyModelFields(base,draft),{...options,deferred:mode==='deferred'},target.host);
    assert.equal(result.pending,mode!=='hot');
    const stored=target.disk();
    assert.equal(config.readModel(stored).options.vision,vision,mode);
    equal(modelOf(stored).modalities,vision?['text','image']:['text']);
    assert.equal(stored.provider_settings.max_quoted_fallback_images,vision?2:0);
    equal(stored.platform_settings,latestRules.platform_settings);
    equal(stored.wake_prefix,latestRules.wake_prefix);
    if(mode==='hot')equal(modelOf(target.live()).modalities,modelOf(stored).modalities);
    else assert(!target.history.some(call=>call.method),'Offline and deferred changes stay on disk');
    const afterRules=updates.applyRuleFields(stored,{...input,options:{...input.options,vision:!vision}});
    equal(afterRules.provider,stored.provider);
    assert.equal(afterRules.provider_settings.max_quoted_fallback_images,vision?2:0);
  }
}

// The original save order must actually reproduce the reported v4.29.3 regression.
const broken=fixture({provider_sources:[],provider:[],platform:[]});
await broken.host.config_write({value:original});
broken.request('PUT',profilePath,original);
for(const key of ['provider_sources','provider','platform'])equal(broken.disk()[key],[],`Legacy PUT must erase unsynchronized ${key}`);
assert.equal(config.hasConfiguredChatModel(broken.disk()),false);

// Disk can already contain a provider that was never registered in the running bot.
const first=fixture(original,{live:{provider_sources:[],provider:[],platform:[],extra:{live:true}},onebotChanged:true});
const applied=await applyConfigUpdate(patch,options,first.host);
equal(applied,{pending:false,bridgeRestarted:true});
equal(first.history.filter(call=>call.method&&call.method!=='GET').map(call=>[call.method,call.path]),[
  ['PUT','/api/v1/provider-sources/by-id'],['POST','/api/config/provider/new'],['POST','/api/v1/bots'],['PUT',profilePath],
]);
assert(!first.history.some(call=>call.path==='config_write'),'Hot saves must let AstrBot persist its own live config');
assert.equal(first.history.at(-1).path,'runtime_restart');assert.equal(first.history.at(-1).service,'SNOWLUMA');
assert.equal(first.disk().extra.live,true);assert.equal(config.hasConfiguredChatModel(first.disk()),true);
assert.equal(first.request('GET','/api/config/provider/check_one?id=bigfish-chat').status,'available');
for(const key of ['provider_sources','provider','platform'])equal(first.disk()[key],first.live()[key]);

// Existing entries use update; disabled managed entries are restored; other resources survive.
const disabled=structuredClone(original);
sourceOf(disabled).enable=false;modelOf(disabled).enable=false;
Object.assign(modelOf(disabled),{api_base:'https://old.example/v1',key:['old-model-key'],custom_headers:{'X-Old':'override'}});
disabled.provider.push({id:'unrelated',type:'openai_chat_completion',provider_type:'chat_completion',enable:false,model:'other'});
disabled.provider_sources.push({id:'unrelated-source',enable:false,extra:'preserved'});
const existing=fixture(disabled);
await applyConfigUpdate(patch,options,existing.host);
assert.equal(sourceOf(existing.disk()).enable,true);assert.equal(modelOf(existing.disk()).enable,true);
for(const field of ['api_base','key','custom_headers'])assert(!(field in modelOf(existing.disk())),`${field} must not override the managed source`);
assert(existing.history.some(call=>call.path==='/api/config/provider/update'));
assert(!existing.history.some(call=>call.path==='/api/config/provider/new'||call.path.startsWith('/api/v1/bots')||call.path==='runtime_restart'));
equal(existing.disk().provider.find(p=>p.id==='unrelated'),disabled.provider.at(-1));
equal(existing.disk().agent_runner.config.persona,original.agent_runner.config.persona);
equal(existing.disk().kb_names,original.kb_names);

// Existing napcat bridge settings remain intact; changed bridge settings are sent to bots.
const napcat=structuredClone(original);Object.assign(bridgeOf(napcat),{id:'napcat',ws_reverse_port:6288,ws_reverse_token:'existing-secret'});
const kept=fixture(napcat);await applyConfigUpdate(patch,options,kept.host);
equal(bridgeOf(kept.disk()),bridgeOf(napcat));assert(!kept.history.some(call=>call.path.startsWith('/api/v1/bots')));
const moved=fixture(napcat,{onebotChanged:true});
await applyConfigUpdate(baseline=>{const next=patch(baseline);bridgeOf(next).ws_reverse_port=6399;return next;},options,moved.host);
assert(moved.history.some(call=>call.method==='PUT'&&call.path==='/api/v1/bots/by-id'&&call.payload.bot_id==='napcat'));
assert.equal(bridgeOf(moved.disk()).ws_reverse_port,6399);
const conflict={platform:[{id:'qq',type:'other',enable:true}]};
assert.throws(()=>patch(conflict),/平台 ID qq/);

// Rules may add a missing bridge without creating/re-enabling a model or altering its tuning.
const rulesBase=structuredClone(disabled);rulesBase.platform=[];
const ruleHost=fixture(rulesBase,{onebotChanged:true});
await applyConfigUpdate(baseline=>updates.applyRuleFields(baseline,{...input,options:{...input.options,groupMemberIdentity:false}}),{deferred:false,pending:false},ruleHost.host);
equal(ruleHost.disk().provider,rulesBase.provider);equal(ruleHost.disk().provider_sources,rulesBase.provider_sources);
equal(ruleHost.disk().agent_runner,rulesBase.agent_runner);assert.equal(ruleHost.disk().provider_settings.identifier,false);
assert(ruleHost.history.some(call=>call.path==='/api/v1/bots'));
assert(!ruleHost.history.some(call=>/provider\/(?:new|update)/u.test(call.path)));

// Offline/deferred writes preserve the latest disk state and never touch live providers.
for(const settings of [{running:false},{running:true}]){
  const local=fixture({...original,extra:{disk:'latest'}},settings);
  const result=await applyConfigUpdate(patch,{...options,deferred:settings.running,pending:true},local.host);
  assert.equal(result.pending,true);assert(local.history.some(call=>call.path==='config_write'));
  assert(!local.history.some(call=>call.method));assert.equal(local.disk().extra.disk,'latest');
}
const pending=fixture(original);
await assert.rejects(()=>applyConfigUpdate(patch,{...options,pending:true},pending.host),/等待下次启动/);
assert(!pending.history.some(call=>call.method||call.path==='config_write'));
for(const settings of [{invalidProfile:true},{failPath:'preview'}]){
  const invalid=fixture(original,settings);
  await assert.rejects(()=>applyConfigUpdate(patch,options,invalid.host));
  assert(!invalid.history.some(call=>call.method&&call.method!=='GET'||call.path==='config_write'));
}

// A partial hot failure stops before profile PUT; retry handles persisted-but-unloaded models.
for(const failPath of ['/api/v1/provider-sources/by-id','/api/config/provider/new','/api/v1/bots',profilePath]){
  const partial=fixture({provider_sources:[],provider:[],platform:[]});
  // GET default must work; inject a profile failure only for PUT.
  const native=partial.host.studio_bot_request;
  let failOnce=true;
  partial.host.studio_bot_request=async(method,path,...args)=>{
    const value=await native(method,path,...args);
    if(failOnce&&method!=='GET'&&path===failPath){failOnce=false;throw new Error('synthetic persisted failure');}
    return value;
  };
  await assert.rejects(()=>applyConfigUpdate(patch,options,partial.host),/部分改动可能已保存/);
  assert(!partial.history.some(call=>call.path==='config_write'||call.path==='runtime_restart'));
  if(failPath!==profilePath)assert(!partial.history.some(call=>call.path===profilePath&&call.method==='PUT'));
  const retryStart=partial.history.length;
  await applyConfigUpdate(patch,options,partial.host);
  assert.equal(config.hasConfiguredChatModel(partial.disk()),true);
  assert(partial.history.slice(retryStart).some(call=>/provider\/(?:new|update)/u.test(call.path)));
  if(failPath==='/api/v1/bots')assert(partial.history.slice(retryStart).some(call=>call.path==='/api/v1/bots/by-id'));
}
const restart=fixture({}, {onebotChanged:true,restartFail:true});
await assert.rejects(()=>applyConfigUpdate(patch,options,restart.host),/配置已应用，但 QQ 桥接同步未完成/);
assert.equal(config.hasConfiguredChatModel(restart.disk()),true);
restart.state.restartFail=false;await applyConfigUpdate(patch,options,restart.host);
const stoppedBridge=fixture({}, {onebotChanged:true,snowRunning:false});
await applyConfigUpdate(patch,options,stoppedBridge.host);
assert(!stoppedBridge.history.some(call=>call.path==='runtime_restart'));

// Readiness must reflect an enabled selected chat provider with a usable source.
assert.equal(config.hasConfiguredChatModel({admins_id:['100001']}),false);
assert.equal(config.hasConfiguredChatModel(disabled),false);
assert.equal(config.hasConfiguredChatModel(original),true);
const inheritedRole=structuredClone(original);delete modelOf(inheritedRole).provider_type;
assert.equal(config.hasConfiguredChatModel(inheritedRole),true,'Source supplies the provider capability when omitted on the model');
for(const alter of [doc=>{doc.provider=[];},doc=>{doc.provider_sources=[];},doc=>{sourceOf(doc).enable=false;},doc=>{modelOf(doc).enable=false;},doc=>{modelOf(doc).provider_type='embedding';},doc=>{doc.agent_runner.config.model.provider_id='missing';}]){
  const invalid=structuredClone(original);alter(invalid);assert.equal(config.hasConfiguredChatModel(invalid),false);
}

// Testing proves connectivity only: no temporary provider is left registered after cleanup.
const temporary=fixture(original);
const temporaryModels=module('api/models.ts',{'./bridge':{api:temporary.host},'./config':config});
await temporaryModels.testModelConnection(input.endpoint,input.model,input.key,'');
assert(!temporary.live().provider.some(provider=>provider.id.startsWith('whaletalk-test-')));
equal(temporary.disk().provider,original.provider);
let cleanupFails=true;
const failedModels=module('api/models.ts',{'./bridge':{api:{studio_bot_request:async(method,path)=>{
  if(path.endsWith('/new'))throw new Error('synthetic creation failure');
  if(path.endsWith('/delete')&&cleanupFails)throw new Error('synthetic cleanup failure');
}}},'./config':config});
await assert.rejects(()=>failedModels.discoverModels(input.endpoint,input.key,''),/synthetic creation failure.*未能清理/u);
cleanupFails=false;await assert.rejects(()=>failedModels.discoverModels(input.endpoint,input.key,''),/synthetic creation failure/u);
// Exercise the actual bridge: omitted flag must retain compatibility; deferred flag crosses IPC.
const ipcCalls=[];
const nativeBridge=module('api/bridge.ts',{
  '@tauri-apps/api/core':{invoke:async(command,args)=>{ipcCalls.push({command,args});return args.prefs;}},
  '@tauri-apps/api/event':{},
},{window:{__TAURI_INTERNALS__:{}}});
await nativeBridge.api.system_set_prefs({theme:'dark'});
await nativeBridge.api.system_set_prefs({theme:'dark'},true);
equal(ipcCalls.map(call=>call.args.deferApplication),[false,true]);
console.log('PASS: AstrBot overwrite reproduction; hot create/update, re-enable, source overrides, live rebasing, OneBot sync, rules isolation, deferred/offline saves, partial failure retries, readiness and temporary provider cleanup.');

const localInput={...input,owner:'',friends:'',groups:''};
config.validateModel(localInput);
const localChat=updates.applyModelFields({admins_id:[],platform:[]},localInput);
assert(config.hasConfiguredChatModel(localChat));
equal(localChat.admins_id,[]);equal(localChat.platform,[]);
assert(!localChat.platform_settings?.id_whitelist);
const bound=updates.applyModelFields({...localChat,admins_id:['astrbot']},input);
equal(bound.admins_id,[input.owner,'astrbot']);assert(bridgeOf(bound).enable);
assert.throws(()=>updates.applyModelFields(bound,localInput),/解除原绑定/u);
assert.throws(()=>config.validateModel({...localInput,owner:'bad'}));

const edited=fixture(changed);
await assert.rejects(()=>applyConfigUpdate(patch,{...options,preview:original},edited.host),/重新预览/u);
assert(!edited.history.some(c=>c.method && c.method!=='GET'));
const otherEdit=fixture(latestRules);
await applyConfigUpdate(patch,{...options,preview:original},otherEdit.host);
equal(otherEdit.disk().platform_settings,latestRules.platform_settings);

{
  const {ChatTurn,ownsSession,searchMessages,commandDraft}=module('api/chat.ts',{'./config':config});
  const conversation=[{content:'灯塔'},{content:'WhaleTalk'}];
  assert.equal(searchMessages(conversation,true,'无匹配').length,0);
  assert.equal(searchMessages(conversation,true,' whale ').length,1);
  assert.equal(searchMessages(conversation,false,'无匹配'),conversation);
  assert.equal(commandDraft('查资料','灯塔'),'/鲸语 查资料 灯塔');
  assert.equal(commandDraft('接着',''),'/鲸语 接着 ');
  assert.equal(commandDraft('书签','未发送的草稿'),null);
  assert.equal(commandDraft('记下','x'.repeat(32000)),null);
  const mine={session_id:'B',creator:'me',platform_id:'webchat',is_group:0};
  assert(ownsSession(mine,'B','me')); assert(!ownsSession(mine,'B','other'));assert(!ownsSession(mine,'A','me'));
  const turn=new ChatTurn('B','second',true);
  const frame=data=>turn.accept({session:'B',requestId:'second',data});
  assert.equal(turn.accept({session:'B',requestId:'first',done:true}),'ignored');
  for(const chain_type of ['reasoning','think','tool_call','tool_call_result'])frame({type:'plain',chain_type,data:'hidden'});
  assert.equal(turn.text,'');frame({type:'plain',data:'ok'});frame({type:'complete'});assert(!turn.verified);
  frame({type:'end',modelReply:true});assert.equal(turn.accept({session:'B',requestId:'second',done:true}),'done');assert(turn.verified);
  const interrupted=new ChatTurn('B','third',true);
  interrupted.accept({session:'B',requestId:'third',data:{type:'plain',data:'partial'}});
  assert.equal(interrupted.accept({session:'B',requestId:'third',done:true}),'failed');assert(!interrupted.verified);assert.equal(interrupted.text,'partial');
}
