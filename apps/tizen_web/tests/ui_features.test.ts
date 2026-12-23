// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, vi } from 'vitest';
import { parseQuality, setQualityParser } from '../src/core/quality';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import type { Item } from '../src/types';
import { cardOfContinue, resolveContinueItem } from '../src/ui/cards';
import { formatHomeSync, heroKey, heroWatchLabel, metaOf, runHeroAction, showHomeSkeleton } from '../src/ui/screens/home';
import { computeRailIndicator } from '../src/ui/rail';
import { detectDeviceLang, fmtNumber, mapLocaleToLang, resolveInitialLangState, setLang } from '../src/ui/strings';
import { resolveTheme } from '../src/ui/theme';
import { computePageInfo, computeScrollBar, MIN_POS_COUNT } from '../src/ui/virtual';

describe('metadados da Início', () => {
  it('mostra esqueletos no cache inicial vazio e encerra após a restauração', () => {
    expect(showHomeSkeleton(false, true, 0)).toBe(true);
    expect(showHomeSkeleton(false, false, 0)).toBe(false);
    expect(showHomeSkeleton(true, false, 0)).toBe(true);
    expect(showHomeSkeleton(false, true, 2)).toBe(false);
  });
  it('entra no destaque, troca os botões, ativa e volta à fileira ou ao menu', () => {
    expect(heroKey(null, 'up', true)).toBe(0);
    expect(heroKey(null, 'up', false)).toBeNull();
    expect(heroKey(0, 'right', true)).toBe(1);
    expect(heroKey(0, 'right', true, false)).toBe(0);
    expect(heroKey(0, 'ok', true)).toBe('activate');
    expect(heroKey(1, 'ok', true)).toBe('activate');
    expect(heroKey(1, 'left', true)).toBe(0);
    expect(heroKey(0, 'left', true)).toBe('menu');
    expect(heroKey(1, 'back', true)).toBeNull();
    expect(heroKey(0, 'down', true)).toBeNull();
    for (const key of ['info', 'menu', 'red', 'yellow', 'green', 'blue', '1'] as const) expect(heroKey(0, key, true)).toBe('pass');
  });
  it('executa assistir e detalhes para o item focado', () => {
    const ctx = { playItem: vi.fn(), openDetail: vi.fn() };
    const film: Item = { id: 'v', kind: 'vod', name: 'Filme' };
    const series: Item = { id: 's', kind: 'series', name: 'Série' };
    runHeroAction(ctx, { item: film }, 0);
    expect(ctx.playItem).toHaveBeenCalledWith('v');
    runHeroAction(ctx, { item: film }, 1);
    expect(ctx.openDetail).toHaveBeenCalledWith(film);
    runHeroAction(ctx, { item: series, entry: { id: 'ep' } }, 0);
    expect(ctx.playItem).toHaveBeenCalledWith('ep', 'resume');
    runHeroAction(ctx, { item: series }, 0);
    expect(ctx.openDetail).toHaveBeenCalledWith(series);
  });
  it('o botão do destaque diz se vai continuar, assistir ou abrir os episódios', () => {
    setLang('pt-BR');
    const film: Item = { id: 'v', kind: 'vod', name: 'Filme' };
    const series: Item = { id: 's', kind: 'series', name: 'Série' };
    expect(heroWatchLabel({ item: film })).toBe('Assistir');
    expect(heroWatchLabel({ item: series })).toBe('Ver episódios');
    expect(heroWatchLabel({ item: series, entry: { pos: 225 } })).toBe('Continuar de 3:45');
  });
  it('omite a categoria repetida e a duração abaixo de um minuto', () => {
    setLang('pt-BR');
    const item: Item = { id: '1', kind: 'vod', name: 'Teste', dur: 59, year: 2024 };
    expect(metaOf(item)).toBe('2024');
    expect(metaOf({ ...item, dur: 60 })).toBe('1m  ·  2024');
    expect(metaOf({ ...item, kind: 'series', dur: 6480 })).toBe('1h 48m  ·  2024');
    expect(metaOf({ ...item, dur: undefined, year: undefined })).toBe('');
  });
});

