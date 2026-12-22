// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { gzipSync } from 'node:zlib';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import {
  autoPlan,
  AUTO_FULL_GAP_SECS,
  AUTO_INTERVAL_SECS,
  DEFAULT_META,
  estimateMb,
  finishImdbAttempt,
  ImdbManager,
  NetworkTimeoutError,
  planIsEmpty,
  pumpRanges,
  xhrRange,
  pumpStream,
  ratingText,
  signatureOf,
  userPlan,
  votesText,
  type ImdbMeta,
  type RangeFn,
} from '../src/core/imdb';
import { MemoryBlobStore, MemoryKV, Store } from '../src/core/storage';
import { sortParams, SORT_MODES } from '../src/ui/screens/catalog';
import { imdbProgressLines } from '../src/ui/screens/settings';
import { allKeys, rowOf } from '../src/ui/strings';
import type { EngineApi } from '../src/types';

const { Engine: PlanEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const planCore = new PlanEngine();
const NOW = 1_800_000_000;

describe('formatação', () => {
  it('nota com uma casa e votos em pt-BR/en/es', () => {
    expect(ratingText(7.8)).toBe('7.8');
    expect(ratingText(8)).toBe('8.0');
    expect(votesText(151_000)).toBe('151 mil votos');
    expect(votesText(1_200_000)).toBe('1,2 mi de votos');
    expect(votesText(1)).toBe('1 voto');
    expect(votesText(950)).toBe('950 votos');
    expect(votesText(2_000_000, 'en')).toBe('2M votes');
    expect(votesText(151_000, 'es')).toBe('151 mil votos');
  });

  it('todas as chaves imdb.* existem nos três idiomas', () => {
    const ks = allKeys().filter((k) => k.startsWith('imdb.'));
    expect(ks.length).toBeGreaterThan(20);
    for (const k of ks) {
      const r = rowOf(k)!;
      expect(r.every((s) => s.length > 0), k).toBe(true);
    }
  });

  it('ordem do catálogo: padrão, melhor nota, nota 7+', () => {
    expect(SORT_MODES.map(sortParams)).toEqual([
      ['', 0],
      ['rating', 0],
      ['rating', 70],
    ]);
  });
});

describe('plano de atualização', () => {
  const meta = (o: Partial<ImdbMeta>): ImdbMeta => ({ ...DEFAULT_META, ...o });

  it('pedido do usuário: fila pede a passagem completa; sem fila só as notas', () => {
    expect(userPlan(planCore, false, 3, 0)).toEqual({ redo: false, full: true, ratings: false });
    expect(userPlan(planCore, false, 0, 10)).toEqual({ redo: false, full: false, ratings: true });
    expect(userPlan(planCore, true, 0, 10)).toEqual({ redo: true, full: true, ratings: false });
    expect(estimateMb(planCore, userPlan(planCore, false, 3, 0))).toBe(770);
    expect(estimateMb(planCore, userPlan(planCore, false, 0, 10))).toBe(9);
    expect(estimateMb(planCore, userPlan(planCore, false, 0, 0))).toBe(0);
  });

  it('automático: primeira passagem e depois atualização diária ou fila após 30 dias', () => {
    expect(autoPlan(planCore, meta({}), 1, 0, NOW).full).toBe(true);
    expect(planIsEmpty(planCore, autoPlan(planCore, meta({}), 0, 0, NOW))).toBe(true);
    expect(planIsEmpty(planCore, autoPlan(planCore, meta({ auto: false }), 1, 0, NOW))).toBe(true);
    const m = meta({ updatedAt: NOW - 100, checkedAt: NOW - 100, fullAt: NOW - 100 });
    expect(planIsEmpty(planCore, autoPlan(planCore, m, 100, 10, NOW))).toBe(true);
    const week = meta({ updatedAt: 1, checkedAt: NOW - AUTO_INTERVAL_SECS - 5, fullAt: NOW - 100 });
    expect(autoPlan(planCore, week, 100, 10, NOW)).toEqual({ redo: false, full: false, ratings: true });
    const old = meta({ updatedAt: 1, checkedAt: NOW - 100, fullAt: NOW - AUTO_FULL_GAP_SECS - 5 });
    expect(autoPlan(planCore, old, 24, 10, NOW).full).toBe(false);
    expect(autoPlan(planCore, old, 25, 10, NOW).full).toBe(true);
    expect(planIsEmpty(planCore, autoPlan(planCore, meta({ updatedAt: 1, checkedAt: 1, auto: false }), 100, 10, NOW))).toBe(true);
  });
});

describe('entrega em fluxo e por faixas', () => {
  it('interrompe o XHR assim que o servidor responde 200, antes do corpo', async () => {
    let aborted = false;
    const headers: string[] = [];
    class FakeXhr {
      readyState = 0; status = 200; responseType = ''; timeout = 0;
      onreadystatechange: (() => void) | null = null; onload: (() => void) | null = null;
      onerror: (() => void) | null = null; onabort: (() => void) | null = null; ontimeout: (() => void) | null = null;
      open() {} setRequestHeader(name: string) { headers.push(name); }
      abort() { aborted = true; this.onabort?.(); }
      send() { this.readyState = 2; this.onreadystatechange?.(); }
    }
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    try {
      await expect(xhrRange('fixture', 0, 2)).rejects.toThrow('faixa');
      expect(aborted).toBe(true);
      expect(headers).toEqual(['Range']);
    } finally { vi.unstubAllGlobals(); }
  });

  it('retoma a faixa que falhou sem repetir os bytes já entregues', async () => {
    const offsets: number[] = [];
    const received: number[] = [];
    let failed = false;
    await pumpRanges('fixture', chunk => received.push(...chunk), {
      chunk: 2,
      range: async (_url, from) => {
        offsets.push(from);
        if (from === 2 && !failed) { failed = true; throw new Error('queda'); }
        return { bytes: new Uint8Array(from === 0 ? [1, 2] : [3, 4]), total: 4, status: 206, start: from };
      },
    });
    expect(offsets).toEqual([0, 2, 2]);
    expect(received).toEqual([1, 2, 3, 4]);
  });

  it('limita falhas transitórias a três tentativas', async () => {
    const range = vi.fn(async () => { throw new Error('queda'); });
    await expect(pumpRanges('fixture', () => {}, { range })).rejects.toThrow('queda');
    expect(range).toHaveBeenCalledTimes(3);
  });

  it('recusa uma faixa cuja versão mudou ou desapareceu', async () => {
    const range: RangeFn = async (_url, from) => ({
      bytes: new Uint8Array([1]), total: 2, status: 206, start: from,
      validator: from === 0 ? 'versão' : undefined,
    });
    await expect(pumpRanges('fixture', () => {}, { range, chunk: 1 })).rejects.toThrow('mudou');
  });

  it('pumpRanges junta as faixas na ordem e para no tamanho total', async () => {
    const data = new Uint8Array(25).map((_, i) => i);
    const calls: [number, number][] = [];
    const range: RangeFn = async (_u, from, to) => {
      calls.push([from, to]);
      return { bytes: data.slice(from, Math.min(to + 1, data.length)), total: data.length, status: 206, start: from };
    };
    const got: number[] = [];
    await pumpRanges('u', (c) => got.push(...c), { range, chunk: 10 });
    expect(got).toEqual(Array.from(data));
    expect(calls).toEqual([
      [0, 9],
      [10, 19],
      [20, 29],
    ]);
  });

  it('rejeita servidor que ignora Range (200)', async () => {
    const range: RangeFn = async () => ({ bytes: new Uint8Array([1, 2, 3]), total: 3, status: 200 });
    const got: number[] = [];
    await expect(pumpRanges('u', (c) => got.push(...c), { range, chunk: 2 })).rejects.toThrow('faixa');
    expect(got).toEqual([]);
  });

  it('cancelamento interrompe a leitura', async () => {
    const ctl = new AbortController();
    const range: RangeFn = async () => {
      ctl.abort();
      return { bytes: new Uint8Array(4), total: 100, status: 206 };
    };
    await expect(pumpRanges('u', () => undefined, { range, chunk: 4, signal: ctl.signal })).rejects.toThrow('cancelado');
  });

  it('pumpStream lê o ReadableStream até o fim', async () => {
    const parts = [new Uint8Array([1, 2]), new Uint8Array([3])];
    let i = 0;
    const res = {
      ok: true,
      status: 200,
      headers: { get: (n: string) => (n === 'content-length' ? '3' : null) },
      arrayBuffer: async () => new ArrayBuffer(0),
      body: { getReader: () => ({ read: async () => (i < parts.length ? { done: false, value: parts[i++] } : { done: true }) }) },
    };
    const got: number[] = [];
    const seen: number[] = [];
    await pumpStream(res, (c) => got.push(...c), { onBytes: (n) => seen.push(n) });
    expect(got).toEqual([1, 2, 3]);
    expect(seen).toEqual([2, 3]);
  });

  it('encerra leitura e faixa que param de responder e aceita cancelamento', async () => {
    vi.useFakeTimers();
    try {
      const abort = vi.fn();
      const res = { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => new ArrayBuffer(0),
        body: { getReader: () => ({ read: () => new Promise<{ done: boolean; value?: Uint8Array }>(() => {}) }) } };
      const stream = expect(pumpStream(res, () => {}, { abort })).rejects.toThrow('tempo esgotado');
      await vi.advanceTimersByTimeAsync(30_000); await stream;
      expect(abort).toHaveBeenCalledOnce();
      const ctl = new AbortController();
      const range = expect(pumpRanges('u', () => {}, { signal: ctl.signal, range: () => new Promise(() => {}) })).rejects.toThrow('cancelado');
      ctl.abort(); await range;
    } finally { vi.useRealTimers(); }
  });

  it('assinatura = etag|last-modified', () => {
    const h = (m: Record<string, string>) => ({ headers: { get: (n: string) => m[n] ?? null } });
    expect(signatureOf(h({ etag: '"a"', 'last-modified': 'ontem' }))).toBe('"a"|ontem');
    expect(signatureOf(h({}))).toBe('|');
  });
});

// ----------------------------------------------------------------------------- gerente com núcleo simulado

class FakeJob {
  pushed = 0;
  files: number[] = [];
  matchedCount = 0;
  neededCount = 5;
  withMatched = true;
  begin(f?: number): void {
    if (f !== undefined) this.files.push(f);
    if (f === 1) this.matchedCount = 2;
  }
  push(c: Uint8Array): void {
    this.pushed += c.length;
  }
  end(): void {}
  needed(): number {
    return this.neededCount;
  }
  matched(): number {
    return this.matchedCount;
  }
  finish(): string {
    return '{"records":[],"processed":[]}';
  }
}

function fakeCore(queue: number, known: number) {
  const log: string[] = [];
  const jobs: FakeJob[] = [];
  let q = queue;
  const raw = {
    ratings_plan_is_empty: planCore.ratings_plan_is_empty.bind(planCore),
    ratings_user_plan: planCore.ratings_user_plan.bind(planCore),
    ratings_auto_plan: planCore.ratings_auto_plan.bind(planCore),
    imdb_queue_count: () => q,
    imdb_rating_count: () => known,
    imdb_job: () => {
      const j = new FakeJob();
      jobs.push(j);
      return j;
    },
    imdb_ratings_job: () => {
      const j = new FakeJob();
      jobs.push(j);
      return {
        begin: () => j.begin(),
        push: (c: Uint8Array) => j.push(c),
        end: () => j.end(),
        known: () => 2,
        finish: () => j.finish(),
      };
    },
    imdb_merge: (j: string) => {
      log.push('merge');
      q = 0;
      return j.length;
    },
    imdb_apply_updates: () => {
      log.push('apply');
      return 0;
    },
    imdb_clear: () => log.push('clear'),
    imdb_set_state: () => 0,
    imdb_state_json: () => '{"records":[],"seen":[]}',
  } as unknown as EngineApi;
  return { core: { raw }, log, jobs };
}

function fakeNet(opts: { status?: number; headers?: Record<string, string> } = {}) {
  const calls: { url: string; headers?: Record<string, string> }[] = [];
  const net = {
    dev: false,
    resolve: (u: string) => u,
    devFileUrl: (p: string) => 'dev:' + p,
    open: async (url: string, o: { headers?: Record<string, string> } = {}) => {
      calls.push({ url, headers: o.headers });
      let i = 0;
      return {
        ok: (opts.status ?? 200) < 300,
        status: opts.status ?? 200,
        headers: { get: (n: string) => opts.headers?.[n] ?? null },
        arrayBuffer: async () => new ArrayBuffer(0),
        body: { getReader: () => ({ read: async () => (i++ === 0 ? { done: false, value: new Uint8Array(10) } : { done: true }) }) },
      };
    },
  };
  return { net: net as never, calls };
}

function manager(c: ReturnType<typeof fakeCore>, n: ReturnType<typeof fakeNet>, dir = '') {
  return new ImdbManager({
    core: c.core,
    net: n.net,
    store: new Store(new MemoryKV()),
    blobs: new MemoryBlobStore(),
    nowSec: () => NOW,
    localDir: () => dir,
  });
}

describe('ImdbManager', () => {
  it('mantém o plano agendado e o checkpoint ao parar', async () => {
    const blobs = new MemoryBlobStore();
    const store = new Store(new MemoryKV());
    const m = new ImdbManager({ core: fakeCore(1, 0).core, net: fakeNet().net, store, blobs, nowSec: () => NOW, localDir: () => '' });
    const plan = { redo: false, full: true, ratings: true };
    await blobs.put('imdb-job-checkpoint-v1', new Uint8Array([1]));
    m.schedule(plan);
    expect(m.hasResume()).toBe(true);
    m.schedule({ redo: true, full: true, ratings: true });
    expect(store.load('imdb-resume-plan', null)).toEqual(plan);
    m.cancel();
    expect(m.hasResume()).toBe(true);
    expect(await blobs.get('imdb-job-checkpoint-v1')).toEqual(new Uint8Array([1]));
    expect(m.autoCheck()).toBe(false);
  });
  it('sinaliza cota cheia e remove os blocos legados sem gravar nova meta', async () => {
    const c = fakeCore(1, 0), net = fakeNet(), store = new Store(new MemoryKV());
    const blobs = new MemoryBlobStore();
    await blobs.put('imdb-download-v1:0:0', new Uint8Array([1]));
    await blobs.put('imdb-job-checkpoint-v1', new Uint8Array([1]));
    await blobs.put('imdb-ratings-data', new Uint8Array([1]));
    const originalPut = blobs.put.bind(blobs);
    blobs.put = async (key, value, signal) => {
      if (key === 'imdb-state') throw new DOMException('cota cheia', 'QuotaExceededError');
      return originalPut(key, value, signal);
    };
    const m = new ImdbManager({ core: c.core, net: net.net, store, blobs, nowSec: () => NOW, localDir: () => '' });
    await m.run({ redo: false, full: true, ratings: false });
    expect(m.state.error).toContain('guardar as notas');
    expect(store.load('imdb', null)).toBeNull();
    expect(await blobs.listKeys('imdb-download-v1:')).toEqual([]);
    expect(await blobs.get('imdb-job-checkpoint-v1')).toBeNull();
    expect(await blobs.get('imdb-ratings-data')).toBeNull();
  });

  it('cota cheia no checkpoint parcial remove o arquivo e não trava a importação', async () => {
    const c = fakeCore(1, 0), net = fakeNet({ headers: { etag: '"v1"', 'content-length': '10' } });
    const makeJob = c.core.raw.imdb_job;
    c.core.raw.imdb_job = year => Object.assign(makeJob(year), { checkpoint: () => '{"parcial":true}' });
    const checkpoints = new MemoryBlobStore();
    checkpoints.put = async () => { throw new DOMException('cota cheia', 'QuotaExceededError'); };
    const remove = vi.spyOn(checkpoints, 'delete');
    const m = new ImdbManager({ core: c.core, net: net.net, store: new Store(new MemoryKV()), blobs: new MemoryBlobStore(),
      checkpointStore: checkpoints, nowSec: () => NOW, localDir: () => '', persistResults: false });
    await m.run({ redo: false, full: true, ratings: false });
    expect(m.state.error).toBeNull();
    expect(remove).toHaveBeenCalledWith('imdb-job-checkpoint-v1');
    expect(c.log).toContain('merge');
  });

  it('falha ao gravar a meta final não é tratada como sucesso', async () => {
    class FailingKV extends MemoryKV {
      override setItem(key: string, value: string): void {
        if (key === 'tarsio:imdb') throw new DOMException('cota cheia', 'QuotaExceededError');
        super.setItem(key, value);
      }
    }
    const c = fakeCore(1, 0), net = fakeNet();
    const m = new ImdbManager({ core: c.core, net: net.net, store: new Store(new FailingKV()),
      blobs: new MemoryBlobStore(), nowSec: () => NOW, localDir: () => '' });
    await m.run({ redo: false, full: true, ratings: false });
    expect(m.state.error).toContain('guardar as notas');
  });

  it('desligar automático conserva os dados temporários', async () => {
    const blobs = new MemoryBlobStore();
    await blobs.put('imdb-download-v1:0:0', new Uint8Array([1]));
    await blobs.put('imdb-job-checkpoint-v1', new Uint8Array([2]));
    await blobs.put('imdb-ratings-data', new Uint8Array([3]));
    const m = new ImdbManager({ core: fakeCore(1, 0).core, net: fakeNet().net, store: new Store(new MemoryKV()),
      blobs, nowSec: () => NOW, localDir: () => '' });
    m.setAuto(false);
    expect((await blobs.listKeys('imdb-')).length).toBe(3);
  });

  it('cancelamento explícito adia o automático por uma hora, inclusive após reabrir', () => {
    let now = NOW;
    const deps = { core: fakeCore(1, 0).core, net: fakeNet().net, store: new Store(new MemoryKV()),
      blobs: new MemoryBlobStore(), nowSec: () => now, localDir: () => '' };
    const m = new ImdbManager(deps);
    expect(m.autoCheck()).toBe(true);
    m.cancel();
    expect(m.autoCheck()).toBe(false);
    const reopened = new ImdbManager(deps);
    now += 3600 - 1;
    expect(reopened.autoCheck()).toBe(false);
    now++;
    expect(reopened.autoCheck()).toBe(true);
    reopened.cancel();
  });

  it('plano salvo respeita o recuo depois de uma falha', () => {
    let now = NOW;
    const c = fakeCore(1, 0), store = new Store(new MemoryKV());
    c.core.raw.refresh_retry_due = (_hours, last, failures, current) => failures === 0 || !last || current - last >= 900_000;
    store.save('imdb-resume-plan', { redo: false, full: true, ratings: false });
    store.save('imdb_attempt', { last: now * 1000, failures: 1 });
    const m = new ImdbManager({ core: c.core, net: fakeNet().net, store, blobs: new MemoryBlobStore(), nowSec: () => now, localDir: () => '' });
    expect(m.autoCheck()).toBe(false);
    expect(m.autoOutcome).toBe('blocked'); // espera por falha não é "fila vazia"
    now += 899; expect(m.autoCheck()).toBe(false);
    now++; expect(m.autoCheck()).toBe(true);
    expect(m.autoOutcome).toBe('started');
    m.cancel();
  });

  it('pausa restaura a tentativa anterior e só sucesso limpa as falhas', () => {
    const previous = { last: 100, failures: 2 }, current = { last: 200, failures: 3 };
    expect(finishImdbAttempt(previous, current, true, false, 300)).toEqual(previous);
    expect(finishImdbAttempt(previous, current, false, false, 300)).toEqual(current);
    expect(finishImdbAttempt(previous, current, false, true, 300)).toEqual({ last: 300, failures: 0 });
  });

  it('inicia a primeira passagem automaticamente para uma fila não vazia', async () => {
    const c = fakeCore(1, 0);
    const n = fakeNet();
    const m = manager(c, n);
    expect(m.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(m.state.running).toBe(false));
    expect(c.log).toContain('merge');
    expect(m.meta.updatedAt).toBe(NOW);
  });

  it('adia o início automático fora da janela permitida', () => {
    const c = fakeCore(1, 0);
    const n = fakeNet();
    const m = new ImdbManager({ core: c.core, net: n.net, store: new Store(new MemoryKV()),
      blobs: new MemoryBlobStore(), nowSec: () => NOW, localDir: () => '', autoAllowed: () => false });
    expect(m.autoCheck()).toBe(false);
    expect(n.calls).toHaveLength(0);
  });

  it('não inicia automaticamente quando está desligado', () => {
    const m = manager(fakeCore(1, 0), fakeNet());
    m.setAuto(false);
    expect(m.autoCheck()).toBe(false);
  });

  it('passagem completa: três arquivos na ordem, merge e metas', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet({ headers: { etag: '"x"' } });
    const m = manager(c, n);
    await m.run(m.userPlan(false));
    expect(m.state.error).toBeNull();
    expect(n.calls.map((x) => x.url.split('/').pop())).toEqual(['title.akas.tsv.gz', 'title.basics.tsv.gz', 'title.ratings.tsv.gz']);
    expect(c.jobs[0].files).toEqual([0, 1, 2]);
    expect(c.log).toContain('merge');
    expect(m.meta.fullAt).toBe(NOW);
    expect(m.meta.signature).toBe('"x"|');
    expect(m.state.running).toBe(false);
    expect(m.state.needed).toBe(5);
    expect(m.state.matched).toBe(2);
  });

  const segmentedManager = (c: ReturnType<typeof fakeCore>, n: ReturnType<typeof fakeNet>, range: RangeFn, store = new Store(new MemoryKV())) => new ImdbManager({
    core: c.core, net: n.net, store, blobs: new MemoryBlobStore(), nowSec: () => NOW, localDir: () => '', range,
  });
  const cdn = (sizes: Record<string, number>, calls: { url: string; from: number }[] = []): RangeFn => async (url, from, to) => {
    const size = sizes[url.split('/').pop()!];
    calls.push({ url, from });
    return {
      bytes: new Uint8Array(Math.max(0, Math.min(to + 1, size) - from)), total: size, status: 206, start: from,
      validator: '"v1"', etag: '"v1"', lastModified: 'ontem',
    };
  };

  it('passagem completa por faixas simultâneas: sem abrir o arquivo inteiro e com a assinatura do primeiro cabeçalho', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet();
    const calls: { url: string; from: number }[] = [];
    const m = segmentedManager(c, n, cdn({ 'title.akas.tsv.gz': 25, 'title.basics.tsv.gz': 12, 'title.ratings.tsv.gz': 7 }, calls));
    await m.run(m.userPlan(false));
    expect(m.state.error).toBeNull();
    expect(n.calls).toEqual([]);
    expect(c.jobs[0].pushed).toBe(25 + 12 + 7);
    expect(m.meta.signature).toBe('"v1"|ontem');
    expect(calls.every(x => x.from % (8 * 1024 * 1024) === 0)).toBe(true);
  });

  it('servidor sem Range: volta ao fluxo único uma vez e não sonda de novo nos outros arquivos', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet({ headers: { etag: '"x"' } });
    const range = vi.fn<RangeFn>(async () => ({ bytes: new Uint8Array(3), total: 3, status: 200 }));
    const m = segmentedManager(c, n, range);
    await m.run(m.userPlan(false));
    expect(m.state.error).toBeNull();
    expect(range).toHaveBeenCalledTimes(1);
    expect(n.calls.length).toBe(3);
    expect(m.meta.signature).toBe('"x"|');
  });

  it('configuração 1 desliga as faixas simultâneas', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet({ headers: { etag: '"x"' } });
    const range = vi.fn<RangeFn>(async () => { throw new Error('não deveria sondar'); });
    const store = new Store(new MemoryKV()); store.save('imdb-segments', 1);
    const m = segmentedManager(c, n, range, store);
    await m.run(m.userPlan(false));
    expect(m.state.error).toBeNull();
    expect(range).not.toHaveBeenCalled();
    expect(n.calls.length).toBe(3);
  });

  it('estouro de prazo numa faixa além da primeira: esta execução falha e a nova tentativa usa o fluxo único', async () => {
    const MB8 = 8 * 1024 * 1024;
    const c = fakeCore(5, 0);
    const n = fakeNet({ headers: { etag: '"x"' } });
    const range = vi.fn<RangeFn>(async (url, from) => {
      if (from > 0) throw new NetworkTimeoutError();
      return { bytes: new Uint8Array(MB8), total: 2 * MB8, status: 206, start: from, validator: '"v1"', etag: '"v1"' };
    });
    const m = segmentedManager(c, n, range);
    await m.run(m.userPlan(false));
    expect(m.state.error).toMatch(/tempo esgotado/);
    expect(n.calls).toEqual([]);
    const callsBefore = range.mock.calls.length;
    await m.run(m.userPlan(false));
    expect(m.state.error).toBeNull();
    expect(range.mock.calls.length).toBe(callsBefore); // não sondou de novo: fluxo único
    expect(n.calls.length).toBe(3);
  });

  it('3 faixas só fora do Modo leve; sem a informação vale o padrão de 2', async () => {
    const MB8 = 8 * 1024 * 1024;
    const maxFor = async (light: (() => boolean) | undefined) => {
      let active = 0; let max = 0;
      const range: RangeFn = async (url, from, to) => {
        active++; max = Math.max(max, active);
        await new Promise(r => setTimeout(r, 5));
        active--;
        const total = url.endsWith('akas.tsv.gz') ? 6 * MB8 : 10;
        return { bytes: new Uint8Array(Math.max(0, Math.min(to + 1, total) - from)), total, status: 206, start: from, validator: '"v"', etag: '"v"' };
      };
      const store = new Store(new MemoryKV()); store.save('imdb-segments', 3);
      const m = new ImdbManager({ core: fakeCore(5, 0).core, net: fakeNet().net, store, blobs: new MemoryBlobStore(), nowSec: () => NOW, localDir: () => '', range, ...(light ? { light } : {}) });
      await m.run(m.userPlan(false));
      expect(m.state.error).toBeNull();
      return max;
    };
    expect(await maxFor(undefined)).toBe(2);
    expect(await maxFor(() => true)).toBe(2);
    expect(await maxFor(() => false)).toBe(3);
  });

  it('não grava assinatura de notas quando o corpo falha', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet({ headers: { etag: 'nova' } });
    const net = n.net as unknown as { open: (url: string, options?: unknown) => Promise<unknown> };
    const original = net.open;
    net.open = async (url, options) => url.includes('title.ratings') ? {
      ok: true, status: 200, headers: { get: (name: string) => name === 'etag' ? 'nova' : null },
      body: { getReader: () => ({ read: async () => { throw new Error('queda'); } }) },
    } : original(url, options);
    const m = manager(c, n); m.meta.signature = 'anterior';
    await m.run(m.userPlan(false));
    expect(m.state.error).not.toBeNull();
    expect(m.meta.signature).toBe('anterior');
    expect(c.log).not.toContain('merge');
  });

  it('refazer não apaga notas anteriores se o download falhar', async () => {
    const c = fakeCore(5, 1); let state = 'anterior'; let duringJob = '';
    const job = c.core.raw.imdb_job;
    c.core.raw.imdb_state_json = () => state;
    c.core.raw.imdb_clear = () => { state = 'vazio'; };
    c.core.raw.imdb_set_state = json => { state = json; return 1; };
    c.core.raw.imdb_job = year => { duringJob = state; return job(year); };
    const m = manager(c, fakeNet({ status: 503 })); m.meta.fullAt = 123;
    await m.run({ redo: true, full: true, ratings: false });
    expect(duringJob).toBe('anterior'); expect(state).toBe('anterior');
    expect(m.meta.fullAt).toBe(123); expect(m.state.error).toBeTruthy();
    expect(c.log).not.toContain('merge');
  });

  it('fallback quando o job não expõe matched() e oculta linha na UI', async () => {
    const c = fakeCore(4, 0);
    const origJob = c.core.raw.imdb_job;
    c.core.raw.imdb_job = (y: number) => {
      const j = origJob(y);
      return {
        begin: (f: number) => j.begin(f),
        push: (ch: Uint8Array) => j.push(ch),
        end: () => j.end(),
        needed: () => j.needed(),
        finish: (n: number) => j.finish(n),
      };
    };
    const m = manager(c, fakeNet());
    await m.run(m.userPlan(false));
    expect(m.state.needed).toBe(5);
    expect(m.state.matched).toBeNull();

    // UI: com matched null ou fila vazia, não mostra a linha "Encontrados" / "0 de 0"
    expect(imdbProgressLines({ running: true, mode: 'full', fraction: 0.4, matched: null, needed: 5, error: null, upToDate: false })).toEqual([
      'Baixando e casando…',
      'Download: 40 %',
    ]);
    expect(imdbProgressLines({ running: true, mode: 'full', fraction: 0.4, matched: 0, needed: 0, error: null, upToDate: false })).toEqual([
      'Baixando e casando…',
      'Download: 40 %',
    ]);
    expect(imdbProgressLines({ running: true, mode: 'full', fraction: 0.5, matched: 3, needed: 5, error: null, upToDate: false })).toEqual([
      'Baixando e casando…',
      'Download: 50 %',
      'Encontrados: 3 de 5 (60 %)',
    ]);
  });

  it('só notas: manda If-None-Match e trata 304 sem baixar o corpo', async () => {
    const c = fakeCore(0, 7);
    const n = fakeNet({ status: 304 });
    const range = vi.fn(async () => { throw new Error('faixa não deveria ser solicitada'); });
    const m = new ImdbManager({ core: c.core, net: n.net, store: new Store(new MemoryKV()),
      blobs: new MemoryBlobStore(), nowSec: () => NOW, localDir: () => '', range });
    m.meta.signature = '"abc"|ontem';
    m.meta.updatedAt = 1;
    await m.run(m.userPlan(false));
    expect(n.calls).toHaveLength(1);
    expect(n.calls[0].headers).toEqual({ 'If-None-Match': '"abc"' });
    expect(m.state.upToDate).toBe(true);
    expect(c.jobs).toHaveLength(0);
    expect(m.meta.checkedAt).toBe(NOW);
    expect(m.meta.updatedAt).toBe(1);
    expect(range).not.toHaveBeenCalled();
  });

  it('só notas com mudança: aplica a atualização diferencial e guarda a nova assinatura', async () => {
    const c = fakeCore(0, 7);
    const n = fakeNet({ headers: { etag: '"novo"' } });
    const m = manager(c, n);
    await m.run(m.userPlan(false));
    expect(c.log).toEqual(['apply']);
    expect(c.jobs[0].pushed).toBe(10);
    expect(m.meta.signature).toBe('"novo"|');
  });

  it('refazer: limpa o cache e baixa tudo', async () => {
    const c = fakeCore(7, 7);
    const m = manager(c, fakeNet());
    // A fila completa é preparada antes de substituir o estado publicado.
    await m.run({ redo: true, full: true, ratings: false });
    expect(c.log[0]).toBe('clear');
  });

  it('erro de rede vira mensagem e não deixa o gerente travado', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet({ status: 503 });
    const m = manager(c, n);
    await m.run(m.userPlan(false));
    expect(m.state.error).toContain('503');
    expect(m.state.running).toBe(false);
  });

  it('em DEV com pasta local lê os arquivos de lá (sem rede externa)', async () => {
    const c = fakeCore(5, 0);
    const n = fakeNet();
    (n.net as unknown as { dev: boolean }).dev = true;
    const m = manager(c, n, 'C:/bases/');
    await m.run(m.userPlan(false));
    expect(n.calls[0].url).toBe('dev:C:/bases/title.akas.tsv.gz');
  });

  it('não percorre a fila antes do prazo da passagem completa', () => {
    const c = fakeCore(100, 0);
    const m = manager(c, fakeNet());
    m.meta.updatedAt = NOW - 1;
    m.meta.fullAt = NOW - 1;
    const countQueue = vi.spyOn(c.core.raw, 'imdb_queue_count');
    expect(m.autoCheck()).toBe(false);
    expect(countQueue).not.toHaveBeenCalled();
  });

  it('conta a fila automática em etapas quando o núcleo oferece essa API', async () => {
    const c = fakeCore(0, 0);
    const m = manager(c, fakeNet());
    m.meta.updatedAt = 1;
    m.meta.fullAt = 1;
    let steps = 0;
    Object.assign(c.core.raw, {
      imdb_queue_begin: vi.fn(),
      imdb_queue_step: vi.fn(() => ++steps < 3),
      imdb_queue_result: vi.fn(() => 0),
    });
    const legacy = vi.spyOn(c.core.raw, 'imdb_queue_count');
    expect(m.autoCheck()).toBe(true);
    await vi.waitFor(() => expect(steps).toBe(3));
    expect(legacy).not.toHaveBeenCalled();
  });

  it('automático respeita o plano e só roda uma vez por vez', async () => {
    const c = fakeCore(0, 7);
    const m = manager(c, fakeNet({ status: 304 }));
    const countQueue = vi.spyOn(c.core.raw, 'imdb_queue_count');
    expect(m.autoCheck()).toBe(false);
    expect(countQueue).toHaveBeenCalled();
    countQueue.mockClear();
    m.meta.auto = false;
    m.meta.updatedAt = 1;
    expect(m.autoCheck()).toBe(false);
    expect(countQueue).not.toHaveBeenCalled();
    m.meta.auto = true;
    m.meta.updatedAt = 1;
    m.meta.checkedAt = NOW - AUTO_INTERVAL_SECS - 1;
    expect(m.autoCheck()).toBe(true);
    expect(m.autoCheck()).toBe(false);
  });
});

