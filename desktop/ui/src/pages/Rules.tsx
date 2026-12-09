import { useEffect, useMemo, useState } from 'react';
import { CheckCircle2, CircleSlash, FlaskConical, Save, ShieldCheck } from 'lucide-react';
import { api } from '../api/bridge';
import { buildConfig, defaultOptions, evaluateRule, parseIds, readModel } from '../api/config';
import type { ReplyRuleResult } from '../api/types';
import { useApp } from '../state/AppContext';
import { LiquidPanel } from '../components/glass/LiquidPanel';
import { LiquidButton } from '../components/glass/LiquidButton';
import { LiquidChoice } from '../components/glass/LiquidChoice';
import { LiquidSwitch } from '../components/glass/LiquidSwitch';
import { Field, PageHeader, SectionTitle } from '../components/ui';
export function Rules() {
  const { config, run, refreshConfig, busy } = useApp();
  const [owner, setOwner] = useState(''), [friends, setFriends] = useState(''), [groups, setGroups] = useState(''), [options, setOptions] = useState(defaultOptions);
  const [recipient, setRecipient] = useState('100001'), [group, setGroup] = useState(false), [mention, setMention] = useState(false), [message, setMessage] = useState('鲸语，今天过得怎么样？');
  const [result, setResult] = useState<ReplyRuleResult | ''>(''), [error, setError] = useState('');
  useEffect(() => { const m = readModel(config.value); setOwner(m.owner); setFriends(m.friends); setGroups(m.groups); setOptions(m.options); }, [config]);
  const request = useMemo(() => ({ owner, friends, groups, options, recipient, group, mentionsBot: mention, message }), [owner, friends, groups, options, recipient, group, mention, message]);
  useEffect(() => {
    let cancelled = false; const timer = setTimeout(() => {
      try { evaluateRule(request); } catch (e) { setError(String(e).replace(/^Error: /u, '')); setResult(''); return; }
      api.config_preview_reply_rule(request).then(r => { if (!cancelled) { setResult(r); setError(''); } }).catch(e => { if (!cancelled) { setError(String(e)); setResult(''); } });
    }, 180); return () => { cancelled = true; clearTimeout(timer); };
  }, [request]);
  const save = () => run('保存回复规则', async () => {
    parseIds(friends); parseIds(groups); if (!/^[1-9][0-9]{4,19}$/u.test(owner)) throw new Error('请先填写有效的主人 QQ');
    const model = readModel(config.value); if (!model.owner) throw new Error('请先在云端模型页面保存配置');
    const next = buildConfig(config.value, { ...model, owner, friends, groups, options }, true); next.admins_id = [owner];
    await api.config_write({ value: next }); await refreshConfig();
  }, '回复规则已保存，下次启动引擎时生效');
  const description = result === 'ALLOWED' ? group ? '该群在允许名单中，消息满足唤醒条件。' : '这位好友在允许名单中，消息满足回复条件。' : result === 'NOT_ALLOWED' ? group ? '该群不在允许名单中，主人身份不会绕过群允许名单。' : '这位好友不在允许名单中，也不是主人。' : '已在允许名单中，但缺少唤醒词、/ 指令或 @ 机器人。';
  return <div className="page"><PageHeader eyebrow="A THOUGHTFUL REPLY" title="在合适的时候，回应" description="决定谁能唤醒鲸语，再用一条消息试试看。" actions={<LiquidButton disabled={!!busy} onClick={() => void save()}><Save size={15} />保存规则</LiquidButton>} /><div className="grid-2"><div className="stack"><LiquidPanel><SectionTitle title="谁可以和鲸语说话"><ShieldCheck size={17} className="primary-text" /></SectionTitle><div className="stack tight"><Field label="主人 QQ" value={owner} onChange={setOwner} placeholder="你的 QQ 号" hint="主人始终可以私聊；群聊仍遵循群允许名单。" /><Field label="好友允许名单" value={friends} onChange={setFriends} placeholder="100001, 100002" hint="用逗号、分号或换行分隔。" /><Field label="群聊允许名单" value={groups} onChange={setGroups} placeholder="123456789" /><Field label="唤醒词" value={options.wakeWord} onChange={wakeWord => setOptions({ ...options, wakeWord })} maxLength={16} /></div><LiquidSwitch title="好友私聊也需要唤醒" description="关闭时，允许名单中的好友可直接对话。" checked={options.friendNeedsWake} onChange={friendNeedsWake => setOptions({ ...options, friendNeedsWake })} /><LiquidSwitch title="群聊仅通过 @ 或 / 唤醒" description="开启后，普通唤醒词不再触发群聊回复。" checked={options.groupMentionOnly} onChange={groupMentionOnly => setOptions({ ...options, groupMentionOnly })} /></LiquidPanel><LiquidPanel><h3>让回复更清晰</h3><LiquidSwitch title="引用原消息" checked={options.replyWithQuote} onChange={replyWithQuote => setOptions({ ...options, replyWithQuote })} /><LiquidSwitch title="回复时 @ 对方" checked={options.replyWithMention} onChange={replyWithMention => setOptions({ ...options, replyWithMention })} /></LiquidPanel></div><LiquidPanel style={{ alignSelf: 'start' }}><SectionTitle title="规则试算器"><span className="badge blue"><FlaskConical size={11} />实时本地试算</span></SectionTitle><p className="muted" style={{ fontSize: 11, marginBottom: 20 }}>不用真的发出消息，先看看鲸语会不会回应。</p><div className="tabs" style={{ marginBottom: 20 }}><LiquidChoice selected={!group} onClick={() => { setGroup(false); setRecipient(owner || '100001'); }}>好友私聊</LiquidChoice><LiquidChoice selected={group} onClick={() => { setGroup(true); setRecipient('123456789'); }}>群聊消息</LiquidChoice></div><div className="stack tight"><Field label={group ? '测试群号' : '测试好友 QQ'} value={recipient} onChange={setRecipient} /><Field label="测试消息" value={message} onChange={setMessage} multiline /><LiquidSwitch title="消息包含 @ 机器人" checked={mention} onChange={setMention} /><div className={`rule-result ${result === 'ALLOWED' ? 'allowed' : ''}`}>{result === 'ALLOWED' ? <CheckCircle2 size={23} /> : <CircleSlash size={23} />}<div><h3>{error ? '请检查输入' : result === 'ALLOWED' ? '会回复这条消息' : result === 'NOT_ALLOWED' ? '不会回复 · 未被允许' : result === 'NOT_AWAKENED' ? '不会回复 · 尚未唤醒' : '正在试算…'}</h3><p>{error || description}</p></div></div><p className="field-hint">试算只判断允许名单与唤醒条件，不会向 QQ 发送消息。</p></div></LiquidPanel></div></div>;
}
