/**
 * Persistência: `localStorage` versionado (config, fontes, favoritos) e IndexedDB (bytes de
 * playlist/EPG para uso offline). Tudo atrás de interfaces para permitir testes sem navegador.
 */

export const SCHEMA_VERSION = 1;
const PREFIX = 'tn:';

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

export class Store {
  constructor(
    private readonly kv: KV,
    private readonly migrations: Record<number, Migration> = {},
  ) {}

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
    } catch {
      /* ignora */
    }
  }
}

/** Preferências da casca que não pertencem ao núcleo. */
export interface Prefs {
  askProfileOnOpen?: boolean;
  aspect?: import('../player/adapter').AspectMode;
  xtreamFormats?: Record<string, 'ts' | 'hls'>;
  xtreamChannelFormats?: Record<string, 'ts' | 'hls'>;
  seekStepSeconds?: number;
  subtitleStyle?: import('./subtitles').SubtitleStyle;
  subtitleDelayMs?: number;
  subtitleDelayByTitle?: Record<string, number>;
  invertChannelKeys?: boolean;
  closeGuideOnSelect?: boolean;
  autoNextEpisode?: boolean;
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
  /** Hosts dos streams de cada fonte M3U (para achar a fonte do item pelo host). */
  srcHosts: Record<string, string[]>;
  /** O Modo leve automático já foi avaliado neste aparelho. */
  lightChecked: boolean;
  /** Revisão da regra do Modo leve automático aplicada (2 = build legado sozinho não liga mais). */
  lightRule?: number;
  /** Dica "reabrir último canal" já recusada nesta sessão não é persistida; guarda só o ligar/desligar. */
  reopenLastLive: boolean;
  /** Pasta local com os .gz do IMDb (somente DEV no PC; vazio = baixar). */
  imdbDir?: string;
  /** Tema visual da interface ('dark' padrão | 'light' | 'auto' via prefers-color-scheme). */
  theme: 'dark' | 'light' | 'auto';
  /** Modo de idioma ('auto' segue idioma do aparelho; valor explícito sobrepõe). */
  langMode: 'auto' | 'pt-BR' | 'en' | 'es';
}

export const DEFAULT_PREFS: Prefs = {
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
  srcHosts: {},
  lightChecked: false,
  reopenLastLive: true,
  theme: 'dark',
  langMode: 'auto',
};

export function loadPrefs(store: Store): Prefs {
  store.migrateLegacyAspect();
  return { ...DEFAULT_PREFS, ...store.load<Partial<Prefs>>('prefs', {}) };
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

export interface BlobStore {
  put(key: string, bytes: Uint8Array): Promise<void>;
  get(key: string): Promise<Uint8Array | null>;
  delete(key: string): Promise<void>;
  listKeys?(prefix: string): Promise<string[]>;
}

export class MemoryBlobStore implements BlobStore {
  private m = new Map<string, Uint8Array>();
  async put(key: string, bytes: Uint8Array): Promise<void> {
    this.m.set(key, bytes);
  }
  async get(key: string): Promise<Uint8Array | null> {
    return this.m.get(key) ?? null;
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

export class IdbBlobStore implements BlobStore {
  private dbp: Promise<IDBDatabase> | null = null;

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

  private async run<T>(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest): Promise<T> {
    const db = await this.db();
    return new Promise<T>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, mode);
      const req = fn(tx.objectStore(STORE_NAME));
      tx.oncomplete = () => resolve(req.result as T);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  }

  async put(key: string, bytes: Uint8Array): Promise<void> {
    // guarda um ArrayBuffer exato (sem a janela do Uint8Array original)
    const buf = bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength
      ? bytes.buffer
      : bytes.slice().buffer;
    await this.run('readwrite', (s) => s.put(buf, key));
  }

  async get(key: string): Promise<Uint8Array | null> {
    const v = await this.run<ArrayBuffer | undefined>('readonly', (s) => s.get(key));
    return v ? new Uint8Array(v) : null;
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
      localStorage.setItem('tn:probe', '1');
      localStorage.removeItem('tn:probe');
      return localStorage;
    }
  } catch {
    /* privado/bloqueado */
  }
  return new MemoryKV();
}
