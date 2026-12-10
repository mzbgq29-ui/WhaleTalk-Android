import { useEffect, useRef, useState } from 'react';
import { Download, Pause, Play, RefreshCw, ShieldCheck } from 'lucide-react';
import { api, isTauri, subscribe } from '../api/bridge';
import { download, savePath } from '../api/files';
import { zipFiles } from '../api/zip';
import { useApp, redact } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { CopyButton, Empty, PageHeader, SearchField } from '../components/ui';
export function Logs(){const {section}=useApp();return section==='terminal'?<AdvancedDiagnostics/>:<LogStream/>;}
function LogStream() {
  const { notify, run, busy } = useApp();
  const [service, setService] = useState('manager'), [keyword, setKeyword] = useState(''), [live, setLive] = useState(true), [text, setText] = useState(''), [error, setError] = useState('');
  const view = useRef<HTMLDivElement>(null), follow = useRef(true), current = useRef(service); current.current = service;
  const load = async (selected: string) => {
    try { const result = await api.system_log_tail({ service: selected, lines: 300, text: '' }); if (current.current === selected) { setText(redact(result.text)); setError(''); } } catch (e) { if (current.current === selected) setError(redact(String(e))); }
  };
  useEffect(() => {
    let disposed = false; const offs: (() => void)[] = [];
    setText(''); void load(service);
    const timer = live ? setInterval(() => { if (document.visibilityState === 'visible') void load(service); }, 2500) : undefined;
    const listen = async () => { if (!live) return; for (const name of ['log:line'] as const) { const off = await subscribe(name, event => { if (event.service === service) setText(old => `${old}\n${redact(event.text)}`.split('\n').slice(-500).join('\n')); }); if (disposed) off(); else offs.push(off); } };
    listen().catch(e => notify(String(e), 'error'));
    return () => { disposed = true; clearInterval(timer); offs.forEach(off => off()); };
  }, [service, live, notify]);
  useEffect(() => { if (follow.current && view.current) view.current.scrollTop = view.current.scrollHeight; }, [text]);
  const exportDiagnostics = () => run('导出诊断包', async () => {
    if (isTauri) { const path = await savePath('WhaleTalk-diagnostics.zip', ['zip']); if (!path) return; await api.diagnostics_export(path); notify('诊断 ZIP 已导出', 'success'); }
    else { const files: Record<string, string> = {}; for (const name of ['manager', 'astrbot', 'snowluma', 'qq']) files[`logs/${name}.log`] = redact((await api.system_log_tail({ service: name, lines: 300, text: '' })).text); files['runtime.json'] = JSON.stringify(await api.runtime_snapshot(), null, 2); files['README.txt'] = 'WhaleTalk 本地演示诊断包；日志已脱敏，不含模型密钥与 QQ 登录数据。'; await api.diagnostics_export('demo-diagnostics.zip'); download('WhaleTalk-demo-diagnostics.zip', zipFiles(files)); notify('演示诊断 ZIP 已导出', 'success'); }
  });
  const lines = text.split('\n').filter(line => line && line.toLowerCase().includes(keyword.toLowerCase()));
  return <div className="page"><PageHeader eyebrow="A CLEARER PICTURE" title="运行日志与诊断" description="分类检索实时日志 · 展示与诊断导出均脱敏" actions={<LiquidButton disabled={!!busy} onClick={() => void exportDiagnostics()}><Download size={15} />导出诊断 ZIP</LiquidButton>} /><LiquidPanel><div className="row between wrap"><div className="tabs">{[['manager', 'Manager'], ['astrbot', 'AstrBot'], ['snowluma', 'SnowLuma'], ['qq', 'QQ']].map(([id, label]) => <LiquidChoice key={id} selected={service === id} onClick={() => setService(id)}>{label}</LiquidChoice>)}</div><div className="row"><LiquidOutlinedButton small onClick={() => setLive(!live)}>{live ? <Pause size={12} /> : <Play size={12} />}{live ? '暂停滚动更新' : '恢复实时更新'}</LiquidOutlinedButton><button className="icon-button" aria-label="刷新日志" onClick={() => void load(service)}><RefreshCw size={15} /></button></div></div><div className="row between wrap" style={{ marginTop: 21 }}><SearchField value={keyword} onChange={setKeyword} placeholder="搜索日志关键词" /><span className="badge green"><ShieldCheck size={11} />已脱敏 · {lines.length} 行</span></div><div className="log-view" role="log" aria-label={`${service} 日志`} ref={view} onScroll={() => { const el = view.current!; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 50; }}>{lines.length ? lines.map((line, i) => <div className={`log-line ${/ERROR|错误/iu.test(line) ? 'error' : /INFO|就绪|connected/iu.test(line) ? 'info' : ''}`} key={i}>{line}</div>) : <Empty title={error ? '日志暂时无法读取' : keyword ? '没有匹配的日志' : '此刻，一切很安静'} description={error || (keyword ? '试试其他关键词，或切换日志分类。' : '服务启动后，这里会展示新的日志。')} />}</div><div className="row between" style={{ marginTop: 15 }}><small className="muted">{live ? '实时更新 · 每 2.5 秒同步尾部' : '已暂停自动更新'} · 最多展示 500 行</small><button className="text-button" onClick={() => { follow.current = true; if (view.current) view.current.scrollTop = view.current.scrollHeight; }}>回到最新</button></div></LiquidPanel></div>;
}

function AdvancedDiagnostics(){
 const {runtime,run,busy,refresh,notify}=useApp(),[report,setReport]=useState('');
 return <div className="page"><PageHeader title="高级诊断" description="检查本机运行快照、组件状态和健康链路" actions={<LiquidButton small disabled={!!busy} onClick={()=>void run('健康检查',async()=>{await api.runtime_health_once();await refresh();},'健康检查完成')}>检查链路</LiquidButton>}/><div className="stack"><LiquidPanel><div className="section-title"><h2>组件状态</h2><CopyButton text={report||redact(JSON.stringify(runtime,null,2))}/></div><table className="data-table"><thead><tr><th>组件</th><th>进程</th><th>健康状态</th><th>详情</th></tr></thead><tbody>{runtime?.services.map(s=><tr key={s.id}><td>{s.id}</td><td>{s.process}</td><td>{s.health}</td><td><button className="text-button" disabled={!!busy} onClick={()=>void run('读取组件状态',async()=>setReport(redact(JSON.stringify(await api.runtime_service_status(s.id),null,2))))}>查看原始状态</button></td></tr>)}</tbody></table></LiquidPanel><LiquidPanel><div className="section-title"><h2>脱敏快照</h2><button className="text-button" onClick={()=>setReport(redact(JSON.stringify(runtime,null,2)))}>运行快照</button></div><pre className="log-view" style={{minHeight:180}}>{report||redact(JSON.stringify(runtime,null,2))}</pre><div className="toolbar"><button className="text-button" disabled={!!busy} onClick={()=>void run('打开诊断目录',async()=>{const storage=await api.system_storage();await api.system_open_path(`${storage.root}${storage.root.includes('\\')?'\\':'/'}logs`);})}>打开日志目录 ↗</button><button className="text-button" onClick={()=>void run('导出诊断',async()=>{const destination=await savePath('WhaleTalk-diagnostics.zip',['zip']);if(destination){await api.diagnostics_export(destination);notify('诊断 ZIP 已导出','success');}})}>导出诊断 ZIP</button></div></LiquidPanel></div></div>;
}
