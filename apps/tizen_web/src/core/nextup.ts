// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Pré-busca "do que vem a seguir" (próximo episódio e "Continuar assistindo") sem incomodar o provedor de IPTV.
 *
 * Ideia vinda dos gerenciadores de download (fila com prioridade, uma tarefa de cada vez, tempo limite curto,
 * nunca repetir o que já veio), com uma regra acima de todas: provedores limitam conexões por conta, então
 * NADA que fale com o servidor do provedor roda enquanto algo toca, e nunca duas coisas ao mesmo tempo.
 *
 * - `provider`: fala com o servidor do provedor (lista de episódios da série). Só com nada tocando, uma por vez,
 *   no máximo `PROVIDER_PER_RUN` por rodada e com tempo limite curto.
 * - `own`: metadados do TMDb e imagens (o agendador de imagens tem a própria trava de ociosidade). Também uma por vez,
 *   mas podem rodar durante a reprodução porque não tocam no provedor.
 */

import { recordTiming } from './timings';
import { cancellation } from './net';

export type StepClass = 'provider' | 'own';

export interface NextUpStep {
  key: string;
  cls: StepClass;
  /** Recebe um sinal: o passo precisa repassá-lo à rede; ele aborta no tempo limite e quando a reprodução começa. */
  run(signal: AbortSignal): Promise<void> | void;
}

export const PROVIDER_PER_RUN = 2;
export const PROVIDER_TIMEOUT_MS = 8_000;
export const OWN_TIMEOUT_MS = 15_000;
export const RETRY_AFTER_MS = 10 * 60_000;
const POKE_IDLE_MS = 1_500;
const POKE_PLAYING_MS = 5_000;
export const BUSY_RETRY_MS = 6_000;

export interface NextUpDeps {
  /** Algo está tocando (ou carregando): o provedor não pode receber pedidos extras. */
  isPlaying(): boolean;
  /** Usuário mexeu no controle há pouco: espera um pouco antes de gastar rede/CPU. */
  isBusy?(): boolean;
  /** Passos desejados, em ordem de prioridade (já descontado o que o aparelho já sabe). */
  plan(): NextUpStep[];
  /** Assinatura barata do estado: se não mudou desde a última rodada, não refaz o plano. */
  signature?(): string;
  now(): number;
}

export interface NextUpStats { ran: number; providerRan: number; skippedPlaying: number; failed: number; timedOut: number; aborted: number }

type Outcome = 'ok' | 'timeout' | 'aborted';

function untilAborted(work: Promise<void>, signal: AbortSignal): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    const onAbort = (): void => reject(new Error('cancelado'));
    if (signal.aborted) { onAbort(); return; }
    signal.addEventListener('abort', onAbort);
    work.then(() => { signal.removeEventListener('abort', onAbort); resolve(); }, e => { signal.removeEventListener('abort', onAbort); reject(e); });
  });
}

export class NextUpPrefetcher {
  readonly stats: NextUpStats = { ran: 0, providerRan: 0, skippedPlaying: 0, failed: 0, timedOut: 0, aborted: 0 };
  private done = new Set<string>();
  private failedAt = new Map<string, number>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running = false;
  private lastSignature = '';
  private stopped = false;
  /** Quantos passos de provedor estão em andamento: sempre 0 ou 1 (e 0 com algo tocando). */
  providerActive = 0;
  maxProviderActive = 0;
  /** Passo de provedor em andamento (para `abortProvider`). */
  private providerCtl: { abort(): void } | null = null;
  private providerAborted = false;

  constructor(private readonly d: NextUpDeps) {}

  /** A reprodução começou: cancela o pedido de provedor em andamento (o passo termina de verdade antes de qualquer outro). */
  abortProvider(): void {
    if (this.providerCtl) { this.providerAborted = true; this.providerCtl.abort(); }
  }

  /**
   * Roda o passo com o sinal de cancelamento. No tempo limite aborta e CONTINUA esperando a promessa terminar de
   * verdade: só depois o passo deixa de contar como ativo e o próximo pode começar (nunca 2 conexões ao provedor).
   */
  private async execute(step: NextUpStep): Promise<Outcome> {
    const ctl = cancellation();
    const provider = step.cls === 'provider';
    let timedOut = false;
    if (provider) { this.providerCtl = ctl; this.providerAborted = false; }
    const timer = setTimeout(() => { timedOut = true; ctl.abort(); }, provider ? PROVIDER_TIMEOUT_MS : OWN_TIMEOUT_MS);
    try {
      if (provider) await step.run(ctl.signal); // o passo de provedor só termina quando o pedido real termina
      else await untilAborted(Promise.resolve(step.run(ctl.signal)), ctl.signal); // 'own' corre contra o tempo limite
      return 'ok';
    } catch (error) {
      if (timedOut) return 'timeout';
      if (provider && (error as { busy?: boolean } | null)?.busy) return 'aborted'; // trava global de pré-busca ocupada: adia sem marcar falha
      if (provider && this.providerAborted) return 'aborted';
      throw error;
    } finally {
      clearTimeout(timer);
      if (this.providerCtl === ctl) this.providerCtl = null;
    }
  }

  /** Pede uma rodada em breve (no máximo uma agendada; mais espaçada durante a reprodução). */
  poke(delay?: number): void {
    if (this.stopped || this.timer || this.running) return;
    this.timer = setTimeout(() => { this.timer = undefined; void this.run(); }, delay ?? (this.d.isPlaying() ? POKE_PLAYING_MS : POKE_IDLE_MS));
  }

