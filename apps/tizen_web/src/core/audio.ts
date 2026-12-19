/**
 * Áudio do player: normalização de volume ("modo noturno"), equalizador com perfis e amplificador.
 *
 * Este módulo é o modelo ÚNICO da preferência e da cadeia de processamento: o navegador/webOS monta a
 * cadeia Web Audio com o plano (`player/webaudio.ts`) e o casco Android recebe o MESMO plano em JSON
 * pela ponte (`playerAudio`) e o aplica num `AudioProcessor` do Media3. As tabelas ficam só aqui.
 * A preferência é guardada por perfil do app (cada perfil tem a sua).
 */

export type Normalization = 'off' | 'light' | 'night';
export type EqPreset = 'flat' | 'voice' | 'bass' | 'treble' | 'cinema';

export interface AudioPrefs {
  normalization: Normalization;
  equalizer: EqPreset;
  /** Amplificação em dB, de 0 a +12. */
  gainDb: number;
}

export const NORMALIZATIONS: readonly Normalization[] = ['off', 'light', 'night'];
export const EQ_PRESETS: readonly EqPreset[] = ['flat', 'voice', 'bass', 'treble', 'cinema'];
export const GAIN_STEPS: readonly number[] = [0, 2, 4, 6, 8, 10, 12];
export const MAX_GAIN_DB = 12;

export const DEFAULT_AUDIO: AudioPrefs = { normalization: 'off', equalizer: 'flat', gainDb: 0 };

/** Valida qualquer valor lido do armazenamento: o que não for reconhecido volta ao padrão. */
export function sanitizeAudio(v: unknown): AudioPrefs {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>;
  const normalization = NORMALIZATIONS.indexOf(o.normalization as Normalization) >= 0 ? (o.normalization as Normalization) : 'off';
  const equalizer = EQ_PRESETS.indexOf(o.equalizer as EqPreset) >= 0 ? (o.equalizer as EqPreset) : 'flat';
  const g = typeof o.gainDb === 'number' && isFinite(o.gainDb) ? o.gainDb : 0;
  return { normalization, equalizer, gainDb: Math.min(MAX_GAIN_DB, Math.max(0, Math.round(g))) };
}

export function isNeutralAudio(a: AudioPrefs): boolean {
  return a.normalization === 'off' && a.equalizer === 'flat' && a.gainDb === 0;
}

/** Banda do equalizador (filtros biquad do "Audio EQ Cookbook"; mesmo desenho no Web Audio e no Android). */
export interface EqBand {
  type: 'lowshelf' | 'peaking' | 'highshelf';
  hz: number;
  q: number;
}

export const EQ_BANDS: readonly EqBand[] = [
  { type: 'lowshelf', hz: 120, q: 0.707 },
  { type: 'peaking', hz: 500, q: 1 },
  { type: 'peaking', hz: 1500, q: 1 },
  { type: 'peaking', hz: 4000, q: 1 },
  { type: 'highshelf', hz: 8000, q: 0.707 },
];

/** Ganho de cada banda (dB) por perfil. */
export const EQ_GAINS: Record<EqPreset, readonly number[]> = {
  flat: [0, 0, 0, 0, 0],
  voice: [-3, 0, 3, 3, -1],
  bass: [6, 3, 0, 0, 0],
  treble: [0, 0, 0, 3, 6],
  cinema: [4, 1, -1, 1, 3],
};

/** Compressor de faixa dinâmica. */
export interface CompressorPlan {
  thresholdDb: number;
  kneeDb: number;
  ratio: number;
  attackSec: number;
  releaseSec: number;
  /** Ganho de compensação (dB) somado ao amplificador, para o trecho comprimido não ficar baixo. */
  makeupDb: number;
}

export const COMPRESSORS: Record<Exclude<Normalization, 'off'>, CompressorPlan> = {
  light: { thresholdDb: -24, kneeDb: 12, ratio: 3, attackSec: 0.01, releaseSec: 0.25, makeupDb: 3 },
  night: { thresholdDb: -32, kneeDb: 12, ratio: 6, attackSec: 0.005, releaseSec: 0.3, makeupDb: 6 },
};

/** Teto do limitador final (dBFS): o amplificador nunca estoura o som. */
export const LIMITER_CEILING_DB = -1;

/** Plano pronto para aplicar (Web Audio ou Android). `null` = sem processamento. */
export interface AudioPlan {
  comp: CompressorPlan | null;
  /** Ganho (dB) das bandas de `EQ_BANDS`. */
  eq: number[];
  /** Ganho total (dB): amplificador + compensação do compressor. */
  gainDb: number;
  limitDb: number;
}

export function audioPlan(a: AudioPrefs): AudioPlan | null {
  const p = sanitizeAudio(a);
  if (isNeutralAudio(p)) return null;
  const comp = p.normalization === 'off' ? null : COMPRESSORS[p.normalization];
  return { comp, eq: EQ_GAINS[p.equalizer].slice(), gainDb: p.gainDb + (comp ? comp.makeupDb : 0), limitDb: LIMITER_CEILING_DB };
}

/** Texto JSON do plano para a ponte nativa (`{}` = sem processamento). Chaves curtas, só números. */
export function audioPlanJson(a: AudioPrefs): string {
  const plan = audioPlan(a);
  if (!plan) return '{}';
  const c = plan.comp;
  return JSON.stringify({
    comp: c ? { th: c.thresholdDb, knee: c.kneeDb, ratio: c.ratio, att: c.attackSec, rel: c.releaseSec } : null,
    eq: plan.eq,
    bands: EQ_BANDS.map((b) => [b.type, b.hz, b.q]),
    gain: plan.gainDb,
    limit: plan.limitDb,
  });
}

/** Onde o áudio pode ser processado: `web` (Web Audio), `native` (casco Android), `tv` (AVPlay: só o som da TV) ou `none`. */
export type AudioSupport = 'web' | 'native' | 'tv' | 'none';

/** Preferência de um perfil (cada perfil tem a sua; sem registro = padrão). */
export function audioFor(map: Record<string, unknown> | undefined, profile: string): AudioPrefs {
  return sanitizeAudio(map ? map[profile] : undefined);
}

/** Cópia do mapa com a preferência do perfil trocada; valor neutro remove o registro. */
export function withAudio(map: Record<string, AudioPrefs> | undefined, profile: string, a: AudioPrefs): Record<string, AudioPrefs> {
  const next: Record<string, AudioPrefs> = {};
  for (const k of Object.keys(map ?? {})) next[k] = sanitizeAudio((map as Record<string, unknown>)[k]);
  const p = sanitizeAudio(a);
  if (isNeutralAudio(p)) delete next[profile];
  else next[profile] = p;
  return next;
}
