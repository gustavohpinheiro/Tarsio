// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { cloudBackupRelayUrl, base64ToBytes, bytesToBase64 } from './cloud-backup';
import type { EngineApi } from '../types';
import type { Secrets, Store } from './storage';

export type StoreLike = Pick<Store, 'load' | 'save'>;

export const ACCOUNT_SESSION_SECRET_KEY = 'account:session';
export const MAX_DRAWER_BYTES = 600 * 1024;

export interface PasswordStrengthResult {
  accepted: boolean;
  score: number;
  max_score: number;
  level: string;
  reasons: string[];
  char_count: number;
  word_count: number;
}

export interface AccountDeviceEntry {
  id: string;
  name: string;
  created_at: number;
  last_sync_at: number;
}

export interface AccountIndexDoc {
  v: number;
  devices: AccountDeviceEntry[];
}

export interface AccountEnvelopeDoc {
  v: number;
  wrapped_pw: string;
  wrapped_rec: string;
  index: string;
}

export interface AccountPublicInfo {
  connected: boolean;
  account_id: string;
  device_id: string;
  device_name: string;
  username_display: string;
  logical_clock: number;
  max_seen_clock?: number;
  last_synced_version: number;
  dirty: boolean;
  last_sync_at: number;
  remembered?: boolean;
}

interface StoredAccountSession {
  account_id: string;
  write_token: string;
  dek_b64: string;
  device_id: string;
  device_name: string;
  username_display: string;
  logical_clock: number;
  max_seen_clock?: number;
  last_synced_version: number;
  dirty: boolean;
  last_sync_at: number;
  remembered?: boolean;
}

export interface AccountRemoteDrawerMeta {
  drawer_id: string;
  bytes: number;
  version: number;
  logical_clock: number;
  updated_at: number;
}

export interface AccountRemoteGetResult {
  envelope: AccountEnvelopeDoc;
  version: number;
  updated_at: number;
  expires_at: number;
  drawers: AccountRemoteDrawerMeta[];
}

export interface DrawerPreviewSummary {
  device_id: string;
  device_name: string;
  logical_clock: number;
  updated_at: number;
  sources_count: number;
  sources_added: number;
  sources_updated: number;
  profiles_count: number;
  favorites_count: number;
  child_restrictions_added?: string[];
  child_unlock_ignored?: string[];
  pin_profiles_unchanged?: string[];
  deletions?: PlannedDeletion[];
}

/** Exclusão pedida pela conta que alcança algo desta TV. */
export interface PlannedDeletion {
  kind: 'source' | 'profile';
  id: string;
  name: string;
  child: boolean;
  has_pin: boolean;
  has_recordings: boolean;
  /** Vazio quando pode ser apagado agora. */
  blocked: '' | 'active' | 'main' | 'last_adult';
}

/** `delete` só depois do OK; `keep` mantém o item e o devolve à conta; `defer` deixa para depois. */
export type DeletionChoice = 'delete' | 'keep' | 'defer';

export type SyncOutcome =
  | { kind: 'in_sync'; devices: AccountDeviceEntry[] }
  | { kind: 'pushed'; version: number; logicalClock: number; devices: AccountDeviceEntry[] }
  | {
      kind: 'confirm_apply';
      discardedLocal: boolean;
      remoteVersion: number;
      remoteClock: number;
      updatedAt: number;
      blobB64: string;
      summary: DrawerPreviewSummary;
      devices: AccountDeviceEntry[];
    }
  | { kind: 'device_removed' };

/**
 * Chave de texto para uma falha ao sincronizar uma TV já conectada: credencial recusada ali costuma ser senha trocada
 * em outro aparelho, não erro de digitação.
 */
export function syncErrorKey(error: unknown): string | null {
  return error instanceof Error && error.message === 'account.invalid_cred' ? 'account.password_changed' : null;
}

/** TV que acabou de entrar e não tem nada próprio: o que chegar não sobrescreve nada dela. */
export function isFreshTv(lastSyncedVersion: number, sourceCount: number, profileCount: number): boolean {
  return lastSyncedVersion === 0 && sourceCount === 0 && profileCount <= 1;
}

export function accountRelayBase(base?: string): string {
  return cloudBackupRelayUrl(base);
}

function relayJoin(base: string, path: string): string {
  return base.replace(/\/+$/, '') + '/backup/' + path.replace(/^\/+/, '');
}

const ACCOUNT_FETCH_TIMEOUT_MS = 15000;
let memorySession: StoredAccountSession | null = null;

function nativeVault(raw: EngineApi): boolean {
  return typeof raw.account_has_session === 'function';
}

export function isNativeAccountVault(raw: EngineApi): boolean {
  return nativeVault(raw);
}