  stop(): void {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer);
    this.timer = undefined;
  }

  /** Esquece o que já foi feito (troca de perfil/fonte). */
  reset(): void {
    this.done.clear();
    this.failedAt.clear();
    this.lastSignature = '';
  }

  private pending(step: NextUpStep): boolean {
    if (this.done.has(step.key)) return false;
    const failed = this.failedAt.get(step.key);
    return failed === undefined || this.d.now() - failed >= RETRY_AFTER_MS;
  }

  async run(): Promise<void> {
    if (this.running || this.stopped) return;
    const signature = this.d.signature?.() ?? '';
    const playing = this.d.isPlaying();
    const key = `${playing ? 'p' : 'i'}|${signature}`;
    if (this.d.signature && key === this.lastSignature) return;
    this.running = true;
    let providerRuns = 0;
    let deferred = false;
    let busyDeferred = false;
    try {
      for (const step of this.d.plan()) {
        if (this.stopped) return;
        if (!this.pending(step)) continue;
        if (this.d.isBusy?.()) { deferred = true; break; }
        if (step.cls === 'provider') {
          if (this.d.isPlaying()) { this.stats.skippedPlaying++; continue; }
          if (providerRuns >= PROVIDER_PER_RUN) { deferred = true; continue; }
        }
        const start = typeof performance !== 'undefined' ? performance.now() : Date.now();
        if (step.cls === 'provider') { this.providerActive++; this.maxProviderActive = Math.max(this.maxProviderActive, this.providerActive); }
        try {
          const outcome = await this.execute(step);
          if (outcome === 'timeout') { this.stats.timedOut++; this.failedAt.set(step.key, this.d.now()); }
          else if (outcome === 'aborted') { this.stats.aborted++; deferred = true; busyDeferred = true; }
          else this.done.add(step.key);
        } catch {
          this.stats.failed++;
          this.failedAt.set(step.key, this.d.now());
        } finally {
          if (step.cls === 'provider') { this.providerActive--; providerRuns++; this.stats.providerRan++; }
          this.stats.ran++;
          recordTiming(`nextup.${step.cls}`, (typeof performance !== 'undefined' ? performance.now() : Date.now()) - start);
        }
      }
    } finally {
      this.running = false;
      // Passos adiados (usuário mexendo, cota de provedor) ou pulados por reprodução voltam na próxima rodada.
      this.lastSignature = deferred ? '' : key;
      // Adiado por trava ocupada/pedido do usuário/aborto: espera mais antes de tentar de novo (não fica batendo a cada 1,5 s).
      if (deferred) this.poke(busyDeferred ? BUSY_RETRY_MS : undefined);
    }
  }
}

// ----------------------------------------------------------------------------- plano

export interface NextUpEntry {
  id: string;
  kind: 'vod' | 'episode';
  seriesId?: string | null;
  img?: string | null;
}

export interface NextUpInput {
  /** Episódio tocando agora (ou o último aberto), se houver. */
  current: string | null;
  /** Itens de "Continuar assistindo", mais recentes primeiro. */
  entries: NextUpEntry[];
  seriesIdOf(episodeId: string): string | null;
  seriesLoaded(seriesId: string): boolean;
  /** Próximo episódio já conhecido (sem rede), com capa e temporada. */
  nextOf(episodeId: string): { id: string; cover?: string | null; season?: number } | null;
  tmdbEnabled: boolean;
  hasMeta(id: string): boolean;
  hasSeasonMeta(seriesId: string, season: number): boolean;
  loadSeries(seriesId: string, signal: AbortSignal): Promise<void>;
  loadMeta(id: string, signal: AbortSignal): Promise<void>;
  loadSeason(seriesId: string, season: number, signal: AbortSignal): Promise<void>;
  warmImages(urls: (string | null | undefined)[]): void;
  limit?: number;
}

/** Ordem: próximo episódio do que toca (só TMDb/capa) -> "Continuar assistindo" (lista, metadados, capas). */
export function buildNextUpPlan(i: NextUpInput): NextUpStep[] {
  const steps: NextUpStep[] = [];
  const seen = new Set<string>();
  const add = (step: NextUpStep): void => { if (!seen.has(step.key)) { seen.add(step.key); steps.push(step); } };
  const forEpisode = (episodeId: string, sid: string | null): void => {
    if (!sid) return;
    if (!i.seriesLoaded(sid)) {
      add({ key: `series:${sid}`, cls: 'provider', run: signal => i.loadSeries(sid, signal) });
      return;
    }
    const next = i.nextOf(episodeId);
    if (!next) return;
    if (next.cover) add({ key: `img:${next.cover}`, cls: 'own', run: () => i.warmImages([next.cover]) });
    if (i.tmdbEnabled && next.season !== undefined && !i.hasSeasonMeta(sid, next.season)) {
      const season = next.season;
      add({ key: `season:${sid}:${season}`, cls: 'own', run: signal => i.loadSeason(sid, season, signal) });
    }
  };
  if (i.current) forEpisode(i.current, i.seriesIdOf(i.current));
  for (const e of i.entries.slice(0, i.limit ?? 4)) {
    const sid = e.kind === 'episode' ? e.seriesId ?? i.seriesIdOf(e.id) : null;
    const metaId = sid ?? e.id;
    if (i.tmdbEnabled && !i.hasMeta(metaId)) add({ key: `meta:${metaId}`, cls: 'own', run: signal => i.loadMeta(metaId, signal) });
    if (e.img) add({ key: `img:${e.img}`, cls: 'own', run: () => i.warmImages([e.img]) });
    if (e.kind === 'episode') forEpisode(e.id, sid);
  }
  return steps;
}
