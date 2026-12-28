// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import {
  ACCOUNT_SESSION_SECRET_KEY,
  applyConfirmedDrawer,
  changeTvAccountPassword,
  cleanSecretsForDrawer,
  createTvAccount,
  evaluateAccountPassword,
  finishTvSignInDevice,
  isFreshTv,
  syncErrorKey,
  registerTvAsNewDevice,
  hasAccountSession,
  markAccountDirty,
  readAccountInfo,
  recoverTvAccountByCode,
  renameTvAccountDevice,
  rotateTvRecoveryCode,
  signOutTvAccount,
  syncTvAccountNow,
  unlockTvAccountPassword,
} from '../src/core/account';
import { allowRelayMessage, relayAccount } from '../src/core/relay';
import { MemoryKV, Store, type Secrets } from '../src/core/storage';
import { setLang, tr } from '../src/ui/strings';
import { defaultDeviceName, deviceLabel } from '../src/ui/screens/settings';
import type { EngineApi } from '../src/types';

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

function makeEngine(): EngineApi {
  return new WasmEngine() as unknown as EngineApi;
}

function makeFakeRelayServer() {
  const accounts = new Map<string, { id: string; recovery_id: string; token: string; recovery_token: string; envelope: string; version: number }>();
  const drawers = new Map<string, { bytes: Uint8Array; version: number; logical_clock: number; updated_at: number }>();

  const authOf = (h: HeadersInit | undefined): string => {
    const rec = h as Record<string, string> | undefined;
    const raw = rec?.Authorization || rec?.authorization || '';
    return raw.replace(/^Bearer\s+/i, '').trim();
  };

  // Permite simular outra gravação logo antes de um PUT de gaveta.
  const hooks: { beforeDrawerPut?: () => void } = {};

  const fetchMock = vi.fn(async (urlStr: string, init?: RequestInit): Promise<Response> => {
    const u = new URL(urlStr);
    const m = /^\/backup\/([^/]+)(?:\/([^/]+)(?:\/(history))?)?$/.exec(u.pathname);
    if (!m) return new Response('not found', { status: 404 });
    const [, id1, id2] = m;
    const method = (init?.method || 'GET').toUpperCase();
    const tok = authOf(init?.headers);

    if (id2 === 'rotate' && method === 'POST') {
      const body = JSON.parse(String(init?.body || '{}')) as {
        new_id: string;
        new_token: string;
        new_recovery_id?: string;
        new_recovery_token?: string;
        envelope: string;
      };
      let found: (typeof accounts extends Map<string, infer V> ? V : never) | undefined;
      for (const a of accounts.values()) {
        if ((a.id === id1 && a.token === tok) || (a.recovery_id === id1 && a.recovery_token === tok)) {
          found = a;
          break;
        }
      }
      if (!found) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
      const oldId = found.id;
      accounts.delete(oldId);
      found.id = body.new_id;
      found.token = body.new_token;
      if (body.new_recovery_id && body.new_recovery_token) {
        found.recovery_id = body.new_recovery_id;
        found.recovery_token = body.new_recovery_token;
      }
      found.envelope = body.envelope;
      found.version += 1;
      accounts.set(found.id, found);
      for (const [dk, dv] of [...drawers.entries()]) {
        if (dk.startsWith(`${oldId}:`)) {
          drawers.delete(dk);
          drawers.set(`${found.id}:${dk.split(':')[1]}`, dv);
        }
      }
      return new Response(JSON.stringify({ ok: true, id: found.id, version: found.version }), { status: 200 });
    }

    if (!id2) {
      const a = accounts.get(id1);
      if (method === 'GET') {
        if (!a || a.token !== tok) {
          // Também aceita recovery_id + recovery_token na leitura
          const byRec = [...accounts.values()].find((x) => x.recovery_id === id1 && x.recovery_token === tok);
          if (!byRec) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
          return new Response(JSON.stringify({ envelope: byRec.envelope, version: byRec.version, updated_at: 1000, expires_at: 9999999, drawers: [] }), { status: 200 });
        }
        const ds = [...drawers.entries()]
          .filter(([k]) => k.startsWith(`${id1}:`))
          .map(([k, v]) => ({ drawer_id: k.split(':')[1], bytes: v.bytes.byteLength, version: v.version, logical_clock: v.logical_clock, updated_at: v.updated_at }));
        return new Response(JSON.stringify({ envelope: a.envelope, version: a.version, updated_at: 1000, expires_at: 9999999, drawers: ds }), { status: 200 });
      }
      if (method === 'PUT') {
        const body = JSON.parse(String(init?.body || '{}')) as { envelope: string; recovery_id?: string; recovery_token?: string };
        if (!a) {
          accounts.set(id1, {
            id: id1,
            recovery_id: body.recovery_id || '',
            token: tok,
            recovery_token: body.recovery_token || '',
            envelope: body.envelope,
            version: 1,
          });
          return new Response(JSON.stringify({ ok: true, version: 1, updated_at: 1000 }), { status: 200 });
        }
        if (a.token !== tok) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        a.envelope = body.envelope;
        a.version += 1;
        return new Response(JSON.stringify({ ok: true, version: a.version, updated_at: 1001 }), { status: 200 });
      }
    } else {
      const a = accounts.get(id1);
      if (!a || a.token !== tok) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
      const dk = `${id1}:${id2}`;
      if (method === 'GET') {
        const d = drawers.get(dk);
        if (!d) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        return new Response(d.bytes as unknown as BodyInit, {
          status: 200,
          headers: {
            'X-Drawer-Version': String(d.version),
            'X-Drawer-Clock': String(d.logical_clock),
            'X-Drawer-Updated': String(d.updated_at),
          },
        });
      }
      if (method === 'PUT') {
        const h = init?.headers as Record<string, string>;
        const baseVer = Number(h['X-Base-Version'] || 0);
        const clock = Number(h['X-Logical-Clock'] || 1);
        hooks.beforeDrawerPut?.();
        const cur = drawers.get(dk);
        // Mesma regra do servidor: a base tem de ser a versão atual, qualquer que seja o relógio.
        if (baseVer !== (cur ? cur.version : 0)) {
          return new Response(JSON.stringify({ error: 'conflict', server_version: cur?.version || 0, server_clock: cur?.logical_clock || 0 }), { status: 409 });
        }
        const bytes = new Uint8Array(init?.body as Uint8Array);
        const nextVer = cur ? cur.version + 1 : 1;
        drawers.set(dk, { bytes, version: nextVer, logical_clock: clock, updated_at: 1005 });
        return new Response(JSON.stringify({ ok: true, version: nextVer, logical_clock: clock, updated_at: 1005 }), { status: 200 });
      }
      if (method === 'DELETE') {
        drawers.delete(dk);
        return new Response(JSON.stringify({ ok: true }), { status: 200 });
      }
    }
    return new Response(JSON.stringify({ error: 'bad request' }), { status: 400 });
  });

  return { fetchMock, accounts, drawers, hooks };
}

