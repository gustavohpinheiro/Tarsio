// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export interface PasswordStrength {
  accepted: boolean;
  score: number;
  max_score: number;
  level: string;
  reasons: string[];
  char_count: number;
  word_count: number;
}

export interface AccountDevice {
  id: string;
  name: string;
  created_at: number;
  last_sync_at: number;
}

export interface AccountIndex {
  v: number;
  devices: AccountDevice[];
}

export interface AccountEnvelope {
  v: number;
  wrapped_pw: string;
  wrapped_rec: string;
  index: string;
}

export interface ExportedSource {
  id: string;
  name: string;
  kind: 'm3u_url' | 'xtream' | 'm3u_file';
  url: string;
  username?: string | null;
  secret_required: boolean;
  secret?: string | null;
  user_agent?: string | null;
  refresh_hours?: number | null;
}

export interface DrawerFavorite {
  source_id: string;
  kind: string;
  id: string;
  name?: string | null;
}

export interface DrawerProfile {
  id: string;
  /** Identidade estável do perfil em qualquer TV. */
  gid?: string | null;
  name: string;
  child: boolean;
  ask_pin_on_open?: boolean;
  avatar?: { gallery: number; tmdb_path?: string | null } | null;
  audio?: unknown;
  favorites: DrawerFavorite[];
  /** Os favoritos foram tirados de propósito; sem a marca, lista vazia não apaga os da TV. */
  favorites_cleared?: boolean;
}

/** Exclusão de lista ou perfil à espera da TV (ou já feita nela). */
export interface DrawerDeletion {
  kind: 'source' | 'profile';
  id: string;
  gid?: string | null;
  name: string;
  at: number;
  /** Pedida aqui e ainda sem resposta da TV. */
  waiting?: boolean;
  /** Cópia do item, para "Desfazer"; as mais antigas podem ser descartadas para a gaveta caber. */
  item?: ExportedSource | DrawerProfile | null;
}

export interface DrawerPayload {
  v: number;
  device_id: string;
  device_name: string;
  logical_clock: number;
  updated_at: number;
  config: {
    version?: number;
    sources: ExportedSource[];
    preferences?: Record<string, unknown>;
    audio_profiles?: unknown[];
    player_prefs?: Record<string, unknown> | null;
  };
  profiles: DrawerProfile[];
  deletions?: DrawerDeletion[];
}

type DeletionKind = DrawerDeletion['kind'];
type Item = { id: string; name: string; gid?: string | null };

/** Ids de perfil como "2" se repetem entre TVs: vale a identidade; sem ela, id e nome juntos. */
export function isMarked(mark: DrawerDeletion, kind: DeletionKind, item: Item): boolean {
  if (mark.kind !== kind) return false;
  if (kind === 'source') return mark.id === item.id;
  if (mark.gid && item.gid) return mark.gid === item.gid;
  return mark.id === item.id && mark.name.trim().toLowerCase() === item.name.trim().toLowerCase();
}

function itemsOf(draft: DrawerPayload, kind: DeletionKind): Item[] {
  return kind === 'source' ? draft.config.sources : draft.profiles || [];
}

/** Marcas que a TV ainda não confirmou: as pedidas aqui e as que a TV adiou (o item continua nela). */
export function pendingDeletions(payload: DrawerPayload | null | undefined, kind: DeletionKind): DrawerDeletion[] {
  if (!payload) return [];
  return (payload.deletions || []).filter((m) => m.kind === kind && (m.waiting || itemsOf(payload, kind).some((i) => isMarked(m, kind, i))));
}

/** Dá para desfazer quando o item ainda está na gaveta ou há a cópia dele. */
export function canUndo(payload: DrawerPayload, mark: DrawerDeletion): boolean {
  return Boolean(mark.item) || itemsOf(payload, mark.kind).some((i) => isMarked(mark, mark.kind, i));
}

/**
 * Tira o item. Numa TV que já sincronizou fica a marca, para ela pedir confirmação e apagar. `serverNow` é a última
 * data que o servidor informou: protege a marca de um relógio atrasado neste computador.
 */
export function removeFromDrawer(draft: DrawerPayload, kind: DeletionKind, id: string, tvHasSynced: boolean, serverNow = 0): void {
  const item = itemsOf(draft, kind).find((i) => i.id === id);
  if (!item) return;
  if (kind === 'source') draft.config.sources = draft.config.sources.filter((s) => s.id !== id);
  else draft.profiles = draft.profiles.filter((p) => p.id !== id);
  if (!tvHasSynced) return;
  draft.deletions = (draft.deletions || []).filter((m) => !isMarked(m, kind, item));
  draft.deletions.push({
    kind,
    id,
    gid: item.gid,
    name: item.name,
    at: Math.max(Math.floor(Date.now() / 1000), serverNow),
    waiting: true,
    item: item as ExportedSource | DrawerProfile,
  });
}

