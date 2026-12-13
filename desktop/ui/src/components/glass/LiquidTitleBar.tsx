import { version } from '../../../package.json';
import { Minus, Square, X, Sun, Moon, Search, Play, PanelLeft } from 'lucide-react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, isTauri } from '../../api/bridge';
import { readModel } from '../../api/config';
import { useApp } from '../../state/AppContext';

export function LiquidTitleBar({ onCommand, onToggleSidebar }: { onCommand?: () => void; onToggleSidebar?: () => void }) {
  const { runtime, prefs, setPrefs, dark, notify, busy, config, navigate, run, refresh } = useApp();
  const running = !!runtime?.astrbot.running;
  const online = runtime?.snowluma.qq === 'ONLINE';
  const control = async (action: 'minimize' | 'toggleMaximize' | 'close') => {
    if (!isTauri) {
      notify('窗口控制在 Windows 桌面版中可用');
      return;
    }
    try {
      await getCurrentWindow()[action]();
    } catch (e) {
      notify(String(e), 'error');
    }
  };
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        <img src="/whale_girl.png" alt="鲸鱼娘" draggable={false} />
        <strong data-tauri-drag-region>鲸语</strong>
        <span className="version-mark" data-tauri-drag-region>v{version}</span>
        <span className="brand-separator" />
        <button className="icon-button sidebar-toggle" aria-label="折叠或展开侧栏" title="折叠侧栏 · Ctrl+B" onClick={onToggleSidebar}>
          <PanelLeft size={15} />
        </button>
      </div>
      <button className={`service-capsule ${online && running ? 'online' : ''}`} onClick={() => navigate('home', 'services')} aria-label="查看服务详情">
        <i />
        <span>AstrBot</span>
        <span className="capsule-dot">·</span>
        <span>{online ? 'QQ 在线' : running ? 'QQ 待登录' : '服务已停止'}</span>
        <span className="capsule-dot">·</span>
        <span className="capsule-model">{readModel(config.value).model}</span>
      </button>
      <div className="window-controls">
        <button className="command-trigger" onClick={onCommand} aria-label="搜索命令">
          <Search size={13} />
          <span>搜索</span>
          <kbd>Ctrl K</kbd>
        </button>
        <button
          className={`title-power ${running ? 'running' : ''}`}
          disabled={!!busy}
          aria-label={running ? '停止全部服务' : '启动全部服务'}
          title={running ? '停止服务' : '启动服务'}
          onClick={() => void run(running ? '停止服务' : '启动服务', async () => { if (running) await api.runtime_stop(); else await api.runtime_start(); await refresh(); })}
        >
          {running ? <Square size={11} /> : <Play size={12} />}
        </button>
        <button
          className="theme-toggle"
          aria-label="切换浅色或深色主题"
          title={dark ? '切换至浅色液态玻璃' : '切换至深海暗色液态玻璃'}
          onClick={() => setPrefs({ theme: dark ? 'light' : 'dark' })}
        >
          {dark ? <Sun size={15} /> : <Moon size={15} />}
        </button>
        <span className="window-separator" />
        <button className="window-control" aria-label="最小化" onClick={() => void control('minimize')}><Minus size={15} /></button>
        <button className="window-control" aria-label="最大化或还原" onClick={() => void control('toggleMaximize')}><Square size={12} /></button>
        <button className="window-control close-window" aria-label={prefs.minimize_to_tray ? '关闭至托盘' : '关闭窗口'} onClick={() => void control('close')}><X size={15} /></button>
      </div>
    </header>
  );
}
