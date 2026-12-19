/**
 * Parcial do download do guia, guardado em disco para a retomada por `Range`/`If-Range`.
 *
 * Guardamos os bytes BRUTOS como chegaram (gzip continua gzip) em segmentos de 256 KB e, ao retomar, o descompressor
 * e o parser do núcleo são reabastecidos do começo a partir do disco, um segmento por vez (a memória nunca guarda o
 * guia duas vezes; o custo é só reprocessar, sem rede). O estado interno de um descompressor gzip não é serializável,
 * então reabastecê-lo é o caminho correto e barato (o parse de 55 MB leva ~0,15 s).
 */

/** Subconjunto de `BlobStore` usado aqui (bytes crus, sem recompressão). */
export interface PartialStore {
  put(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void>;
  get(key: string): Promise<Uint8Array | null>;
  delete(key: string): Promise<void>;
  listKeys?(prefix: string): Promise<string[]>;
}

/** Tamanho de cada segmento gravado. */
export const PARTIAL_SEGMENT_BYTES = 256 * 1024;
/** Acima disto o parcial deixa de ser guardado (quota da TV) e a retomada some. */
export const PARTIAL_MAX_BYTES = 96 * 1024 * 1024;
/** Idade máxima de um parcial: depois disso o guia provavelmente já mudou no provedor. */
export const PARTIAL_MAX_AGE_MS = 8 * 3600 * 1000;

export interface PartialMeta {
  url: string;
  /** ETag ou Last-Modified da primeira resposta (vai em `If-Range`). */
  validator: string;
  /** Bytes brutos já guardados em segmentos. */
  bytes: number;
  segments: number;
  savedAt: number;
}

const enc = new TextEncoder(); const dec = new TextDecoder();
export const partialPrefix = (id: string): string => `epg-partial:${id}:`;
const metaKey = (id: string): string => `${partialPrefix(id)}meta`;
const segmentKey = (id: string, index: number): string => `${partialPrefix(id)}seg:${index}`;

export async function clearPartial(store: PartialStore, id: string, known?: PartialMeta | null): Promise<void> {
  const keys = new Set<string>([metaKey(id)]);
  if (store.listKeys) for (const key of await store.listKeys(partialPrefix(id))) keys.add(key);
  else if (known) for (let index = 0; index < known.segments; index++) keys.add(segmentKey(id, index));
  for (const key of Array.from(keys)) { try { await store.delete(key); } catch { /* limpeza posterior */ } }
}

async function readMeta(store: PartialStore, id: string): Promise<PartialMeta | null> {
  try {
    const bytes = await store.get(metaKey(id));
    return bytes ? JSON.parse(dec.decode(bytes)) as PartialMeta : null;
  } catch { return null; }
}

/** Parcial válido para esta URL e idade, ou `null` (e o que sobrou em disco é apagado). */
export async function loadPartial(store: PartialStore, id: string, url: string, now: number): Promise<PartialMeta | null> {
  const meta = await readMeta(store, id);
  const valid = !!meta && meta.url === url && !!meta.validator && Number.isSafeInteger(meta.bytes) && meta.bytes > 0
    && Number.isSafeInteger(meta.segments) && meta.segments > 0 && meta.bytes <= PARTIAL_MAX_BYTES
    && meta.savedAt <= now + 60_000 && now - meta.savedAt <= PARTIAL_MAX_AGE_MS;
  if (!valid) { await clearPartial(store, id, meta); return null; }
  return meta;
}

/** Grava o segmento e só depois o manifesto: o manifesto nunca aponta para segmento ausente. */
export async function savePartialSegment(store: PartialStore, id: string, meta: PartialMeta, segment: Uint8Array): Promise<void> {
  await store.put(segmentKey(id, meta.segments), segment);
  meta.segments++; meta.bytes += segment.length; meta.savedAt = Date.now();
  await store.put(metaKey(id), enc.encode(JSON.stringify(meta)));
}

export function readPartialSegment(store: PartialStore, id: string, index: number): Promise<Uint8Array | null> {
  return store.get(segmentKey(id, index));
}

/** Apaga parciais vencidos ou de fontes que não existem mais. */
export async function sweepPartials(store: PartialStore, liveIds: string[], now: number): Promise<void> {
  if (!store.listKeys) return;
  const ids = new Set<string>();
  for (const key of await store.listKeys('epg-partial:')) { const found = /^epg-partial:(.+?):(?:meta|seg:\d+)$/.exec(key); if (found) ids.add(found[1]); }
  for (const id of Array.from(ids)) {
    if (liveIds.indexOf(id) < 0) { await clearPartial(store, id); continue; }
    const meta = await readMeta(store, id);
    if (!meta || now - meta.savedAt > PARTIAL_MAX_AGE_MS) await clearPartial(store, id, meta);
  }
}