/** "Desfazer": tira a marca e devolve o item. */
export function undoDeletion(draft: DrawerPayload, mark: DrawerDeletion): void {
  const same = (m: DrawerDeletion): boolean => m.kind === mark.kind && m.id === mark.id && m.gid === mark.gid;
  const found = (draft.deletions || []).find(same);
  if (!found) return;
  draft.deletions = (draft.deletions || []).filter((m) => m !== found);
  if (!found.item || itemsOf(draft, found.kind).some((i) => isMarked(found, found.kind, i))) return;
  if (found.kind === 'source') draft.config.sources.push(found.item as ExportedSource);
  else draft.profiles.push(found.item as DrawerProfile);
}

export interface DrawerHistoryEntry {
  id: number;
  version: number;
  logical_clock: number;
  replaced_at: number;
  expires_at: number;
  bytes: number;
}

export interface LoadedDrawer {
  device: AccountDevice;
  version: number;
  logical_clock: number;
  updated_at: number;
  payload: DrawerPayload | null;
  error?: string;
}

export interface PanelSession {
  relayUrl: string;
  accountId: string;
  writeToken: string;
  dekB64: string;
  username: string;
  envelope: AccountEnvelope;
  accountVersion: number;
  index: AccountIndex;
  drawers: Record<string, LoadedDrawer>;
  maxSeenClocks: Record<string, number>;
}

export interface WasmCore {
  account_password_strength(password: string, username?: string): string;
  account_normalize_username(username: string): string;
  account_derive_auth(username: string, password: string): string;
  account_derive_recovery(code: string): string;
  account_create_bundle(username: string, password: string, deviceId: string, deviceName: string, nowSecs: number): string;
  account_unlock_password(username: string, password: string, envelopeJson: string): string;
  account_unlock_recovery(code: string, envelopeJson: string): string;
  account_rewrap_password(envelopeJson: string, dekB64: string, newUsername: string, newPassword: string): string;
  account_rotate_recovery(envelopeJson: string, dekB64: string): string;
  account_seal_index(envelopeJson: string, dekB64: string, indexJson: string): string;
  account_tv_bind_device(envelopeJson: string, dekB64: string, deviceId: string, deviceName: string, nowSecs: number, pin: string): string;
  account_seal_drawer(dekB64: string, drawerId: string, payloadJson: string): string;
  account_open_drawer(dekB64: string, drawerId: string, blobB64: string): string;
  account_transfer_drawer(targetJson: string, sourceJson: string, scopeJson: string, nowSecs: number): string;
  account_send_source_to_drawer(targetJson: string, sourceExportJson: string, nowSecs: number): string;
}

export function configuredRelayUrl(): string {
  return String(import.meta.env.VITE_RELAY_URL || '').trim().replace(/\/+$/, '');
}

function relayEndpoint(base: string, path: string): string {
  return base.replace(/\/+$/, '') + '/backup/' + path.replace(/^\/+/, '');
}

export function bytesToB64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x4000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x4000));
  }
  return btoa(bin);
}

export function b64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

const PANEL_FETCH_TIMEOUT_MS = 15000;
const PANEL_CLOCKS_STORAGE_PREFIX = 'tarsio:painel:max_clocks:';

function readPersistedClocks(accountId: string): Record<string, number> {
  try {
    if (typeof localStorage === 'undefined' || !accountId) return {};
    const raw = localStorage.getItem(PANEL_CLOCKS_STORAGE_PREFIX + accountId);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object') return {};
    const out: Record<string, number> = {};
    for (const [k, v] of Object.entries(parsed)) {
      if (typeof v === 'number' && Number.isFinite(v) && v >= 0) out[k] = v;
    }
    return out;
  } catch {
    return {};
  }
}

function savePersistedClocks(accountId: string, clocks: Record<string, number>): void {
  try {
    if (typeof localStorage === 'undefined' || !accountId) return;
    localStorage.setItem(PANEL_CLOCKS_STORAGE_PREFIX + accountId, JSON.stringify(clocks));
  } catch {
    /* ignore storage quota/privacy mode */
  }
}

function clearPersistedClocks(accountId: string): void {
  try {
    if (typeof localStorage === 'undefined' || !accountId) return;
    localStorage.removeItem(PANEL_CLOCKS_STORAGE_PREFIX + accountId);
  } catch {
    /* ignore */
  }
}

