// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Entrada, criação e recuperação de conta, e o código de recuperação. */

import QRCode from 'qrcode';
import {
  createAccountFromPanel,
  recoverPanelAccount,
  signInPanel,
  type PanelSession,
  type PasswordStrength,
  type WasmCore,
} from '../api';
import { t } from '../i18n';
import { forgetSession, rememberSession } from '../remember';
import { clearFieldErrors, go, invalid, rerender, run, setBanner, state, type AuthTab } from '../state';
import { busyLabel, button, field, h, segmented } from '../ui';
import { announcements, banner, brand, languagePicker, mascotUrl } from './common';

export function strengthMeter(wasm: WasmCore, pwInput: HTMLInputElement, userInput: HTMLInputElement | null): HTMLElement {
  const fill = h('div', { class: 'meter-fill' });
  const label = h('p', { class: 'hint', text: t('auth.rule_hint') });
  const update = (): void => {
    const pw = pwInput.value;
    if (!pw) {
      fill.className = 'meter-fill';
      label.textContent = t('auth.rule_hint');
      return;
    }
    const st = JSON.parse(wasm.account_password_strength(pw, userInput ? userInput.value : '')) as PasswordStrength;
    fill.className = `meter-fill s${Math.min(4, Math.max(1, st.score))}`;
    label.textContent = t('auth.strength', t('auth.level_' + st.level)) + (st.accepted ? '' : '. ' + t('auth.rule_hint'));
  };
  pwInput.addEventListener('input', update);
  userInput?.addEventListener('input', update);
  update();
  return h('div', { class: 'strength' }, h('div', { class: 'meter', 'aria-hidden': 'true' }, fill), label);
}

async function enter(session: PanelSession, remember: boolean, alive: () => boolean): Promise<void> {
  if (!alive()) return;
  // Sem marcar a caixa, um registro antigo precisa sumir; se não der, a pessoa entra, mas fica sabendo.
  let stuck: unknown = null;
  if (!remember) await forgetSession().catch((e) => (stuck = e));
  else await rememberSession(session).catch(() => undefined); // sem espaço ou modo privado: fica só na memória
  if (!alive()) return forgetSession();
  state.session = session;
  state.form = {};
  state.page = 'tvs';
  if (stuck) throw stuck;
}

function submit(wasm: WasmCore, relayUrl: string): void {
  const tab = state.authTab;
  const username = (state.form['auth.user'] || '').trim();
  const password = state.form['auth.pw'] || '';
  const code = (state.form['auth.code'] || '').trim();
  if (!relayUrl) return;
  if (tab === 'recover' && !code) return invalid('auth.code', 'auth.field_missing');
  if (!username) return invalid('auth.user', 'auth.field_missing');
  if (!password) return invalid('auth.pw', 'auth.field_missing');
  if (tab !== 'signin') {
    const strength = JSON.parse(wasm.account_password_strength(password, username)) as PasswordStrength;
    if (!strength.accepted) return invalid('auth.pw', 'auth.weak');
    if (password !== (state.form['auth.pw2'] || '')) return invalid('auth.pw2', 'auth.mismatch');
  }
  const remember = state.rememberSupported && state.remember;
  void run(t(`auth.working_${tab}`), async (alive) => {
    try {
      if (tab === 'create') {
        const created = await createAccountFromPanel(wasm, relayUrl, username, password);
        if (alive()) state.pendingRecovery = { code: created.recoveryCode, session: created.session, remember };
      } else if (tab === 'signin') {
        await enter(await signInPanel(wasm, relayUrl, username, password), remember, alive);
      } else {
        await forgetSession().catch(() => undefined); // o registro antigo já não vale depois da recuperação
        await enter(await recoverPanelAccount(wasm, relayUrl, code, username, password), remember, alive);
      }
    } catch (e) {
      // Na recuperação, "conta não encontrada" significa código errado.
      if (tab === 'recover' && e instanceof Error && !e.message.startsWith('account.') && e.message !== 'auth.rate_limit') {
        if (alive()) invalid('auth.code', 'auth.bad_code');
        return;
      }
      if (tab === 'signin' && e instanceof Error && e.message === 'auth.invalid_cred') {
        if (alive()) invalid('auth.pw', 'auth.invalid_cred');
        return;
      }
      throw e;
    }
  });
}

function authForm(wasm: WasmCore, relayUrl: string): HTMLElement {
  const tab = state.authTab;
  const pick = (value: string): void => {
    state.authTab = value as AuthTab;
    state.banner = null;
    clearFieldErrors();
    delete state.form['auth.pw'];
    delete state.form['auth.pw2'];
    rerender();
  };

  const code =
    tab === 'recover'
      ? field(state.form, 'auth.code', t('auth.recovery_code'), {
          autocomplete: 'off',
          autocapitalize: 'characters',
          spellcheck: 'false',
          placeholder: 'XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX',
        })
      : null;
  const user = field(state.form, 'auth.user', t('auth.username'), { autocomplete: 'username', autocapitalize: 'off', spellcheck: 'false' });
  const pw = field(state.form, 'auth.pw', tab === 'recover' ? t('account.new_pw') : t('auth.password'), {
    type: 'password',
    autocomplete: tab === 'signin' ? 'current-password' : 'new-password',
  });
  const pw2 = tab !== 'signin' ? field(state.form, 'auth.pw2', t('auth.password_confirm'), { type: 'password', autocomplete: 'new-password' }) : null;

  const remember = state.rememberSupported ? rememberBox() : null;

  const link =
    tab === 'signin'
      ? button(t('auth.recover_link'), () => pick('recover'), { kind: 'ghost', id: 'go-recover' })
      : tab === 'recover'
        ? button(t('auth.back'), () => pick('signin'), { kind: 'ghost', id: 'go-signin' })
        : null;

  const form = h(
    'form',
    { class: 'card auth-card', novalidate: true, 'aria-busy': state.busy ? 'true' : 'false' },
    tab === 'recover'
      ? h('div', null, h('h2', { text: t('auth.recover') }), h('p', { class: 'muted', text: t('auth.recover_text') }))
      : segmented(
          t('auth.signin') + ' / ' + t('auth.create'),
          tab,
          [
            { value: 'signin', label: t('auth.signin') },
            { value: 'create', label: t('auth.create') },
          ],
          pick,
          'auth'
        ),
    code?.el,
    user.el,
    pw.el,
    tab !== 'signin' ? strengthMeter(wasm, pw.input, user.input) : null,
    pw2?.el,
    remember,
    h(
      'button',
      { type: 'submit', id: 'auth-submit', class: 'btn primary wide', disabled: !relayUrl },
      ...(state.busy ? busyLabel(state.busy) : [t(`auth.${tab}`)])
    ),
    link
  );
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    submit(wasm, relayUrl);
  });
  return h('fieldset', { class: 'plain', disabled: Boolean(state.busy) }, form);
}

