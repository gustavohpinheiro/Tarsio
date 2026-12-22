// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';

describe('dados de retomada por perfil', () => {
  it('preserva os dados legados no padrão e isola assistidos, retomada e último canal', () => {
    const kv = new MemoryKV();
    const resume = new ResumeStore(new Store(kv), () => 100);
    resume.save({ id: 'filme', kind: 'vod', name: 'Filme' }, 40, 100);
    resume.setWatched('visto', true);
    resume.setLastLive('canal', 'Canal');
    resume.setProfile('ana');
    expect(resume.continueList()).toEqual([]);
    expect(resume.watchedIds()).toEqual([]);
    expect(resume.lastLive()).toBeNull();
    resume.setWatched('outro', true);
    resume.setProfile('default');
    expect(resume.continueList().map(e => e.id)).toEqual(['filme']);
    expect(resume.watchedIds()).toContain('visto');
    expect(resume.watchedIds()).not.toContain('outro');
    expect(resume.lastLive()?.id).toBe('canal');
  });
});
