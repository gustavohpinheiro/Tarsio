// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';

describe('sessão anônima da retomada', () => {
  it('preserva o histórico anterior e volta ao normal em uma nova sessão', () => {
    const kv = new MemoryKV();
    const store = new Store(kv);
    const resume = new ResumeStore(store, () => 100);
    const movie = { id: 'filme', kind: 'vod' as const, name: 'Filme' };
    resume.save(movie, 40, 100);
    resume.setLastLive('a', 'Canal A');
    resume.setAnonymous(true);
    resume.save(movie, 80, 100);
    resume.save({ ...movie, id: 'outro' }, 99, 100);
    resume.setLastLive('b', 'Canal B');
    expect(resume.get('filme')?.pos).toBe(40);
    expect(resume.isWatched('outro')).toBe(false);
    expect(resume.lastLive()?.id).toBe('a');
    expect(resume.recentLive().map(x => x.id)).toEqual(['a']);
    const reopened = new ResumeStore(store, () => 200);
    reopened.save(movie, 80, 100);
    expect(reopened.get('filme')?.pos).toBe(80);
  });

  it('consulta o núcleo e permite ações manuais em modo anônimo', () => {
    let anonymous = false;
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 100, () => anonymous);
    const movie = { id: 'filme', kind: 'vod' as const, name: 'Filme' };
    resume.save(movie, 40, 100);
    anonymous = true;
    resume.save(movie, 80, 100);
    expect(resume.get('filme')?.pos).toBe(40);
    resume.setWatched('outro', true);
    expect(new ResumeStore(store, () => 100).isWatched('outro')).toBe(true);
    resume.remove('filme');
    expect(new ResumeStore(store, () => 100).get('filme')).toBeUndefined();
  });

  it('remove e desfaz canais sem afetar outro perfil, e limpa somente o perfil ativo', () => {
    const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
    resume.setLastLive('a', 'Canal A');
    resume.setLastLive('b', 'Canal B');
    const removed = resume.removeRecentLive('b')!;
    expect(resume.recentLive().map(x => x.id)).toEqual(['a']);
    expect(resume.lastLive()).toBeNull();
    resume.setProfile('outro');
    resume.setLastLive('c', 'Canal C');
    expect(resume.restoreRecentLive(removed)).toBe(false);
    resume.clearHistory();
    resume.setProfile('default');
    expect(resume.restoreRecentLive(removed)).toBe(true);
    expect(resume.recentLive().map(x => x.id)).toEqual(['b', 'a']);
    expect(resume.lastLive()?.id).toBe('b');
  });

  it('restaura assistidos e suas datas apenas no perfil original', () => {
    const store = new Store(new MemoryKV());
    const resume = new ResumeStore(store, () => 100);
    const entry = { id: 'f', kind: 'vod' as const, name: 'Filme' };
    resume.save(entry, 100, 100);
    resume.setWatched('manual', true);
    const saved = resume.snapshotWatched(['f', 'manual']);
    resume.setWatchedMany(['f', 'manual'], false);
    expect(resume.watchedIds()).toEqual([]);
    resume.setProfile('outro');
    expect(resume.restoreWatched(saved)).toBe(false);
    resume.setProfile('default');
    expect(resume.restoreWatched(saved)).toBe(true);
    expect(resume.isWatched('f')).toBe(true);
    expect(resume.isWatched('manual')).toBe(true);
    expect(resume.watchedTimestamp('manual')).toBe(100);
    const beforeNewPlayback = resume.snapshotWatched(['f']);
    resume.setWatched('f', false);
    resume.save(entry, 50, 100);
    resume.restoreWatched(beforeNewPlayback);
    expect(resume.get('f')?.pos).toBe(50);
    expect(resume.isWatched('f')).toBe(false);
  });

  it('isola e limpa a última categoria de canais por perfil', () => {
    const store = new Store(new MemoryKV());
    store.save('prefs', { lastLiveCategory: 'legado' });
    const resume = new ResumeStore(store, () => 100);
    expect(resume.lastLiveCategory()).toBe('legado');
    resume.setAnonymous(true);
    resume.setLastLiveCategory('privado');
    expect(resume.lastLiveCategory()).toBe('legado');
    resume.setAnonymous(false);
    resume.setProfile('outro');
    expect(resume.lastLiveCategory()).toBe('');
    resume.setLastLiveCategory('outro');
    resume.clearHistory();
    expect(resume.lastLiveCategory()).toBe('');
    resume.setProfile('default');
    expect(resume.lastLiveCategory()).toBe('legado');
    resume.clearHistory();
    expect(resume.lastLiveCategory()).toBe('');
  });
});
