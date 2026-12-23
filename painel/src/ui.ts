// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Peças de interface compartilhadas pelas telas do painel. */

import { t } from './i18n';

export type Child = Node | string | null | undefined | false;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs?: Record<string, string | boolean | number | null | undefined> | null,
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === false || v === null || v === undefined) continue;
      if (k === 'class') el.className = String(v);
      else if (k === 'text') el.textContent = String(v);
      else if (v === true) el.setAttribute(k, '');
      else el.setAttribute(k, String(v));
    }
  }
  for (const ch of children) {
    if (!ch) continue;
    el.appendChild(typeof ch === 'string' ? document.createTextNode(ch) : ch);
  }
  return el;
}

/** Ícones de traço, os mesmos do app da TV. */
const PATHS = {
  tv: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M8 3l4 3 4-3M8 21h8"/>',
  lists: '<path d="M9 6h11M9 12h11M9 18h11M4 6h.01M4 12h.01M4 18h.01"/>',
  profiles: '<circle cx="9" cy="8" r="4"/><path d="M2 21a7 7 0 0 1 14 0M16 4a4 4 0 0 1 0 8M18 14a7 7 0 0 1 4 7"/>',
  transfer: '<path d="M4 8h15l-4-4M20 16H5l4 4"/>',
  account: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  history: '<path d="M3 12a9 9 0 1 0 3-7M3 4v5h5M12 7v5l4 2"/>',
  refresh: '<path d="M20 11a8 8 0 1 0-2 6M20 4v7h-7"/>',
  back: '<path d="M10 5l-7 7 7 7M3 12h18"/>',
  check: '<path d="M4 13l5 5L20 7"/>',
  alert: '<path d="M12 3l10 18H2zM12 10v5M12 18h.01"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7h.01"/>',
  star: '<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z"/>',
  chevron: '<path d="M9 5l7 7-7 7"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  signout: '<path d="M15 4h4v16h-4M10 8l-4 4 4 4M6 12h10"/>',
} as const;

export type IconName = keyof typeof PATHS;

export function icon(name: IconName): HTMLElement {
  const span = h('span', { class: 'icon', 'aria-hidden': 'true' });
  span.innerHTML = `<svg viewBox="0 0 24 24" width="1em" height="1em" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${PATHS[name]}</svg>`;
  return span;
}

/** O andamento dentro do botão que o pediu. */
export function busyLabel(text: string): HTMLElement[] {
  return [h('span', { class: 'spinner', 'aria-hidden': 'true' }), h('span', { text })];
}

export function button(
  label: string,
  onClick: (event?: MouseEvent) => void,
  opts: { kind?: 'primary' | 'danger' | 'ghost'; icon?: IconName; disabled?: boolean; id?: string; type?: string; ariaLabel?: string } = {}
): HTMLButtonElement {
  const el = h('button', {
    class: opts.kind ? `btn ${opts.kind}` : 'btn',
    type: opts.type || 'button',
    disabled: opts.disabled,
    id: opts.id,
    'aria-label': opts.ariaLabel,
  });
  if (opts.icon) el.appendChild(icon(opts.icon));
  if (label) el.appendChild(h('span', { text: label }));
  el.addEventListener('click', onClick);
  return el;
}

/** Erro de cada campo, pela chave do formulário; some quando a pessoa escreve nele. */
export const fieldErrors: Record<string, string> = {};

/** Campo com rótulo; o valor vive em `store` para sobreviver a redesenhos. */
export function field(
  store: Record<string, string>,
  key: string,
  label: string,
  attrs: Record<string, string | boolean> = {},
  hint?: string,
  /** O erro diz o mesmo que a dica: enquanto ele aparece, ela fica escondida. */
  errorReplacesHint = false
): { el: HTMLElement; input: HTMLInputElement; hint: HTMLElement | null } {
  const id = 'f-' + key.replace(/\./g, '-');
  const input = h('input', { id, type: 'text', ...attrs });
  input.value = store[key] || '';
  const problem = fieldErrors[key];
  const message = problem ? h('p', { class: 'field-error', id: `${id}-error`, text: problem }) : null;
  const hintEl = hint ? h('p', { class: 'hint', id: `${id}-hint`, text: hint }) : null;
  if (problem) {
    input.setAttribute('aria-invalid', 'true');
    if (errorReplacesHint) hintEl?.setAttribute('hidden', '');
  }
  const described = [problem ? `${id}-error` : '', hintEl && !(problem && errorReplacesHint) ? `${id}-hint` : ''].filter(Boolean).join(' ');
  if (described) input.setAttribute('aria-describedby', described);
  input.addEventListener('input', () => {
    store[key] = input.value;
    if (!fieldErrors[key]) return;
    delete fieldErrors[key];
    input.removeAttribute('aria-invalid');
    hintEl?.removeAttribute('hidden');
    if (hintEl) input.setAttribute('aria-describedby', `${id}-hint`);
    else input.removeAttribute('aria-describedby');
    message?.remove();
  });
  const el = h(
    'div',
    { class: 'field' },
    h('label', { for: id, text: label }),
    input,
    message,
    hintEl
  );
  return { el, input, hint: hintEl };
}

