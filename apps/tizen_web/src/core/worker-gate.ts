// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Um core worker de cada vez (TV de 1 GB): atualização da playlist, notas e guia pedem a vaga aqui.
 * Quem está parado (ex.: worker do guia ocioso) libera a vaga assim que outro precisa dela.
 */
import { openWorkerOrFallback, createCoreWorker, type WorkerRpc } from './worker-rpc';

interface Holder { token: object; idleRelease?: () => boolean }
let holder: Holder | null = null;
const queue: Array<{ grant: (h: Holder) => void; abort: (e: Error) => void; token: object }> = [];

function drain(): void {
  while (!holder && queue.length) {
    const next = queue.shift()!;
    holder = { token: next.token };
    next.grant(holder);
  }
  // Alguém espera e o dono está só ocioso: peça para sair.
  if (holder && queue.length && holder.idleRelease?.()) drain();
}

/** Espera a vaga única de worker. Devolve a função que a libera (idempotente). */
export function acquireWorkerSlot(signal?: AbortSignal): Promise<{ release: () => void; holder: Holder }> {
  return new Promise((resolve, reject) => {
    const token = {};
    const entry = {
      token,
      grant: (h: Holder) => resolve({ holder: h, release: () => { if (holder === h) { holder = null; drain(); } } }),
      abort: reject,
    };
    const onAbort = () => {
      const at = queue.indexOf(entry);
      if (at >= 0) { queue.splice(at, 1); reject(new DOMException('Cancelado', 'AbortError')); }
    };
    if (signal?.aborted) { reject(new DOMException('Cancelado', 'AbortError')); return; }
    signal?.addEventListener('abort', onAbort, { once: true });
    queue.push(entry);
    drain();
  });
}

/**
 * Abre um core worker dentro da vaga única. `idleRelease` (opcional) é chamado quando outro pedido espera:
 * deve fechar o worker e devolver true se estava ocioso. Fechar o worker devolve a vaga.
 */
export async function openExclusiveWorker(
  initializeArgs: unknown[], timeoutMs: number, signal?: AbortSignal, idleRelease?: () => boolean,
): Promise<WorkerRpc | null> {
  const slot = await acquireWorkerSlot(signal);
  slot.holder.idleRelease = idleRelease;
  let result: WorkerRpc | null = null;
  try {
    result = await openWorkerOrFallback(() => createCoreWorker(true), async () => null, timeoutMs, initializeArgs, signal) as WorkerRpc | null;
  } finally {
    if (!result) slot.release();
  }
  if (!result) return null;
  const close = result.close.bind(result);
  result.close = (error?: Error) => { close(error); slot.release(); };
  return result;
}

/** Só para testes. */
export function resetWorkerGate(): void { holder = null; queue.length = 0; }
