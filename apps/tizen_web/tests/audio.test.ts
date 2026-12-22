// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  audioPlan, audioPlanJson, COMPRESSORS, DEFAULT_AUDIO, EQ_BANDS, EQ_GAINS, EQ_PRESETS, GAIN_STEPS, isNeutralAudio,
  NORMALIZATIONS, readCoreAudio, sanitizeAudio, type AudioPrefs,
} from '../src/core/audio';
import { browserMakeupDb, dbToLinear, desktopBrowser, sameOriginMedia, WebAudioChain, type AudioContextLike, type BiquadLike, type CompressorLike, type GainLike, type NodeLike } from '../src/player/webaudio';
import { AndroidPlayerAdapter, type NativeBridge } from '../src/player/android';
import { Html5Adapter } from '../src/player/html5';
import { AvPlayAdapter, type AvPlayApi } from '../src/player/avplay';
import { gainLabel, SettingsScreen } from '../src/ui/screens/settings';
import { rowOf } from '../src/ui/strings';

const night: AudioPrefs = { normalization: 'night', equalizer: 'voice', gainDb: 4 };

describe('modelo da preferência de áudio', () => {
  it('o padrão é neutro e valores inválidos voltam ao padrão', () => {
    expect(isNeutralAudio(DEFAULT_AUDIO)).toBe(true);
    expect(sanitizeAudio(undefined)).toEqual(DEFAULT_AUDIO);
    expect(sanitizeAudio('x')).toEqual(DEFAULT_AUDIO);
    expect(sanitizeAudio({ normalization: 'turbo', equalizer: 'rock', gainDb: 'alto' })).toEqual(DEFAULT_AUDIO);
    expect(sanitizeAudio({ normalization: 'night', equalizer: 'cinema', gainDb: 5 })).toEqual({ normalization: 'night', equalizer: 'cinema', gainDb: 5 });
  });

  it('a amplificação fica entre 0 e +12 dB, em inteiros', () => {
    expect(sanitizeAudio({ gainDb: 40 }).gainDb).toBe(12);
    expect(sanitizeAudio({ gainDb: -3 }).gainDb).toBe(0);
    expect(sanitizeAudio({ gainDb: 5.6 }).gainDb).toBe(6);
    expect(sanitizeAudio({ gainDb: NaN }).gainDb).toBe(0);
    expect(GAIN_STEPS[0]).toBe(0);
    expect(GAIN_STEPS[GAIN_STEPS.length - 1]).toBe(12);
  });

  it('todo perfil do equalizador tem uma faixa de ganho por banda e nenhuma passa de ±12 dB', () => {
    expect(EQ_PRESETS).toEqual(['flat', 'voice', 'bass', 'treble', 'cinema']);
    for (const p of EQ_PRESETS) {
      expect(EQ_GAINS[p]).toHaveLength(EQ_BANDS.length);
      for (const g of EQ_GAINS[p]) expect(Math.abs(g)).toBeLessThanOrEqual(12);
    }
    expect(EQ_GAINS.flat.every((g) => g === 0)).toBe(true);
    // Voz/Diálogo realça a faixa da fala e corta os graves
    expect(EQ_GAINS.voice[0]).toBeLessThan(0);
    expect(EQ_GAINS.voice[2]).toBeGreaterThan(0);
    expect(NORMALIZATIONS).toEqual(['off', 'light', 'night']);
  });

  it('o plano soma a compensação do compressor ao amplificador e sempre leva o limitador', () => {
    expect(audioPlan(DEFAULT_AUDIO)).toBeNull();
    expect(audioPlanJson(DEFAULT_AUDIO)).toBe('{}');
    const plan = audioPlan(night)!;
    expect(plan.comp).toEqual(COMPRESSORS.night);
    expect(plan.gainDb).toBe(4 + COMPRESSORS.night.makeupDb);
    expect(plan.eq).toEqual(EQ_GAINS.voice);
    expect(plan.limitDb).toBeLessThan(0);
    const gainOnly = audioPlan({ normalization: 'off', equalizer: 'flat', gainDb: 12 })!;
    expect(gainOnly.comp).toBeNull();
    expect(gainOnly.gainDb).toBe(12);
    // "Noturna" comprime mais que "Leve"
    expect(COMPRESSORS.night.ratio).toBeGreaterThan(COMPRESSORS.light.ratio);
    expect(COMPRESSORS.night.thresholdDb).toBeLessThan(COMPRESSORS.light.thresholdDb);
  });

  it('o JSON da ponte é exatamente o que o Android lê (contrato com AudioProcessorTest.kt)', () => {
    expect(audioPlanJson(night)).toBe(
      '{"comp":{"th":-32,"knee":12,"ratio":6,"att":0.005,"rel":0.3},"eq":[-3,0,3,3,-1],'
      + '"bands":[["lowshelf",120,0.707],["peaking",500,1],["peaking",1500,1],["peaking",4000,1],["highshelf",8000,0.707]],"gain":10,"limit":-1}',
    );
    expect(JSON.parse(audioPlanJson({ normalization: 'off', equalizer: 'bass', gainDb: 0 })).comp).toBeNull();
  });

  it('a preferência vem do núcleo, por perfil, e leitura ruim cai no padrão', () => {
    const store: Record<string, string> = { p1: JSON.stringify(night), p2: '{"normalization":"light"}', p4: '{"normalization":9,"gainDb":1e9}', p5: 'isto não é json' };
    const raw = { audio_prefs: (id: string) => { if (id === 'p6') throw new Error('perfil inexistente'); return store[id] ?? '{"normalization":"off","equalizer":"flat","gainDb":0}'; } };
    expect(readCoreAudio(raw, 'p1')).toEqual(night);
    expect(readCoreAudio(raw, 'p2').normalization).toBe('light');
    expect(readCoreAudio(raw, 'p3')).toEqual(DEFAULT_AUDIO);
    expect(readCoreAudio(raw, 'p4')).toEqual({ normalization: 'off', equalizer: 'flat', gainDb: 12 });
    expect(readCoreAudio(raw, 'p5')).toEqual(DEFAULT_AUDIO);
    expect(readCoreAudio(raw, 'p6')).toEqual(DEFAULT_AUDIO);
    // núcleo sem a API (ou casco que devolve indefinido) = padrão
    expect(readCoreAudio({}, 'p1')).toEqual(DEFAULT_AUDIO);
    expect(readCoreAudio({ audio_prefs: () => undefined }, 'p1')).toEqual(DEFAULT_AUDIO);
  });

  it('os textos existem em português, inglês e espanhol', () => {
    const keys = [
      'audio.norm', 'audio.norm_off', 'audio.norm_light', 'audio.norm_night', 'audio.norm_hint', 'audio.eq', 'audio.gain', 'audio.gain_hint',
      'audio.tv_help1', 'audio.tv_help2', 'audio.none_help', 'audio.direct_hint', ...EQ_PRESETS.map((p) => 'audio.eq_' + p),
    ];
    for (const k of keys) {
      const row = rowOf(k) as unknown as string[] | undefined;
      expect(row, k).toBeDefined();
      expect(row).toHaveLength(3);
      for (const t of row!) expect(t.length, k).toBeGreaterThan(2);
    }
    expect((rowOf('audio.tv_help2') as unknown as string[])[0]).toContain('Volume automático');
    expect(gainLabel(0)).toBe('Desligada');
    expect(gainLabel(6)).toBe('+6 dB');
  });
});

