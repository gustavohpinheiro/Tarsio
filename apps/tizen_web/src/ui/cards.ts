// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Cartões de pôster/canal compartilhados (Início, Continuar assistindo, catálogo, busca). */

import type { Core } from '../core/engine';
import { parseQuality, type QualityBadge } from '../core/quality';
import type { ResumeStore, ResumeEntry } from '../core/resume';
import { episodeTag, ratioOf, seriesOfEpisodeId } from '../core/resume';
import type { Item } from '../types';
import { h, ICONS } from './dom';
import { appendCover, type CoverKind } from './cover';
import { releaseImages } from './img';
import { ratingText } from '../core/imdb';
import { isDesktopUi } from './desktopmode';
import { DESKTOP_CAPTION_H, DESKTOP_CELL_GAP } from './virtual';
import { tr } from './strings';

export interface CardData {
  id: string;
  name: string;
  img?: string | null;
  /** Logo de canal (quadrado, "contain") em vez de pôster. */
  logo?: boolean;
  /** Tipo do ícone da capa padrão. */
  kind?: CoverKind;
  sub?: string;
  ratio?: number;
  fav?: boolean;
  num?: number | null;
  /** Assistido: selo ✓ e pôster esmaecido. */
  watched?: boolean;
  /** Mostra o botão de marcar/desmarcar ao passar o mouse. */
  toggle?: boolean;
  /** Nota do IMDb (selo amarelo, só texto: vale também no Modo leve). */
  imdb?: number | null;
  /** Selos de qualidade e idioma extraídos pelo núcleo Rust. */
  badges?: QualityBadge[];
}

export interface CardOpts {
  /** Largura/altura da área da imagem (px). */
  w: number;
  imgH: number;
}

/** Ajusta a célula de uma grade de capas e devolve o tamanho da imagem. */
export function sizePosterCell(el: HTMLElement, view: { cellWidth: number; rowHeight: number }): CardOpts {
  const desktop = isDesktopUi();
  const w = view.cellWidth - (desktop ? DESKTOP_CELL_GAP : 24);
  const h = view.rowHeight - 16;
  el.style.width = `${w}px`;
  el.style.height = `${h}px`;
  return { w, imgH: desktop ? h - DESKTOP_CAPTION_H : 328 };
}

/** Preenche (ou reaproveita) o elemento do cartão. Idempotente: limpa o conteúdo anterior. */
export function fillCard(el: HTMLElement, d: CardData, o: CardOpts): void {
  releaseImages(el);
  el.textContent = '';
  el.classList.add('pcard');
  const box = h('div', { class: 'pc-img' + (d.logo ? ' logo' : ''), style: { height: o.imgH + 'px' } });
  appendCover(box, d.img, o.w, o.imgH, 'pc-photo', d.logo ? 'live' : d.kind ?? 'vod');
  if (d.badges && d.badges.length > 0) {
    const shown = d.badges.slice(0, 3);
    box.appendChild(
      h(
        'div',
        { class: 'pc-q' },
        ...shown.map((b) => h('span', { class: 'q-pill q-' + b.kind, text: b.label })),
      ),
    );
  }
  el.appendChild(box);
  el.classList.toggle('watched', !!d.watched);
  if (d.watched) el.appendChild(h('span', { class: 'pc-badge', text: '✓', attrs: { title: tr('watched.badge'), 'aria-label': tr('watched.badge') } }));
  if (d.toggle) el.appendChild(h('span', { class: 'card-w', text: d.watched ? '↺' : '+', attrs: { title: d.watched ? tr('watched.unmark') : tr('watched.mark') } }));
  if (d.ratio && d.ratio > 0) el.appendChild(h('div', { class: 'mini-progress pc-prog' }, h('i', { style: { width: Math.round(Math.min(1, d.ratio) * 100) + '%' } })));
  if (d.imdb) el.appendChild(h('span', { class: 'pc-imdb' }, h('b', { class: 'imdb-star', html: ICONS.star }), ' ' + ratingText(d.imdb)));
  // sem subtítulo, o título pode usar as duas linhas da legenda (nas fileiras)
  const capClass = 'pc-cap ell' + (d.sub ? '' : ' wrap');
  const capText = (d.num ? d.num + '  ' : '') + d.name;
  el.appendChild(
    d.fav
      ? h('div', { class: capClass }, h('b', { class: 'pc-fav', html: ICONS.star }), capText)
      : h('div', { class: capClass, text: capText }),
  );
  if (d.sub) el.appendChild(h('div', { class: 'pc-sub ell', text: d.sub }));
}

