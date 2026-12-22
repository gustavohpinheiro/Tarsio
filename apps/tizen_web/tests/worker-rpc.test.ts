// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { WorkerRpc, createCoreWorker, EXPERIMENTAL_BACKGROUND_CORE, openWorkerOrFallback, type WorkerPort } from '../src/core/worker-rpc';
import { serveWorker, type HostPort } from '../src/core/worker-host';

function pair() {
  const a = new Map<string, Set<EventListener>>(), b = new Map<string, Set<EventListener>>();
  const add = (map: Map<string, Set<EventListener>>, type: string, listener: EventListener) => { if (!map.has(type)) map.set(type, new Set()); map.get(type)!.add(listener); };
  const emit = (map: Map<string, Set<EventListener>>, type: string, data?: unknown) => { for (const listener of map.get(type) ?? []) listener({ data } as MessageEvent); };
  const worker: WorkerPort = {
    postMessage: message => { queueMicrotask(() => emit(b, 'message', message)); },
    addEventListener: (type, listener) => add(a, type, listener),
    removeEventListener: (type, listener) => { a.get(type)?.delete(listener); },
    terminate: vi.fn(),
  };
  const host: HostPort = {
    postMessage: message => { queueMicrotask(() => emit(a, 'message', message)); },
    addEventListener: (type, listener) => add(b, type, listener),
    removeEventListener: (type, listener) => { b.get(type)?.delete(listener); },
  };
  return { worker, host, fail: () => emit(a, 'error') };
}

describe('protocolo do Worker', () => {
  it('mantém o núcleo experimental desativado por padrão', () => {
    expect(EXPERIMENTAL_BACKGROUND_CORE).toBe(false);
    expect(() => createCoreWorker()).toThrow('desativado');
  });
  it('correlaciona respostas e eventos e serializa operações', async () => {
    const { worker, host } = pair(); const order: number[] = [];
    const stop = serveWorker(host, { work: async (args, _signal, progress) => { const n = args[0] as number; order.push(n); progress('catalog', n); await Promise.resolve(); return n * 2; } });
    const rpc = new WorkerRpc(worker); const events: number[] = []; rpc.subscribeProgress(e => events.push(e.percent));
    expect(await Promise.all([rpc.call('work', [1]), rpc.call('work', [2])])).toEqual([2, 4]);
    expect(order).toEqual([1, 2]); expect(events).toEqual([1, 2]); rpc.close(); stop();
  });
  it('cancela, ignora resposta atrasada e rejeita chamadas pendentes em erro', async () => {
    const { worker, host, fail } = pair(); let release!: () => void;
    const stop = serveWorker(host, { wait: () => new Promise<void>(resolve => { release = resolve; }) });
    const rpc = new WorkerRpc(worker); const ctl = new AbortController();
    const first = rpc.call('wait', [], { signal: ctl.signal }); await Promise.resolve(); await Promise.resolve();
    ctl.abort(); await expect(first).rejects.toMatchObject({ name: 'AbortError' });
    const second = rpc.call('wait'); fail(); await expect(second).rejects.toThrow('Worker indisponível');
    release(); stop();
  });
  it('aguarda o Worker observar cancelamento e concluir a limpeza', async () => {
    const { worker, host } = pair(); let cleaned = false;
    const stop = serveWorker(host, { work: async (_args, signal) => {
      await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve(), { once: true }));
      await Promise.resolve(); cleaned = true;
    } });
    const rpc = new WorkerRpc(worker); const ctl = new AbortController();
    const job = rpc.call('work', [], { signal: ctl.signal, waitForCancel: true });
    await Promise.resolve(); await Promise.resolve(); ctl.abort();
    await expect(job).rejects.toMatchObject({ name: 'AbortError' });
    expect(cleaned).toBe(true); rpc.close(); stop();
  });  it('confirma publicação já concluída se o cancelamento chega depois da troca', async () => {
    const { worker, host } = pair();
    const stop = serveWorker(host, { work: async (_args, signal) => {
      await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve(), { once: true }));
      return { commitComplete: true };
    } });
    const rpc = new WorkerRpc(worker); const ctl = new AbortController();
    const job = rpc.call('work', [], { signal: ctl.signal, waitForCancel: true });
    await Promise.resolve(); await Promise.resolve(); ctl.abort();
    await expect(job).resolves.toEqual({ commitComplete: true });
    rpc.close(); stop();
  });  it('usa fallback quando a inicialização falha', async () => {
    const { worker, host } = pair(); const stop = serveWorker(host, { initialize: () => { throw new Error('sem wasm'); } });
    const fallback = vi.fn(async () => 'local');
    expect(await openWorkerOrFallback(() => new WorkerRpc(worker), fallback)).toBe('local');
    expect(fallback).toHaveBeenCalledOnce(); expect(worker.terminate).toHaveBeenCalledOnce(); stop();
  });
  it('usa fallback quando o Worker não responde à inicialização', async () => {
    const { worker } = pair(); const fallback = vi.fn(async () => 'local');
    expect(await openWorkerOrFallback(() => new WorkerRpc(worker), fallback, 5)).toBe('local');
    expect(worker.terminate).toHaveBeenCalledOnce();
  });
  it('encaminha a confirmação de redução sem interromper a operação', async () => {
    const { worker, host } = pair();
    let resolve!: (value: unknown) => void;
    host.addEventListener('message', event => {
      const msg = (event as MessageEvent).data as { type: string; id: number; allowed: boolean };
      if (msg.type === 'shrink_response') resolve(msg);
    });
    const rpc = new WorkerRpc(worker);
    rpc.confirmShrink(async (oldCount, newCount) => oldCount === 100 && newCount === 40);
    const response = new Promise(done => { resolve = done; });
    host.postMessage({ type: 'shrink_request', id: 7, oldCount: 100, newCount: 40 });
    expect(await response).toEqual({ type: 'shrink_response', id: 7, allowed: true });
    rpc.close();
  });
});
