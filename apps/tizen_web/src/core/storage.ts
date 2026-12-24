// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Persistência: `localStorage` versionado (config, fontes, favoritos) e IndexedDB (bytes de
 * playlist/EPG para uso offline). Tudo atrás de interfaces para permitir testes sem navegador.
 */

export const SCHEMA_VERSION = 1;
const PREFIX = 'tarsio:';

export interface KV {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** Armazenamento em memória (testes e fallback quando `localStorage` não existe). */
export class MemoryKV implements KV {
  private m = new Map<string, string>();
  getItem(key: string): string | null {
    return this.m.has(key) ? (this.m.get(key) as string) : null;
  }
  setItem(key: string, value: string): void {
    this.m.set(key, value);
  }
  removeItem(key: string): void {
    this.m.delete(key);
  }
}

interface Envelope<T> {
  v: number;
  data: T;
}

/** Migrações por versão de origem; cada uma devolve os dados na versão seguinte. */
export type Migration = (data: unknown) => unknown;

/** Grava os dados do usuário; `false` se não couberam nem sem o que só serve para religar ids. */
export function saveUserData(store: Store, raw: { user_json(): string; drop_rebinding_aids?(): void }): boolean {
  const save = () => store.save('user', JSON.parse(raw.user_json()) as Record<string, unknown>);
  if (save()) return true;
  raw.drop_rebinding_aids?.();
  return save();
}

export class Store {
  private revisions = new Map<string, number>();

  constructor(
    private readonly kv: KV,
    private readonly migrations: Record<number, Migration> = {},
  ) {}

  revision(key: string): number {
    return this.revisions.get(key) ?? 0;
  }

  /** Não sobrescreve nem perde o envelope original quando a leitura falha. */
  restoreUser(load: (json: string) => void, now: number): boolean {
    let raw: string | null;
    try { raw = this.kv.getItem(PREFIX + 'user'); } catch { return false; }
    if (raw === null) return true;
    try {
      const env = JSON.parse(raw) as Envelope<unknown>;
      if (!env || typeof env.v !== 'number' || env.v > SCHEMA_VERSION || !('data' in env)) throw new Error('invalid envelope');
      const invalid = {};
      const user = this.load<unknown>('user', invalid);
      if (user === invalid || user === null || user === '') throw new Error('invalid user');
      load(typeof user === 'string' ? user : JSON.stringify(user));
      return true;
    } catch {
      try {
        let key = PREFIX + 'user.corrupt.' + now;
        let suffix = 0;
        while (this.kv.getItem(key) !== null) key = PREFIX + 'user.corrupt.' + now + '.' + (++suffix);
        this.kv.setItem(key, raw);
      } catch { /* o original permanece intacto */ }
      return false;
    }
  }

  load<T>(key: string, fallback: T): T {
    let raw: string | null = null;
    try {
      raw = this.kv.getItem(PREFIX + key);
    } catch {
      return fallback;
    }
    if (raw == null) return fallback;
    try {
      const env = JSON.parse(raw) as Envelope<unknown>;
      if (typeof env !== 'object' || env === null || typeof env.v !== 'number') return fallback;
      // dados de uma versão futura não são interpretados nem sobrescritos
      if (env.v > SCHEMA_VERSION) return fallback;
      let data = env.data;
      for (let v = env.v; v < SCHEMA_VERSION; v++) {
        const m = this.migrations[v];
        if (m) data = m(data);
      }
      return data as T;
    } catch {
      return fallback;
    }
  }

  save<T>(key: string, data: T): boolean {
    try {
      const env: Envelope<T> = { v: SCHEMA_VERSION, data };
      this.kv.setItem(PREFIX + key, JSON.stringify(env));
      this.revisions.set(key, (this.revisions.get(key) ?? 0) + 1);
      return true;
    } catch {
      return false;
    }
  }

