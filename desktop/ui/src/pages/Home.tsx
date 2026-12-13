import { useEffect, useState } from 'react';
import { Activity, ArrowRight, Check, ChevronRight, Cloud, Cpu, Gauge, HeartPulse, KeyRound, Layers, Play, RefreshCw, RotateCcw, ScrollText, ShieldCheck, Square, Wifi } from 'lucide-react';
import { api } from '../api/bridge';
import { hasConfiguredChatModel, object, readModel } from '../api/config';
import type { Json, ServiceId } from '../api/types';
import { bot } from '../components/Resource';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { PageHeader, SectionTitle } from '../components/ui';
import { useApp } from '../state/AppContext';

const serviceNames: Record<ServiceId, string> = {
  ASTRBOT: 'AstrBot 思考引擎',
  SNOWLUMA: 'SnowLuma 桥接',
  QQ: '独立托管 QQ',
};

export function Home() {
  const { runtime: r, config, busy, run, refresh, refreshConfig, navigate, section, pending, setPending, reconnects, persona, receivedChatReply } = useApp();
  const model = readModel(config.value);
  const modelReady = hasConfiguredChatModel(config.value);
  const running = !!r?.astrbot.running;
  const astrbotReady = !!r?.astrbot.ready;
  const prepared = !!r?.astrbot.prepared;
  const online = astrbotReady && r?.snowluma.running && r.snowluma.qq === 'ONLINE' && r.services.some(s=>s.id==='SNOWLUMA' && s.oneBot==='CONNECTED');
  const [stats, setStats] = useState<Json>(null);
  const [details, setDetails] = useState<Record<string, Json>>({});
  const [checked, setChecked] = useState(false);

  useEffect(() => {
    if (!running) { setStats(null); return; }
    let disposed = false;
    const load = () => bot('/api/stat/get').then(d => { if (!disposed) setStats(d); }).catch(() => {});
    void load();
    const timer = setInterval(load, 5000);
    return () => { disposed = true; clearInterval(timer); };
  }, [running]);

  const confirmStart = async () => {
    await api.config_transaction('confirm');
    await refreshConfig();
    setPending(false);
  };
  const start = () => run('启动运行服务', async () => { await api.runtime_start(); await confirmStart(); await refresh(); }, '运行服务已启动');
  const stop = () => run('停止运行服务', async () => { await api.runtime_stop(); await refresh(); }, '运行服务已停止');
  const restart = () => run('重启运行服务', async () => { await api.runtime_stop(); await api.runtime_start(); await confirmStart(); await refresh(); }, '运行服务已重启');
  const restartService = (service: ServiceId, openChat = false) => run(openChat ? '启动本机对话' : '重启组件', async () => {
    await api.runtime_restart(service);
    if (service === 'ASTRBOT') {
      await refreshConfig();
      if (pending) {
        const current = await api.runtime_snapshot();
        if (current.snowluma.running) {
          const latest = await api.config_read();
          const onebot = await api.config_preview_onebot(latest);
          if (onebot.files.length > 0) await api.runtime_restart('SNOWLUMA');
        }
        await confirmStart();
      }
    }
    await refresh();
    if (openChat) navigate('chat');
  }, pending && service === 'ASTRBOT' ? '待生效配置已应用' : openChat ? '本机对话已就绪' : '组件已重启');
  const prepare = () => run('准备运行层', async () => { await api.runtime_prepare(); await refresh(); }, '运行层已准备完成');
  const health = () => run('检查连接', async () => {
    await api.runtime_health_once();
    const pairs = await Promise.all((['ASTRBOT', 'SNOWLUMA', 'QQ'] as const).map(async id => [id, await api.runtime_service_status(id)] as const));
    setDetails(Object.fromEntries(pairs));
    await refresh();
    setChecked(true);
  }, '连接检查完成');

  const openChat = () => astrbotReady && !pending ? navigate('chat') : restartService('ASTRBOT', true);
  const openQq = () => {
    if (r?.snowluma.running) {
      navigate('settings', 'qq');
      return;
    }
    void run('启动 QQ 服务', async () => {
      if(!model.owner) throw new Error('请先在云端模型中绑定主人 QQ');
      await api.runtime_start();
      await confirmStart();
      await refresh();
      navigate('settings', 'qq');
    }, '已启动 QQ 服务，请在托管窗口登录');
  };
  const steps = [
    { title: '准备运行层', desc: prepared ? '内置组件已就绪。' : '首次使用需要校验并准备随安装包提供的运行环境。', done: prepared,
      label: prepared ? '重新检查' : '准备环境', enabled: !!r, action: prepare },
    { title: '保存云端模型', desc: pending ? '配置已保存，启动或重启思考引擎后生效。' : '填写 API 地址、模型名称和 API Key。首次本机聊天可留空主人 QQ。', done: modelReady,
      label: modelReady ? '查看模型' : '配置模型', enabled: true, action: () => navigate('settings', 'model') },
    { title: '试发第一句话', desc: receivedChatReply ? '已收到本机文字回复。可以继续聊天，也可以接入 QQ。' : '到本机对话发送「你好」并等鲸语回复。这一步无需登录 QQ。', done: receivedChatReply,
      label: astrbotReady && !pending ? '打开本机对话' : '启动本机对话', enabled: prepared && modelReady, action: openChat },
    { title: '接入 QQ（可选）', desc: online ? 'QQ 已在线。请用主人 QQ 给机器人小号发一条私聊。' : '在独立托管窗口登录机器人小号，再用主人 QQ 私聊小号。', done: online,
      label: !model.owner ? '绑定主人 QQ' : r?.snowluma.running ? '打开 QQ 登录' : '启动 QQ 服务', enabled: prepared && modelReady, action: model.owner ? openQq : () => navigate('settings','model') },
  ];

  const setup = (
    <LiquidPanel>
      <SectionTitle title="初次设置">
        <button className="text-button" onClick={() => navigate('home', 'diagnostics')}>遇到问题</button>
      </SectionTitle>
      {steps.map((s, i) => (
        <div className="setup-step" key={s.title}>
          <span className={`step-number ${s.done ? 'done' : ''}`} aria-label={s.done ? '已就绪' : `第 ${i + 1} 步`}>{s.done ? <Check size={14} /> : i + 1}</span>
          <div className="grow">
            <h3>{s.title}</h3>
            <p>{s.desc}</p>
          </div>
          <LiquidOutlinedButton className="setup-step-action" small disabled={!!busy || !s.enabled} onClick={() => void s.action()}>
            {s.label}<ChevronRight size={13} />
          </LiquidOutlinedButton>
        </div>
      ))}
    </LiquidPanel>
  );

  if (section === 'guide') {
    return (
      <div className="page">
        <PageHeader title="使用指南" description="配置、连接与日常操作" />
        <div className="page-body stack">
          {setup}
          <LiquidPanel>
            <SectionTitle title="运行链路" />
            <p className="muted">先在本机对话测试模型。若本机能回复，QQ 私聊仍无回复，再检查托管 QQ 是否在线、运行日志和回复规则。</p>
            <div className="form-actions">
              <LiquidButton small onClick={() => navigate('chat')}>打开对话 <ArrowRight size={13} /></LiquidButton>
              <LiquidOutlinedButton small onClick={() => navigate('rules')}>回复规则</LiquidOutlinedButton>
            </div>
          </LiquidPanel>
          <LiquidPanel>
            <SectionTitle title="快捷键" />
            <div className="item-row"><span className="grow">快速搜索与命令</span><kbd>Ctrl K</kbd></div>
            <div className="item-row"><span className="grow">切换主工作区</span><kbd>Ctrl 1–0</kbd></div>
            <div className="item-row"><span className="grow">发送消息</span><kbd>Ctrl Enter</kbd></div>
            <div className="item-row"><span className="grow">关闭弹窗</span><kbd>Esc</kbd></div>
          </LiquidPanel>
          <LiquidPanel>
            <SectionTitle title="让机器人看懂图片" />
            <p className="muted">选择支持图片输入的聊天模型，开启「云端识图」并确认保存。生效后先用主人 QQ 私聊发送一张普通静态图片。图片会发送给模型服务商，可能额外计费。</p>
            <div className="form-actions">
              <LiquidOutlinedButton small onClick={() => navigate('settings', 'model')}>云端模型</LiquidOutlinedButton>
            </div>
          </LiquidPanel>
          <LiquidPanel>
            <SectionTitle title="换性格或添加功能" />
            <p className="muted">到角色仓库挑选人设，或导入 PNG、JSON 角色卡。添加功能请前往社区插件市场。如果市场打不开，先确认引擎已启动，再到「已安装插件」从可信的 GitHub 仓库或 ZIP 安装。</p>
            <div className="form-actions">
              <LiquidOutlinedButton small onClick={() => navigate('characters', 'tavern')}>酒馆角色仓库</LiquidOutlinedButton>
              <LiquidOutlinedButton small onClick={() => navigate('extensions', 'market')}>社区插件市场</LiquidOutlinedButton>
              <LiquidOutlinedButton small onClick={() => navigate('extensions', 'plugins')}>已安装插件</LiquidOutlinedButton>
              <LiquidOutlinedButton small onClick={() => navigate('backup', 'backup')}>备份与恢复</LiquidOutlinedButton>
            </div>
          </LiquidPanel>
        </div>
      </div>
    );
  }

  if (section === 'diagnostics') {
    return (
      <div className="page">
        <PageHeader
          title="快速排障"
          description={checked ? '已同步最新组件状态' : '检查模型、引擎与 QQ 链路'}
          actions={<LiquidButton small disabled={!!busy} onClick={() => void health()}><HeartPulse size={14} />检查连接</LiquidButton>}
        />
        <div className="page-body stack">
          <LiquidPanel>
            <SectionTitle title="当前检查结果">
              <span className={`badge ${running ? 'green' : ''}`}>{running ? '运行中' : '未启动'}</span>
            </SectionTitle>
            {r?.services.map(s => (
              <div className="item-row" key={s.id}>
                <span className={`status-dot ${s.health === 'AVAILABLE' ? 'success-text' : 'muted'}`} />
                <strong className="grow">{serviceNames[s.id]}</strong>
                <span className="muted">{s.detail || (s.health === 'AVAILABLE' ? '服务可用' : s.process === 'STOPPED' ? '服务未启动' : s.health)}</span>
              </div>
            ))}
          </LiquidPanel>
          {[
            ['模型没有回复', '先在本机对话试发一句。若没有回复，核对服务地址、模型名称和密钥额度。', '检查模型', () => navigate('settings', 'model')],
            ['图片或表情看不懂', '确认已启用云端识图，选择支持视觉的模型。静态图片能识别时，可把动态表情改成截图再试。', '云端模型', () => navigate('settings', 'model')],
            ['QQ 未上线', '唤起独立托管 QQ 完成扫码或安全验证。', 'QQ 登录', () => navigate('settings', 'qq')],
            ['好友或群聊不回复', '用主人 QQ 私聊机器人小号。私聊成功后，再试算群允许名单和唤醒规则。', '规则试算', () => navigate('rules')],
            ['服务或账号异常', '检查脱敏日志；修改过管理密码时，在本机账号重新登录。', '查看日志', () => navigate('logs')],
          ].map(([title, desc, label, click]) => (
            <LiquidPanel key={String(title)}>
              <div className="row between">
                <div>
                  <h3>{String(title)}</h3>
                  <p className="muted">{String(desc)}</p>
                </div>
                <LiquidOutlinedButton small onClick={click as () => void}>
                  {String(label)}<ArrowRight size={13} />
                </LiquidOutlinedButton>
              </div>
            </LiquidPanel>
          ))}
        </div>
      </div>
    );
  }

  if (section === 'setup') {
    return (
      <div className="page">
        <PageHeader title="初次设置" description="先收到第一条本机回复，再按需接入 QQ" />
        <div className="page-body stack">{setup}</div>
      </div>
    );
  }

  const memory = object(object(stats).memory).process;

  return (
    <div className="page">
      <PageHeader
        title={section === 'services' ? '运行详情' : '服务工作台'}
        description={online ? 'QQ 在线 · 每 5 秒同步运行状态' : '本机服务、连接链路与资源状态'}
        actions={
          <>
            <LiquidOutlinedButton small disabled={!!busy} onClick={() => void health()}>
              <RefreshCw size={13} />检查
            </LiquidOutlinedButton>
            <LiquidOutlinedButton small disabled={!!busy || !running} onClick={() => void restart()}>
              重启
            </LiquidOutlinedButton>
            <LiquidButton small disabled={!!busy} onClick={() => void (running ? stop() : start())}>
              {running ? <Square size={12} /> : <Play size={12} />} {running ? '停止服务' : '一键启动'}
            </LiquidButton>
          </>
        }
      />
      <div className="page-body stack">
        {pending && (
          <div className="notice">
            <div className="grow">有配置改动等待下次启动应用。</div>
            <button className="text-button" disabled={!!busy} onClick={() => void restart()}>立即应用</button>
          </div>
        )}

        {/* Luminous Liquid Glass Identity & Live 3-Node Pipeline */}
        <LiquidPanel className="home-hero-panel">
          <div className="hero-identity">
            <div className="hero-avatar-wrap">
              <img src="/whale_girl.png" alt="鲸鱼娘" />
            </div>
            <div>
              <div className="row" style={{ gap: 8 }}>
                <h2>{persona || '深海鲸鱼娘'}</h2>
                <span className={`badge ${online && running ? 'green' : running ? 'blue' : ''}`}>
                  <span className="status-dot" />
                  {online ? 'QQ 在线' : running ? '引擎运行中' : '待机中'}
                </span>
              </div>
              <p>
                {model.model} · AstrBot v{r?.astrbot.version ?? '—'} · {r?.snowluma.account ? `QQ ${r.snowluma.account}` : r?.snowluma.running ? 'QQ 待登录' : 'QQ 可选'}
              </p>
            </div>
          </div>

          <div className="topology-strip" aria-label="服务运行链路">
            <button className={`topo-node ${modelReady ? 'ok' : ''}`} onClick={() => navigate('settings', 'model')}>
              <span className="topo-dot" />
              <span>云端模型</span>
            </button>
            <span className={`topo-link ${modelReady && astrbotReady ? 'active' : ''}`} aria-hidden="true" />
            <button className={`topo-node ${astrbotReady ? 'ok' : ''}`} onClick={() => navigate('home', 'services')}>
              <span className="topo-dot" />
              <span>AstrBot</span>
            </button>
            <span className={`topo-link ${astrbotReady && online ? 'active' : ''}`} aria-hidden="true" />
            <button className={`topo-node ${online ? 'ok' : ''}`} onClick={() => navigate('settings', 'qq')}>
              <span className="topo-dot" />
              <span>QQ 桥接</span>
            </button>
          </div>
        </LiquidPanel>

        {/* 3-Column Engine Matrix */}
        <div className="grid-3 service-grid">
          {[
            {
              Icon: Cloud,
              tone: '',
              title: '云端模型',
              value: model.model,
              sub: model.endpoint.replace('https://', ''),
              ok: modelReady,
              label: modelReady ? '已配置' : '待配置',
              action: () => navigate('settings', 'model'),
            },
            {
              Icon: Cpu,
              tone: 'teal',
              title: 'AstrBot 引擎',
              value: `v${r?.astrbot.version ?? '—'}`,
              sub: '127.0.0.1:6185 · 本地回环',
              ok: astrbotReady,
              label: astrbotReady ? '运行正常' : '未就绪',
              action: () => navigate('home', 'services'),
            },
            {
              Icon: Wifi,
              tone: 'indigo',
              title: 'SnowLuma / QQ',
              value: r?.snowluma.account ? `QQ ${r.snowluma.account}` : r?.snowluma.running ? '等待登录' : '未启用',
              sub: `SnowLuma ${r?.snowluma.version ?? '—'} · OneBot v11`,
              ok: online,
              label: online ? 'QQ 在线' : '未连接',
              action: () => navigate('settings', 'qq'),
            },
          ].map(x => (
            <LiquidPanel className="service-card" key={x.title} onClick={x.action}>
              <div className="row between">
                <span className="item-icon"><x.Icon size={17} /></span>
                <span className={`badge ${x.ok ? 'green' : ''}`}>
                  <span className="status-dot" />
                  {x.label}
                </span>
              </div>
              <h3>{x.title}</h3>
              <div className="service-value" title={x.value}>{x.value}</div>
              <small className="muted mono">{x.sub}</small>
            </LiquidPanel>
          ))}
        </div>

        {section !== 'services' && (
          <div className="grid-2">
            {setup}
            <LiquidPanel>
              <SectionTitle title="快捷操作">
                <Activity size={15} className="primary-text" />
              </SectionTitle>
              {[
                { Icon: ShieldCheck, title: '快速排障', desc: '检查模型、引擎与 QQ 链路健康', click: () => navigate('home', 'diagnostics') },
                { Icon: ScrollText, title: '运行日志', desc: '实时分类日志与脱敏诊断导出', click: () => navigate('logs') },
                { Icon: KeyRound, title: 'QQ 登录管理', desc: '唤起独立托管 QQ 完成扫码登录', click: () => navigate('settings', 'qq') },
              ].map(x => (
                <button className="quick-action" key={x.title} onClick={x.click}>
                  <x.Icon size={17} />
                  <span className="grow">{x.title}<small>{x.desc}</small></span>
                  <ChevronRight size={14} />
                </button>
              ))}
            </LiquidPanel>
          </div>
        )}

        {/* 4-Column Telemetry Strip */}
        <div className="runtime-metrics grid-4">
          {[
            {
              Icon: Gauge,
              label: '引擎内存',
              value: typeof memory === 'number' ? `${memory.toFixed(0)}` : '—',
              unit: typeof memory === 'number' ? 'MB' : '',
              sub: typeof memory === 'number' ? 'AstrBot 实时常驻内存' : running ? '等待引擎上报' : '服务未启动',
            },
            {
              Icon: Activity,
              label: '托管进程',
              value: String(r?.metrics.runningProcesses ?? 0),
              unit: '个',
              sub: r?.metrics.processIds.length ? `PID ${r.metrics.processIds.join(' / ')}` : '无运行进程',
            },
            {
              Icon: Layers,
              label: '内置运行层',
              value: r?.astrbot.prepared ? '已就绪' : '待准备',
              unit: '',
              sub: '独立沙箱 · 与日常 QQ 隔离',
            },
            {
              Icon: RotateCcw,
              label: '自动恢复',
              value: String(reconnects),
              unit: '次',
              sub: '本次桌面会话护航记录',
            },
          ].map(x => (
            <LiquidPanel key={x.label} className="metric-card">
              <div className="metric-head">
                <span className="metric-label">{x.label}</span>
                <x.Icon size={14} />
              </div>
              <div className="metric-value">
                {x.value}
                {x.unit && <span>{x.unit}</span>}
              </div>
              <small className="metric-note">{x.sub}</small>
            </LiquidPanel>
          ))}
        </div>

        {section === 'services' ? (
          <LiquidPanel>
            <SectionTitle title="托管组件">
              <LiquidOutlinedButton small disabled={!!busy} onClick={() => void health()}>读取详细状态</LiquidOutlinedButton>
            </SectionTitle>
            <table className="data-table">
              <thead>
                <tr><th>组件</th><th>进程 / 健康</th><th>连接与最近异常</th><th>操作</th></tr>
              </thead>
              <tbody>
                {r?.services.map(s => (
                  <tr key={s.id}>
                    <td><strong>{serviceNames[s.id]}</strong><br /><small className="muted">生成 {s.processGeneration}</small></td>
                    <td>{s.process}<br /><small className="muted">{s.health}</small></td>
                    <td>
                      <span className="muted">{s.detail || s.oneBot}</span><br />
                      <small className="muted">{s.history.lastAnomaly?.summary ?? '无异常记录'}</small>
                      {details[s.id] && <details><summary>原始状态</summary><pre className="mono">{JSON.stringify(details[s.id], null, 2)}</pre></details>}
                    </td>
                    <td>
                      <button className="text-button" disabled={!!busy} onClick={() => void restartService(s.id)}>重启</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </LiquidPanel>
        ) : null}

        <div className="row between" style={{ paddingTop: 2 }}>
          <small className="muted">运行层：{r?.astrbot.prepared ? '已校验' : '尚未准备'} · 内置 Python / AstrBot / SnowLuma / 独立 QQ</small>
          <button className="text-button" disabled={!!busy} onClick={() => void prepare()}>
            {r?.astrbot.prepared ? '重新校验运行层' : '准备运行层'}
          </button>
        </div>
      </div>
    </div>
  );
}
