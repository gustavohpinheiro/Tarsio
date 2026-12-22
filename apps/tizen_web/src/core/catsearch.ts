// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Busca dentro de uma categoria. O índice do núcleo devolve no máximo 200 acertos globais, então
 * para uma categoria varremos os itens dela (páginas do núcleo) uma vez, guardamos os nomes
 * normalizados e filtramos em TS (instantâneo mesmo com dezenas de milhares de itens).
 */

import type { Item, Kind } from '../types';

const MARKS = /[̀-ͯ]/g;
const FALLBACK: Record<string, string> = {
  á: 'a', à: 'a', â: 'a', ã: 'a', ä: 'a', é: 'e', è: 'e', ê: 'e', ë: 'e', í: 'i', ì: 'i', î: 'i', ï: 'i',
  ó: 'o', ò: 'o', ô: 'o', õ: 'o', ö: 'o', ú: 'u', ù: 'u', û: 'u', ü: 'u', ç: 'c', ñ: 'n',
};

/** Minúsculas e sem acentos (tolera motores sem `String.prototype.normalize`). */
export function foldText(s: string): string {
  const l = s.toLowerCase();
  if (typeof l.normalize === 'function') return l.normalize('NFD').replace(MARKS, '');
  return l.replace(/[^\u0000-\u007f]/g, (c) => FALLBACK[c] ?? c);
}

export function queryTokens(q: string): string[] {
  const f = foldText(q).trim();
  return f ? f.split(/\s+/) : [];
}

/** Itens de uma categoria com os nomes já normalizados. */
export class GroupFilter {
  private readonly folded: string[];

  constructor(readonly items: Item[]) {
    this.folded = new Array<string>(items.length);
    for (let i = 0; i < items.length; i++) this.folded[i] = foldText(items[i].name);
  }

  /** Todos os termos precisam aparecer no nome (em qualquer ordem). */
  filter(q: string, max = 5000): Item[] {
    const toks = queryTokens(q);
    if (toks.length === 0) return this.items;
    const out: Item[] = [];
    const n = this.folded.length;
    for (let i = 0; i < n && out.length < max; i++) {
      const f = this.folded[i];
      let ok = true;
      for (let t = 0; t < toks.length; t++) {
        if (f.indexOf(toks[t]) < 0) {
          ok = false;
          break;
        }
      }
      if (ok) out.push(this.items[i]);
    }
    return out;
  }
}

/** Resultado do índice global restrito a um tipo e (opcionalmente) a uma categoria. */
export function restrictResults(results: Item[], kind: Kind, category?: string): Item[] {
  return results.filter((it) => (it.kind === kind || (kind === 'series' && it.kind === 'episode')) && (!category || it.cat === category));
}

/** Varre todas as páginas de uma categoria (em blocos) e monta o filtro. */
export function loadGroup(page: (offset: number, limit: number) => { total: number; items: Item[] }, block = 2000, cap = 60000): GroupFilter {
  const first = page(0, block);
  const items = first.items.slice();
  const total = Math.min(first.total, cap);
  while (items.length < total) {
    const p = page(items.length, block);
    if (p.items.length === 0) break;
    for (const it of p.items) items.push(it);
  }
  return new GroupFilter(items);
}

export interface ScopedDeps {
  page(kind: Kind, category: string, offset: number, limit: number): { total: number; items: Item[] };
  /** Índice global do núcleo (no máximo 200 acertos, qualquer tipo). */
  search(q: string, limit: number): Item[];
}

/** Acima disto a categoria não é varrida (memória de TV): usa o índice global filtrado. */
export const GROUP_SCAN_CAP = 60000;

/** Busca "nesta categoria" / "todas as categorias" de uma tela de catálogo. */
export class ScopedSearch {
  private groups = new Map<string, GroupFilter | null>();

  constructor(
    private readonly d: ScopedDeps,
    private readonly kind: Kind,
  ) {}

  /** Esquece as categorias já varridas (o catálogo mudou). */
  invalidate(): void {
    this.groups.clear();
  }

  private group(cat: string): GroupFilter | null {
    if (this.groups.has(cat)) return this.groups.get(cat) ?? null;
    const probe = this.d.page(this.kind, cat, 0, 1);
    const g = probe.total > GROUP_SCAN_CAP ? null : loadGroup((o, l) => this.d.page(this.kind, cat, o, l), 2000, GROUP_SCAN_CAP);
    this.groups.set(cat, g);
    return g;
  }

  /** `null` = consulta vazia (a tela mostra a paginação normal). */
  run(q: string, category: string, allCategories: boolean): Item[] | null {
    if (queryTokens(q).length === 0) return null;
    if (allCategories || category === '') return restrictResults(this.d.search(q, 200), this.kind);
    const g = this.group(category);
    if (g) return g.filter(q);
    return restrictResults(this.d.search(q, 200), this.kind, category);
  }
}