  /** Importa a preferência antiga sem envelope uma única vez. */
  migrateLegacyAspect(): void {
    try {
      const existing = this.kv.getItem(PREFIX + 'prefs');
      if (existing !== null) {
        const envelope = JSON.parse(existing) as Envelope<unknown>;
        if (!envelope || typeof envelope.v !== 'number' || envelope.v > SCHEMA_VERSION) return;
      }
      const prefs = this.load<Partial<Prefs>>('prefs', {});
      const old = this.kv.getItem(PREFIX + 'aspect');
      if (old && ['auto', '16:9', '4:3', '21:9', 'zoom', 'fill'].includes(old) && !prefs.aspect) {
        if (!this.save('prefs', { ...prefs, aspect: old })) return;
      }
      if (old !== null) this.kv.removeItem(PREFIX + 'aspect');
    } catch { /* armazenamento indisponível */ }
  }

  remove(key: string): void {
    try {
      this.kv.removeItem(PREFIX + key);
      this.revisions.set(key, (this.revisions.get(key) ?? 0) + 1);
    } catch {
      /* ignora */
    }
  }
}

export type PlayerClockMode = 'always' | 'live' | 'never';

/** Define se o relógio do player (`player-clock`) fica visível para o tipo de mídia atual. */
export function shouldShowPlayerClock(mode: PlayerClockMode | undefined, live: boolean): boolean {
  if (mode === 'live') return live;
  return mode === 'always';
}

/** Preferências da casca que não pertencem ao núcleo. */
export interface Prefs {
  videoPosition?: import('../player/avplay').AvplayPositionMode;
  askProfileOnOpen?: boolean;
  aspect?: import('../player/adapter').AspectMode;
  xtreamFormats?: Record<string, 'ts' | 'hls'>;
  xtreamChannelFormats?: Record<string, 'ts' | 'hls'>;
  seekStepSeconds?: number;
  manualSkipSeconds?: number;
  playerClock?: PlayerClockMode;
  /** A pessoa escolheu o relógio nos Ajustes (sem a marca, um `always` gravado é o padrão antigo). */
  playerClockChosen?: boolean;
  /** Buscar os avisos do projeto (padrão: sim). */
  announcements?: boolean;
  /** Filtro de imagem lembrado por perfil. */
  videoFilterByProfile?: Record<string, import('./video-filter').VideoFilter>;
  subtitleStyle?: import('./subtitles').SubtitleStyle;
  subtitleDelayMs?: number;
  subtitleDelayByTitle?: Record<string, number>;
  invertChannelKeys?: boolean;
  closeGuideOnSelect?: boolean;
  autoNextEpisode?: boolean;
  /** Quantas vezes a dica de comandos do player já apareceu. */
  playerHintViews?: number;
  /** @deprecated Legado: a preferência de áudio mora no núcleo. Só lido pela migração única e depois apagado; nunca mais gravado. */
  audioByProfile?: Record<string, import('./audio').AudioPrefs>;
  introBySeries?: Record<string, { startMs: number; endMs: number }>;
  creditsByTitle?: Record<string, number>;
  creditsBySeries?: Record<string, number>;
  keyOverrides?: Record<string, import('../input/keys').LogicalKey>;
  epgUrl: string;
  epgAutoUrl: string;
  epgRefreshHours: number;
  lastEpgAt: number;
  userAgent: string;
  lastLiveCategory: string;
  volume: number;
  /** DNS (sistema | google | cloudflare | custom) e valor do modo personalizado (IPv4 ou URL DoH). */
  dnsMode: 'system' | 'google' | 'cloudflare' | 'custom';
  dnsCustom: string;
  /** Servidor alternativo por fonte (id da fonte -> host[:porta] ou URL base). */
  altServers: Record<string, string>;
  /** Servidor e usuário da lista quando o alternativo foi gravado. */
  altOwners: Record<string, string>;
  /** Hosts dos streams de cada fonte M3U (para achar a fonte do item pelo host). */
  srcHosts: Record<string, string[]>;
  /** O Modo leve automático já foi avaliado neste aparelho. */
  lightChecked: boolean;
  /** Revisão da regra do Modo leve automático aplicada (4 = apenas memória de até 1 GB). */
  lightRule?: number;
  /** Dica "reabrir último canal" já recusada nesta sessão não é persistida; guarda só o ligar/desligar. */
  reopenLastLive: boolean;
  /** Smart Hub Preview no Tizen (desligado por padrão: exige certificado de parceiro Samsung e TV 2016–2021). */
  smartHubPreview?: boolean;
  /** Pasta local com os .gz do IMDb (somente DEV no PC; vazio = baixar). */
  imdbDir?: string;
  /** Tema visual da interface ('dark' padrão | 'light' | 'auto' via prefers-color-scheme). */
  theme: 'dark' | 'light' | 'auto';
  /** Modo de idioma ('auto' segue idioma do aparelho; valor explícito sobrepõe). */
  langMode: 'auto' | 'pt-BR' | 'en' | 'es';
}

export const DEFAULT_PREFS: Prefs = {
  videoPosition: 'auto',
  manualSkipSeconds: 85,
  epgUrl: '',
  epgAutoUrl: '',
  epgRefreshHours: 12,
  lastEpgAt: 0,
  userAgent: '',
  lastLiveCategory: '',
  volume: 100,
  dnsMode: 'system',
  dnsCustom: '',
  altServers: {},
  altOwners: {},
  srcHosts: {},
  lightChecked: false,
  reopenLastLive: true,
  smartHubPreview: false,
  theme: 'dark',
  langMode: 'auto',
};

/** `refresh_hours` = 1 significa "ao abrir o app" (igual a `REFRESH_ON_OPEN` do núcleo). */
export const REFRESH_ON_OPEN = 1;
/** Intervalo mínimo entre duas atualizações "ao abrir" (igual a `ON_OPEN_MIN_GAP_MS` do núcleo). */
export const ON_OPEN_MIN_GAP_MS = 10 * 60_000;

/** "Ao abrir" vale uma vez por abertura: atualizada depois de `openedAt`, a fonte fica sem agenda (0 = manual). */
export function effectiveRefreshHours(hours: number | null | undefined, fetchedSec: number | undefined, openedAtMs: number): number | null | undefined {
  return hours === REFRESH_ON_OPEN && (fetchedSec ?? 0) * 1000 >= openedAtMs ? 0 : hours;
}

/** App residente que volta depois de oculto por mais que o intervalo mínimo conta como nova abertura. */
export function isReopen(hiddenAtMs: number, nowMs: number): boolean {
  return hiddenAtMs > 0 && nowMs - hiddenAtMs >= ON_OPEN_MIN_GAP_MS;
}

/** Aplica a transição do antigo padrão uma única vez, antes de editar fontes. */
export function migrateSourceRefresh(store: Store): import('../types').SourceRecord[] {
  const saved = store.load<import('../types').SourceRecord[]>('sources', []);
  const migrated = store.load<boolean>('refresh_24h_migrated', false);
  const openMigrated = store.load<boolean>('refresh_open_migrated', false);
  const sources = saved.map(s => {
    const hours = s.refresh_hours == null || (!migrated && s.refresh_hours === 12) ? 24 : s.refresh_hours;
    // novo padrão: "ao abrir o app" (24 h era o padrão anterior, sem como distinguir de escolha explícita)
    return { ...s, refresh_hours: !openMigrated && hours === 24 ? REFRESH_ON_OPEN : hours };
  });
  if ((!migrated || !openMigrated) && store.save('sources', sources)) { store.save('refresh_24h_migrated', true); store.save('refresh_open_migrated', true); }
  return sources;
}
/**
 * O padrão era o relógio ligado e ele ia para o armazenamento junto com todos os outros. Uma única vez: `always` sem
 * marca de escolha é o padrão antigo e passa a valer o novo (desligado). Só a escolha nos Ajustes grava a opção.
 */
function migrateClockDefault(store: Store): void {
  if (store.load<boolean>('clock_default_migrated', false)) return;
  const prefs = store.load<Partial<Prefs> | null>('prefs', null);
  if (prefs && prefs.playerClock === 'always' && !prefs.playerClockChosen) {
    delete prefs.playerClock;
    if (!store.save('prefs', prefs)) return;
  }
  store.save('clock_default_migrated', true);
}

export function loadPrefs(store: Store): Prefs {
  store.migrateLegacyAspect();
  migrateClockDefault(store);
  return { ...DEFAULT_PREFS, ...store.load<Partial<Prefs>>('prefs', {}) };
}

/** Preferências do player incluídas na exportação/backup (sem segredos nem caminhos locais). */
export function exportPlayerPrefs(prefs: Prefs): Record<string, unknown> {
  return {
    aspect: prefs.aspect,
    videoPosition: prefs.videoPosition,
    playerClock: prefs.playerClock,
    playerClockChosen: prefs.playerClockChosen,
    seekStepSeconds: prefs.seekStepSeconds,
    manualSkipSeconds: prefs.manualSkipSeconds,
    subtitleStyle: prefs.subtitleStyle,
    subtitleDelayMs: prefs.subtitleDelayMs,
    invertChannelKeys: prefs.invertChannelKeys,
    closeGuideOnSelect: prefs.closeGuideOnSelect,
    autoNextEpisode: prefs.autoNextEpisode,
    reopenLastLive: prefs.reopenLastLive,
    xtreamFormats: prefs.xtreamFormats,
    xtreamChannelFormats: prefs.xtreamChannelFormats,
    theme: prefs.theme,
    langMode: prefs.langMode,
  };
}

function sanitizeFormatMap(raw: unknown, maxEntries: number): Record<string, 'ts' | 'hls'> | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const out: Record<string, 'ts' | 'hls'> = {};
  let count = 0;
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (count >= maxEntries) break;
    if (k && k.length <= 200 && (v === 'ts' || v === 'hls')) { out[k] = v; count++; }
  }
  return out;
}

