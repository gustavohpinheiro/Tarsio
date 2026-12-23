// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import './styles.css';
import pkg from '../package.json';
import { activeAnnouncements, parseAnnouncementsFile } from './announcements';
import { configuredRelayUrl, restorePanelSession, type WasmCore } from './api';
import { detectLang, setLang, t } from './i18n';
import { forgetSession, loadRememberedSession, purgeExpiredSession, rememberSupported } from './remember';
import { announceSignOut, onSignOutElsewhere } from './tabs';
import { errorText, go, rerender, resetSession, setBanner, setRefreshWasm, setRenderer, state, type Page } from './state';
import { button, h, icon, type IconName } from './ui';
import { accountView, privacyContent, publicPrivacyView } from './views/account';
import { authView, recoveryView } from './views/auth';
import { announcements, banner, brand, languagePicker, mascotUrl, pageHead } from './views/common';
import { listsView, profilesView, transferView } from './views/content';
import { historyView, tvsView } from './views/tvs';

export { setBanner, state };

if (typeof document !== 'undefined') setLang(detectLang());
setRenderer(() => void render());

let wasmPromise: Promise<WasmCore> | null = null;
let wasmReady: WasmCore | null = null;

export function setWasmForTest(w: WasmCore | null): void {
  wasmReady = w;
  wasmPromise = w ? Promise.resolve(w) : null;
}

async function getWasm(): Promise<WasmCore> {
  if (!wasmPromise) {
    wasmPromise = (async () => {
      const mod = await import('./wasm/iptv_wasm.js');
      await mod.default();
      return new mod.Engine() as unknown as WasmCore;
    })();
  }
  wasmReady = await wasmPromise;
  setRefreshWasm(wasmReady);
  return wasmReady;
}

const NAV: { page: Page; icon: IconName; key: string }[] = [
  { page: 'tvs', icon: 'tv', key: 'nav.tvs' },
  { page: 'lists', icon: 'lists', key: 'nav.lists' },
  { page: 'profiles', icon: 'profiles', key: 'nav.profiles' },
  { page: 'transfer', icon: 'transfer', key: 'nav.transfer' },
  { page: 'account', icon: 'account', key: 'nav.account' },
];

async function signOut(): Promise<void> {
  // A tela sai na hora, mesmo com uma ação em andamento; o que ela devolver é descartado.
  resetSession();
  state.banner = null;
  rerender();
  announceSignOut();
  try {
    await forgetSession();
  } catch (e) {
    setBanner('err', e);
    rerender();
  }
}

function splash(text: string): HTMLElement {
  return h(
    'div',
    { class: 'splash', role: 'status' },
    h('img', { src: mascotUrl, alt: '', width: 128, height: 128 }),
    h('span', { class: 'spinner', 'aria-hidden': 'true' }),
    h('p', { text })
  );
}

function appView(wasm: WasmCore): HTMLElement {
  const session = state.session!;
  const current = state.page === 'history' ? 'tvs' : state.page === 'privacy' ? 'account' : state.page;
  const views: Record<Page, () => HTMLElement> = {
    tvs: () => tvsView(wasm, session),
    lists: () => listsView(wasm, session),
    profiles: () => profilesView(wasm, session),
    transfer: () => transferView(wasm, session),
    account: () => accountView(wasm, session),
    history: () => historyView(wasm, session),
    privacy: () =>
      h('div', null, pageHead(t('privacy.title'), undefined, button(t('common.back'), () => go('account'), { icon: 'back' })), privacyContent()),
  };

  const nav = h(
    'nav',
    { class: 'nav', 'aria-label': t('nav.main') },
    ...NAV.map((item) => {
      const b = h(
        'button',
        { type: 'button', id: `nav-${item.page}`, class: 'nav-item', 'aria-current': item.page === current ? 'page' : null },
        icon(item.icon),
        h('span', { text: t(item.key) })
      );
      b.addEventListener('click', () => go(item.page));
      return b;
    })
  );
  const out = button(t('nav.signout'), () => void signOut(), { kind: 'ghost', icon: 'signout', id: 'signout', ariaLabel: t('nav.signout') });

  // a tela é montada antes do aviso: o que ela descobrir já aparece neste desenho
  const page = views[state.page]();

  return h(
    'div',
    { class: 'app' },
    h('header', { class: 'side' }, brand(), nav, h('div', { class: 'side-foot' }, languagePicker(), out)),
    h(
      'main',
      { class: 'content', 'aria-busy': state.busy ? 'true' : 'false' },
      announcements(),
      banner(),
      // `disabled` no conjunto trava todos os controles enquanto uma ação está em andamento.
      h('fieldset', { class: 'plain', disabled: Boolean(state.busy) }, page)
    )
  );
}

function view(wasm: WasmCore): HTMLElement {
  const relayUrl = configuredRelayUrl();
  if (state.pendingRecovery) return recoveryView();
  if (state.session) return appView(wasm);
  if (state.page === 'privacy') return publicPrivacyView();
  const el = authView(wasm, relayUrl);
  if (!relayUrl) el.appendChild(h('div', { class: 'banner err', text: t('app.no_relay') }));
  return el;
}

