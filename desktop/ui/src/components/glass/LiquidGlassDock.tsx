import { useEffect, useRef } from 'react';
import type { Workspace } from '../../state/AppContext';
import { railItems } from '../../pages/navigation';
/** The optical lens lives inside the 56px rail. Spring matches BigFishGlass: ζ .74, k 440. */
export function LiquidGlassDock({selected,onSelect}:{selected:Workspace;onSelect:(workspace:Workspace,section?:string)=>void}) {
  const root=useRef<HTMLElement>(null),lens=useRef<HTMLDivElement>(null),target=useRef(8),state=useRef({y:8,v:0}),animate=useRef<()=>void>(()=>{}),callback=useRef(onSelect);callback.current=onSelect;
  useEffect(()=>{const el=root.current?.querySelector<HTMLButtonElement>(`[data-workspace="${selected}"]`);if(el&&root.current){target.current=el.getBoundingClientRect().top-root.current.getBoundingClientRect().top;animate.current();}},[selected]);
  useEffect(()=>{
    let raf=0,last=0,mounted=true;const reduced=matchMedia('(prefers-reduced-motion: reduce)');
    const tick=(now:number)=>{const dt=Math.min((now-(last||now-16))/1000,1/30);last=now;const s=state.current;
      if(reduced.matches){s.y=target.current;s.v=0;}else{const damping=2*.74*Math.sqrt(440);const acceleration=440*(target.current-s.y)-damping*s.v;s.v+=acceleration*dt;s.y+=s.v*dt;}
      if(lens.current){const stretch=Math.min(Math.abs(s.v)/3800,.1);lens.current.style.transform=`translate3d(0,${s.y}px,0) scale(${1-stretch*.65},${1+stretch})`;lens.current.style.setProperty('--lens-speed',String(stretch));}
      if(mounted&&(Math.abs(s.y-target.current)>.025||Math.abs(s.v)>.05))raf=requestAnimationFrame(tick);else{raf=0;last=0;}
    };
    animate.current=()=>{if(!raf&&mounted)raf=requestAnimationFrame(tick);};
    const measure=()=>{const item=root.current?.querySelector<HTMLButtonElement>('.rail-button.active');if(item&&root.current)target.current=item.getBoundingClientRect().top-root.current.getBoundingClientRect().top;animate.current();};
    const observer=new ResizeObserver(measure);if(root.current)observer.observe(root.current);measure();
    const key=(e:KeyboardEvent)=>{if(document.querySelector('dialog[open]'))return;const digit=/^[0-9]$/.test(e.key)?Number(e.key):-1;if(e.ctrlKey&&!e.altKey&&digit>=0){const index=digit===0?9:digit-1;const item=railItems[index];if(item){e.preventDefault();callback.current(item.id,item.section);}}};window.addEventListener('keydown',key);
    return()=>{mounted=false;cancelAnimationFrame(raf);observer.disconnect();window.removeEventListener('keydown',key);};
  },[]);
  const button=(item:typeof railItems[number],i:number)=><button key={item.id} id={`rail-${item.id}`} data-workspace={item.id} className={`rail-button ${selected===item.id?'active':''}`} aria-label={item.label} aria-current={selected===item.id?'page':undefined} onClick={()=>onSelect(item.id,item.section)}><item.Icon size={20} strokeWidth={selected===item.id?1.9:1.65}/><span className="rail-tooltip">{item.label}<kbd>Ctrl {i===9?'0':i+1}</kbd></span></button>;
  return <nav className="icon-rail" ref={root} aria-label="主工作区"><div className="rail-lens" ref={lens} aria-hidden="true"><span className="lens-caustic"/></div><div className="rail-primary">{railItems.slice(0,6).map(button)}</div><div className="rail-secondary">{railItems.slice(6).map((x,i)=>button(x,i+6))}</div></nav>;
}