/** Lê e valida preferências do player vindas de um arquivo de backup. */
export function importPlayerPrefs(raw: unknown): Partial<Prefs> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const src = raw as Record<string, unknown>;
  const out: Partial<Prefs> = {};
  if (typeof src.aspect === 'string' && ['auto', '16:9', '4:3', '21:9', 'zoom', 'fill'].includes(src.aspect)) out.aspect = src.aspect as Prefs['aspect'];
  if (typeof src.videoPosition === 'string' && ['auto', 'normal', 'compat'].includes(src.videoPosition)) out.videoPosition = src.videoPosition as Prefs['videoPosition'];
  // `always` sem a marca vem de uma versão que gravava o padrão antigo: não é escolha de ninguém
  if (typeof src.playerClock === 'string' && ['always', 'live', 'never'].includes(src.playerClock)
    && (src.playerClock !== 'always' || src.playerClockChosen === true)) {
    out.playerClock = src.playerClock as PlayerClockMode;
    if (src.playerClockChosen === true) out.playerClockChosen = true;
  }
  if (typeof src.seekStepSeconds === 'number' && [10, 30, 60, 300, 600].includes(src.seekStepSeconds)) out.seekStepSeconds = src.seekStepSeconds;
  if (typeof src.manualSkipSeconds === 'number' && Number.isFinite(src.manualSkipSeconds) && src.manualSkipSeconds >= 0 && src.manualSkipSeconds <= 600) out.manualSkipSeconds = Math.round(src.manualSkipSeconds);
  if (src.subtitleStyle && typeof src.subtitleStyle === 'object' && !Array.isArray(src.subtitleStyle)) {
    const st = src.subtitleStyle as Record<string, unknown>;
    const size = typeof st.size === 'string' && ['s', 'm', 'l', 'xl'].includes(st.size) ? st.size : 'm';
    const color = typeof st.color === 'string' && ['white', 'yellow', 'cyan'].includes(st.color) ? st.color : 'white';
    const background = typeof st.background === 'string' && ['none', 'shadow', 'box'].includes(st.background) ? st.background : 'shadow';
    out.subtitleStyle = { size, color, background, high: st.high === true } as Prefs['subtitleStyle'];
  }
  if (typeof src.subtitleDelayMs === 'number' && Number.isFinite(src.subtitleDelayMs)) {
    out.subtitleDelayMs = Math.max(-5000, Math.min(5000, Math.round(src.subtitleDelayMs / 100) * 100));
  }
  if (typeof src.invertChannelKeys === 'boolean') out.invertChannelKeys = src.invertChannelKeys;
  if (typeof src.closeGuideOnSelect === 'boolean') out.closeGuideOnSelect = src.closeGuideOnSelect;
  if (typeof src.autoNextEpisode === 'boolean') out.autoNextEpisode = src.autoNextEpisode;
  if (typeof src.reopenLastLive === 'boolean') out.reopenLastLive = src.reopenLastLive;
  const xtreamFormats = sanitizeFormatMap(src.xtreamFormats, 64);
  if (xtreamFormats) out.xtreamFormats = xtreamFormats;
  const xtreamChannelFormats = sanitizeFormatMap(src.xtreamChannelFormats, 500);
  if (xtreamChannelFormats) out.xtreamChannelFormats = xtreamChannelFormats;
  if (typeof src.theme === 'string' && ['dark', 'light', 'auto'].includes(src.theme)) out.theme = src.theme as Prefs['theme'];
  if (typeof src.langMode === 'string' && ['auto', 'pt-BR', 'en', 'es'].includes(src.langMode)) out.langMode = src.langMode as Prefs['langMode'];
  return out;
}

