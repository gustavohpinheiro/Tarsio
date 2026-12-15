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
    resume.setWatched('filme', true);
    resume.setWatchedMany(['outro'], true);
    resume.remove('filme');
    resume.setLastLive('b', 'Canal B');
    expect(resume.get('filme')?.pos).toBe(40);
    expect(resume.isWatched('outro')).toBe(false);
    expect(resume.lastLive()?.id).toBe('a');
    expect(resume.recentLive().map(x => x.id)).toEqual(['a']);
    const reopened = new ResumeStore(store, () => 200);
    reopened.save(movie, 80, 100);
    expect(reopened.get('filme')?.pos).toBe(80);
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
  });
});
