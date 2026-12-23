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
  const state = { step: 'welcome', sources: Array.from({ length: over.sources ?? 0 }, () => ({ id: 's1' })) as { id: string }[] };
  const create = vi.fn(async () => { if (over.fail) throw new Error('rede'); return 'https://relay.example/#room'; });
  const dispatch = vi.fn(); const toast = vi.fn(); const type = vi.fn();
  const revoke = vi.fn(); const closeAll = vi.fn();
  const relay = { enabled: true, create, revoke, provisional: true };
  const ctx = {
    relay: over.relay === false ? undefined : relay,
    modal: { closeAll },
    core: { raw: { t: (k: string) => k, profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: !!over.child }] }) } },
    snap: () => ({ onboarding: { step: state.step, title: 'Bem-vindo', body: '', last: false }, sources: state.sources }),
    dispatch, toast, savePrefs: vi.fn(),
  } as unknown as Ctx;
  const screen = new OnboardingScreen(ctx, type);
  const root = screen.el as unknown as Node_;
  const buttons = () => root.all().filter(n => n.className.split(' ').includes('btn'));
  const focused = () => buttons().find(n => n.className.split(' ').includes('focus'))!.textContent;
  return { screen, root, state, relay, create, revoke, closeAll, dispatch, toast, type, buttons, focused };
}

const flush = async () => { for (let i = 0; i < 6; i++) await Promise.resolve(); };

beforeEach(() => {
  vi.stubGlobal('document', { createElement: () => new Node_(), createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }), getElementById: () => null, querySelectorAll: () => [] });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  setLang('pt-BR');
});
afterEach(() => vi.unstubAllGlobals());

describe('primeira abertura', () => {
  it('começa pelo nome do app e uma linha de boas-vindas', () => {
    const texts = setup().root.all().map(n => n.textContent);
    expect(texts).toContain('Boas-vindas ao Tarsio');
    expect(texts).toContain('Traga a sua lista e assista na TV da sala');
  });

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

  it('sair enquanto a sala ainda está sendo criada cancela o pareamento', async () => {
    const t = setup();
    t.screen.onKey('ok');
    t.relay.provisional = false; // o par ainda não existe
    t.screen.onHide();
    await flush();
    expect(t.revoke).toHaveBeenCalledTimes(1);
    expect(t.root.all().some(n => n.className === 'first-qr')).toBe(false);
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
      t.state.sources = [{ id: 's1' }];
      t.screen.refresh();
      t.screen.refresh();
      expect(t.root.all().some(n => n.textContent === 'Lista cadastrada.')).toBe(true);
      expect(t.dispatch).not.toHaveBeenCalled();
      vi.advanceTimersByTime(2500);
      expect(t.dispatch).toHaveBeenCalledTimes(1);
      expect(t.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
    } finally { vi.useRealTimers(); }
  });

  it('com o QR aberto o foco fica em fechá-lo, e quem desiste não deixa a sala aberta', async () => {
    const t = setup();
    t.screen.onKey('ok');
    await flush();
    expect(t.focused()).toBe('Fechar o QR code');
    expect(t.buttons().find(b => b.textContent === 'Fechar o QR code')?.className.split(' ')).toContain('quiet');
    const texts = t.root.all().map(n => n.textContent);
    expect(texts).toContain('1. Aponte a câmera para o código.');
    expect(texts).toContain('3. Ela aparece aqui.');
    // digitou na TV (ou pulou): a tela sai sem lista do celular
    t.state.sources = [{ id: 's1' }];
    t.screen.onHide();
    expect(t.revoke).toHaveBeenCalledTimes(1);
  });

  it('descarta a sala que ficar pronta depois da saída', async () => {
    const t = setup();
    t.screen.onKey('ok');
    t.screen.onHide();
    expect(t.revoke).not.toHaveBeenCalled();
    await flush();
    expect(t.revoke).toHaveBeenCalledTimes(1);
    expect(t.root.all().some(n => n.className === 'first-qr')).toBe(false);
  });

  it('lista do celular com o formulário aberto: fecha o formulário e mantém o par', async () => {
    vi.useFakeTimers();
    try {
      const t = setup();
      t.screen.onKey('ok');
      await flush();
      t.screen.onKey('down');
      t.screen.onKey('ok');
      expect(t.type).toHaveBeenCalled();
      t.state.sources = [{ id: 'rAbc' }];
      t.relay.provisional = false; // o app confirma o par ao receber
      t.screen.refresh();
      expect(t.closeAll).toHaveBeenCalled();
      expect(t.root.all().some(n => n.textContent === 'Lista recebida do celular.')).toBe(true);
      vi.runAllTimers();
      t.screen.onHide();
      expect(t.revoke).not.toHaveBeenCalled();
    } finally { vi.useRealTimers(); }
  });

  it('só o QR das boas-vindas cria par provisório, e conta recebida pelo celular o mantém', async () => {
    const t = setup();
    t.screen.onKey('ok');
    await flush();
    expect(t.create).toHaveBeenCalledWith({ provisional: true });
    t.relay.provisional = false;
    t.state.sources = [{ id: 's9' }]; // lista que veio da conta, não direto do celular
    t.screen.onHide();
    expect(t.revoke).not.toHaveBeenCalled();
  });

  it('com fontes já cadastradas mantém o assistente anterior', () => {
    const t = setup({ sources: 1 });
    expect(t.buttons().map(b => b.textContent)).toContain('onboarding.next');
  });
});