// ---------------------------------------------------------------- Web Audio com mocks

class FakeParam { setTargetAtTime?: (v: number, t: number, c: number) => unknown; constructor(public value = 0) {} }
class FakeNode implements NodeLike {
  to: unknown[] = [];
  connects = 0;
  failConnect = false;
  connect(n: unknown): unknown { if (this.failConnect) throw new Error('sem saída'); this.connects++; this.to.push(n); return n; }
  disconnect(): void { this.to = []; }
}
class FakeCompressor extends FakeNode implements CompressorLike {
  threshold = new FakeParam(); knee = new FakeParam(); ratio = new FakeParam(); attack = new FakeParam(); release = new FakeParam();
}
class FakeBiquad extends FakeNode implements BiquadLike { type = ''; frequency = new FakeParam(); Q = new FakeParam(); gain = new FakeParam(); }
class FakeGain extends FakeNode implements GainLike { gain = new FakeParam(1); }

class FakeContext implements AudioContextLike {
  destination = new FakeNode();
  state = 'suspended';
  resumed = 0;
  closed = 0;
  suspended = 0;
  nodes = { src: new FakeNode(), comps: [] as FakeCompressor[], bands: [] as FakeBiquad[], gains: [] as FakeGain[] };
  failSource = false;
  failBuild = false;
  resume() { this.resumed++; this.state = 'running'; }
  suspend() { this.suspended++; }
  close() { this.closed++; }
  createMediaElementSource(): NodeLike { if (this.failSource) throw new Error('fonte já capturada'); return this.nodes.src; }
  createDynamicsCompressor() { if (this.failBuild) throw new Error('sem memória'); const c = new FakeCompressor(); this.nodes.comps.push(c); return c; }
  createBiquadFilter() { const b = new FakeBiquad(); this.nodes.bands.push(b); return b; }
  createGain() { const g = new FakeGain(); this.nodes.gains.push(g); return g; }
}