async function fetchAccountHttp(url: string, init: RequestInit): Promise<Response> {
  const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const reqInit: RequestInit = ctrl ? { ...init, signal: ctrl.signal } : init;
    return await Promise.race([
      fetch(url, reqInit),
      new Promise<Response>((_, reject) => {
        timer = setTimeout(() => {
          try {
            ctrl?.abort();
          } catch {
            /* noop */
          }
          reject(new Error('account.timeout'));
        }, ACCOUNT_FETCH_TIMEOUT_MS);
      }),
    ]);
  } catch (e) {
    if (e instanceof Error && e.message === 'account.timeout') throw e;
    if (e && typeof e === 'object' && (e as { name?: string }).name === 'AbortError') {
      throw new Error('account.timeout');
    }
    throw e;
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

function loadLocalSession(store: StoreLike): StoredAccountSession | null {
  if (memorySession) return memorySession;
  const all = store.load<Secrets>('secrets', {});
  const text = all[ACCOUNT_SESSION_SECRET_KEY];
  if (!text || !text.trim()) return null;
  try {
    const parsed = JSON.parse(text) as StoredAccountSession;
    return parsed && typeof parsed.account_id === 'string' ? { ...parsed, remembered: parsed.remembered !== false } : null;
  } catch {
    return null;
  }
}

function saveLocalSession(store: StoreLike, s: StoredAccountSession, remember?: boolean): void {
  const keepStored = remember !== undefined ? remember : (s.remembered !== false && memorySession === null);
  const next: StoredAccountSession = {
    ...s,
    remembered: keepStored,
  };
  if (!keepStored) {
    memorySession = next;
    const all = store.load<Secrets>('secrets', {});
    if (ACCOUNT_SESSION_SECRET_KEY in all) {
      delete all[ACCOUNT_SESSION_SECRET_KEY];
      store.save('secrets', all);
    }
    return;
  }
  memorySession = null;
  const all = store.load<Secrets>('secrets', {});
  all[ACCOUNT_SESSION_SECRET_KEY] = JSON.stringify(next);
  store.save('secrets', all);
}

function clearLocalSession(store: StoreLike): void {
  memorySession = null;
  const all = store.load<Secrets>('secrets', {});
  if (ACCOUNT_SESSION_SECRET_KEY in all) {
    delete all[ACCOUNT_SESSION_SECRET_KEY];
    store.save('secrets', all);
  }
}

export function cleanSecretsForDrawer(store: StoreLike): Secrets {
  const all = store.load<Secrets>('secrets', {});
  const out: Secrets = {};
  for (const k of Object.keys(all)) {
    if (k === ACCOUNT_SESSION_SECRET_KEY || k === 'cloud_backup:code') continue;
    out[k] = all[k];
  }
  return out;
}

export function hasAccountSession(raw: EngineApi, store: StoreLike): boolean {
  if (nativeVault(raw)) {
    return Boolean(raw.account_has_session?.());
  }
  const s = loadLocalSession(store);
  return Boolean(s && s.account_id && s.write_token && s.dek_b64 && s.device_id);
}

export function readAccountInfo(raw: EngineApi, store: StoreLike): AccountPublicInfo {
  if (nativeVault(raw) && raw.account_session_info) {
    try {
      return JSON.parse(raw.account_session_info()) as AccountPublicInfo;
    } catch {
      /* cai no fallback desconectado */
    }
  }
  const s = loadLocalSession(store);
  if (!s || !s.account_id || !s.write_token || !s.dek_b64 || !s.device_id) {
    return {
      connected: false,
      account_id: '',
      device_id: '',
      device_name: '',
      username_display: '',
      logical_clock: 0,
      last_synced_version: 0,
      dirty: false,
      last_sync_at: 0,
    };
  }
  return {
    connected: true,
    account_id: s.account_id,
    device_id: s.device_id,
    device_name: s.device_name,
    username_display: s.username_display,
    logical_clock: s.logical_clock,
    max_seen_clock: s.max_seen_clock,
    last_synced_version: s.last_synced_version,
    dirty: s.dirty,
    last_sync_at: s.last_sync_at,
    remembered: s.remembered !== false,
  };
}

export function markAccountDirty(raw: EngineApi, store: StoreLike, dirty = true): void {
  if (nativeVault(raw)) {
    try {
      raw.account_session_mark_dirty?.(dirty);
    } catch {
      /* best-effort quando perfil ainda bloqueado */
    }
    return;
  }
  const s = loadLocalSession(store);
  if (!s || !s.account_id || !s.device_id) return;
  // versões anteriores copiavam o contador local para `max_seen_clock`: com ajuste já pendente, esse valor não serve
  if (dirty && s.dirty && (s.max_seen_clock || 0) >= (s.logical_clock || 0)) s.max_seen_clock = 0;
  s.dirty = dirty;
  if (dirty) {
    s.logical_clock = Math.max(1, (s.logical_clock || 0) + 1);
  }
  saveLocalSession(store, s);
}

function readAuthForSync(raw: EngineApi, store: StoreLike, pin: string): StoredAccountSession {
  if (nativeVault(raw) && raw.account_session_auth) {
    const auth = JSON.parse(raw.account_session_auth(pin)) as Omit<StoredAccountSession, 'dek_b64'>;
    return { ...auth, dek_b64: '' };
  }
  const s = loadLocalSession(store);
  if (!s || !s.account_id || !s.write_token || !s.dek_b64 || !s.device_id) {
    throw new Error('account.not_connected');
  }
  return s;
}

function updateStoredMeta(raw: EngineApi, store: StoreLike, patch: Partial<StoredAccountSession>, pin: string): void {
  if (nativeVault(raw) && raw.account_session_update) {
    raw.account_session_update(JSON.stringify(patch), pin);
    return;
  }
  const cur = loadLocalSession(store);
  if (!cur) return;
  saveLocalSession(store, { ...cur, ...patch });
}

export function evaluateAccountPassword(raw: EngineApi, password: string, username: string): PasswordStrengthResult {
  if (raw.account_password_strength) {
    try {
      return JSON.parse(raw.account_password_strength(password, username)) as PasswordStrengthResult;
    } catch {
      /* fallback seguro */
    }
  }
  return {
    accepted: false,
    score: 0,
    max_score: 4,
    level: 'weak',
    reasons: ['too_short'],
    char_count: password.length,
    word_count: password.trim() ? password.trim().split(/\s+/).length : 0,
  };
}

function httpErrCode(status: number, fallback: string): string {
  if (status === 404 || status === 403 || status === 401) return 'account.invalid_cred';
  if (status === 409) return 'account.conflict';
  if (status === 413 || status === 507) return 'account.too_large';
  if (status === 429) return 'account.rate_limit';
  return fallback;
}

export async function fetchAccountRemote(relayUrl: string, id: string, token: string): Promise<AccountRemoteGetResult> {
  const res = await fetchAccountHttp(relayJoin(relayUrl, id), {
    method: 'GET',
    headers: { Authorization: `Bearer ${token}` },
  });
  if (!res.ok) throw new Error(httpErrCode(res.status, 'account.network'));
  const data = (await res.json()) as {
    envelope: string;
    version: number;
    updated_at: number;
    expires_at: number;
    drawers?: AccountRemoteDrawerMeta[];
  };
  const envelope = typeof data.envelope === 'string'
    ? (JSON.parse(data.envelope) as AccountEnvelopeDoc)
    : (data.envelope as unknown as AccountEnvelopeDoc);
  return {
    envelope,
    version: Number(data.version || 1),
    updated_at: Number(data.updated_at || 0),
    expires_at: Number(data.expires_at || 0),
    drawers: Array.isArray(data.drawers) ? data.drawers : [],
  };
}

export async function putAccountRemote(
  relayUrl: string,
  accountId: string,
  token: string,
  envelope: AccountEnvelopeDoc,
  extra?: { recovery_id?: string; recovery_token?: string; expected_version?: number }
): Promise<{ version: number; updated_at: number }> {
  const payload: Record<string, unknown> = {
    envelope: JSON.stringify(envelope),
  };
  if (extra?.recovery_id && extra?.recovery_token) {
    payload.recovery_id = extra.recovery_id;
    payload.recovery_token = extra.recovery_token;
  }
  if (typeof extra?.expected_version === 'number') {
    payload.expected_version = extra.expected_version;
  }
  const res = await fetchAccountHttp(relayJoin(relayUrl, accountId), {
    method: 'PUT',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(payload),
  });
  if (!res.ok) throw new Error(httpErrCode(res.status, 'account.network'));
  return (await res.json()) as { version: number; updated_at: number };
}

export async function rotateAccountRemote(
  relayUrl: string,
  currentId: string,
  currentToken: string,
  newId: string,
  newToken: string,
  envelope: AccountEnvelopeDoc,
  extra?: { new_recovery_id?: string; new_recovery_token?: string; expected_version?: number }
): Promise<void> {
  const body: Record<string, unknown> = {
    new_id: newId,
    new_token: newToken,
    envelope: JSON.stringify(envelope),
  };
  if (extra?.new_recovery_id && extra?.new_recovery_token) {
    body.new_recovery_id = extra.new_recovery_id;
    body.new_recovery_token = extra.new_recovery_token;
  }
  // o envelope foi montado sobre esta versão: se outro aparelho gravou depois, o servidor recusa (409)
  if (typeof extra?.expected_version === 'number') body.expected_version = extra.expected_version;
  const res = await fetchAccountHttp(relayJoin(relayUrl, `${currentId}/rotate`), {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${currentToken}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(httpErrCode(res.status, 'account.network'));
}

/** Conta alterada entre a leitura e a gravação: relê e refaz uma vez. */
async function retryOnConflict<T>(operation: () => Promise<T>): Promise<T> {
  try {
    return await operation();
  } catch (e) {
    if (!(e instanceof Error) || e.message !== 'account.conflict') throw e;
    return operation();
  }
}

export async function fetchDrawerRemote(
  relayUrl: string,
  accountId: string,
  drawerId: string,
  token: string
): Promise<{ blobB64: string; version: number; logicalClock: number; updatedAt: number } | null> {
  const res = await fetchAccountHttp(relayJoin(relayUrl, `${accountId}/${drawerId}`), {
    method: 'GET',
    headers: { Authorization: `Bearer ${token}` },
  });
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(httpErrCode(res.status, 'account.network'));
  const buf = new Uint8Array(await res.arrayBuffer());
  return {
    blobB64: bytesToBase64(buf),
    version: Number(res.headers.get('X-Drawer-Version') || 1),
    logicalClock: Number(res.headers.get('X-Drawer-Clock') || 1),
    updatedAt: Number(res.headers.get('X-Drawer-Updated') || 0),
  };
}

export async function putDrawerRemote(
  relayUrl: string,
  accountId: string,
  drawerId: string,
  token: string,
  blobB64: string,
  baseVersion: number,
  logicalClock: number
): Promise<{ conflict?: true; version?: number; logical_clock?: number; updated_at?: number; server_version?: number; server_clock?: number }> {
  const bytes = base64ToBytes(blobB64);
  if (bytes.byteLength > MAX_DRAWER_BYTES) {
    throw new Error('account.too_large');
  }
  const res = await fetchAccountHttp(relayJoin(relayUrl, `${accountId}/${drawerId}`), {
    method: 'PUT',
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/octet-stream',
      'X-Base-Version': String(baseVersion),
      'X-Logical-Clock': String(logicalClock),
    },
    body: bytes as unknown as BodyInit,
  });
  if (res.status === 409) {
    const c = (await res.json()) as { server_version: number; server_clock: number };
    return { conflict: true, server_version: Number(c.server_version), server_clock: Number(c.server_clock) };
  }
  if (!res.ok) throw new Error(httpErrCode(res.status, 'account.network'));
  const ok = (await res.json()) as { version: number; logical_clock: number; updated_at: number };
  return { version: ok.version, logical_clock: ok.logical_clock, updated_at: ok.updated_at };
}

export async function createTvAccount(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  username: string,
  password: string,
  deviceName: string,
  playerPrefsJson: string,
  pin: string,
  remember = true
): Promise<{ account_id: string; device_id: string; device_name: string; recovery_code: string; session_saved: boolean }> {
  if (!raw.account_tv_create || !raw.account_tv_seal_drawer) {
    throw new Error('profile.error');
  }
  const now = Math.floor(Date.now() / 1000);
  const created = JSON.parse(raw.account_tv_create(username, password, deviceName, now, pin)) as {
    account_id: string;
    write_token: string;
    recovery_code: string;
    recovery_id: string;
    recovery_token: string;
    device_id: string;
    device_name: string;
    envelope: AccountEnvelopeDoc;
    dek_b64?: string;
  };
  await putAccountRemote(relayUrl, created.account_id, created.write_token, created.envelope, {
    recovery_id: created.recovery_id,
    recovery_token: created.recovery_token,
  });
  const result = {
    account_id: created.account_id,
    device_id: created.device_id,
    device_name: created.device_name,
    recovery_code: created.recovery_code,
  };
  // A conta já existe no servidor: o código de recuperação tem de ser mostrado mesmo que o cofre falhe.
  if (!commitAccountSession(raw, pin)) return { ...result, session_saved: false };
  const normUser = raw.account_normalize_username ? raw.account_normalize_username(username) : username.trim().toLowerCase();
  const dekB64 = created.dek_b64 || '';
  const secretsJson = nativeVault(raw) ? '{}' : JSON.stringify(cleanSecretsForDrawer(store));
  const sealed = JSON.parse(
    raw.account_tv_seal_drawer(dekB64, created.device_id, created.device_name, 1, now, playerPrefsJson, secretsJson, pin)
  ) as { blob_b64: string };
  const putRes = await putDrawerRemote(relayUrl, created.account_id, created.device_id, created.write_token, sealed.blob_b64, 0, 1);
  raw.account_deletions_published?.();
  if (nativeVault(raw) && raw.account_session_update) {
    raw.account_session_update(
      JSON.stringify({
        last_synced_version: putRes.version || 1,
        logical_clock: putRes.logical_clock || 1,
        max_seen_clock: putRes.logical_clock || 1,
        dirty: false,
        last_sync_at: now,
      }),
      pin
    );
  } else {
    saveLocalSession(
      store,
      {
        account_id: created.account_id,
        write_token: created.write_token,
        dek_b64: dekB64,
        device_id: created.device_id,
        device_name: created.device_name,
        username_display: normUser,
        logical_clock: putRes.logical_clock || 1,
        max_seen_clock: putRes.logical_clock || 1,
        last_synced_version: putRes.version || 1,
        dirty: false,
        last_sync_at: now,
      },
      remember
    );
  }
  bindAccountDeletions(raw, store);
  return { ...result, session_saved: true };
}

/** Grava no cofre nativo o que o servidor acabou de aceitar; a pendência fica para a segunda tentativa. */
function commitAccountSession(raw: EngineApi, pin: string): boolean {
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      raw.account_session_commit?.(pin);
      return true;
    } catch {
      /* tenta mais uma vez */
    }
  }
  return false;
}

