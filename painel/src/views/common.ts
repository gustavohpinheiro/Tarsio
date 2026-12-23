// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import mascotUrl from '../../../apps/tizen_web/src/assets/brand/mascot.png';
import { announcementText } from '../announcements';
import type { AccountDevice } from '../api';
import { chooseLang, getLang, t, type Lang } from '../i18n';
import { rerender, state } from '../state';
import { button, emptyState, h, icon, segmented } from '../ui';

export { mascotUrl };

export function brand(): HTMLElement {
  return h(
    'div',
    { class: 'brand' },
    h('img', { src: mascotUrl, alt: '', width: 56, height: 56 }),
    h('span', { class: 'brand-words' }, h('strong', { text: 'TARSIO' }), h('small', { text: t('app.tagline') }))
  );
}

export function languagePicker(): HTMLElement {
  const select = h(
    'select',
    { id: 'lang', class: 'lang', 'aria-label': t('app.lang') },
    ...(
      [
        ['pt', 'Português'],
        ['en', 'English'],
        ['es', 'Español'],
      ] as [Lang, string][]
    ).map(([value, label]) => h('option', { value, selected: value === getLang(), text: label }))
  );
  select.addEventListener('change', () => {
    chooseLang(select.value as Lang);
    state.banner = null;
    rerender();
  });
  return select;
}

export function announcements(): HTMLElement | null {
  if (state.announcements.length === 0) return null;
  return h(
    'section',
    { class: 'notices', 'aria-label': t('app.notices') },
    ...state.announcements.map((a) => {
      const text = announcementText(a, getLang());
      return h(
        'article',
        { class: `notice ${a.level}` },
        icon(a.level === 'important' ? 'alert' : 'info'),
        h('div', null, h('strong', { text: text.title }), h('p', { text: text.body }))
      );
    })
  );
}

export function banner(): HTMLElement | null {
  if (!state.banner) return null;
  const close = h('button', { type: 'button', class: 'banner-close', 'aria-label': t('common.close') }, icon('close'));
  close.addEventListener('click', () => {
    state.banner = null;
    rerender();
  });
  const { kind, text, action, toast, hold } = state.banner;
  const el = h(
    'div',
    { class: toast ? `banner ${kind} toast` : `banner ${kind}` },
    icon(kind === 'ok' ? 'check' : 'alert'),
    h('span', { class: 'banner-text', text }),
    action ? button(action.label, action.run, { id: 'banner-action' }) : null,
    close
  );
  if (hold) {
    // O ponteiro pode não estar mais sobre o aviso redesenhado; se estiver, o navegador avisa de novo.
    hold('pointer', false);
    el.addEventListener('focusin', () => hold('focus', true));
    el.addEventListener('focusout', () => hold('focus', false));
    el.addEventListener('pointerenter', () => hold('pointer', true));
    el.addEventListener('pointerleave', () => hold('pointer', false));
  }
  return el;
}

export function pageHead(title: string, sub?: string, action?: HTMLElement | null): HTMLElement {
  return h(
    'div',
    { class: 'page-head' },
    h('div', null, h('h1', { id: 'page-title', tabindex: '-1', text: title }), sub ? h('p', { class: 'muted', text: sub }) : null),
    action || null
  );
}

export function selectedTv(): AccountDevice | null {
  const devices = state.session?.index.devices || [];
  const found = devices.find((d) => d.id === state.selectedTvId) || devices[0] || null;
  if (found) state.selectedTvId = found.id;
  return found;
}

export function tvPicker(): HTMLElement {
  const devices = state.session?.index.devices || [];
  // Com uma TV só não há o que escolher.
  if (devices.length === 1) return h('p', { class: 'muted tv-single', text: t('tv.single', devices[0].name) });
  return segmented(
    t('tv.choose'),
    state.selectedTvId,
    devices.map((d) => ({ value: d.id, label: d.name })),
    (id) => {
      state.selectedTvId = id;
      state.banner = null;
      rerender();
    },
    'pick'
  );
}

export function noTv(action: HTMLElement): HTMLElement {
  return emptyState(mascotUrl, t('tv.empty_title'), t('tv.need_first'), action);
}
