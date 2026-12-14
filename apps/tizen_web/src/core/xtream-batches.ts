/** Divide o array JSON preservando strings, escapes e objetos aninhados. */
import { tick } from './blobs';

export async function xtreamJsonBatches(text: string, emit: (items: string, last: boolean) => Promise<void>, yieldUi: () => Promise<void> = tick): Promise<void> {
  let i = 0;
  const space = (c: string) => c === ' ' || c === '\n' || c === '\r' || c === '\t';
  while (i < text.length && space(text[i])) i++;
  if (text[i++] !== '[') throw new Error('array Xtream inválido');
  let parts: string[] = [], bytes = 0, expectValue = false;
  let sliceStart = performance.now();
  const checkpoint = async () => { if (performance.now() - sliceStart >= 8) { await yieldUi(); sliceStart = performance.now(); } };
  const flush = async (last: boolean) => { const batch = '[' + parts.join(',') + ']'; parts = []; bytes = 0; await emit(batch, last); await yieldUi(); sliceStart = performance.now(); };
  for (;;) {
    while (i < text.length && space(text[i])) { i++; if ((i & 4095) === 0) await checkpoint(); }
    if (text[i] === ']') {
      if (expectValue) throw new Error('array Xtream inválido');
      i++;
      while (i < text.length && space(text[i])) { i++; if ((i & 4095) === 0) await checkpoint(); }
      if (i !== text.length) throw new Error('array Xtream inválido');
      await flush(true); return;
    }
    if (i >= text.length) throw new Error('array Xtream truncado');
    const start = i;
    let depth = 0, quoted = false, escaped = false;
    for (; i < text.length; i++) {
      const c = text[i];
      if (quoted) { if (escaped) escaped = false; else if (c === '\\') escaped = true; else if (c === '"') quoted = false; }
      else if (c === '"') quoted = true;
      else if (c === '{' || c === '[') depth++;
      else if (c === '}' || (c === ']' && depth > 0)) { depth--; if (depth < 0) throw new Error('array Xtream inválido'); }
      else if ((c === ',' || c === ']') && depth === 0) break;
      if ((i & 4095) === 0) await checkpoint();
    }
    if (i >= text.length || quoted || depth !== 0) throw new Error('array Xtream truncado');
    const item = text.slice(start, i).trim();
    if (!item) throw new Error('array Xtream inválido');
    parts.push(item); bytes += item.length;
    const comma = text[i] === ','; if (comma) i++;
    expectValue = comma;
    if (parts.length >= 100 || bytes >= 65536) await flush(false);
    if (!comma && text[i] !== ']') throw new Error('array Xtream inválido');
  }
}
