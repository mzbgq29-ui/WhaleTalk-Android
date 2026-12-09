import { useEffect, useRef, useState } from 'react';
import { BookOpen, Check, ChevronRight, Download, Feather, Heart, Moon, Sparkles, Stars, Upload, Waves } from 'lucide-react';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { api, isTauri } from '../api/bridge';
import { choosePath, download, loadLibrary, readCharacter } from '../api/files';
import type { TavernItem } from '../api/types';
import { useApp } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { LiquidModal } from '../components/glass/LiquidModal';
import { Empty, PageHeader, SearchField } from '../components/ui';

const glyphs = [Waves, Feather, Moon, Heart, Sparkles, BookOpen, Stars];
export function Tavern({ personas = false }: { personas?: boolean }) {
  const { persona, setPersona, run, notify, busy, navigate } = useApp();
  const [items, setItems] = useState<TavernItem[]>([]), [search, setSearch] = useState(''), [filter, setFilter] = useState('全部角色');
  const [selected, setSelected] = useState<TavernItem | null>(null), [detail, setDetail] = useState('性格与设定'), [dragging, setDragging] = useState(false), [failed, setFailed] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null), nativePaths = useRef(new Map<string, string>()), nativeImport = useRef<(path: string) => void>(() => {});
  const reload = () => { setFailed(false); loadLibrary().then(setItems).catch(e => { setFailed(true); notify(String(e), 'error'); }); };
  useEffect(reload, [notify]);
  async function importNative(path: string) {
    await run('读取角色卡', async () => {
      const preview = await api.studio_preview_character(path), parsed = await api.studio_import_character(path);
      const item: TavernItem = { id: parsed.persona_id, name: path.split(/[\\/]/u).at(-1)?.replace(/\.(png|json)$/iu, '') ?? '导入角色', description: '已由本机引擎解析的角色卡', tags: ['导入'], source: path, license: '用户导入', card: { data: { name: parsed.persona_id, description: parsed.system_prompt, personality: '', scenario: '', first_mes: preview.opening ?? '', alternate_greetings: parsed.begin_dialogs.slice(2) } } };
      nativePaths.current.set(item.id, path); setItems(old => [item, ...old.filter(x => x.id !== item.id)]); setSelected(item); setDetail('性格与设定');
    });
  }
  nativeImport.current = path => { void importNative(path); };
  useEffect(() => {
    if (!isTauri) return;
    let disposed = false, off: (() => void) | undefined;
    getCurrentWebviewWindow().onDragDropEvent(event => {
      if (event.payload.type === 'over') setDragging(true);
      else if (event.payload.type === 'leave') setDragging(false);
      else if (event.payload.type === 'drop') { setDragging(false); const path = event.payload.paths[0]; if (path && /\.(png|json)$/iu.test(path)) nativeImport.current(path); else notify('请选择 PNG 或 JSON 角色卡', 'error'); }
    }).then(fn => { if (disposed) fn(); else off = fn; }).catch(e => notify(String(e), 'error'));
    return () => { disposed = true; off?.(); };
  }, [notify]);
  async function importFile(file: File) {
    await run('读取角色卡', async () => {
      const item = await readCharacter(file); const { registerDemoCard } = await import('../api/mock'); const path = registerDemoCard(item);
      await api.studio_preview_character(path); await api.studio_import_character(path);
      setItems(old => [item, ...old]); setSelected(item); setDetail('性格与设定');
    });
  }
  const choose = () => { if (isTauri) choosePath(['png', 'json']).then(path => { if (path) void importNative(path); }).catch(e => notify(String(e), 'error')); else fileInput.current?.click(); };
  const apply = async (item: TavernItem) => { await run('选择人设', async () => { await api.studio_apply_persona(item.id); setPersona(item.name.split(' · ')[0]); }, '已选择这位陪伴伙伴'); };
  const exportCard = (item: TavernItem) => { download(`${item.card.data.name || item.name}.json`, JSON.stringify(item.card, null, 2)); notify('角色卡 JSON 已导出', 'success'); };
  const filtered = items.filter(x => `${x.name}${x.description}${x.tags.join('')}`.toLowerCase().includes(search.toLowerCase()) && (filter === '全部角色' || filter === '我的导入' ? filter === '全部角色' || x.tags.includes('导入') : filter === '原创' ? x.source === 'mzbgq' || x.id.includes('mzbgq') : x.tags.includes('companion') || x.tags.includes('陪伴')));
  const d = selected?.card.data;
  return <div className="page" onDragOver={e => { e.preventDefault(); if (!isTauri) setDragging(true); }} onDragLeave={e => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false); }} onDrop={e => { e.preventDefault(); setDragging(false); if (!isTauri && e.dataTransfer.files[0]) void importFile(e.dataTransfer.files[0]); }}><PageHeader eyebrow={personas ? 'SOMEONE WHO KNOWS YOU' : 'THE CHARACTER ATELIER'} title={personas ? '每一种相遇，都独一无二' : '在这里，遇见你的同频'} description={personas ? '选择当前陪伴的人设，或去仓库发现一个新故事。' : '从深海图书馆到海边小屋，11 个故事，等你走进。'} actions={<LiquidOutlinedButton onClick={choose} disabled={!!busy}><Upload size={15} />导入角色卡</LiquidOutlinedButton>} />
    <input ref={fileInput} type="file" accept=".png,.json" hidden onChange={e => { if (e.target.files?.[0]) void importFile(e.target.files[0]); e.target.value = ''; }} />
    <LiquidPanel accent className="tavern-banner"><img src="/whale_girl.png" alt="鲸鱼娘" /><div className="grow"><span className="eyebrow" style={{ fontSize: 8, letterSpacing: 2 }}>YOUR CURRENT COMPANION</span><h2>{persona}</h2><p>记得你的问题，也记得你上次没问完的那半句话。</p></div><LiquidButton small onClick={() => navigate('chat')}>和她聊聊 <ChevronRight size={14} /></LiquidButton></LiquidPanel>
    <div className="row between wrap" style={{ marginBottom: 21 }}><div className="tabs">{['全部角色', '陪伴', '原创', '我的导入'].map(f => <LiquidChoice key={f} selected={filter === f} onClick={() => setFilter(f)}>{f}</LiquidChoice>)}</div><SearchField value={search} onChange={setSearch} placeholder="搜索角色、故事或标签" /></div>
    {dragging && <div className="drop-zone drag-over" style={{ marginBottom: 18 }}><Upload size={24} /><p>松开，把新的故事带进来 · PNG / JSON</p></div>}
    <div className="character-grid">{filtered.map((item, i) => { const Icon = glyphs[i % glyphs.length], active = persona === item.name.split(' · ')[0]; return <LiquidPanel key={item.id} className="character-card" tabIndex={0} role="button" aria-label={`预览 ${item.name}`} onClick={() => { setSelected(item); setDetail('性格与设定'); }} onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); setSelected(item); setDetail('性格与设定'); } }}><div className="character-art" style={{ filter: `hue-rotate(${i % 3 * -8}deg)` }}>{i === 0 ? <img src="/whale_girl.png" alt="" /> : <Icon size={34} strokeWidth={.9} />}<span className={`badge ${active ? 'blue' : ''}`}>{active && <Check size={10} />}{active ? '当前人设' : item.license === '用户导入' ? '我的导入' : item.id.includes('mzbgq') ? '鲸语原创' : '内置精选'}</span></div><div className="character-body"><h3>{item.name}</h3><p>{item.description}</p><div className="row"><span className="badge">{item.card.data.tags?.[0] ?? (item.tags.includes('fantasy') ? '奇幻' : '日常')}</span><span className="badge">{item.card.data.tags?.[1] ?? '陪伴'}</span><span className="text-button">认识一下 <ChevronRight size={11} /></span></div></div></LiquidPanel>; })}</div>
    {!filtered.length && <Empty title={failed ? '角色仓库暂时没能载入' : '还没找到这位伙伴'} description={failed ? '可以重新加载内置角色卡。' : '换个关键词，或把你的 PNG / JSON 角色卡拖到这里。'}>{failed && <LiquidButton onClick={reload}>重新加载</LiquidButton>}</Empty>}
    <div className="drop-zone" style={{ marginTop: 23 }}><Upload size={18} /><p>把 PNG / JSON 角色卡拖到这里，或者 <button className="text-button" onClick={choose}>从本机选择</button></p><p>支持酒馆 V1 / V2 / V3 · 仅解析静态设定</p></div><p className="page-footer">每张卡片保留原作者与许可信息，让故事被温柔地传递。</p>
    <LiquidModal open={!!selected} title={selected?.name ?? '角色预览'} onClose={() => setSelected(null)} wide>{selected && d && <><div className="row between wrap"><span className="badge blue"><Sparkles size={11} />{selected.license}</span><small className="muted">来源：{selected.source}</small></div><div className="tabs" style={{ marginTop: 21 }}>{['性格与设定', '开场白', '备用开场', '世界书', '示例对话'].map(t => <LiquidChoice key={t} selected={detail === t} onClick={() => setDetail(t)}>{t}</LiquidChoice>)}</div><div className="character-detail">{detail === '性格与设定' ? [d.description, d.personality && `性格\n${d.personality}`, d.scenario && `场景\n${d.scenario}`, d.system_prompt && `角色指令\n${d.system_prompt}`].filter(Boolean).join('\n\n') : detail === '开场白' ? d.first_mes || '这位角色还没有预设开场，试着先打个招呼吧。' : detail === '备用开场' ? d.alternate_greetings?.join('\n\n——\n\n') || '没有预设备用开场。' : detail === '世界书' ? d.character_book?.entries?.map(e => `${e.enabled === false ? '（未启用）' : ''}${e.keys?.join('、') ?? '条目'}\n${e.content ?? ''}`).join('\n\n') || '这张卡片没有附带世界书。' : d.mes_example || '没有附带示例对话。'}</div>{nativePaths.current.has(selected.id) && <p className="field-hint" style={{ marginTop: 12 }}>原生预览展示宿主返回的角色指令与开场摘要。</p>}<div className="modal-actions"><LiquidOutlinedButton onClick={() => exportCard(selected)}><Download size={15} />导出 JSON</LiquidOutlinedButton><LiquidButton disabled={!!busy} onClick={() => void apply(selected)}><Check size={15} />选择这位伙伴</LiquidButton></div></>}</LiquidModal></div>;
}