/** Aviso para leitores de tela: a região fica fora de `#app`, que é recriado a cada desenho. */
let lastAnnounced = '';
let shownError: object | null = null;
function announce(text: string): void {
  if (text === lastAnnounced) return;
  lastAnnounced = text;
  const live = document.getElementById('live');
  if (live) live.textContent = text;
}

function draw(root: HTMLElement, wasm: WasmCore): void {
  const focused = document.activeElement?.id;
  root.innerHTML = '';
  root.appendChild(view(wasm));
  // Antes de entrar, o andamento aparece dentro do próprio botão.
  if (state.busy && state.session) {
    root.appendChild(h('div', { class: 'working' }, h('span', { class: 'spinner', 'aria-hidden': 'true' }), h('span', { text: state.busy })));
  }
  const notice = state.banner;
  // o leitor de tela precisa saber que há uma ação ("Desfazer", "Tentar de novo")
  announce(state.busy || (notice?.action ? `${notice.text} ${notice.action.label}` : notice?.text) || '');
  if (focused) document.getElementById(focused)?.focus?.({ preventScroll: true });
  if (state.busy) return;
  if (state.banner?.focusAction) {
    state.banner.focusAction = false;
    // só se o botão que tinha o foco sumiu
    if (!focused || !document.getElementById(focused)) document.getElementById('banner-action')?.focus?.();
  }
  if (state.focusField) {
    const input = document.getElementById('f-' + state.focusField.replace(/\./g, '-'));
    state.focusField = null;
    input?.focus?.({ preventScroll: true });
    input?.scrollIntoView?.({ block: 'center' });
  } else if (state.focusId) {
    const target = document.getElementById(state.focusId);
    state.focusId = null;
    target?.focus?.();
  } else if (state.banner?.kind === 'err' && state.banner !== shownError) {
    // erro do servidor: a mensagem fica no topo e precisa ser vista
    shownError = state.banner;
    document.querySelector?.('.banner')?.scrollIntoView?.({ block: 'nearest' });
  }
}

export async function render(): Promise<void> {
  const root = document.getElementById('app');
  if (!root) return;
  if (!wasmReady) {
    root.innerHTML = '';
    root.appendChild(splash(t('app.loading')));
  }
  try {
    draw(root, await getWasm());
  } catch {
    root.innerHTML = '';
    root.appendChild(h('div', { class: 'splash', role: 'alert' }, h('p', { text: t('app.load_error') })));
  }
}

async function loadAnnouncements(): Promise<void> {
  try {
    const res = await fetch('./announcements.json', { cache: 'no-cache' });
    if (!res.ok) return;
    state.announcements = activeAnnouncements(parseAnnouncementsFile(await res.text()), Date.now(), pkg.version);
    if (state.announcements.length && wasmReady) rerender();
  } catch {
    /* sem avisos: o painel funciona igual */
  }
}

/** Reabre a sessão guardada por "Continuar conectado", se houver. */
export async function restoreRemembered(): Promise<void> {
  const relayUrl = configuredRelayUrl();
  state.rememberSupported = await rememberSupported();
  if (!state.rememberSupported || !relayUrl) return;
  const saved = await loadRememberedSession();
  if (!saved) return;
  const epoch = state.epoch;
  const root = document.getElementById('app');
  if (root) {
    root.innerHTML = '';
    root.appendChild(splash(t('app.restoring')));
  }
  try {
    const session = await restorePanelSession(await getWasm(), relayUrl, saved);
    if (state.epoch === epoch) state.session = session;
  } catch (e) {
    if (state.epoch !== epoch) return;
    // Senha trocada em outro lugar (ou conta apagada): o registro não serve mais.
    if (e instanceof Error && e.message === 'auth.invalid_cred') {
      await forgetSession().catch(() => undefined);
      state.banner = { kind: 'err', text: t('auth.session_ended') };
    } else {
      state.banner = { kind: 'err', text: errorText(e) };
    }
  }
}

/** Outra aba saiu (ou trocou a senha): esta também sai. */
export function followSignOut(): void {
  onSignOutElsewhere(() => {
    resetSession();
    state.banner = null;
    rerender();
  });
}

async function boot(): Promise<void> {
  followSignOut();
  // O registro de "continuar conectado" some ao vencer, mesmo com o painel aberto.
  setInterval(() => void purgeExpiredSession(), 60000);
  document.addEventListener('visibilitychange', () => void purgeExpiredSession());
  const live = h('div', { id: 'live', class: 'sr-only', 'aria-live': 'polite', role: 'status' });
  document.body.appendChild(live);
  await render();
  void loadAnnouncements();
  await restoreRemembered();
  await render();
}

if (typeof document !== 'undefined' && document.getElementById('app')) {
  void boot();
}
