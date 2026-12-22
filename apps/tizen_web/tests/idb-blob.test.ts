// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IdbBlobStore } from '../src/core/storage';

describe('armazenamento IndexedDB de blobs', () => {
  beforeEach(() => {
    class FakeFileReader {
      result: ArrayBuffer | null = null;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      readAsArrayBuffer(blob: Blob) {
        void blob.arrayBuffer().then(result => { this.result = result; this.onload?.(); }, () => this.onerror?.());
      }
    }
    vi.stubGlobal('FileReader', FakeFileReader);
  });
  afterEach(() => vi.unstubAllGlobals());
  it('aborta a transação de gravação quando recebe cancelamento', async () => {
    const store = new IdbBlobStore();
    const tx = { oncomplete: null as (() => void) | null, onerror: null as (() => void) | null,
      onabort: null as (() => void) | null, error: null,
      objectStore: () => ({ put: () => ({}) }), abort: vi.fn(() => queueMicrotask(() => tx.onabort?.())) };
    Object.assign(store, { db: async () => ({ transaction: () => tx }) });
    const ctl = new AbortController();
    const pending = store.put('teste', new Uint8Array([1]), ctl.signal);
    await Promise.resolve(); await Promise.resolve(); ctl.abort();
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    expect(tx.abort).toHaveBeenCalledOnce();
  });  it('usa ArrayBuffer após recusa de Blob e não repete a tentativa', async () => {
    const store = new IdbBlobStore(); const written: unknown[] = [];
    Object.assign(store, { run: async (_mode: string, operation: (s: unknown) => unknown) => operation({
      put: (value: unknown) => {
        written.push(value);
        if (value instanceof Blob) throw new Error('Blob indisponível');
        return {};
      },
    }) });
    await store.put('um', new Uint8Array([1, 2]));
    await store.put('dois', new Uint8Array([3]));
    expect(written).toHaveLength(3);
    expect(written[0]).toBeInstanceOf(Blob);
    expect(written[1]).toBeInstanceOf(ArrayBuffer);
    expect(written[2]).toBeInstanceOf(ArrayBuffer);
  });
  it('grava como Blob e lê em fatias, preservando ArrayBuffer antigo', async () => {
    const store = new IdbBlobStore(); const values = new Map<string, unknown>();
    Object.assign(store, { run: async (_mode: string, operation: (s: unknown) => { result?: unknown }) => {
      const request = operation({ put: (value: unknown, key: string) => { values.set(key, value); return {}; }, get: (key: string) => ({ result: values.get(key) }) });
      return request.result;
    } });
    const original = new Uint8Array(200_001);
    for (let i = 0; i < original.length; i++) original[i] = i % 251;
    await store.put('novo', original);
    expect(values.get('novo')).toBeInstanceOf(Blob);
    expect(await store.get('novo')).toEqual(original);
    values.set('antigo', original.slice().buffer);
    expect(await store.get('antigo')).toEqual(original);
    expect(await store.get('ausente')).toBeNull();
  });

  it('usa leitor em segundo plano e cai para IndexedDB direto se o leitor falhar', async () => {
    class FakeWorker {
      onmessage: ((e: { data: unknown }) => void) | null = null;
      onerror: (() => void) | null = null;
      postMessage(message: { id: number; key: string }) {
        queueMicrotask(() => {
          if (message.key === 'falha') this.onerror?.();
          else this.onmessage?.({ data: { id: message.id, value: new Blob([new Uint8Array([1, 2, 3])]) } });
        });
      }
      terminate() {}
    }
    vi.stubGlobal('Worker', FakeWorker);
    const store = new IdbBlobStore();
    let fallback = 0;
    Object.assign(store, {
      db: async () => ({}),
      run: async () => { fallback++; return new Uint8Array([4, 5]).buffer; },
    });
    expect(await store.get('ok')).toEqual(new Uint8Array([1, 2, 3]));
    expect(fallback).toBe(0);
    expect(await store.get('falha')).toEqual(new Uint8Array([4, 5]));
    expect(await store.get('novamente')).toEqual(new Uint8Array([4, 5]));
    expect(fallback).toBe(2);
  });
});