export function selectField(
  store: Record<string, string>,
  key: string,
  label: string,
  options: { value: string; label: string }[],
  onChange?: () => void
): HTMLElement {
  if (!options.some((o) => o.value === store[key])) store[key] = options[0]?.value || '';
  const select = h(
    'select',
    { id: 'f-' + key.replace(/\./g, '-') },
    ...options.map((o) => h('option', { value: o.value, selected: o.value === store[key], text: o.label }))
  );
  select.addEventListener('change', () => {
    store[key] = select.value;
    onChange?.();
  });
  return h('div', { class: 'field' }, h('label', { for: 'f-' + key.replace(/\./g, '-'), text: label }), select);
}

/** Grupo de opções exclusivas (botões com `aria-pressed`). */
export function segmented(
  label: string,
  current: string,
  options: { value: string; label: string }[],
  onPick: (value: string) => void,
  idPrefix: string
): HTMLElement {
  return h(
    'div',
    { class: 'segmented', role: 'group', 'aria-label': label },
    ...options.map((o) => {
      const b = h('button', {
        type: 'button',
        id: `${idPrefix}-${o.value}`,
        'aria-pressed': o.value === current ? 'true' : 'false',
        text: o.label,
      });
      b.addEventListener('click', () => onPick(o.value));
      return b;
    })
  );
}

export function emptyState(mascotUrl: string, title: string, text: string, action?: HTMLElement | null): HTMLElement {
  return h(
    'div',
    { class: 'empty' },
    h('img', { src: mascotUrl, alt: '', width: 96, height: 96 }),
    h('h2', { text: title }),
    h('p', { class: 'muted', text }),
    action || null
  );
}

export function technicalDetails(rows: [string, string][]): HTMLElement {
  return h(
    'details',
    { class: 'tech' },
    h('summary', null, icon('chevron'), h('span', { text: t('common.tech') })),
    h('dl', null, ...rows.flatMap(([k, v]) => [h('dt', { text: k }), h('dd', { text: v })]))
  );
}

export interface ConfirmOptions {
  title: string;
  body: string;
  confirm: string;
  danger?: boolean;
}

type Asker = (opts: ConfirmOptions) => Promise<boolean>;
let asker: Asker | null = null;
export function setConfirmForTest(next: Asker | null): void {
  asker = next;
}

/** Confirmação em `<dialog>` modal: foco preso, Esc cancela e o foco inicial fica em "Cancelar". */
export function confirmDialog(opts: ConfirmOptions): Promise<boolean> {
  if (asker) return asker(opts);
  return new Promise((resolve) => {
    const dialog = h('dialog', { class: 'dialog', 'aria-labelledby': 'dlg-title', 'aria-describedby': 'dlg-body' });
    const done = (ok: boolean): void => {
      dialog.close();
      dialog.remove();
      resolve(ok);
    };
    const cancel = button(t('common.cancel'), () => done(false));
    const ok = button(opts.confirm, () => done(true), { kind: opts.danger ? 'danger' : 'primary' });
    dialog.append(
      h('h2', { id: 'dlg-title', text: opts.title }),
      h('p', { id: 'dlg-body', text: opts.body }),
      h('div', { class: 'actions end' }, cancel, ok)
    );
    dialog.addEventListener('cancel', (event) => {
      event.preventDefault();
      done(false);
    });
    document.body.appendChild(dialog);
    dialog.showModal();
    cancel.focus();
  });
}
