/**
 * Cadeia Web Audio do player HTML5 (navegador e webOS):
 * `MediaElementSource → DynamicsCompressor → BiquadFilter (5 bandas) → Gain → DynamicsCompressor (limitador) → destino`.
 *
 * O contexto só é criado quando há algo a processar; depois que o `<video>` foi capturado ele não volta
 * a tocar sem o contexto, então sem plano a fonte vai direto ao destino (desvio). Mídia de outra origem
 * sem CORS sai muda ao passar pelo Web Audio: o adaptador só libera a cadeia para fluxos seguros
 * (MSE/blob e mesma origem) e troca o `<video>` quando precisa voltar a tocar sem a cadeia.
 */

import { EQ_BANDS, type AudioPlan } from '../core/audio';

export interface ParamLike { value: number }
export interface NodeLike { connect(to: unknown): unknown; disconnect(): void }
export interface CompressorLike extends NodeLike { threshold: ParamLike; knee: ParamLike; ratio: ParamLike; attack: ParamLike; release: ParamLike }
export interface BiquadLike extends NodeLike { type: string; frequency: ParamLike; Q: ParamLike; gain: ParamLike }
export interface GainLike extends NodeLike { gain: ParamLike }
export interface AudioContextLike {
  readonly destination: unknown;
  readonly state: string;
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

export function dbToLinear(db: number): number {
  return Math.pow(10, db / 20);
}

/** `true` quando o fluxo pode passar pelo Web Audio sem ficar mudo: blob/data, caminho relativo (inclui o proxy de DEV) ou mesma origem. */
export function sameOriginMedia(url: string, origin: string): boolean {
  if (/^(blob|data):/i.test(url)) return true;
  if (!/^[a-z][a-z0-9+.-]*:/i.test(url) && url.slice(0, 2) !== '//') return true;
  return !!origin && url.indexOf(origin + '/') === 0;
}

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

  constructor(private readonly media: unknown, private readonly make: () => AudioContextLike | null = defaultAudioContext) {}

  /** O `<video>` já foi capturado pelo Web Audio (não toca mais sem o contexto). */
  captured(): boolean {
    return this.src !== null;
  }

  /** `false` = fluxo que ficaria mudo; a cadeia não é criada (e, se já existir, quem chama troca o `<video>`). */
  setAllowed(allowed: boolean): void {
    this.allowed = allowed;
    if (this.ctx) this.wire();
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
    this.ctx = null; this.src = null; this.comp = null; this.bands = []; this.gain = null; this.limiter = null;
    try { const r = c?.close?.(); if (r && typeof (r as Promise<void>).catch === 'function') (r as Promise<void>).catch(() => undefined); } catch { /* já fechado */ }
  }

  private create(): boolean {
    if (this.failed) return false;
    const c = this.make();
    if (!c) { this.failed = true; return false; }
    try {
      this.src = c.createMediaElementSource(this.media);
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
      // limitador: joelho 0, razão máxima, ataque curto; o `threshold` vem do plano
      this.limiter.knee.value = 0;
      this.limiter.ratio.value = 20;
      this.limiter.attack.value = 0.001;
      this.limiter.release.value = 0.1;
      this.ctx = c;
      return true;
    } catch {
      this.failed = true;
      this.ctx = null; this.src = null;
      try { c.close?.(); } catch { /* ignora */ }
      return false;
    }
  }

  private apply(): void {
    const p = this.plan;
    if (p && this.comp && this.gain && this.limiter) {
      if (p.comp) {
        this.comp.threshold.value = p.comp.thresholdDb;
        this.comp.knee.value = p.comp.kneeDb;
        this.comp.ratio.value = p.comp.ratio;
        this.comp.attack.value = p.comp.attackSec;
        this.comp.release.value = p.comp.releaseSec;
      }
      this.bands.forEach((f, i) => { f.gain.value = p.eq[i] || 0; });
      this.gain.gain.value = dbToLinear(p.gainDb);
      this.limiter.threshold.value = p.limitDb;
    }
    this.wire();
  }

  /** Religa os nós conforme o plano; sem plano (ou fluxo não liberado) a fonte vai direto ao destino. */
  private wire(): void {
    const c = this.ctx;
    if (!c || !this.src) return;
    const nodes: NodeLike[] = [this.src, ...(this.comp ? [this.comp] : []), ...this.bands, ...(this.gain ? [this.gain] : []), ...(this.limiter ? [this.limiter] : [])];
    for (const n of nodes) { try { n.disconnect(); } catch { /* sem ligações */ } }
    const p = this.plan;
    const chain: NodeLike[] = [this.src];
    if (p && this.allowed && this.comp && this.gain && this.limiter) {
      if (p.comp) chain.push(this.comp);
      for (let i = 0; i < this.bands.length; i++) if (Math.abs(p.eq[i] || 0) >= 0.05) chain.push(this.bands[i]);
      chain.push(this.gain, this.limiter);
    }
    for (let i = 0; i + 1 < chain.length; i++) chain[i].connect(chain[i + 1]);
    chain[chain.length - 1].connect(c.destination);
  }
}