/** Sequência de nós seguida a partir da fonte até o destino. */
function path(ctx: FakeContext): unknown[] {
  const out: unknown[] = [ctx.nodes.src];
  let cur: FakeNode = ctx.nodes.src;
  for (let i = 0; i < 40 && cur.to.length; i++) { const next = cur.to[0] as FakeNode; out.push(next); if (next === ctx.destination) break; cur = next; }
  return out;
}

function totalConnects(ctx: FakeContext): number {
  return ctx.nodes.src.connects + [...ctx.nodes.comps, ...ctx.nodes.bands, ...ctx.nodes.gains].reduce((n, x) => n + x.connects, 0);
}

describe('cadeia Web Audio (mocks)', () => {
  it('sem processamento não cria o contexto (nada a perder em quem não usa)', () => {
    const make = vi.fn(() => new FakeContext());
    const chain = new WebAudioChain({}, make);
    chain.setPlan(null);
    chain.setPlan(audioPlan(DEFAULT_AUDIO));
    expect(make).not.toHaveBeenCalled();
    expect(chain.captured()).toBe(false);
  });

  it('monta fonte → compressor → 5 bandas → ganho → limitador → saída', () => {
    const ctx = new FakeContext();
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan(night));
    const comp = ctx.nodes.comps[0]; const limiter = ctx.nodes.comps[1]; const gain = ctx.nodes.gains[0];
    const bands = ctx.nodes.bands;
    expect(path(ctx)).toEqual([ctx.nodes.src, comp, ...bands, gain, limiter, ctx.destination]);
    expect(comp.threshold.value).toBe(COMPRESSORS.night.thresholdDb);
    expect(comp.ratio.value).toBe(COMPRESSORS.night.ratio);
    expect(comp.knee.value).toBe(COMPRESSORS.night.kneeDb);
    expect(comp.attack.value).toBe(COMPRESSORS.night.attackSec);
    expect(comp.release.value).toBe(COMPRESSORS.night.releaseSec);
    expect(bands.map((b) => b.type)).toEqual(EQ_BANDS.map((b) => b.type));
    expect(bands.map((b) => b.frequency.value)).toEqual(EQ_BANDS.map((b) => b.hz));
    expect(bands.map((b) => b.gain.value)).toEqual(EQ_GAINS.voice);
    // o Gain desconta a compensação automática que o DynamicsCompressor do navegador aplica (o Android não tem)
    const plan = audioPlan(night)!;
    const expectDb = plan.gainDb - browserMakeupDb(-32, 6) - browserMakeupDb(plan.limitDb, 20);
    expect(gain.gain.value).toBeCloseTo(dbToLinear(expectDb), 6);
    // limitador: razão máxima, sem joelho, teto abaixo de 0 dBFS
    expect(limiter.ratio.value).toBe(20);
    expect(limiter.knee.value).toBe(0);
    expect(limiter.threshold.value).toBeLessThan(0);
    expect(chain.captured()).toBe(true);
  });

  it('a compensação do compressor do navegador segue a fórmula da especificação', () => {
    expect(browserMakeupDb(-32, 6)).toBeCloseTo(16, 5); // 0,6 × 32 × (1 − 1/6)
    expect(browserMakeupDb(-24, 3)).toBeCloseTo(9.6, 5);
    expect(browserMakeupDb(0, 1)).toBe(0); // compressor "desligado" (razão 1:1) é transparente
  });

  it('só amplificação: o compressor fica transparente (1:1) mas na cadeia, e o limitador no fim', () => {
    const ctx = new FakeContext();
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan({ normalization: 'off', equalizer: 'flat', gainDb: 12 }));
    const [comp, limiter] = ctx.nodes.comps;
    expect(path(ctx)).toEqual([ctx.nodes.src, comp, ...ctx.nodes.bands, ctx.nodes.gains[0], limiter, ctx.destination]);
    expect(comp.ratio.value).toBe(1);
    expect(comp.threshold.value).toBe(0);
    expect(ctx.nodes.bands.every((b) => b.gain.value === 0)).toBe(true);
    expect(ctx.nodes.gains[0].gain.value).toBeCloseTo(dbToLinear(12 - browserMakeupDb(-1, 20)), 6);
  });

  it('troca ao vivo só atualiza parâmetros: nenhum nó é religado (religar estala)', () => {
    const make = vi.fn(() => new FakeContext());
    const chain = new WebAudioChain({}, make);
    chain.setPlan(audioPlan({ normalization: 'light', equalizer: 'flat', gainDb: 0 }));
    const ctx = make.mock.results[0].value as FakeContext;
    const wired = totalConnects(ctx);
    expect(path(ctx)).toHaveLength(10); // fonte, compressor, 5 bandas, ganho, limitador, saída
    chain.setPlan(audioPlan({ normalization: 'night', equalizer: 'bass', gainDb: 6 }));
    chain.setPlan(audioPlan({ normalization: 'off', equalizer: 'voice', gainDb: 0 }));
    chain.setPlan(audioPlan({ normalization: 'light', equalizer: 'cinema', gainDb: 12 }));
    expect(make).toHaveBeenCalledTimes(1);
    expect(totalConnects(ctx)).toBe(wired);
    expect(ctx.nodes.comps[0].ratio.value).toBe(COMPRESSORS.light.ratio);
    expect(ctx.nodes.bands.map((b) => b.gain.value)).toEqual(EQ_GAINS.cinema);
    // desligar: desvio (fonte → saída), sem suspender o contexto (o vídeo capturado ficaria mudo)
    chain.setPlan(null);
    expect(path(ctx)).toEqual([ctx.nodes.src, ctx.destination]);
    expect(ctx.suspended).toBe(0);
    expect(ctx.closed).toBe(0);
    // e voltar a ligar religa a cadeia completa uma vez
    chain.setPlan(audioPlan(night));
    expect(path(ctx)).toHaveLength(10);
  });

  it('usa rampa nos parâmetros quando o navegador oferece setTargetAtTime', () => {
    const ctx = new FakeContext() as FakeContext & { currentTime: number };
    ctx.currentTime = 1.5;
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan(night));
    const ramp = vi.fn();
    ctx.nodes.gains[0].gain.setTargetAtTime = ramp;
    chain.setPlan(audioPlan({ normalization: 'night', equalizer: 'voice', gainDb: 8 }));
    expect(ramp).toHaveBeenCalledTimes(1);
    expect(ramp.mock.calls[0][1]).toBe(1.5);
  });

  it('o contexto suspenso é retomado e o fluxo não liberado sai pelo desvio', () => {
    const ctx = new FakeContext();
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan(night));
    expect(ctx.resumed).toBe(1);
    chain.resume();
    expect(ctx.resumed).toBe(1); // já rodando
    chain.setAllowed(false);
    expect(path(ctx)).toEqual([ctx.nodes.src, ctx.destination]);
    chain.setAllowed(true);
    expect(path(ctx)).toHaveLength(10);
    chain.destroy();
    expect(ctx.closed).toBe(1);
    expect(chain.captured()).toBe(false);
  });

  it('fluxo não liberado nunca captura o vídeo, e falha na fonte não derruba o player', () => {
    const make = vi.fn(() => new FakeContext());
    const blocked = new WebAudioChain({}, make);
    blocked.setAllowed(false);
    blocked.setPlan(audioPlan(night));
    expect(make).not.toHaveBeenCalled();

    const bad = new FakeContext(); bad.failSource = true;
    const chain = new WebAudioChain({}, () => bad);
    expect(() => chain.setPlan(audioPlan(night))).not.toThrow();
    expect(chain.captured()).toBe(false); // nada foi capturado: o vídeo toca normal
    expect(bad.closed).toBe(1);
    chain.setPlan(audioPlan(night)); // não tenta de novo
    expect(chain.captured()).toBe(false);
    expect(new WebAudioChain({}, () => null).captured()).toBe(false);
  });

  it('falha DEPOIS de capturar o vídeo: marca como capturado e tenta o desvio para não ficar mudo', () => {
    const half = new FakeContext(); half.failBuild = true;
    const chain = new WebAudioChain({}, () => half);
    expect(() => chain.setPlan(audioPlan(night))).not.toThrow();
    expect(chain.captured()).toBe(true);
    expect(chain.broken()).toBe(false);
    expect(path(half)).toEqual([half.nodes.src, half.destination]); // desvio: o som continua
    expect(half.closed).toBe(0);
    chain.setPlan(audioPlan({ normalization: 'off', equalizer: 'bass', gainDb: 3 }));
    expect(path(half)).toEqual([half.nodes.src, half.destination]);

    // nem o desvio liga: o vídeo está mudo e o adaptador precisa trocá-lo
    const dead = new FakeContext(); dead.failBuild = true; dead.nodes.src.failConnect = true;
    const chain2 = new WebAudioChain({}, () => dead);
    chain2.setPlan(audioPlan(night));
    expect(chain2.captured()).toBe(true);
    expect(chain2.broken()).toBe(true);
    expect(dead.closed).toBe(1);
  });

  it('só libera a cadeia para mídia que não sai muda', () => {
    expect(sameOriginMedia('blob:http://a/1', 'http://a')).toBe(true);
    expect(sameOriginMedia('/__proxy?url=x', 'http://a')).toBe(true);
    expect(sameOriginMedia('http://a/video.mp4', 'http://a')).toBe(true);
    expect(sameOriginMedia('http://outro.test/video.mp4', 'http://a')).toBe(false);
    expect(sameOriginMedia('//outro.test/video.mp4', 'http://a')).toBe(false);
    expect(sameOriginMedia('http://a.evil.test/x.mp4', 'http://a')).toBe(false);
  });

  it('o Web Audio só vale em navegador de PC; TVs e celulares ficam de fora até serem testados', () => {
    expect(desktopBrowser('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0 Safari/537.36')).toBe(true);
    expect(desktopBrowser('Mozilla/5.0 (X11; Linux x86_64; rv:121.0) Gecko/20100101 Firefox/121.0')).toBe(true);
    expect(desktopBrowser('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 Version/17.0 Safari/605.1.15')).toBe(true);
    expect(desktopBrowser('Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.0) AppleWebKit/537.36 Chrome/76 TV Safari/537.36')).toBe(false);
    expect(desktopBrowser('Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 Chrome/79 Safari/537.36 WebAppManager')).toBe(false);
    expect(desktopBrowser('Mozilla/5.0 (Linux; Android 12; BRAVIA 4K) AppleWebKit/537.36 Chrome/110 Safari/537.36')).toBe(false);
    expect(desktopBrowser('Mozilla/5.0 (Linux; Android 9; AFTT Build/PS7) AppleWebKit/537.36 Chrome/88 Safari/537.36')).toBe(false);
    expect(desktopBrowser('Mozilla/5.0 (Linux; NetCast; U) AppleWebKit/537.31 Chrome/38 Safari/537.31 SmartTV')).toBe(false);
    expect(desktopBrowser('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148')).toBe(false);
    expect(desktopBrowser('')).toBe(false);
  });
});

