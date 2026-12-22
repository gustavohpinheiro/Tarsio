// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { bootStages, setBootStage, subscribeBootStages } from '../src/core/boot-metrics';

describe('boot stages', () => {
  it('publishes snapshots and stops notifying after unsubscribe', () => {
    const seen: number[] = [];
    const unsubscribe = subscribeBootStages(stages => {
      const stage = stages.find(value => value.id === 'test');
      if (stage) seen.push(stage.percent);
    });
    setBootStage({ id: 'test', label: 'boot.catalog', status: 'running', percent: 25 });
    setBootStage({ id: 'test', label: 'boot.catalog', status: 'done', percent: 120 });
    unsubscribe();
    setBootStage({ id: 'test', label: 'boot.catalog', status: 'done', percent: 50 });
    expect(seen).toEqual([25, 100]);
    expect(bootStages().find(value => value.id === 'test')?.percent).toBe(50);
  });
});
