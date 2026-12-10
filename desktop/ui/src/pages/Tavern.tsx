import { useCallback, useEffect, useState } from 'react';
import { BookOpen, Check, Download, Heart, Pencil, RefreshCw, Save, Sparkles, Trash2 } from 'lucide-react';
import { api, isTauri } from '../api/bridge';
import { array, object, string } from '../api/config';
import { download, readCharacter, savePath } from '../api/files';
import type { Json, JsonObject, TavernEntry } from '../api/types';
import { FileDrop, ResourceError, useResource } from '../components/Resource';
import { useApp } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { LiquidModal } from '../components/glass/LiquidModal';
import { Empty, Field, PageHeader, SearchField } from '../components/ui';

const cardData = (entry: TavernEntry): JsonObject => object((entry.card.data ?? entry.card) as Json);
function setCardData(entry: TavernEntry, data: JsonObject): TavernEntry {
  return { ...entry, card: entry.card.data ? { ...entry.card, data } : { ...entry.card, ...data } };
}

const avatarTones = ['tone-blue', 'tone-green', 'tone-amber', 'tone-indigo', 'tone-rose', 'tone-slate'] as const;
function avatarTone(id: string): string {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
  return avatarTones[h % avatarTones.length];
}
function monogram(name: string): string {
  const clean = name.trim();
  if (!clean) return '角';
  return Array.from(clean)[0]!.toUpperCase();
}