function mapStatusErr(status: number): Error {
  if (status === 404 || status === 401 || status === 403) return new Error('auth.invalid_cred');
  if (status === 429) return new Error('auth.rate_limit');
  if (status === 409) return new Error('account.conflict');
  if (status === 413) return new Error('account.too_large');
  if (status === 507) return new Error('account.storage_full');
  return new Error(`HTTP ${status}`);
}

async function fetchWithTimeout(url: string, init: RequestInit): Promise<Response> {
  const ctrl = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      fetch(url, { ...init, signal: ctrl.signal }),
      new Promise<Response>((_, reject) => {
        timer = setTimeout(() => {
          ctrl.abort();
          reject(new Error('account.timeout'));
        }, PANEL_FETCH_TIMEOUT_MS);
      }),
    ]);
  } catch (e) {
    if (e instanceof Error && e.message === 'account.timeout') throw e;
    if (e instanceof Error && e.name === 'AbortError') throw new Error('account.timeout');
    throw e;
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

const INDEX_PROBE_ID = '~probe';

/**
 * Lê o índice de aparelhos com a chave já aberta. O núcleo só devolve o índice ao vincular um aparelho,
 * então vincula um aparelho provisório apenas na memória e o descarta: nada é enviado ao servidor.
 */
function openIndex(wasm: WasmCore, envelope: AccountEnvelope, dekB64: string): AccountIndex {
  const bound = JSON.parse(
    wasm.account_tv_bind_device(JSON.stringify(envelope), dekB64, INDEX_PROBE_ID, INDEX_PROBE_ID, 0, '')
  ) as { index: AccountIndex };
  return { v: bound.index.v, devices: bound.index.devices.filter((d) => d.id !== INDEX_PROBE_ID) };
}

/** Abre a sessão a partir do que foi guardado neste navegador (sem a senha). */
export async function restorePanelSession(
  wasm: WasmCore,
  relayUrl: string,
  saved: { accountId: string; writeToken: string; dekB64: string; username: string }
): Promise<PanelSession> {
  const remote = await fetchAccount(relayUrl, saved.accountId, saved.writeToken);
  const session: PanelSession = {
    relayUrl,
    accountId: saved.accountId,
    writeToken: saved.writeToken,
    dekB64: saved.dekB64,
    username: saved.username,
    envelope: remote.envelope,
    accountVersion: remote.version,
    index: openIndex(wasm, remote.envelope, saved.dekB64),
    drawers: {},
    maxSeenClocks: readPersistedClocks(saved.accountId),
  };
  await refreshAllDrawers(wasm, session, remote.drawers);
  return session;
}

/**
 * Recarrega o índice (as TVs podem ter entrado desde o login) e o conteúdo de cada aparelho. Índice e conteúdo só
 * são trocados juntos, no fim: uma falha no meio deixa a sessão como estava.
 */
export async function refreshPanelSession(wasm: WasmCore, session: PanelSession): Promise<void> {
  const remote = await fetchAccount(session.relayUrl, session.accountId, session.writeToken);
  const index = openIndex(wasm, remote.envelope, session.dekB64);
  const loaded = await loadDrawers(wasm, session, index, remote.drawers);
  Object.assign(session, { envelope: remote.envelope, accountVersion: remote.version, index }, loaded);
  savePersistedClocks(session.accountId, session.maxSeenClocks);
  await purgeOrphanDrawers(wasm, session, remote.drawers);
}

/**
 * Conclui remoções que ficaram pela metade: conteúdo de aparelho que já não está no índice. Antes de apagar, lê o
 * índice de novo, porque uma TV entra no índice antes de gravar e pode ter acabado de chegar. Falhas não atrapalham
 * o carregamento; a próxima leitura da conta tenta outra vez.
 */
async function purgeOrphanDrawers(wasm: WasmCore, session: PanelSession, drawersMeta: DrawerMeta[]): Promise<void> {
  const listed = new Set(session.index.devices.map((d) => d.id));
  const suspects = drawersMeta.filter((d) => !listed.has(d.drawer_id));
  if (!suspects.length) return;
  try {
    const remote = await fetchAccount(session.relayUrl, session.accountId, session.writeToken);
    const current = new Set(openIndex(wasm, remote.envelope, session.dekB64).devices.map((d) => d.id));
    for (const { drawer_id } of suspects) {
      if (!current.has(drawer_id)) await deleteDrawer(session, drawer_id);
    }
  } catch {
    /* fica para a próxima */
  }
}

async function deleteDrawer(session: PanelSession, drawerId: string): Promise<boolean> {
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/${drawerId}`), {
    method: 'DELETE',
    headers: { Authorization: `Bearer ${session.writeToken}` },
  }).catch(() => null);
  return Boolean(res && (res.ok || res.status === 404));
}

/** Conteúdo que não foi lido não pode ser editado: gravar por cima apagaria o que está na TV. */
export function isUnreadable(session: PanelSession, drawerId: string): boolean {
  const drawer = session.drawers[drawerId];
  return !drawer || (!drawer.payload && drawer.version > 0);
}

async function putIndex(wasm: WasmCore, session: PanelSession, nextIndex: AccountIndex): Promise<void> {
  const nextEnvJson = wasm.account_seal_index(JSON.stringify(session.envelope), session.dekB64, JSON.stringify(nextIndex));
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, session.accountId), {
    method: 'PUT',
    headers: { Authorization: `Bearer ${session.writeToken}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ envelope: nextEnvJson, expected_version: session.accountVersion }),
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const ok = (await res.json()) as { version: number };
  session.accountVersion = ok.version;
  session.envelope = JSON.parse(nextEnvJson) as AccountEnvelope;
  session.index = nextIndex;
}

