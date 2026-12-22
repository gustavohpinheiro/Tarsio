// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ImageScheduler, type ImgLike } from '../src/ui/img';

class FakeImg implements ImgLike {
  src = '';
  onload: ((ev?: unknown) => void) | null = null;
  onerror: ((ev?: unknown) => void) | null = null;
  removeAttribute(name: string): void { if (name === 'src') this.src = ''; }
  done(ok = true): void { const f = ok ? this.onload : this.onerror; f?.(); }
}

function setup(max = 4, cache = 120) {
  const made: FakeImg[] = [];
  const s = new ImageScheduler(max, cache, () => { const i = new FakeImg(); made.push(i); return i; });
  return { s, made, loading: () => made.filter(i => i.src !== '') };
}

describe('pré-carga de capas em baixa prioridade', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('carrega uma por vez, só ocioso, e a capa pedida depois sai do cache', async () => {
    const { s, loading } = setup();
    s.prefetch(['a', 'b', 'c']);
    await vi.advanceTimersByTimeAsync(0);
    expect(loading().map(i => i.src)).toEqual(['a']);
    loading()[0].done();
    await vi.advanceTimersByTimeAsync(200);
    expect(loading().map(i => i.src)).toEqual(['a', 'b']);
    expect(s.busy()).toBe(1);
    const shown = new FakeImg();
    s.request(shown, 'a');
    expect(shown.src).toBe('a'); // já carregada: não ocupa vaga
    expect(s.active()).toBe(0);
  });

  it('não começa enquanto algo toca (não ocioso) e retoma quando fica ocioso', async () => {
    const { s, loading } = setup();
    let idle = false;
    s.setIdleCheck(() => idle);
    s.prefetch(['a']);
    await vi.advanceTimersByTimeAsync(2000);
    expect(loading().length).toBe(0);
    idle = true;
    await vi.advanceTimersByTimeAsync(600);
    expect(loading().map(i => i.src)).toEqual(['a']);
  });

  it('capa visível tem prioridade: a pré-carga cede a vaga e volta ao início da fila', async () => {
    const { s, made } = setup(2);
    s.prefetch(['p1', 'p2']);
    await vi.advanceTimersByTimeAsync(0);
    const first = made[0];
    expect(first.src).toBe('p1');
    const v1 = new FakeImg(); const v2 = new FakeImg();
    s.request(v1, 'v1'); s.request(v2, 'v2');
    expect(v1.src).toBe('v1');
    expect(v2.src).toBe('v2');
    expect(first.src).toBe(''); // cancelada
    expect(s.busy()).toBeLessThanOrEqual(2);
    expect(s.lowPending()).toBe(2); // p1 voltou à fila
  });

  it('nunca passa do limite de imagens simultâneas e deixa uma vaga para as visíveis', async () => {
    const { s, made } = setup(2);
    const shown = new FakeImg();
    s.request(shown, 'v1');
    s.prefetch(['p1', 'p2', 'p3']);
    await vi.advanceTimersByTimeAsync(1000);
    // fila visível vazia, mas há 1 visível em andamento: a pré-carga ocupa a última vaga, nunca mais que isso
    expect(s.busy()).toBeLessThanOrEqual(2);
    expect(s.peak).toBeLessThanOrEqual(2);
    expect(made.filter(i => i.src !== '').length).toBeLessThanOrEqual(1);
  });

  it('modo com 1 imagem por vez não faz pré-carga', async () => {
    const { s, made } = setup(1);
    s.prefetch(['a']);
    await vi.advanceTimersByTimeAsync(2000);
    expect(made.length).toBe(0);
  });

  it('cota de um quarto do cache: não enfileira além dela e recicla capas nunca exibidas (a mais antiga sai primeiro)', async () => {
    const { s, made } = setup(4, 16); // cota = 4
    const flush = async () => { for (let i = 0; i < 12; i++) { await vi.advanceTimersByTimeAsync(300); made.filter(m => m.src).forEach(m => m.done()); } };
    s.prefetch(['a', 'b', 'c', 'd', 'e', 'f']);
    expect(s.lowPending()).toBe(4);
    await flush();
    expect(s.lowStarted).toBe(4);
    s.prefetch(['e', 'f']); // cota cheia de capas nunca vistas: entram e reciclam as mais antigas
    await flush();
    expect(s.lowStarted).toBe(6);
    const shown = new FakeImg();
    s.request(shown, 'f');
    expect(s.active()).toBe(0); // recente: ainda no cache
    const old = new FakeImg();
    s.request(old, 'a');
    expect(s.active()).toBe(1); // reciclada: precisa baixar de novo
  });

  it('suspendPrefetch (reprodução começou): cancela a imagem em andamento e a devolve à fila sem retomar enquanto não ocioso', async () => {
    const { s, made } = setup();
    let idle = true;
    s.setIdleCheck(() => idle);
    s.prefetch(['a', 'b']);
    await vi.advanceTimersByTimeAsync(0);
    expect(made[0].src).toBe('a');
    idle = false;
    s.suspendPrefetch();
    expect(made[0].src).toBe('');
    expect(s.busy()).toBe(0);
    expect(s.lowPending()).toBe(2);
    await vi.advanceTimersByTimeAsync(3_000);
    expect(made.length).toBe(1);
    idle = true;
    await vi.advanceTimersByTimeAsync(600);
    expect(made[1].src).toBe('a');
  });
  it('URL que falhou não é pedida de novo e não trava a fila', async () => {
    const { s, loading } = setup();
    s.prefetch(['ruim', 'boa']);
    await vi.advanceTimersByTimeAsync(0);
    loading()[0].done(false);
    await vi.advanceTimersByTimeAsync(300);
    expect(loading().map(i => i.src)).toContain('boa');
    s.prefetch(['ruim']);
    expect(s.lowPending()).toBe(0);
  });

  it('clearPrefetch cancela a fila e a imagem em andamento', async () => {
    const { s, made } = setup();
    s.prefetch(['a', 'b']);
    await vi.advanceTimersByTimeAsync(0);
    s.clearPrefetch();
    expect(made[0].src).toBe('');
    expect(s.lowPending()).toBe(0);
    expect(s.busy()).toBe(0);
  });

  it('não repete URL já carregada nem já na fila', async () => {
    const { s, loading } = setup();
    s.prefetch(['a', 'a', 'b']);
    expect(s.lowPending()).toBe(2);
    await vi.advanceTimersByTimeAsync(0);
    loading()[0].done();
    await vi.advanceTimersByTimeAsync(10);
    s.prefetch(['a']);
    expect(s.lowPending()).toBe(1);
  });
});

describe('capa do host do provedor', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('só carrega com a pré-busca do provedor quieta; capas de outros hosts passam', async () => {
    const { s, loading } = setup();
    let providerBusy = true;
    s.setLowGate(url => !url.startsWith('http://prov/') || !providerBusy);
    s.prefetch(['http://prov/a.jpg', 'http://cdn/b.jpg']);
    await vi.advanceTimersByTimeAsync(0);
    expect(loading().map(i => i.src)).toEqual(['http://cdn/b.jpg']);
    loading()[0].done();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(loading().map(i => i.src)).toEqual(['http://cdn/b.jpg']);
    providerBusy = false;
    await vi.advanceTimersByTimeAsync(2_000);
    expect(s.providerLowActive(u => u.startsWith('http://prov/'))).toBe(true);
  });
});
