// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Cadeia Web Audio do player HTML5 (só navegador de PC; ver `desktopBrowser`):
 * `MediaElementSource → DynamicsCompressor → BiquadFilter×5 → Gain → DynamicsCompressor (limitador) → destino`.
 *
 * O contexto só é criado quando há algo a processar. Depois que o `<video>` foi capturado ele só toca
 * por dentro do contexto, então ao desligar a cadeia fica em desvio (fonte → destino) e o contexto NÃO é
 * suspenso (suspender deixaria o vídeo mudo); quem abre o próximo fluxo sem processamento troca o `<video>`
 * e fecha o contexto (`captured()` + `destroy()`). A topologia só muda entre desvio e cadeia completa:
 * trocar perfil, normalização ou ganho só atualiza parâmetros (com rampa curta), sem religar nós
 * (religar estala). Mídia de outra origem sem CORS sai muda ao passar pelo Web Audio: o adaptador só
 * libera a cadeia para fluxos MSE (blob) e mesma origem.
 */

import { EQ_BANDS, type AudioPlan, type CompressorPlan } from '../core/audio';

export interface ParamLike {
  value: number;
  setTargetAtTime?(target: number, startTime: number, timeConstant: number): unknown;
}
export interface NodeLike { connect(to: unknown): unknown; disconnect(): void }
export interface CompressorLike extends NodeLike { threshold: ParamLike; knee: ParamLike; ratio: ParamLike; attack: ParamLike; release: ParamLike }
export interface BiquadLike extends NodeLike { type: string; frequency: ParamLike; Q: ParamLike; gain: ParamLike }
export interface GainLike extends NodeLike { gain: ParamLike }
export interface AudioContextLike {
  readonly destination: unknown;
  readonly state: string;
  readonly currentTime?: number;
  resume(): Promise<void> | void;
  close?(): Promise<void> | void;
  createMediaElementSource(el: unknown): NodeLike;
  createDynamicsCompressor(): CompressorLike;
  createBiquadFilter(): BiquadLike;
  createGain(): GainLike;
}

/** Contexto real do navegador (`null` onde não existe Web Audio). */
export function defaultAudioContext(): AudioContextLike | null {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as { AudioContext?: new () => AudioContextLike; webkitAudioContext?: new () => AudioContextLike } | undefined;
  const Ctor = w && (w.AudioContext || w.webkitAudioContext);
  if (!Ctor) return null;
  try { return new Ctor(); } catch { return null; }
}

export function hasWebAudio(): boolean {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as { AudioContext?: unknown; webkitAudioContext?: unknown } | undefined;
  return !!(w && (w.AudioContext || w.webkitAudioContext));
}

/**
 * Navegador de PC (Chrome, Firefox, Edge, Safari de computador). TVs (Tizen, webOS, Android TV, Fire TV,
 * Hisense, Philips, Sony...) e celulares ficam de fora: lá o áudio costuma ser decodificado por hardware
 * e o `<video>` capturado pelo Web Audio pode ficar mudo. Só entram depois de testados em aparelho.
 */
export function desktopBrowser(userAgent: string): boolean {
  if (!userAgent) return false;
  return !/tizen|web0s|webos|netcast|smart-?tv|hbbtv|android|aft[a-z]|bravia|viera|vidaa|roku|crkey|googletv|apple ?tv|playstation|xbox|nintendo|mobile|iphone|ipad|ipod/i.test(userAgent);
}

export function currentUserAgent(): string {
  return typeof navigator !== 'undefined' && navigator.userAgent ? navigator.userAgent : '';
}

export function dbToLinear(db: number): number {
  return Math.pow(10, db / 20);
}

/**
 * Ganho de compensação (dB) que o `DynamicsCompressorNode` do navegador aplica por conta própria
 * (especificação: `(1 / ganho de escala plena) ^ 0,6`). O Android não tem isso; para o som sair igual
 * nas duas casas o Gain da cadeia desconta o valor.
 */
export function browserMakeupDb(thresholdDb: number, ratio: number): number {
  const full = thresholdDb * (1 - 1 / ratio); // ganho (dB) do compressor em 0 dBFS, bem acima do joelho
  return full < 0 ? -0.6 * full : 0;
}

/** `true` quando o fluxo pode passar pelo Web Audio sem ficar mudo: blob/data, caminho relativo (inclui o proxy de DEV) ou mesma origem. */
export function sameOriginMedia(url: string, origin: string): boolean {
  if (/^(blob|data):/i.test(url)) return true;
  if (!/^[a-z][a-z0-9+.-]*:/i.test(url) && url.slice(0, 2) !== '//') return true;
  return !!origin && url.indexOf(origin + '/') === 0;
}

/** Compressor "transparente" (razão 1:1): fica sempre na cadeia, então ligar/desligar a normalização não religa nós. */
const COMP_OFF: CompressorPlan = { thresholdDb: 0, kneeDb: 0, ratio: 1, attackSec: 0.003, releaseSec: 0.25, makeupDb: 0 };
const LIMITER = { knee: 0, ratio: 20, attack: 0.001, release: 0.1 };
const RAMP_SEC = 0.02;

export class WebAudioChain {
  private ctx: AudioContextLike | null = null;
  private src: NodeLike | null = null;
  private comp: CompressorLike | null = null;
  private bands: BiquadLike[] = [];
  private gain: GainLike | null = null;
  private limiter: CompressorLike | null = null;
  private plan: AudioPlan | null = null;
  private allowed = true;
  private failed = false;
  private broke = false;
  /** Topologia ligada agora: desvio ou cadeia completa. */
  private mode: 'bypass' | 'full' | null = null;

