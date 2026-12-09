import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowUp, MessageCircle, Plus, Square, Trash2, UserRound, Sparkles, MoreHorizontal } from 'lucide-react';
import { api, isTauri, subscribe } from '../api/bridge';
import { array, object, payload, rows, string } from '../api/config';
import type { ChatEvent, Json, Message, Session } from '../api/types';
import { useApp } from '../state/AppContext';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidOutlinedButton } from '../components/glass/LiquidOutlinedButton';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidModal } from '../components/glass/LiquidModal';
import { Empty, Field } from '../components/ui';
import { Markdown } from '../components/Markdown';

function messageText(value: Json | undefined): string {
  if (typeof value === 'string') return value;
  if (Array.isArray(value)) return value.map(v => { const o = object(v); return o.type === 'text' || o.type === 'plain' ? string(o.text, string(o.data)) : ''; }).join('');
  return '';
}
function historyMessages(value: Json): Message[] {
  const data = payload(value), list = Array.isArray(data) ? data : array(object(data).history ?? object(data).messages);
  return list.map((raw, i) => { const m = object(raw); return { id: string(m.id, `history-${i}`), role: m.role === 'user' || m.mine === true ? 'user' as const : 'assistant' as const, content: messageText(m.content ?? m.message ?? m.text ?? m.chain), stopped: m.stopped === true }; }).filter(m => !!m.content);
}
export function Chat() {
  const { persona, notify, navigate, runtime } = useApp();
  const [sessions, setSessions] = useState<Session[]>([]), [selected, setSelected] = useState(''), [messages, setMessages] = useState<Message[]>([]);
  const [draft, setDraft] = useState(''), [generating, setGenerating] = useState(false), [working, setWorking] = useState(false), [stopping, setStopping] = useState(false);
  const [deleteId, setDeleteId] = useState(''), [newOpen, setNewOpen] = useState(false), [title, setTitle] = useState('新的海边对话');
  const current = useRef(''), activeStream = useRef(''), messagesEnd = useRef<HTMLDivElement>(null), scroller = useRef<HTMLDivElement>(null), follow = useRef(true);
  const listenerReady = useRef<Promise<void>>(Promise.resolve()), generation = useRef(0), warned = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const loadSessions = useCallback(async () => {
    const value = await api.chat_sessions();
    const list = rows(value, 'sessions').map(s => ({ id: string(s.session_id, string(s.id)), title: string(s.display_name, string(s.title, '新的对话')), updated: string(s.updated_at, '最近') })).filter(s => s.id);
    setSessions(list); return list;
  }, []);
  const loadHistory = useCallback(async (id: string) => {
    const stamp = ++generation.current; setWorking(true); current.current = id; setSelected(id);
    try { const value = await api.chat_history(id); if (stamp === generation.current) { setMessages(historyMessages(value)); follow.current = true; } }
    catch (e) { notify(String(e), 'error'); } finally { if (stamp === generation.current) setWorking(false); }
  }, [notify]);
  useEffect(() => {
    let disposed = false; let off: (() => void) | undefined;
    listenerReady.current = subscribe('chat:event', (event: ChatEvent) => {
      if (event.session !== current.current || disposed) return;
      if (event.error) notify(event.error, 'error');
      if (event.done) { setGenerating(false); setStopping(false); activeStream.current = ''; clearTimeout(warned.current); setMessages(old => old.map((m, i) => i === old.length - 1 ? { ...m, stopped: event.cancelled } : m)); return; }
      let raw = event.data;
      if (typeof raw === 'string') { if (raw === '[DONE]') return; try { raw = JSON.parse(raw) as Json; } catch { return; } }
      const data = object(raw);
      if (data.type === 'error') { notify(string(data.data, '对话未完成'), 'error'); return; }
      if (data.type !== 'plain' || ['reasoning', 'think'].includes(string(data.chain_type))) return;
      const text = string(data.data); if (!text) return;
      clearTimeout(warned.current);
      setMessages(old => { const list = [...old], last = list.at(-1); if (last?.role === 'assistant') list[list.length - 1] = { ...last, content: data.streaming ? last.content + text : text }; return list; });
    }).then(fn => { if (disposed) fn(); else off = fn; });
    listenerReady.current.catch(e => notify(String(e), 'error'));
    loadSessions().then(list => { if (!disposed && list[0]) void loadHistory(list[0].id); }).catch(e => notify(String(e), 'error'));
    return () => { disposed = true; off?.(); clearTimeout(warned.current); };
  }, [loadHistory, loadSessions, notify]);
  useEffect(() => { if (follow.current) messagesEnd.current?.scrollIntoView({ behavior: 'instant', block: 'end' }); }, [messages, generating]);
  const create = async () => {
    if (!title.trim()) return; setWorking(true);
    try { const result = await api.chat_create_session(title.trim()); const id = string(object(payload(result)).session_id); if (!id) throw new Error('服务未返回会话 ID'); await loadSessions(); setNewOpen(false); await loadHistory(id); }
    catch (e) { notify(String(e), 'error'); } finally { setWorking(false); }
  };
  const send = async () => {
    if (!draft.trim() || generating || working || stopping) return;
    const text = draft.trim(); let id = current.current;
    setWorking(true);
    try {
      await listenerReady.current;
      if (!id) { const result = await api.chat_create_session(text.slice(0, 28)); id = string(object(payload(result)).session_id); if (!id) throw new Error('服务未返回会话 ID'); current.current = id; setSelected(id); await loadSessions(); }
      activeStream.current = id; setGenerating(true); setDraft(''); follow.current = true;
      setMessages(old => [...old, { id: crypto.randomUUID(), role: 'user', content: text }, { id: crypto.randomUUID(), role: 'assistant', content: '' }]);
      await api.chat_send(id, text);
      if (isTauri) warned.current = setTimeout(() => notify('尚未收到宿主实时事件。可以停止生成后重新载入历史记录。'), 18000);
    } catch (e) { setGenerating(false); activeStream.current = ''; setDraft(text); notify(String(e), 'error'); }
    finally { setWorking(false); }
  };
  const cancel = async () => {
    if (!activeStream.current || stopping) return;
    setStopping(true);
    try { await api.chat_cancel(activeStream.current); setGenerating(false); setStopping(false); activeStream.current = ''; clearTimeout(warned.current); setMessages(old => old.map((m, i) => i === old.length - 1 ? { ...m, stopped: true } : m)); }
    catch (e) { setStopping(false); notify(`未确认远端已停止：${String(e)}`, 'error'); }
  };
  return <div className="workspace"><aside className="sidebar chat-sidebar"><div className="sidebar-heading"><span className="eyebrow">A MOMENT TO TALK</span><h2>聊一会儿</h2></div><LiquidButton disabled={generating || working} onClick={() => { setTitle('新的海边对话'); setNewOpen(true); }}><Plus size={16} />新建会话</LiquidButton><div className="sidebar-group-label">最近的对话</div>{sessions.map(s => <div className={`session-item ${selected === s.id ? 'selected' : ''}`} key={s.id}><button disabled={generating || working} onClick={() => void loadHistory(s.id)}><strong>{s.title}</strong><small>{s.updated}</small></button><button className="icon-button" aria-label={`删除会话 ${s.title}`} disabled={generating || working} onClick={() => setDeleteId(s.id)}><Trash2 size={13} /></button></div>)}<div className="sidebar-bottom"><div className="row"><Sparkles size={14} />{persona}</div><p>把想说的话，留在这里。<br />每段对话，都有它的温度。</p></div></aside><section className="chat-area"><div className="chat-header"><div><h2>{sessions.find(s => s.id === selected)?.title ?? '开始一段新的对话'}</h2><small><span className="status-dot" />{generating ? '鲸鱼娘正在想怎么回答…' : isTauri && !runtime?.astrbot.ready ? '请先启动 AstrBot 服务' : '我在这里，慢慢说。'}</small></div><div className="row"><button className="badge blue" style={{ border: 0 }} onClick={() => navigate('tools', 'personas')}><Sparkles size={11} />{persona}</button><button className="icon-button" aria-label="重新载入聊天记录" disabled={generating || working || !selected} onClick={() => void loadHistory(selected)}><MoreHorizontal size={19} /></button></div></div><div className="chat-messages" ref={scroller} onScroll={() => { const el = scroller.current!; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 100; }}>{messages.length === 0 ? <Empty title={working ? '正在翻开这一页…' : '今天想聊点什么？'} description="一个突如其来的念头，或者一件想分享的小事，都可以。"><div className="chat-suggestions">{['我今天有点累了', '帮我写一段 Python 代码', '一起计划一个轻松的周末'].map(text => <LiquidOutlinedButton small key={text} onClick={() => setDraft(text)}>{text}</LiquidOutlinedButton>)}</div></Empty> : messages.map((m, i) => <article key={m.id} className={`message ${m.role}`}><div className="message-avatar">{m.role === 'user' ? <UserRound size={16} /> : <img src="/whale_girl.png" alt="鲸鱼娘" />}</div><div className="message-content">{m.role === 'assistant' && <div className="message-label">{persona}{generating && i === messages.length - 1 ? ' · 正在回复' : ''}</div>}{m.role === 'user' ? m.content : m.content ? <Markdown text={m.content} /> : generating ? <div className="typing-dots" aria-label="正在生成"><i /><i /><i /></div> : <p className="muted">这次没有收到文字回复，请检查模型或插件设置。</p>}{m.stopped && <small className="muted">已停止生成</small>}</div></article>)}<div ref={messagesEnd} /></div><LiquidPanel className="chat-composer"><textarea aria-label="聊天消息" placeholder={`说点什么吧，${persona}在听…`} value={draft} maxLength={32000} onChange={e => setDraft(e.target.value)} onKeyDown={e => { if (e.ctrlKey && e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); } }} /><div className="composer-toolbar"><span><MessageCircle size={12} style={{ verticalAlign: 'middle', marginRight: 5 }} />本机对话 · Ctrl + Enter 发送</span>{generating ? <LiquidButton small loading={stopping} onClick={() => void cancel()}><Square size={12} fill="currentColor" />停止生成</LiquidButton> : <LiquidButton small disabled={!draft.trim() || working} onClick={() => void send()}>发送 <ArrowUp size={15} /></LiquidButton>}</div></LiquidPanel><div className="chat-disclaimer">给思绪一点空间。回复由 AI 生成，请按需核实。</div></section><LiquidModal open={newOpen} title="开启一段新对话" onClose={() => setNewOpen(false)}><Field label="会话名称" value={title} onChange={setTitle} maxLength={120} /><div className="modal-actions"><LiquidButton loading={working} disabled={!title.trim()} onClick={() => void create()}>创建会话</LiquidButton></div></LiquidModal><LiquidModal open={!!deleteId} title="删除这段对话？" onClose={() => setDeleteId('')}><p className="muted">删除后，这段会话的历史记录将无法恢复。</p><div className="modal-actions"><LiquidOutlinedButton onClick={() => setDeleteId('')}>留下它</LiquidOutlinedButton><LiquidButton danger loading={working} onClick={() => { setWorking(true); api.chat_delete_session(deleteId).then(async () => { if (deleteId === selected) { current.current = ''; setSelected(''); setMessages([]); } await loadSessions(); setDeleteId(''); notify('会话已删除', 'success'); }).catch(e => notify(String(e), 'error')).finally(() => setWorking(false)); }}>确认删除</LiquidButton></div></LiquidModal></div>;
}