export async function unlockTvAccountPassword(
  raw: EngineApi,
  relayUrl: string,
  username: string,
  password: string,
  pin: string
): Promise<{
  account_id: string;
  write_token: string;
  username_display: string;
  dek_b64: string;
  envelope: AccountEnvelopeDoc;
  remoteVersion: number;
  devices: AccountDeviceEntry[];
}> {
  if (!raw.account_derive_auth || !raw.account_tv_unlock) throw new Error('profile.error');
  const auth = JSON.parse(raw.account_derive_auth(username, password)) as { account_id: string; write_token: string };
  const remote = await fetchAccountRemote(relayUrl, auth.account_id, auth.write_token);
  const unlocked = JSON.parse(raw.account_tv_unlock(username, password, JSON.stringify(remote.envelope), pin)) as {
    dek_b64?: string;
    index: AccountIndexDoc;
    envelope: AccountEnvelopeDoc;
  };
  const normUser = raw.account_normalize_username ? raw.account_normalize_username(username) : username.trim().toLowerCase();
  return {
    account_id: auth.account_id,
    write_token: auth.write_token,
    username_display: normUser,
    dek_b64: unlocked.dek_b64 || '',
    envelope: remote.envelope,
    remoteVersion: remote.version,
    devices: unlocked.index.devices || [],
  };
}

