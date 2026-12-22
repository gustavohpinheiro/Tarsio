// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Ponte web das recomendações: curtidas com data e migração do
 * formato antigo, elenco/direção dos detalhes, categoria pelo nome exibido, soma de episódios por
 * série e modo anônimo, contra o núcleo wasm real (`wasm-node`).
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Raw {
  load_xtream(source: string, base: string, user: string, pass: string, kind: string, cats: string, items: string): string;
  load_vod_info(id: string, info: string, now: number): string;
  load_series_info(id: string, info: string): number;
  load_user_json(json: string): void;
  user_json(): string;
  toggle_vote(id: string, vote: number, now: number): number;
  vote(id: string): number;
  stamp_undated_votes(now: number): number;
  set_progress(id: string, pos: number, dur: number, now: number): void;
  set_anonymous(on: boolean): void;
  recommendation_revision(): string;
  recommendations_begin(now: number, watched: string): boolean;
  recommendations_total(): number;
  recommendations_step(offset: number, limit: number): number;
  recommendations_finish(): string;
}

function engine(): Raw {
  const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Raw };
  return new Engine();
}

function recommend(e: Raw, now: number, watched: unknown[] = []): { id: string; name: string; because?: string }[] {
  if (!e.recommendations_begin(now, JSON.stringify(watched))) return [];
  const total = e.recommendations_total();
  for (let offset = 0; offset < total;) offset = e.recommendations_step(offset, 100);
  return JSON.parse(e.recommendations_finish());
}

function movies(e: Raw, cats: [string, string][], items: [number, string, string][]): void {
  e.load_xtream('s', 'http://tv.test', 'u', 'p', 'vod',
    JSON.stringify(cats.map(([id, name]) => ({ category_id: id, category_name: name }))),
    JSON.stringify(items.map(([id, name, cat]) => ({ stream_id: id, name, category_id: cat }))));
}

const detail = (director: string, cast: string) => JSON.stringify({ info: { director, cast } });

describe.skipIf(!available)('ponte web das recomendações (núcleo wasm)', () => {
  it('curtidas do formato antigo são lidas, datadas na migração e salvas com data', () => {
    const e = engine();
    e.load_user_json('{"votes":{"a":1,"b":-1}}');
    expect(e.stamp_undated_votes(5000)).toBe(2);
    expect(e.stamp_undated_votes(6000)).toBe(0);
    expect(JSON.parse(e.user_json()).votes).toEqual({ a: [1, 5000], b: [-1, 5000] });
    const again = engine();
    again.load_user_json(e.user_json());
    expect(JSON.parse(again.user_json()).votes).toEqual({ a: [1, 5000], b: [-1, 5000] });
  });

  it('o voto novo leva a data; repetir desfaz; anônimo não grava nem muda a revisão', () => {
    const e = engine();
    movies(e, [['1', 'Ação']], [[1, 'A', '1'], [2, 'B', '1']]);
    expect(e.toggle_vote('s:1', 1, 1000)).toBe(1);
    expect(JSON.parse(e.user_json()).votes['s:1']).toEqual([1, 1000]);
    expect(e.vote('s:1')).toBe(1);
    expect(e.toggle_vote('s:1', 1, 2000)).toBe(0);
    e.set_anonymous(true);
    const before = [e.user_json(), e.recommendation_revision()];
    expect(e.toggle_vote('s:2', 1, 3000)).toBe(0);
    expect([e.user_json(), e.recommendation_revision()]).toEqual(before);
  });

  it('elenco e direção dos detalhes e categoria pelo nome exibido', () => {
    const e = engine();
    movies(e,
      [['1', 'FILMES | Ação'], ['2', 'FILMES | Drama'], ['3', 'FILMES | Terror'], ['4', 'Ação']],
      [[1, 'Visto', '1'], [2, 'Mesma categoria sem prefixo', '4'], [3, 'Mesmo diretor', '2'], [4, 'Sem relação', '3']]);
    e.set_progress('s:1', 100, 100, 1000);
    e.load_vod_info('s:1', detail('Maria Diretora', 'Ana Atriz'), 1000);
    e.load_vod_info('s:3', detail('maria diretora', 'Outro'), 1000);
    e.load_vod_info('s:4', detail('Ninguém', 'Ninguém'), 1000);
    const ids = recommend(e, 1001).map((r) => r.id);
    expect(ids).toContain('s:2');
    expect(ids).toContain('s:3');
    expect(ids).not.toContain('s:4');
    expect(ids).not.toContain('s:1');
  });

  it('episódios assistidos somam na série (ids com data como [id, segundos])', () => {
    const e = engine();
    e.load_xtream('s', 'http://tv.test', 'u', 'p', 'series',
      JSON.stringify([{ category_id: '1', category_name: 'Drama' }]),
      JSON.stringify([{ series_id: 10, name: 'Vista', category_id: '1' }, { series_id: 11, name: 'Parecida', category_id: '1' }]));
    const eps = [1, 2].map((n) => ({ id: String(n), episode_num: n, title: 'E' + n, container_extension: 'mp4' }));
    expect(e.load_series_info('s:10', JSON.stringify({ info: { name: 'Vista' }, episodes: { 1: eps } }))).toBe(2);
    const first = recommend(e, 2000, [['ep:s:10:1', 1900]]);
    expect(first.map((r) => r.id)).toEqual(['s:11']);
    expect(first[0].because).toBe('Vista');
    // a série inteira vista deixa de ser sinal incompleto e nunca volta
    const all = recommend(e, 2000, [['ep:s:10:1', 1900], 'ep:s:10:2']);
    expect(all.map((r) => r.id)).not.toContain('s:10');
  });

  it('o armazenamento da casca entrega os assistidos com data', () => {
    const resume = new ResumeStore(new Store(new MemoryKV()), () => 500);
    resume.save({ id: 'filme', kind: 'vod', name: 'Filme' }, 99, 100);
    resume.setWatched('manual', true);
    const dated = resume.watchedDated();
    expect(dated).toContainEqual(['filme', 500]);
    expect(dated.map((d) => (Array.isArray(d) ? d[0] : d)).sort()).toEqual(['filme', 'manual']);
  });
});
