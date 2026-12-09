import { Minus, Square, X, Sun, Moon, Monitor, Waves } from 'lucide-react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauri } from '../../api/bridge';
import { useApp, type Theme } from '../../state/AppContext';
export function LiquidTitleBar() {
  const { runtime, prefs, setPrefs, notify, busy } = useApp();
  const online = runtime?.astrbot.ready && runtime.snowluma.qq === 'ONLINE';
  const themeOrder: Theme[] = ['system', 'light', 'dark'], ThemeIcon = prefs.theme === 'system' ? Monitor : prefs.theme === 'light' ? Sun : Moon;
  async function control(action: 'minimize' | 'toggleMaximize' | 'close') {
    if (!isTauri) { notify(action === 'close' ? '桌面版关闭窗口后，服务会继续在托盘运行' : '窗口控制在 Windows 桌面版中可用'); return; }
    try { await getCurrentWindow()[action](); } catch (e) { notify(String(e), 'error'); }
  }
  return <header className="titlebar" data-tauri-drag-region><div className="brand" data-tauri-drag-region><img src="/whale_girl.png" alt="鲸鱼娘" draggable={false} /><strong data-tauri-drag-region>鲸语 <span>· WhaleTalk</span></strong><span className="desktop-badge">DESKTOP</span></div><div className={`service-capsule ${online ? 'online' : ''}`}><i className={online ? 'breathe' : ''} />{busy || (online ? '所有连接都好好的' : runtime?.astrbot.running ? '等待 QQ 上线' : '准备好，随时出发')}</div><div className="window-controls"><button className="icon-button theme-toggle" aria-label="切换主题" title={`当前：${prefs.theme === 'system' ? '跟随系统' : prefs.theme === 'light' ? '浅色' : '深色'}`} onClick={() => setPrefs({ theme: themeOrder[(themeOrder.indexOf(prefs.theme) + 1) % 3] })}><ThemeIcon size={17} /></button><span className="window-separator" /><button aria-label="最小化" onClick={() => void control('minimize')}><Minus size={16} /></button><button aria-label="最大化或还原" onClick={() => void control('toggleMaximize')}><Square size={13} /></button><button className="close-window" aria-label="关闭至托盘" onClick={() => void control('close')}><X size={17} /></button></div><Waves className="title-watermark" size={100} aria-hidden="true" /></header>;
}