describe('mapeamento automático de idioma', () => {
  it('mapeia pt-* para pt-BR, es-* para es e o restante para en', () => {
    expect(mapLocaleToLang('pt-BR')).toBe('pt-BR');
    expect(mapLocaleToLang('pt-PT')).toBe('pt-BR');
    expect(mapLocaleToLang('pt')).toBe('pt-BR');
    expect(mapLocaleToLang('pt_BR.UTF-8')).toBe('pt-BR');
    expect(mapLocaleToLang('es-ES')).toBe('es');
    expect(mapLocaleToLang('es-419')).toBe('es');
    expect(mapLocaleToLang('es_MX')).toBe('es');
    expect(mapLocaleToLang('en-US')).toBe('en');
    expect(mapLocaleToLang('fr-FR')).toBe('en');
    expect(mapLocaleToLang('de-DE')).toBe('en');
    expect(mapLocaleToLang('ja')).toBe('en');
    expect(mapLocaleToLang('')).toBe('en');
    expect(mapLocaleToLang(null)).toBe('en');
  });

  it('prioriza Tizen LOCALE e depois navigator.language / languages', () => {
    expect(detectDeviceLang({ tizenLocale: 'es_AR', language: 'pt-BR', languages: ['en-US'] })).toBe('es');
    expect(detectDeviceLang({ tizenLocale: null, language: 'pt-PT', languages: ['en-US'] })).toBe('pt-BR');
    expect(detectDeviceLang({ tizenLocale: null, language: '', languages: ['fr-CA', 'pt-BR'] })).toBe('en');
    expect(detectDeviceLang({ tizenLocale: null, language: '', languages: ['pt-BR', 'en'] })).toBe('pt-BR');
    expect(detectDeviceLang({})).toBe('en');
  });

  it('migra usuário existente sem langMode preservando idioma do núcleo sem trocar pelo do aparelho', () => {
    // Usuário antigo sem langMode gravado, mas com settings no núcleo (ex.: 'es') e aparelho em 'en'
    expect(resolveInitialLangState(undefined, 'es', true, 'en')).toEqual({
      lang: 'es',
      mode: 'es',
      persistLangMode: 'es',
    });
    // Usuário antigo com 'pt-BR' no núcleo e aparelho em 'en'
    expect(resolveInitialLangState(undefined, 'pt-BR', true, 'en')).toEqual({
      lang: 'pt-BR',
      mode: 'pt-BR',
      persistLangMode: 'pt-BR',
    });
    // Usuário novo (sem settings salvos): usa automático do aparelho
    expect(resolveInitialLangState(undefined, 'pt-BR', false, 'en')).toEqual({
      lang: 'en',
      mode: 'auto',
    });
    // Usuário que escolheu explicitamente 'auto' ou um idioma manual
    expect(resolveInitialLangState('auto', 'pt-BR', true, 'es')).toEqual({ lang: 'es', mode: 'auto' });
    expect(resolveInitialLangState('en', 'es', true, 'pt-BR')).toEqual({ lang: 'en', mode: 'en' });
  });
});

describe('tema claro e escuro', () => {
  it('escuro é padrão; automático segue prefers-color-scheme e cai para escuro', () => {
    expect(resolveTheme('dark', true)).toBe('dark');
    expect(resolveTheme('dark', false)).toBe('dark');
    expect(resolveTheme('light', false)).toBe('light');
    expect(resolveTheme('light', true)).toBe('light');
    expect(resolveTheme('auto', true)).toBe('light');
    expect(resolveTheme('auto', false)).toBe('dark');
  });
});

describe('assistidos: ordenação recente e episódios de série', () => {
  it('ordena filmes concluídos e séries com episódios vistos do mais recente ao mais antigo', () => {
    let now = 100;
    const rs = new ResumeStore(new Store(new MemoryKV()), () => now);
    rs.save({ id: 'vod:1', kind: 'vod', name: 'Filme Antigo' }, 960, 1000);
    now = 200;
    rs.setWatched('ep:ser:1:1', true);
    now = 300;
    rs.setWatched('vod:2', true);
    now = 400;
    rs.save({ id: 'ep:ser:2:1', kind: 'episode', name: 'Ep 1', seriesId: 'ser:2', season: 1, number: 1 }, 580, 600);

    expect(rs.watchedSummary().map((x) => x.id)).toEqual(['ser:2', 'vod:2', 'ser:1', 'vod:1']);
    expect(rs.watchedEpisodeIds('ser:2')).toEqual(['ep:ser:2:1']);

    // desmarcar série limpa episódios e timestamp
    rs.setWatchedMany(['ser:2', ...rs.watchedEpisodeIds('ser:2')], false);
    expect(rs.watchedEpisodeIds('ser:2')).toEqual([]);
    expect(rs.watchedSummary().map((x) => x.id)).toEqual(['vod:2', 'ser:1', 'vod:1']);
  });
});

