// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Cartões das TVs, "Adicionar TV" e versões anteriores. */

import {
  addTvDevice,
  fetchDrawerHistory,
  fetchDrawerVersion,
  isUnreadable,
  refreshPanelSession,
  removeTvDevice,
  restoreDrawerHistoryVersion,
  type AccountDevice,
  type DrawerPayload,
  type PanelSession,
  type WasmCore,
} from '../api';
import { getLang, t } from '../i18n';
import { confirmFor, errorText, formatDate, go, invalid, rerender, run, setBanner, state } from '../state';
import { button, emptyState, field, h, icon, technicalDetails } from '../ui';
import { mascotUrl, pageHead, selectedTv } from './common';

/** Sincronização até há este tempo conta como recente (ponto verde). */
const RECENT_SYNC_SECONDS = 3600;

/** "Sincronizada há 2 dias", no idioma do painel. */
export function syncedAgo(at: number, now = Math.floor(Date.now() / 1000)): string {
  const seconds = Math.max(0, now - at);
  const [value, unit]: [number, Intl.RelativeTimeFormatUnit] =
    seconds < 60 ? [0, 'second'] : seconds < 3600 ? [seconds / 60, 'minute'] : seconds < 86400 ? [seconds / 3600, 'hour'] : [seconds / 86400, 'day'];
  return t('tv.synced', new Intl.RelativeTimeFormat(getLang(), { numeric: seconds < 60 ? 'auto' : 'always' }).format(-Math.floor(value), unit));
}

const count = (n: number, key: string): string => (n === 1 ? t(`${key}_one`) : t(key, n));

function openTv(id: string, page: 'lists' | 'profiles'): void {
  state.selectedTvId = id;
  go(page);
}

export function openHistory(wasm: WasmCore, session: PanelSession, id: string): void {
  state.selectedTvId = id;
  state.history = { items: [], loading: true };
  go('history');
  void fetchDrawerHistory(session, id)
    .then((items) => {
      state.history = { items, loading: false };
    })
    .catch((e) => {
      state.history = { items: [], loading: false };
      setBanner('err', e);
    })
    .then(rerender);
}

function tvCard(wasm: WasmCore, session: PanelSession, dev: AccountDevice): HTMLElement {
  const drawer = session.drawers[dev.id];
  const payload = drawer?.payload;
  const waiting = dev.last_sync_at === 0;
  const updated = Math.max(drawer?.updated_at || 0, dev.last_sync_at || 0);
  const lists = payload?.config.sources.length || 0;
  const profiles = payload?.profiles.length || 0;
  const unreadable = isUnreadable(session, dev.id);

  const remove = async (): Promise<void> => {
    const ok = await confirmFor(session, {
      title: t('tv.remove_confirm_title', dev.name),
      body: t('tv.remove_confirm'),
      confirm: t('tv.remove'),
      danger: true,
    });
    if (!ok) return;
    await run(t('common.saving'), async () => {
      await removeTvDevice(wasm, session, dev.id);
      return t('tv.removed', dev.name);
    });
  };

  return h(
    'article',
    { class: 'tv', 'aria-label': dev.name },
    h(
      'div',
      { class: 'tv-info' },
      h('div', { class: 'tv-title' }, h('h2', { text: dev.name }), h('span', {
        class: waiting ? 'status wait' : Date.now() / 1000 - dev.last_sync_at <= RECENT_SYNC_SECONDS ? 'status' : 'status old',
        text: waiting ? t('tv.waiting') : syncedAgo(dev.last_sync_at),
      })),
      h('p', { text: unreadable ? t('tv.unreadable') : `${count(lists, 'tv.counts_lists')} · ${count(profiles, 'tv.counts_profiles')}` }),
      h('p', { class: 'muted small', text: waiting ? t('tv.not_linked') : t('tv.updated', formatDate(updated)) })
    ),
    h(
      'div',
      { class: 'tv-actions' },
      // Uma TV sem lista tem como próximo passo cadastrar a primeira.
      lists === 0 && !unreadable
        ? button(t('list.add'), () => openTv(dev.id, 'lists'), { icon: 'plus', id: `lists-${dev.id}` })
        : button(t('tv.manage_lists'), () => openTv(dev.id, 'lists'), { icon: 'lists', id: `lists-${dev.id}` }),
      button(t('tv.manage_profiles'), () => openTv(dev.id, 'profiles'), { icon: 'profiles', id: `profiles-${dev.id}` })
    ),
    waiting
      ? h(
          'div',
          { class: 'steps' },
          h('h3', { text: t('tv.steps_title') }),
          h('ol', null, h('li', { text: t('tv.step1') }), h('li', { text: t('tv.step2') }), h('li', { text: t('tv.step3', dev.name) }))
        )
      : null,
    h(
      'details',
      { class: 'tech tv-more' },
      h('summary', null, icon('chevron'), h('span', { text: t('tv.more') })),
      h(
        'div',
        { class: 'tv-more-items' },
        button(t('tv.history'), () => openHistory(wasm, session, dev.id), { kind: 'ghost', icon: 'history', id: `history-${dev.id}` }),
        button(t('tv.remove'), () => void remove(), { kind: 'ghost', icon: 'trash', id: `remove-${dev.id}` }),
        technicalDetails([
          [t('tv.tech_id'), dev.id],
          [t('tv.tech_version'), String(drawer?.version || 0)],
          [t('tv.tech_clock'), String(drawer?.logical_clock || 0)],
          [t('tv.tech_created'), formatDate(dev.created_at)],
        ])
      )
    )
  );
}

