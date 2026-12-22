// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Buffer do AVPlay (em segundos). `PLAYER_BUFFER_FOR_PLAY` é quanto precisa estar guardado antes de começar a
 * tocar; `PLAYER_BUFFER_FOR_RESUME`, quanto se junta ao retomar depois de uma queda de banda.
 *
 * - Ao vivo: os dois usam o valor das configurações (a margem é o que protege o canal).
 * - Filme/episódio (VOD): o início usa no máximo `VOD_START_MAX_SEC` (o arquivo está inteiro no servidor e o
 *   player continua enchendo o buffer tocando), e a retomada mantém o valor das configurações. O vídeo começa mais
 *   cedo sem perder a proteção contra travadas depois.
 */
export const VOD_START_MAX_SEC = 3;

export interface BufferPlan { playSec: number; resumeSec: number }

export function bufferPlan(live: boolean, bufferMs: number): BufferPlan {
  const sec = Math.max(1, Math.round(bufferMs / 1000));
  return { playSec: live ? sec : Math.min(sec, VOD_START_MAX_SEC), resumeSec: sec };
}

/** Modelo simples do tempo até o primeiro quadro (s): conexão + encher o buffer inicial (usado nas medições simuladas). */
export function modelFirstFrameSec(o: { connectSec: number; bitrateMbps: number; bandwidthMbps: number; playSec: number }): number {
  return o.connectSec + (o.playSec * o.bitrateMbps) / Math.max(0.1, o.bandwidthMbps);
}

/** Porcentagem de carregamento estimada: segundos já guardados à frente da posição contra o alvo do buffer (0 a 99: 100% só quando sai do buffering). */
export function estimateBufferPercent(aheadSec: number, targetSec: number): number {
  if (!(targetSec > 0) || !Number.isFinite(aheadSec)) return 0;
  return Math.max(0, Math.min(99, Math.round((aheadSec / targetSec) * 100)));
}

/**
 * Limita a frequência do número mostrado na tela: só troca depois de `minMs` desde a última troca, e só se o
 * valor mudou. `null` (sem informação) zera e some o número.
 */
export class PercentThrottle {
  private shown: number | null = null;
  private at = 0;
  constructor(private readonly minMs = 500) {}
  next(pct: number | null, nowMs: number): number | null {
    if (pct === null || !Number.isFinite(pct)) { this.shown = null; return null; }
    const v = Math.max(0, Math.min(100, Math.round(pct)));
    if (this.shown === null || (v !== this.shown && (nowMs - this.at >= this.minMs || v === 100))) { this.shown = v; this.at = nowMs; }
    return this.shown;
  }
  reset(): void { this.shown = null; this.at = 0; }
}

/** Toques rápidos de CH+/CH− no player de série viram um só episódio, aberto depois deste intervalo (ms). */
export const STEP_DEBOUNCE_MS = 500;