export async function finishTvSignInDevice(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  unlocked: {
    account_id: string;
    write_token: string;
    username_display: string;
    dek_b64: string;
    envelope: AccountEnvelopeDoc;
    remoteVersion: number;
  },
  deviceId: string,
  deviceName: string,
  pin: string,
  remember = true
): Promise<{ device_id: string; device_name: string }> {
  if (!raw.account_tv_bind_device) throw new Error('profile.error');
  // Escolher um aparelho que já existe ainda não é sincronizar: a data só muda quando a TV aplicar o conteúdo
  // (ver `recordTvDeviceSync`), senão um aparelho preparado perderia o "Aguardando a TV" sem ter recebido nada.
  const now = deviceId ? 0 : Math.floor(Date.now() / 1000);
  const bound = JSON.parse(
    raw.account_tv_bind_device(JSON.stringify(unlocked.envelope), unlocked.dek_b64, deviceId, deviceName, now, pin)
  ) as { envelope: AccountEnvelopeDoc; device_id: string; device_name: string };
  await putAccountRemote(relayUrl, unlocked.account_id, unlocked.write_token, bound.envelope, {
    expected_version: unlocked.remoteVersion,
  });
  raw.account_session_commit?.(pin);
  if (!nativeVault(raw)) {
    saveLocalSession(
      store,
      {
        account_id: unlocked.account_id,
        write_token: unlocked.write_token,
        dek_b64: unlocked.dek_b64,
        device_id: bound.device_id,
        device_name: bound.device_name,
        username_display: unlocked.username_display,
        logical_clock: 1,
        max_seen_clock: 0,
        last_synced_version: 0,
        dirty: true,
        last_sync_at: 0,
      },
      remember
    );
  } else {
    updateStoredMeta(raw, store, { username_display: unlocked.username_display, max_seen_clock: 0, dirty: true, last_synced_version: 0 }, pin);
  }
  // entrar de novo, mesmo no mesmo aparelho, começa um registro vazio
  raw.account_deletions_bind?.('');
  bindAccountDeletions(raw, store);
  return { device_id: bound.device_id, device_name: bound.device_name };
}