  constructor(private readonly media: unknown, private readonly make: () => AudioContextLike | null = defaultAudioContext) {}

  /** O `<video>` já foi capturado pelo Web Audio (não toca mais sem o contexto). */
  captured(): boolean {
    return this.src !== null || this.broke;
  }

  /** A captura aconteceu mas a saída não pôde ser religada: o `<video>` ficaria mudo e precisa ser trocado. */
  broken(): boolean {
    return this.broke;
  }

  /** `false` = fluxo que ficaria mudo; a cadeia não é criada (e, se já existir, quem chama troca o `<video>`). */
  setAllowed(allowed: boolean): void {
    this.allowed = allowed;
    if (this.ctx) this.apply();
  }

  setPlan(plan: AudioPlan | null): void {
    this.plan = plan;
    if (!this.ctx && !(plan && this.allowed && this.create())) return;
    this.apply();
    this.resume();
  }

  /** Navegadores só liberam o áudio do contexto depois de um gesto do usuário. */
  resume(): void {
    const c = this.ctx;
    if (!c || c.state === 'running') return;
    try {
      const r = c.resume();
      if (r && typeof (r as Promise<void>).catch === 'function') (r as Promise<void>).catch(() => undefined);
    } catch { /* sem gesto ainda: tenta de novo no próximo `playing` */ }
  }

  destroy(): void {
    const c = this.ctx;
    this.ctx = null; this.src = null; this.comp = null; this.bands = []; this.gain = null; this.limiter = null; this.mode = null;
    try { const r = c?.close?.(); if (r && typeof (r as Promise<void>).catch === 'function') (r as Promise<void>).catch(() => undefined); } catch { /* já fechado */ }
  }

  private create(): boolean {
    if (this.failed) return false;
    const c = this.make();
    if (!c) { this.failed = true; return false; }
    let src: NodeLike;
    try {
      src = c.createMediaElementSource(this.media);
    } catch {
      // nada foi capturado (ex.: o elemento já tem uma fonte): o vídeo segue tocando normalmente
      this.failed = true;
      try { c.close?.(); } catch { /* ignora */ }
      return false;
    }
    // a partir daqui o `<video>` só toca por dentro do contexto
    this.src = src;
    try {
      this.comp = c.createDynamicsCompressor();
      this.bands = EQ_BANDS.map((b) => {
        const f = c.createBiquadFilter();
        f.type = b.type;
        f.frequency.value = b.hz;
        f.Q.value = b.q;
        return f;
      });
      this.gain = c.createGain();
      this.limiter = c.createDynamicsCompressor();
      this.limiter.knee.value = LIMITER.knee;
      this.limiter.ratio.value = LIMITER.ratio;
      this.limiter.attack.value = LIMITER.attack;
      this.limiter.release.value = LIMITER.release;
      this.ctx = c;
      return true;
    } catch {
      // falhou com o vídeo já capturado: tenta ao menos o desvio; se nem isso, o `<video>` fica mudo e o adaptador o troca
      this.failed = true;
      this.comp = null; this.bands = []; this.gain = null; this.limiter = null;
      try {
        src.connect(c.destination);
        this.ctx = c;
        this.mode = 'bypass';
      } catch {
        this.broke = true;
        this.src = null;
        try { c.close?.(); } catch { /* ignora */ }
      }
      return false;
    }
  }

  private set(p: ParamLike, v: number): void {
    const t = this.ctx?.currentTime;
    if (typeof p.setTargetAtTime === 'function' && typeof t === 'number') p.setTargetAtTime(v, t, RAMP_SEC / 3);
    else p.value = v;
  }

  /** Atualiza parâmetros (com rampa) e só religa os nós quando muda entre desvio e cadeia completa. */
  private apply(): void {
    const p = this.plan;
    const full = !!(p && this.allowed && this.comp && this.gain && this.limiter);
    if (full && p) {
      const c = p.comp ?? COMP_OFF;
      const comp = this.comp as CompressorLike;
      this.set(comp.threshold, c.thresholdDb);
      this.set(comp.knee, c.kneeDb);
      this.set(comp.ratio, c.ratio);
      this.set(comp.attack, c.attackSec);
      this.set(comp.release, c.releaseSec);
      this.bands.forEach((f, i) => this.set(f.gain, p.eq[i] || 0));
      const lim = this.limiter as CompressorLike;
      this.set(lim.threshold, p.limitDb);
      const gainDb = p.gainDb - browserMakeupDb(c.thresholdDb, c.ratio) - browserMakeupDb(p.limitDb, LIMITER.ratio);
      this.set((this.gain as GainLike).gain, dbToLinear(gainDb));
    }
    const mode = full ? 'full' : 'bypass';
    if (mode !== this.mode) this.wire(mode);
  }

  private wire(mode: 'bypass' | 'full'): void {
    const c = this.ctx;
    if (!c || !this.src) return;
    const nodes: NodeLike[] = [this.src, ...(this.comp ? [this.comp] : []), ...this.bands, ...(this.gain ? [this.gain] : []), ...(this.limiter ? [this.limiter] : [])];
    for (const n of nodes) { try { n.disconnect(); } catch { /* sem ligações */ } }
    const chain: NodeLike[] = [this.src];
    if (mode === 'full' && this.comp && this.gain && this.limiter) chain.push(this.comp, ...this.bands, this.gain, this.limiter);
    for (let i = 0; i + 1 < chain.length; i++) chain[i].connect(chain[i + 1]);
    chain[chain.length - 1].connect(c.destination);
    this.mode = mode;
  }
}