describe('cartão único no Continuar assistindo', () => {
  it('usa o item do núcleo mantendo selos (IMDb, favorito, progresso) e subtitulo de episódio', () => {
    const rs = new ResumeStore(new Store(new MemoryKV()), () => 500);
    const items: Record<string, Item> = {
      'vod:10': { id: 'vod:10', kind: 'vod', name: 'Filme A', year: 2022, fav: true, imdb: { r: 8.4, v: 1000, id: 'tt1' }, cover: 'http://img/a.jpg' },
      'ser:20': { id: 'ser:20', kind: 'series', name: 'Série B', fav: true, imdb: { r: 7.9, v: 500, id: 'tt2' }, cover: 'http://img/b.jpg' },
    };
    const core = { item: (id: string) => items[id] ?? null } as never;

    const eVod = rs.save({ id: 'vod:10', kind: 'vod', name: 'Filme A' }, 300, 600)!;
    const resolvedVod = resolveContinueItem(core, eVod);
    expect(resolvedVod?.id).toBe('vod:10');
    const cVod = cardOfContinue(eVod, resolvedVod, rs);
    expect(cVod).toMatchObject({ id: 'vod:10', fav: true, imdb: 8.4, ratio: 0.5, toggle: true, watched: false });

    const eEp = rs.save({ id: 'ep:ser:20:3', kind: 'episode', name: 'Piloto', series: 'Série B', seriesId: 'ser:20', season: 1, number: 3 }, 150, 600)!;
    const resolvedSer = resolveContinueItem(core, eEp);
    expect(resolvedSer?.id).toBe('ser:20');
    const cEp = cardOfContinue(eEp, resolvedSer, rs);
    expect(cEp).toMatchObject({ id: 'ser:20', fav: true, imdb: 7.9, ratio: 0.25, sub: 'S1E3 · Piloto', toggle: true });

    // fallback quando o item saiu do catálogo
    const fallback = cardOfContinue(eEp, null, rs);
    expect(fallback).toMatchObject({ id: 'ep:ser:20:3', name: 'Série B', ratio: 0.25, sub: 'S1E3 · Piloto' });
  });
});

describe('resumo de sincronização na Início', () => {
  it('formata 0, 1 e múltiplas fontes a partir de fetched', () => {
    setLang('pt-BR');
    const s1 = { id: 's1', name: 'Lista Principal', kind: 'm3u_url' as const, url: 'http://a' };
    const s2 = { id: 's2', name: 'Backup', kind: 'xtream' as const, url: 'http://b' };
    expect(formatHomeSync([s1], {}, 'pt-BR')).toBe('Ainda não sincronizado');
    const one = formatHomeSync([s1], { s1: 1700000000 }, 'pt-BR');
    expect(one).toContain('Sincronizado em ');
    const multi = formatHomeSync([s1, s2], { s1: 1700000000, s2: 1700003600 }, 'pt-BR');
    expect(multi).toContain('Lista Principal:');
    expect(multi).toContain('Backup:');
  });
});

