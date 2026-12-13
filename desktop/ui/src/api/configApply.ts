import { api } from './bridge';
import { array, object, readModel } from './config';
import type { Json, JsonObject } from './types';

type ConfigHost = Pick<typeof api, 'config_read' | 'config_write' | 'runtime_snapshot' | 'studio_bot_request' | 'config_preview_onebot' | 'runtime_restart' | 'config_transaction'>;
export interface ApplyOptions { deferred: boolean; pending: boolean; reloadModel?: boolean; preview?: JsonObject; onPending?: (pending:boolean)=>void }
export interface ApplyResult { pending: boolean; bridgeRestarted: boolean }
const profilePath = '/api/v1/config-profiles/default';
const entries = (config: JsonObject, key: string) => array(config[key]).map(object);
const changed = (before: Json | undefined, after: Json | undefined) => JSON.stringify(before) !== JSON.stringify(after);
const failedPlatforms = new Set<string>();
function projection(doc: JsonObject, model: boolean) {
  const {owner, endpoint, key, customHeaders, model: name, friends, groups, options} = readModel(doc);
  const {vision, ...rules} = options;
  return model ? [owner, endpoint, key, customHeaders.sort(([a],[b])=>a.localeCompare(b)), name, vision, object(object(object(doc.agent_runner).config).model).provider_id]
    : [owner, friends, groups, rules];
}
function checkedPatch(base:JsonObject, options:ApplyOptions, patch:(value:JsonObject)=>JsonObject) {
  if (options.preview && JSON.stringify(projection(options.preview,!!options.reloadModel))!==JSON.stringify(projection(base,!!options.reloadModel))) {
    throw new Error('配置在预览后发生变化，请重新预览');
  }
  return patch(structuredClone(base));
}

/** Upsert-only page patches; AstrBot owns persistence on the hot path. No array deletions. */
export async function applyConfigUpdate(
  patch: (baseline: JsonObject) => JsonObject,
  options: ApplyOptions,
  host: ConfigHost = api,
): Promise<ApplyResult> {
  const runtime = options.deferred ? null : await host.runtime_snapshot();
  if (options.deferred || !runtime?.astrbot.running) {
    const disk = await host.config_read();
    const document = { revision: disk.revision, value: checkedPatch(disk.value, options, patch) };
    await host.config_preview_onebot(document);
    await host.config_write(document);
    options.onPending?.(true);
    return { pending: true, bridgeRestarted: false };
  }
  // AstrBot mutations persist the whole live config and would erase deferred disk edits.
  if (options.pending) throw new Error('有配置等待下次启动应用，请先重启服务应用这些改动，或选择下次启动生效');
  const detail = object(await host.studio_bot_request('GET', profilePath));
  if (!detail.config || Array.isArray(detail.config) || typeof detail.config !== 'object') throw new Error('未读取到默认配置，未应用改动');
  const baseline = object(detail.config), next = checkedPatch(baseline, options, patch);
  // Validate the OneBot plan before any provider/platform mutation.
  const onebot = await host.config_preview_onebot({ value: next });
  await host.config_transaction('begin', baseline, next);
  options.onPending?.(true);
  let stage = '同步模型来源';
  try {
    for (const source of entries(next, 'provider_sources')) {
      if ((options.reloadModel && source.id === 'bigfish-source') || changed(entries(baseline, 'provider_sources').find(x => x.id === source.id), source)) {
        await host.studio_bot_request('PUT', '/api/v1/provider-sources/by-id', { source_id: source.id, config: source });
      }
    }
    stage = '加载对话模型';
    for (const provider of entries(next, 'provider')) {
      const previous = entries(baseline, 'provider').find(x => x.id === provider.id);
      if ((options.reloadModel && provider.id === 'bigfish-chat') || changed(previous, provider)) {
        await host.studio_bot_request('POST', `/api/config/provider/${previous ? 'update' : 'new'}`, previous ? { id: provider.id, config: provider } : provider);
      }
    }
    stage = '同步 QQ 平台';
    for (const platform of entries(next, 'platform')) {
      const previous = entries(baseline, 'platform').find(x => x.id === platform.id);
      const id = String(platform.id);
      if (changed(previous, platform) || failedPlatforms.has(id)) {
        failedPlatforms.add(id); // Loading can fail after AstrBot has already persisted.
        await host.studio_bot_request(previous ? 'PUT' : 'POST', previous ? '/api/v1/bots/by-id' : '/api/v1/bots', previous ? { bot_id: platform.id, config: platform } : { config: platform });
        failedPlatforms.delete(id);
      }
    }
    stage = '应用默认配置';
    // Rebase again after the service calls. Preserve persona and third-party changes made in between.
    const detailNow = object(await host.studio_bot_request('GET', profilePath));
    if (!detailNow.config || Array.isArray(detailNow.config) || typeof detailNow.config !== 'object') throw new Error('未读取到默认配置');
    const latest = object(detailNow.config);
    const expected = {...baseline,provider_sources:next.provider_sources,provider:next.provider,platform:next.platform};
    const rebased = checkedPatch(latest, {...options,preview:expected}, patch);
    await host.studio_bot_request('PUT', profilePath, rebased);
  } catch (error) {
    // APIs can persist before raising: never write an optimistic full-config fallback.
    throw new Error(`${stage}失败，部分改动可能已保存；请重试立即应用：${error instanceof Error ? error.message : String(error)}`);
  }
  const bridgeRestarted = runtime.snowluma.running && onebot.files.some(file => file.created || file.changes.length > 0);
  if (bridgeRestarted) {
    try { await host.runtime_restart('SNOWLUMA'); }
    catch (error) { throw new Error(`配置已应用，但 QQ 桥接同步未完成，请重启 SnowLuma / QQ：${error instanceof Error ? error.message : String(error)}`); }
  }
  await host.config_transaction('confirm');
  options.onPending?.(false);
  return { pending: false, bridgeRestarted };
}
