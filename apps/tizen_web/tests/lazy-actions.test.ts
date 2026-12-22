// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { toggleWatched, unmarkWatched } from '../src/ui/watched';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';
import type { Ctx } from '../src/ui/ctx';
import type { Item } from '../src/types';

describe('ações com episódios sob demanda', () => {
  it('carrega antes de marcar e desmarcar todos os episódios', async () => {
    let loaded = false;
    const setWatchedMany = vi.fn();
    const loader = { ensureSeriesInfo: vi.fn(async () => { loaded = true; }) };
    const ctx = { loader, core: { seriesInfo: () => ({ loaded, seasons: loaded ? [{ episodes: [{ id: 'ep:s:1' }, { id: 'ep:s:2' }] }] : [] }), raw: { profiles: () => '{"auth_pending":false}', user_json: () => '{}' } }, resume: { isWatched: () => false, activeProfile: () => 'default', watchedEpisodeIds: () => ['ep:s:1', 'ep:s:2'], all: () => [], snapshotWatched: () => ({}), setWatchedMany }, persistUser: vi.fn(), toast: vi.fn() } as unknown as Ctx;
    const series = { id: 's', kind: 'series' } as Item;
    await toggleWatched(ctx, series);
    expect(setWatchedMany).toHaveBeenCalledWith(['s', 'ep:s:1', 'ep:s:2'], true);
    loaded = false;
    await unmarkWatched(ctx, series);
    expect(setWatchedMany).toHaveBeenLastCalledWith(['s', 'ep:s:1', 'ep:s:2'], false);
    expect(loader.ensureSeriesInfo).toHaveBeenCalledTimes(2);
  });
  it('não altera o estado se o carregamento falha', async () => {
    const setWatchedMany = vi.fn();
    const ctx = { core: { raw: {} }, loader: { ensureSeriesInfo: async () => { throw new Error('falha'); } }, resume: { setWatchedMany } } as unknown as Ctx;
    await expect(toggleWatched(ctx, { id: 's', kind: 'series' } as Item)).rejects.toThrow();
    expect(setWatchedMany).not.toHaveBeenCalled();
  });
  it('aguarda o carregamento antes de procurar o próximo episódio', async () => {
    let loaded = false;
    const ensureSeriesInfo = vi.fn(async () => { loaded = true; });
    const episodes = [{ id: 'ep:s:1', season: 1, number: 1 }, { id: 'ep:s:2', season: 1, number: 2 }];
    const d = { adapter: { name: 'html5', setAspect: () => {}, on: () => {} }, core: { item: () => ({}), seriesInfo: () => ({ loaded, seasons: loaded ? [{ number: 1, episodes }] : [] }) }, resume: { get: () => ({ seriesId: 's' }), isWatched: () => false }, ensureSeriesInfo } as unknown as PlaybackDeps;
    const player = new PlaybackController(d);
    expect((await player.nextEpisodeOf('ep:s:1'))?.id).toBe('ep:s:2');
    expect(ensureSeriesInfo).toHaveBeenCalledWith('s', expect.any(AbortSignal));
  });
});