export function Tavern() {
  const { setPersona, run, notify, busy } = useApp();
  const defaultProfile = useResource('/api/v1/config-profiles/default');
  const activePersona = defaultProfile.data !== null && !defaultProfile.error
    ? string(object(object(object(object(object(defaultProfile.data).config).agent_runner).config).persona).persona_id)
    : '';
  const [items, setItems] = useState<TavernEntry[]>([]);
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState('all');
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);
  const [selected, setSelected] = useState<TavernEntry | null>(null);
  const [tab, setTab] = useState('设定');
  const [editing, setEditing] = useState(false);
  const [remove, setRemove] = useState<TavernEntry | null>(null);
  const [advanced, setAdvanced] = useState('');
  const [advancedError, setAdvancedError] = useState('');

  const reload = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const result = await api.studio_tavern_library();
      setItems(result.items);
      return result.items;
    } catch (e) {
      setError(String(e));
      return [];
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { void reload(); }, [reload]);

  const save = async (entry: TavernEntry) => {
    const saved = await api.studio_save_tavern_card(entry);
    setItems(old => [...old.filter(x => x.id !== saved.id), saved]);
    setSelected(saved);
    return saved;
  };

  const importFile = async (path: string, file?: File) => {
    if (!/\.(png|json)$/iu.test(path)) throw new Error('请选择 PNG 或 JSON 角色卡');
    await run('导入角色卡', async () => {
      if (file) {
        const parsed = await readCharacter(file);
        let raw: Record<string, unknown> = parsed.card;
        if (/\.json$/iu.test(file.name)) {
          const original: unknown = JSON.parse(await file.text());
          if (original && typeof original === 'object' && !Array.isArray(original)) raw = original as Record<string, unknown>;
        }
        const { registerDemoCard } = await import('../api/mock');
        const mockPath = registerDemoCard(parsed);
        await api.studio_preview_character(mockPath);
        await api.studio_import_character(mockPath);
        const saved = await api.studio_save_tavern_card({ id: parsed.id, card: raw, source: file.name, tags: ['导入'] });
        await reload();
        setSelected(saved);
      } else {
        const before = new Set(items.map(x => x.id));
        const preview = await api.studio_preview_character(path);
        const imported = await api.studio_import_character(path);
        const next = await reload();
        setSelected(
          next.find(x => !before.has(x.id) && (x.name === imported.persona_id || string(cardData(x).name) === preview.personaId))
          ?? next.find(x => x.name === imported.persona_id)
          ?? null
        );
      }
      setTab('设定');
      setEditing(false);
    }, '角色卡已导入本机仓库');
  };

  const editedEntry = (entry: TavernEntry): TavernEntry => {
    if (tab !== '原始 JSON') return entry;
    try {
      const raw: unknown = JSON.parse(advanced);
      if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new Error('角色卡必须是 JSON 对象');
      setAdvancedError('');
      return { ...entry, card: raw as Record<string, unknown> };
    } catch (e) {
      setAdvancedError(String(e));
      throw e;
    }
  };

  const exportCard = async (entry: TavernEntry) => {
    await run('导出酒馆角色卡', async () => {
      const name = String(cardData(entry).name ?? entry.name ?? '角色卡');
      if (isTauri) {
        const destination = await savePath(`${name}.json`, ['json']);
        if (destination) await api.studio_export_persona(String(entry.id), destination);
      } else {
        await api.studio_export_persona(String(entry.id), `${name}.json`);
        const data = structuredClone(cardData(entry));
        const index = entry.selected_greeting ?? 0;
        if (index > 0) data.first_mes = array(data.alternate_greetings)[index - 1] ?? data.first_mes;
        download(`${name}.json`, JSON.stringify({ spec: 'chara_card_v2', spec_version: '2.0', data }, null, 2));
      }
    }, '酒馆 V2 JSON 已导出');
  };

  const filtered = items
    .filter(e => {
      const d = cardData(e);
      return `${e.name ?? d.name} ${e.description ?? d.description} ${(e.tags ?? []).join(' ')}`.toLowerCase().includes(search.toLowerCase())
        && (filter === 'all' || (filter === 'favorites' && e.favorite) || (filter === 'local' && (/^(local-|import-)/u.test(String(e.id)) || /\.(json|png)$/iu.test(String(e.source ?? '')))));
    })
    .sort((a, b) => Number(b.favorite ?? false) - Number(a.favorite ?? false));

  const d = selected ? cardData(selected) : {};
  const greetings = [string(d.first_mes), ...array(d.alternate_greetings).map(x => string(x))];
  const update = (key: string, value: Json) => { if (selected) setSelected(setCardData(selected, { ...cardData(selected), [key]: value })); };

  return (
    <div className="page">
      <PageHeader
        title="酒馆角色仓库"
        description={`${items.length} 张角色卡 · PNG / JSON · 酒馆 V1 / V2 / V3`}
        actions={
          <button className="icon-button" aria-label="刷新角色仓库" onClick={() => { void reload(); void defaultProfile.reload(); }}>
            <RefreshCw size={15} />
          </button>
        }
      />
      <div className="page-body stack">
        <div className="row between wrap">
          <div className="tabs">
            {[['all', '全部'], ['favorites', '收藏'], ['local', '本机导入']].map(([value, label]) => (
              <LiquidChoice key={value} selected={filter === value} onClick={() => setFilter(value)}>{label}</LiquidChoice>
            ))}
          </div>
          <SearchField value={search} onChange={setSearch} placeholder="搜索角色、设定或标签" />
        </div>

        <FileDrop extensions={['png', 'json']} onFile={importFile} label="导入 PNG / JSON 角色卡，或拖入此处" />
        <ResourceError error={error} loading={loading} count={items.length} />
        {!activePersona && (
          <p className="field-hint">
            {defaultProfile.loading ? '正在读取默认人设…' : defaultProfile.error ? '默认人设未读取，启动 AstrBot 后刷新可确认应用状态。' : '默认配置尚未绑定人设。'}
          </p>
        )}

        <div className="character-grid role-grid">
          {filtered.map(entry => {
            const data = cardData(entry);
            const name = entry.name || string(data.name, '未命名角色');
            const desc = entry.description || string(data.description) || string(data.personality);
            const tags = (entry.tags ?? array(data.tags).map(t => string(t))).filter(Boolean).slice(0, 3);
            const active = !!activePersona && (activePersona === name || activePersona === string(data.name));
            const isWhale = /鲸|whale|鱼鱼/iu.test(name);

            return (
              <LiquidPanel className="role-card" key={entry.id}>
                <div className="role-head">
                  <button
                    className={`role-avatar ${isWhale ? '' : avatarTone(String(entry.id))}`}
                    aria-label={`预览 ${name}`}
                    onClick={() => { setSelected(structuredClone(entry)); setTab('设定'); setEditing(false); }}
                  >
                    {isWhale ? <img src="/whale_girl.png" alt={name} /> : monogram(name)}
                  </button>
                  <div className="tavern-title-col">
                    <h3 title={name}>{name}</h3>
                    <span className="tavern-source">{active ? '当前默认人设' : String(entry.source ?? '内置精选')}</span>
                  </div>
                  <button
                    className={`icon-button ${entry.favorite ? 'primary-text' : ''}`}
                    aria-label={`${entry.favorite ? '取消收藏' : '收藏'} ${name}`}
                    disabled={!!busy}
                    onClick={() => void run('保存收藏', async () => {
                      const result = await api.studio_save_tavern_card({ ...entry, favorite: !entry.favorite });
                      setItems(old => old.map(x => x.id === result.id ? result : x));
                    })}
                  >
                    <Heart size={15} fill={entry.favorite ? 'currentColor' : 'none'} />
                  </button>
                </div>

                <p className="role-description">{desc || '暂无角色简介，点击查看完整设定。'}</p>

                <div className="row wrap" style={{ gap: 6 }}>
                  {tags.map((tag, j) => <span key={`${tag}-${j}`} className="badge">{tag}</span>)}
                  {active && <span className="badge blue"><Check size={10} />已应用</span>}
                </div>

                <div className="tavern-footer">
                  <button className="text-button" onClick={() => { setSelected(structuredClone(entry)); setTab('设定'); setEditing(false); }}>
                    查看与编辑
                  </button>
                  <LiquidOutlinedButton
                    small
                    disabled={!!busy}
                    onClick={() => void run('应用人设', async () => {
                      await api.studio_apply_persona(String(entry.id));
                      setPersona(name);
                      await defaultProfile.reload();
                    }, '已应用到 AstrBot 默认人设')}
                  >
                    <Sparkles size={12} />{active ? '已启用' : '应用'}
                  </LiquidOutlinedButton>
                </div>
              </LiquidPanel>
            );
          })}
        </div>
        {!loading && !error && !filtered.length && <Empty title="没有匹配的角色" description="换个关键词，或导入自己的角色卡。" />}
      </div>

      <LiquidModal open={!!selected} title={selected?.name || string(d.name, '角色卡')} onClose={() => { setSelected(null); setEditing(false); }} wide>
        {selected && (
          <>
            <div className="row between">
              <small className="muted">{String(selected.source ?? '本机角色卡')} · 修改会保存到本机仓库</small>
              <button className="text-button" onClick={() => setEditing(!editing)}><Pencil size={13} />{editing ? '预览' : '编辑'}</button>
            </div>
            <div className="tabs" style={{ marginTop: 12 }}>
              {['设定', '开场', '世界书', '原始 JSON'].map(t => (
                <LiquidChoice key={t} selected={tab === t} onClick={() => { setTab(t); if (t === '原始 JSON') setAdvanced(JSON.stringify(selected.card, null, 2)); }}>{t}</LiquidChoice>
              ))}
            </div>
            <div className="character-editor stack">
              {tab === '设定' ? (
                editing ? (
                  <>
                    {[['name', '角色名称'], ['description', '人物设定'], ['personality', '性格'], ['scenario', '场景'], ['system_prompt', '系统指令'], ['mes_example', '示例对话']].map(([key, label]) => (
                      <Field key={key} label={label} value={string(d[key])} onChange={value => update(key, value)} multiline={key !== 'name'} rows={key === 'description' ? 5 : 3} />
                    ))}
                  </>
                ) : (
                  <>
                    {[['description', '人物设定'], ['personality', '性格'], ['scenario', '场景'], ['system_prompt', '系统指令'], ['mes_example', '示例对话']].map(([key, label]) =>
                      string(d[key]) ? <section key={key}><h3>{label}</h3><p className="character-detail">{string(d[key])}</p></section> : null
                    )}
                  </>
                )
              ) : tab === '开场' ? (
                <>
                  <label className="field">
                    <span className="field-label">应用与导出时使用的开场</span>
                    <select value={selected.selected_greeting ?? 0} onChange={e => setSelected({ ...selected, selected_greeting: Number(e.target.value) })}>
                      {greetings.map((_, i) => <option key={i} value={i}>{i === 0 ? '原始开场' : `备用开场 ${i}`}</option>)}
                    </select>
                  </label>
                  {greetings.map((greeting, i) => (
                    <div key={i}>
                      {editing ? (
                        <Field
                          label={i === 0 ? '原始开场' : `备用开场 ${i}`}
                          value={greeting}
                          onChange={value => {
                            if (i === 0) update('first_mes', value);
                            else { const alt = array(d.alternate_greetings); alt[i - 1] = value; update('alternate_greetings', alt); }
                          }}
                          multiline
                          rows={3}
                        />
                      ) : (
                        <><h3>{i === 0 ? '原始开场' : `备用开场 ${i}`}</h3><p className="character-detail">{greeting || '未设置'}</p></>
                      )}
                    </div>
                  ))}
                  {editing && <button className="text-button" onClick={() => update('alternate_greetings', [...array(d.alternate_greetings), ''])}>添加备用开场</button>}
                  <p className="field-hint">选择备用开场只影响应用与导出的副本，原始开场会保留。</p>
                </>
              ) : tab === '世界书' ? (
                <>
                  {array(object(d.character_book).entries).length ? (
                    array(object(d.character_book).entries).map((entry, i) => {
                      const e = object(entry);
                      return (
                        <section key={i}>
                          <div className="row">
                            <BookOpen size={14} />
                            <h3>{array(e.keys).map(x => string(x)).join('、') || `条目 ${i + 1}`}</h3>
                            <span className="badge">{e.enabled === false ? '未启用' : '启用'}</span>
                          </div>
                          <p className="character-detail">{string(e.content)}</p>
                        </section>
                      );
                    })
                  ) : (
                    <Empty title="没有附带世界书" description="可在原始 JSON 中编辑 character_book，所有未知字段会保留。" />
                  )}
                </>
              ) : (
                <>
                  <Field label="完整角色卡 JSON" value={advanced} onChange={setAdvanced} multiline rows={18} />
                  {advancedError && <p className="error-text">{advancedError}</p>}
                  <button
                    className="text-button"
                    onClick={() => {
                      try {
                        const raw: unknown = JSON.parse(advanced);
                        if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new Error('角色卡必须是 JSON 对象');
                        setSelected({ ...selected, card: raw as Record<string, unknown> });
                        setAdvancedError('');
                        notify('JSON 已载入编辑器，保存后生效');
                      } catch (e) { setAdvancedError(String(e)); }
                    }}
                  >
                    载入 JSON 修改
                  </button>
                </>
              )}
            </div>
            <div className="modal-actions">
              <button className="icon-button error-text" aria-label="删除或隐藏角色卡" onClick={() => setRemove(selected)}><Trash2 size={15} /></button>
              <LiquidOutlinedButton disabled={!!busy} onClick={() => void exportCard(selected)}><Download size={14} />导出 V2 JSON</LiquidOutlinedButton>
              <LiquidOutlinedButton disabled={!!busy} onClick={() => void run('保存角色卡', async () => { const saved = await save(editedEntry(selected)); setEditing(false); setSelected(saved); }, '角色卡已保存')}><Save size={14} />保存修改</LiquidOutlinedButton>
              <LiquidButton disabled={!!busy} onClick={() => void run('保存并应用角色卡', async () => { const saved = await save(editedEntry(selected)); await api.studio_apply_persona(String(saved.id)); setPersona(saved.name || string(cardData(saved).name)); await defaultProfile.reload(); setSelected(null); }, '已保存并应用人设')}><Check size={14} />保存并应用</LiquidButton>
            </div>
          </>
        )}
      </LiquidModal>

      <LiquidModal open={!!remove} title="移除角色卡" onClose={() => setRemove(null)}>
        <p className="muted">将移除「{remove?.name}」。内置卡会从仓库隐藏，本机导入卡会删除；已创建的 AstrBot 人设仍可单独管理。</p>
        <div className="modal-actions">
          <LiquidOutlinedButton onClick={() => setRemove(null)}>取消</LiquidOutlinedButton>
          <LiquidButton danger disabled={!!busy} onClick={() => void run('移除角色卡', async () => { await api.studio_delete_tavern_card(String(remove?.id)); setSelected(null); setRemove(null); await reload(); }, '角色卡已移除')}>移除角色卡</LiquidButton>
        </div>
      </LiquidModal>
    </div>
  );
}
