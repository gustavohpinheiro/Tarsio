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
import { go, rerender, run, setBanner, state, type AuthTab } from '../state';
import { button, field, h, icon, segmented } from '../ui';
import { banner, brand, languagePicker, mascotUrl } from './common';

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

async function enter(session: PanelSession): Promise<void> {
  state.session = session;
  state.form = {};
  state.page = 'tvs';
}

function submit(wasm: WasmCore, relayUrl: string): void {
  const tab = state.authTab;
  const username = (state.form['auth.user'] || '').trim();
  const password = state.form['auth.pw'] || '';
  const code = (state.form['auth.code'] || '').trim();
  const fail = (key: string): void => {
    setBanner('err', new Error(key));
    rerender();
  };
  if (!relayUrl) return;
  if (!username || !password || (tab === 'recover' && !code)) return fail('auth.missing');
  if (tab !== 'signin') {
    if (password !== (state.form['auth.pw2'] || '')) return fail('auth.mismatch');
    const strength = JSON.parse(wasm.account_password_strength(password, username)) as PasswordStrength;
    if (!strength.accepted) return fail('auth.weak');
  }
  void run(t(`auth.working_${tab}`), async () => {
    try {
      if (tab === 'create') {
        const created = await createAccountFromPanel(wasm, relayUrl, username, password);
        state.pendingRecovery = { code: created.recoveryCode, session: created.session };
      } else if (tab === 'signin') {
        await enter(await signInPanel(wasm, relayUrl, username, password));
      } else {
        await enter(await recoverPanelAccount(wasm, relayUrl, code, username, password));
      }
    } catch (e) {
      // Na recuperação, "conta não encontrada" significa código errado.
      if (tab === 'recover' && e instanceof Error && !e.message.startsWith('account.') && e.message !== 'auth.rate_limit') {
        throw new Error('auth.bad_code');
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
    h('button', { type: 'submit', id: 'auth-submit', class: 'btn primary wide', disabled: !relayUrl, text: t(`auth.${tab}`) }),
    link
  );
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    submit(wasm, relayUrl);
  });
  return h('fieldset', { class: 'plain', disabled: Boolean(state.busy) }, form);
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
        h('img', { class: 'hero-mascot', src: mascotUrl, alt: '', width: 160, height: 160 }),
        h('h1', { id: 'page-title', tabindex: '-1', text: t('hero.title') }),
        h('p', { class: 'lead', text: t('hero.text') }),
        h(
          'ul',
          { class: 'points' },
          ...[1, 2, 3].map((n) => h('li', null, icon('check'), h('span', { text: t(`hero.point${n}`) })))
        )
      ),
      h('div', { class: 'auth-column' }, banner(), authForm(wasm, relayUrl))
    ),
    h('footer', { class: 'welcome-foot' }, button(t('nav.privacy'), () => go('privacy'), { kind: 'ghost', id: 'go-privacy' }))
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
    const { session } = pending;
    state.pendingRecovery = null;
    if (state.session) {
      state.banner = null;
      rerender();
      return;
    }
    void run(t('common.loading'), () => enter(session));
  }, { kind: 'primary', id: 'rec-continue', disabled: !ack.checked });
  done.className = 'btn primary wide';
  ack.addEventListener('change', () => {
    state.form['rec.ack'] = ack.checked ? '1' : '';
    done.disabled = !ack.checked;
  });
  const copy = button(t('recovery.copy'), () => {
    void navigator.clipboard?.writeText(pending.code).then(() => {
      setBanner('ok', t('recovery.copied'));
      rerender();
    });
  });
  return h(
    'div',
    { class: 'welcome' },
    h('header', { class: 'welcome-top' }, brand(), languagePicker()),
    h(
      'main',
      { class: 'narrow' },
      banner(),
      h(
        'div',
        { class: 'card recovery' },
        h('h1', { id: 'page-title', tabindex: '-1', text: t('recovery.title') }),
        h('p', { class: 'warn-text', text: t('recovery.warn') }),
        h('p', { class: 'code', text: pending.code }),
        copy,
        qr,
        h('label', { class: 'check', for: 'ack' }, ack, h('span', { text: t('recovery.ack') })),
        done
      )
    )
  );
}
