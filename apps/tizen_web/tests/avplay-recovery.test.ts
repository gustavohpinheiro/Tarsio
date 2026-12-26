// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AvPlayAdapter } from '../src/player/avplay';
import { FakeAvPlay, wasmCore } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const opts = { live: false, bufferMs: 1000 };

describe('AVPlay: estado nativo preso depois de uma queda', () => {
  async function playing() {
    const av = new FakeAvPlay();
    const adapter = new AvPlayAdapter(av.api(), wasmCore);
    const first = adapter.open('one', opts);
    await advance(100); await first;
    return { av, adapter };
  }

  it('abre de novo mesmo que o close() da abertura anterior tenha falhado', async () => {
    const { av, adapter } = await playing();
    av.closeFailures = 1;
    adapter.stop(true);
    const second = adapter.open('two', opts);
    second.catch(() => undefined);
    await advance(100);
    await expect(second).resolves.toBeUndefined();
    expect(av.state).toBe('PLAYING');
  });

  it('uma falha na configuração não deixa o objeto aberto', async () => {
    const { av, adapter } = await playing();
    adapter.stop(true);
    av.configFailures = 1;
    await expect(adapter.open('two', opts)).rejects.toThrow();
    expect(av.state).toBe('NONE');
    const third = adapter.open('three', opts);
    third.catch(() => undefined);
    await advance(100);
    await expect(third).resolves.toBeUndefined();
  });

  it('parar fecha um objeto que ficou aberto sem o adaptador saber', async () => {
    const { av, adapter } = await playing();
    av.closeFailures = 2;
    adapter.stop(true);
    adapter.stop(true);
    expect(av.state).toBe('NONE');
  });
});
