import { useEffect, useState } from 'react';
import { ArrowRight, Check, Cloud, FlaskConical, Info, Save, ShieldCheck } from 'lucide-react';
import { api, isTauri } from '../api/bridge';
import { buildConfig, defaultModel, parseHeaders, readModel, validateModel } from '../api/config';
import type { ConfigDocument, ModelConfigRequest } from '../api/types';
import { useApp } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { LiquidModal } from '../components/glass/LiquidModal';
import { Field, PageHeader, SectionTitle } from '../components/ui';

const presets = [
  { name: 'DeepSeek', endpoint: 'https://api.deepseek.com/v1', model: 'deepseek-chat', desc: '通用对话，轻松开始', url: 'https://platform.deepseek.com/' },
  { name: '阿里云百炼', endpoint: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: 'qwen-plus', desc: '通义千问，中文理解', url: 'https://bailian.console.aliyun.com/' },
  { name: '硅基流动', endpoint: 'https://api.siliconflow.cn/v1', model: 'deepseek-ai/DeepSeek-V3.2', desc: '一个入口，多种模型', url: 'https://cloud.siliconflow.cn/' },
  { name: '智谱', endpoint: 'https://open.bigmodel.cn/api/paas/v4', model: 'glm-4-flash', desc: '灵活的轻量模型', url: 'https://open.bigmodel.cn/' },
  { name: 'OpenAI', endpoint: 'https://api.openai.com/v1', model: 'gpt-4.1-mini', desc: '丰富的工具与多模态能力', url: 'https://platform.openai.com/' },
];
export function Model({ providers = false }: { providers?: boolean }) {
  const { config, runtime, refreshConfig, refresh, run, busy, notify, setPending, navigate } = useApp();
  const [draft, setDraft] = useState<ModelConfigRequest>(defaultModel), [headers, setHeaders] = useState(''), [tested, setTested] = useState(false);
  const [preview, setPreview] = useState<{ document: ConfigDocument; changes: string[]; files: string[] } | null>(null), [deferred, setDeferred] = useState(false);
  useEffect(() => {
    const saved = readModel(config.value), presetIndex = sessionStorage.getItem('whaletalk-preset');
    const preset = presetIndex !== null ? presets[Number(presetIndex)] : undefined;
    setDraft({ ...saved, ...(preset ? { endpoint: preset.endpoint, model: preset.model } : {}), key: '' });
    setHeaders(saved.customHeaders.map(([k, v]) => `${k}: ${v}`).join('\n')); sessionStorage.removeItem('whaletalk-preset');
  }, [config]);
  const update = (patch: Partial<ModelConfigRequest>) => { setDraft(old => ({ ...old, ...patch })); setTested(false); };
  const request = (): ModelConfigRequest => ({ ...draft, key: draft.key || readModel(config.value).key, customHeaders: parseHeaders(headers) });
  const test = () => run('检查模型连接', async () => { const input = request(); validateModel(input); await api.config_validate_model(input); setTested(true); notify(isTauri ? '配置格式校验通过；当前宿主尚未提供云端连接实测' : '演示连接通过 · 248 毫秒 · 配置未保存', 'success'); });
  const review = () => run('检查配置改动', async () => {
    const input = request(); validateModel(input); await api.config_validate_model(input);
    const old = readModel(config.value), changes: string[] = [];
    if (old.owner !== input.owner) changes.push('主人 QQ'); if (old.endpoint !== input.endpoint) changes.push('API 地址'); if (old.model !== input.model) changes.push('模型名称'); if (old.key !== input.key) changes.push('API 密钥（已隐藏）'); if (JSON.stringify(old.customHeaders) !== JSON.stringify(input.customHeaders)) changes.push('自定义请求头（内容已隐藏）');
    if (!changes.length) { notify('设置没有改动'); return; }
    const document = { value: buildConfig(config.value, input) }; const onebot = await api.config_preview_onebot(document);
    setPreview({ document, changes, files: onebot.files.map(f => f.name) }); setDeferred(false);
  });
  const confirm = () => run(deferred ? '保存待生效设置' : '应用模型设置', async () => {
    if (!preview) return;
    await api.config_write(preview.document);
    setPending(deferred || !runtime?.astrbot.running);
    if (!deferred && runtime?.astrbot.running) { await api.runtime_restart('ASTRBOT'); await refresh(); setPending(false); }
    setPreview(null); update({ key: '' }); await refreshConfig();
    notify(deferred ? '已保存，下次启动 AstrBot 时生效' : runtime?.astrbot.running ? '模型设置已应用，引擎已重启' : '已保存，启动服务后生效', 'success');
  });
  if (providers) return <div className="page"><PageHeader eyebrow="FIND YOUR THINKING PARTNER" title="给鲸语，选一颗好奇的心" description="常用服务商预设，也支持其他 OpenAI 兼容接口。" /><div className="grid-2">{presets.map((p, i) => <LiquidPanel key={p.name}><div className="row between"><span className="tool-icon" style={{ margin: 0 }}><Cloud size={21} /></span>{readModel(config.value).endpoint === p.endpoint && <span className="badge green">当前服务商</span>}</div><h2 style={{ margin: '17px 0 7px' }}>{p.name}</h2><p className="muted" style={{ fontSize: 12 }}>{p.desc}</p><p className="mono muted" style={{ margin: '11px 0 21px', overflowWrap: 'anywhere' }}>{p.model}</p><div className="row between"><a href={p.url} target="_blank" rel="noreferrer" className="text-button">服务商控制台 ↗</a><LiquidOutlinedButton small onClick={() => { sessionStorage.setItem('whaletalk-preset', String(i)); navigate('settings', 'model'); }}>使用此预设 <ArrowRight size={13} /></LiquidOutlinedButton></div></LiquidPanel>)}</div></div>;
  return <div className="page"><PageHeader eyebrow="THE HEART OF YOUR COMPANION" title="连接，一颗好奇的心" description="告诉鲸语去哪里思考。密钥只通过本机桥接交给引擎。" actions={<span className={`badge ${tested ? 'green' : 'blue'}`}><ShieldCheck size={12} />{tested ? isTauri ? '格式校验通过' : '演示连接通过' : '本机配置'}</span>} /><div className="stack"><LiquidPanel><SectionTitle title="选择服务商"><button className="text-button" onClick={() => navigate('settings', 'providers')}>查看模型库 <ArrowRight size={13} /></button></SectionTitle><div className="tabs">{presets.map(p => <LiquidChoice key={p.name} selected={draft.endpoint === p.endpoint} onClick={() => update({ endpoint: p.endpoint, model: p.model })}>{p.name}</LiquidChoice>)}<LiquidChoice selected={!presets.some(p => p.endpoint === draft.endpoint)} onClick={() => update({ endpoint: '', model: '' })}>自定义</LiquidChoice></div><div className="form-grid form-section"><Field label="Endpoint · 接口地址" value={draft.endpoint} onChange={endpoint => update({ endpoint })} placeholder="https://api.example.com/v1" hint="HTTPS 地址，无需填写 /chat/completions。" /><Field label="Model · 模型名称" value={draft.model} onChange={model => update({ model })} placeholder="deepseek-chat" /><Field label="API Key" value={draft.key} onChange={key => update({ key })} secret placeholder={readModel(config.value).key ? '已保存，留空沿用现有密钥' : '填写服务商提供的 API Key'} hint="演示模式不会将你输入的密钥持久化到浏览器。" /><Field label="主人 QQ" value={draft.owner} onChange={owner => update({ owner })} placeholder="填写你自己的 QQ 号" hint="这是主人账号，不是机器人的小号。" /></div></LiquidPanel><LiquidPanel><SectionTitle title="自定义请求头"><span className="badge">可选</span></SectionTitle><Field label="Headers" value={headers} onChange={value => { setHeaders(value); setTested(false); }} multiline rows={3} placeholder={'X-Custom-Header: value\n或 {"X-Custom-Header": "value"}'} hint="每行 Name: Value，或填写 JSON 对象。Authorization 由引擎管理。" /></LiquidPanel><div className="notice"><Info size={16} /><div>{isTauri ? '当前宿主的模型校验只检查配置格式。云端连通性请在 AstrBot 后台确认；立即应用会重启运行中的引擎。' : '当前为浏览器本地演示：连接测试和模型回复使用模拟数据，体验与桌面界面一致。'}</div></div><div className="form-actions" style={{ marginTop: 0 }}><LiquidOutlinedButton disabled={!!busy} onClick={() => void test()}><FlaskConical size={16} />连接测试</LiquidOutlinedButton><LiquidButton disabled={!!busy} onClick={() => void review()}><Save size={16} />预览并保存</LiquidButton></div></div><LiquidModal open={!!preview} title="这一点改动，确认一下" onClose={() => setPreview(null)}><p className="muted" style={{ fontSize: 12 }}>以下设置将更新，其他配置会保留。</p><div style={{ margin: '18px 0' }}>{preview?.changes.map(change => <div className="row" key={change} style={{ padding: '8px 0' }}><Check size={14} className="primary-text" /><span>{change}</span></div>)}</div>{!!preview?.files.length && <p className="field-hint">启动时同步 OneBot：{preview.files.join('、')}</p>}<div className="tabs" style={{ marginTop: 22 }}><LiquidChoice selected={!deferred} onClick={() => setDeferred(false)}>立即应用{runtime?.astrbot.running ? '并重启' : ''}</LiquidChoice><LiquidChoice selected={deferred} onClick={() => setDeferred(true)}>下次启动生效</LiquidChoice></div><div className="modal-actions"><LiquidOutlinedButton disabled={!!busy} onClick={() => setPreview(null)}>再看看</LiquidOutlinedButton><LiquidButton disabled={!!busy} onClick={() => void confirm()}>确认保存</LiquidButton></div></LiquidModal></div>;
}
