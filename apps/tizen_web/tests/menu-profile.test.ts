// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, expect, it, vi } from 'vitest';
import { MainScreen, MENU } from '../src/ui/shell';
import type { Ctx } from '../src/ui/ctx';

class Element {
  className = ''; textContent = ''; innerHTML = ''; style = {}; src = ''; alt = ''; children: Element[] = [];
  classList = { toggle: vi.fn() };
  appendChild(child: Element) { this.children.push(child); return child; }
  addEventListener() {} setAttribute() {} querySelector() { return null; }
}
class Screen extends MainScreen { protected contentKey() { return false; } }
afterEach(() => vi.unstubAllGlobals());
it('abre o seletor pelo menu e apresenta o novo avatar após a seleção', () => {
  vi.stubGlobal('document', { createElement: () => new Element(), createTextNode: (text: string) => text });
  let active = 'a';
  const profiles = [{ id: 'a', name: 'Ana', has_pin: false, avatar: { gallery: 1 } }, { id: 'b', name: 'Bia', has_pin: true, avatar: { gallery: 2 } }];
  const ctx = { core: { raw: { profiles: () => JSON.stringify({ active, profiles }) } }, modal: { choose: (_title: string, _options: unknown, select: (id: string) => void) => select('b') }, selectProfile: (id: string) => { active = id; } } as unknown as Ctx;
  const first = new Screen(ctx, 'home', true);
  for (let i = 0; i < MENU.length; i++) first.onKey('down');
  first.onKey('ok');
  const second = new Screen(ctx, 'home');
  const menu = (second.el as unknown as Element).children[0];
  const profile = menu.children[menu.children.length - 1];
  expect(profile.children[0].children[0].src).toContain('avatars/02.svg');
  expect(profile.children[1].textContent).toBe('Bia');
});
