// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * "Continuar conectado": guarda só o necessário para reabrir a sessão (nunca a senha), cifrado com uma chave
 * AES-GCM não exportável. Chave e texto cifrado ficam no IndexedDB desta origem e vencem em 30 dias.
 */

export interface RememberedSession {
  accountId: string;
  writeToken: string;
  dekB64: string;
  username: string;
}

export const REMEMBER_MS = 30 * 86400000;

/** Armazenamento de um único registro; a implementação padrão usa IndexedDB (os testes trocam). */
export interface RememberStore {
  get(): Promise<RememberRecord | undefined>;
  put(record: RememberRecord): Promise<void>;
  clear(): Promise<void>;
}

export interface RememberRecord {
  key: CryptoKey;
  iv: Uint8Array;
  data: ArrayBuffer;
  expiresAt: number;
}

const DB_NAME = 'tarsio-painel';
const STORE_NAME = 'session';
const RECORD_ID = 'current';

function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE_NAME);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function run<T>(mode: IDBTransactionMode, op: (store: IDBObjectStore) => IDBRequest): Promise<T> {
  const db = await openDb();
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, mode);
      const req = op(tx.objectStore(STORE_NAME));
      tx.oncomplete = () => resolve(req.result as T);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}

const indexedDbStore: RememberStore = {
  get: () => run<RememberRecord | undefined>('readonly', (s) => s.get(RECORD_ID)),
  put: async (record) => {
    await run('readwrite', (s) => s.put(record, RECORD_ID));
  },
  clear: async () => {
    await run('readwrite', (s) => s.delete(RECORD_ID));
  },
};

let store: RememberStore | null = null;
export function setRememberStoreForTest(next: RememberStore | null): void {
  store = next;
}
const active = (): RememberStore => store ?? indexedDbStore;

/** Só oferece a opção quando o navegador tem WebCrypto e um IndexedDB que abre de fato. */
export async function rememberSupported(): Promise<boolean> {
  if (typeof crypto === 'undefined' || !crypto.subtle) return false;
  if (!store && typeof indexedDB === 'undefined') return false;
  try {
    await active().get();
    return true;
  } catch {
    return false;
  }
}

export async function rememberSession(session: RememberedSession, now = Date.now()): Promise<void> {
  const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const { accountId, writeToken, dekB64, username } = session;
  const plain = new TextEncoder().encode(JSON.stringify({ accountId, writeToken, dekB64, username }));
  const data = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, plain);
  await active().put({ key, iv, data, expiresAt: now + REMEMBER_MS });
}

/** Devolve a sessão guardada, ou `null` (apagando o que estiver vencido ou ilegível). */
export async function loadRememberedSession(now = Date.now()): Promise<RememberedSession | null> {
  try {
    const record = await active().get();
    if (!record) return null;
    if (now >= record.expiresAt) {
      await forgetSession();
      return null;
    }
    const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: record.iv as BufferSource }, record.key, record.data);
    return JSON.parse(new TextDecoder().decode(plain)) as RememberedSession;
  } catch {
    await forgetSession().catch(() => undefined);
    return null;
  }
}

/** Apaga o registro vencido; chamada de tempos em tempos enquanto o painel está aberto. */
export async function purgeExpiredSession(now = Date.now()): Promise<void> {
  if (!hasStorage()) return;
  try {
    const record = await active().get();
    if (record && now >= record.expiresAt) await active().clear();
  } catch {
    /* tenta de novo na próxima volta */
  }
}

const hasStorage = (): boolean => Boolean(store) || typeof indexedDB !== 'undefined';

/** Apaga o registro. Falha é repassada: quem chama não pode afirmar que saiu de vez. */
export async function forgetSession(): Promise<void> {
  if (!hasStorage()) return;
  try {
    await active().clear();
  } catch {
    throw new Error('auth.forget_failed');
  }
}