/**
 * Prepara um aparelho antes de a TV existir. `last_sync_at = 0` marca que nenhuma TV o escolheu ainda;
 * a TV grava a própria data ao escolher o nome na lista.
 */
export async function addTvDevice(wasm: WasmCore, session: PanelSession, name: string): Promise<AccountDevice> {
  const clean = name.trim();
  if (!clean) throw new Error('tv.name_required');
  await refreshPanelSession(wasm, session);
  if (session.index.devices.some((d) => d.name.trim().toLowerCase() === clean.toLowerCase())) {
    throw new Error('tv.name_taken');
  }
  const now = Math.floor(Date.now() / 1000);
  // O núcleo gera o identificador no mesmo formato dos aparelhos criados pela TV.
  const bound = JSON.parse(
    wasm.account_tv_bind_device(JSON.stringify(session.envelope), session.dekB64, '', clean, now, '')
  ) as { device_id: string };
  const device: AccountDevice = { id: bound.device_id, name: clean, created_at: now, last_sync_at: 0 };
  await putIndex(wasm, session, { v: 1, devices: [...session.index.devices, device] });
  session.drawers[device.id] = { device, version: 0, logical_clock: 0, updated_at: 0, payload: null };
  return device;
}

async function fetchAccount(relayUrl: string, id: string, token: string): Promise<{
  envelope: AccountEnvelope;
  version: number;
  drawers: { drawer_id: string; version: number; logical_clock: number; updated_at: number }[];
}> {
  const res = await fetchWithTimeout(relayEndpoint(relayUrl, id), {
    method: 'GET',
    headers: { Authorization: `Bearer ${token}` },
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const raw = (await res.json()) as {
    envelope: string;
    version: number;
    drawers?: { drawer_id: string; version: number; logical_clock: number; updated_at: number }[];
  };
  const envelope = typeof raw.envelope === 'string'
    ? (JSON.parse(raw.envelope) as AccountEnvelope)
    : (raw.envelope as unknown as AccountEnvelope);
  return {
    envelope,
    version: Number(raw.version || 1),
    drawers: Array.isArray(raw.drawers) ? raw.drawers : [],
  };
}

export async function createAccountFromPanel(
  wasm: WasmCore,
  relayUrl: string,
  username: string,
  password: string
): Promise<{ recoveryCode: string; session: PanelSession }> {
  const now = Math.floor(Date.now() / 1000);
  const bundle = JSON.parse(wasm.account_create_bundle(username, password, '', '', now)) as {
    account_id: string;
    write_token: string;
    recovery_code: string;
    recovery_id: string;
    recovery_token: string;
    envelope: AccountEnvelope;
    index: AccountIndex;
    dek_b64: string;
  };
  const res = await fetchWithTimeout(relayEndpoint(relayUrl, bundle.account_id), {
    method: 'PUT',
    headers: {
      Authorization: `Bearer ${bundle.write_token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      recovery_id: bundle.recovery_id,
      recovery_token: bundle.recovery_token,
      envelope: JSON.stringify(bundle.envelope),
    }),
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const norm = wasm.account_normalize_username(username);
  return {
    recoveryCode: bundle.recovery_code,
    session: {
      relayUrl,
      accountId: bundle.account_id,
      writeToken: bundle.write_token,
      dekB64: bundle.dek_b64,
      username: norm,
      envelope: bundle.envelope,
      accountVersion: 1,
      index: bundle.index,
      drawers: {},
      maxSeenClocks: readPersistedClocks(bundle.account_id),
    },
  };
}

export async function signInPanel(
  wasm: WasmCore,
  relayUrl: string,
  username: string,
  password: string
): Promise<PanelSession> {
  const auth = JSON.parse(wasm.account_derive_auth(username, password)) as { account_id: string; write_token: string };
  const remote = await fetchAccount(relayUrl, auth.account_id, auth.write_token);
  const unlocked = JSON.parse(wasm.account_unlock_password(username, password, JSON.stringify(remote.envelope))) as {
    dek_b64: string;
    index: AccountIndex;
  };
  const norm = wasm.account_normalize_username(username);
  const session: PanelSession = {
    relayUrl,
    accountId: auth.account_id,
    writeToken: auth.write_token,
    dekB64: unlocked.dek_b64,
    username: norm,
    envelope: remote.envelope,
    accountVersion: remote.version,
    index: unlocked.index,
    drawers: {},
    maxSeenClocks: readPersistedClocks(auth.account_id),
  };
  await refreshAllDrawers(wasm, session, remote.drawers);
  return session;
}

export async function recoverPanelAccount(
  wasm: WasmCore,
  relayUrl: string,
  recoveryCode: string,
  newUsername: string,
  newPassword: string
): Promise<PanelSession> {
  const rec = JSON.parse(wasm.account_derive_recovery(recoveryCode)) as { recovery_id: string; recovery_token: string };
  const remote = await fetchAccount(relayUrl, rec.recovery_id, rec.recovery_token);
  const unlocked = JSON.parse(wasm.account_unlock_recovery(recoveryCode, JSON.stringify(remote.envelope))) as {
    dek_b64: string;
    index: AccountIndex;
  };
  const rewrapped = JSON.parse(
    wasm.account_rewrap_password(JSON.stringify(remote.envelope), unlocked.dek_b64, newUsername, newPassword)
  ) as { new_account_id: string; new_write_token: string; envelope: AccountEnvelope };

  const rotRes = await fetchWithTimeout(relayEndpoint(relayUrl, `${rec.recovery_id}/rotate`), {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${rec.recovery_token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      new_id: rewrapped.new_account_id,
      new_token: rewrapped.new_write_token,
      envelope: JSON.stringify(rewrapped.envelope),
      expected_version: remote.version,
    }),
  });
  if (!rotRes.ok) throw mapStatusErr(rotRes.status);
  const norm = wasm.account_normalize_username(newUsername);
  const nextRemote = await fetchAccount(relayUrl, rewrapped.new_account_id, rewrapped.new_write_token);
  const session: PanelSession = {
    relayUrl,
    accountId: rewrapped.new_account_id,
    writeToken: rewrapped.new_write_token,
    dekB64: unlocked.dek_b64,
    username: norm,
    envelope: nextRemote.envelope,
    accountVersion: nextRemote.version,
    index: unlocked.index,
    drawers: {},
    maxSeenClocks: readPersistedClocks(rewrapped.new_account_id),
  };
  await refreshAllDrawers(wasm, session, nextRemote.drawers);
  return session;
}

type DrawerMeta = { drawer_id: string; version: number; logical_clock: number; updated_at: number };

/** Lê o conteúdo de cada aparelho sem mexer na sessão. A falha de um aparelho só o marca como ilegível. */
async function loadDrawers(
  wasm: WasmCore,
  session: PanelSession,
  index: AccountIndex,
  drawersMeta: DrawerMeta[]
): Promise<{ drawers: Record<string, LoadedDrawer>; maxSeenClocks: Record<string, number> }> {
  const maxSeenClocks = { ...session.maxSeenClocks };
  for (const [k, v] of Object.entries(readPersistedClocks(session.accountId))) {
    maxSeenClocks[k] = Math.max(maxSeenClocks[k] || 0, v);
  }
  const metaMap = new Map(drawersMeta.map((d) => [d.drawer_id, d]));
  const drawers: Record<string, LoadedDrawer> = {};
  for (const dev of index.devices) {
    const m = metaMap.get(dev.id);
    if (!m) {
      drawers[dev.id] = { device: dev, version: 0, logical_clock: 0, updated_at: 0, payload: null };
      continue;
    }
    try {
      const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/${dev.id}`), {
        method: 'GET',
        headers: { Authorization: `Bearer ${session.writeToken}` },
      });
      if (!res.ok) throw mapStatusErr(res.status);
      const blobB64 = bytesToB64(new Uint8Array(await res.arrayBuffer()));
      const payload = JSON.parse(wasm.account_open_drawer(session.dekB64, dev.id, blobB64)) as DrawerPayload;
      // o núcleo omite a lista vazia de perfis
      payload.profiles = payload.profiles || [];
      const remoteClock = Number(res.headers.get('X-Drawer-Clock') || payload.logical_clock);
      const prevMax = maxSeenClocks[dev.id] || 0;
      if (remoteClock < prevMax || payload.logical_clock < prevMax) throw new Error('account.rollback');
      maxSeenClocks[dev.id] = Math.max(prevMax, remoteClock);
      drawers[dev.id] = {
        device: dev,
        version: Number(res.headers.get('X-Drawer-Version') || m.version),
        logical_clock: remoteClock,
        updated_at: Number(res.headers.get('X-Drawer-Updated') || payload.updated_at),
        payload,
      };
    } catch (e) {
      drawers[dev.id] = {
        device: dev,
        version: m.version,
        logical_clock: m.logical_clock,
        updated_at: m.updated_at,
        payload: null,
        error: e instanceof Error ? e.message : String(e),
      };
    }
  }
  return { drawers, maxSeenClocks };
}

export async function refreshAllDrawers(
  wasm: WasmCore,
  session: PanelSession,
  remoteMeta?: DrawerMeta[]
): Promise<void> {
  if (!remoteMeta) return refreshPanelSession(wasm, session);
  Object.assign(session, await loadDrawers(wasm, session, session.index, remoteMeta));
  savePersistedClocks(session.accountId, session.maxSeenClocks);
  await purgeOrphanDrawers(wasm, session, remoteMeta);
}

/**
 * Confere no servidor, logo antes de gravar, que o aparelho continua como foi lido (uma TV pode ter acabado de
 * entrar, ou outra aba ter gravado). Protege também enquanto o servidor não recusar toda versão velha.
 */
async function assertUnchanged(wasm: WasmCore, session: PanelSession, drawerId: string, version: number): Promise<void> {
  const seen = session.index.devices.find((d) => d.id === drawerId)?.last_sync_at;
  const remote = await fetchAccount(session.relayUrl, session.accountId, session.writeToken);
  const listed = openIndex(wasm, remote.envelope, session.dekB64).devices.find((d) => d.id === drawerId);
  const current = remote.drawers.find((d) => d.drawer_id === drawerId)?.version || 0;
  // a TV pode ter acabado de sincronizar: o que se decidiu com "nunca sincronizou" deixa de valer
  if (!listed || current !== version || listed.last_sync_at !== seen) throw new Error('account.conflict');
}

export async function saveDrawerPayload(
  wasm: WasmCore,
  session: PanelSession,
  drawerId: string,
  payload: DrawerPayload,
  opts: { reread?: boolean; replaceUnreadable?: boolean } = {}
): Promise<LoadedDrawer> {
  const cur = session.drawers[drawerId];
  if (!cur || (isUnreadable(session, drawerId) && !opts.replaceUnreadable)) throw new Error('tv.unreadable');
  const waiting = session.index.devices.find((d) => d.id === drawerId)?.last_sync_at === 0;
  if (waiting || opts.reread) await assertUnchanged(wasm, session, drawerId, cur.version);
  const baseVersion = cur.version;
  // a data do servidor, quando este computador está atrasado em relação a ela
  const now = Math.max(Math.floor(Date.now() / 1000), cur.updated_at || 0);
  // O relógio segue só o do próprio destino: o que veio de outra TV ou de uma versão antiga não conta.
  const nextClock = Math.max((cur.logical_clock || 0) + 1, (session.maxSeenClocks[drawerId] || 0) + 1);
  const nextPayload: DrawerPayload = {
    ...payload,
    config: {
      ...payload.config,
      version: payload.config.version || 1,
      sources: payload.config.sources.map((s) => ({
        ...s,
        username: s.username ?? null,
        user_agent: s.user_agent ?? null,
        refresh_hours: s.refresh_hours ?? null,
        secret_required: Boolean(s.secret_required),
      })),
    },
    logical_clock: nextClock,
    updated_at: now,
  };
  const blobB64 = wasm.account_seal_drawer(session.dekB64, drawerId, JSON.stringify(nextPayload));
  const bytes = b64ToBytes(blobB64);
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/${drawerId}`), {
    method: 'PUT',
    headers: {
      Authorization: `Bearer ${session.writeToken}`,
      'Content-Type': 'application/octet-stream',
      'X-Base-Version': String(baseVersion),
      'X-Logical-Clock': String(nextPayload.logical_clock),
    },
    body: bytes as unknown as BodyInit,
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const ok = (await res.json()) as { version: number; logical_clock: number; updated_at: number };
  const updated: LoadedDrawer = {
    device: cur.device,
    version: ok.version,
    logical_clock: ok.logical_clock,
    updated_at: ok.updated_at,
    payload: nextPayload,
  };
  session.drawers[drawerId] = updated;
  session.maxSeenClocks[drawerId] = Math.max(session.maxSeenClocks[drawerId] || 0, ok.logical_clock);
  savePersistedClocks(session.accountId, session.maxSeenClocks);
  return updated;
}

/**
 * Conteúdo inicial de um aparelho em que nenhuma TV gravou ainda. O idioma fica vazio de propósito: sem ele a TV
 * aplicaria o padrão (português) por cima do idioma que a pessoa escolheu nela.
 */
export function emptyDrawer(deviceId: string, deviceName: string, now: number): DrawerPayload {
  return {
    v: 1,
    device_id: deviceId,
    device_name: deviceName,
    logical_clock: 1,
    updated_at: now,
    config: { version: 1, sources: [], preferences: { ui_language: '' } },
    profiles: [],
  };
}

export async function transferBetweenTvs(
  wasm: WasmCore,
  session: PanelSession,
  targetId: string,
  sourceId: string,
  scope:
    | { mode: 'full' }
    | { mode: 'sources'; source_ids?: string[] }
    | { mode: 'profiles' }
    | { mode: 'profile_favorites'; profile_name: string }
): Promise<LoadedDrawer & { skipped: string[] }> {
  const src = session.drawers[sourceId]?.payload;
  if (!src) throw new Error('tv.unreadable');
  const dev = session.index.devices.find((d) => d.id === targetId);
  const tgt = session.drawers[targetId]?.payload || emptyDrawer(targetId, dev?.name || targetId, Math.floor(Date.now() / 1000));
  const now = Math.floor(Date.now() / 1000);
  // A cópia é um pedido da pessoa: perfil sem favoritos na origem deixa o destino sem favoritos (sem a marca,
  // lista vazia significa "sem informação").
  const from = { ...src, profiles: (src.profiles || []).map((p) => (p.favorites?.length ? p : { ...p, favorites_cleared: true })) };
  const merged = JSON.parse(
    wasm.account_transfer_drawer(JSON.stringify(tgt), JSON.stringify(from), JSON.stringify(scope), now)
  ) as DrawerPayload;
  const saved = await saveDrawerPayload(wasm, session, targetId, merged, { reread: true });
  return { ...saved, skipped: deletedAtTarget(tgt, from, scope) };
}

/** Nomes do que a cópia pediu e ficou de fora por ter sido apagado no destino. */
function deletedAtTarget(
  target: DrawerPayload,
  source: DrawerPayload,
  scope: { mode: string; source_ids?: string[]; profile_name?: string }
): string[] {
  const marks = target.deletions || [];
  const lists = scope.mode === 'full' || scope.mode === 'sources'
    ? source.config.sources.filter((s) => !scope.source_ids || scope.source_ids.includes(s.id))
    : [];
  const wanted = scope.profile_name?.trim().toLowerCase();
  const profiles = scope.mode === 'sources'
    ? []
    : source.profiles.filter((p) => wanted === undefined || p.name.trim().toLowerCase() === wanted);
  return [
    ...lists.filter((s) => marks.some((m) => isMarked(m, 'source', s))),
    ...profiles.filter((p) => marks.some((m) => isMarked(m, 'profile', p))),
  ].map((item) => item.name);
}

/** Envia uma lista a várias TVs; a falha de uma não interrompe as outras. Repetir com o mesmo id não duplica. */
export async function broadcastSourceToTvs(
  wasm: WasmCore,
  session: PanelSession,
  source: ExportedSource,
  targetIds: string[],
  keepGoing: () => boolean = () => true
): Promise<{ sent: string[]; failed: { id: string; error: Error }[] }> {
  const now = Math.floor(Date.now() / 1000);
  const sent: string[] = [];
  const failed: { id: string; error: Error }[] = [];
  for (const id of targetIds) {
    if (!keepGoing()) break;
    try {
      const dev = session.index.devices.find((d) => d.id === id);
      const tgt = session.drawers[id]?.payload || emptyDrawer(id, dev?.name || id, now);
      const next = JSON.parse(
        wasm.account_send_source_to_drawer(JSON.stringify(tgt), JSON.stringify(source), now)
      ) as DrawerPayload;
      await saveDrawerPayload(wasm, session, id, next);
      sent.push(id);
    } catch (e) {
      failed.push({ id, error: e instanceof Error ? e : new Error(String(e)) });
    }
  }
  return { sent, failed };
}

export async function fetchDrawerHistory(
  session: PanelSession,
  drawerId: string
): Promise<DrawerHistoryEntry[]> {
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/${drawerId}/history`), {
    method: 'GET',
    headers: { Authorization: `Bearer ${session.writeToken}` },
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const data = (await res.json()) as { items?: DrawerHistoryEntry[] };
  return Array.isArray(data.items) ? data.items : [];
}

/** Baixa e decifra uma versão anterior, sem gravar nada. */
export async function fetchDrawerVersion(
  wasm: WasmCore,
  session: PanelSession,
  drawerId: string,
  historyId: number
): Promise<DrawerPayload> {
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/${drawerId}/history/${historyId}`), {
    method: 'GET',
    headers: { Authorization: `Bearer ${session.writeToken}` },
  });
  if (!res.ok) throw mapStatusErr(res.status);
  const blobB64 = bytesToB64(new Uint8Array(await res.arrayBuffer()));
  return JSON.parse(wasm.account_open_drawer(session.dekB64, drawerId, blobB64)) as DrawerPayload;
}

export async function restoreDrawerHistoryVersion(
  wasm: WasmCore,
  session: PanelSession,
  drawerId: string,
  historyId: number,
  loaded?: DrawerPayload
): Promise<LoadedDrawer> {
  const oldPayload = loaded ?? (await fetchDrawerVersion(wasm, session, drawerId, historyId));
  // Restaurar é pedido explícito e serve justamente para recuperar um conteúdo que não abre.
  return await saveDrawerPayload(wasm, session, drawerId, oldPayload, { replaceUnreadable: true });
}

export async function removeTvDevice(
  wasm: WasmCore,
  session: PanelSession,
  deviceId: string
): Promise<void> {
  // Primeiro o índice: se ele não puder ser gravado, o conteúdo da TV continua inteiro.
  await putIndex(wasm, session, { v: 1, devices: session.index.devices.filter((d) => d.id !== deviceId) });
  delete session.drawers[deviceId];
  delete session.maxSeenClocks[deviceId];
  savePersistedClocks(session.accountId, session.maxSeenClocks);
  if (!(await deleteDrawer(session, deviceId))) throw new Error('tv.remove_partial');
}

export async function changePanelPassword(
  wasm: WasmCore,
  session: PanelSession,
  newPassword: string
): Promise<void> {
  const rewrapped = JSON.parse(
    wasm.account_rewrap_password(JSON.stringify(session.envelope), session.dekB64, session.username, newPassword)
  ) as { new_account_id: string; new_write_token: string; envelope: AccountEnvelope };

  const rotRes = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/rotate`), {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${session.writeToken}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      new_id: rewrapped.new_account_id,
      new_token: rewrapped.new_write_token,
      envelope: JSON.stringify(rewrapped.envelope),
      // O índice deste envelope é o que a sessão leu: se uma TV entrou depois, não pode ser trocado por ele.
      expected_version: session.accountVersion,
    }),
  });
  if (!rotRes.ok) throw mapStatusErr(rotRes.status);
  const rotVersion = ((await rotRes.json()) as { version: number }).version;
  const oldId = session.accountId;
  session.accountId = rewrapped.new_account_id;
  session.writeToken = rewrapped.new_write_token;
  session.envelope = rewrapped.envelope;
  session.accountVersion = rotVersion;
  clearPersistedClocks(oldId);
  savePersistedClocks(session.accountId, session.maxSeenClocks);
}