/** Senhas das fontes Xtream (sem cofre nativo no Tizen: ficam só no armazenamento do widget). */
export type Secrets = Record<string, string>;

export function randomSalt(): string {
  const a = new Uint8Array(8);
  if (typeof crypto !== 'undefined' && crypto.getRandomValues) crypto.getRandomValues(a);
  else for (let i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256);
  return Array.prototype.map.call(a, (b: number) => ('0' + b.toString(16)).slice(-2)).join('');
}

// ---------------------------------------------------------------- blobs (IndexedDB)

/** FileReader existe no Chromium 69, inclusive em Workers; Blob.arrayBuffer só existe a partir do 76. */
export function readBlobArrayBuffer(blob: Blob): Promise<ArrayBuffer> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => reader.result instanceof ArrayBuffer ? resolve(reader.result) : reject(new Error('leitura de Blob inválida'));
    reader.onerror = () => reject(reader.error ?? new Error('falha ao ler Blob'));
    reader.onabort = () => reject(new DOMException('Cancelado', 'AbortError'));
    reader.readAsArrayBuffer(blob);
  });
}

export interface BlobStore {
  put(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void>;
  get(key: string, onProgress?: (done: number, total: number) => void): Promise<Uint8Array | null>;
  delete(key: string): Promise<void>;
  listKeys?(prefix: string): Promise<string[]>;
}

export class MemoryBlobStore implements BlobStore {
  private m = new Map<string, Uint8Array>();
  async put(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    if (signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    this.m.set(key, bytes);
  }
  async get(key: string, onProgress?: (done: number, total: number) => void): Promise<Uint8Array | null> {
    const value = this.m.get(key) ?? null;
    if (value) onProgress?.(value.length, value.length);
    return value;
  }
  async delete(key: string): Promise<void> {
    this.m.delete(key);
  }
  async listKeys(prefix: string): Promise<string[]> {
    return Array.from(this.m.keys()).filter(k => k.startsWith(prefix));
  }
}

const DB_NAME = 'tarsio';
const STORE_NAME = 'blobs';

function storageTick(): Promise<void> {
  return new Promise(resolve => {
    if (typeof MessageChannel === 'undefined') { setTimeout(resolve, 0); return; }
    const channel = new MessageChannel();
    channel.port1.onmessage = () => { channel.port1.close(); channel.port2.close(); resolve(); };
    channel.port2.postMessage(0);
  });
}

export class IdbBlobStore implements BlobStore {
  private dbp: Promise<IDBDatabase> | null = null;
  private blobWrites = true;
  private reader: Worker | null = null;
  private readerDisabled = false;
  private readerId = 0;
  private readerPending = new Map<number, { resolve: (value: Blob | undefined) => void; reject: (reason: Error) => void; timer: ReturnType<typeof setTimeout> }>();

