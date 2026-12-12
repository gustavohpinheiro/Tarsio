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
  play: P('<path d="M7 4l13 8-13 8z"/>'),
  pause: P('<path d="M8 4v16M16 4v16"/>'),
  star: P('<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>'),
};

/** Logo do Tarsio (marca própria: núcleo com ondas de sinal). */
export const LOGO_SVG = `<svg viewBox="0 0 64 64" width="1em" height="1em" aria-hidden="true">
<rect width="64" height="64" rx="14" fill="#1b1f24"/>
<circle cx="32" cy="32" r="8" fill="#2BB3A3"/>
<path d="M18 32a14 14 0 0 1 14-14M46 32a14 14 0 0 1-14 14" fill="none" stroke="#2BB3A3" stroke-width="3.5" stroke-linecap="round"/>
<path d="M10 32a22 22 0 0 1 22-22M54 32a22 22 0 0 1-22 22" fill="none" stroke="#2BB3A3" stroke-opacity=".45" stroke-width="3.5" stroke-linecap="round"/></svg>`;

export function escapeText(s: string | null | undefined): string {
  return (s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c] as string);
}
