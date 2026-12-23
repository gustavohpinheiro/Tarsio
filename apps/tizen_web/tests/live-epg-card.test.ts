// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, expect, it, vi } from 'vitest';

vi.mock('../src/ui/dom', async (load) => ({
  ...(await load<object>()),
  h: (_tag: string, props: { class?: string; text?: string } = {}, ...children: unknown[]) => ({ cls: props.class ?? '', textContent: props.text ?? '', children }),
  clear: (box: { children: unknown[] }) => { box.children.length = 0; },
}));

import { LiveScreen } from '../src/ui/screens/live';
import { setLang } from '../src/ui/strings';

beforeEach(() => setLang('pt-BR'));
afterEach(() => vi.restoreAllMocks());

it('a prévia mostra agora e a seguir, e o vínculo do canal fica para o diálogo', () => {
  const children: { cls: string; textContent: string }[] = [];
  const screen = Object.create(LiveScreen.prototype) as any;
  Object.assign(screen, {
    epgBox: { children, appendChild: (node: any) => children.push(node) },
    epgPickBtn: { cls: 'pick', textContent: 'Escolher programação' },
    focused: () => ({ id: 'a', name: 'Canal' }),
    nowNextOf: () => ({ now: { t: 'Jornal', s: 0, e: 3600, p: 0.5 }, next: { t: 'Filme', s: 3600, e: 7200 } }),
    ctx: { epg: { channelBinding: () => ({ manual: false, rule: 'id', epg_id: 'x', epg_display_name: 'Canal HD', source_name: '' }) } },
  });
  screen.updateSide();
  expect(children.map((n) => n.cls)).toEqual(['epg-label', 'epg-title', 'epg-time', 'mini-progress epg-progress', 'epg-label epg-next-label', 'epg-next', 'pick']);
  expect(screen.bindingText({ id: 'a' })).toContain('Canal HD');
});
