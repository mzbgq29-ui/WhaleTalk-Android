import { useEffect, useState } from 'react';
import { Check, FlaskConical, ListFilter, Save } from 'lucide-react';
import { api } from '../api/bridge';
import { defaultModel, parseHeaders, readModel, validateModel } from '../api/config';
import { discoverModels, testModelConnection } from '../api/models';
import type { ConfigDocument, ModelConfigRequest } from '../api/types';
import { useApp } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { LiquidSwitch } from '../components/glass/LiquidSwitch';
import { LiquidModal } from '../components/glass/LiquidModal';
import { Field, PageHeader, SectionTitle } from '../components/ui';
import { applyModelFields } from '../api/configUpdates';
import { applyConfigUpdate } from '../api/configApply';
import { Providers } from './Providers';
const presets=[['DeepSeek','https://api.deepseek.com/v1','deepseek-chat','https://platform.deepseek.com/'],['阿里云百炼','https://dashscope.aliyuncs.com/compatible-mode/v1','qwen-plus','https://bailian.console.aliyun.com/'],['硅基流动','https://api.siliconflow.cn/v1','deepseek-ai/DeepSeek-V3.2','https://cloud.siliconflow.cn/'],['OpenAI','https://api.openai.com/v1','gpt-4.1-mini','https://platform.openai.com/']];
export function Model({providers=false}:{providers?:boolean}) {return providers?<Providers/>:<MainModel/>;}
function MainModel() {
  const {config,refreshConfig,refresh,run,busy,notify,setPending,pending,runtime,navigate}=useApp();
  const [draft,setDraft]=useState<ModelConfigRequest>(defaultModel),[headers,setHeaders]=useState(''),[models,setModels]=useState<string[]>([]),[preview,setPreview]=useState<{document:ConfigDocument;baseline:ConfigDocument;changes:string[];files:string[];input:ModelConfigRequest}|null>(null),[deferred,setDeferred]=useState(false);
  useEffect(()=>{const saved=readModel(config.value);setDraft({...saved,key:''});setHeaders(saved.customHeaders.map(([k,v])=>`${k}: ${v}`).join('\n'));},[config]);
  const update=(patch:Partial<ModelConfigRequest>)=>setDraft(old=>({...old,...patch}));
  const saved=readModel(config.value);
  const canTest=!!runtime?.astrbot.ready&&!pending;
  const request=()=>{if(draft.endpoint!==saved.endpoint&&!draft.key)throw new Error('更换服务商后请填写对应 API Key');return {...draft,key:draft.key||saved.key,customHeaders:parseHeaders(headers)};};
  const review=()=>run('预览模型改动',async()=>{const input=request();validateModel(input);await api.config_validate_model(input);const old=readModel(config.value),changes:string[]=[];for(const [key,label] of [['owner','主人 QQ'],['endpoint','API 地址'],['model','模型名称'],['key','API Key（已隐藏）'],['customHeaders','请求头（已隐藏）']] as const)if(JSON.stringify(old[key])!==JSON.stringify(input[key]))changes.push(label);if(old.options.vision!==input.options.vision)changes.push(input.options.vision?'开启云端识图':'关闭云端识图');if(!changes.length)changes.push('重新启用并应用默认聊天模型');const document={value:applyModelFields(config.value,input)},diff=await api.config_preview_onebot(document);setPreview({document,baseline:config,changes,files:diff.files.map(f=>f.name),input});});
  const confirm=()=>run('保存模型配置',async()=>{
    if(!preview)return;
    const result=await applyConfigUpdate(baseline=>applyModelFields(baseline,preview.input),{deferred,pending,reloadModel:true,preview:preview.baseline.value,onPending:setPending});
    setPending(result.pending);await refreshConfig();await refresh();setPreview(null);setDraft(old=>({...old,key:''}));
    notify(result.pending?'已保存，下次启动生效':result.bridgeRestarted?'模型已应用，QQ 桥接已重新连接':'配置已保存并应用','success');
  });
  return (
    <div className="page">
      <PageHeader title="云端模型" description="保存默认聊天模型与主人账号" actions={<LiquidOutlinedButton small onClick={()=>navigate('home','setup')}>初次设置</LiquidOutlinedButton>}/>
      <div className="stack">
        <LiquidPanel>
          <SectionTitle title="服务商"/>
          <div className="tabs">{presets.map(([name,endpoint,model])=><LiquidChoice key={name} selected={draft.endpoint===endpoint} onClick={()=>{update({endpoint,model,key:''});setHeaders('');setModels([]);}}>{name}</LiquidChoice>)}</div>
          <div className="form-grid" style={{marginTop:16}}>
            <Field label="API 地址" value={draft.endpoint} onChange={endpoint=>{update({endpoint,key:''});setHeaders('');setModels([]);}} hint="填写服务商的 OpenAI 兼容 Base URL。"/>
            <Field label="模型名称" value={draft.model} onChange={model=>update({model})} hint="填写服务商给出的聊天模型 ID。"/>
            <Field label="API Key" secret value={draft.key} onChange={key=>update({key})} placeholder={draft.endpoint===saved.endpoint&&saved.key?'留空沿用此地址已保存的密钥':'填写服务商控制台生成的密钥'}/>
            <Field label="主人 QQ" value={draft.owner} onChange={owner=>update({owner})} hint="填写日常使用的 QQ 号，机器人小号在托管窗口登录。"/>
          </div>
          <div className="stack tight" style={{marginTop:16}}>
            <LiquidSwitch title="云端识图" description="开启后图片会发送给所选服务商。请使用支持视觉输入的聊天模型，可能产生额外费用。" checked={draft.options.vision} onChange={vision=>update({options:{...draft.options,vision}})}/>
            <p className="field-hint">连接测试只检查文字请求。保存并应用后，用主人 QQ 私聊发一张普通静态图片。动态表情无法识别时，可以改发截图。</p>
          </div>
          <div className="toolbar" style={{marginTop:14}}>
            <LiquidOutlinedButton small disabled={!!busy||!canTest} onClick={()=>void run('拉取模型列表',async()=>{const input=request();setModels(await discoverModels(input.endpoint,input.key,headers));})}><ListFilter size={14}/>拉取模型列表</LiquidOutlinedButton>
            <LiquidOutlinedButton small disabled={!!busy||!canTest} onClick={()=>void run('实测模型连接',async()=>{const input=request();validateModel(input);await api.config_validate_model(input);const start=performance.now();await testModelConnection(input.endpoint,input.model,input.key,headers);notify(`连接测试通过 · ${Math.round(performance.now()-start)} ms`,'success');})}><FlaskConical size={14}/>测试连接</LiquidOutlinedButton>
            <LiquidButton small disabled={!!busy} onClick={()=>void review()}><Save size={14}/>预览改动</LiquidButton>
          </div>
          <p className="field-hint">{canTest?'连接测试使用本机引擎，可能消耗少量额度。测试按钮不会保存表单。':pending?'配置已保存，启动或重启思考引擎后可测试。':'思考引擎未就绪。首次设置时可先保存，返回「初次设置」启动本机对话。'}</p>
          {models.length>0&&<select aria-label="选择服务商模型" value={draft.model} onChange={e=>update({model:e.target.value})}><option value={draft.model}>{draft.model}</option>{models.filter(model=>model!==draft.model).map(model=><option key={model}>{model}</option>)}</select>}
        </LiquidPanel>
        <div className="grid-2">
          <LiquidPanel><SectionTitle title="填写教程"/><ol className="guide-list"><li>在服务商控制台开通 API 额度并创建 API Key。</li><li>复制接口地址和聊天模型 ID。服务商没有模型列表时可手动填写。</li><li>点击「预览改动」与「确认保存」。然后返回「初次设置」试发「你好」。</li></ol><div className="toolbar">{presets.map(([name,,,url])=><button key={name} className="text-button" onClick={()=>void run('打开服务商',()=>api.system_open_external(url))}>{name} ↗</button>)}</div></LiquidPanel>
          <LiquidPanel><SectionTitle title="自定义请求头（可选）"/><Field label="每行 Name: Value，或 JSON 对象" value={headers} onChange={setHeaders} multiline rows={5}/></LiquidPanel>
        </div>
      </div>
      <LiquidModal open={!!preview} title="确认模型配置改动" onClose={()=>setPreview(null)}>
        {preview?.changes.map(change=><p className="row" key={change}><Check size={14} className="primary-text"/>{change}</p>)}
        {!runtime?.astrbot.running&&<p className="field-hint">保存后，配置会在启动思考引擎时生效。</p>}
        {!!preview?.files.length&&!!runtime?.snowluma.running&&<p className="field-hint">立即应用时需要重新连接 QQ 桥接。</p>}
        {!!runtime?.astrbot.running&&<div className="tabs" style={{marginTop:16}}><LiquidChoice selected={!deferred} onClick={()=>setDeferred(false)}>立即应用</LiquidChoice><LiquidChoice selected={deferred} onClick={()=>setDeferred(true)}>下次启动生效</LiquidChoice></div>}
        <div className="modal-actions"><LiquidButton disabled={!!busy} onClick={()=>void confirm()}>确认保存</LiquidButton></div>
      </LiquidModal>
    </div>
  );
}