// ---------------------------------------------------------------- adaptadores

class FakeHost {
  kids: FakeVideoEl[] = [];
  appendChild(n: FakeVideoEl) { this.kids.push(n); n.parentNode = this; }
  insertBefore(n: FakeVideoEl, ref: FakeVideoEl) { this.kids.splice(this.kids.indexOf(ref), 0, n); n.parentNode = this; }
}

class FakeVideoEl {
  handlers: Record<string, (() => void)[]> = {};
  parentNode: FakeHost | null = null;
  className = ''; style: Record<string, string> = {}; textTracks = undefined; currentTime = 0; buffered = { length: 0 }; error = null; ended = false; src = '';
  setAttribute = vi.fn(); removeAttribute = vi.fn(); load = vi.fn(); play = vi.fn(() => Promise.resolve()); pause = vi.fn();
  removed = 0;
  get nextSibling(): FakeVideoEl | null { const k = this.parentNode?.kids; return k ? k[k.indexOf(this) + 1] ?? null : null; }
  remove() { this.removed++; const k = this.parentNode?.kids; if (k) k.splice(k.indexOf(this), 1); this.parentNode = null; }
  addEventListener(ev: string, cb: () => void) { (this.handlers[ev] ??= []).push(cb); }
}

const DESKTOP_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0 Safari/537.36';
const TIZEN_UA = 'Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.0) AppleWebKit/537.36 Chrome/76 TV Safari/537.36';

