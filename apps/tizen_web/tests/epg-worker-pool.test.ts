// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const opened: Array<{ close: () => void; closed: ReturnType<typeof vi.fn> }> = [];
vi.mock('../src/core/worker-gate', () => ({
  openExclusiveWorker: vi.fn(async () => { await Promise.resolve(); const closed = vi.fn(); const worker = { close: () => closed(), closed }; opened.push(worker); return worker; }),
}));

import { GuideWorkerPool } from '../src/core/epg-worker';

describe('worker único do guia', () => {
  beforeEach(() => { opened.length = 0; vi.useFakeTimers(); });
  afterEach(() => vi.useRealTimers());

  it('abre um só worker para usos simultâneos e sequenciais e o encerra ocioso', async () => {
    const pool = new GuideWorkerPool({ diagnostics: () => false, idleMs: 1000 });
    const seen: unknown[] = [];
    await Promise.all([1, 2, 3].map(() => pool.use(async worker => { seen.push(worker); })));
    await pool.use(async worker => { seen.push(worker); });
    expect(opened).toHaveLength(1);
    expect(new Set(seen).size).toBe(1);
    expect(pool.isOpen).toBe(true);
    await vi.advanceTimersByTimeAsync(1001);
    expect(opened[0].closed).toHaveBeenCalledTimes(1);
    expect(pool.isOpen).toBe(false);
    await pool.use(async () => {});
    expect(opened).toHaveLength(2);
  });

  it('não solta o worker enquanto alguém o usa (a vaga só é cedida ociosa)', async () => {
    const pool = new GuideWorkerPool({ diagnostics: () => false, idleMs: 1000 });
    let release!: () => void;
    const busy = pool.use(() => new Promise<void>(resolve => { release = resolve; }));
    await vi.advanceTimersByTimeAsync(10);
    expect(pool.closeIfIdle()).toBe(false);
    release(); await busy;
    expect(pool.closeIfIdle()).toBe(true);
    expect(opened[0].closed).toHaveBeenCalledTimes(1);
  });
});