/**
 * Registra no índice da conta que esta TV já recebeu ou enviou conteúdo, se ele ainda a mostra esperando. Falha não
 * desfaz a sincronização: a próxima tenta outra vez.
 */
export async function recordTvDeviceSync(raw: EngineApi, store: StoreLike, relayUrl: string, pin: string): Promise<void> {
  if (!raw.account_tv_bind_device) return;
  try {
    const s = readAuthForSync(raw, store, pin);
    await retryOnConflict(async () => {
      const remote = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);
      const bind = (now: number): { envelope: AccountEnvelopeDoc; index?: AccountIndexDoc } =>
        JSON.parse(raw.account_tv_bind_device!(JSON.stringify(remote.envelope), s.dek_b64, s.device_id, s.device_name, now, pin));
      // data zero não muda nada: serve para ler o índice
      const device = bind(0).index?.devices.find((d) => d.id === s.device_id);
      if (!device || device.last_sync_at) return;
      const next = bind(Math.floor(Date.now() / 1000));
      await putAccountRemote(relayUrl, s.account_id, s.write_token, next.envelope, { expected_version: remote.version });
      raw.account_session_commit?.(pin);
    });
  } catch {
    /* fica para a próxima */
  }
}

export async function syncTvAccountNow(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  playerPrefsJson: string,
  pin: string,
  retried = false
): Promise<SyncOutcome> {
  if (!raw.account_tv_seal_drawer || !raw.account_tv_preview_drawer || !raw.account_resolve_conflict) {
    throw new Error('profile.error');
  }
  const s = readAuthForSync(raw, store, pin);
  bindAccountDeletions(raw, store);
  const now = Math.floor(Date.now() / 1000);
  const acct = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);

  // Se o aparelho foi removido pelo painel, encerrar sincronização localmente
  const stillListed = acct.drawers.some((d) => d.drawer_id === s.device_id);
  const remoteDrawer = await fetchDrawerRemote(relayUrl, s.account_id, s.device_id, s.write_token);
  if (!remoteDrawer && !stillListed && s.last_synced_version > 0) {
    signOutTvAccount(raw, store, pin);
    return { kind: 'device_removed' };
  }

  let devices: AccountDeviceEntry[] = [];
  if (raw.account_open_drawer) {
    // Em WASM, podemos ler o índice via envelope se desejado; na TV o painel cuida da lista completa.
    devices = [];
  }

  if (!remoteDrawer) {
    const nextClock = Math.max(1, s.logical_clock || 1);
    const secretsJson = nativeVault(raw) ? '{}' : JSON.stringify(cleanSecretsForDrawer(store));
    const sealed = JSON.parse(
      raw.account_tv_seal_drawer(s.dek_b64, s.device_id, s.device_name, nextClock, now, playerPrefsJson, secretsJson, pin)
    ) as { blob_b64: string };
    const putRes = await putDrawerRemote(relayUrl, s.account_id, s.device_id, s.write_token, sealed.blob_b64, 0, nextClock);
    if (putRes.conflict) {
      // Alguém (o painel) gravou este aparelho entre a leitura e o envio: nada foi salvo; lê de novo e confirma.
      if (retried) throw new Error('account.conflict');
      return syncTvAccountNow(raw, store, relayUrl, playerPrefsJson, pin, true);
    }
    const committedClock = putRes.logical_clock || nextClock;
    raw.account_deletions_published?.();
    updateStoredMeta(
      raw,
      store,
      {
        logical_clock: committedClock,
        max_seen_clock: Math.max(s.max_seen_clock || 0, committedClock),
        last_synced_version: putRes.version || 1,
        dirty: false,
        last_sync_at: now,
      },
      pin
    );
    await recordTvDeviceSync(raw, store, relayUrl, pin);
    return { kind: 'pushed', version: putRes.version || 1, logicalClock: committedClock, devices };
  }

  // Proteção contra volta atrás: só conta o maior relógio já visto do servidor. O contador local sobe a cada ajuste e
  // ninguém o viu ainda: ajuste pendente vira conflito com confirmação, nunca erro de versão antiga. Versões anteriores
  // copiavam o contador para `max_seen_clock`; com ajuste pendente, um valor igual a ele não serve.
  // Uma TV que nunca sincronizou este aparelho não tem o que proteger e nunca grava por cima sem a pessoa confirmar.
  const neverSynced = !s.last_synced_version;
  const seen = s.dirty && (s.max_seen_clock || 0) >= (s.logical_clock || 0) ? 0 : s.max_seen_clock || 0;
  const lastSeen = neverSynced ? 0 : Math.max(seen, s.dirty ? 0 : s.logical_clock || 0);
  if (remoteDrawer.logicalClock < lastSeen) {
    throw new Error('account.rollback');
  }

  const res = neverSynced
    ? (s.dirty ? 'remote_wins_local_discarded' : 'remote_changed_needs_confirmation')
    : raw.account_resolve_conflict(
        s.logical_clock || 1,
        Boolean(s.dirty),
        remoteDrawer.version,
        remoteDrawer.logicalClock,
        s.last_synced_version
      );

  if (res === 'in_sync') {
    updateStoredMeta(raw, store, { max_seen_clock: Math.max(lastSeen, remoteDrawer.logicalClock), last_sync_at: now }, pin);
    if (stillListed) await recordTvDeviceSync(raw, store, relayUrl, pin);
    // Exclusão adiada (reprodução, perfil ativo): volta a ser perguntada mesmo sem mudança na conta.
    const again = JSON.parse(raw.account_tv_preview_drawer(s.dek_b64, s.device_id, remoteDrawer.blobB64, pin)) as {
      summary: DrawerPreviewSummary;
    };
    if (!again.summary.deletions?.some((d) => !d.blocked)) return { kind: 'in_sync', devices };
    return {
      kind: 'confirm_apply',
      discardedLocal: false,
      remoteVersion: remoteDrawer.version,
      remoteClock: remoteDrawer.logicalClock,
      updatedAt: remoteDrawer.updatedAt,
      blobB64: remoteDrawer.blobB64,
      summary: again.summary,
      devices,
    };
  }

  if (res === 'push_local') {
    const nextClock = Math.max((s.logical_clock || 0) + 1, remoteDrawer.logicalClock + 1, lastSeen + 1);
    const secretsJson = nativeVault(raw) ? '{}' : JSON.stringify(cleanSecretsForDrawer(store));
    const sealed = JSON.parse(
      raw.account_tv_seal_drawer(s.dek_b64, s.device_id, s.device_name, nextClock, now, playerPrefsJson, secretsJson, pin)
    ) as { blob_b64: string };
    const putRes = await putDrawerRemote(
      relayUrl,
      s.account_id,
      s.device_id,
      s.write_token,
      sealed.blob_b64,
      remoteDrawer.version,
      nextClock
    );
    if (!putRes.conflict) {
      const committedClock = putRes.logical_clock || nextClock;
      raw.account_deletions_published?.();
      updateStoredMeta(
        raw,
        store,
        {
          logical_clock: committedClock,
          max_seen_clock: Math.max(lastSeen, committedClock),
          last_synced_version: putRes.version || remoteDrawer.version + 1,
          dirty: false,
          last_sync_at: now,
        },
        pin
      );
      return {
        kind: 'pushed',
        version: putRes.version || remoteDrawer.version + 1,
        logicalClock: committedClock,
        devices,
      };
    }
    // Outro escritor venceu entre o GET e o PUT: busca a versão nova e pede confirmação
    const refreshed = await fetchDrawerRemote(relayUrl, s.account_id, s.device_id, s.write_token);
    if (!refreshed) throw new Error('account.conflict');
    if (refreshed.logicalClock < lastSeen) {
      throw new Error('account.rollback');
    }
    const prev = JSON.parse(raw.account_tv_preview_drawer(s.dek_b64, s.device_id, refreshed.blobB64, pin)) as {
      summary: DrawerPreviewSummary;
    };
    if ((prev.summary.logical_clock || 0) < lastSeen) {
      throw new Error('account.rollback');
    }
    return {
      kind: 'confirm_apply',
      discardedLocal: true,
      remoteVersion: refreshed.version,
      remoteClock: refreshed.logicalClock,
      updatedAt: refreshed.updatedAt,
      blobB64: refreshed.blobB64,
      summary: prev.summary,
      devices,
    };
  }

  const preview = JSON.parse(raw.account_tv_preview_drawer(s.dek_b64, s.device_id, remoteDrawer.blobB64, pin)) as {
    summary: DrawerPreviewSummary;
  };
  if ((preview.summary.logical_clock || 0) < lastSeen) {
    throw new Error('account.rollback');
  }
  return {
    kind: 'confirm_apply',
    discardedLocal: res === 'remote_wins_local_discarded',
    remoteVersion: remoteDrawer.version,
    remoteClock: remoteDrawer.logicalClock,
    updatedAt: remoteDrawer.updatedAt,
    blobB64: remoteDrawer.blobB64,
    summary: preview.summary,
    devices,
  };
}

