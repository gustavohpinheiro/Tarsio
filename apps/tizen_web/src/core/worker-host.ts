// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Servidor serial de requisições: mutações do núcleo nunca se intercalam. */
export interface HostPort {
  postMessage(message: unknown): void;
  addEventListener(type: 'message', listener: EventListener): void;
  removeEventListener(type: 'message', listener: EventListener): void;
}
export type HostHandler = (args: unknown[], signal: AbortSignal, progress: (stage: string, percent: number) => void) => unknown | Promise<unknown>;
type Message = { type: 'call'; id: number; method: string; args: unknown[] } | { type: 'cancel'; id: number };
export function serveWorker(port: HostPort, handlers: Record<string, HostHandler>): () => void {
  const pending = new Map<number, AbortController>();
  let serial = Promise.resolve();
  let closed = false;
  const listener: EventListener = event => {
    const msg = (event as MessageEvent).data as Message;
    if (!msg || !Number.isSafeInteger(msg.id)) return;
    if (msg.type === 'cancel') { pending.get(msg.id)?.abort(); return; }
    if (msg.type !== 'call' || typeof msg.method !== 'string' || !Array.isArray(msg.args) || pending.has(msg.id)) return;
    const controller = new AbortController(); pending.set(msg.id, controller);
    serial = serial.then(async () => {
      let committed = false;
      try {
        if (closed || controller.signal.aborted) return;
        const handler = Object.prototype.hasOwnProperty.call(handlers, msg.method) ? handlers[msg.method] : undefined;
        if (!handler) throw new Error('Método desconhecido');
        const value = await handler(msg.args, controller.signal, (stage, percent) => {
          if (!closed && !controller.signal.aborted) port.postMessage({ type: 'progress', id: msg.id, stage, percent });
        });
        committed = !!value && typeof value === 'object' && (value as { commitComplete?: boolean }).commitComplete === true;
        if (!closed && (!controller.signal.aborted || committed)) port.postMessage({ type: 'result', id: msg.id, value });
      } catch (error) {
        if (!closed && !controller.signal.aborted) port.postMessage({ type: 'failure', id: msg.id, message: error instanceof Error ? error.message : String(error) });
      } finally {
        pending.delete(msg.id);
        if (!closed && controller.signal.aborted && !committed) port.postMessage({ type: 'cancelled', id: msg.id });
      }
    });
  };
  port.addEventListener('message', listener);
  return () => { closed = true; port.removeEventListener('message', listener); for (const controller of pending.values()) controller.abort(); pending.clear(); };
}
