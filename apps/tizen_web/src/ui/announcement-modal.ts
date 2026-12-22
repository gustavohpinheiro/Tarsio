// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { announcementText, type Announcement } from '../core/announcements';
import { h } from './dom';
import type { ModalHost } from './modal';
import { getLang, tr } from './strings';

/** Um aviso por vez, só texto, com um OK. Cima/baixo rolam um texto longo. */
export function showAnnouncement(modal: ModalHost, item: Announcement, onOk: () => void): void {
  const body = h('div', { class: 'news-body', text: announcementText(item.body, getLang()) });
  const ok = h('span', { class: 'btn primary focusable focus', text: tr('common.ok') });
  const el = h('div', { class: 'modal news-modal' }, h('h2', { text: announcementText(item.title, getLang()) }), body, h('div', { class: 'btns' }, ok));
  const close = () => { modal.closeTop(); onOk(); };
  ok.addEventListener('click', close);
  modal.show({ el, onKey: key => {
    if (key === 'ok' || key === 'back') close();
    else if (key === 'up' || key === 'down') body.scrollTop += key === 'up' ? -120 : 120;
    return true;
  } });
}
