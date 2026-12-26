// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { recordingEndKey } from '../src/core/recorder';
import { AvPlayAdapter } from '../src/player/avplay';
import { PlayerScreen } from '../src/ui/screens/player';
import { FakeAvPlay, fakeAdapter, makeController, wasmCore } from './support/playback-fakes';

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2030-01-01T00:00:00Z')); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const MIN = 60_000;

/** Um filme tocando há um tempo no ponto `ms`. */
function watching(ms = 3_000_000, extra: Record<string, unknown> = {}) {
  const server = { error: null as string | null };
  const a = fakeAdapter(server);
  const t = makeController(a);
  Object.assign((t.p as any).d, extra);
  t.play(); a.time(ms);
  return { server, a, t };
}

/** A próxima abertura fica esperando o servidor: nem toca, nem falha. */
function hangNextOpen(a: ReturnType<typeof fakeAdapter>) {
  a.open.mockImplementationOnce(async () => { a.pos = 0; a.dur = 0; a.events.state?.('loading'); });
}

describe('busca enquanto reabre', () => {
  it('"+10 s" durante a tentativa não troca o ponto guardado por 10 s', async () => {
    const { a, t } = watching();
    hangNextOpen(a);
    a.drop();
    await advance(1000);
    t.p.seekBy(10_000);
    expect(t.p.position()).toBe(3_000_000);
    expect(a.seekTo).not.toHaveBeenCalled();
    t.p.stopAll();
  });

  it('depois de voltar, soma ao ponto guardado mesmo antes de o reprodutor chegar nele', async () => {
    const { a, t } = watching();
    a.open.mockImplementationOnce(async () => { a.pos = 0; a.dur = 3_600_000; a.events.state?.('playing'); });
    a.drop();
    await advance(1000);
    t.p.seekBy(10_000);
    expect(a.seekTo).toHaveBeenLastCalledWith(3_010_000);
    t.p.stopAll();
  });

  function screen(position: number) {
    const pb = { live: false, currentId: 'ep:s:1', position: () => position, seekTo: vi.fn(), seekBy: vi.fn(), adapter: { position: () => 0, duration: () => 3_600_000 } };
    const prefs = { introBySeries: {} as Record<string, unknown>, manualSkipSeconds: 85 };
    const self = {
      ctx: { playback: pb, prefs: () => prefs, core: { raw: wasmCore }, savePrefs: vi.fn(), toast: vi.fn() },
      seriesId: () => 's', manualSkipSeconds: () => 85, subtitleQueue: { clear() {} }, noteCorner() {}, draw() {},
      seekDirection: 0, seekTarget: null as number | null, seekCount: 0, timeline: false, seekTimer: undefined, finishSeek() {},
    };
    const call = (name: string, ...args: unknown[]) => (PlayerScreen.prototype as any)[name].apply(self, args);
    return { pb, prefs, self, call };
  }

  it('a barra de busca parte do ponto guardado', () => {
    const s = screen(3_000_000);
    s.call('previewSeek', 1);
    expect(s.self.seekTarget).toBeGreaterThan(3_000_000);
  });

  it('pular a abertura usa o ponto guardado, não o zero de um reprodutor fechado', () => {
    const s = screen(3_000_000);
    expect(s.call('canManualSkip', 's', false)).toBe(false);
    s.prefs.introBySeries.s = { startMs: 0, endMs: 90_000 };
    expect(s.call('introTarget')).toBeNull();
  });
});

describe('filme que "acaba" no meio', () => {
  it('duas vezes no mesmo ponto: para, não dá por visto e guarda o ponto real', async () => {
    const { a, t } = watching(1_800_000);
    const finished = vi.fn();
    t.p.onFinished(finished);
    a.events.state('ended');
    await advance(1000);
    a.time(1_800_000);
    a.events.state('ended');
    await advance(60_000);
    expect(t.saved()?.done).toBeFalsy();
    expect(Math.abs((t.saved()?.pos ?? 0) - 1800)).toBeLessThanOrEqual(5);
    expect(finished).not.toHaveBeenCalled();
    expect(t.p.state).toBe('error');
    expect(a.live).toBe(0);
    t.p.stopAll();
  });
});