const wasmNodePath = path.join(path.dirname(fileURLToPath(import.meta.url)), 'wasm-node', 'iptv_wasm.js');
describe.skipIf(!fs.existsSync(wasmNodePath))('selos de qualidade (ponte Rust/wasm)', () => {
  it('extrai selos, limpa título e evita falsos positivos via wasm', () => {
    const req = createRequire(import.meta.url);
    const mod = req(wasmNodePath) as { parse_quality: (n: string, g?: string) => string };
    setQualityParser(mod.parse_quality);
    try {
      const a = parseQuality('Atraídos Pelo Destino [L]', 'Filmes | 4K');
      expect(a.title).toBe('Atraídos Pelo Destino');
      expect(a.badges.map((b) => b.label)).toEqual(['4K', 'LEG']);

      const fp = parseQuality("Child's Play 4Kids Ano 1080 DVD", 'Filmes');
      expect(fp.badges).toEqual([]);
      expect(fp.title).toBe("Child's Play 4Kids Ano 1080 DVD");

      const leg2020 = parseQuality('Leg (2020)', 'Filmes');
      expect(leg2020.title).toBe('Leg (2020)');
      expect(leg2020.badges).toEqual([]);

      const pluralDub = parseQuality('Filme Ação', 'FILMES | DUBLADOS');
      expect(pluralDub.badges.map((b) => b.label)).toEqual(['DUB']);

      const pluralLeg = parseQuality('Série Drama', 'SÉRIES | LEGENDADOS');
      expect(pluralLeg.badges.map((b) => b.label)).toEqual(['LEG']);
    } finally {
      setQualityParser(null);
    }
  });
});

describe('indicadores de posição (grade vertical e fileira horizontal)', () => {
  it('limiar mínimo para exibir contador nas listas grandes', () => {
    expect(MIN_POS_COUNT).toBe(30);
  });
  it('barra vertical: oculta com 0/1/poucos itens; proporcional e no fim no último item', () => {
    expect(computeScrollBar(0, 848, 424, 0, 6)).toEqual({ visible: false, thumbH: 0, thumbY: 0, progress: 0 });
    expect(computeScrollBar(0, 848, 424, 1, 6)).toEqual({ visible: false, thumbH: 848, thumbY: 0, progress: 0 });
    expect(computeScrollBar(0, 848, 424, 12, 6).visible).toBe(false);

    // 2480 itens em 6 colunas => 414 linhas * 424 = 175536 px; viewport 848
    const start = computeScrollBar(0, 848, 424, 2480, 6);
    expect(start.visible).toBe(true);
    expect(start.thumbH).toBe(28); // mínimo legível
    expect(start.thumbY).toBe(0);

    const maxScroll = Math.ceil(2480 / 6) * 424 - 848;
    const mid = computeScrollBar(maxScroll / 2, 848, 424, 2480, 6);
    expect(mid.progress).toBeCloseTo(0.5, 4);
    expect(mid.thumbY).toBe(Math.round(0.5 * (848 - 28)));

    const end = computeScrollBar(maxScroll, 848, 424, 2480, 6);
    expect(end.progress).toBe(1);
    expect(end.thumbY).toBe(848 - 28);
  });

  it('posição de item / página equivalente e formatação por idioma', () => {
    expect(computePageInfo(0, 0, 6, 848, 424)).toEqual({ item: 0, total: 0, page: 0, pages: 0 });
    expect(computePageInfo(0, 1, 6, 848, 424)).toEqual({ item: 1, total: 1, page: 1, pages: 1 });
    // 6 colunas x 2 linhas visíveis = 12 itens por página
    expect(computePageInfo(136, 2480, 6, 848, 424)).toEqual({ item: 137, total: 2480, page: 12, pages: 207 });
    expect(computePageInfo(2479, 2480, 6, 848, 424)).toEqual({ item: 2480, total: 2480, page: 207, pages: 207 });

    expect(fmtNumber(2480, 'pt-BR')).toBe('2.480');
    expect(fmtNumber(2480, 'en')).toBe('2,480');
  });

  it('fileira horizontal: só aparece quando transborda e calcula largura/deslocamento proporcionais', () => {
    expect(computeRailIndicator(0, 168, 20, 1544, 0).visible).toBe(false);
    expect(computeRailIndicator(0, 168, 20, 1544, 1).visible).toBe(false);
    expect(computeRailIndicator(0, 168, 20, 1544, 8).visible).toBe(false); // 8*188 - 20 = 1484 <= 1544

    // 48 itens: 48*188 - 20 = 9004 > 1544
    const first = computeRailIndicator(0, 168, 20, 1544, 48);
    expect(first.visible).toBe(true);
    expect(first.thumbW).toBe(Math.round(1544 * (1544 / 9004)));
    expect(first.thumbX).toBe(0);

    const maxX = 9004 - 1544;
    const last = computeRailIndicator(maxX, 168, 20, 1544, 48);
    expect(last.progress).toBe(1);
    expect(last.thumbX).toBe(1544 - last.thumbW);
  });
});
