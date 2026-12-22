// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { OnboardingScreen } from '../src/ui/screens/onboarding';
import { setLang } from '../src/ui/strings';
import type { Ctx } from '../src/ui/ctx';

vi.mock('qrcode', () => ({ default: { toDataURL: async () => 'data:qr' } }));

class Node_ {
  children: Node_[] = [];
  className = ''; textContent = ''; innerHTML = ''; style: Record<string, string> = {}; attributes: Record<string, string> = {};
  classList = { toggle() {}, add() {}, remove() {} };
  get firstChild(): Node_ | null { return this.children[0] ?? null; }
  appendChild(c: Node_) { this.children.push(c); return c; }
  removeChild(c: Node_) { this.children = this.children.filter(x => x !== c); return c; }
  addEventListener() {}
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  all(): Node_[] { return [this as Node_].concat(...this.children.map(c => c.all())); }
}

function setup(over: { relay?: boolean; child?: boolean; fail?: boolean; sources?: number } = {}) {
  const state = { step: 'welcome', sources: Array.from({ length: over.sources ?? 0 }) };
  const create = vi.fn(async () => { if (over.fail) throw new Error('rede'); return 'https://relay.example/#room'; });
  const dispatch = vi.fn(); const toast = vi.fn(); const type = vi.fn();
  const ctx = {
    relay: over.relay === false ? undefined : { enabled: true, create, revoke: vi.fn() },
    core: { raw: { t: (k: string) => k, profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: !!over.child }] }) } },
    snap: () => ({ onboarding: { step: state.step, title: 'Bem-vindo', body: '', last: false }, sources: state.sources }),
    dispatch, toast, savePrefs: vi.fn(),
  } as unknown as Ctx;
  const screen = new OnboardingScreen(ctx, type);
  const root = screen.el as unknown as Node_;
  const buttons = () => root.all().filter(n => n.className.split(' ').includes('btn'));
  const focused = () => buttons().find(n => n.className.split(' ').includes('focus'))!.textContent;
  return { screen, root, state, create, dispatch, toast, type, buttons, focused };
}

const flush = async () => { for (let i = 0; i < 6; i++) await Promise.resolve(); };

beforeEach(() => {
  vi.stubGlobal('document', { createElement: () => new Node_(), createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }), getElementById: () => null, querySelectorAll: () => [] });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  setLang('pt-BR');
});
afterEach(() => vi.unstubAllGlobals());

describe('primeira abertura', () => {
  it('sugere o celular primeiro e só cria a sala quando escolhido', async () => {
    const t = setup();
    expect(t.focused()).toBe('Cadastrar a lista pelo celular');
    expect(t.buttons().map(b => b.textContent)).toContain('Digitar na TV');
    expect(t.create).not.toHaveBeenCalled();
    t.screen.onKey('ok');
    await flush();
    expect(t.create).toHaveBeenCalledTimes(1);
    expect(t.root.all().find(n => n.className === 'first-qr')?.attributes.src).toBe('data:qr');
  });

  it('falha mostra mensagem e Tentar de novo', async () => {
    const t = setup({ fail: true });
    t.screen.onKey('ok');
    await flush();
    expect(t.root.all().some(n => n.textContent === 'Não foi possível gerar o código.')).toBe(true);
    expect(t.focused()).toBe('Tentar de novo');
    t.screen.onKey('ok');
    expect(t.create).toHaveBeenCalledTimes(2);
  });

  it('sem servidor ou em perfil infantil não oferece o celular', () => {
    for (const t of [setup({ relay: false }), setup({ child: true })]) {
      expect(t.buttons().map(b => b.textContent)).not.toContain('Cadastrar a lista pelo celular');
      expect(t.focused()).toBe('Digitar na TV');
      t.screen.onKey('ok');
      expect(t.type).toHaveBeenCalled();
      expect(t.create).not.toHaveBeenCalled();
    }
  });

  it('lista recebida é confirmada e segue para o carregamento', () => {
    vi.useFakeTimers();
    try {
      const t = setup();
      t.state.sources = [{}];
      t.screen.refresh();
      t.screen.refresh();
      expect(t.root.all().some(n => n.textContent === 'Lista cadastrada.')).toBe(true);
      expect(t.dispatch).not.toHaveBeenCalled();
      vi.advanceTimersByTime(2500);
      expect(t.dispatch).toHaveBeenCalledTimes(1);
      expect(t.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
    } finally { vi.useRealTimers(); }
  });

  it('com fontes já cadastradas mantém o assistente anterior', () => {
    const t = setup({ sources: 1 });
    expect(t.buttons().map(b => b.textContent)).toContain('onboarding.next');
  });
});