describe('a queda antiga se encerra pelo tempo tocado, somado', () => {
  it('com travadinhas a cada 25 s, onze minutos depois uma queda ainda reconecta', async () => {
    const { a, t } = watching();
    a.drop();
    await advance(1000);
    for (let i = 0; i < 24; i++) {
      await advance(25_000);
      a.events.state('buffering'); await advance(2000); a.events.state('playing');
    }
    a.drop();
    expect(t.p.state).not.toBe('error');
    await advance(1000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it('dez segundos tocando e onze minutos pausado não gastam o prazo', async () => {
    const { a, t } = watching();
    a.drop();
    await advance(1000);
    await advance(10_000);
    a.events.state('paused');
    await advance(11 * MIN);
    a.events.state('playing');
    a.drop();
    expect(t.p.state).not.toBe('error');
    // segunda tentativa da mesma queda (só 10 s tocados): espera de 3 s
    await advance(3000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('filme pausado', () => {
  it('que cai continua pausado, sem tentativas, e reabre no ponto ao tocar', async () => {
    const { a, t } = watching();
    a.events.state('paused');
    a.drop();
    await advance(10 * MIN);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(t.p.state).toBe('paused');
    expect(a.live).toBe(0);
    expect(t.p.position()).toBe(3_000_000);
    t.p.togglePause();
    await advance(0);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(a.opened[1].startMs).toBeGreaterThanOrEqual(2_998_000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });

  it.each(['na espera', 'na tentativa'])('pausa pedida %s é respeitada', async (when) => {
    const { server, a, t } = watching();
    if (when === 'na tentativa') hangNextOpen(a); else server.error = 'network';
    a.drop();
    await advance(when === 'na tentativa' ? 1000 : 500);
    const opens = a.open.mock.calls.length;
    t.p.togglePause();
    await advance(10 * MIN);
    expect(a.open).toHaveBeenCalledTimes(opens);
    expect(t.p.state).toBe('paused');
    server.error = null;
    t.p.togglePause();
    await advance(0);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('limite de conexões do painel (456/458)', () => {
  it.each(['HTTP 456', 'ERROR_CODE_IO_BAD_HTTP_STATUS HTTP 458'])('%s depois de tocar: espera espaçada', async (message) => {
    const { server, a, t } = watching();
    server.error = message;
    a.drop(message);
    await advance(9000);
    expect(a.open).toHaveBeenCalledTimes(1);
    await advance(1000);
    expect(a.open).toHaveBeenCalledTimes(2);
    server.error = null;
    await advance(30_000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('servidor que ignora a busca', () => {
  it('o ponto antigo fica até o vídeo passar dele', async () => {
    const { a, t } = watching();
    a.open.mockImplementationOnce(async () => { a.pos = 0; a.dur = 3_600_000; a.events.state?.('playing'); });
    a.drop();
    await advance(1000);
    for (let s = 1; s <= 120; s++) { await advance(1000); a.time(s * 1000); }
    t.p.saveProgress(true);
    expect(t.saved()?.pos).toBe(3000);
    a.time(3_001_000);
    t.p.saveProgress(true);
    expect(t.saved()?.pos).toBe(3001);
    t.p.stopAll();
  });
});

describe('gravação cortada por uma queda', () => {
  it('o controlador avisa antes de fechar o reprodutor', () => {
    const order: string[] = [];
    const { a, t } = watching(3_000_000, { onDropped: (id: string) => order.push('dropped ' + id) });
    a.stop.mockImplementation(() => { order.push('stop'); });
    a.drop();
    expect(order.slice(0, 2)).toEqual(['dropped v1', 'stop']);
    t.p.stopAll();
  });

  it('aparece como interrompida, não como concluída', () => {
    expect(recordingEndKey({ status: 'stopped' }, 'interrupted')).toBe('rec.interrupted');
    expect(recordingEndKey({ status: 'completed' }, undefined)).toBe('rec.completed');
  });
});

describe('AVPlay suspenso que cai enquanto pausado sob o cartão', () => {
  it('fecha o reprodutor, marca reopenFailed, mantém o cartão pausado e só reabre no OK', async () => {
    const api = new FakeAvPlay();
    const adapter = new AvPlayAdapter(api.api(), wasmCore);
    const visible = vi.fn();
    const { p, play, saved } = makeController(adapter);
    (p as any).d.onVideoVisibilityChanged = visible;

    play();
    await advance(60);
    expect(p.state).toBe('playing');
    api.seekTo(125_000);
    api.listener.oncurrentplaytime?.(125_000);

    p.suspendForBackground();
    expect(api.state).toBe('NONE');

    p.resumeFromBackground();
    await advance(60);
    expect(p.suspended?.reopenReady).toBe(true);
    expect(p.state).toBe('paused');
    expect(api.opens).toBe(2);

    // Servidor fecha a conexão pausada sob o cartão de pausa
    api.state = 'IDLE';
    api.listener.onerror?.('PLAYER_ERROR_CONNECTION_FAILED');
    await advance(60_000);

    expect(api.opens).toBe(2);
    expect(api.state).toBe('NONE');
    expect(p.state).toBe('paused');
    expect(p.suspended).not.toBeNull();
    expect(p.suspended?.reopenReady).toBe(false);
    expect(p.suspended?.reopenFailed).toBe(true);
    expect(visible).toHaveBeenLastCalledWith(false);
    expect(saved()?.pos).toBe(125);

    // Usuário aperta OK no cartão: reabre tocando do ponto salvo
    p.resumeSuspended();
    await advance(60);
    expect(api.opens).toBe(3);
    expect(p.suspended).toBeNull();
    expect(p.state).toBe('playing');
    expect(api.timeMs).toBe(125_000);
    p.stopAll();
  });
});

describe('catch-up pausado que cai', () => {
  it('estaciona sem reabrir sozinho e retoma no ponto ao pedir play', async () => {
    const { a, t } = watching();
    t.p.stopAll();
    t.p.overrideNext = 'http://127.0.0.1/catchup/1.ts';
    t.play();
    expect(t.p.isCatchup()).toBe(true);
    a.time(60_000, 1_800_000);
    a.events.state('paused');
    a.drop();
    await advance(10 * MIN);
    expect(a.open).toHaveBeenCalledTimes(2);
    expect(t.p.state).toBe('paused');
    expect(a.live).toBe(0);
    expect(t.p.position()).toBe(60_000);

    t.p.togglePause();
    await advance(0);
    expect(a.open).toHaveBeenCalledTimes(3);
    expect(a.opened[2].startMs).toBeGreaterThanOrEqual(58_000);
    expect(t.p.state).toBe('playing');
    t.p.stopAll();
  });
});

describe('filme estacionado preserva duração e permite buscar sem abrir conexão', () => {
  it('seekToFraction, previewSeek e tempo total usam a última duração conhecida', async () => {
    const { a, t } = watching(1_800_000);
    a.events.state('paused');
    a.drop();
    expect(a.dur).toBe(0);
    expect(a.live).toBe(0);

    expect(t.p.duration()).toBe(3_600_000);
    t.p.seekToFraction(0.75);
    expect(t.p.position()).toBe(2_700_000);
    expect(t.saved()?.pos).toBe(2700);
    expect(a.open).toHaveBeenCalledTimes(1);
    expect(a.seekTo).not.toHaveBeenCalled();

    const tDur = { textContent: '' } as unknown as HTMLElement;
    const screenObj = {
      ctx: { playback: t.p, prefs: () => ({}), core: { raw: wasmCore }, savePrefs: vi.fn(), toast: vi.fn() },
      seekDirection: 0, seekTarget: null as number | null, seekCount: 0, timeline: false, seekTimer: undefined,
      finishSeek() {}, draw() {}, tDur,
    };
    (PlayerScreen.prototype as any).previewSeek.call(screenObj, 1);
    expect(screenObj.seekTarget).toBeGreaterThan(2_700_000);
    t.p.stopAll();
  });
});

describe('reproduzir gravação local após queda em filme', () => {
  it('zera floorMs, lastPosMs e lastDurMs e mantém o ponto salvo do filme em 50 min', async () => {
    const server = { error: null as string | null };
    const a = fakeAdapter(server);
    const t = makeController(a);
    t.play();
    a.time(3_000_000, 7_200_000); // 50 min de 2 h

    server.error = 'network';
    a.drop();
    await advance(1000); // uma reabertura falha, deixando floorMs armado
    expect(a.open).toHaveBeenCalledTimes(2);

    t.p.saveProgress(true);
    t.p.stopAll();
    expect(t.saved()?.pos).toBe(3000);

    server.error = null;
    await t.p.playLocalFile('Gravacao', 'file:///recordings/ch.ts');
    a.time(5_000, 0);
    expect(t.p.position()).toBe(5_000);
    expect(t.p.duration()).toBe(0);

    t.p.seekBy(10_000);
    expect(a.seekTo).toHaveBeenLastCalledWith(15_000);
    expect(t.saved()?.pos).toBe(3000);
    t.p.stopAll();
  });
});
