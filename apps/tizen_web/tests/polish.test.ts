// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it } from 'vitest';
import { DetailScreen } from '../src/ui/screens/detail';
import { shownSourceName } from '../src/ui/screens/live';
import { setLang, tr } from '../src/ui/strings';

const css = readFileSync(new URL('../src/ui/styles.css', import.meta.url), 'utf8');

afterEach(() => setLang('pt-BR'));

describe('textos com quantidade', () => {
  it('concorda no singular e no plural nos três idiomas', () => {
    const counts = { live: 1, vod: 2, series: 1 };
    setLang('pt-BR');
    expect(tr('home.counts', counts)).toBe('1 canal · 2 filmes · 1 série');
    expect(tr('search.results', 1)).toBe('1 resultado');
    setLang('en');
    expect(tr('home.counts', counts)).toBe('1 channel · 2 movies · 1 series');
    expect(tr('detail.season_eps', 1)).toBe('1 episode');
    setLang('es');
    expect(tr('home.counts', counts)).toBe('1 canal · 2 películas · 1 serie');
    expect(tr('detail.season_eps', 3)).toBe('3 episodios');
  });

  it('só trata como singular o número 1 ou o texto "1"', () => {
    setLang('pt-BR');
    expect(tr('search.results', '1')).toBe('1 resultado');
    expect(tr('search.results', '1.000')).toBe('1.000 resultados');
    expect(tr('search.results', '1,0')).toBe('1,0 resultados');
  });
});

describe('acabamento da interface', () => {
  it('não mostra o endereço do servidor no nome da fonte do guia', () => {
    expect(shownSourceName('Auto (192.0.2.1)')).toBe('');
    expect(shownSourceName('Guia do provedor')).toBe('Guia do provedor');
    expect(shownSourceName(undefined)).toBe('');
  });

  it('o foco não muda o tamanho de nenhum elemento', () => {
    for (const rule of css.match(/[^{}]*\.focus\b[^{}]*\{[^}]*\}/g) ?? []) expect(rule).not.toMatch(/transform:\s*scale/);
  });

  it('não usa texto menor que 20px', () => {
    const small = (css.match(/font-size:\s*\d+px/g) ?? []).filter((size) => Number(/\d+/.exec(size)![0]) < 20);
    expect(small).toEqual([]);
  });

  it('usa no máximo peso 600', () => {
    expect(css.replace(/@font-face\s*\{[^}]*\}/g, '')).not.toMatch(/font-weight:\s*(700|800|900|bold)\b/);
  });
});

describe('detalhe e Início', () => {
  it('não anuncia a falta de nota', () => {
    const screen = Object.create(DetailScreen.prototype) as any;
    screen.meta = null;
    expect(screen.ratingsLine({ imdb_pending: true })).toBeNull();
  });

  it('deixa Gostei e Não gostei só com ícone, mantendo o nome', () => {
    const screen = Object.create(DetailScreen.prototype) as any;
    Object.assign(screen, {
      item: { id: 's', kind: 'series' }, meta: null,
      ctx: { core: { raw: { toggle_vote() {}, vote: () => 1 } }, resume: { isWatched: () => false } },
    });
    const votes = screen.buttons().filter((button: any) => button.iconOnly);
    expect(votes.map((button: any) => [button.icon, button.label, button.on])).toEqual([['like', '✓ Gostei', true], ['dislike', 'Não gostei', false]]);
  });

  it('mostra o nome do botão de ícone fora do fluxo, sem mover os vizinhos', () => {
    expect(/\.btn > \.btn-tip \{[^}]*position: absolute/.test(css)).toBe(true);
  });

  it('diz o que a porcentagem significa', () => {
    expect(tr('home.pct_watched', 38)).toBe('38% assistido');
    setLang('en');
    expect(tr('home.pct_watched', 38)).toBe('38% watched');
    setLang('es');
    expect(tr('home.pct_watched', 38)).toBe('38% visto');
  });
});