export async function rotateRecoveryCodePanel(
  wasm: WasmCore,
  session: PanelSession
): Promise<{ recoveryCode: string }> {
  const rotated = JSON.parse(
    wasm.account_rotate_recovery(JSON.stringify(session.envelope), session.dekB64)
  ) as {
    recovery_code: string;
    new_recovery_id: string;
    new_recovery_token: string;
    envelope: AccountEnvelope;
  };
  const rotRes = await fetchWithTimeout(relayEndpoint(session.relayUrl, `${session.accountId}/rotate`), {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${session.writeToken}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      new_id: session.accountId,
      new_token: session.writeToken,
      new_recovery_id: rotated.new_recovery_id,
      new_recovery_token: rotated.new_recovery_token,
      envelope: JSON.stringify(rotated.envelope),
      expected_version: session.accountVersion,
    }),
  });
  if (!rotRes.ok) throw mapStatusErr(rotRes.status);
  session.envelope = rotated.envelope;
  session.accountVersion = ((await rotRes.json()) as { version: number }).version;
  return { recoveryCode: rotated.recovery_code };
}

export function buildOwnDataExport(session: PanelSession): string {
  const drawers: Record<string, DrawerPayload | null> = {};
  for (const [id, d] of Object.entries(session.drawers)) {
    drawers[id] = d.payload;
  }
  return JSON.stringify(
    {
      exported_at: new Date().toISOString(),
      username: session.username,
      account_id: session.accountId,
      devices: session.index.devices,
      drawers,
    },
    null,
    2
  );
}

export async function deleteAccountFromPanel(session: PanelSession): Promise<void> {
  const res = await fetchWithTimeout(relayEndpoint(session.relayUrl, session.accountId), {
    method: 'DELETE',
    headers: { Authorization: `Bearer ${session.writeToken}` },
  });
  if (!res.ok) throw mapStatusErr(res.status);
  clearPersistedClocks(session.accountId);
}
