// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** O painel nunca grava por cima do que não leu. */

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  addTvDevice,
  broadcastSourceToTvs,
  changePanelPassword,
  rotateRecoveryCodePanel,
  createAccountFromPanel,
  isUnreadable,
  refreshPanelSession,
  removeTvDevice,
  saveDrawerPayload,
  emptyDrawer,
  signInPanel,
  transferBetweenTvs,
  type DrawerPayload,
  type ExportedSource,
  type PanelSession,
  type WasmCore,
} from '../src/api';
import { setLang, t } from '../src/i18n';
import { run, setRefreshWasm, state, resetSession } from '../src/state';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const RELAY = 'https://relay.invalid';
const PASSWORD = 'estrela verde ponte lago';

afterEach(() => {
  vi.unstubAllGlobals();
  resetSession();
  state.banner = null;
});

async function setup(...names: string[]) {
  const srv = makeRelayBackend();
  vi.stubGlobal('fetch', srv.fetchMock);
  const wasm: WasmCore & Record<string, any> = new Engine();
  const { session } = await createAccountFromPanel(wasm, RELAY, 'ana', PASSWORD);
  const ids: string[] = [];
  for (const name of names) ids.push((await addTvDevice(wasm, session, name)).id);
  const tab = () => signInPanel(wasm, RELAY, 'ana', PASSWORD);
  const content = (id: string) => {
    const saved = srv.drawers.get(`${session.accountId}:${id}`)!;
    const blob = Buffer.from(saved.bytes).toString('base64');
    return { ...saved, payload: JSON.parse(wasm.account_open_drawer(session.dekB64, id, blob)) as DrawerPayload };
  };
  /** A TV escolhe o aparelho na lista (entra no índice) e grava o que tem. */
  const tvWrites = (id: string, listName: string, clock = 2) => {
    const account = srv.accounts.get(session.accountId)!;
    const bound = JSON.parse(wasm.account_tv_bind_device(account.envelope, session.dekB64, id, 'TV', 1000, ''));
    account.envelope = JSON.stringify(bound.envelope);
    account.version += 1;
    const payload = emptyDrawer(id, 'TV', 1000);
    payload.logical_clock = clock;
    payload.config.sources = [source(listName, listName)];
    const key = `${session.accountId}:${id}`;
    const version = (srv.drawers.get(key)?.version || 0) + 1;
    const blob = wasm.account_seal_drawer(session.dekB64, id, JSON.stringify(payload));
    srv.drawers.set(key, { bytes: new Uint8Array(Buffer.from(blob, 'base64')), version, logical_clock: clock, updated_at: 1000 });
  };
  return { srv, wasm, session, ids, tab, content, tvWrites };
}

function source(id: string, name: string): ExportedSource {
  return { id, name, kind: 'm3u_url', url: `https://tv.invalid/${id}.m3u`, secret_required: false };
}

const names = (payload: DrawerPayload) => payload.config.sources.map((s) => s.name);
const draft = (session: PanelSession, id: string): DrawerPayload =>
  JSON.parse(JSON.stringify(session.drawers[id].payload || emptyDrawer(id, 'x', 1)));

