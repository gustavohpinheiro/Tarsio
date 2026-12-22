// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Um único core worker do guia, reaproveitado entre atualizações e recasamentos e encerrado quando ocioso. */
import { openExclusiveWorker } from './worker-gate';
import type { WorkerRpc } from './worker-rpc';

export interface GuideWorkerOptions {
  diagnostics: () => boolean;
  /** Tempo parado até devolver a memória (padrão 20 s). */
  idleMs?: number;
  /** Espera máxima pela vaga única de worker antes de usar a thread principal (padrão 90 s). */
  slotTimeoutMs?: number;
}

/** O que o gerenciador precisa do worker do guia. */
export interface GuideWorkers {
  use<T>(run: (worker: WorkerRpc) => Promise<T>, signal?: AbortSignal): Promise<T | null>;
  close(): void;
}

export class GuideWorkerPool implements GuideWorkers {
  private worker: WorkerRpc | null = null;
  private opening: Promise<WorkerRpc | null> | null = null;
  private users = 0;
  private idleTimer: ReturnType<typeof setTimeout> | null = null;
  private closed = false;

  constructor(private readonly options: GuideWorkerOptions) {}

  get isOpen(): boolean { return this.worker !== null; }

  /** Fecha o worker se ninguém o usa (chamado quando outro tipo de worker espera a vaga). */
  closeIfIdle(): boolean {
    if (this.users > 0) return false;
    this.closeWorker();
    return true;
  }

  close(): void { this.closed = true; this.closeWorker(); }

  private closeWorker(): void {
    if (this.idleTimer !== null) { clearTimeout(this.idleTimer); this.idleTimer = null; }
    const worker = this.worker; this.worker = null;
    worker?.close();
  }

  /** Executa `run` no worker do guia. `null` = worker indisponível (use a thread principal). */
  async use<T>(run: (worker: WorkerRpc) => Promise<T>, signal?: AbortSignal): Promise<T | null> {
    if (this.closed) return null;
    this.users++;
    if (this.idleTimer !== null) { clearTimeout(this.idleTimer); this.idleTimer = null; }
    try {
      const worker = await this.ensure(signal);
      if (!worker) return null;
      return await run(worker);
    } finally {
      this.users--;
      if (this.users === 0 && this.worker && !this.closed) {
        this.idleTimer = setTimeout(() => { this.idleTimer = null; this.closeIfIdle(); }, this.options.idleMs ?? 20_000);
      }
    }
  }

  private ensure(signal?: AbortSignal): Promise<WorkerRpc | null> {
    if (signal?.aborted) return Promise.reject(new DOMException('Cancelado', 'AbortError'));
    if (this.worker) return Promise.resolve(this.worker);
    if (!this.opening) {
      this.opening = (async () => {
        const slot = new AbortController();
        const timer = setTimeout(() => slot.abort(), this.options.slotTimeoutMs ?? 90_000);
        try {
          const worker = await openExclusiveWorker([{ diagnostics: this.options.diagnostics() }], 60_000, slot.signal, () => this.closeIfIdle());
          if (!worker) return null;
          const close = worker.close.bind(worker);
          worker.close = (error?: Error) => { if (this.worker === worker) this.worker = null; close(error); };
          this.worker = worker;
          return worker;
        } catch { return null; }
        finally { clearTimeout(timer); this.opening = null; }
      })();
    }
    return this.opening;
  }
}
