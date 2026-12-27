// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeAdapter, makeController, stubOnline, wasmCore } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2030-01-01T00:00:00Z')); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);

describe('entrar de novo com o servidor ainda fora', () => {
  it('a primeira falha agenda nova tentativa em vez de virar erro final', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    server.error = 'network'; a.drop(); t.p.stopAll();
    t.p.choice = 'resume'; t.play();
    expect(t.p.state).not.toBe('error');
    server.error = null;
    await advance(1000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('mesmo sem ter tocado nesta execução, com poucas tentativas', async () => {
    const server = { error: 'network' as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play();
    await advance(60_000);
    expect(a.open).toHaveBeenCalledTimes(5);
    expect(t.p.state).toBe('error');
    t.p.stopAll();
  });
});

describe('navigator.onLine preso em false', () => {
  it('tenta mesmo assim, pela agenda', async () => {
    stubOnline(false);
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    a.drop();
    await advance(1000);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('não troca um erro permanente por "sem conexão"', async () => {
    stubOnline(false);
    const a = fakeAdapter({ error: 'HTTP 404' });
    const t = makeController(a);
    t.play();
    await advance(60_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(t.p.state).toBe('error');
    expect(wasmCore.diagnostic_key(JSON.stringify({ offline: true, message: t.p.lastError }))).toBe('removed');
    t.p.stopAll();
  });

  it('o evento online antecipa a tentativa', async () => {
    const online = stubOnline(true);
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    server.error = 'network'; a.drop();
    await advance(1000 + 3000 + 6000 + 10_000 + 15_000 + 100);
    const before = a.open.mock.calls.length;
    server.error = null;
    online.fire('online');
    await advance(1000);
    expect(a.open).toHaveBeenCalledTimes(before + 1);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('duração da queda', () => {
  async function outage(ms: number, live = false) {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a, { live });
    t.play(); a.time(600_000);
    server.error = 'network'; a.drop();
    await advance(ms);
    server.error = null;
    await advance(31_000);
    return { a, t, server };
  }

  it.each([5000, 60_000, 300_000])('volta sozinho depois de %i ms fora', async (ms) => {
    const { a, t } = await outage(ms);
    expect(t.p.state).toBe('playing');
    expect(a.opened.at(-1)!.startMs).toBe(598_000);
    expect(a.maxLive).toBe(1);
    t.p.stopAll();
  });

  it('ao vivo também volta', async () => {
    const { t } = await outage(60_000, true);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('depois de uns dez minutos para, e Tentar recomeça no ponto', async () => {
    const { a, t } = await outage(700_000);
    expect(t.p.state).toBe('error');
    const calls = a.open.mock.calls.length;
    await advance(120_000);
    expect(a.open).toHaveBeenCalledTimes(calls);
    t.p.retry();
    expect(t.p.state).toBe('playing');
    expect(a.opened.at(-1)!.startMs).toBe(600_000);
    t.p.stopAll();
  });

  it('um fluxo que volta e cai logo em seguida não repete para sempre', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    for (let i = 0; i < 60 && t.p.state !== 'error'; i++) {
      a.drop();
      // toca de novo por só 2 s antes de cair outra vez
      for (let s = 0; s < 40 && t.p.reconnecting > 0; s++) await advance(1000);
      await advance(2000);
    }
    expect(t.p.state).toBe('error');
    t.p.stopAll();
  });

  it('o orçamento volta depois de tocar de forma estável', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    a.drop(); await advance(1000);
    await advance(60_000);
    a.drop();
    await advance(1000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('recusa logo depois de ter tocado', () => {
  it.each(['HTTP 401', 'HTTP 403'])('%s ganha poucas tentativas espaçadas', async (message) => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    server.error = message; a.drop(message);
    await advance(9999);
    expect(a.open).toHaveBeenCalledTimes(1);
    server.error = null;
    await advance(1);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('para depois de três', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    server.error = 'HTTP 403'; a.drop('HTTP 403');
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(4);
    expect(t.p.state).toBe('error');
    t.p.stopAll();
  });

  it('sem ter tocado, não insiste', async () => {
    const a = fakeAdapter({ error: 'HTTP 403' });
    const t = makeController(a);
    t.play();
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(1);
    t.p.stopAll();
  });
});

describe('falha ambígua de um item que já tocou', () => {
  it('é tratada como rede ao entrar de novo', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000); t.p.stopAll();
    server.error = 'erro de mídia 4';
    t.p.choice = 'resume'; t.play();
    expect(t.p.state).toBe('loading');
    server.error = null;
    await advance(1000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('ao vivo "encerrado" reconecta', async () => {
    const a = fakeAdapter({ error: null });
    const t = makeController(a, { live: true });
    t.play();
    a.events.state('ended');
    await advance(1000);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('uma só conexão e estado limpo', () => {
  it('voltar ao canal com a prévia em espera abre conexão nova', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a, { live: true });
    t.play();
    server.error = 'network'; a.drop();
    t.p.stop(1);
    server.error = null;
    t.play();
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(t.p.state).toBe('playing');
    await advance(600_000);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(a.maxLive).toBe(1);
    t.p.stopAll();
  });

  it('o erro final fecha o reprodutor', async () => {
    const a = fakeAdapter({ error: null });
    const t = makeController(a);
    t.play(); a.stop.mockClear();
    a.events.error('HTTP 404');
    expect(a.stop).toHaveBeenCalled();
    expect(t.p.state).toBe('error');
    t.p.stopAll();
  });

  it('eventos atrasados do reprodutor não desfazem a espera', () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play(); a.time(600_000);
    server.error = 'network'; a.drop();
    a.events.state('paused');
    a.events.time(0, 0);
    expect(t.p.state).toBe('loading');
    expect(t.saved()!.pos).toBe(600);
    t.p.stopAll();
  });
});

describe('o que o resto do app enxerga durante a reconexão', () => {
  it('nunca vê erro nem ocioso enquanto há nova tentativa agendada', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    // o adaptador real avisa "idle" ao ser parado
    a.stop.mockImplementation(() => { a.pos = 0; a.events.state('idle'); });
    const t = makeController(a);
    t.play(); a.time(600_000);
    const seen: string[] = [];
    t.p.onChange(() => seen.push(t.p.state));
    server.error = 'network'; a.drop();
    await advance(5000);
    server.error = null;
    await advance(10_000);
    expect(seen.filter((s) => s === 'error' || s === 'idle')).toEqual([]);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('arquivo local depois de um fluxo que falhou', () => {
  it('a falha do arquivo ainda é mostrada', async () => {
    const a = fakeAdapter({ error: null });
    const t = makeController(a);
    t.play(); a.events.error('HTTP 404');
    a.open.mockImplementationOnce(async () => { a.events.state('error'); a.events.error('erro de mídia 3'); });
    await t.p.playLocalFile('Gravação', 'file:///rec.ts');
    expect(t.p.state).toBe('error');
    expect(a.open).toHaveBeenCalledTimes(2);
    t.p.stopAll();
  });
});