// ------------------------------------------------------------------------ wasm real (Node)

const wasmDir = path.resolve(__dirname, 'wasm-node');
const has = fs.existsSync(path.join(wasmDir, 'iptv_wasm.js'));

describe.runIf(has)('wasm real: passagem completa, fila, diferencial e ordem por nota', () => {
  const req = createRequire(import.meta.url);
  const text = (s: string) => gzipSync(Buffer.from(s, 'utf8'));
  const AKAS = 'titleId\tordering\ttitle\tregion\tlanguage\ttypes\tattributes\tisOriginalTitle\n';
  const BASICS =
    'tconst\ttitleType\tprimaryTitle\toriginalTitle\tisAdult\tstartYear\tendYear\truntimeMinutes\tgenres\n' +
    'tt0000001\tmovie\tFilme Bom\tFilme Bom\t0\t2020\t\\N\t100\tDrama\n' +
    'tt0000002\ttvSeries\tMinha Serie\tMinha Serie\t0\t2015\t\\N\t40\tDrama\n';
  const RATINGS = (r1: string) => `tconst\taverageRating\tnumVotes\ntt0000001\t${r1}\t151000\ntt0000002\t8.4\t90000\n`;
  const M3U =
    '#EXTM3U\n#EXTINF:-1 group-title="FILMES | DRAMA",Filme Bom (2020)\nhttp://h/movie/u/p/1.mp4\n' +
    '#EXTINF:-1 group-title="FILMES | DRAMA",Outro\nhttp://h/movie/u/p/2.mp4\n' +
    '#EXTINF:-1 group-title="SÉRIES | DRAMA",Minha Série S01E01\nhttp://h/series/u/p/3.mkv\n';

  it('retoma arquivos processados no worker sem guardar os gzip grandes', async () => {
    const wasm = req(path.join(wasmDir, 'iptv_wasm.js')) as { Engine: new () => EngineApi };
    const raw = new wasm.Engine();
    raw.load_m3u('s1', new TextEncoder().encode(M3U), undefined);
    const files = [text(AKAS), text(BASICS), text(RATINGS('7.8'))];
    const names = ['title.akas.tsv.gz', 'title.basics.tsv.gz', 'title.ratings.tsv.gz'];
    const opened: string[] = [];
    let fail = true;
    const net = { dev: false, resolve: (u: string) => u, open: async (url: string) => {
      const index = names.findIndex(name => url.endsWith(name)); opened.push(names[index]);
      if (index === 2 && fail) throw new Error('queda');
      let pos = 0; const body = new Uint8Array(files[index]);
      return { ok: true, status: 200, headers: { get: (name: string) => name === 'etag' ? '"v1"' : name === 'content-length' ? String(body.length) : null },
        arrayBuffer: async () => body.buffer, body: { getReader: () => ({ read: async () => pos++ === 0 ? { done: false, value: body } : { done: true } }) } };
    } };
    const range: RangeFn = async (url, from, to) => {
      const index = names.findIndex(name => url.endsWith(name));
      return { status: 206, start: from, total: files[index].length, validator: '"v1"', bytes: new Uint8Array(files[index].subarray(from, to + 1)) };
    };
    const checkpointStore = new MemoryBlobStore();
    const store = new Store(new MemoryKV()); store.save('imdb-segments', 1); // este teste injeta a falha pelo fluxo único
    const deps = { core: { raw }, net: net as never, store, blobs: new MemoryBlobStore(),
      checkpointStore, nowSec: () => NOW, localDir: () => '', range, persistResults: false };
    const first = new ImdbManager(deps);
    await first.run({ redo: false, full: true, ratings: false });
    expect(first.state.error).toContain('queda');
    expect(await checkpointStore.get('imdb-job-checkpoint-v1')).not.toBeNull();
    expect(await checkpointStore.listKeys('imdb-download-v1:')).toEqual([]);
    fail = false; opened.length = 0;
    const resumed = new ImdbManager(deps);
    await resumed.run({ redo: false, full: true, ratings: false });
    expect(resumed.state.error).toBeNull();
    expect(opened).toEqual(['title.ratings.tsv.gz']);
    expect(raw.imdb_rating_count()).toBe(2);
  });

  it('ponta a ponta com fatias minúsculas', () => {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const wasm = req(path.join(wasmDir, 'iptv_wasm.js')) as { Engine: new () => EngineApi };
    const e = new wasm.Engine();
    e.load_m3u('s1', new TextEncoder().encode(M3U), undefined);
    expect(e.imdb_queue_count()).toBe(3);

    const job = e.imdb_job(2026);
    expect(job.needed()).toBe(3);
    expect(job.matched?.()).toBe(0);
    [AKAS, BASICS, RATINGS('7.8')].forEach((t, i) => {
      job.begin(i);
      const z = text(t);
      for (let o = 0; o < z.length; o += 11) job.push(new Uint8Array(z.subarray(o, o + 11)));
      job.end();
      if (i === 0) expect(job.matched?.()).toBe(0);
      if (i === 1) expect(job.matched?.()).toBe(2);
    });
    expect(e.imdb_merge(job.finish(NOW))).toBe(2);
    expect(e.imdb_queue_count()).toBe(0);
    const p = JSON.parse(e.items_page('vod', '', 0, 10)) as { items: { name: string; imdb?: { r: number; v: number } }[] };
    expect(p.items.find((i) => i.name === 'Filme Bom (2020)')?.imdb).toMatchObject({ r: 7.8, v: 151000 });
    expect(p.items.find((i) => i.name === 'Outro')?.imdb).toBeUndefined();

    // diferencial: só o arquivo de notas
    const rj = e.imdb_ratings_job();
    expect(rj.known()).toBe(2);
    rj.begin();
    const z = text(RATINGS('8.1'));
    for (let o = 0; o < z.length; o += 7) rj.push(new Uint8Array(z.subarray(o, o + 7)));
    rj.end();
    expect(e.imdb_apply_updates(rj.finish())).toBe(1);
    const s = JSON.parse(e.items_page_sorted('vod', '', 0, 10, 'rating', 0)) as { items: { name: string }[] };
    expect(s.items[0].name).toBe('Filme Bom (2020)');

    // estado persistido volta em outro núcleo
    const saved = e.imdb_state_json();
    const e2 = new wasm.Engine();
    e2.load_m3u('s1', new TextEncoder().encode(M3U), undefined);
    expect(e2.imdb_set_state(saved)).toBe(2);
    expect(e2.imdb_queue_count()).toBe(0);

    // Na abertura, as notas podem chegar antes do catálogo analisado.
    const restored = new wasm.Engine();
    expect(restored.imdb_set_state(saved)).toBe(2);
    restored.parsed_cache_begin!('s1');
    for (const kind of ['live', 'vod', 'series', 'episodes', 'metadata']) {
      let offset = 0;
      for (;;) {
        const page = e.parsed_cache_page!('s1', kind, offset, 64);
        restored.parsed_cache_push!(kind, page);
        if (kind === 'vod') {
          const early = JSON.parse(restored.items_page('vod', '', 0, 10)) as { items: { name: string; imdb?: { r: number } }[] };
          expect(early.items.find(item => item.name === 'Filme Bom (2020)')?.imdb?.r).toBe(8.1);
        }
        if (kind === 'metadata') break;
        const info = JSON.parse(page) as { next: number; done: boolean };
        if (info.done) break;
        offset = info.next;
      }
    }
    restored.parsed_cache_commit!();
    const cards = JSON.parse(restored.items_page('vod', '', 0, 10)) as { items: { name: string; imdb?: { r: number; v: number } }[] };
    expect(cards.items.find(item => item.name === 'Filme Bom (2020)')?.imdb).toMatchObject({ r: 8.1, v: 151000 });
    const series = JSON.parse(restored.items_page('series', '', 0, 10)) as { items: { imdb?: { r: number } }[] };
    expect(series.items[0].imdb?.r).toBe(8.4);
  });
});
