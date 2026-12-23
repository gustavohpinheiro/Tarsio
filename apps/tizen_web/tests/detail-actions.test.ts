// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { DetailScreen } from '../src/ui/screens/detail';

type Entry = { at: number; pos: number; done?: boolean };

function series(history: Record<string, Entry> = {}, watched: string[] = [], loading = false, seasons?: unknown[]) {
  const playItem = vi.fn(), toast = vi.fn();
  const screen = Object.create(DetailScreen.prototype) as any;
  Object.assign(screen, {
    item: { id: 's', kind: 'series' }, meta: null, loadingEps: loading,
    info: loading ? null : { seasons: seasons ?? [{ season: 1, episodes: [{ id: 'a', number: 1 }, { id: 'b', number: 2 }] }] },
    ctx: { playItem, toast, core: { raw: { toggle_vote() {}, vote: () => 0 } }, resume: { get: (id: string) => history[id], isWatched: (id: string) => watched.indexOf(id) >= 0 } },
  });
  return { screen, playItem, toast, buttons: screen.buttons() as any[] };
}

describe('botões da série', () => {
  it('o primeiro toca o primeiro episódio, e marcar como assistida vem depois de favoritar', () => {
    const { buttons, playItem } = series();
    expect(buttons.map((button) => button.icon)).toEqual(['play', 'favorites', 'watched', 'like', 'dislike', 'back']);
    expect([buttons[0].label, buttons[0].primary]).toEqual(['Assistir T1 E1', true]);
    buttons[0].run();
    expect(playItem).toHaveBeenCalledWith('a');
  });

  it('continua o episódio começado', () => {
    const { buttons, playItem } = series({ b: { at: 10, pos: 750 } });
    expect(buttons[0].label).toBe('Continuar T1 E2 de 12:30');
    buttons[0].run();
    expect(playItem).toHaveBeenCalledWith('b', 'resume');
  });

  it('depois de um episódio visto, oferece o seguinte', () => {
    expect(series({ a: { at: 10, pos: 900, done: true } }, ['a']).buttons[0].label).toBe('Assistir T1 E2');
  });

  it('sem episódios carregados, só leva até eles', () => {
    const { buttons, playItem } = series({}, [], true);
    expect(buttons[0].label).toBe('Ver episódios');
    buttons[0].run();
    expect(playItem).not.toHaveBeenCalled();
  });

  it('as setas não param no Voltar quando não há ponteiro', () => {
    const { screen, buttons } = series();
    expect(screen.lastButton(buttons.length)).toBe(buttons.length - 2);
  });
});

describe('episódio da vez', () => {
  const three = [{ season: 1, episodes: [{ id: 'a', number: 1 }, { id: 'b', number: 2 }, { id: 'c', number: 3 }] }];

  it('um episódio aberto por poucos segundos continua sendo o da vez', () => {
    const { buttons, playItem } = series({ b: { at: 10, pos: 10 } }, [], false, three);
    expect(buttons[0].label).toBe('Assistir T1 E2');
    buttons[0].run();
    expect(playItem).toHaveBeenCalledWith('b');
  });

  it('sem histórico, não começa pelos especiais', () => {
    const seasons = [{ season: 0, episodes: [{ id: 'x', number: 0 }] }, ...three];
    expect(series({}, [], false, seasons).buttons[0].label).toBe('Assistir T1 E1');
    expect(series({}, [], false, seasons.slice(0, 1)).buttons[0].label).toBe('Assistir T0 E0');
    expect(series({ c: { at: 9, pos: 900, done: true } }, ['a', 'b', 'c'], false, seasons).buttons[0].label).toBe('Assistir T1 E1');
  });

  it('enquanto carrega ou sem episódios, OK diz por quê', () => {
    const loading = series({}, [], true);
    loading.buttons[0].run();
    expect(loading.toast).toHaveBeenCalledWith('Carregando…');
    const empty = series({}, [], false, []);
    empty.buttons[0].run();
    expect(empty.toast).toHaveBeenCalledWith('Esta série não traz episódios.');
  });

  it('as teclas usam os botões já desenhados, sem percorrer os episódios de novo', () => {
    const { screen } = series();
    const run = vi.fn();
    const first = {}, second = {};
    Object.assign(screen, {
      zone: 'buttons', btnIdx: 0, btnEls: [first, second, {}, {}], btnRuns: new Map([[second, run]]), syncFocus: () => {},
      castList: () => [], buttons: () => { throw new Error('recalculou'); },
    });
    screen.onKey('right');
    screen.onKey('ok');
    expect(run).toHaveBeenCalled();
  });
});
