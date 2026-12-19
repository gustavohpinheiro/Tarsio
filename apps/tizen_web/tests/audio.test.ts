import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  audioFor, audioPlan, audioPlanJson, COMPRESSORS, DEFAULT_AUDIO, EQ_BANDS, EQ_GAINS, EQ_PRESETS, GAIN_STEPS, isNeutralAudio,
  NORMALIZATIONS, sanitizeAudio, withAudio, type AudioPrefs,
} from '../src/core/audio';
import { dbToLinear, sameOriginMedia, WebAudioChain, type AudioContextLike, type BiquadLike, type CompressorLike, type GainLike, type NodeLike } from '../src/player/webaudio';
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

  it('cada perfil do app tem a sua preferência e o padrão não ocupa espaço', () => {
    let map = withAudio(undefined, 'p1', night);
    map = withAudio(map, 'p2', { normalization: 'light', equalizer: 'flat', gainDb: 0 });
    expect(audioFor(map, 'p1')).toEqual(night);
    expect(audioFor(map, 'p2').normalization).toBe('light');
    expect(audioFor(map, 'p3')).toEqual(DEFAULT_AUDIO);
    expect(audioFor(undefined, 'p1')).toEqual(DEFAULT_AUDIO);
    map = withAudio(map, 'p1', DEFAULT_AUDIO);
    expect(Object.keys(map)).toEqual(['p2']);
    // lixo no armazenamento não quebra a leitura
    expect(audioFor({ p1: { normalization: 9, gainDb: 1e9 } }, 'p1')).toEqual({ normalization: 'off', equalizer: 'flat', gainDb: 12 });
  });

  it('os textos existem em português, inglês e espanhol', () => {
    const keys = [
      'audio.norm', 'audio.norm_off', 'audio.norm_light', 'audio.norm_night', 'audio.norm_hint', 'audio.eq', 'audio.gain', 'audio.gain_hint',
      'audio.tv_help1', 'audio.tv_help2', 'audio.none_help', ...EQ_PRESETS.map((p) => 'audio.eq_' + p),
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

class FakeParam { constructor(public value = 0) {} }
class FakeNode implements NodeLike {
  to: unknown[] = [];
  connect(n: unknown): unknown { this.to.push(n); return n; }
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
  nodes = { src: new FakeNode(), comps: [] as FakeCompressor[], bands: [] as FakeBiquad[], gains: [] as FakeGain[] };
  failSource = false;
  resume() { this.resumed++; this.state = 'running'; }
  close() { this.closed++; }
  createMediaElementSource(): NodeLike { if (this.failSource) throw new Error('fonte já capturada'); return this.nodes.src; }
  createDynamicsCompressor() { const c = new FakeCompressor(); this.nodes.comps.push(c); return c; }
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

describe('cadeia Web Audio (mocks)', () => {
  it('sem processamento não cria o contexto (nada a perder em quem não usa)', () => {
    const make = vi.fn(() => new FakeContext());
    const chain = new WebAudioChain({}, make);
    chain.setPlan(null);
    chain.setPlan(audioPlan(DEFAULT_AUDIO));
    expect(make).not.toHaveBeenCalled();
    expect(chain.captured()).toBe(false);
  });

  it('monta fonte → compressor → equalizador → ganho → limitador → saída', () => {
    const ctx = new FakeContext();
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan(night));
    const comp = ctx.nodes.comps[0]; const limiter = ctx.nodes.comps[1]; const gain = ctx.nodes.gains[0];
    const bands = ctx.nodes.bands;
    // "voz": só as bandas com ganho entram na cadeia (as 5 têm ganho ≠ 0 em Voz/Diálogo: -3, 0, 3, 3, -1 → 4)
    expect(path(ctx)).toEqual([ctx.nodes.src, comp, bands[0], bands[2], bands[3], bands[4], gain, limiter, ctx.destination]);
    expect(comp.threshold.value).toBe(COMPRESSORS.night.thresholdDb);
    expect(comp.ratio.value).toBe(COMPRESSORS.night.ratio);
    expect(comp.knee.value).toBe(COMPRESSORS.night.kneeDb);
    expect(comp.attack.value).toBe(COMPRESSORS.night.attackSec);
    expect(comp.release.value).toBe(COMPRESSORS.night.releaseSec);
    expect(bands.map((b) => b.type)).toEqual(EQ_BANDS.map((b) => b.type));
    expect(bands.map((b) => b.frequency.value)).toEqual(EQ_BANDS.map((b) => b.hz));
    expect(bands.map((b) => b.gain.value)).toEqual(EQ_GAINS.voice);
    expect(gain.gain.value).toBeCloseTo(dbToLinear(10), 6);
    // limitador: razão máxima, sem joelho, teto abaixo de 0 dBFS
    expect(limiter.ratio.value).toBe(20);
    expect(limiter.knee.value).toBe(0);
    expect(limiter.threshold.value).toBeLessThan(0);
    expect(chain.captured()).toBe(true);
  });

  it('só amplificação: sem compressor e sem bandas, mas o limitador continua no fim', () => {
    const ctx = new FakeContext();
    const chain = new WebAudioChain({}, () => ctx);
    chain.setPlan(audioPlan({ normalization: 'off', equalizer: 'flat', gainDb: 12 }));
    expect(path(ctx)).toEqual([ctx.nodes.src, ctx.nodes.gains[0], ctx.nodes.comps[1], ctx.destination]);
    expect(ctx.nodes.gains[0].gain.value).toBeCloseTo(dbToLinear(12), 6); // +12 dB ≈ x3,98
  });

  it('troca ao vivo: religa sem recriar o contexto e volta ao desvio quando desligado', () => {
    const make = vi.fn(() => new FakeContext());
    const chain = new WebAudioChain({}, make);
    chain.setPlan(audioPlan({ normalization: 'light', equalizer: 'flat', gainDb: 0 }));
    const ctx = make.mock.results[0].value as FakeContext;
    expect(path(ctx).length).toBe(5); // fonte, compressor, ganho, limitador, saída
    chain.setPlan(audioPlan({ normalization: 'off', equalizer: 'bass', gainDb: 0 }));
    expect(make).toHaveBeenCalledTimes(1);
    expect(path(ctx)).not.toContain(ctx.nodes.comps[0]);
    chain.setPlan(null);
    expect(path(ctx)).toEqual([ctx.nodes.src, ctx.destination]);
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
    expect(path(ctx).length).toBeGreaterThan(3);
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
    expect(chain.captured()).toBe(false);
    expect(bad.closed).toBe(1);
    chain.setPlan(audioPlan(night)); // não tenta de novo
    expect(chain.captured()).toBe(false);
    expect(new WebAudioChain({}, () => null).captured()).toBe(false);
  });

  it('só libera a cadeia para mídia que não sai muda', () => {
    expect(sameOriginMedia('blob:http://a/1', 'http://a')).toBe(true);
    expect(sameOriginMedia('/__proxy?url=x', 'http://a')).toBe(true);
    expect(sameOriginMedia('http://a/video.mp4', 'http://a')).toBe(true);
    expect(sameOriginMedia('http://outro.test/video.mp4', 'http://a')).toBe(false);
    expect(sameOriginMedia('//outro.test/video.mp4', 'http://a')).toBe(false);
    expect(sameOriginMedia('http://a.evil.test/x.mp4', 'http://a')).toBe(false);
  });
});

// ---------------------------------------------------------------- adaptadores

function fakeVideo() {
  const handlers: Record<string, (() => void)[]> = {};
  const v = {
    className: '', style: {} as Record<string, string>, textTracks: undefined, currentTime: 0, buffered: { length: 0 }, error: null, ended: false,
    setAttribute: vi.fn(), removeAttribute: vi.fn(), load: vi.fn(), remove: vi.fn(), play: vi.fn(() => Promise.resolve()), pause: vi.fn(),
    addEventListener: (ev: string, cb: () => void) => { (handlers[ev] ??= []).push(cb); },
    src: '',
  };
  return { v, handlers };
}

function installDom(ctx: () => FakeContext) {
  const videos: ReturnType<typeof fakeVideo>[] = [];
  const g = globalThis as unknown as Record<string, unknown>;
  g.document = { createElement: () => { const f = fakeVideo(); videos.push(f); return f.v; } };
  g.location = { origin: 'http://tv.test' };
  g.window = { AudioContext: class { constructor() { return ctx(); } } };
  return videos;
}

const core = { video_layout: () => '{"rect":{"x":0,"y":0,"w":1920,"h":1080},"avplay_method":"","object_fit":"contain"}' } as never;
const host = { appendChild: vi.fn() } as unknown as HTMLElement;
const opts = { live: false, bufferMs: 2500 };

describe('adaptador HTML5 com Web Audio', () => {
  afterEach(() => { const g = globalThis as unknown as Record<string, unknown>; delete g.document; delete g.window; delete g.location; });

  it('guarda a preferência antes de abrir e monta a cadeia na abertura de um fluxo seguro', async () => {
    const ctxs: FakeContext[] = [];
    installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    expect(a.audioSupport).toBe('web');
    a.init(host);
    a.setAudio(night);
    expect(ctxs).toHaveLength(0); // sem fluxo: nada é capturado ainda
    await a.open('/clip.mp4', opts);
    expect(ctxs).toHaveLength(1);
    expect(path(ctxs[0]).length).toBeGreaterThan(4);
    // ao vivo, sem reabrir
    a.setAudio(DEFAULT_AUDIO);
    expect(path(ctxs[0])).toEqual([ctxs[0].nodes.src, ctxs[0].destination]);
    a.setAudio({ normalization: 'off', equalizer: 'treble', gainDb: 0 });
    expect(ctxs).toHaveLength(1);
    expect(path(ctxs[0]).length).toBeGreaterThan(3);
  });

  it('padrão neutro não cria contexto nem mexe no vídeo', async () => {
    const ctxs: FakeContext[] = [];
    installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    a.init(host);
    a.setAudio(DEFAULT_AUDIO);
    await a.open('/clip.mp4', opts);
    expect(ctxs).toHaveLength(0);
  });

  it('mídia de outra origem ganha um <video> novo, sem a cadeia, para não ficar muda', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    a.init(host);
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    expect(videos).toHaveLength(1);
    await a.open('http://provedor.test/filme.mp4', opts);
    expect(videos).toHaveLength(2);
    expect(videos[0].v.remove).toHaveBeenCalled();
    expect(ctxs[0].closed).toBe(1);
    expect(ctxs).toHaveLength(1); // nenhum contexto novo para o fluxo inseguro
    expect(videos[1].v.src).toBe('http://provedor.test/filme.mp4');
    a.setAudio(night); // com fluxo inseguro, mudar a preferência não captura o vídeo
    expect(ctxs).toHaveLength(1);
  });

  it('o evento playing retoma o contexto suspenso', async () => {
    const ctxs: FakeContext[] = [];
    const videos = installDom(() => { const c = new FakeContext(); c.state = 'suspended'; ctxs.push(c); return c; });
    const a = new Html5Adapter(core);
    a.init(host);
    a.setAudio(night);
    await a.open('/clip.mp4', opts);
    ctxs[0].state = 'suspended';
    const before = ctxs[0].resumed;
    for (const cb of videos[0].handlers.playing) cb();
    expect(ctxs[0].resumed).toBe(before + 1);
  });

  it('sem Web Audio o adaptador diz que não processa', () => {
    installDom(() => new FakeContext());
    (globalThis as unknown as { window: Record<string, unknown> }).window = {};
    const a = new Html5Adapter(core);
    expect(a.audioSupport).toBe('none');
    a.init(host);
    expect(() => a.setAudio(night)).not.toThrow();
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

  it('sem suporte nenhum mostra um aviso curto', () => {
    const { rows } = rowsFor('none');
    expect(rows).toHaveLength(1);
    expect(rows[0].note).toBe(true);
  });

  it('no navegador e no Android mostra normalização, equalizador e amplificação com o valor atual', () => {
    for (const support of ['web', 'native']) {
      const { rows } = rowsFor(support, night);
      expect(rows.map((r) => r.value)).toEqual(['Noturna', 'Voz/Diálogo', '+4 dB']);
      expect(rows.every((r) => typeof r.run === 'function')).toBe(true);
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
