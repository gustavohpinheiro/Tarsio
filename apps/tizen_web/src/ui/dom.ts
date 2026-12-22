// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import mascotUrl from '../assets/brand/mascot.png';

/** Utilitários mínimos de DOM (sem framework) e ícones SVG próprios. */

type Child = Node | string | null | undefined | false;

export interface Props {
  class?: string;
  text?: string;
  html?: string;
  style?: Partial<CSSStyleDeclaration> | string;
  attrs?: Record<string, string>;
  id?: string;
  data?: Record<string, string>;
}

export function h(tag: string, props: Props = {}, ...children: Child[]): HTMLElement {
  const el = document.createElement(tag);
  if (props.class) el.className = props.class;
  if (props.id) el.id = props.id;
  if (props.text !== undefined) el.textContent = props.text;
  if (props.html !== undefined) el.innerHTML = props.html;
  if (typeof props.style === 'string') el.setAttribute('style', props.style);
  else if (props.style) Object.assign(el.style, props.style);
  if (props.attrs) for (const k of Object.keys(props.attrs)) el.setAttribute(k, props.attrs[k]);
  if (props.data) for (const k of Object.keys(props.data)) el.dataset[k] = props.data[k];
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    el.appendChild(typeof c === 'string' ? document.createTextNode(c) : c);
  }
  return el;
}

export function clear(el: Element): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

const P = (d: string) =>
  `<svg viewBox="0 0 24 24" width="1em" height="1em" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;

/** Ícones simples próprios (traço), usados no menu e nos controles. */
export const ICONS: Record<string, string> = {
  home: P('<path d="M3 11l9-8 9 8"/><path d="M5 10v10h5v-6h4v6h5V10"/>'),
  live: P('<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M8 3l4 3 4-3"/>'),
  movies: P('<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18M8 4v5M16 4v5"/>'),
  series: P('<rect x="4" y="8" width="16" height="12" rx="2"/><path d="M7 5h10M9 2h6"/>'),
  guide: P('<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 10h18M9 4v16"/>'),
  favorites: P('<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>'),
  search: P('<circle cx="11" cy="11" r="6"/><path d="M20 20l-4.5-4.5"/>'),
  settings: P('<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2"/>'),
  like: P('<path d="M7 10v10H3V10h4zm0 0 5-7c1-1 3 0 3 2l-1 4h5c1 0 2 1 2 2l-2 7c-.2 1-1 2-2 2H7"/>'),
  dislike: P('<path d="M7 14V4H3v10h4zm0 0 5 7c1 1 3 0 3-2l-1-4h5c1 0 2-1 2-2l-2-7c-.2-1-1-2-2-2H7"/>'),
  play: P('<path d="M7 4l13 8-13 8z"/>'),
  pause: P('<path d="M8 4v16M16 4v16"/>'),
  rewind: P('<path d="M11 5L3 12l8 7zM21 5l-8 7 8 7z"/>'),
  forward: P('<path d="M3 5l8 7-8 7zM13 5l8 7-8 7z"/>'),
  channelDown: P('<path d="M5 9l7 7 7-7M12 3v13"/>'),
  channelUp: P('<path d="M5 15l7-7 7 7M12 21V8"/>'),
  audio: P('<path d="M3 9h4l5-4v14l-5-4H3zM16 8c2 2 2 6 0 8M19 5c4 4 4 10 0 14"/>'),
  subtitles: P('<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M10 9H7v6h3M17 9h-3v6h3"/>'),
  aspect: P('<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M5 10V8h3M19 14v2h-3"/>'),
  skipIntro: P('<path d="M3 6l10 6-10 6zM16 6v12M20 6v12"/>'),
  intro: P('<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M8 8v8M12 8v8M16 10v4"/>'),
  credits: P('<rect x="4" y="3" width="16" height="18" rx="2"/><path d="M8 7h8M8 11h8M8 15h5"/>'),
  sleep: P('<circle cx="10" cy="12" r="7"/><path d="M10 8v4l3 2M18 3a4 4 0 0 0 3 6"/>'),
  format: P('<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 9v6M10 9v6M6 12h4M14 9v6h2a3 3 0 0 0 0-6z"/>'),
  stats: P('<path d="M3 20h18M6 17v-5M12 17V5M18 17V9"/>'),
  retry: P('<path d="M20 11a8 8 0 1 0-2 6M20 4v7h-7"/>'),
  next: P('<path d="M4 5l10 7-10 7zM19 5v14"/>'),
  catchup: P('<path d="M3 12a9 9 0 1 0 3-7M3 4v5h5M12 7v5l4 2"/>'),
  lastChannel: P('<rect x="3" y="6" width="18" height="13" rx="2"/><path d="M9 3l3 3 3-3M8 13h8M11 10l-3 3 3 3"/>'),
  cast: P('<path d="M3 8V6a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6"/><path d="M3 12a8 8 0 0 1 8 8M3 16a4 4 0 0 1 4 4M3 20h.01"/>'),
  back: P('<path d="M10 5l-7 7 7 7M3 12h18"/>'),
  star: P('<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>'),
  clock: P('<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>'),
  watched: P('<circle cx="12" cy="12" r="9"/><path d="M8.5 12.5l2.5 2.5 4.8-5.2"/>'),
  record: P('<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3" fill="currentColor"/>'),
};

/** Mascote provisório: substitua src/assets/brand/mascot.png pela arte final. */
export const LOGO_SVG = `<img class="brand-mascot" src="${mascotUrl}" alt="" />`;

export function escapeText(s: string | null | undefined): string {
  return (s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c] as string);
}
