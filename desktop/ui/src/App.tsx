import { Component, Fragment, useEffect, useMemo, useRef, useState, type ErrorInfo, type ReactNode } from 'react';
import { ChevronRight, Command, PanelLeftClose, Play, Search, Square, Waves } from 'lucide-react';
import { AppProvider, useApp } from './state/AppContext';
import { object, string } from './api/config';
import { api, isTauri } from './api/bridge';
import { LiquidTitleBar } from './components/glass/LiquidTitleBar';
import { LiquidGlassDock } from './components/glass/LiquidGlassDock';
import { LiquidToast } from './components/glass/LiquidToast';
import { LiquidModal } from './components/glass/LiquidModal';
import { Home } from './pages/Home';
import { Chat } from './pages/Chat';
import { Characters } from './pages/Characters';
import { Tools } from './pages/Tools';
import { Settings } from './pages/Settings';
import { Rules } from './pages/Rules';
import { Logs } from './pages/Logs';
import { Backup } from './pages/Backup';
import { navigation, railItems } from './pages/navigation';
class ErrorBoundary extends Component<{children:ReactNode},{failed:boolean}> {
  state={failed:false};static getDerivedStateFromError(){return{failed:true};}
  componentDidCatch(_error:Error,_info:ErrorInfo){}
  render(){return this.state.failed?<div className="empty-state error-boundary"><Waves size={30}/><h2>页面暂时无法显示</h2><p>重新加载后继续操作。</p><button className="liquid-button" onClick={()=>location.reload()}>重新加载</button></div>:this.props.children;}
}
function Shell(){
  const {workspace,section,navigate,runtime,run,busy,refresh,config}=useApp();
  const [chatBusy,setChatBusy]=useState(false);
  const account=string(object(config.value.dashboard).username);
  const drafts=useMemo(()=>new Map<string,string>(),[config.scope,account]);
  const [collapsed,setCollapsed]=useState(false),[commandOpen,setCommandOpen]=useState(false),[commandQuery,setCommandQuery]=useState('');const scroll=useRef<HTMLDivElement>(null),commandInput=useRef<HTMLInputElement>(null);
  useEffect(()=>{scroll.current?.scrollTo(0,0);},[workspace,section]);
  useEffect(()=>{const toggle=()=>setCollapsed(value=>!value);const key=(e:KeyboardEvent)=>{if(document.querySelector('dialog[open]'))return;if(e.ctrlKey&&!e.altKey&&e.key.toLowerCase()==='k'){e.preventDefault();setCommandOpen(value=>!value);}if(e.ctrlKey&&!e.altKey&&e.key.toLowerCase()==='b'){e.preventDefault();toggle();}};window.addEventListener('keydown',key);window.addEventListener('whaletalk:toggle-sidebar',toggle);return()=>{window.removeEventListener('keydown',key);window.removeEventListener('whaletalk:toggle-sidebar',toggle);};},[]);
  useEffect(()=>{if(commandOpen){setCommandQuery('');requestAnimationFrame(()=>commandInput.current?.focus());}},[commandOpen]);
  const name=railItems.find(x=>x.id===workspace)?.label??'扩展',nav=navigation[workspace],activeSection=section==='overview'&&workspace!=='home'?nav[0]?.id:section;
  const running=!!runtime?.astrbot.running;
  const searchAliases:Record<string,string>={skills:'MCP 技能 工具 ZIP',tavern:'PNG JSON 世界书 收藏 角色卡',appearance:'主题 深色 浅色 托盘 自启 Windows',model:'API Key Headers 连接测试',providers:'provider embedding rerank 模型 嵌入 重排',account:'登录 账号 密码 重置',backup:'导入 导出 快照 portable shared',tasks:'cron 定时 日程'};
  const commands=railItems.flatMap(area=>navigation[area.id].map(item=>({...item,workspace:area.id,workspaceLabel:area.label}))).filter(item=>`${item.label} ${item.workspaceLabel} ${item.workspace==='chat'&&item.id==='overview'?'书签 接着聊 查资料 为什么没回':''} ${searchAliases[item.id]??''}`.toLowerCase().includes(commandQuery.toLowerCase()));
  const content=workspace==='home'?<Home/>:workspace==='characters'?<Characters/>:['extensions','knowledge','discover','tools'].includes(workspace)?<Tools/>:workspace==='rules'?<Rules/>:workspace==='logs'?<Logs/>:workspace==='backup'?<Backup/>:<Settings/>;
  const sidebar=<aside className="sidebar context-sidebar" aria-label={`${name}二级导航`}><div className="sidebar-heading"><h2>{name}</h2><button className="icon-button" aria-label="折叠侧栏" onClick={()=>setCollapsed(true)}><PanelLeftClose size={15}/></button></div><div className="context-menu">{nav.map(item=><Fragment key={item.id}>{item.group&&<div className="sidebar-group-label">{item.group}</div>}<button className={`side-link ${activeSection===item.id?'active':''}`} aria-current={activeSection===item.id?'page':undefined} onClick={()=>navigate(workspace,item.id)}><item.Icon size={15} strokeWidth={1.65}/><span>{item.label}</span>{item.badge&&<span className="nav-badge">{item.badge}</span>}</button></Fragment>)}</div><div className="sidebar-bottom"><button className="service-health" onClick={()=>navigate('home','services')}><span className={`health-dot ${running?'online':''}`}/><span className="grow"><strong>{running?'服务运行中':'服务已停止'}</strong><small>{running?`${runtime?.metrics.runningProcesses??0} 个托管进程`:'点击查看服务详情'}</small></span><ChevronRight size={13}/></button><div className="sidebar-health-actions"><span className="environment-label">{isTauri?'本机 · Windows':'浏览器预览'}</span><button className="icon-button" disabled={!!busy} aria-label={running?'停止服务':'启动服务'} onClick={()=>void run(running?'停止服务':'启动服务',async()=>{if(running)await api.runtime_stop();else await api.runtime_start();await refresh();})}>{running?<Square size={11}/>:<Play size={12}/>}</button></div></div></aside>;
  return <div className={`app-shell ${collapsed?'sidebar-collapsed':''}`}><div className="ambient" aria-hidden="true"/><LiquidTitleBar onCommand={()=>setCommandOpen(true)} onToggleSidebar={()=>setCollapsed(value=>!value)}/><div className="desktop-body"><LiquidGlassDock selected={workspace} onSelect={navigate}/><main className="desktop-workspace" id={`workspace-${workspace}`} aria-labelledby={`rail-${workspace}`}>{
    (workspace === 'chat' || chatBusy) &&
      <Chat collapsed={collapsed} drafts={drafts} onBusyChange={setChatBusy}/>
  }
  {workspace !== 'chat' && <div className="workspace">{sidebar}<div className="workspace-scroll" ref={scroll}>{content}</div></div>}</main></div><LiquidToast/><LiquidModal open={commandOpen} title="搜索与命令" onClose={()=>setCommandOpen(false)}><label className="command-search"><Search size={17}/><input ref={commandInput} aria-label="搜索功能或页面" value={commandQuery} onChange={e=>setCommandQuery(e.target.value)} placeholder="搜索功能、设置、知识库…" onKeyDown={e=>{if(e.key==='Enter'&&commands[0]){navigate(commands[0].workspace,commands[0].id);setCommandOpen(false);}}}/><kbd>Esc</kbd></label><div className="command-results">{commands.length?commands.map(item=><button key={`${item.workspace}-${item.id}`} className="command-result" onClick={()=>{navigate(item.workspace,item.id);setCommandOpen(false);}}><item.Icon size={16}/><span>{item.label}</span><small>{item.workspaceLabel}</small><ChevronRight size={13}/></button>):<p className="empty-state">没有匹配的功能</p>}</div><div className="command-footer"><Command size={12}/><span>Ctrl 1–0 切换工作区</span><span>Enter 打开首项</span></div></LiquidModal></div>;
}
export default function App(){return <ErrorBoundary><AppProvider><Shell/></AppProvider></ErrorBoundary>;}