  // A migração de ArrayBuffer exige que o IndexedDB clone o valor inteiro.
  // Fazemos a leitura e conversão a Blob fora da interface; a API pública continua igual.
  private readerWorker(): Worker | null {
    if (this.readerDisabled || typeof Worker === 'undefined' || typeof URL.createObjectURL !== 'function') return null;
    if (this.reader) return this.reader;
    try {
      const source = `var dbp;
function db() {
  if (!dbp) dbp = new Promise(function(resolve, reject) {
    var r = indexedDB.open('tarsio', 1);
    r.onsuccess = function() { resolve(r.result); };
    r.onerror = function() { reject(r.error); };
    r.onupgradeneeded = function() { r.result.createObjectStore('blobs'); };
  });
  return dbp;
}
onmessage = function(e) {
  var id = e.data.id, key = e.data.key;
  db().then(function(database) {
    var tx = database.transaction('blobs', 'readonly'), req = tx.objectStore('blobs').get(key);
    tx.oncomplete = function() {
      var value = req.result;
      postMessage({id: id, value: value == null ? null : value instanceof Blob ? value : new Blob([value])});
    };
    tx.onerror = tx.onabort = function() { postMessage({id: id, error: 'IndexedDB'}); };
  }).catch(function() { postMessage({id: id, error: 'IndexedDB'}); });
};`;
      const url = URL.createObjectURL(new Blob([source], { type: 'text/javascript' }));
      try { this.reader = new Worker(url); } finally { URL.revokeObjectURL(url); }
      this.reader.onmessage = e => {
        const request = this.readerPending.get(e.data.id);
        if (!request) return;
        this.readerPending.delete(e.data.id);
        clearTimeout(request.timer);
        if (e.data.error) request.reject(new Error('IndexedDB worker'));
        else request.resolve(e.data.value ?? undefined);
      };
      this.reader.onerror = () => this.disableReader();
      return this.reader;
    } catch {
      this.readerDisabled = true;
      return null;
    }
  }

