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
