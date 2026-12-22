// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { PreparedCatalog } from './sources';
import coreWorkerUrl from './core-worker.ts?worker&url';
/** Transporte de mensagens para chamadas ao núcleo fora da interface. */
import { recordTiming, type TimingEntry } from './timings';
export interface WorkerPort {
  postMessage(message: unknown, transfer?: Transferable[]): void;
  addEventListener(type: 'message' | 'error' | 'messageerror', listener: EventListener): void;
  removeEventListener(type: 'message' | 'error' | 'messageerror', listener: EventListener): void;
  terminate(): void;
}
export type WorkerProgress = { id: number; stage: string; percent: number };
type Response = { type: 'cancelled'; id: number } | { type: 'result'; id: number; value: unknown } | { type: 'failure'; id: number; message: string } | ({ type: 'progress' } & WorkerProgress);
interface Pending { resolve(value: unknown): void; reject(error: Error): void; cleanup(): void }
export class WorkerUnavailableError extends Error {
  constructor(message = 'Worker indisponível') { super(message); this.name = 'WorkerUnavailableError'; }
}

export class WorkerRpc {
  private sequence = 0;
  private pending = new Map<number, Pending>();
  private closed = false;
  private progress = new Set<(event: WorkerProgress) => void>();
  private prepared: ((value: PreparedCatalog) => void) | null = null;
  private shrink: ((oldCount: number, newCount: number) => Promise<boolean>) | null = null;
  private readonly onMessage: EventListener = (event) => {
    const raw = (event as MessageEvent).data as Record<string, unknown>;
    if (raw?.type === 'catalog_prepared' && raw.prepared && typeof raw.prepared === 'object') {
      const value = raw.prepared as { generation?: unknown; manifest?: unknown; buffers?: Record<string, ArrayBuffer> };
      if (typeof value.generation === 'string' && typeof value.manifest === 'string') this.prepared?.({ generation: value.generation, manifest: value.manifest, buffers: value.buffers });
      return;
    }
    if (raw?.type === 'timing' && raw.entry && typeof raw.entry === 'object') {
      const entry = raw.entry as TimingEntry;
      if (typeof entry.stage === 'string' && typeof entry.ms === 'number') recordTiming('worker.' + entry.stage, entry.ms, entry.count, entry.maxMs);
      return;
    }
    if (raw?.type === 'shrink_request' && typeof raw.id === 'number' && typeof raw.oldCount === 'number' && typeof raw.newCount === 'number') {
      const id = raw.id;
      void (this.shrink?.(raw.oldCount, raw.newCount) ?? Promise.resolve(false)).then(allowed => {
        if (!this.closed) this.worker.postMessage({ type: 'shrink_response', id, allowed });
      }, () => { if (!this.closed) this.worker.postMessage({ type: 'shrink_response', id, allowed: false }); });
      return;
    }
    const data = raw as unknown as Response;
    if (!data || typeof data.id !== 'number') return;
    if (data.type === 'progress') {
      if (this.pending.has(data.id)) for (const listener of this.progress) listener(data);
      return;
    }
    if (data.type !== 'result' && data.type !== 'failure' && data.type !== 'cancelled') return;
    const request = this.pending.get(data.id); if (!request) return;
    this.pending.delete(data.id); request.cleanup();
    if (data.type === 'result') request.resolve(data.value);
    else if (data.type === 'cancelled') request.reject(new DOMException('Cancelado', 'AbortError'));
    else request.reject(new Error(data.message));
  };
  private readonly onError: EventListener = () => { this.close(new WorkerUnavailableError()); };
  constructor(private readonly worker: WorkerPort) {
    worker.addEventListener('message', this.onMessage);
    worker.addEventListener('error', this.onError);
    worker.addEventListener('messageerror', this.onError);
  }
  subscribeProgress(listener: (event: WorkerProgress) => void): () => void {
    this.progress.add(listener); return () => { this.progress.delete(listener); };
  }
  onCatalogPrepared(handler: (value: PreparedCatalog) => void): void { this.prepared = handler; }
  confirmShrink(handler: (oldCount: number, newCount: number) => Promise<boolean>): void { this.shrink = handler; }
  call<T>(method: string, args: unknown[] = [], options: { signal?: AbortSignal; transfer?: Transferable[]; waitForCancel?: boolean } = {}): Promise<T> {
    if (this.closed) return Promise.reject(new WorkerUnavailableError());
    if (options.signal?.aborted) return Promise.reject(new DOMException('Cancelado', 'AbortError'));
    const id = ++this.sequence;
    return new Promise<T>((resolve, reject) => {
      let cancelTimer: ReturnType<typeof setTimeout> | undefined;
      const cancel = () => {
        const request = this.pending.get(id); if (!request) return;
        try {
          this.worker.postMessage({ type: 'cancel', id });
          if (options.waitForCancel) cancelTimer = setTimeout(() => this.close(new DOMException('Cancelado', 'AbortError')), 5000);
          else { this.pending.delete(id); request.cleanup(); reject(new DOMException('Cancelado', 'AbortError')); }
        }
        catch { this.pending.delete(id); request.cleanup(); reject(new DOMException('Cancelado', 'AbortError')); }
      };
      const cleanup = () => { if (cancelTimer !== undefined) clearTimeout(cancelTimer); options.signal?.removeEventListener('abort', cancel); };
      this.pending.set(id, { resolve: value => resolve(value as T), reject, cleanup });
      options.signal?.addEventListener('abort', cancel, { once: true });
      try { this.worker.postMessage({ type: 'call', id, method, args }, options.transfer); }
      catch (error) {
        if (error instanceof DOMException && error.name === 'DataCloneError') { this.pending.delete(id); cleanup(); reject(error); }
        else this.close(new WorkerUnavailableError());
      }
    });
  }
  setRefreshControl(paused: boolean, bytesPerSecond: number): void {
    if (this.closed) return;
    try { this.worker.postMessage({ type: 'refresh_control', paused, bytesPerSecond }); }
    catch { this.close(new WorkerUnavailableError()); }
  }
  close(error = new Error('Worker encerrado')): void {
    if (this.closed) return;
    this.closed = true;
    this.worker.removeEventListener('message', this.onMessage);
    this.worker.removeEventListener('error', this.onError);
    this.worker.removeEventListener('messageerror', this.onError);
    this.worker.terminate();
    for (const request of this.pending.values()) { request.cleanup(); request.reject(error); }
    this.pending.clear(); this.progress.clear();
  }
}

