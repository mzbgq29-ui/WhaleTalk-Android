/** Small bounded ZIP reader/writer for browser demo exports; production archives stay in Rust. */
const encode = (text: string) => new TextEncoder().encode(text);
const crcTable = Uint32Array.from({ length: 256 }, (_, n) => { for (let i = 0; i < 8; i++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n >>> 0; });
function crc32(bytes: Uint8Array) { let n = 0xffffffff; for (const b of bytes) n = crcTable[(n ^ b) & 255] ^ (n >>> 8); return (n ^ 0xffffffff) >>> 0; }
export async function sha256(bytes: Uint8Array) { const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)); return Array.from(hash, b => b.toString(16).padStart(2, '0')).join(''); }
export function zipFiles(files: Record<string, string>): Blob {
  const local: Uint8Array[] = [], central: Uint8Array[] = []; let offset = 0;
  for (const [path, text] of Object.entries(files)) {
    const name = encode(path), data = encode(text), crc = crc32(data), header = new Uint8Array(30 + name.length), v = new DataView(header.buffer);
    v.setUint32(0, 0x04034b50, true); v.setUint16(4, 20, true); v.setUint16(6, 0x800, true); v.setUint32(14, crc, true); v.setUint32(18, data.length, true); v.setUint32(22, data.length, true); v.setUint16(26, name.length, true); header.set(name, 30);
    const c = new Uint8Array(46 + name.length), cv = new DataView(c.buffer);
    cv.setUint32(0, 0x02014b50, true); cv.setUint16(4, 20, true); cv.setUint16(6, 20, true); cv.setUint16(8, 0x800, true); cv.setUint32(16, crc, true); cv.setUint32(20, data.length, true); cv.setUint32(24, data.length, true); cv.setUint16(28, name.length, true); cv.setUint32(42, offset, true); c.set(name, 46);
    local.push(header, data); central.push(c); offset += header.length + data.length;
  }
  const size = central.reduce((sum, c) => sum + c.length, 0), end = new Uint8Array(22), ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true); ev.setUint16(8, central.length, true); ev.setUint16(10, central.length, true); ev.setUint32(12, size, true); ev.setUint32(16, offset, true);
  return new Blob([...local, ...central, end], { type: 'application/zip' });
}
export async function unzipDemo(file: File): Promise<Map<string, Uint8Array>> {
  if (file.size > 32 * 1024 * 1024) throw new Error('浏览器演示支持最大 32 MiB 的 ZIP 备份');
  const bytes = new Uint8Array(await file.arrayBuffer()), view = new DataView(bytes.buffer), entries = new Map<string, Uint8Array>();
  let end = bytes.length - 22; while (end >= Math.max(0, bytes.length - 65557) && view.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0 || end < bytes.length - 65557) throw new Error('不是完整的 ZIP 备份');
  const count = view.getUint16(end + 10, true); if (count > 1000) throw new Error('演示备份最多包含 1000 个文件');
  let at = view.getUint32(end + 16, true), expanded = 0;
  for (let i = 0; i < count; i++) {
    if (at + 46 > bytes.length || view.getUint32(at, true) !== 0x02014b50) throw new Error('ZIP 索引损坏');
    const flags = view.getUint16(at + 8, true), method = view.getUint16(at + 10, true), crc = view.getUint32(at + 16, true), compressed = view.getUint32(at + 20, true), size = view.getUint32(at + 24, true), n = view.getUint16(at + 28, true), extra = view.getUint16(at + 30, true), comment = view.getUint16(at + 32, true), local = view.getUint32(at + 42, true);
    const name = new TextDecoder('utf-8', { fatal: true }).decode(bytes.slice(at + 46, at + 46 + n));
    if (!name || name.includes('\\') || name.startsWith('/') || name.includes('\0') || /^[A-Za-z]:/u.test(name) || name.split('/').includes('..') || entries.has(name)) throw new Error('备份包含不安全或重复的路径');
    expanded += size; if (expanded > 64 * 1024 * 1024 || flags & 1) throw new Error('备份加密或解压后超过演示限制');
    if (local + 30 > bytes.length || view.getUint32(local, true) !== 0x04034b50) throw new Error('ZIP 文件头损坏');
    const start = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true);
    if (start + compressed > bytes.length) throw new Error('备份数据不完整');
    let data = bytes.slice(start, start + compressed);
    if (method === 8) {
      const reader = new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader(), chunks: Uint8Array[] = []; let read = 0;
      try { while (true) { const item = await reader.read(); if (item.done) break; read += item.value.length; if (read > size || read > 64 * 1024 * 1024) throw new Error('ZIP 解压长度超出索引'); chunks.push(item.value); } } finally { await reader.cancel(); }
      data = new Uint8Array(read); let p = 0; for (const chunk of chunks) { data.set(chunk, p); p += chunk.length; }
    } else if (method !== 0) throw new Error('演示仅支持 Store / Deflate ZIP');
    if (data.length !== size || crc32(data) !== crc) throw new Error('备份文件 CRC 校验失败');
    entries.set(name, data); at += 46 + n + extra + comment;
  }
  return entries;
}