/** "Nome (2020)" vira nome e ano separados, só para exibir; busca e identidade seguem com o nome original. */
function splitYear(title: string): { name: string; year: string } {
  const m = /^(.*?\S)\s*\(((?:19|20)\d\d)\)$/.exec(title);
  return m ? { name: m[1], year: m[2] } : { name: title, year: '' };
}

/** Dados de cartão de um item do núcleo (progresso vem do armazenamento de retomada, se houver). */
export function cardOfItem(it: Item, resume?: ResumeStore): CardData {
  const e = resume?.objectEntry(it.id);
  let ratio = 0;
  if (e && !e.done) ratio = ratioOf(e);
  else if (it.pos && it.dur) ratio = Math.min(1, it.pos / it.dur);
  const live = it.kind === 'live';
  const watched = !live && !!resume?.isWatched(it.id);
  if (watched) ratio = 0;
  let sub = it.kind === 'episode' && it.season && it.number ? `S${it.season}E${it.number}` : it.year ? String(it.year) : '';
  if (it.kind === 'series' && resume) {
    const n = resume.watchedCount(it.id);
    const t = resume.seriesTotal(it.id);
    if (!watched && n > 0) sub = t ? tr('watched.n_of', n, t) : tr('watched.n', n);
  }
  const q = parseQuality(it.name, it.cat);
  const title = live ? { name: q.title, year: '' } : splitYear(q.title);
  if (!sub) sub = title.year;
  return {
    watched,
    toggle: !live,
    id: it.id,
    name: title.name,
    img: live ? it.logo : it.cover || it.logo,
    logo: live,
    kind: live ? 'live' : it.kind === 'series' || it.kind === 'episode' ? 'series' : 'vod',
    ratio,
    fav: it.fav,
    num: live ? it.n : null,
    sub,
    imdb: it.imdb?.r ?? null,
    badges: q.badges,
  };
}

/** Dados de cartão de uma entrada de "Continuar assistindo" (episódio mostra série e "S1E3"). */
export function cardOfResume(e: ResumeEntry): CardData {
  const tag = episodeTag(e);
  const title = splitYear(e.kind === 'episode' && e.series ? e.series : e.name);
  return {
    id: e.id,
    name: title.name,
    img: e.img,
    kind: e.kind === 'episode' ? 'series' : 'vod',
    ratio: ratioOf(e),
    sub: tag ? `${tag} · ${e.name}` : title.year,
  };
}

/** Resolve o item único do núcleo correspondente a uma entrada de "Continuar assistindo". */
export function resolveContinueItem(core: Core, e: ResumeEntry): Item | null {
  if (e.kind === 'vod') return core.item(e.id);
  // entradas antigas guardaram o id da série no campo do nome (`series`)
  const sid = e.seriesId ?? seriesOfEpisodeId(e.id) ?? e.series;
  return sid ? core.item(sid) : null;
}

/** Dados de cartão de "Continuar assistindo" unificados com `cardOfItem` (mesmos selos e estado do núcleo). */
export function cardOfContinue(e: ResumeEntry, item: Item | null, resume: ResumeStore): CardData {
  if (!item) return cardOfResume(e);
  const base = cardOfItem(item, resume);
  if (e.kind === 'episode') {
    const tag = episodeTag(e);
    return {
      ...base,
      img: base.img || e.img,
      ratio: ratioOf(e),
      sub: tag ? `${tag} · ${e.name}` : e.name || base.sub,
    };
  }
  return {
    ...base,
    img: base.img || e.img,
    ratio: base.ratio || ratioOf(e),
  };
}
