import { useEffect, useId, useLayoutEffect, useRef } from 'react';
import { LayoutGrid, MessageCircle, Settings2 } from 'lucide-react';
import { Whale } from '../Whale';
import type { Workspace } from '../../state/AppContext';

export const dockItems = [{ id: 'home', label: '运行', Icon: Whale }, { id: 'chat', label: '聊天', Icon: MessageCircle }, { id: 'tools', label: '工具', Icon: LayoutGrid }, { id: 'settings', label: '设置', Icon: Settings2 }] as const;
/** Unit mass spring, x'' = -k(x-target) - 2ζ√k x'. 240Hz substeps stay stable at 60/120Hz. */
export function springStep(x: number, v: number, target: number, dt: number, dampingRatio: number, stiffness: number): [number, number] {
  const steps = Math.max(1, Math.ceil(dt / (1 / 240))), h = dt / steps;
  for (let i = 0; i < steps; i++) { v += (-stiffness * (x - target) - 2 * dampingRatio * Math.sqrt(stiffness) * v) * h; x += v * h; }
  return [x, v];
}
export function LiquidGlassDock({ selected, onSelect }: { selected: Workspace; onSelect: (value: Workspace) => void }) {
  const dock = useRef<HTMLElement>(null), outsidePath = useRef<SVGPathElement>(null), insidePath = useRef<SVGPathElement>(null), lens = useRef<HTMLDivElement>(null), magnified = useRef<HTMLDivElement>(null);
  const id = useId().replace(/:/gu, ''), target = useRef(dockItems.findIndex(x => x.id === selected)), state = useRef({ x: target.current, vx: 0, p: 0, vp: 0, dragging: false, drag: target.current, start: 0, pointer: -1, moved: false });
  const callback = useRef(onSelect), raf = useRef(0), animate = useRef<() => void>(() => {});
  callback.current = onSelect;
  useLayoutEffect(() => { target.current = dockItems.findIndex(x => x.id === selected); animate.current(); }, [selected]);
  useEffect(() => {
    let previous = 0, mounted = true;
    const frame = (time: number) => {
      const s = state.current, dt = previous ? Math.min((time - previous) / 1000, .032) : 1 / 60; previous = time;
      [s.x, s.vx] = springStep(s.x, s.vx, s.dragging ? s.drag : target.current, dt, .74, 440);
      [s.p, s.vp] = springStep(s.p, s.vp, s.dragging ? 1 : 0, dt, .72, 420);
      const width = dock.current?.clientWidth ?? 440, height = 64, slot = (width - 10) / 4, center = 5 + (s.x + .5) * slot;
      const stretch = s.dragging ? Math.abs(s.drag - Math.round(s.drag)) : 0;
      const halfWidth = slot * (.48 + .07 * s.p + .22 * stretch), halfHeight = height * (.44 + .12 * s.p);
      const left = center - halfWidth, right = center + halfWidth, top = 32 - halfHeight, bottom = 32 + halfHeight, radius = Math.min(halfHeight, halfWidth);
      const path = `M ${left + radius} ${top} H ${right - radius} Q ${right} ${top} ${right} ${top + radius} V ${bottom - radius} Q ${right} ${bottom} ${right - radius} ${bottom} H ${left + radius} Q ${left} ${bottom} ${left} ${bottom - radius} V ${top + radius} Q ${left} ${top} ${left + radius} ${top} Z`;
      insidePath.current?.setAttribute('d', path);
      outsidePath.current?.setAttribute('d', `M -20 -20 H ${width + 20} V 84 H -20 Z ${path}`);
      if (lens.current) { Object.assign(lens.current.style, { left: `${left}px`, top: `${top}px`, width: `${halfWidth * 2}px`, height: `${halfHeight * 2}px` }); }
      if (magnified.current) { magnified.current.style.transformOrigin = `${center}px 32px`; magnified.current.style.transform = `scale(${1.10 + .14 * s.p})`; }
      dock.current?.style.setProperty('--focus-index', String(s.dragging ? Math.round(s.drag) : target.current));
      const settled = !s.dragging && Math.abs(s.x - target.current) < .0001 && Math.abs(s.vx) < .001 && Math.abs(s.p) < .0001 && Math.abs(s.vp) < .001;
      if (!settled && mounted) raf.current = requestAnimationFrame(frame); else { raf.current = 0; previous = 0; }
    };
    animate.current = () => { if (!raf.current && mounted) raf.current = requestAnimationFrame(frame); };
    animate.current();
    const resize = new ResizeObserver(() => animate.current()); if (dock.current) resize.observe(dock.current);
    return () => { mounted = false; cancelAnimationFrame(raf.current); raf.current = 0; resize.disconnect(); };
  }, []);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const digit = /^[1-4]$/u.test(e.key) ? e.key : /^Digit[1-4]$/u.test(e.code) ? e.code.slice(-1) : '';
      if (e.ctrlKey && !e.altKey && digit) { e.preventDefault(); e.stopPropagation(); callback.current(dockItems[Number(digit) - 1].id); }
    };
    window.addEventListener('keydown', key, true); return () => window.removeEventListener('keydown', key, true);
  }, []);
  const indexAt = (clientX: number) => { const rect = dock.current!.getBoundingClientRect(); return Math.max(0, Math.min(3, (clientX - rect.left - 5) / ((rect.width - 10) / 4) - .5)); };
  const content = (interactive: boolean) => dockItems.map(({ id: key, label, Icon }, i) => interactive ? <button key={key} id={`dock-${key}`} role="tab" aria-selected={key === selected} aria-controls={`workspace-${key}`} tabIndex={key === selected ? 0 : -1} title={`${label} · Ctrl+${i + 1}`} onClick={e => { if (e.detail === 0) callback.current(key); }} onKeyDown={e => { const next = e.key === 'ArrowRight' ? (i + 1) % 4 : e.key === 'ArrowLeft' ? (i + 3) % 4 : e.key === 'Home' ? 0 : e.key === 'End' ? 3 : -1; if (next >= 0) { e.preventDefault(); callback.current(dockItems[next].id); document.getElementById(`dock-${dockItems[next].id}`)?.focus(); } }} className={key === selected ? 'active' : ''}><Icon size={23} strokeWidth={key === selected ? 2 : 1.7} /><span>{label}</span></button> : <div key={key} className={`dock-duplicate ${key === selected ? 'active' : ''}`}><Icon size={23} strokeWidth={key === selected ? 2 : 1.7} /><span>{label}</span></div>);
  return <div className="dock-position"><nav ref={dock} className="liquid-dock" aria-label="主工作区" onPointerDown={e => { if (e.button !== 0) return; const s = state.current; s.pointer = e.pointerId; s.dragging = true; s.start = e.clientX; s.moved = false; s.drag = indexAt(e.clientX); e.currentTarget.setPointerCapture(e.pointerId); animate.current(); }} onPointerMove={e => { const s = state.current; if (!s.dragging || s.pointer !== e.pointerId) return; s.drag = indexAt(e.clientX); s.moved ||= Math.abs(e.clientX - s.start) > 4; animate.current(); }} onPointerUp={e => { const s = state.current; if (!s.dragging || s.pointer !== e.pointerId) return; s.dragging = false; callback.current(dockItems[Math.round(s.drag)].id); e.currentTarget.releasePointerCapture(e.pointerId); animate.current(); }} onPointerCancel={() => { state.current.dragging = false; animate.current(); }} onLostPointerCapture={() => { if (state.current.dragging) { state.current.dragging = false; animate.current(); } }}>
    <svg className="dock-optics" aria-hidden="true"><defs><clipPath id={`${id}-inside`}><path ref={insidePath} /></clipPath><clipPath id={`${id}-outside`}><path ref={outsidePath} clipRule="evenodd" /></clipPath><filter id={`${id}-refraction`} x="-10%" y="-20%" width="120%" height="140%"><feTurbulence type="fractalNoise" baseFrequency=".012 .045" numOctaves="1" seed="8" result="noise" /><feDisplacementMap in="SourceGraphic" in2="noise" scale="1.7" xChannelSelector="R" yChannelSelector="G" /></filter></defs></svg>
    <div className="dock-content" role="tablist" aria-label="运行、聊天、工具和设置" style={{ clipPath: `url(#${id}-outside)` }}>{content(true)}</div>
    <div className="dock-lens-clip" aria-hidden="true" style={{ clipPath: `url(#${id}-inside)` }}><div ref={magnified} className="dock-content magnified" style={{ filter: `url(#${id}-refraction)` }}>{content(false)}</div></div><div ref={lens} className="dock-lens" aria-hidden="true" />
  </nav><span className="dock-hint">按住滑动，发现一点玻璃的魔法</span></div>;
}
