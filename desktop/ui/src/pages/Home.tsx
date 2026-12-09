import { useEffect, useState } from 'react';
import { Activity, ArrowLeftRight, ArrowRight, Check, ChevronRight, Cloud, Cpu, HeartPulse, Info, KeyRound, Play, RefreshCw, ScrollText, ShieldCheck, Square, Wifi, Zap } from 'lucide-react';
import { Whale } from '../components/Whale';
import { api, isTauri } from '../api/bridge';
import { readModel } from '../api/config';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { PageHeader, SectionTitle, Sparkline } from '../components/ui';
import { useApp } from '../state/AppContext';

export function Home() {
  const { runtime: r, config, busy, run, refresh, navigate, section, pending, setPending, reconnects } = useApp();
  const model = readModel(config.value), running = !!r?.astrbot.running;
  const [tick, setTick] = useState(0), [health, setHealth] = useState(false);
  useEffect(() => { const timer = setInterval(() => setTick(t => t + 1), 3000); return () => clearInterval(timer); }, []);
  const start = () => run('启动运行服务', async () => { await api.runtime_start(); setPending(false); await refresh(); }, '所有服务已启动');
  const stop = () => run('停止运行服务', async () => { await api.runtime_stop(); await refresh(); }, '运行服务已停止');
  const restart = () => run('重启运行服务', async () => { await api.runtime_stop(); await api.runtime_start(); setPending(false); await refresh(); }, '运行服务已重启');
  const prepare = () => run('准备运行层', async () => { await api.runtime_prepare(); await refresh(); }, '运行层已准备好');
  const checkHealth = () => run('检查连接状态', async () => { await api.runtime_health_once(); await refresh(); setHealth(true); }, '连接检查完成');
  const setup = <LiquidPanel><SectionTitle title="三步，开始你的鲸语故事"><span className="badge blue">{[r?.astrbot.prepared, !!model.owner, r?.snowluma.qq === 'ONLINE'].filter(Boolean).length} / 3</span></SectionTitle>{[
    { title: '准备运行层', desc: '校验 Python、AstrBot 与 SnowLuma', done: r?.astrbot.prepared, action: prepare },
    { title: '连接模型与主人', desc: '填好模型地址、API Key 和主人 QQ', done: !!model.owner, action: () => navigate('settings', 'model') },
    { title: '登录独立托管 QQ', desc: '唤起专属 QQ，扫一扫就能见面', done: r?.snowluma.qq === 'ONLINE', action: () => navigate('settings', 'qq') },
  ].map((step, i) => <div className="setup-step" key={step.title}><span className={`step-number ${step.done ? 'done' : ''}`}>{step.done ? <Check size={14} /> : `0${i + 1}`}</span><div className="grow"><h3>{step.title}</h3><p>{step.desc}</p></div><button className="icon-button" disabled={!!busy} aria-label={step.title} onClick={() => void step.action()}><ChevronRight size={16} /></button></div>)}</LiquidPanel>;
  if (section === 'guide') return <div className="page"><PageHeader eyebrow="A LITTLE GUIDE" title="慢慢来，很简单" description="从第一次连接，到每天自然地陪伴。" /><div className="stack">{setup}<LiquidPanel><h2>你的三个小伙伴</h2><div className="divider" /><p className="muted">云端模型负责理解和生成回复；AstrBot 让模型学会使用人设、记忆与工具；SnowLuma 将它们与独立托管 QQ 连接。启动服务后，可以先在「聊天」中试着打个招呼。</p><div className="form-actions"><LiquidButton onClick={() => navigate('chat')}>开始聊天 <ArrowRight size={15} /></LiquidButton></div></LiquidPanel><LiquidPanel><h3>常用快捷键</h3><p className="muted" style={{ marginTop: 12 }}>Ctrl + 1～4 切换工作区 · Ctrl + Enter 发送消息 · Esc 关闭弹窗。底部玻璃导航还可以按住横向拖动。</p></LiquidPanel></div></div>;
  if (section === 'diagnostics') return <div className="page"><PageHeader eyebrow="CONNECTION CARE" title="把连接照顾好" description="先检查链路，再查看日志。每一步都有迹可循。" actions={<LiquidButton disabled={!!busy} onClick={() => void checkHealth()}><HeartPulse size={16} />检查一次</LiquidButton>} /><div className="stack"><LiquidPanel accent><div className="row"><ShieldCheck size={28} className="primary-text" /><div><h2>{health ? '连接状态已更新' : '一起看看哪里需要帮助'}</h2><p className="muted">{running ? '运行引擎已启动，可以继续检查 QQ 与模型配置。' : '服务尚未启动，请先准备运行层并启动服务。'}</p></div></div></LiquidPanel>{[
    ['模型没有回复', '确认 Endpoint 与模型名称，检查 API Key 是否有可用额度。', '去检查模型', () => navigate('settings', 'model')],
    ['QQ 未上线或反复掉线', '打开独立托管 QQ 完成扫码或验证，再查看 SnowLuma 的连接状态。', '查看 QQ 登录', () => navigate('settings', 'qq')],
    ['好友或群聊没有触发回复', '检查允许名单、唤醒词与 @ 设置，用规则试算器重现一次。', '打开规则试算', () => navigate('tools', 'rules')],
    ['服务启动失败', '检查运行层是否完整，并在日志中查看具体错误。', '查看脱敏日志', () => navigate('settings', 'logs')],
  ].map(([title, desc, action, click]) => <LiquidPanel key={String(title)}><h3>{String(title)}</h3><p className="muted" style={{ margin: '8px 0 15px', fontSize: 12 }}>{String(desc)}</p><button className="text-button" onClick={click as () => void}>{String(action)} <ArrowRight size={13} /></button></LiquidPanel>)}</div></div>;
  return <div className="page"><PageHeader eyebrow="YOUR LITTLE OCEAN" title={section === 'services' ? '每一条连接，都看得见' : section === 'setup' ? '你好，第一次见面' : '让陪伴，安静地发生'} description="一个模型，一份记忆，一个始终在线的小伙伴。" actions={<span className={`badge ${running ? 'green' : ''}`}><span className="status-dot" />{running ? '运行中' : '服务待启动'}</span>} />
    {pending && <div className="notice" style={{ marginBottom: 20 }}><Info size={16} /><div className="grow">有一份新设置将在下次启动时生效。</div><button className="text-button" onClick={() => void restart()}>现在应用</button></div>}
    <LiquidPanel accent className="overview-hero"><div className="hero-copy"><h2>{running ? '你的鲸语，已经准备好了。' : '把日常，交给一点温柔。'}</h2><p>{running ? '模型、记忆与 QQ 正在协同，随时回应你的下一句话。' : '准备好运行环境，就能把属于你的陪伴连接起来。'}</p><div className="row"><LiquidButton disabled={!!busy} loading={busy.includes('运行服务')} onClick={() => void (running ? stop() : start())}>{running ? <Square size={14} /> : <Play size={14} fill="currentColor" />}{running ? '停止服务' : '一键启动'}</LiquidButton><LiquidOutlinedButton disabled={!!busy || !running} onClick={() => void restart()}><RefreshCw size={14} />重启服务</LiquidOutlinedButton><button className="text-button" onClick={() => navigate('chat')}>去聊聊 <ArrowRight size={13} /></button></div></div><div className="hero-art" aria-hidden="true"><span className="hero-orbit" /><span className="hero-orbit" /><span className="hero-orbit" /><Whale size={96} strokeWidth={.8} /></div></LiquidPanel>
    <SectionTitle title="陪伴链路"><small className="row" style={{ gap: 5 }}><ShieldCheck size={11} />本机隔离托管 · 自动巡检</small></SectionTitle>
    <div className="topology">{[
      { icon: Cloud, name: '云端模型', desc: model.model, badge: model.owner ? '已配置' : '待配置', ok: !!model.owner, detail: isTauri ? '连接延迟未测量' : running ? '延迟 248 ms' : '等待连接', version: 'OpenAI 兼容', action: () => navigate('settings', 'model') },
      { icon: Cpu, name: 'AstrBot 思考引擎', desc: '人设 · 记忆 · 工具', badge: r?.astrbot.ready ? '运行正常' : '待启动', ok: !!r?.astrbot.ready, detail: '127.0.0.1:6185', version: `v${r?.astrbot.version ?? '4.29.3'}`, action: () => navigate('home', 'services') },
      { icon: Wifi, name: 'SnowLuma / 托管 QQ', desc: r?.snowluma.account ? `QQ ${r.snowluma.account}` : '专属账号，独立陪伴', badge: r?.snowluma.qq === 'ONLINE' ? 'QQ 在线' : '等待登录', ok: r?.snowluma.qq === 'ONLINE', detail: '独立账号目录', version: `v${r?.snowluma.version ?? '2.4.2'}`, action: () => navigate('settings', 'qq') },
    ].map((item, i) => <div key={item.name} style={{ display: 'contents' }}>{i > 0 && <div className={`topology-link ${running ? 'connected' : ''}`}><ArrowLeftRight size={16} strokeWidth={1.4} /></div>}<LiquidPanel><div className="row between"><span className="topology-icon"><item.icon size={20} strokeWidth={1.6} /></span><button className={`badge ${item.ok ? 'green' : ''}`} style={{ border: 0 }} onClick={item.action}><span className="status-dot" />{item.badge}</button></div><h3>{item.name}</h3><p className="muted">{item.desc}</p><div className="topology-footer"><span>{item.detail}</span><span>{item.version}</span></div></LiquidPanel></div>)}</div>
    {section === 'setup' ? setup : <><SectionTitle title="平稳运行，轻盈陪伴"><small>每 5 秒同步服务状态</small></SectionTitle><div className="grid-4" style={{ marginBottom: 26 }}>{[
      { title: 'CPU 占用', value: isTauri ? '—' : running ? `${(3.1 + Math.sin(tick) * 1.2).toFixed(1)}` : '0', unit: '%', color: 'var(--primary)', data: [6, 10, 7, 15, 11, 8, 19, 12, 14, 9, 13, 11] },
      { title: '内存占用', value: isTauri ? '—' : running ? `${426 + tick % 8 * 2}` : '0', unit: 'MB', color: 'var(--tertiary)', data: [10, 10, 11, 13, 12, 14, 13, 15, 14, 16, 15, 16] },
      { title: '托管进程', value: String(r?.metrics.runningProcesses ?? 0), unit: '个', color: 'var(--primary)', data: [6, 6, 6, 15, 15, 15, 15, 15, 15, 15, 15, 15] },
      { title: '自动重连', value: String(reconnects), unit: '次', color: 'var(--tertiary)', data: [4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4] },
    ].map(m => <LiquidPanel key={m.title} className="metric-card"><div className="metric-label">{m.title}</div><div className="metric-value">{m.value}<span>{m.unit}</span></div><Sparkline values={running ? m.data.map((v, i) => v + Math.sin(i + tick) * 2) : m.data.map(() => 3)} color={m.color} /></LiquidPanel>)}</div>{isTauri && <p className="metric-note" style={{ marginTop: -15, marginBottom: 22 }}>当前宿主未上报 CPU / 内存指标；进程数来自实时快照，重连计数来自本次会话事件。</p>}<div className="grid-2">{setup}<LiquidPanel><SectionTitle title="让一切顺利一点"><Zap size={15} className="primary-text" /></SectionTitle>{[
      { Icon: Activity, title: '快速排障', desc: '检查服务、模型与 QQ 的连接', click: () => navigate('home', 'diagnostics') }, { Icon: ScrollText, title: '运行日志', desc: '查看经过脱敏的实时日志', click: () => navigate('settings', 'logs') }, { Icon: KeyRound, title: '登录托管 QQ', desc: '独立运行，不打扰你的日常账号', click: () => navigate('settings', 'qq') },
    ].map(x => <button className="quick-action" key={x.title} onClick={x.click}><x.Icon size={18} strokeWidth={1.5} /><span>{x.title}<small>{x.desc}</small></span><ChevronRight size={15} /></button>)}</LiquidPanel></div></>}
    {section === 'services' && <LiquidPanel style={{ marginTop: 20 }}><SectionTitle title="组件详情"><LiquidOutlinedButton small disabled={!!busy} onClick={() => void checkHealth()}>刷新状态</LiquidOutlinedButton></SectionTitle><table className="data-table"><thead><tr><th>组件</th><th>进程状态</th><th>健康状态</th><th>操作</th></tr></thead><tbody>{r?.services.map(s => <tr key={s.id}><td>{s.id}</td><td>{s.process === 'RUNNING' ? '运行中' : '已停止'}</td><td>{s.health === 'AVAILABLE' ? '可用' : '待就绪'}</td><td><button className="text-button" disabled={!!busy || !running} onClick={() => void run('重启组件', async () => { await api.runtime_restart(s.id); await refresh(); }, '组件已重启')}>单独重启</button></td></tr>)}</tbody></table></LiquidPanel>}
    <p className="page-footer">鲸语 WHALETALK · 属于你的，一小片海。</p></div>;
}