export function applyConfirmedDrawer(
  raw: EngineApi,
  store: StoreLike,
  blobB64: string,
  remoteVersion: number,
  remoteClock: number,
  pin: string,
  choice: DeletionChoice = 'defer',
  playing = false,
  /** O que a tela de confirmação mostrou: só isso pode ser apagado. */
  shown: PlannedDeletion[] = []
): {
  effects: unknown[];
  secrets?: Record<string, string>;
  player_prefs?: Record<string, unknown>;
  deletedSources: string[];
  deletedProfiles: string[];
  /** A conta precisa receber o estado desta TV: sincronize de novo. */
  publish: boolean;
  firstSync: boolean;
} {
  if (!raw.account_tv_apply_drawer) throw new Error('profile.error');
  const s = readAuthForSync(raw, store, pin);
  const firstSync = !readAccountInfo(raw, store).last_synced_version;
  // nada é apagado durante a reprodução
  const decision = JSON.stringify({ choice: playing ? 'defer' : choice, items: shown.map((d) => d.kind + ':' + d.id) });
  bindAccountDeletions(raw, store);
  // na primeira sincronização nada apagado aqui barra o que a conta traz
  if (firstSync) raw.account_deletions_published?.();
  const res = JSON.parse(raw.account_tv_apply_drawer(s.dek_b64, s.device_id, blobB64, pin, decision)) as {
    publish?: boolean;
    deleted_sources?: string[];
    deleted_profiles?: string[];
    effects: unknown[];
    secrets?: Record<string, string>;
    player_prefs?: Record<string, unknown>;
    logical_clock?: number;
  };
  const nextClock = Math.max(remoteClock, res.logical_clock || 0);
  const now = Math.floor(Date.now() / 1000);
  updateStoredMeta(
    raw,
    store,
    {
      // com envio pendente o contador passa à frente do visto, como em qualquer ajuste local
      logical_clock: res.publish ? nextClock + 1 : nextClock,
      // O que se viu do servidor é o que foi aplicado (já conferido contra volta atrás); o contador de ajustes locais
      // adiados ou descartados não pode virar "versão já vista".
      max_seen_clock: nextClock,
      last_synced_version: remoteVersion,
      dirty: Boolean(res.publish),
      last_sync_at: now,
    },
    pin
  );
  return {
    deletedSources: res.deleted_sources || [],
    deletedProfiles: res.deleted_profiles || [],
    publish: Boolean(res.publish),
    firstSync,
    effects: Array.isArray(res.effects) ? res.effects : [],
    secrets: res.secrets,
    player_prefs: res.player_prefs,
  };
}