function installDom(ctx: () => FakeContext, ua = DESKTOP_UA) {
  const videos: FakeVideoEl[] = [];
  const g = globalThis as unknown as Record<string, unknown>;
  g.document = { createElement: () => { const v = new FakeVideoEl(); videos.push(v); return v; } };
  g.location = { origin: 'http://tv.test' };
  g.window = { AudioContext: class { constructor() { return ctx(); } } };
  Object.defineProperty(globalThis, 'navigator', { value: { userAgent: ua }, configurable: true, writable: true });
  return videos;
}

const core = { video_layout: () => '{"rect":{"x":0,"y":0,"w":1920,"h":1080},"avplay_method":"","object_fit":"contain"}' } as never;
const newHost = () => new FakeHost() as unknown as HTMLElement;
const opts = { live: false, bufferMs: 2500 };
const navigatorBefore = Object.getOwnPropertyDescriptor(globalThis, 'navigator');

describe('adaptador HTML5 com Web Audio', () => {
  afterEach(() => {
    const g = globalThis as unknown as Record<string, unknown>;
    delete g.document; delete g.window; delete g.location;
    if (navigatorBefore) Object.defineProperty(globalThis, 'navigator', navigatorBefore); else delete g.navigator;
  });

  it('guarda a preferência antes de abrir e monta a cadeia na abertura de um fluxo seguro', async () => {
    const ctxs: FakeContext[] = [];
    installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    expect(a.audioSupport).toBe('web');
    a.init(newHost());
    a.setAudio(night);
    expect(ctxs).toHaveLength(0); // sem fluxo: nada é capturado ainda
    await a.open('/clip.mp4', opts);
    expect(ctxs).toHaveLength(1);
    expect(path(ctxs[0])).toHaveLength(10);
    // ao vivo, sem reabrir
    a.setAudio(DEFAULT_AUDIO);
    expect(path(ctxs[0])).toEqual([ctxs[0].nodes.src, ctxs[0].destination]);
    a.setAudio({ normalization: 'off', equalizer: 'treble', gainDb: 0 });
    expect(ctxs).toHaveLength(1);
    expect(path(ctxs[0])).toHaveLength(10);
  });

  it('padrão neutro não cria contexto nem mexe no vídeo', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    a.init(newHost());
    a.setAudio(DEFAULT_AUDIO);
    await a.open('/clip.mp4', opts);
    expect(ctxs).toHaveLength(0);
    expect(videos).toHaveLength(1);
  });

  it('mídia de outra origem ganha um <video> novo, sem a cadeia, na mesma posição do antigo', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const host = new FakeHost();
    const before = { tag: 'antes' } as unknown as FakeVideoEl; const after = { tag: 'depois' } as unknown as FakeVideoEl;
    host.appendChild(before);
    const a = new Html5Adapter(core);
    a.init(host as unknown as HTMLElement);
    host.appendChild(after); // elementos irmãos depois do vídeo (ex.: legendas)
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    expect(videos).toHaveLength(1);
    expect(host.kids).toEqual([before, videos[0], after]);
    await a.open('http://provedor.test/filme.mp4', opts);
    expect(videos).toHaveLength(2);
    expect(videos[0].removed).toBe(1);
    expect(host.kids).toEqual([before, videos[1], after]); // mesma posição, não no fim
    expect(ctxs[0].closed).toBe(1);
    expect(ctxs).toHaveLength(1); // nenhum contexto novo para o fluxo inseguro
    expect(videos[1].src).toBe('http://provedor.test/filme.mp4');
    a.setAudio(night); // com fluxo inseguro, mudar a preferência não captura o vídeo
    expect(ctxs).toHaveLength(1);
  });

  it('com o áudio desligado, a próxima abertura troca o <video> e fecha o contexto', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const host = new FakeHost();
    const a = new Html5Adapter(core);
    a.init(host as unknown as HTMLElement);
    a.setAudio(night);
    await a.open('/um.mp4', opts);
    a.setAudio(DEFAULT_AUDIO); // ao vivo: desvio, contexto aberto
    expect(ctxs[0].closed).toBe(0);
    expect(ctxs[0].suspended).toBe(0);
    await a.open('/dois.mp4', opts);
    expect(ctxs[0].closed).toBe(1);
    expect(videos).toHaveLength(2);
    expect(host.kids).toEqual([videos[1]]);
    expect(ctxs).toHaveLength(1);
  });

  it('falha do Web Audio depois de capturar sem desvio possível: troca o <video> para não ficar mudo', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => {
      const c = new FakeContext(); c.failBuild = true; c.nodes.src.failConnect = true; ctxs.push(c); return c;
    });
    const host = new FakeHost();
    const a = new Html5Adapter(core);
    a.init(host as unknown as HTMLElement);
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    expect(videos).toHaveLength(2);
    expect(videos[0].removed).toBe(1);
    expect(host.kids).toEqual([videos[1]]);
    expect(videos[1].src).toBe('/clip.mp4');
  });

  it('o evento playing retoma o contexto suspenso', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); c.state = 'suspended'; ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    a.init(newHost());
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    ctxs[0].state = 'suspended';
    const before = ctxs[0].resumed;
    for (const cb of videos[0].handlers.playing) cb();
    expect(ctxs[0].resumed).toBe(before + 1);
  });

  it('TVs (Tizen, webOS, Android TV...) e sem Web Audio dizem que não processam', () => {
    installDom(() => new FakeContext(), TIZEN_UA);
    const tv = new Html5Adapter(core);
    expect(tv.audioSupport).toBe('none');
    tv.init(newHost());
    expect(() => tv.setAudio(night)).not.toThrow();
    for (const ua of ['Mozilla/5.0 (Web0S; Linux/SmartTV) Chrome/79 WebAppManager', 'Mozilla/5.0 (Linux; Android 11; AFTMM) Chrome/88']) {
      installDom(() => new FakeContext(), ua);
      expect(new Html5Adapter(core).audioSupport).toBe('none');
    }
    installDom(() => new FakeContext());
    (globalThis as unknown as { window: Record<string, unknown> }).window = {};
    expect(new Html5Adapter(core).audioSupport).toBe('none');
  });

  it('numa TV a cadeia nunca é criada, mesmo com a preferência ligada', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; }, TIZEN_UA);
    const a = new Html5Adapter(core);
    a.init(newHost());
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    expect(ctxs).toHaveLength(0);
    expect(videos).toHaveLength(1);
  });
});