/** Flag de build: o núcleo em segundo plano permanece experimental e desligado por padrão. */
export const EXPERIMENTAL_BACKGROUND_CORE = import.meta.env.VITE_TN_EXPERIMENTAL_BACKGROUND_CORE === '1';

/**
 * Resolved once while the bundle is loading: in the IIFE build `import.meta.url` becomes
 * `document.currentScript.src`, which is null later on, and the fallback (`document.baseURI`)
 * points at the app root instead of `assets/` on the Tizen widget (file:///index.html).
 */
const CORE_WORKER_URL = coreWorkerUrl;

/** Cria o transporte experimental; a ligação com a interface ainda não está implementada. */
export function createCoreWorker(allowBackgroundRefresh = false): WorkerRpc {
  if (!allowBackgroundRefresh && !EXPERIMENTAL_BACKGROUND_CORE) throw new Error('Núcleo em segundo plano experimental desativado');
  const worker = import.meta.env.DEV
    ? new Worker(CORE_WORKER_URL, { type: 'module' })
    : new Worker(CORE_WORKER_URL);
  return new WorkerRpc(worker);
}

/** Fallback apenas antes de publicar estado no Worker; não repete mutações já iniciadas. */
export async function openWorkerOrFallback<T>(make: () => WorkerRpc, fallback: () => Promise<T>, timeoutMs = 10_000, initializeArgs: unknown[] = [], signal?: AbortSignal): Promise<WorkerRpc | T> {
  let worker: WorkerRpc | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    worker = make();
    await Promise.race([
      worker.call('initialize', initializeArgs, { signal }),
      new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error('Worker não respondeu')), timeoutMs); }),
    ]);
    return worker;
  }
  catch (error) { worker?.close(); if (signal?.aborted) throw error; return fallback(); }
  finally { if (timer !== undefined) clearTimeout(timer); }
}
