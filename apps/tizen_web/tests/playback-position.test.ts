// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeAdapter, makeController, stubOnline } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2030-01-01T00:00:00Z')); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);

describe('ponto do filme', () => {
  function playingAt(ms: number, options: Parameters<typeof makeController>[1] = {}, dur = 3_600_000) {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a, options);
    t.play(); a.time(ms, dur);
    return { a, t, server };
  }

  it('é gravado na queda, também sem duração conhecida (usa a do catálogo)', () => {
    const { a, t, server } = playingAt(600_000, { item: { id: 'v1', kind: 'vod', name: 'Filme', dur: 5400 } }, 0);
    server.error = 'network'; a.drop();
    expect(t.saved()).toMatchObject({ pos: 600, dur: 5400 });
    t.p.stopAll();
  });

  it('é gravado mesmo sem nenhuma duração', () => {
    const { a, t, server } = playingAt(600_000, {}, 0);
    server.error = 'network'; a.drop();
    expect(t.saved()).toMatchObject({ pos: 600, dur: 0 });
    expect(t.p.resumeEntryFor('v1')?.pos).toBe(600);
    t.p.stopAll();
  });

  it('uma reabertura que ainda não chegou lá não o sobrescreve', async () => {
    const { a, t } = playingAt(600_000);
    a.drop();
    await advance(1000);
    a.time(0);
    await advance(6000);
    a.time(4000);
    t.p.saveProgress(true);
    expect(t.saved()!.pos).toBe(600);
    t.p.stopAll();
  });

  it('não muda quando a reabertura falha, mesmo que o reprodutor informe zero', async () => {
    const { a, t, server } = playingAt(600_000);
    server.error = 'network'; a.drop();
    await advance(20_000);
    t.p.saveProgress(true);
    t.p.stopAll();
    expect(t.saved()!.pos).toBe(600);
    t.p.choice = 'resume'; server.error = null; t.play();
    expect(a.opened.at(-1)!.startMs).toBe(600_000);
    t.p.stopAll();
  });

  it('sair durante a espera cancela tudo e conserva o ponto', async () => {
    const { a, t, server } = playingAt(600_000);
    server.error = 'network'; a.drop();
    t.p.saveProgress(true); t.p.stopAll();
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(t.saved()!.pos).toBe(600);
  });

  it('ocultar o app durante a espera guarda o ponto e não reabre', async () => {
    const { a, t, server } = playingAt(600_000);
    server.error = 'network'; a.drop();
    t.p.suspendForBackground();
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(t.saved()!.pos).toBe(600);
    expect(t.p.suspended?.posMs).toBe(600_000);
    t.p.stopAll();
  });

  it('a busca voluntária para trás continua valendo', () => {
    const { a, t } = playingAt(600_000);
    a.time(100_000);
    t.p.saveProgress(true);
    expect(t.saved()!.pos).toBe(100);
    t.p.stopAll();
  });

  it('um "fim" muito antes do fim é uma queda, não um filme visto', async () => {
    const { a, t } = playingAt(600_000);
    a.events.state('ended');
    expect(t.saved()).toMatchObject({ pos: 600, done: false });
    await advance(1000);
    expect(a.open).toHaveBeenCalledTimes(2);
    t.p.stopAll();
  });

  it('o mesmo "fim" repetido no mesmo ponto para ali, sem dar por visto', async () => {
    const { a, t } = playingAt(600_000);
    a.events.state('ended');
    await advance(1000);
    a.time(600_000);
    a.events.state('ended');
    expect(t.p.state).toBe('error');
    expect(t.saved()!.done).toBeFalsy();
    t.p.stopAll();
  });

  it('o fim de verdade continua marcando como visto', () => {
    const { a, t } = playingAt(3_599_000);
    a.events.state('ended');
    expect(t.p.state).toBe('ended');
    expect(t.saved()!.done).toBe(true);
    t.p.stopAll();
  });
});

describe('ponto do filme: buscas e rede', () => {
  async function reopening() {
    const a = fakeAdapter({ error: null });
    const t = makeController(a);
    t.play(); a.time(600_000);
    a.drop();
    return { a, t };
  }

  it('buscar durante a espera não troca o ponto', async () => {
    const { a, t } = await reopening();
    t.p.seekBy(10_000);
    t.p.saveProgress(true);
    expect(t.saved()!.pos).toBe(600);
    await advance(1000);
    expect(a.opened.at(-1)!.startMs).toBe(598_000);
    t.p.stopAll();
  });

  it('buscar para trás logo depois de reabrir vale', async () => {
    const { a, t } = await reopening();
    await advance(1000);
    t.p.seekTo(60_000);
    a.time(61_000);
    t.p.saveProgress(true);
    expect(t.saved()!.pos).toBe(61);
    t.p.stopAll();
  });

  it('se o servidor ignora o salto, o ponto antigo continua guardado', async () => {
    const { a, t } = await reopening();
    await advance(1000);
    for (let ms = 1000; ms <= 62_000; ms += 1000) a.time(ms);
    t.p.saveProgress(true);
    expect(t.saved()!.pos).toBe(600);
    t.p.stopAll();
  });
});

describe('perda de rede', () => {
  it('o evento offline grava o ponto na hora', () => {
    const online = stubOnline(true);
    const a = fakeAdapter({ error: null });
    const t = makeController(a);
    t.play(); vi.advanceTimersByTime(5000); a.time(600_000); a.time(603_000);
    expect(t.saved()!.pos).toBe(600);
    online.fire('offline');
    expect(t.saved()!.pos).toBe(603);
    t.p.stopAll();
  });
});
