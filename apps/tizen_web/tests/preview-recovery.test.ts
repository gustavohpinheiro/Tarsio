// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeAdapter, makeController, stubOnline } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2030-01-01T00:00:00Z')); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const box = { x: 0, y: 0, w: 640, h: 360 };

function previewing(extra: Record<string, unknown> = {}) {
  const server = { error: null as string | null };
  const a = fakeAdapter(server);
  const t = makeController(a, { live: true });
  const visible: boolean[] = [];
  Object.assign((t.p as unknown as { d: Record<string, unknown> }).d, { onVideoVisibilityChanged: (v: boolean) => visible.push(v), ...extra });
  t.p.preview('v1', box);
  return { a, t, server, visible };
}

describe('prévia do Ao vivo depois de uma queda', () => {
  it('volta sozinha quando a rede volta 30 s depois do erro', async () => {
    const { a, t, server } = previewing();
    server.error = 'network'; a.drop();
    await advance(30_000);
    expect(t.p.state).toBe('loading');
    server.error = null;
    await advance(35_000);
    expect(t.p.state).toBe('playing');
    expect(t.p.isPreview()).toBe(true);
    expect(a.maxLive).toBe(1);
    t.p.stopAll();
  });

  it('travada também volta', async () => {
    const { a, t } = previewing();
    a.events.state('buffering');
    await advance(15_000 + 3000);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('o orçamento é pequeno: depois mostra o erro, sem quadro congelado nem conexão', async () => {
    const { a, t, server, visible } = previewing();
    server.error = 'network'; a.drop();
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(5);
    expect(t.p.state).toBe('error');
    expect(visible.at(-1)).toBe(false);
    expect(a.live).toBe(0);
    t.p.stopAll();
  });

  it('um canal que nunca tocou tenta pouco, e uma recusa não é repetida', async () => {
    const cold = fakeAdapter({ error: 'network' });
    const t = makeController(cold, { live: true });
    t.p.preview('v1', box);
    await advance(600_000);
    expect(cold.open).toHaveBeenCalledTimes(3);
    t.p.stopAll();

    const { a, t: refused, server } = previewing();
    server.error = 'HTTP 403'; a.drop('HTTP 403');
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    refused.p.stopAll();
  });

  it('não abre enquanto outra coisa usa a conexão', async () => {
    let busy = false;
    const { a, t, server } = previewing({ castActive: () => busy });
    server.error = 'network'; a.drop();
    server.error = null; busy = true;
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(t.p.state).toBe('idle');
  });

  it('sair da prévia cancela; o evento online antecipa', async () => {
    const online = stubOnline(true);
    const { a, t, server } = previewing();
    server.error = 'network'; a.drop();
    await advance(3000 + 100);
    server.error = null; online.fire('online');
    await advance(1000);
    expect(t.p.state).toBe('playing');
    server.error = 'network'; a.drop();
    t.p.stopPreview();
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(3);
  });
});
