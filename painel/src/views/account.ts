// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Conta (senha, código, dados, exclusão) e texto de privacidade. */

import {
  buildOwnDataExport,
  changePanelPassword,
  deleteAccountFromPanel,
  rotateRecoveryCodePanel,
  type PanelSession,
  type PasswordStrength,
  type WasmCore,
} from '../api';
import { t } from '../i18n';
import { forgetSession } from '../remember';
import { announceSignOut } from '../tabs';
import { confirmFor, go, invalid, rerender, resetSession, run, setBanner, state } from '../state';
import { button, field, h, icon } from '../ui';
import { strengthMeter } from './auth';
import { brand, languagePicker, pageHead } from './common';

export function accountView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const pw = field(state.form, 'acc.pw', t('account.new_pw'), { type: 'password', autocomplete: 'new-password' });
  const pw2 = field(state.form, 'acc.pw2', t('auth.password_confirm'), { type: 'password', autocomplete: 'new-password' });
  const change = h(
    'form',
    { class: 'card', novalidate: true },
    h('h2', { text: t('account.change_pw') }),
    pw.el,
    strengthMeter(wasm, pw.input, null),
    pw2.el,
    h('button', { type: 'submit', class: 'btn primary', id: 'change-pw', text: t('account.change_pw_btn') })
  );
  change.addEventListener('submit', (event) => {
    event.preventDefault();
    const value = state.form['acc.pw'] || '';
    const strength = value ? (JSON.parse(wasm.account_password_strength(value, session.username)) as PasswordStrength) : null;
    if (!value) return invalid('acc.pw', 'auth.field_missing');
    if (!strength?.accepted) return invalid('acc.pw', 'auth.weak');
    if (value !== state.form['acc.pw2']) return invalid('acc.pw2', 'auth.mismatch');
    void run(t('common.saving'), async () => {
      await changePanelPassword(wasm, session, value);
      announceSignOut(); // as outras abas estavam com a senha antiga
      // A senha já mudou: o formulário é limpo mesmo que o registro local não possa ser apagado.
      delete state.form['acc.pw'];
      delete state.form['acc.pw2'];
      await forgetSession().catch(() => {
        throw new Error('account.pw_changed_forget_failed');
      });
      return t('account.pw_changed');
    });
  });

  const rotate = button(t('account.rotate_btn'), () => {
    void confirmFor(session, { title: t('account.rotate_title'), body: t('account.rotate_body'), confirm: t('account.rotate_btn') }).then((ok) => {
      if (!ok) return;
      return run(t('common.saving'), async (alive) => {
        const res = await rotateRecoveryCodePanel(wasm, session);
        if (!alive()) return;
        state.form['rec.ack'] = '';
        state.pendingRecovery = { code: res.recoveryCode, session, remember: false };
        return t('account.rec_rotated');
      });
    });
  }, { id: 'rotate' });

  const exportData = button(t('account.export'), () => {
    const blob = new Blob([buildOwnDataExport(session)], { type: 'application/json' });
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    link.download = `tarsio-conta-${session.username}.json`;
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(link.href), 1500);
  }, { id: 'export' });

  const remove = button(t('account.delete_all'), () => {
    void confirmFor(session, {
      title: t('account.delete_title'),
      body: t('account.delete_confirm'),
      confirm: t('account.delete_all'),
      danger: true,
    }).then((ok) => {
      if (!ok) return;
      return run(t('common.saving'), async () => {
        await deleteAccountFromPanel(session);
        announceSignOut();
        resetSession();
        setBanner('ok', t('account.deleted'));
        await forgetSession().catch((e) => setBanner('err', e));
        rerender();
      });
    });
  }, { kind: 'danger', id: 'delete-account' });

  const card = (title: string, text: string, action: HTMLElement): HTMLElement =>
    h('section', { class: 'section' }, h('h2', { text: title }), h('p', { class: 'muted', text }), action);

  return h(
    'div',
    null,
    pageHead(t('account.heading'), t('account.signed_as', session.username), button(t('nav.privacy'), () => go('privacy'), { id: 'go-privacy' })),
    h(
      'div',
      { class: 'split even' },
      change,
      h(
        'div',
        { class: 'stack' },
        card(t('account.rotate'), t('account.rotate_hint'), rotate),
        card(t('account.data'), t('account.export_hint'), exportData),
        card(t('account.danger'), t('account.delete_hint'), remove)
      )
    )
  );
}

export function privacyContent(): HTMLElement {
  return h(
    'div',
    { class: 'card prose' },
    h('p', { text: t('privacy.p1') }),
    h('p', { text: t('privacy.p2') }),
    h('p', { text: t('privacy.p3') }),
    h('p', { text: t('privacy.undo') }),
    h('details', { class: 'tech' }, h('summary', null, icon('chevron'), h('span', { text: t('common.tech') })), h('p', { class: 'pre', text: t('privacy.details') }))
  );
}

/** Privacidade vista por quem ainda não entrou. */
export function publicPrivacyView(): HTMLElement {
  return h(
    'div',
    { class: 'welcome' },
    h('header', { class: 'welcome-top' }, brand(), languagePicker()),
    h(
      'main',
      { class: 'narrow' },
      pageHead(t('privacy.title'), undefined, button(t('common.back'), () => go('tvs'), { icon: 'back', id: 'privacy-back' })),
      privacyContent()
    )
  );
}
