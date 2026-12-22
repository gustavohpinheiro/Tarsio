// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { addTvDevice, broadcastSourceToTvs, createAccountFromPanel, refreshPanelSession, signInPanel, type WasmCore } from '../src/api';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const makeWasm = (): WasmCore & Record<string, any> => new Engine();
const RELAY = 'https://relay.invalid';
const PASSWORD = 'estrela verde ponte lago';

afterEach(() => vi.unstubAllGlobals());

describe('Adicionar TV pelo painel', () => {
  it('creates a waiting device in the existing index format and keeps the prepared content when the TV picks it', async () => {
    const srv = makeRelayBackend();
    vi.stubGlobal('fetch', srv.fetchMock);
    const wasm = makeWasm();
    const { session } = await createAccountFromPanel(wasm, RELAY, 'ana', PASSWORD);

    const device = await addTvDevice(wasm, session, '  Sala ');
    expect(device.name).toBe('Sala');
    expect(device.id).toMatch(/^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16}$/);
    expect(device.last_sync_at).toBe(0);
    await expect(addTvDevice(wasm, session, 'sala')).rejects.toThrow('tv.name_taken');
    await expect(addTvDevice(wasm, session, '  ')).rejects.toThrow('tv.name_required');

    // Outra sessão (outro navegador) enxerga o aparelho no índice.
    const other = await signInPanel(wasm, RELAY, 'ana', PASSWORD);
    expect(other.index.devices).toEqual([device]);

    await broadcastSourceToTvs(
      wasm,
      session,
      { id: 's1', name: 'Canais', kind: 'm3u_url', url: 'https://tv.invalid/a.m3u', secret_required: false },
      [device.id]
    );
    const saved = srv.drawers.get(`${session.accountId}:${device.id}`)!;

    // A TV recém-vinculada: relógio 1 (ou alguns ajustes depois), alterações pendentes e nunca sincronizada.
    for (const localClock of [1, 500]) {
      expect(wasm.account_resolve_conflict(localClock, true, saved.version, saved.logical_clock, 0)).toBe(
        'remote_wins_local_discarded'
      );
    }
    const tv = makeWasm();
    // A TV está em inglês (aplicou antes um conteúdo nesse idioma).
    const english = wasm.account_seal_drawer(
      session.dekB64,
      device.id,
      JSON.stringify({ v: 1, device_id: device.id, device_name: 'Sala', logical_clock: 1, updated_at: 1, config: { version: 1, sources: [], preferences: { ui_language: 'en' } }, profiles: [] })
    );
    tv.account_tv_apply_drawer(session.dekB64, device.id, english, '');
    const blob = Buffer.from(saved.bytes).toString('base64');
    const applied = JSON.parse(tv.account_tv_apply_drawer(session.dekB64, device.id, blob, ''));
    const settings = applied.effects.find((e: { type: string }) => e.type === 'persist_settings').settings;
    const before = JSON.parse(tv.account_tv_apply_drawer(session.dekB64, device.id, english, '')).effects;
    expect(settings.language).toBe(before.find((e: { type: string }) => e.type === 'persist_settings').settings.language);
    expect(applied.effects.some((e: { type: string }) => e.type === 'persist_sources')).toBe(true);
  });

  it('reloads the index when a TV joins after sign in', async () => {
    const srv = makeRelayBackend();
    vi.stubGlobal('fetch', srv.fetchMock);
    const wasm = makeWasm();
    const { session } = await createAccountFromPanel(wasm, RELAY, 'ana', PASSWORD);
    const stale = await signInPanel(wasm, RELAY, 'ana', PASSWORD);
    await addTvDevice(wasm, session, 'Quarto');
    await refreshPanelSession(wasm, stale);
    expect(stale.index.devices.map((d) => d.name)).toEqual(['Quarto']);
  });
});
