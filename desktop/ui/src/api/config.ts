import type { BigFishOptions, Json, JsonObject, ModelConfigRequest, ReplyRuleRequest, ReplyRuleResult } from './types';

export const defaultOptions: BigFishOptions = { mode: 'BALANCED', wakeWord: '鲸语', friendNeedsWake: false, groupMentionOnly: false, replyWithQuote: false, replyWithMention: false, vision: false, groupMemberIdentity: true };
export const defaultModel: ModelConfigRequest = { owner: '', endpoint: 'https://api.deepseek.com/v1', model: 'deepseek-chat', key: '', friends: '', groups: '', options: defaultOptions, customHeaders: [] };
export const object = (value: Json | undefined): JsonObject => value && typeof value === 'object' && !Array.isArray(value) ? value : {};
export const array = (value: Json | undefined): Json[] => Array.isArray(value) ? value : [];
export const string = (value: Json | undefined, fallback = ''): string => typeof value === 'string' ? value : fallback;
export const payload = (value: Json): Json => object(value).data ?? value;
export function rows(value: Json, ...keys: string[]): JsonObject[] {
  const data = payload(value);
  if (Array.isArray(data)) return data.map(object);
  for (const key of keys) if (Array.isArray(object(data)[key])) return array(object(data)[key]).map(object);
  return [];
}
export function readModel(document: JsonObject): ModelConfigRequest {
  const source = array(document.provider_sources).map(object).find(x => x.id === 'bigfish-source') ?? {};
  const model = array(document.provider).map(object).find(x => x.id === 'bigfish-chat') ?? {};
  const platform = object(document.platform_settings), provider = object(document.provider_settings);
  const first = String(array(document.admins_id)[0] ?? '');
  const owner = /^[1-9][0-9]{4,19}$/u.test(first) ? first : '';
  const bridgeId = array(document.platform).map(object).find(x=>x.type==='aiocqhttp' && (x.id==='qq'||x.id==='napcat'))?.id ?? 'qq';
  const whitelist = array(platform.id_whitelist).map(x => string(x));
  const wake = array(document.wake_prefix).map(x => string(x));
  const turns = object(object(object(document.agent_runner).config).compression).max_turns;
  return {
    owner, endpoint: string(source.api_base, defaultModel.endpoint), model: string(model.model, defaultModel.model), key: string(array(source.key)[0]),
    friends: whitelist.filter(x => x.startsWith(`${bridgeId}:FriendMessage:`) && /^[1-9][0-9]{4,19}$/u.test(x.split(':').at(-1) ?? '')).map(x => x.split(':').at(-1)).join(', '), groups: whitelist.filter(x => /^[1-9][0-9]{4,19}$/.test(x)).join(', '),
    customHeaders: Object.entries(object(source.custom_headers)).map(([k, v]) => [k, string(v)]),
    options: { ...defaultOptions, mode: turns === 8 ? 'LIGHT' : turns === 24 ? 'LONG' : 'BALANCED',
      wakeWord: wake.find(x => x !== '/') || '鲸语', groupMentionOnly: wake.length > 0 && !wake.some(x => x !== '/'), friendNeedsWake: platform.friend_message_needs_wake_prefix === true,
      replyWithQuote: platform.reply_with_quote === true, replyWithMention: platform.reply_with_mention === true, vision: array(model.modalities).includes('image'), groupMemberIdentity: provider.identifier !== false },
  };
}
/** Configuration readiness, including the selected provider and its source. */
export function hasConfiguredChatModel(document: JsonObject): boolean {
  if (object(document.provider_settings).enable === false) return false;
  const selected = object(object(object(document.agent_runner).config).model).provider_id;
  return array(document.provider).map(object).some(model => {
    if (model.enable !== true || !string(model.model).trim() || (selected && model.id !== selected)) return false;
    const source = array(document.provider_sources).map(object).find(x => x.id === model.provider_source_id);
    const merged = { ...source, ...model };
    if (merged.provider_type !== 'chat_completion' && (merged.provider_type || merged.type !== 'openai_chat_completion')) return false;
    if (!model.provider_source_id) return true;
    return !!source && source.enable !== false;
  });
}
export function parseIds(text: string): string[] {
  if (text.length > 4096) throw new Error('QQ 号或群号列表过长');
  const ids = [...new Set(text.trim().split(/[\s,，;；]+/u).filter(Boolean))];
  if (ids.length > 100 || ids.some(x => !/^[1-9][0-9]{4,19}$/.test(x))) throw new Error('QQ 号或群号格式不正确，请用逗号分隔');
  return ids;
}
export function parseHeaders(text: string): [string, string][] {
  if (!text.trim()) return [];
  const pairs: [string, string][] = text.trim().startsWith('{') ? Object.entries(JSON.parse(text) as Record<string, unknown>).map(([k, v]) => { if (typeof v !== 'string') throw new Error('请求头值必须是文字'); return [k, v]; }) : text.split('\n').filter(x => x.trim()).map(line => {
    const colon = line.indexOf(':'); if (colon <= 0) throw new Error('请求头请按 Name: Value 填写'); return [line.slice(0, colon).trim(), line.slice(colon + 1).trim()];
  });
  const seen = new Set<string>();
  for (const [name, value] of pairs) {
    const lower = name.toLowerCase();
    if (!/^[!#$%&'*+\-.^_`|~0-9A-Za-z]{1,128}$/.test(name) || !value || value.length > 2048 || /[\u0000-\u001f\u007f-\u009f]/u.test(value)) throw new Error('请求头名称或值无效');
    if (['authorization', 'host', 'content-length', 'content-type', 'transfer-encoding', 'connection', 'proxy-authorization'].includes(lower) || seen.has(lower)) throw new Error(`请勿覆盖或重复请求头 ${name}`);
    seen.add(lower);
  }
  if (pairs.length > 20) throw new Error('自定义请求头最多填写 20 项');
  return pairs;
}
export function validateModel(request: ModelConfigRequest): void {
  parseIds(request.friends); parseIds(request.groups);
  if (request.owner.trim() && !/^[1-9][0-9]{4,19}$/.test(request.owner.trim())) throw new Error('请填写主人的 QQ 号，不是机器人的小号');
  const url = new URL(request.endpoint);
  if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash || /\s|\\/u.test(request.endpoint)) throw new Error('接口地址须为 HTTPS，不能带密钥、查询参数或账号密码');
  if (!request.model.trim() || request.model.length > 160) throw new Error('请填写有效的模型名称');
  if (request.key.length < 8 || request.key.length > 8192 || /\s/u.test(request.key)) throw new Error('请填写完整的 API Key');
  validateOptions(request.options);
  parseHeaders(request.customHeaders.map(([k, v]) => `${k}: ${v}`).join('\n'));
}
export function validateOptions(options: BigFishOptions) {
  if (!/^[\p{L}\p{N}_-]{1,16}$/u.test(options.wakeWord)) throw new Error('唤醒词需为 1–16 个文字、数字、下划线或短横线');
}
/** Port of ReplyRulePreview::evaluate; returns the Rust enum verbatim. */
export function evaluateRule(r: ReplyRuleRequest): ReplyRuleResult {
  validateOptions(r.options);
  if (!/^[1-9][0-9]{4,19}$/.test(r.recipient)) throw new Error('试算对象须为单个有效 QQ 号或群号');
  const allowed = r.group ? parseIds(r.groups).includes(r.recipient) : r.recipient === r.owner.trim() || parseIds(r.friends).includes(r.recipient);
  if (!allowed) return 'NOT_ALLOWED';
  const prefixes = r.options.groupMentionOnly ? ['/'] : [r.options.wakeWord, '/'];
  return (!r.group && !r.options.friendNeedsWake) || r.mentionsBot || prefixes.some(p => r.message.trimStart().startsWith(p)) ? 'ALLOWED' : 'NOT_AWAKENED';
}
/** Android's public AstrBot schema; preserve unrelated providers, platform and settings. */
export function buildConfig(original: JsonObject, input: ModelConfigRequest, preferencesOnly = false): JsonObject {
  const doc = structuredClone(original);
  const owner = input.owner.trim(), previous = readModel(original).owner;
  if (previous && !owner) throw new Error('不能通过清空主人 QQ 解除原绑定');
  if (owner && !/^[1-9][0-9]{4,19}$/u.test(owner)) throw new Error('主人 QQ 格式不正确');
  const upsert = (key: string, id: string, patch: JsonObject) => {
    const entries = array(doc[key]).map(object);
    doc[key] = [...entries.filter(x => x.id !== id), { ...patch, id }];
  };
  doc.config_version ??= 5;
  if (!preferencesOnly) {
    const oldSource = array(doc.provider_sources).map(object).find(x => x.id === 'bigfish-source') ?? {};
    upsert('provider_sources', 'bigfish-source', { timeout: 90, proxy: '', ...oldSource, provider: 'openai', type: 'openai_chat_completion', provider_type: 'chat_completion', enable: true, key: [input.key], api_base: input.endpoint.trim().replace(/\/$/u, '').replace(/\/chat\/completions$/u, ''), custom_headers: Object.fromEntries(input.customHeaders) });
    if (owner) doc.admins_id = [owner,...array(original.admins_id).filter(id => ![owner,previous].includes(String(id)))];
  }
  const o = input.options, limits = o.mode === 'LIGHT' ? [8, 768, 4, 6] : o.mode === 'LONG' ? [24, 3072, 12, 20] : [16, 1536, 8, 12];
  const oldModel = array(doc.provider).map(object).find(x => x.id === 'bigfish-chat') ?? {};
  // Provider fields override source fields in AstrBot; clear old model-library overrides.
  const modelBase = { ...oldModel };
  if (!preferencesOnly) for (const key of ['api_base', 'key', 'custom_headers']) delete modelBase[key];
  const body = { ...object(oldModel.custom_extra_body) };
  const modern = /^(o[1-9]|gpt-(?:[5-9]|[1-9][0-9]))(?:[.-]|$)/iu.test(input.model.split('/').at(-1) ?? '');
  delete body[modern ? 'max_tokens' : 'max_completion_tokens']; body[modern ? 'max_completion_tokens' : 'max_tokens'] = limits[1];
  if (new URL(input.endpoint).hostname.startsWith('dashscope')) body.enable_thinking = false;
  else if (body.enable_thinking === false) delete body.enable_thinking;
  const modelPatch = { ...modelBase, provider_source_id: 'bigfish-source', type: 'openai_chat_completion', provider_type: 'chat_completion', enable: preferencesOnly ? oldModel.enable ?? true : true, model: preferencesOnly ? oldModel.model ?? input.model : input.model, custom_extra_body: body, modalities: o.vision ? ['text', 'image'] : ['text'] };
  upsert('provider', 'bigfish-chat', modelPatch);
  const bridge = array(doc.platform).map(object).find(p => p.type === 'aiocqhttp' && (p.id === 'qq' || p.id === 'napcat'));
  if (owner && !bridge) {
    if (array(doc.platform).map(object).some(p => p.id === 'qq')) throw new Error('平台 ID qq 已被其他类型占用，请先在 WebUI 调整平台 ID');
    const random = crypto.getRandomValues(new Uint8Array(32)); upsert('platform', 'qq', { type: 'aiocqhttp', enable: true, ws_reverse_host: '127.0.0.1', ws_reverse_port: 6199, ws_reverse_token: Array.from(random, x => x.toString(16).padStart(2, '0')).join('') });
  }
  doc.wake_prefix = o.groupMentionOnly ? ['/'] : [o.wakeWord, '/'];
  const friends = [...new Set([...parseIds(input.friends).filter(id=>id!==previous || owner===previous),owner])].filter(Boolean);
  const manual = array(object(doc.platform_settings).id_whitelist).filter(value=>!(/^[1-9][0-9]{4,19}$/u.test(String(value)) || String(value).startsWith(String(bridge?.id??'qq')+':FriendMessage:')));
  if (owner) doc.platform_settings = { ...object(doc.platform_settings), enable_id_white_list: true, id_whitelist: [...friends.map(id => `${bridge?.id ?? 'qq'}:FriendMessage:${id}`), ...parseIds(input.groups), ...manual], wl_ignore_admin_on_friend: true, wl_ignore_admin_on_group: false, ignore_bot_self_message: true, friend_message_needs_wake_prefix: o.friendNeedsWake, ignore_at_all: true, reply_with_quote: o.replyWithQuote, reply_with_mention: o.replyWithMention, rate_limit: { time: 60, count: limits[3], strategy: 'discard' } };
  doc.provider_settings = { ...object(doc.provider_settings), enable: true, identifier: o.groupMemberIdentity, group_name_display: o.groupMemberIdentity, max_quoted_fallback_images: o.vision ? 2 : 0, image_compress_options: { max_size: 1024 } };
  const runner = object(doc.agent_runner), config = object(runner.config);
  doc.agent_runner = { ...runner, runner_type: 'local', config: { ...config, model: { ...object(config.model), provider_id: 'bigfish-chat', request_max_retries: 1, fallback_provider_ids: [] }, compression: { ...object(config.compression), max_turns: limits[0], overflow_strategy: 'truncate_by_turns', trim_turns: 2 }, misc: { ...object(config.misc), max_steps: limits[2] } } };
  return doc;
}
