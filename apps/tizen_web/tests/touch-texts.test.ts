// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Textos de celular e tablet: sem controle remoto. */
import { afterEach, describe, expect, it } from 'vitest';
import { hasKey, overrideStrings, setLang, tr } from '../src/ui/strings';
import { TOUCH_STRINGS } from '../src/ui/touch-strings';

afterEach(() => { overrideStrings({}); setLang('pt-BR'); });

describe('textos de toque', () => {
  it('só trocam textos que existem', () => {
    for (const key of Object.keys(TOUCH_STRINGS)) expect(hasKey(key), key).toBe(true);
  });
  it('não falam em OK nem em teclas coloridas, nos três idiomas', () => {
    const remote = /\bOK\b|Amarelo|Vermelho|Azul|Verde|Yellow|\bRed\b|Blue|Green|Amarillo|Rojo|▲|▼|◀|▶/i;
    for (const [key, row] of Object.entries(TOUCH_STRINGS)) for (const text of row) expect(text, key).not.toMatch(remote);
  });
  it('valem quando instalados', () => {
    overrideStrings(TOUCH_STRINGS);
    setLang('pt-BR');
    expect(tr('home.hint')).toBe('Toque num título para abrir');
    setLang('en');
    expect(tr('live.press_ok')).toContain('Tap a channel');
  });
  it('na primeira abertura, conta e pareamento não mandam ler o QR com o celular nem citam TV', () => {
    const required = [
      'first.subtitle', 'first.type', 'first.phone', 'first.step1', 'first.step2', 'first.step3',
      'first.qr_step1', 'first.qr_step2', 'first.qr_step3', 'first.waiting', 'first.received', 'first.failed_hint',
      'relay.pair', 'relay.scan', 'relay.device', 'relay.source',
      'account.via_phone', 'account.via_phone_sub', 'account.awaiting_tv', 'account.conflict_discarded',
      'account.phone_received', 'account.device_placeholder', 'account.tizen_storage_hint', 'cloud_backup.restore_hint',
      'detail.trailer_no_youtube', 'subtitle.tv_limit', 'err.dns_tv', 'set.dns_tv_help1', 'set.dns_tv_help2', 'audio.none_help',
    ];
    for (const k of required) expect(TOUCH_STRINGS[k], k).toBeDefined();
    for (const k of required) {
      for (const text of TOUCH_STRINGS[k]) {
        expect(text, `${k}: ${text}`).not.toMatch(/\bTV\b|living room|salão|salón|\bcelular\b|\bphone\b|\bmóvil\b|\bteléfono\b/i);
      }
    }
  });
});