  private disableReader(): void {
    this.readerDisabled = true;
    this.reader?.terminate();
    this.reader = null;
    for (const request of this.readerPending.values()) {
      clearTimeout(request.timer);
      request.reject(new Error('IndexedDB worker indisponível'));
    }
    this.readerPending.clear();
  }

  private async readOffThread(key: string): Promise<Blob | undefined> {
    const worker = this.readerWorker();
    if (!worker) throw new Error('IndexedDB worker indisponível');
    await this.db();
    return new Promise((resolve, reject) => {
      const id = ++this.readerId;
      const timer = setTimeout(() => this.disableReader(), 15000);
      this.readerPending.set(id, { resolve, reject, timer });
      try { worker.postMessage({ id, key }); } catch { this.disableReader(); }
    });
  }

  private db(): Promise<IDBDatabase> {
    if (!this.dbp) {
      this.dbp = new Promise((resolve, reject) => {
        const req = indexedDB.open(DB_NAME, 1);
        req.onupgradeneeded = () => req.result.createObjectStore(STORE_NAME);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
    }
    return this.dbp;
  }

  private async run<T>(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest, signal?: AbortSignal): Promise<T> {
    const db = await this.db();
    if (signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    return new Promise<T>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, mode);
      const abort = () => { try { tx.abort(); } catch { /* transação concluída */ } };
      signal?.addEventListener('abort', abort, { once: true });
      const cleanup = () => signal?.removeEventListener('abort', abort);
      const req = fn(tx.objectStore(STORE_NAME));
      tx.oncomplete = () => { cleanup(); resolve(req.result as T); };
      tx.onerror = () => { cleanup(); reject(tx.error); };
      tx.onabort = () => { cleanup(); reject(signal?.aborted ? new DOMException('Cancelado', 'AbortError') : tx.error); };
    });
  }

