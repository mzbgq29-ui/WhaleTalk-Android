import { open, save } from '@tauri-apps/plugin-dialog';
import { isTauri } from './bridge';
import type { CharacterData, TavernItem } from './types';

export function download(name: string, data: string | Blob, type = 'application/json') {
  const url = URL.createObjectURL(typeof data === 'string' ? new Blob([data], { type }) : data);
  const a = document.createElement('a'); a.href = url; a.download = name; a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
export async function choosePath(extensions: string[], directory = false): Promise<string | null> {
  if (!isTauri) return null;
  const result = await open({ multiple: false, directory, filters: directory ? undefined : [{ name: '鲸语文件', extensions }] });
  return typeof result === 'string' ? result : null;
}
export async function savePath(name: string, extensions: string[]): Promise<string | null> {
  return isTauri ? save({ defaultPath: name, filters: [{ name: '鲸语文件', extensions }] }) : null;
}
export async function readCharacter(file: File): Promise<TavernItem> {
  if (file.size > 16 * 1024 * 1024) throw new Error('角色卡不能超过 16 MiB');
  const bytes = new Uint8Array(await file.arrayBuffer());
  let text: string;
  if (bytes[0] === 137 && bytes[1] === 80 && bytes[2] === 78 && bytes[3] === 71) {
    const view = new DataView(bytes.buffer); let offset = 8; let encoded: string | undefined;
    while (offset + 12 <= bytes.length) {
      const length = view.getUint32(offset), type = new TextDecoder().decode(bytes.slice(offset + 4, offset + 8));
      if (offset + length + 12 > bytes.length) throw new Error('PNG 数据不完整');
      if (type === 'tEXt') {
        const chunk = bytes.slice(offset + 8, offset + 8 + length), zero = chunk.indexOf(0);
        const key = new TextDecoder().decode(chunk.slice(0, zero));
        if (zero > 0 && ['chara', 'ccv3'].includes(key)) { encoded = new TextDecoder().decode(chunk.slice(zero + 1)); if (key === 'ccv3') break; }
      }
      offset += length + 12;
    }
    if (!encoded) throw new Error('这张 PNG 没有 chara / ccv3 角色卡数据');
    text = new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(atob(encoded), c => c.charCodeAt(0)));
  } else text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  const raw: unknown = JSON.parse(text);
  if (!raw || typeof raw !== 'object') throw new Error('角色卡须为 JSON 对象');
  const root = raw as Record<string, unknown>, data = (root.data ?? root) as Record<string, unknown>;
  if (typeof data.name !== 'string' || !data.name.trim() || data.name.length > 120) throw new Error('角色卡缺少有效名称');
  const normalized: CharacterData = {
    name: data.name, description: typeof data.description === 'string' ? data.description : '', personality: typeof data.personality === 'string' ? data.personality : '', scenario: typeof data.scenario === 'string' ? data.scenario : '', first_mes: typeof data.first_mes === 'string' ? data.first_mes : '',
    system_prompt: typeof data.system_prompt === 'string' ? data.system_prompt : '', mes_example: typeof data.mes_example === 'string' ? data.mes_example : '',
    alternate_greetings: Array.isArray(data.alternate_greetings) ? data.alternate_greetings.filter((s): s is string => typeof s === 'string') : [],
    character_book: data.character_book && typeof data.character_book === 'object' ? { entries: Array.isArray((data.character_book as Record<string, unknown>).entries) ? ((data.character_book as { entries: Record<string, unknown>[] }).entries).map(e => ({ keys: Array.isArray(e.keys) ? e.keys.filter((k): k is string => typeof k === 'string') : [], content: typeof e.content === 'string' ? e.content : '', enabled: e.enabled !== false })) : [] } : undefined,
  };
  return { id: `import-${crypto.randomUUID()}`, name: normalized.name, description: normalized.description.slice(0, 160), source: file.name, license: '用户导入', tags: ['导入'], card: { spec: 'chara_card_v2', spec_version: '2.0', data: normalized } };
}
let library: Promise<TavernItem[]> | undefined;
export function loadLibrary(): Promise<TavernItem[]> {
  library ??= fetch('/tavern-library.json').then(async r => { if (!r.ok) throw new Error('角色仓库载入失败'); const json = await r.json() as { items: TavernItem[] }; return json.items; }).catch(error => { library = undefined; throw error; });
  return library;
}
