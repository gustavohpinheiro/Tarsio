// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { EpgManager, type EpgManagerDeps } from '../src/core/epg';

/** Casco fino: a página só repassa ao núcleo nativo. */
function manager(playing: () => boolean) {
  const source = { id: 'epg:1', name: 'Guia', url: 'http://h/guia.xml', enabled: true };
  const raw = {
    epg_sources_json: vi.fn(() => JSON.stringify([source])),
    epg_add_source: vi.fn(() => JSON.stringify([source])),
    epg_remove_source: vi.fn(() => '[]'),
    epg_refresh_source: vi.fn(),
    epg_refresh_all: vi.fn(),
    epg_refresh_if_stale: vi.fn(),
    epg_hold: vi.fn(),
  };
  const net = { open: vi.fn() };
  const epg = new EpgManager({ core: { raw }, net, store: {}, blobs: {}, nowSec: () => 0, isPlaying: playing, onUserDataChanged: () => {}, native: true } as unknown as EpgManagerDeps);
  return { epg, raw, net };
}

describe('guia no casco fino', () => {
  it('cadastra e remove a fonte pelo nativo, sem baixar nada na página', async () => {
    const { epg, raw, net } = manager(() => false);
    await expect(epg.addSource('Guia', ' http://h/guia.xml ')).resolves.toHaveLength(1);
    expect(raw.epg_add_source).toHaveBeenCalledWith('Guia', 'http://h/guia.xml');
    await epg.refreshSource('epg:1');
    expect(raw.epg_refresh_source).toHaveBeenCalledWith('epg:1');
    await expect(epg.removeSource('epg:1')).resolves.toEqual([]);
    expect(net.open).not.toHaveBeenCalled();
  });

  it('mostra o motivo quando o nativo recusa o endereço', async () => {
    const { epg, raw } = manager(() => false);
    raw.epg_add_source.mockImplementation(() => { throw new Error('epg_invalid_url'); });
    await expect(epg.addSource('Guia', 'ftp://x')).rejects.toThrow('epg_invalid_url');
  });

  it('cadastro durante reprodução ou gravação avisa que o guia fica para depois', async () => {
    const source = { id: 'epg:1', name: 'Guia', url: 'http://h/guia.xml', enabled: true };
    const deferred = vi.fn();
    const epg = new EpgManager({ core: { raw: { epg_add_source: () => JSON.stringify([source]) } }, net: {}, store: {}, blobs: {}, nowSec: () => 0,
      isPlaying: () => true, onUserDataChanged: () => {}, onDeferred: deferred, native: true } as unknown as EpgManagerDeps);
    await epg.addSource('Guia', 'http://h/guia.xml');
    expect(deferred).toHaveBeenCalledTimes(1);
  });

  it('pede o que venceu quando está à toa e segura os downloads com vídeo tocando', async () => {
    let playing = false;
    const { epg, raw } = manager(() => playing);
    await epg.autoRefreshDue();
    expect(raw.epg_refresh_if_stale).toHaveBeenCalledTimes(1);
    await epg.refreshAllEnabled();
    expect(raw.epg_refresh_all).toHaveBeenCalledTimes(1);
    playing = true;
    epg.maintainNative();
    epg.maintainNative();
    expect(raw.epg_hold).toHaveBeenCalledTimes(1);
    expect(raw.epg_refresh_if_stale).toHaveBeenCalledTimes(1);
  });
});