beforeEach(() => {
  setLang('pt-BR');
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('Conta Tarsio zero-knowledge client (TV)', () => {
  it('enforces strong password rules and relay permissions', () => {
    const raw = makeEngine();
    expect(evaluateAccountPassword(raw, '123456', 'maria').accepted).toBe(false);
    expect(evaluateAccountPassword(raw, 'rio azul pedra vento', 'maria').accepted).toBe(true);

    expect(allowRelayMessage(true, 'settings', false, 'account')).toBe(false);
    expect(allowRelayMessage(false, 'settings', false, 'account')).toBe(true);
    expect(relayAccount({ type: 'account', op: 'create', username: ' ana ', password: 'p', deviceName: 'Sala' })).toEqual({
      op: 'create',
      username: 'ana',
      password: 'p',
      deviceName: 'Sala',
    });
    expect(relayAccount({ type: 'account', op: 'unknown', username: 'ana', password: 'p' })).toBeNull();
  });

  it('creates account, stores keys only in secrets vault, syncs, detects conflict discard, changes password and recovers', async () => {
    const srv = makeFakeRelayServer();
    vi.stubGlobal('fetch', srv.fetchMock);

    const raw1 = makeEngine();
    raw1.dispatch(JSON.stringify({
      type: 'add_source',
      source: { id: 's1', name: 'Sala IPTV', kind: 'xtream', url: 'http://xt.invalid', username: 'u', secret_ref: 'src:s1', user_agent: null, refresh_hours: 24 },
    }));
    const kv1 = new MemoryKV();
    const store1 = new Store(kv1);
    store1.save('secrets', { 'src:s1': 'senha-xt', [ACCOUNT_SESSION_SECRET_KEY]: '' } as Secrets);

    const created = await createTvAccount(raw1, store1, 'https://relay.invalid', 'Carlos.Dias', 'casa verde lago frio', 'Sala', '{}', '');
    expect(hasAccountSession(raw1, store1)).toBe(true);
    expect(created.recovery_code.length).toBeGreaterThan(20);
    // Credenciais ficam em `secrets`, nunca expostas fora dele
    expect(Object.keys(cleanSecretsForDrawer(store1))).toEqual(['src:s1']);
    expect(readAccountInfo(raw1, store1).device_name).toBe('Sala');

    // Segunda TV faz login e escolhe registrar novo aparelho
    const raw2 = makeEngine();
    const kv2 = new MemoryKV();
    const store2 = new Store(kv2);
    const unlocked = await unlockTvAccountPassword(raw2, 'https://relay.invalid', 'carlos.dias', 'casa verde lago frio', '');
    expect(unlocked.devices).toHaveLength(1);
    await finishTvSignInDevice(raw2, store2, 'https://relay.invalid', unlocked, '', 'Quarto', '');

    const s2 = await syncTvAccountNow(raw2, store2, 'https://relay.invalid', '{}', '');
    expect(s2.kind).toBe('pushed');

    // TV1 altera localmente (dirty=true, clock menor), enquanto servidor recebe atualização mais recente (clock=50)
    markAccountDirty(raw1, store1, true);
    const key1 = `${created.account_id}:${created.device_id}`;
    const existingBlob = srv.drawers.get(key1)!.bytes;
    // Simula outra alteração mais recente gravada para a gaveta da TV1 (ex: via Painel) com clock=50
    const payload = JSON.parse(raw1.account_open_drawer!(JSON.parse(store1.load<Secrets>('secrets', {})[ACCOUNT_SESSION_SECRET_KEY]).dek_b64, created.device_id, Buffer.from(existingBlob).toString('base64')));
    payload.logical_clock = 50;
    const newBlobB64 = raw1.account_seal_drawer!(JSON.parse(store1.load<Secrets>('secrets', {})[ACCOUNT_SESSION_SECRET_KEY]).dek_b64, created.device_id, JSON.stringify(payload));
    srv.drawers.set(key1, { bytes: Buffer.from(newBlobB64, 'base64'), version: 9, logical_clock: 50, updated_at: 2000 });

    const outcome = await syncTvAccountNow(raw1, store1, 'https://relay.invalid', '{}', '');
    expect(outcome.kind).toBe('confirm_apply');
    if (outcome.kind === 'confirm_apply') {
      expect(outcome.discardedLocal).toBe(true);
      const applied = applyConfirmedDrawer(raw1, store1, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '');
      expect(applied.secrets?.['src:s1']).toBe('senha-xt');
    }

    // Renomear aparelho
    expect(await renameTvAccountDevice(raw1, store1, 'https://relay.invalid', 'Sala TV', '')).toBe('Sala TV');
    expect(readAccountInfo(raw1, store1).device_name).toBe('Sala TV');

    // Trocar senha (reembrulho sem recifrar gavetas)
    await changeTvAccountPassword(raw1, store1, 'https://relay.invalid', 'carlos.dias', 'nuvem barco folha vento', '');
    // Senha antiga falha, nova funciona
    await expect(unlockTvAccountPassword(raw2, 'https://relay.invalid', 'carlos.dias', 'casa verde lago frio', '')).rejects.toThrow();
    const uNew = await unlockTvAccountPassword(raw2, 'https://relay.invalid', 'carlos.dias', 'nuvem barco folha vento', '');
    expect(uNew.devices.some((d) => d.name === 'Sala TV')).toBe(true);

    // Remoção remota do aparelho encerra sincronização localmente
    srv.drawers.delete(`${uNew.account_id}:${readAccountInfo(raw1, store1).device_id}`);
    const remOutcome = await syncTvAccountNow(raw1, store1, 'https://relay.invalid', '{}', '');
    expect(remOutcome.kind).toBe('device_removed');
    expect(hasAccountSession(raw1, store1)).toBe(false);

    // Recuperação pelo código em uma terceira TV
    const raw3 = makeEngine();
    const kv3 = new MemoryKV();
    const store3 = new Store(kv3);
    const recRes = await recoverTvAccountByCode(raw3, store3, 'https://relay.invalid', created.recovery_code, 'carlos.dias', 'estrela livro cafe rio', 'Cozinha', '');
    expect(recRes.device_name).toBe('Cozinha');
    expect(hasAccountSession(raw3, store3)).toBe(true);

    // Rotacionar código de recuperação invalida o anterior e mantém acesso com o novo
    const rotated = await rotateTvRecoveryCode(raw3, store3, 'https://relay.invalid', '');
    expect(rotated.recovery_code).not.toBe(created.recovery_code);
    await expect(
      recoverTvAccountByCode(makeEngine(), new Store(new MemoryKV()), 'https://relay.invalid', created.recovery_code, 'carlos.dias', 'nova frase forte quatro', 'Outra', '')
    ).rejects.toThrow('account.invalid_cred');

    // Proteção contra rollback: servidor devolvendo logical_clock menor que o último visto é rejeitado
    const syncInfo = readAccountInfo(raw3, store3);
    await syncTvAccountNow(raw3, store3, 'https://relay.invalid', '{}', '');
    const dKey = `${syncInfo.account_id}:${syncInfo.device_id}`;
    const dCur = srv.drawers.get(dKey)!;
    srv.drawers.set(dKey, { ...dCur, version: dCur.version + 1, logical_clock: 0 });
    await expect(syncTvAccountNow(raw3, store3, 'https://relay.invalid', '{}', '')).rejects.toThrow('account.rollback');

    signOutTvAccount(raw3, store3, '');
    expect(hasAccountSession(raw3, store3)).toBe(false);
    expect(tr('account.lgpd_title')).toContain('Por que o servidor não guarda senhas');
  });

  /** Conta com a TV "Cozinha" e um aparelho "Sala" preparado pelo painel, escolhido por uma TV nova. */
  async function preparedDevice() {
    const srv = makeFakeRelayServer();
    vi.stubGlobal('fetch', srv.fetchMock);
    const owner = makeEngine();
    const created = await createTvAccount(owner, new Store(new MemoryKV()), 'https://relay.invalid', 'paula', 'casa verde lago frio', 'Cozinha', '{}', '');

    const raw = makeEngine();
    const store = new Store(new MemoryKV());
    const unlocked = await unlockTvAccountPassword(raw, 'https://relay.invalid', 'paula', 'casa verde lago frio', '');
    const deviceId = '23456789ABCDEFGH';
    const prepared = {
      v: 1, device_id: deviceId, device_name: 'Sala', logical_clock: 2, updated_at: 100,
      config: { version: 1, sources: [{ id: 'p1', name: 'Preparada', kind: 'm3u_url', url: 'https://tv.invalid/a.m3u', secret_required: false }], preferences: { ui_language: '' } },
      profiles: [],
    };
    const blob = (owner as unknown as { account_seal_drawer(d: string, i: string, j: string): string }).account_seal_drawer(unlocked.dek_b64, deviceId, JSON.stringify(prepared));
    const key = `${created.account_id}:${deviceId}`;
    const publish = () => srv.drawers.set(key, { bytes: Buffer.from(blob, 'base64'), version: 1, logical_clock: 2, updated_at: 100 });
    await finishTvSignInDevice(raw, store, 'https://relay.invalid', unlocked, deviceId, 'Sala', '');
    const sync = () => syncTvAccountNow(raw, store, 'https://relay.invalid', '{}', '');
    return { srv, raw, store, key, publish, sync };
  }

  it('keeps asking, and never overwrites, when the prepared content is postponed and the TV is edited', async () => {
    const { srv, raw, store, key, publish, sync } = await preparedDevice();
    publish();
    const before = Buffer.from(srv.drawers.get(key)!.bytes).toString('base64');
    expect((await sync()).kind).toBe('confirm_apply');
    // Adiou e mexeu várias vezes: o contador local passa o do conteúdo preparado.
    for (let i = 0; i < 6; i++) markAccountDirty(raw, store);
    const later = await sync();
    expect(later.kind).toBe('confirm_apply');
    expect(srv.drawers.get(key)!.version).toBe(1);
    expect(Buffer.from(srv.drawers.get(key)!.bytes).toString('base64')).toBe(before);
    if (later.kind !== 'confirm_apply') return;
    applyConfirmedDrawer(raw, store, later.blobB64, later.remoteVersion, later.remoteClock, '');
    expect((await sync()).kind).toBe('in_sync');
  });

  it('asks for confirmation when the dashboard writes between the read and the first upload', async () => {
    const { srv, key, publish, sync } = await preparedDevice();
    srv.hooks.beforeDrawerPut = () => {
      srv.hooks.beforeDrawerPut = undefined;
      publish();
    };
    const outcome = await sync();
    expect(outcome.kind).toBe('confirm_apply');
    expect(srv.drawers.get(key)!.version).toBe(1);
    expect((await sync()).kind).toBe('confirm_apply');
  });

  it('supports Tizen RAM-only session (remember=false) without saving keys to localStorage', async () => {
    const srv = makeFakeRelayServer();
    vi.stubGlobal('fetch', srv.fetchMock);

    const raw = makeEngine();
    const kv = new MemoryKV();
    const store = new Store(kv);
    await createTvAccount(raw, store, 'https://relay.invalid', 'Marina.Ram', 'nuvem ponte livro rio', 'TV Sala', '{}', '', false);
    expect(hasAccountSession(raw, store)).toBe(true);
    expect(readAccountInfo(raw, store).remembered).toBe(false);
    // Nenhuma credencial gravada no Store
    expect(store.load<Secrets>('secrets', {})[ACCOUNT_SESSION_SECRET_KEY]).toBeUndefined();
    signOutTvAccount(raw, store, '');
  });
});

describe('TV preparada pelo painel', () => {
  const RELAY = 'https://relay.invalid';
  const PASSWORD = 'casa verde lago frio';

  /** Faz o que o painel faz: aparelho sem TV no índice e gaveta com relógio alto, só com o que ele envia. */
  async function prepare() {
    const srv = makeFakeRelayServer();
    vi.stubGlobal('fetch', srv.fetchMock);
    const panel = makeEngine() as any;
    const owner = new Store(new MemoryKV());
    const created = await createTvAccount(panel, owner, RELAY, 'ana', PASSWORD, 'Sala', '{}', '');
    const unlocked = await unlockTvAccountPassword(panel, RELAY, 'ana', PASSWORD, '');
    const now = Math.floor(Date.now() / 1000);
    const bound = JSON.parse(panel.account_tv_bind_device(JSON.stringify(unlocked.envelope), unlocked.dek_b64, '', 'Quarto', now, ''));
    const index = { v: 1, devices: bound.index.devices.map((d: { id: string }) => d.id === bound.device_id ? { ...d, last_sync_at: 0 } : d) };
    srv.accounts.get(created.account_id)!.envelope = panel.account_seal_index(JSON.stringify(unlocked.envelope), unlocked.dek_b64, JSON.stringify(index));
    const publish = (version: number, clock: number, profiles: unknown[] = []) => {
      const empty = { v: 1, device_id: bound.device_id, device_name: 'Quarto', logical_clock: 1, updated_at: now,
        config: { version: 1, sources: [], preferences: { ui_language: '' } }, profiles };
      const source = { id: 'p1', name: 'Canais', kind: 'm3u_url', url: 'https://tv.invalid/a.m3u', secret_required: false };
      const payload = JSON.parse(panel.account_send_source_to_drawer(JSON.stringify(empty), JSON.stringify(source), now));
      expect(payload.config.preferences).toEqual({ ui_language: '' });
      payload.logical_clock = clock;
      const blob = panel.account_seal_drawer(unlocked.dek_b64, bound.device_id, JSON.stringify(payload));
      srv.drawers.set(`${created.account_id}:${bound.device_id}`, { bytes: Buffer.from(blob, 'base64'), version, logical_clock: clock, updated_at: now });
    };
    publish(1, now);
    return { srv, created, deviceId: bound.device_id as string, now, publish };
  }

  async function join(deviceId: string) {
    const tv = makeEngine() as any;
    const store = new Store(new MemoryKV());
    const unlocked = await unlockTvAccountPassword(tv, RELAY, 'ana', PASSWORD, '');
    await finishTvSignInDevice(tv, store, RELAY, unlocked, deviceId, 'Quarto', '');
    return { tv, store, unlocked };
  }

  const settingsOf = (effects: unknown[]) => (effects as { type: string; settings?: any }[]).filter(e => e.type === 'persist_settings').pop()!.settings;

  it('cofre que falha ao criar a conta ainda entrega o código de recuperação e avisa', async () => {
    const srv = makeFakeRelayServer();
    vi.stubGlobal('fetch', srv.fetchMock);
    const tv = makeEngine() as any;
    let tries = 0;
    tv.account_session_commit = () => { tries++; throw new Error('cofre'); };
    const created = await createTvAccount(tv, new Store(new MemoryKV()), RELAY, 'ana', PASSWORD, 'Sala', '{}', '');
    expect(tries).toBe(2);
    expect(created.session_saved).toBe(false);
    expect(created.recovery_code.length).toBeGreaterThan(20);
  });

  describe('exclusões pedidas pelo painel e feitas na TV', () => {
    type Drawer = {
      logical_clock: number;
      config: { sources: { id: string; name: string }[] };
      profiles: { id: string; name: string; child: boolean }[];
      deletions?: { kind: string; id: string; gid?: string; name: string; at: number; waiting?: boolean; item?: unknown }[];
    };

    /** TV que já recebeu a lista preparada, e o painel mexendo na gaveta dela pelo servidor. */
    async function synced() {
      const t = await prepare();
      const { tv, store, unlocked } = await join(t.deviceId);
      tv.account_deletions_bind(t.deviceId);
      const key = `${t.created.account_id}:${t.deviceId}`;
      const sync = () => syncTvAccountNow(tv, store, RELAY, '{}', '');
      const first = await sync();
      if (first.kind !== 'confirm_apply') throw new Error(first.kind);
      applyConfirmedDrawer(tv, store, first.blobB64, first.remoteVersion, first.remoteClock, '');
      const remote = (): Drawer => {
        const bytes = t.srv.drawers.get(key)!.bytes;
        return JSON.parse(tv.account_open_drawer(unlocked.dek_b64, t.deviceId, Buffer.from(bytes).toString('base64')));
      };
      const panelSaves = (edit: (d: Drawer) => void, base: Drawer = remote()) => {
        const saved = t.srv.drawers.get(key)!;
        edit(base);
        base.logical_clock = saved.logical_clock + 1;
        const blob = tv.account_seal_drawer(unlocked.dek_b64, t.deviceId, JSON.stringify(base));
        t.srv.drawers.set(key, { bytes: Buffer.from(blob, 'base64'), version: saved.version + 1, logical_clock: base.logical_clock, updated_at: t.now });
      };
      const panelDeletes = (kind: 'source' | 'profile', id: string) => panelSaves((d) => {
        const list = kind === 'source' ? d.config.sources : d.profiles;
        const item = list.find((i) => i.id === id)!;
        list.splice(list.indexOf(item), 1);
        const gid = (item as { gid?: string }).gid;
        d.deletions = [...(d.deletions || []), { kind, id, gid, name: item.name, at: Math.floor(Date.now() / 1000), waiting: true, item }];
      });
      const apply = async (choice?: 'delete' | 'keep' | 'defer', playing = false) => {
        const outcome = await sync();
        if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
        const applied = applyConfirmedDrawer(tv, store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '', choice, playing,
          outcome.summary.deletions);
        return { outcome, applied };
      };
      const sourceIds = () => (JSON.parse(tv.sources_json()) as { id: string }[]).map((s) => s.id);
      const profileNames = () => (JSON.parse(tv.profiles()) as { profiles: { name: string }[] }).profiles.map((p) => p.name);
      // grava o estado da TV na conta, como na primeira sincronização de um aparelho novo
      markAccountDirty(tv, store);
      expect((await sync()).kind).toBe('pushed');
      return { t, tv, store, unlocked, sync, apply, remote, panelSaves, panelDeletes, sourceIds, profileNames };
    }

    it('só apaga depois do OK e confirma para a conta', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      const first = await s.apply();
      expect(first.outcome.summary.deletions).toMatchObject([{ kind: 'source', id: 'p1', name: 'Canais', blocked: '' }]);
      expect(s.sourceIds()).toEqual(['p1']);
      // adiado: volta a ser perguntado sem mudança nova na conta
      const second = await s.apply('delete');
      expect(second.applied.deletedSources).toEqual(['p1']);
      expect(second.applied.publish).toBe(true);
      expect(s.sourceIds()).toEqual([]);
      expect((await s.sync()).kind).toBe('pushed');
      expect(s.remote().config.sources).toEqual([]);
      expect(s.remote().deletions).toMatchObject([{ kind: 'source', id: 'p1' }]);
      expect(s.remote().deletions![0].item).toBeUndefined();
      expect((await s.sync()).kind).toBe('in_sync');
    });

    it('manter nesta TV descarta a marca e devolve a lista à conta', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      const { applied } = await s.apply('keep');
      expect(applied.publish).toBe(true);
      expect((await s.sync()).kind).toBe('pushed');
      expect(s.remote().config.sources.map((x) => x.id)).toEqual(['p1']);
      expect(s.remote().deletions).toBeUndefined();
      expect((await s.sync()).kind).toBe('in_sync');
    });

    it('não apaga durante a reprodução, e desfazer no painel encerra o pedido', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      const { applied } = await s.apply('delete', true);
      expect(applied.deletedSources).toEqual([]);
      expect(s.sourceIds()).toEqual(['p1']);
      s.panelSaves((d) => {
        d.config.sources.push(d.deletions![0].item as Drawer['config']['sources'][0]);
        d.deletions = [];
      });
      const { outcome } = await s.apply();
      expect(outcome.summary.deletions).toEqual([]);
      expect((await s.sync()).kind).toBe('in_sync');
    });

    it('o que foi apagado na TV não volta por uma gravação antiga e leva a marca', async () => {
      const s = await synced();
      const stale = s.remote();
      s.tv.dispatch(JSON.stringify({ type: 'remove_source', id: 'p1' }));
      markAccountDirty(s.tv, s.store);
      s.panelSaves(() => {}, stale);
      const { applied } = await s.apply();
      expect(s.sourceIds()).toEqual([]);
      expect(applied.publish).toBe(true);
      expect((await s.sync()).kind).toBe('pushed');
      expect(s.remote().config.sources).toEqual([]);
      expect(s.remote().deletions).toMatchObject([{ kind: 'source', id: 'p1', name: 'Canais' }]);
    });

    it('sair, apagar e entrar de novo não esvazia a conta', async () => {
      const s = await synced();
      signOutTvAccount(s.tv, s.store, '');
      s.tv.dispatch(JSON.stringify({ type: 'remove_source', id: 'p1' }));
      const unlocked = await unlockTvAccountPassword(s.tv, RELAY, 'ana', PASSWORD, '');
      await finishTvSignInDevice(s.tv, s.store, RELAY, unlocked, s.t.deviceId, 'Quarto', '');
      const { applied } = await s.apply();
      expect(applied.publish).toBe(false);
      expect(s.sourceIds()).toEqual(['p1']);
      expect(s.remote().config.sources.map((x) => x.id)).toEqual(['p1']);
    });

    it('trocar de conta com um pedido pendente esquece o pedido', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      await s.apply('delete', true);
      signOutTvAccount(s.tv, s.store, '');
      await createTvAccount(s.tv, s.store, RELAY, 'bia', 'nuvem barco folha vento', 'Sala', '{}', '');
      expect((await syncTvAccountNow(s.tv, s.store, RELAY, '{}', '')).kind).toBe('in_sync');
      expect(s.sourceIds()).toEqual(['p1']);
    });

    it('relógio da TV muito adiantado não descarta o pedido', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      vi.useFakeTimers({ toFake: ['Date'], now: Date.now() + 200 * 86400_000 });
      try {
        const { outcome } = await s.apply('delete');
        expect(outcome.summary.deletions).toMatchObject([{ id: 'p1' }]);
        expect(s.sourceIds()).toEqual([]);
      } finally {
        vi.useRealTimers();
      }
    });

    it('a demonstração recriada com o mesmo id não é apagada pela marca antiga', async () => {
      const s = await synced();
      s.panelDeletes('source', 'p1');
      const stale = s.remote();
      await s.apply('delete');
      expect((await s.sync()).kind).toBe('pushed');
      s.tv.dispatch(JSON.stringify({ type: 'add_source', source: { id: 'p1', name: 'Canais', kind: 'm3u_url', url: 'https://tv.invalid/a.m3u', username: null, secret_ref: null, user_agent: null, refresh_hours: 24 } }));
      s.panelSaves(() => {}, stale);
      const outcome = await s.sync();
      if (outcome.kind === 'confirm_apply') expect(outcome.summary.deletions).toEqual([]);
      expect(s.sourceIds()).toEqual(['p1']);
    });

    it('perfil: exige o PIN principal, destaca o infantil e nunca apaga o principal nem o ativo', async () => {
      const s = await synced();
      s.tv.add_profile('kid', 'Kid');
      s.tv.add_profile('bia', 'Bia');
      s.tv.configure_child('kid', true, '');
      s.tv.select_profile('bia');
      markAccountDirty(s.tv, s.store);
      expect((await s.sync()).kind).toBe('pushed');
      for (const id of ['kid', 'bia', 'default']) s.panelDeletes('profile', id);
      const outcome = await s.sync();
      if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
      const planned = Object.fromEntries(outcome.summary.deletions!.map((d) => [d.id, d]));
      expect(planned.kid).toMatchObject({ child: true, blocked: '' });
      expect(planned.bia.blocked).toBe('active');
      expect(planned.default.blocked).toBe('main');

      s.tv.set_pin('1111', 'x');
      s.tv.set_profile_pin('default', '1111', '2222', false);
      const run = (pin: string) => applyConfirmedDrawer(s.tv, s.store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, pin, 'delete', false,
        outcome.summary.deletions);
      expect(() => run('')).toThrow();
      expect(s.profileNames()).toContain('Kid');
      expect(run('2222').deletedProfiles).toEqual(['kid']);
      expect(s.profileNames()).not.toContain('Kid');
      expect(s.profileNames()).toContain('Bia');
      expect(s.profileNames()).toHaveLength(2);
    });

    it('cadastrar como novo aparelho mantém o preparado aguardando a TV', async () => {
      const t = await prepare();
      const { tv, store } = await join(t.deviceId);
      const panel = makeEngine() as any;
      const lastSync = async () => {
        const unlocked = await unlockTvAccountPassword(panel, RELAY, 'ana', PASSWORD, '');
        return unlocked.devices.find((d) => d.id === t.deviceId)!.last_sync_at;
      };
      expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('confirm_apply');
      await registerTvAsNewDevice(tv, store, RELAY, 'Cozinha', '');
      expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('pushed');
      expect(await lastSync()).toBe(0);
    });
  });

  it('marca o aparelho que aguarda a TV e reconhece a TV sem dados próprios', async () => {
    const t = await prepare();
    const tv = makeEngine();
    const { devices } = await unlockTvAccountPassword(tv, RELAY, 'ana', PASSWORD, '');
    expect(devices.map(deviceLabel).map(label => label.indexOf('Aguardando a TV') >= 0)).toEqual([false, true]);
    expect(devices[1].id).toBe(t.deviceId);
    expect(isFreshTv(0, 0, 1)).toBe(true);
    expect(isFreshTv(3, 0, 1)).toBe(false);
    expect(isFreshTv(0, 1, 1)).toBe(false);
    expect(isFreshTv(0, 0, 2)).toBe(false);
    expect(tr('account.arriving', 1, 2)).toContain('Perfis: 2');
  });

  it('mantém guia, reprodução, hosts liberados e áudio que o painel não envia, e não descarta edições seguintes', async () => {
    const t = await prepare();
    const { tv, store, unlocked } = await join(t.deviceId);
    tv.dispatch(JSON.stringify({ type: 'set_settings', patch: { language: 'En', epg_shift_hours: 3, playback: { buffer_ms: 10000 }, allowed_cleartext_hosts: ['exemplo.invalid'] } }));
    const before = JSON.parse(tv.snapshot_json()).settings;

    const outcome = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
    expect(outcome.summary.sources_count).toBe(1);
    const applied = applyConfirmedDrawer(tv, store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '');
    const settings = settingsOf(applied.effects);
    expect(settings.epg_shift_hours).toBe(3);
    expect(settings.allowed_cleartext_hosts).toEqual(['exemplo.invalid']);
    expect(before.buffer_ms).toBe(10000);
    expect(settings.playback.buffer_ms).toBe(10000);
    expect(settings.language).toBe('En');

    // relógio alto adotado: a edição seguinte sobe (não é recusada nem descartada) e o painel a lê
    markAccountDirty(tv, store);
    const pushed = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (pushed.kind !== 'pushed') throw new Error(pushed.kind);
    expect(pushed.logicalClock).toBeGreaterThan(t.now);
    const saved = t.srv.drawers.get(`${t.created.account_id}:${t.deviceId}`)!;
    expect(saved.logical_clock).toBe(pushed.logicalClock);
    const remote = JSON.parse(tv.account_open_drawer(unlocked.dek_b64, t.deviceId, Buffer.from(saved.bytes).toString('base64')));
    expect(remote.config.preferences.epg_shift_hours).toBe(3);
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('in_sync');

    // nova alteração do painel por cima continua chegando, com o áudio do perfil preservado
    const profile = { id: 'x', name: remote.profiles[0].name, child: false, favorites: [] };
    t.publish(saved.version + 1, pushed.logicalClock + 1, [{ ...profile, audio: { normalization: 'night', equalizer: 'flat', gainDb: 0 } }]);
    const first = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (first.kind !== 'confirm_apply') throw new Error(first.kind);
    applyConfirmedDrawer(tv, store, first.blobB64, first.remoteVersion, first.remoteClock, '');
    t.publish(saved.version + 2, pushed.logicalClock + 2, [profile]);
    const second = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (second.kind !== 'confirm_apply') throw new Error(second.kind);
    applyConfirmedDrawer(tv, store, second.blobB64, second.remoteVersion, second.remoteClock, '');
    const sealed = JSON.parse(tv.account_tv_seal_drawer(unlocked.dek_b64, t.deviceId, 'Quarto', 1, 1, '{}', '{}', ''));
    const mine = JSON.parse(tv.account_open_drawer(unlocked.dek_b64, t.deviceId, sealed.blob_b64));
    expect(mine.profiles.find((p: { name: string }) => p.name === profile.name).audio.normalization).toBe('night');
  });

  it('sessão antiga que copiou o contador local como visto no servidor não recusa o próprio ajuste', async () => {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const outcome = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
    applyConfirmedDrawer(tv, store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '');
    const secrets = store.load<Secrets>('secrets', {});
    const session = JSON.parse(secrets[ACCOUNT_SESSION_SECRET_KEY]);
    secrets[ACCOUNT_SESSION_SECRET_KEY] = JSON.stringify({ ...session, dirty: true, logical_clock: session.logical_clock + 1, max_seen_clock: session.logical_clock + 1 });
    store.save('secrets', secrets);
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('pushed');
  });

  it('ajustes não enviados viram conflito com confirmação quando o painel grava por cima, nunca erro nem sobrescrita', async () => {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const first = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (first.kind !== 'confirm_apply') throw new Error(first.kind);
    applyConfirmedDrawer(tv, store, first.blobB64, first.remoteVersion, first.remoteClock, '');
    // contador local bem à frente do relógio que o painel vai gravar
    for (let i = 0; i < 5; i++) markAccountDirty(tv, store);
    t.publish(2, t.now + 1);
    const outcome = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
    expect(outcome.discardedLocal).toBe(true);
    expect(t.srv.drawers.get(`${t.created.account_id}:${t.deviceId}`)!.version).toBe(2);
    applyConfirmedDrawer(tv, store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '');
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('in_sync');
  });

  it('não apaga favoritos quando o perfil preparado não traz informação', async () => {
    const t = await prepare();
    const { tv, store, unlocked } = await join(t.deviceId);
    const name = (JSON.parse(tv.profiles()) as { profiles: { name: string }[] }).profiles[0].name;
    let version = 1;
    const favoritesAfter = async (extra: Record<string, unknown>) => {
      t.publish(++version, t.now + version, [{ id: 'x', name, child: false, ...extra }]);
      const outcome = await syncTvAccountNow(tv, store, RELAY, '{}', '');
      if (outcome.kind !== 'confirm_apply') throw new Error(outcome.kind);
      applyConfirmedDrawer(tv, store, outcome.blobB64, outcome.remoteVersion, outcome.remoteClock, '');
      const sealed = JSON.parse(tv.account_tv_seal_drawer(unlocked.dek_b64, t.deviceId, 'Quarto', 1, 1, '{}', '{}', ''));
      const mine = JSON.parse(tv.account_open_drawer(unlocked.dek_b64, t.deviceId, sealed.blob_b64));
      return (mine.profiles.find((p: { name: string }) => p.name === name).favorites ?? []).length;
    };
    expect(await favoritesAfter({ favorites: [{ source_id: 'p1', kind: 'live', id: 'c1' }] })).toBe(1);
    expect(await favoritesAfter({})).toBe(1);
    expect(await favoritesAfter({ favorites: [] })).toBe(1);
    expect(await favoritesAfter({ favorites_cleared: true })).toBe(0);
  });

  it('sessão antiga, mais um ajuste: sincroniza sem ficar presa em versão antiga', async () => {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const first = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (first.kind !== 'confirm_apply') throw new Error(first.kind);
    applyConfirmedDrawer(tv, store, first.blobB64, first.remoteVersion, first.remoteClock, '');
    const read = () => JSON.parse(store.load<Secrets>('secrets', {})[ACCOUNT_SESSION_SECRET_KEY]);
    const server = read().logical_clock as number;
    // a versão publicada deixava o contador local (servidor + 5) também como visto no servidor
    const secrets = store.load<Secrets>('secrets', {});
    secrets[ACCOUNT_SESSION_SECRET_KEY] = JSON.stringify({ ...read(), dirty: true, logical_clock: server + 5, max_seen_clock: server + 5 });
    store.save('secrets', secrets);
    markAccountDirty(tv, store);
    expect(read()).toMatchObject({ logical_clock: server + 6, max_seen_clock: 0 });
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('pushed');
  });

  it('no cofre nativo a conta nova só é gravada depois que o servidor confirma a troca', async () => {
    const vault = { account_id: 'a'.repeat(32), write_token: 'tbk.antigo', device_id: 'D' };
    const updates: Record<string, unknown>[] = [];
    const native = {
      account_has_session: () => true,
      account_session_auth: () => JSON.stringify(vault),
      account_session_update: (patch: string) => updates.push(JSON.parse(patch)),
      account_tv_rewrap_password: () => JSON.stringify({ new_account_id: 'b'.repeat(32), new_write_token: 'tbk.novo', envelope: {} }),
    } as unknown as EngineApi;
    let status = 500;
    vi.stubGlobal('fetch', vi.fn(async (url: string) => url.endsWith('/rotate')
      ? new Response('{}', { status })
      : new Response(JSON.stringify({ envelope: '{}', version: 1 }), { status: 200 })));
    const store = new Store(new MemoryKV());
    await expect(changeTvAccountPassword(native, store, RELAY, 'ana', 'nuvem barco folha vento', '')).rejects.toThrow();
    expect(updates).toEqual([]);
    status = 200;
    await changeTvAccountPassword(native, store, RELAY, 'ana', 'nuvem barco folha vento', '');
    expect(updates).toEqual([{ account_id: 'b'.repeat(32), write_token: 'tbk.novo', username_display: 'ana' }]);
  });

  /** TV em dia no aparelho preparado, com a gaveta dela já enviada. */
  async function synced() {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const first = await syncTvAccountNow(tv, store, RELAY, '{}', '');
    if (first.kind !== 'confirm_apply') throw new Error(first.kind);
    applyConfirmedDrawer(tv, store, first.blobB64, first.remoteVersion, first.remoteClock, '');
    const read = () => JSON.parse(store.load<Secrets>('secrets', {})[ACCOUNT_SESSION_SECRET_KEY]);
    return { t, tv, store, read, key: `${t.created.account_id}:${t.deviceId}` };
  }

  it('renomear não desliga a proteção: uma versão antiga continua sendo recusada', async () => {
    const { t, tv, store, read, key } = await synced();
    const clock = read().logical_clock as number;
    await renameTvAccountDevice(tv, store, RELAY, 'Sala nova', '');
    expect(read()).toMatchObject({ logical_clock: clock + 1, max_seen_clock: clock, dirty: true });
    t.publish(t.srv.drawers.get(key)!.version + 1, clock - 1);
    await expect(syncTvAccountNow(tv, store, RELAY, '{}', '')).rejects.toThrow('account.rollback');
  });

  it('sessão antiga pendente: renomear e sincronizar funciona', async () => {
    const { tv, store, read } = await synced();
    const server = read().logical_clock as number;
    const secrets = store.load<Secrets>('secrets', {});
    secrets[ACCOUNT_SESSION_SECRET_KEY] = JSON.stringify({ ...read(), dirty: true, logical_clock: server + 5, max_seen_clock: server + 5 });
    store.save('secrets', secrets);
    await renameTvAccountDevice(tv, store, RELAY, 'Sala nova', '');
    expect(read()).toMatchObject({ logical_clock: server + 6, max_seen_clock: 0 });
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('pushed');
  });

  it('cofre nativo: renomear grava relógio e visto explícitos, e só confirma depois do servidor', async () => {
    const vault = { account_id: 'a'.repeat(32), write_token: 't', device_id: 'D', logical_clock: 10, max_seen_clock: 10, dirty: false };
    const calls: unknown[] = [];
    const native = {
      account_has_session: () => true,
      account_session_auth: () => JSON.stringify(vault),
      account_session_update: (patch: string) => calls.push(JSON.parse(patch)),
      account_session_commit: () => calls.push('commit'),
      account_tv_bind_device: () => JSON.stringify({ envelope: {}, device_name: 'Sala' }),
    } as unknown as EngineApi;
    let status = 500;
    vi.stubGlobal('fetch', vi.fn(async (_url: string, init?: RequestInit) => init?.method === 'PUT'
      ? new Response('{"version":2}', { status })
      : new Response(JSON.stringify({ envelope: '{}', version: 1 }), { status: 200 })));
    const store = new Store(new MemoryKV());
    await expect(renameTvAccountDevice(native, store, RELAY, 'Sala', '')).rejects.toThrow();
    expect(calls).toEqual([]);
    status = 200;
    await renameTvAccountDevice(native, store, RELAY, 'Sala', '');
    expect(calls).toEqual(['commit', { device_name: 'Sala', dirty: true, logical_clock: 11, max_seen_clock: 10 }]);
    // o cofre renomeado recusa uma gaveta mais antiga que a já vista
    Object.assign(vault, { logical_clock: 11, dirty: true, last_synced_version: 3 });
    Object.assign(native, { account_tv_seal_drawer: () => '{}', account_tv_preview_drawer: () => '{}', account_resolve_conflict: () => 'push_local' });
    vi.stubGlobal('fetch', vi.fn(async (url: string) => url.endsWith('/D')
      ? new Response(new Uint8Array([1]), { status: 200, headers: { 'X-Drawer-Version': '4', 'X-Drawer-Clock': '9' } })
      : new Response(JSON.stringify({ envelope: '{}', version: 1, drawers: [{ drawer_id: 'D' }] }), { status: 200 })));
    await expect(syncTvAccountNow(native, store, RELAY, '{}', '')).rejects.toThrow('account.rollback');
  });

  it('TV conectada com credencial recusada sugere que a senha mudou', async () => {
    const { tv, store } = await synced();
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 401 })));
    const error = await syncTvAccountNow(tv, store, RELAY, '{}', '').catch((e: unknown) => e);
    expect(syncErrorKey(error)).toBe('account.password_changed');
    expect(tr(syncErrorKey(error)!)).toBe('A senha da conta pode ter mudado. Saia da conta e entre de novo; suas listas continuam na TV.');
    expect(syncErrorKey(new Error('account.network'))).toBeNull();
  });

  it('quem nunca sincronizou pode recusar o conteúdo e entrar como aparelho novo, sem tocar no preparado', async () => {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const preparedKey = `${t.created.account_id}:${t.deviceId}`;
    const before = Buffer.from(t.srv.drawers.get(preparedKey)!.bytes).toString('base64');
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('confirm_apply');
    expect(await registerTvAsNewDevice(tv, store, RELAY, 'Cozinha', '')).toBe('Cozinha');
    const id = readAccountInfo(tv, store).device_id;
    expect(id).not.toBe(t.deviceId);
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('pushed');
    expect((await syncTvAccountNow(tv, store, RELAY, '{}', '')).kind).toBe('in_sync');
    expect(Buffer.from(t.srv.drawers.get(preparedKey)!.bytes).toString('base64')).toBe(before);
  });

  it('troca de senha e de código mandam a versão lida e refazem quando a conta muda no meio', async () => {
    const t = await prepare();
    const { tv, store } = await join(t.deviceId);
    const account = t.srv.accounts.get(t.created.account_id)!;
    const sent: (number | undefined)[] = [];
    let interfere = true;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/rotate')) {
        const body = JSON.parse(String(init!.body)) as { expected_version?: number };
        sent.push(body.expected_version);
        // outro aparelho grava a conta entre a leitura e a rotação: o servidor recusa
        if (interfere) { interfere = false; account.version += 1; }
        if (body.expected_version !== account.version) return new Response('{"error":"conflict"}', { status: 409 });
      }
      return t.srv.fetchMock(url, init);
    }));
    await rotateTvRecoveryCode(tv, store, RELAY, '');
    expect(sent).toHaveLength(2);
    expect(sent[1]).toBe(sent[0]! + 1);
    sent.length = 0; interfere = true;
    await changeTvAccountPassword(tv, store, RELAY, 'ana', 'nuvem barco folha vento', '');
    expect(sent).toHaveLength(2);
    expect(sent[1]).toBe(sent[0]! + 1);
  });

  it('nome padrão de aparelho não usa TV no celular, tablet ou computador', () => {
    setLang('pt-BR');
    vi.stubGlobal('document', { documentElement: { classList: { contains: () => false } } });
    expect(defaultDeviceName()).toBe('TV');
    vi.stubGlobal('document', { documentElement: { classList: { contains: (c: string) => c === 'desktop' } } });
    expect(defaultDeviceName()).toBe('Computador');
    vi.stubGlobal('document', { documentElement: { classList: { contains: (c: string) => c === 'touch' } } });
    expect(defaultDeviceName()).toBe('Tablet');
    vi.stubGlobal('document', { documentElement: { classList: { contains: (c: string) => c === 'touch' || c === 'mobile' } } });
    expect(defaultDeviceName()).toBe('Celular');
    setLang('en');
    expect(defaultDeviceName()).toBe('Phone');
    setLang('es');
    expect(defaultDeviceName()).toBe('Móvil');
    setLang('pt-BR');
    vi.stubGlobal('document', { documentElement: { classList: { contains: (c: string) => c === 'touch' || c === 'mobile' || c === 'mobile-portrait' } } });
    vi.stubGlobal('window', { innerWidth: 800, innerHeight: 1196 });
    expect(defaultDeviceName()).toBe('Tablet');
    vi.stubGlobal('window', { innerWidth: 412, innerHeight: 915 });
    expect(defaultDeviceName()).toBe('Celular');
    vi.unstubAllGlobals();
  });
});