describe('Conflitos', () => {
  for (const lenient of [false, true]) {
    it(`does not overwrite a TV that linked while the panel was open (${lenient ? 'old' : 'current'} server)`, async () => {
      const { srv, wasm, session, ids, content, tvWrites } = await setup('Sala');
      srv.faults.lenient = lenient;
      await broadcastSourceToTvs(wasm, session, source('p', 'Preparada'), ids);
      tvWrites(ids[0], 'Da TV');
      // O índice em memória ainda diz "aguardando a TV".
      await expect(saveDrawerPayload(wasm, session, ids[0], draft(session, ids[0]))).rejects.toThrow('account.conflict');
      expect(names(content(ids[0]).payload)).toEqual(['Da TV']);
    });
  }

  it('gives the second of two tabs a conflict', async () => {
    const { wasm, ids, tab, content, tvWrites } = await setup('Sala');
    tvWrites(ids[0], 'Da TV');
    const first = await tab();
    const second = await tab();
    await broadcastSourceToTvs(wasm, first, source('a', 'Aba 1'), ids);
    await expect(saveDrawerPayload(wasm, second, ids[0], draft(second, ids[0]))).rejects.toThrow('account.conflict');
    expect(names(content(ids[0]).payload)).toEqual(['Da TV', 'Aba 1']);
  });

  it("does not carry the source TV's clock into the destination, and checks it again before writing", async () => {
    const { srv, wasm, session, ids, tab, content, tvWrites } = await setup('Origem', 'Destino');
    srv.faults.lenient = true;
    tvWrites(ids[0], 'Origem', 900000);
    tvWrites(ids[1], 'Destino', 3);
    const panel = await tab();
    await transferBetweenTvs(wasm, panel, ids[1], ids[0], { mode: 'sources' });
    expect(content(ids[1]).logical_clock).toBe(4);
    tvWrites(ids[1], 'Mudou na TV', 5);
    await expect(transferBetweenTvs(wasm, panel, ids[1], ids[0], { mode: 'full' })).rejects.toThrow('account.conflict');
    expect(names(content(ids[1]).payload)).toEqual(['Mudou na TV']);
    expect(session.index.devices).toHaveLength(2);
  });

  it('lets one unreadable TV in, blocks editing it and keeps the others working', async () => {
    const { srv, wasm, session, ids, tab, content, tvWrites } = await setup('Sala', 'Quarto');
    tvWrites(ids[0], 'Sala');
    tvWrites(ids[1], 'Quarto');
    srv.faults.drawerGet.add(ids[0]);
    const panel = await tab();
    expect(isUnreadable(panel, ids[0])).toBe(true);
    expect(panel.drawers[ids[0]].version).toBe(1);
    expect(isUnreadable(panel, ids[1])).toBe(false);

    const result = await broadcastSourceToTvs(wasm, panel, source('n', 'Nova'), ids);
    expect(result.sent).toEqual([ids[1]]);
    expect(result.failed[0]).toMatchObject({ id: ids[0], error: { message: 'tv.unreadable' } });
    await expect(transferBetweenTvs(wasm, panel, ids[0], ids[1], { mode: 'full' })).rejects.toThrow('tv.unreadable');
    expect(names(content(ids[0]).payload)).toEqual(['Sala']);

    // Aparelho que a sessão não chegou a ler também fica bloqueado.
    delete session.drawers[ids[1]];
    expect(isUnreadable(session, ids[1])).toBe(true);
    await expect(saveDrawerPayload(wasm, session, ids[1], emptyDrawer(ids[1], 'x', 1))).rejects.toThrow('tv.unreadable');
  });

  it('leaves the session untouched when a refresh fails, and says the screen was not reloaded', async () => {
    const { srv, wasm, session, ids, tvWrites } = await setup('Sala');
    const before = JSON.stringify(session);
    tvWrites(ids[0], 'Da TV');
    vi.stubGlobal('fetch', vi.fn(async () => new Response('', { status: 500 })));
    await expect(refreshPanelSession(wasm, session)).rejects.toThrow();
    expect(JSON.stringify(session)).toBe(before);

    setLang('pt');
    setRefreshWasm(wasm);
    state.session = session;
    await run('x', async () => {
      throw new Error('account.conflict');
    });
    expect(state.banner?.text).toBe(t('account.conflict_stale'));
    expect(srv.drawers.size).toBe(1);
  });

  it('writes the index before deleting a removed TV', async () => {
    const { srv, wasm, session, ids, tvWrites } = await setup('Sala');
    tvWrites(ids[0], 'Da TV');
    // O índice mudou por fora: a remoção falha sem apagar nada.
    await expect(removeTvDevice(wasm, session, ids[0])).rejects.toThrow('account.conflict');
    expect(srv.drawers.size).toBe(1);

    await refreshPanelSession(wasm, session);
    srv.faults.drawerDelete.add(ids[0]);
    await expect(removeTvDevice(wasm, session, ids[0])).rejects.toThrow('tv.remove_partial');
    expect(session.index.devices).toEqual([]);
  });

  it('finishes a half done removal the next time the account is loaded', async () => {
    const { srv, wasm, session, ids, tab, tvWrites } = await setup('Sala', 'Quarto');
    tvWrites(ids[0], 'Da sala');
    tvWrites(ids[1], 'Do quarto');
    await refreshPanelSession(wasm, session);
    srv.faults.drawerDelete.add(ids[0]);
    await expect(removeTvDevice(wasm, session, ids[0])).rejects.toThrow('tv.remove_partial');
    expect(srv.drawers.size).toBe(2);

    // Ainda falhando: entrar funciona assim mesmo.
    expect((await tab()).index.devices.map((d) => d.id)).toEqual([ids[1]]);
    expect(srv.drawers.size).toBe(2);

    srv.faults.drawerDelete.clear();
    await tab();
    expect([...srv.drawers.keys()]).toEqual([`${session.accountId}:${ids[1]}`]);
  });

  it('does not purge the content of a TV that joined while the account was being read', async () => {
    const { srv, wasm, session, ids, tvWrites } = await setup();
    const staleEnvelope = srv.accounts.get(session.accountId)!.envelope;
    const joined = await addTvDevice(wasm, session, 'Nova');
    tvWrites(joined.id, 'Da TV nova');
    // A primeira leitura traz o índice de antes da entrada com a gaveta já gravada.
    let first = true;
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      const res = await srv.fetchMock(url, init);
      if (!first || (init?.method || 'GET') !== 'GET' || !url.endsWith(session.accountId)) return res;
      first = false;
      return new Response(JSON.stringify({ ...(await res.json()), envelope: staleEnvelope }), { status: 200 });
    });
    await refreshPanelSession(wasm, session);
    expect(first).toBe(false);
    expect(srv.drawers.has(`${session.accountId}:${joined.id}`)).toBe(true);
    expect(ids).toEqual([]);
  });

  it('does not let a password or code change drop a TV that joined meanwhile', async () => {
    const { wasm, session, ids, tab, tvWrites } = await setup('Sala');
    const panel = await tab();
    tvWrites(ids[0], 'Da TV'); // muda o índice por fora
    await expect(changePanelPassword(wasm, panel, 'montanha vento livro rio')).rejects.toThrow('account.conflict');
    await expect(rotateRecoveryCodePanel(wasm, panel)).rejects.toThrow('account.conflict');
    await refreshPanelSession(wasm, panel);
    await rotateRecoveryCodePanel(wasm, panel);
    await changePanelPassword(wasm, panel, 'montanha vento livro rio');
    expect((await signInPanel(wasm, RELAY, 'ana', 'montanha vento livro rio')).index.devices).toHaveLength(1);
    expect(session.index.devices).toHaveLength(1);
  });

  it('does not duplicate a list when the send is retried', async () => {
    const { srv, wasm, session, ids, content } = await setup('Sala', 'Quarto');
    srv.faults.drawerPut.add(ids[1]);
    const first = await broadcastSourceToTvs(wasm, session, source('same', 'Canais'), ids);
    expect(first.sent).toEqual([ids[0]]);
    expect(first.failed.map((f) => f.id)).toEqual([ids[1]]);
    srv.faults.drawerPut.clear();
    const second = await broadcastSourceToTvs(wasm, session, source('same', 'Canais'), ids);
    expect(second.sent).toEqual(ids);
    for (const id of ids) expect(names(content(id).payload)).toEqual(['Canais']);
  });
});
