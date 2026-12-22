// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Nomes de categoria legíveis na coluna lateral: as listas costumam repetir o mesmo prefixo
 * ("FILMES | DRAMA", "FILMES | AÇÃO"...), que ocupava toda a largura e escondia o que importa.
 * Só muda o texto exibido; o id da categoria continua o mesmo.
 */

const SEP = /\s*[|:]\s*|\s+[-–]\s+/;

const SMALL = new Set(['e', 'de', 'da', 'do', 'das', 'dos', 'a', 'o', 'as', 'os', 'em', 'no', 'na', 'nos', 'nas', 'com', 'para', 'por', 'ou', 'of', 'the', 'and', 'y', 'del', 'la', 'el']);

function fold(s: string): string {
  return s
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .trim();
}

/** Prefixo antes do primeiro separador (`|`, `:` ou ` - `), ou `null` se não houver. */
function prefixOf(name: string): { prefix: string; rest: string } | null {
  const m = SEP.exec(name);
  if (!m || m.index === 0) return null;
  const rest = name.slice(m.index + m[0].length).trim();
  if (!rest) return null;
  return { prefix: fold(name.slice(0, m.index)), rest };
}

/** "DRAMA E ROMANCE" -> "Drama e Romance"; nomes que já têm minúsculas ficam como estão. */
export function softCase(name: string): string {
  if (name !== name.toUpperCase() || name === name.toLowerCase()) return name;
  return name
    .split(/(\s+)/)
    .map((w, i) => {
      if (/^\s+$/.test(w) || w === '') return w;
      // siglas curtas e tokens com dígitos (4K, HD, UFC, 24H, DC) ficam em maiúsculas
      if (/\d/.test(w) || (w.length <= 3 && !SMALL.has(w.toLowerCase()))) return w;
      const lw = w.toLowerCase();
      if (i > 0 && SMALL.has(lw)) return lw;
      return lw.charAt(0).toUpperCase() + lw.slice(1);
    })
    .join('');
}

/**
 * Remove o prefixo repetido (presente em pelo menos 40% das categorias e em 3 ou mais) e
 * suaviza nomes todos em maiúsculas. Devolve um nome por entrada, na mesma ordem.
 */
export function displayCategoryNames(names: string[]): string[] {
  const parts = names.map(prefixOf);
  const freq = new Map<string, number>();
  for (const p of parts) if (p) freq.set(p.prefix, (freq.get(p.prefix) ?? 0) + 1);
  const common = new Set<string>();
  freq.forEach((n, k) => {
    if (n >= 3 && n >= names.length * 0.4) common.add(k);
  });
  return names.map((n, i) => {
    const p = parts[i];
    return softCase(p && common.has(p.prefix) ? p.rest : n.trim());
  });
}