describe('adaptador Android e AVPlay', () => {
  afterEach(() => { delete (globalThis as unknown as Record<string, unknown>).window; });

  function bridge(withAudio: boolean) {
    const calls: string[] = [];
    const b: NativeBridge = {
      playerOpen: () => undefined, playerPlay: () => undefined, playerPause: () => undefined, playerStop: () => undefined,
      playerSeek: () => undefined, playerRect: () => undefined, playerSelectTrack: () => undefined,
      ...(withAudio ? { playerAudio: (json: string) => { calls.push(json); } } : {}),
    };
    return { b, calls };
  }

  it('manda o plano pela ponte e vale na hora', () => {
    (globalThis as unknown as Record<string, unknown>).window = { innerWidth: 1920 };
    const { b, calls } = bridge(true);
    const a = new AndroidPlayerAdapter(b, core);
    expect(a.audioSupport).toBe('native');
    a.setAudio(night);
    a.setAudio(DEFAULT_AUDIO);
    expect(calls).toEqual([audioPlanJson(night), '{}']);
  });

  it('repassa as preferencias de passthrough e swAudioDecoder em playerOpen', () => {
    (globalThis as unknown as Record<string, unknown>).window = { innerWidth: 1920 };
    const opened: Record<string, unknown>[] = [];
    const b: NativeBridge = {
      playerOpen: (_g, _u, optsJson) => { opened.push(JSON.parse(optsJson)); },
      playerPlay: () => undefined, playerPause: () => undefined, playerStop: () => undefined,
      playerSeek: () => undefined, playerRect: () => undefined, playerSelectTrack: () => undefined,
    };
    const a = new AndroidPlayerAdapter(b, core);
    void a.open('http://example.invalid/v.ts', { live: true, bufferMs: 1000, audioPassthrough: false, swAudioDecoder: false });
    void a.open('http://example.invalid/v.ts', { live: true, bufferMs: 1000, audioPassthrough: true, swAudioDecoder: true });
    void a.open('http://example.invalid/v.ts', { live: true, bufferMs: 1000 });
    expect(opened.map((o) => [o.passthrough, o.swAudioDecoder])).toEqual([[false, false], [true, true], [undefined, undefined]]);
    a.destroy();
  });

  it('casco antigo, sem processador de áudio, não recebe nada', () => {
    (globalThis as unknown as Record<string, unknown>).window = { innerWidth: 1920 };
    const { b, calls } = bridge(false);
    const a = new AndroidPlayerAdapter(b, core);
    expect(a.audioSupport).toBe('none');
    a.setAudio(night);
    expect(calls).toEqual([]);
  });

  it('o AVPlay (Samsung) não processa o áudio: a tela mostra a orientação do som da TV', () => {
    const a = new AvPlayAdapter({} as AvPlayApi, core);
    expect(a.audioSupport).toBe('tv');
    expect((a as { setAudio?: unknown }).setAudio).toBeUndefined();
  });
});

