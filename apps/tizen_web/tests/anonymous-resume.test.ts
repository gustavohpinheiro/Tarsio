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
});