function rememberBox(): HTMLElement {
  const box = h('input', { type: 'checkbox', id: 'remember', 'aria-describedby': 'remember-warn' });
  box.checked = state.remember;
  box.addEventListener('change', () => {
    state.remember = box.checked;
  });
  return h(
    'div',
    { class: 'check-block' },
    h('label', { class: 'check', for: 'remember' }, box, h('span', { text: t('auth.remember') })),
    h('p', { class: 'hint', id: 'remember-warn', text: t('auth.remember_warn') })
  );
}

export function authView(wasm: WasmCore, relayUrl: string): HTMLElement {
  return h(
    'div',
    { class: 'welcome' },
    h('header', { class: 'welcome-top' }, brand(), languagePicker()),
    h(
      'main',
      { class: 'welcome-main' },
      h(
        'section',
        { class: 'hero' },
        h('img', { class: 'hero-mascot', src: mascotUrl, alt: '', width: 208, height: 208 }),
        h('h1', { id: 'page-title', tabindex: '-1', text: t('hero.title') }),
        h('p', { class: 'lead', text: t('hero.text') }),
        h(
          'p',
          { class: 'trust' },
          h('span', { text: t('hero.encrypted') }),
          button(t('nav.privacy'), () => go('privacy'), { kind: 'ghost', id: 'go-privacy' })
        )
      ),
      h('div', { class: 'auth-column' }, announcements(), banner(), authForm(wasm, relayUrl))
    )
  );
}

export function recoveryView(): HTMLElement {
  const pending = state.pendingRecovery!;
  const qr = h('img', { class: 'qr', alt: 'QR', width: 200, height: 200 });
  void Promise.resolve(QRCode.toDataURL(pending.code, { width: 400, margin: 2 }))
    .then((url) => qr.setAttribute('src', url))
    .catch(() => undefined);
  const ack = h('input', { type: 'checkbox', id: 'ack' });
  ack.checked = state.form['rec.ack'] === '1';
  const done = button(t('recovery.enter'), () => {
    const { session, remember } = pending;
    state.pendingRecovery = null;
    if (state.session) {
      state.banner = null;
      rerender();
      return;
    }
    void run(t('common.loading'), (alive) => enter(session, remember, alive));
  }, { kind: 'primary', id: 'rec-continue', disabled: !ack.checked });
  done.className = 'btn primary wide';
  const needAck = h('p', { class: 'hint', id: 'rec-need-ack', text: t('recovery.need_ack') });
  if (ack.checked) needAck.setAttribute('hidden', '');
  if (state.busy) {
    done.disabled = true;
    done.innerHTML = '';
    for (const part of busyLabel(state.busy)) done.appendChild(part);
  }
  ack.addEventListener('change', () => {
    state.form['rec.ack'] = ack.checked ? '1' : '';
    done.disabled = !ack.checked;
    if (ack.checked) needAck.setAttribute('hidden', '');
    else needAck.removeAttribute('hidden');
    card.className = ack.checked ? 'card recovery acked' : 'card recovery';
  });
  const copy = button(t('recovery.copy'), () => {
    void (async () => {
      try {
        if (!navigator.clipboard) throw new Error('unsupported');
        await navigator.clipboard.writeText(pending.code);
        setBanner('ok', t('recovery.copied'));
      } catch {
        setBanner('err', new Error('recovery.copy_failed'));
      }
      rerender();
    })();
  }, { id: 'rec-copy' });
  const download = button(t('recovery.download'), () => {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([pending.code + '\n'], { type: 'text/plain' }));
    link.download = 'tarsio-codigo-de-recuperacao.txt';
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(link.href), 1500);
  }, { id: 'rec-download' });
  const card = h(
    'div',
    { class: ack.checked ? 'card recovery acked' : 'card recovery' },
    h('h1', { id: 'page-title', tabindex: '-1', text: t('recovery.title') }),
    h('p', { class: 'warn-text', text: t('recovery.warn') }),
    h('p', { class: 'code', text: pending.code }),
    h('div', { class: 'actions rec-actions' }, copy, download),
    qr,
    h('label', { class: 'check', for: 'ack' }, ack, h('span', { text: t('recovery.ack') })),
    done,
    needAck
  );
  return h(
    'div',
    { class: 'welcome' },
    h('header', { class: 'welcome-top' }, brand(), languagePicker()),
    h(
      'main',
      { class: 'narrow' },
      banner(),
      card
    )
  );
}