export async function changeTvAccountPassword(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  newUsername: string,
  newPassword: string,
  pin: string
): Promise<void> {
  if (!raw.account_tv_rewrap_password) throw new Error('profile.error');
  const s = readAuthForSync(raw, store, pin);
  const rewrapped = await retryOnConflict(async () => {
    const remote = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);
    const next = JSON.parse(
      raw.account_tv_rewrap_password!(JSON.stringify(remote.envelope), s.dek_b64, newUsername, newPassword, pin)
    ) as { new_account_id: string; new_write_token: string; envelope: AccountEnvelopeDoc };
    await rotateAccountRemote(relayUrl, s.account_id, s.write_token, next.new_account_id, next.new_write_token, next.envelope,
      { expected_version: remote.version });
    return next;
  });
  const normUser = raw.account_normalize_username ? raw.account_normalize_username(newUsername) : newUsername.trim().toLowerCase();
  updateStoredMeta(
    raw,
    store,
    {
      account_id: rewrapped.new_account_id,
      write_token: rewrapped.new_write_token,
      username_display: normUser,
    },
    pin
  );
}

export async function rotateTvRecoveryCode(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  pin: string
): Promise<{ recovery_code: string }> {
  if (!raw.account_tv_rotate_recovery) throw new Error('profile.error');
  const s = readAuthForSync(raw, store, pin);
  const rotated = await retryOnConflict(async () => {
    const remote = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);
    const next = JSON.parse(
      raw.account_tv_rotate_recovery!(JSON.stringify(remote.envelope), s.dek_b64, pin)
    ) as {
      recovery_code: string;
      new_recovery_id: string;
      new_recovery_token: string;
      envelope: AccountEnvelopeDoc;
    };
    await rotateAccountRemote(relayUrl, s.account_id, s.write_token, s.account_id, s.write_token, next.envelope, {
      new_recovery_id: next.new_recovery_id,
      new_recovery_token: next.new_recovery_token,
      expected_version: remote.version,
    });
    return next;
  });
  return { recovery_code: rotated.recovery_code };
}