function addTvForm(wasm: WasmCore, session: PanelSession): HTMLElement {
  const name = field(state.form, 'tv.name', t('tv.name'), { placeholder: t('tv.name_placeholder'), maxlength: '40', autocomplete: 'off' }, t('tv.add_hint'));
  const form = h(
    'form',
    { class: 'card add-tv', novalidate: true },
    h('h2', { text: t('tv.add_title') }),
    name.el,
    h(
      'div',
      { class: 'actions' },
      h('button', { type: 'submit', class: 'btn primary', text: t('tv.create') }),
      button(t('common.cancel'), () => {
        state.addingTv = false;
        delete state.form['tv.name'];
        rerender();
        document.getElementById('add-tv')?.focus?.();
      })
    )
  );
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const value = (state.form['tv.name'] || '').trim();
    void run(t('common.saving'), async (alive) => {
      let device: AccountDevice;
      try {
        device = await addTvDevice(wasm, session, value);
      } catch (e) {
        if (!(e instanceof Error) || !/^tv\.name_(required|taken)$/.test(e.message)) throw e;
        if (alive()) invalid('tv.name', e.message);
        return;
      }
      state.addingTv = false;
      state.selectedTvId = device.id;
      delete state.form['tv.name'];
      return t('tv.added', device.name);
    });
  });
  return form;
}

export function tvsView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const startAdding = (): void => {
    state.addingTv = true;
    state.banner = null;
    rerender();
    document.getElementById('f-tv-name')?.focus?.();
  };
  const devices = session.index.devices;
  const reload = (): void => {
    void run(t('common.loading'), async (alive) => {
      try {
        await refreshPanelSession(wasm, session);
      } catch (e) {
        if (!alive()) return;
        const known = errorText(e);
        state.banner = {
          kind: 'err',
          text: known === t('err.generic') ? t('tv.refresh_failed') : known,
          action: { label: t('common.retry'), run: reload },
        };
        return;
      }
      return t('common.updated');
    });
  };
  const refresh = button(t('common.refresh'), reload, { icon: 'refresh', id: 'refresh' });
  // Com o formulário aberto, a ação principal é a dele.
  const add = button(t('tv.add'), startAdding, { kind: state.addingTv ? undefined : 'primary', icon: 'plus', id: 'add-tv' });
  return h(
    'div',
    null,
    pageHead(t('tv.heading'), t('tv.sub'), h('div', { class: 'actions' }, refresh, devices.length && !state.addingTv ? add : null)),
    state.addingTv ? addTvForm(wasm, session) : null,
    devices.length === 0
      ? state.addingTv
        ? null
        : emptyState(mascotUrl, t('tv.empty_title'), t('tv.empty'), add)
      : h('div', { class: 'tv-list' }, ...devices.map((d) => tvCard(wasm, session, d)))
  );
}

/** "2 listas · 2 perfis · 14 favoritos" */
export function summaryOf(payload: DrawerPayload | null | undefined): string {
  const profiles = payload?.profiles || [];
  const favorites = profiles.reduce((sum, p) => sum + p.favorites.length, 0);
  return [
    count(payload?.config.sources.length || 0, 'tv.counts_lists'),
    count(profiles.length, 'tv.counts_profiles'),
    count(favorites, 'profile.favorites'),
  ].join(' · ');
}

/** A versão escolhida é baixada para mostrar o que há nela antes de confirmar. */
async function restoreVersion(wasm: WasmCore, session: PanelSession, dev: AccountDevice, historyId: number, when: string): Promise<void> {
  let version: DrawerPayload | undefined;
  await run(t('common.loading'), async () => {
    version = await fetchDrawerVersion(wasm, session, dev.id, historyId);
  });
  const loaded = version;
  if (!loaded || state.session !== session) return;
  const ok = await confirmFor(session, {
    title: t('history.restore_title', when),
    body: `${t('history.has', summaryOf(loaded))}\n${t('history.now', summaryOf(session.drawers[dev.id]?.payload))}\n\n${t('history.restore_body')}`,
    confirm: t('history.restore'),
  });
  if (!ok) return;
  await run(t('common.saving'), async () => {
    await restoreDrawerHistoryVersion(wasm, session, dev.id, historyId, loaded);
    state.history = { items: await fetchDrawerHistory(session, dev.id), loading: false };
    return t('history.restored');
  });
}

export function historyView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const dev = selectedTv();
  const back = button(t('common.back'), () => go('tvs'), { icon: 'back', id: 'history-back' });
  if (!dev) return h('div', null, back);
  const { items, loading } = state.history;
  return h(
    'div',
    null,
    pageHead(t('history.heading', dev.name), t('history.sub'), back),
    loading
      ? h('p', { class: 'loading-line', text: t('common.loading') })
      : items.length === 0
        ? emptyState(mascotUrl, t('history.empty_title'), t('history.empty'))
        : h(
            'ul',
            { class: 'rows' },
            ...items.map((item) => {
              const when = formatDate(item.replaced_at);
              return h(
                'li',
                { class: 'row-item' },
                h('div', { class: 'row-main' }, h('strong', { text: t('history.item', when) })),
                button(t('history.restore'), () => void restoreVersion(wasm, session, dev, item.id, when),
                { id: `restore-${item.id}` })
              );
            })
          )
  );
}
