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