describe('Configurações > Player: áudio', () => {
  type Row = { label: string; value?: string; hint?: string; note?: boolean; run?: () => void };
  function rowsFor(support: string, prefs: AudioPrefs = DEFAULT_AUDIO) {
    const setAudio = vi.fn();
    const refresh = vi.fn();
    const choose = vi.fn();
    const self = { ctx: { playback: { audioSupport: () => support }, audioPrefs: () => prefs, setAudio, modal: { choose } }, refresh };
    const rows: Row[] = [];
    (SettingsScreen.prototype as unknown as { audioRows(this: unknown, r: Row[]): void }).audioRows.call(self, rows);
    return { rows, setAudio, refresh, choose };
  }

  it('na TV Samsung mostra só a orientação do "Volume automático", sem opções e sem foco', () => {
    const { rows } = rowsFor('tv');
    expect(rows).toHaveLength(2);
    expect(rows.every((r) => r.note === true && !r.run)).toBe(true);
    expect(rows[1].label).toContain('Volume automático');
  });

  it('sem suporte nenhum mostra um aviso curto com a orientação do som da TV', () => {
    const { rows } = rowsFor('none');
    expect(rows).toHaveLength(1);
    expect(rows[0].note).toBe(true);
    expect(rows[0].label).toContain('Volume automático');
  });

  it('no navegador e no Android mostra normalização, equalizador e amplificação com o valor atual', () => {
    for (const support of ['web', 'native']) {
      const { rows } = rowsFor(support, night);
      expect(rows.map((r) => r.value)).toEqual(['Noturna', 'Voz/Diálogo', '+4 dB']);
      expect(rows.every((r) => typeof r.run === 'function')).toBe(true);
      // só no Android (que tem passthrough para receiver/soundbar) a dica avisa que o áudio direto não é afetado
      expect(rows[0].hint?.includes('receiver')).toBe(support === 'native');
    }
  });

  it('escolher um valor salva (mantendo o resto) e redesenha a lista', () => {
    const { rows, choose, setAudio, refresh } = rowsFor('web', night);
    rows[0].run!();
    const [, options, onPick] = choose.mock.calls[0] as [string, { label: string; value: string; selected: boolean }[], (v: string) => void];
    expect(options.map((o) => o.value)).toEqual(['off', 'light', 'night']);
    expect(options.find((o) => o.selected)!.value).toBe('night');
    onPick('light');
    expect(setAudio).toHaveBeenCalledWith({ normalization: 'light', equalizer: 'voice', gainDb: 4 });
    expect(refresh).toHaveBeenCalled();
    rows[2].run!();
    const gainOptions = (choose.mock.calls[1] as [string, { label: string; value: number }[]])[1];
    expect(gainOptions.map((o) => o.label)).toEqual(['Desligada', '+2 dB', '+4 dB', '+6 dB', '+8 dB', '+10 dB', '+12 dB']);
  });
});
