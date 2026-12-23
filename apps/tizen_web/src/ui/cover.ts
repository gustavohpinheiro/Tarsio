// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Capa padrão do Tarsio: superfície lisa com o ícone do tipo (o título já aparece junto do cartão), só com DOM e CSS.
 * A capa real é pintada por cima; sem URL, com falha ou enquanto carrega, o que aparece é esta.
 */
import { h, ICONS } from './dom';
import { lazyImg } from './img';

export type CoverKind = 'live' | 'vod' | 'series' | 'recording';

const KIND_ICON: Record<CoverKind, string> = { live: 'live', vod: 'movies', series: 'series', recording: 'record' };

export function coverPlaceholder(kind: CoverKind): HTMLElement {
  return h('div', { class: 'cover-ph', attrs: { 'aria-hidden': 'true' } },
    h('span', { class: 'cover-ph-icon', html: ICONS[KIND_ICON[kind]] }));
}

/** Preenche `box` com a capa padrão e, havendo URL, a capa real por cima (sem piscar na troca). */
export function appendCover(box: HTMLElement, url: string | null | undefined, w: number, imgH: number, cls: string, kind: CoverKind, existing?: HTMLImageElement | null): HTMLImageElement | null {
  box.classList.add('cover-box');
  box.classList.remove('has-art');
  box.appendChild(coverPlaceholder(kind));
  if (!url) return null;
  const img = existing || lazyImg(url, w, imgH, cls);
  // a capa padrão sai só depois que a real chegou (logos têm fundo transparente)
  if (img.complete && img.naturalWidth > 0) box.classList.add('has-art');
  else img.addEventListener('load', () => box.classList.add('has-art'));
  box.appendChild(img);
  return img;
}