export async function recoverTvAccountByCode(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  recoveryCode: string,
  newUsername: string,
  newPassword: string,
  deviceName: string,
  pin: string,
  remember = true
): Promise<{ account_id: string; device_id: string; device_name: string; devices: AccountDeviceEntry[] }> {
  if (
    !raw.account_derive_recovery ||
    !raw.account_tv_unlock_recovery ||
    !raw.account_tv_rewrap_password ||
    !raw.account_tv_bind_device
  ) {
    throw new Error('profile.error');
  }
  const now = Math.floor(Date.now() / 1000);
  const recKeys = JSON.parse(raw.account_derive_recovery(recoveryCode)) as {
    recovery_id: string;
    recovery_token: string;
  };
  const { dekB64, bound, rewrapped } = await retryOnConflict(async () => {
    const remote = await fetchAccountRemote(relayUrl, recKeys.recovery_id, recKeys.recovery_token);
    const unlocked = JSON.parse(raw.account_tv_unlock_recovery!(recoveryCode, JSON.stringify(remote.envelope), pin)) as {
      dek_b64?: string;
    };
    const dekB64 = unlocked.dek_b64 || '';
    const bound = JSON.parse(
      raw.account_tv_bind_device!(JSON.stringify(remote.envelope), dekB64, '', deviceName, now, pin)
    ) as { envelope: AccountEnvelopeDoc; index: AccountIndexDoc; device_id: string; device_name: string };
    const rewrapped = JSON.parse(
      raw.account_tv_rewrap_password!(JSON.stringify(bound.envelope), dekB64, newUsername, newPassword, pin)
    ) as { new_account_id: string; new_write_token: string; envelope: AccountEnvelopeDoc };
    await rotateAccountRemote(relayUrl, recKeys.recovery_id, recKeys.recovery_token, rewrapped.new_account_id,
      rewrapped.new_write_token, rewrapped.envelope, { expected_version: remote.version });
    return { dekB64, bound, rewrapped };
  });
  const normUser = raw.account_normalize_username ? raw.account_normalize_username(newUsername) : newUsername.trim().toLowerCase();
  if (!nativeVault(raw)) {
    saveLocalSession(
      store,
      {
        account_id: rewrapped.new_account_id,
        write_token: rewrapped.new_write_token,
        dek_b64: dekB64,
        device_id: bound.device_id,
        device_name: bound.device_name,
        username_display: normUser,
        logical_clock: 1,
        max_seen_clock: 0,
        last_synced_version: 0,
        dirty: true,
        last_sync_at: 0,
      },
      remember
    );
  } else {
    raw.account_session_commit?.(pin);
    updateStoredMeta(raw, store, {
      account_id: rewrapped.new_account_id,
      write_token: rewrapped.new_write_token,
      username_display: normUser,
      max_seen_clock: 0,
      dirty: true,
      last_synced_version: 0,
    }, pin);
  }
  raw.account_deletions_bind?.('');
  bindAccountDeletions(raw, store);
  return {
    account_id: rewrapped.new_account_id,
    device_id: bound.device_id,
    device_name: bound.device_name,
    devices: bound.index.devices || [],
  };
}

export async function renameTvAccountDevice(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  newName: string,
  pin: string
): Promise<string> {
  if (!raw.account_tv_bind_device) throw new Error('profile.error');
  const trimmed = newName.trim();
  if (!trimmed) throw new Error('form.required');
  const s = readAuthForSync(raw, store, pin);
  const now = Math.floor(Date.now() / 1000);
  const remote = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);
  const bound = JSON.parse(
    raw.account_tv_bind_device(JSON.stringify(remote.envelope), s.dek_b64, s.device_id, trimmed, now, pin)
  ) as { envelope: AccountEnvelopeDoc; device_name: string };
  await putAccountRemote(relayUrl, s.account_id, s.write_token, bound.envelope, { expected_version: remote.version });
  raw.account_session_commit?.(pin);
  // o nome novo precisa subir: conta como um ajuste, sem perder o que já se viu do servidor (mesma limpeza de
  // `markAccountDirty` para a sessão antiga já pendente)
  const pending = s.dirty && (s.max_seen_clock || 0) >= (s.logical_clock || 0);
  updateStoredMeta(raw, store, {
    device_name: bound.device_name,
    dirty: true,
    logical_clock: Math.max(1, (s.logical_clock || 0) + 1),
    max_seen_clock: pending ? 0 : s.max_seen_clock || 0,
  }, pin);
  return bound.device_name;
}

/**
 * TV que nunca sincronizou e não quer o conteúdo do aparelho escolhido: entra como aparelho novo, sem tocar no
 * que estava guardado, e passa a enviar o que é dela.
 */
export async function registerTvAsNewDevice(
  raw: EngineApi,
  store: StoreLike,
  relayUrl: string,
  deviceName: string,
  pin: string
): Promise<string> {
  if (!raw.account_tv_bind_device) throw new Error('profile.error');
  const trimmed = deviceName.trim();
  if (!trimmed) throw new Error('form.required');
  const s = readAuthForSync(raw, store, pin);
  const now = Math.floor(Date.now() / 1000);
  const bound = await retryOnConflict(async () => {
    const remote = await fetchAccountRemote(relayUrl, s.account_id, s.write_token);
    const next = JSON.parse(
      raw.account_tv_bind_device!(JSON.stringify(remote.envelope), s.dek_b64, '', trimmed, now, pin)
    ) as { envelope: AccountEnvelopeDoc; device_id: string; device_name: string };
    await putAccountRemote(relayUrl, s.account_id, s.write_token, next.envelope, { expected_version: remote.version });
    return next;
  });
  raw.account_session_commit?.(pin);
  updateStoredMeta(raw, store, {
    device_id: bound.device_id,
    device_name: bound.device_name,
    logical_clock: 1,
    max_seen_clock: 0,
    last_synced_version: 0,
    dirty: true,
    last_sync_at: 0,
  }, pin);
  bindAccountDeletions(raw, store);
  return bound.device_name;
}

/**
 * Liga o registro de exclusões ao aparelho da conta conectada (sem conta, nada é registrado). O cofre nativo faz
 * isso sozinho.
 */
export function bindAccountDeletions(raw: EngineApi, store: StoreLike): void {
  if (nativeVault(raw)) return;
  const info = readAccountInfo(raw, store);
  raw.account_deletions_bind?.(info.connected ? info.device_id : '');
}

export function signOutTvAccount(raw: EngineApi, store: StoreLike, pin: string): void {
  if (nativeVault(raw)) {
    raw.account_session_clear?.(pin);
    return;
  }
  clearLocalSession(store);
  raw.account_deletions_bind?.('');
}
