// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it, vi } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import type { Ctx } from '../src/ui/ctx';
import { removeContinue, removeRecentLive } from '../src/ui/history';
import { toggleWatched, unmarkWatched } from '../src/ui/watched';

it('confirma remoção e desfaz a posição original no perfil ativo', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  const entry = resume.save({ id: 'f', kind: 'vod', name: 'Filme' }, 40, 100)!;
  let undo: (() => void) | undefined;
  const raw = {
    anonymous: () => false,
    profiles: () => JSON.stringify({ auth_pending: false }),
    user_json: () => JSON.stringify({ progress: { f: [40, 100, 99] } }),
    remove_progress: vi.fn(), restore_progress: vi.fn(),
  };
  const ctx = {
    resume, core: { raw }, modal: { confirm: (_: string, yes: () => void) => yes() },
    persistUser: vi.fn(), offerUndo: (fn: () => void) => { undo = fn; },
  } as unknown as Ctx;
  removeContinue(ctx, entry, () => {});
  expect(resume.get('f')).toBeUndefined();
  expect(raw.remove_progress).toHaveBeenCalledWith('f');
  undo?.();
  expect(resume.get('f')?.pos).toBe(40);
  expect(raw.restore_progress).toHaveBeenCalledWith('f', 40, 100, 99);
});

it('desmarca série a partir dos episódios locais e desfaz seus registros', async () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setWatched('ep:ser:1', true);
  resume.save({ id: 'ep:ser:2', kind: 'episode', name: 'Ep 2', seriesId: 'ser' }, 40, 100);
  let undo: (() => void) | undefined;
  const raw = {
    anonymous: () => false, profiles: () => JSON.stringify({ auth_pending: false }),
    user_json: () => JSON.stringify({ progress: {}, recommendation_history: { ser: [100, 100, 50] } }),
    remove_progress: vi.fn(), set_recommendation_watched: vi.fn(), restore_recommendation_history: vi.fn(),
  };
  const ctx = { resume, core: { raw, seriesInfo: () => ({ loaded: true, seasons: [] }) }, persistUser: vi.fn(), refresh: vi.fn(), offerUndo: (fn: () => void) => { undo = fn; } } as unknown as Ctx;
  await unmarkWatched(ctx, { id: 'ser', kind: 'series' } as never);
  expect(resume.isWatched('ep:ser:1')).toBe(false);
  expect(resume.get('ep:ser:2')).toBeUndefined();
  undo?.();
  expect(resume.isWatched('ep:ser:1')).toBe(true);
  expect(resume.get('ep:ser:2')?.pos).toBe(40);
  expect(raw.restore_recommendation_history).toHaveBeenCalledWith('ser', 100, 100, 50);
});

it('não restaura canal após trocar de perfil', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setLastLive('a', 'Canal');
  let undo: (() => void) | undefined;
  const ctx = {
    resume, core: { raw: { anonymous: () => false, profiles: () => JSON.stringify({ auth_pending: false }) } },
    modal: { confirm: (_: string, yes: () => void) => yes() },
    offerUndo: (fn: () => void) => { undo = fn; },
  } as unknown as Ctx;
  removeRecentLive(ctx, 'a', () => {});
  resume.setProfile('outro');
  undo?.();
  expect(resume.recentLive()).toEqual([]);
  resume.setProfile('default');
  expect(resume.recentLive()).toEqual([]);
});

it('remove e restaura também o último canal da sessão', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setLastLive('a', 'Canal');
  let undo: (() => void) | undefined;
  const raw = { anonymous: () => false, profiles: () => '{"auth_pending":false}', take_last_channel: vi.fn(() => 'token'), restore_last_channel: vi.fn() };
  const ctx = { resume, core: { raw }, modal: { confirm: (_: string, yes: () => void) => yes() }, offerUndo: (fn: () => void) => { undo = fn; } } as unknown as Ctx;
  removeRecentLive(ctx, 'a', () => {});
  expect(raw.take_last_channel).toHaveBeenCalledWith('a');
  undo?.();
  expect(raw.restore_last_channel).toHaveBeenCalledWith('token');
});

it('no casco fino (sem user_json), remover e desfazer apagam e restauram as versões irmãs no nativo', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setSiblings({
    epoch: () => 'e1',
    of: (id) => (id === 'f2' ? ['f1'] : id === 'f1' ? ['f2'] : []),
  });
  resume.save({ id: 'f1', kind: 'vod', name: 'Filme (2020) HD' }, 40, 100);
  const e2 = resume.save({ id: 'f2', kind: 'vod', name: 'Filme (2020) DUB' }, 70, 100)!;
  let undo: (() => void) | undefined;
  const raw = {
    anonymous: () => false,
    profiles: () => JSON.stringify({ auth_pending: false }),
    remove_progress: vi.fn(),
    restore_progress: vi.fn(),
  };
  const ctx = {
    resume, core: { raw }, modal: { confirm: (_: string, yes: () => void) => yes() },
    persistUser: vi.fn(), offerUndo: (fn: () => void) => { undo = fn; },
  } as unknown as Ctx;
  removeContinue(ctx, e2, () => {});
  expect(raw.remove_progress).toHaveBeenCalledWith('f2');
  expect(raw.remove_progress).toHaveBeenCalledWith('f1');
  expect(resume.continueList()).toEqual([]);
  undo?.();
  expect(raw.restore_progress).toHaveBeenCalledWith('f2', 70, 100, 100);
  expect(raw.restore_progress).toHaveBeenCalledWith('f1', 40, 100, 100);
});

it('toggleWatched iniciado no perfil adulto não grava série nem episódios no perfil infantil se trocar durante a carga', async () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setProfile('adult');
  let active = 'adult';
  let loaded = false;
  let releaseLoad!: () => void;
  let markStarted!: () => void;
  const loadStarted = new Promise<void>((r) => { markStarted = r; });
  const loader = {
    ensureSeriesInfo: vi.fn(
      () =>
        new Promise<void>((done) => {
          releaseLoad = () => {
            loaded = true;
            done();
          };
          markStarted();
        }),
    ),
  };
  const raw = {
    anonymous: () => false,
    profiles: () => JSON.stringify({ active, auth_pending: false }),
    set_recommendation_watched: vi.fn(),
  };
  const persistUser = vi.fn();
  const toast = vi.fn();
  const ctx = {
    resume,
    loader,
    core: {
      raw,
      seriesInfo: () => ({
        loaded,
        seasons: loaded ? [{ season: 1, episodes: [{ id: 'ep:ser-adult:1' }, { id: 'ep:ser-adult:2' }] }] : [],
      }),
    },
    persistUser,
    toast,
  } as unknown as Ctx;

  const op = toggleWatched(ctx, { id: 'ser-adult', kind: 'series' } as never);
  await loadStarted;
  active = 'kids';
  resume.setProfile('kids');
  releaseLoad();
  await op;

  expect(resume.watchedIds()).toEqual([]);
  expect(raw.set_recommendation_watched).not.toHaveBeenCalled();
  expect(persistUser).not.toHaveBeenCalled();
  expect(toast).not.toHaveBeenCalled();
  resume.setProfile('adult');
  expect(resume.watchedIds()).toEqual([]);
});
