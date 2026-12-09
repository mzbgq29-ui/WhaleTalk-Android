import { Component, useEffect, useRef, type ErrorInfo, type ReactNode } from 'react';
import { Waves } from 'lucide-react';
import { AppProvider, useApp } from './state/AppContext';
import { LiquidTitleBar } from './components/glass/LiquidTitleBar';
import { LiquidGlassDock } from './components/glass/LiquidGlassDock';
import { LiquidToast } from './components/glass/LiquidToast';
import { Home } from './pages/Home';
import { Chat } from './pages/Chat';
import { Tools } from './pages/Tools';
import { Settings } from './pages/Settings';
import { homeNav, settingsNav, toolsNav } from './pages/navigation';
class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  componentDidCatch(_error: Error, _info: ErrorInfo) { /* Deliberately do not log potentially private config values. */ }
  render() { return this.state.failed ? <div className="empty-state" style={{ height: '100%', justifyContent: 'center' }}><Waves size={45} /><h2>这一页暂时走丢了</h2><p>重新加载界面，再接着刚才的故事。</p><button className="liquid-button" onClick={() => location.reload()}>重新加载</button></div> : this.props.children; }
}
function Shell() {
  const { workspace, section, navigate, runtime } = useApp(); const scroll = useRef<HTMLDivElement>(null);
  useEffect(() => { scroll.current?.scrollTo(0, 0); }, [workspace, section]);
  const nav = workspace === 'tools' ? toolsNav : workspace === 'settings' ? settingsNav : homeNav;
  const name = workspace === 'tools' ? '工具箱' : workspace === 'settings' ? '设置' : '运行';
  return <div className="app-shell"><div className="ambient" aria-hidden="true" /><LiquidTitleBar /><main id={`workspace-${workspace}`} role="tabpanel" aria-labelledby={`dock-${workspace}`} style={{ height: 'calc(100% - 64px)' }}>{workspace === 'chat' ? <Chat /> : <div className="workspace" style={{ height: '100%' }}><aside className="sidebar" aria-label={`${name}二级导航`}><div className="sidebar-heading"><span className="eyebrow">WHALETALK STUDIO</span><h2>{name}</h2></div>{nav.map(({ id, label, Icon }) => <button className={`side-link ${section === id ? 'active' : ''}`} key={id} aria-current={section === id ? 'page' : undefined} onClick={() => navigate(workspace, id)}><Icon size={16} strokeWidth={1.5} /><span>{label}</span>{'badge' in nav.find(x => x.id === id)! && <span className="nav-badge">11</span>}</button>)}<div className="sidebar-bottom"><div className="row"><span className="status-dot" />{runtime?.astrbot.running ? '鲸语正在陪伴你' : '随时，准备好出发'}</div><p>一小片海，<br />装得下每一个普通日常。</p></div></aside><div className="workspace-scroll" ref={scroll}>{workspace === 'home' ? <Home /> : workspace === 'tools' ? <Tools /> : <Settings />}</div></div>}</main><LiquidGlassDock selected={workspace} onSelect={next => navigate(next)} /><LiquidToast /></div>;
}
export default function App() { return <ErrorBoundary><AppProvider><Shell /></AppProvider></ErrorBoundary>; }