  async put(key: string, bytes: Uint8Array, signal?: AbortSignal): Promise<void> {
    if (signal?.aborted) throw new DOMException('Cancelado', 'AbortError');
    if (!this.blobWrites) {
      await this.run('readwrite', s => s.put(bytes.slice().buffer, key), signal);
      return;
    }
    // Blobs evitam a clonagem síncrona de um ArrayBuffer inteiro na transação do IndexedDB.
    const parts: Blob[] = [];
    let started = performance.now();
    for (let offset = 0; offset < bytes.length; offset += 64 * 1024) {
      parts.push(new Blob([bytes.subarray(offset, offset + 64 * 1024) as BlobPart]));
      if (performance.now() - started >= 8) { await storageTick(); started = performance.now(); }
    }
    try {
      await this.run('readwrite', (s) => s.put(new Blob(parts), key), signal);
    } catch (error) {
      if (signal?.aborted || (error instanceof Error && error.name === 'QuotaExceededError')) throw error;
      await this.run('readwrite', s => s.put(bytes.slice().buffer, key), signal);
      this.blobWrites = false;
    }
  }

  async get(key: string, onProgress?: (done: number, total: number) => void): Promise<Uint8Array | null> {
    let v: ArrayBuffer | Blob | undefined;
    try { v = await this.readOffThread(key); }
    catch { v = await this.run<ArrayBuffer | Blob | undefined>('readonly', (s) => s.get(key)); }
    if (!v) return null;
    if (!(v instanceof Blob)) { onProgress?.(v.byteLength, v.byteLength); return new Uint8Array(v); }
    const out = new Uint8Array(v.size);
    let started = performance.now();
    for (let offset = 0; offset < v.size; offset += 64 * 1024) {
      const chunk = await readBlobArrayBuffer(v.slice(offset, offset + 64 * 1024));
      out.set(new Uint8Array(chunk), offset);
      onProgress?.(Math.min(offset + chunk.byteLength, v.size), v.size);
      if (performance.now() - started >= 8) { await storageTick(); started = performance.now(); }
    }
    return out;
  }

  async delete(key: string): Promise<void> {
    await this.run('readwrite', (s) => s.delete(key));
  }

  async listKeys(prefix: string): Promise<string[]> {
    const keys = await this.run<IDBValidKey[]>('readonly', s => s.getAllKeys(IDBKeyRange.bound(prefix, prefix + '\uffff')));
    return keys.filter((k): k is string => typeof k === 'string' && k.startsWith(prefix));
  }
}

/** IndexedDB quando existir; senão memória (a UI continua funcional, sem modo offline). */
export function createBlobStore(): BlobStore {
  try {
    if (typeof indexedDB !== 'undefined') return new IdbBlobStore();
  } catch {
    /* cai no fallback */
  }
  return new MemoryBlobStore();
}

export function createKV(): KV {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem('tarsio:probe', '1');
      localStorage.removeItem('tarsio:probe');
      return localStorage;
    }
  } catch {
    /* privado/bloqueado */
  }
  return new MemoryKV();
}
