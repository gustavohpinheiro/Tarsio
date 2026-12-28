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
  listeners: Record<string, (() => void)[]> = {};
  classList = { toggle() {}, add() {}, remove() {} };
  get firstChild(): Node_ | null { return this.children[0] ?? null; }
  appendChild(c: Node_) { this.children.push(c); return c; }
  removeChild(c: Node_) { this.children = this.children.filter(x => x !== c); return c; }
  addEventListener(ev: string, fn: () => void) { (this.listeners[ev] ??= []).push(fn); }
  click() { for (const fn of this.listeners.click ?? []) fn(); }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  all(): Node_[] { return [this as Node_].concat(...this.children.map(c => c.all())); }
}

function setup(over: { relay?: boolean; child?: boolean; fail?: boolean; sources?: number; touch?: boolean; relayUrl?: string; account?: boolean; fetched?: Record<string, number>; sourceErrors?: Record<string, string>; sourceEnabled?: (id: string) => boolean; counts?: { live: number; vod: number; series: number }; diag?: (raw: string) => string } = {}) {
  const state = { step: 'welcome', sources: Array.from({ length: over.sources ?? 0 }, (_, i) => ({ id: 's' + (i + 1), name: 'Lista ' + (i + 1) })) as { id: string; name?: string }[] };
  const storeData = new Map<string, unknown>([
    ['fetched', { ...(over.fetched ?? {}) }],
    ['source_errors', { ...(over.sourceErrors ?? {}) }],
  ]);
  const store = {
    load: <T,>(k: string, fallback: T): T => (storeData.has(k) ? (storeData.get(k) as T) : fallback),
    save: (k: string, v: unknown) => { storeData.set(k, v); return true; },
  };
  const create = vi.fn(async () => { if (over.fail) throw new Error('rede'); return 'https://relay.example/#room'; });
  const dispatch = vi.fn(); const toast = vi.fn(); const type = vi.fn(); const openAccount = over.account ? vi.fn() : undefined;
  const editSource = vi.fn();
  const revoke = vi.fn(); const closeAll = vi.fn();
  const relay = { enabled: true, create, revoke, provisional: true };
  if (over.touch) {
    vi.stubGlobal('document', {
      documentElement: { classList: { contains: (c: string) => c === 'touch' } },
      createElement: () => new Node_(),
      createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }),
      getElementById: () => null,
      querySelectorAll: () => [],
    });
  }
  const ctx = {
    relay: over.relay === false ? undefined : relay,
    relayUrl: over.relayUrl,
    modal: { closeAll },
    store,
    core: { raw: { t: (k: string) => k, diagnostic_key: (json: string) => over.diag ? over.diag(json) : 'unknown', source_enabled: (id: string) => over.sourceEnabled ? over.sourceEnabled(id) : true, profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: !!over.child }] }) } },
    snap: () => ({ onboarding: { step: state.step, title: 'Bem-vindo', body: '', last: false }, sources: state.sources, ...(over.counts ? { counts: over.counts } : {}) }),
    dispatch, toast, savePrefs: vi.fn(),
  } as unknown as Ctx;
  const screen = new OnboardingScreen(ctx, type, openAccount, editSource);
  const root = screen.el as unknown as Node_;
  const buttons = () => root.all().filter(n => n.className.split(' ').includes('btn'));
  const focused = () => buttons().find(n => n.className.split(' ').includes('focus'))!.textContent;
  return { ctx, screen, root, state, store, relay, create, revoke, closeAll, dispatch, toast, type, openAccount, editSource, buttons, focused };
}

const flush = async () => { for (let i = 0; i < 6; i++) await Promise.resolve(); };

beforeEach(() => {
  vi.stubGlobal('document', { createElement: () => new Node_(), createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }), getElementById: () => null, querySelectorAll: () => [] });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  setLang('pt-BR');
});
afterEach(() => vi.unstubAllGlobals());

describe('primeira abertura', () => {
  it('opens the native playlist picker by remote control and touch', () => {
    const open = vi.fn();
    vi.stubGlobal('window', { TarsioPlaylist: { open } });
    const remote = setup({ relay: false });
    expect(remote.screen.onKey('right')).toBe(true);
    expect(remote.focused()).toBe('Abrir arquivo M3U');
    expect(remote.screen.onKey('ok')).toBe(true);
    const touch = setup({ relay: false, touch: true });
    touch.buttons().find(button => button.textContent === 'Abrir arquivo M3U')!.click();
    expect(open).toHaveBeenCalledTimes(2);
    expect(setup({ child: true }).buttons().map(button => button.textContent)).not.toContain('Abrir arquivo M3U');
  });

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

  it('não anuncia lista cadastrada antes da primeira carga ter sucesso', () => {
    vi.useFakeTimers();
    try {
      const t = setup();
      t.state.sources = [{ id: 's1', name: 'Teste' }];
      t.screen.refresh();
      expect(t.root.all().some(n => n.textContent === 'Lista cadastrada.')).toBe(false);
      expect(t.root.all().some(n => n.textContent === 'Carregando o conteúdo…')).toBe(true);
      vi.advanceTimersByTime(5000);
      expect(t.dispatch).not.toHaveBeenCalledWith({ type: 'onboarding_skip' });

      // Mesmo com contagem no snapshot antes de fetched registrar o fim da carga, não anuncia sucesso
      const counts = setup({ counts: { live: 5, vod: 2, series: 1 } });
      counts.state.sources = [{ id: 's1', name: 'Teste' }];
      counts.screen.refresh();
      expect(counts.root.all().some(n => n.textContent === 'Lista cadastrada.')).toBe(false);
      expect(counts.root.all().some(n => n.textContent === 'Carregando o conteúdo…')).toBe(true);

      t.store.save('fetched', { s1: 1000 });
      t.screen.refresh();
      t.screen.refresh();
      expect(t.root.all().some(n => n.textContent === 'Lista cadastrada.')).toBe(true);
      expect(t.dispatch).not.toHaveBeenCalled();
      vi.advanceTimersByTime(2500);
      expect(t.dispatch).toHaveBeenCalledTimes(1);
      expect(t.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
    } finally { vi.useRealTimers(); }
  });

  it('falha ao carregar a primeira lista mostra erro, motivo conhecido, Tentar de novo e Editar lista', () => {
    vi.useFakeTimers();
    try {
      const t = setup({ diag: () => 'dns' });
      t.state.sources = [{ id: 's1', name: 'Bad' }];
      t.screen.refresh();
      t.store.save('source_errors', { s1: 'dns resolve failed' });
      t.screen.refresh();
      vi.advanceTimersByTime(5000);
      expect(t.dispatch).not.toHaveBeenCalledWith({ type: 'onboarding_skip' });
      const texts = t.root.all().map(n => n.textContent);
      expect(texts).not.toContain('Lista cadastrada.');
      expect(texts).toContain('Não foi possível carregar a lista.');
      expect(texts.some(s => s.length > 0 && s !== 'Não foi possível carregar a lista.' && s !== 'Tentar de novo' && s !== 'Editar lista')).toBe(true);
      expect(t.focused()).toBe('Tentar de novo');
      expect(t.buttons().map(b => b.textContent)).toEqual(['Tentar de novo', 'Editar lista', 'onboarding.skip']);

      t.screen.onKey('right');
      expect(t.focused()).toBe('Editar lista');
      t.screen.onKey('right');
      expect(t.focused()).toBe('onboarding.skip');
      t.screen.onKey('left');
      expect(t.focused()).toBe('Editar lista');
      t.screen.onKey('ok');
      expect(t.editSource).toHaveBeenCalledWith('s1');

      t.screen.onKey('left');
      expect(t.focused()).toBe('Tentar de novo');
      let loading = true;
      t.ctx.isSourceLoading = (id) => loading && id === 's1';
      t.screen.onKey('ok');
      t.screen.refresh();
      expect(t.store.load<Record<string, string>>('source_errors', {})['s1']).toBe('dns resolve failed');
      expect(t.dispatch).toHaveBeenCalledWith({ type: 'refresh_source', id: 's1' });
      expect(t.root.all().some(n => n.textContent === 'Carregando o conteúdo…')).toBe(true);
      loading = false;
      t.screen.onLoadIdle('s1');
      expect(t.root.all().map(n => n.textContent)).toContain('Não foi possível carregar a lista.');
      expect(t.dispatch).not.toHaveBeenCalledWith({ type: 'onboarding_skip' });
    } finally { vi.useRealTimers(); }
  });

  it('tela de falha permite pular e voltar ao passo anterior no controle e no toque', async () => {
    const tv = setup();
    tv.state.step = 'addsource';
    tv.state.sources = [{ id: 's1', name: 'Bad' }];
    tv.store.save('source_errors', { s1: 'removed' });
    tv.screen.refresh();
    expect(tv.buttons().map(b => b.textContent)).toEqual(['Tentar de novo', 'Editar lista', 'onboarding.skip']);
    tv.screen.onKey('right'); tv.screen.onKey('right'); tv.screen.onKey('ok');
    expect(tv.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

    tv.dispatch.mockClear();
    expect(tv.screen.onKey('back')).toBe(true);
    expect(tv.dispatch).toHaveBeenCalledWith({ type: 'onboarding_back' });
    expect(tv.root.all().some(n => n.className === 'first-error')).toBe(false);
    expect(tv.buttons().map(b => b.textContent)).toContain('Digitar na TV');

    const { overrideStrings } = await import('../src/ui/strings');
    const { TOUCH_STRINGS } = await import('../src/ui/touch-strings');
    overrideStrings(TOUCH_STRINGS);
    try {
      const mobile = setup({ touch: true, account: true, relayUrl: 'https://relay.example' });
      mobile.state.sources = [{ id: 's1', name: 'Bad' }];
      mobile.store.save('source_errors', { s1: 'auth' });
      mobile.screen.refresh();
      const skipBtn = mobile.buttons().find(b => b.textContent === 'onboarding.skip');
      expect(skipBtn).toBeDefined();
      skipBtn!.click();
      expect(mobile.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

      expect(mobile.screen.onKey('back')).toBe(true);
      expect(mobile.buttons().map(b => b.textContent)).toContain('Adicionar lista aqui');
    } finally {
      overrideStrings({});
    }
  });

  it('tela de carregamento oferece Continuar em segundo plano, aceita Voltar e sai quando a carga termina sem sucesso nem erro', () => {
    const t1 = setup();
    t1.state.sources = [{ id: 's1', name: 'Grande' }];
    t1.screen.refresh();
    expect(t1.buttons().map(b => b.textContent)).toEqual(['Continuar em segundo plano']);
    expect(t1.focused()).toBe('Continuar em segundo plano');
    expect(t1.screen.onKey('ok')).toBe(true);
    expect(t1.dispatch).toHaveBeenCalledTimes(1);
    expect(t1.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

    const t2 = setup();
    t2.state.sources = [{ id: 's1', name: 'Grande' }];
    t2.screen.refresh();
    expect(t2.screen.onKey('back')).toBe(true);
    expect(t2.dispatch).toHaveBeenCalledTimes(1);
    expect(t2.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

    const t3 = setup();
    t3.state.sources = [{ id: 's1', name: 'Grande' }];
    t3.screen.refresh();
    (t3.screen as unknown as { onLoadIdle?: (id: string) => void }).onLoadIdle?.('s1');
    expect(t3.dispatch).toHaveBeenCalledTimes(1);
    expect(t3.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

    const t4 = setup({ sourceEnabled: () => false });
    t4.state.sources = [{ id: 's1', name: 'Desligada' }];
    t4.screen.refresh();
    expect(t4.dispatch).toHaveBeenCalledTimes(1);
    expect(t4.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
  });

  it('sai do carregamento pelos eventos encaminhados do desktop e pela rede de segurança quando núcleo está ocioso com conteúdo', async () => {
    vi.useFakeTimers();
    try {
      // Fluxo de eventos na página (como no desktop)
      const { App } = await import('../src/ui/app');
      const { OnboardingScreen } = await import('../src/ui/screens/onboarding');
      const state = { step: 'welcome', sources: [] as { id: string; name: string }[] };
      const storeData = new Map<string, unknown>();
      const store = {
        load: <T,>(k: string, fb: T): T => (storeData.has(k) ? (storeData.get(k) as T) : fb),
        save: (k: string, v: unknown) => { storeData.set(k, v); return true; },
      };
      const dispatch = vi.fn();
      const app = Object.create(App.prototype) as any;
      app.store = store;
      app.core = {
        snapshot: () => ({ onboarding: { step: state.step, title: 'T', body: '', last: false }, sources: state.sources, counts: { live: 0, vod: 0, series: 0 } }),
        raw: { t: (k: string) => k, diagnostic_key: () => 'unknown', source_enabled: () => true, profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: false }] }) },
      };
      app.backgroundStages = { begin() {}, end() {} };
      app.stagePercent = { next: () => undefined, end() {} };
      app.altOffers = { failed: () => false, ok() {} };
      app.toast = vi.fn();
      app.persistUser = vi.fn();
      app.nowSec = () => 1000;
      app.exec = { isLoading: () => true };
      const onb = new OnboardingScreen(Object.assign(app, { snap: () => app.core.snapshot(), dispatch, modal: { closeAll() {} } }) as unknown as Ctx, vi.fn());
      app.screen = onb;
      app.refresh = () => onb.refresh();

      state.sources = [{ id: 's1', name: 'Desk' }];
      app.onStatus({ phase: 'download', sourceId: 's1', message: '' });
      onb.refresh();
      expect((onb.el as unknown as Node_).all().some(n => n.textContent === 'Carregando o conteúdo…')).toBe(true);
      app.onStatus({ phase: 'done', sourceId: 's1', message: '' });
      expect((onb.el as unknown as Node_).all().some(n => n.textContent === 'Lista cadastrada.')).toBe(true);
      vi.advanceTimersByTime(2500);
      expect(dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });

      // Rede de segurança: casca não manda eventos, mas o núcleo não está carregando e já há conteúdo
      const tBusy = setup({ counts: { live: 4, vod: 0, series: 0 } });
      let busy = '["s1"]';
      (tBusy.screen as any).ctx.core.raw.busy_sources = () => busy;
      (tBusy.screen as any).ctx.core.raw.source_counts = () => JSON.stringify({ live: 4, vod: 0, series: 0 });
      tBusy.state.sources = [{ id: 's1', name: 'SilentShell' }];
      tBusy.screen.refresh();
      expect(tBusy.dispatch).not.toHaveBeenCalled();
      busy = '[]';
      tBusy.screen.refresh();
      expect(tBusy.dispatch).toHaveBeenCalledTimes(1);
      expect(tBusy.dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
    } finally { vi.useRealTimers(); }
  });

  it.each(['web', 'android', 'desktop'] as const)(
    'após Voltar na tela de falha, segunda lista mostra carregamento, depois sucesso ou segunda falha com motivo próprio (%s)',
    async (shell) => {
      vi.useFakeTimers();
      try {
        const { App, thinSourcePhase } = await import('../src/ui/app');
        const { resolveSourceErrorMessage } = await import('../src/ui/strings');
        const { OnboardingScreen } = await import('../src/ui/screens/onboarding');
        const diagMap: Record<string, string> = {
          auth: 'auth',
          'wrong password': 'auth',
          removed: 'removed',
          '404 not found': 'removed',
        };
        const runScenario = (outcome: 'success' | 'second_failure') => {
          const state = { step: 'welcome', sources: [] as { id: string; name: string }[] };
          const storeData = new Map<string, unknown>();
          const store = {
            load: <T,>(k: string, fb: T): T => (storeData.has(k) ? (storeData.get(k) as T) : fb),
            save: (k: string, v: unknown) => { storeData.set(k, v); return true; },
          };
          const dispatch = vi.fn();
          const app = Object.create(App.prototype) as any;
          let loading = false;
          app.store = store;
          app.core = {
            snapshot: () => ({ onboarding: { step: state.step, title: 'T', body: '', last: false }, sources: state.sources, counts: { live: 0, vod: 0, series: 0 } }),
            raw: {
              t: (k: string) => k,
              diagnostic_key: (raw: string) => (raw.includes('wrong password') || raw.includes('"auth"') || raw === 'auth' ? 'auth' : raw.includes('404') || raw === 'removed' ? 'removed' : diagMap[raw] ?? 'unknown'),
              sanitize_source_error: (s: string) => s,
              source_enabled: () => true,
              profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: false }] }),
            },
          };
          app.backgroundStages = { begin() {}, end() {} };
          app.stagePercent = { next: () => undefined, end() {} };
          app.altOffers = { failed: () => false, ok() {} };
          app.toast = vi.fn();
          app.persistUser = vi.fn();
          app.nowSec = () => 1000;
          app.exec = { isLoading: () => loading };
          app.followNativeIds = () => {};
          app.reconcileAltServers = () => {};
          app.epg = { maintainNative() {}, rematch: async () => {} };

          const onb = new OnboardingScreen(
            Object.assign(app, { snap: () => app.core.snapshot(), dispatch, modal: { closeAll() {} } }) as unknown as Ctx,
            vi.fn(),
          );
          app.screen = onb;
          app.refresh = () => onb.refresh();

          const emit = (phase: 'download' | 'done' | 'error', id: string, message = '', code = '') => {
            if (shell === 'web') {
              loading = phase === 'download';
              app.onStatus({ phase, sourceId: id, message });
              onb.refresh();
              return;
            }
            const d = message ? app.core.raw.diagnostic_key(message) : null;
            const errText = d && d !== 'unknown' ? message : (code || message || '');
            const p = thinSourcePhase(phase);
            app.onStatus({ phase: p, sourceId: id, message: errText });
            if (p === 'download' || p === 'idle') app.refresh();
            // Android e Desktop disparam __tnThinChanged em seguida
            app.refresh();
          };

          const texts = () => (onb.el as unknown as Node_).all().map(n => n.textContent);
          const authMsg = resolveSourceErrorMessage(app.core.raw, 'auth', 'first.import_failed_hint');
          const removedMsg = resolveSourceErrorMessage(app.core.raw, 'removed', 'first.import_failed_hint');

          // 1. Primeira lista falha por senha errada
          state.sources = [{ id: 's1', name: 'Lista 1' }];
          emit('download', 's1');
          emit('error', 's1', 'wrong password', 'auth');
          expect(texts()).toContain('Não foi possível carregar a lista.');
          expect(texts()).toContain(authMsg);

          // 2. Voltar na tela de falha
          expect(onb.onKey('back')).toBe(true);
          expect(texts()).not.toContain('Não foi possível carregar a lista.');

          // 3. Adiciona segunda lista e entra em carregamento
          state.sources = [{ id: 's1', name: 'Lista 1' }, { id: 's2', name: 'Lista 2' }];
          emit('download', 's2');
          expect(texts()).toContain('Carregando o conteúdo…');
          expect(texts()).not.toContain('Não foi possível carregar a lista.');

          // 4. Sucesso ou segunda falha com motivo próprio
          if (outcome === 'success') {
            emit('done', 's2');
            expect(texts()).toContain('Lista cadastrada.');
            vi.advanceTimersByTime(2500);
            expect(dispatch).toHaveBeenCalledWith({ type: 'onboarding_skip' });
          } else {
            emit('error', 's2', '404 not found', 'removed');
            expect(texts()).toContain('Não foi possível carregar a lista.');
            expect(texts()).toContain(removedMsg);
            expect(texts()).not.toContain(authMsg);
          }
        };

        runScenario('success');
        runScenario('second_failure');
      } finally { vi.useRealTimers(); }
    },
  );

  it('__tnThinSourceStatus com idle encerra aviso de download sem erro', async () => {
    const { App } = await import('../src/ui/app');
    const app = Object.create(App.prototype) as any;
    const endStage = vi.fn();
    const beginStage = vi.fn();
    const endPct = vi.fn();
    const nextPct = vi.fn(() => undefined);
    const toast = vi.fn();
    const onLoadIdle = vi.fn();
    app.core = {
      snapshot: () => ({ sources: [{ id: 's1', name: 'Lista' }] }),
      raw: {},
    };
    app.store = {
      load: <T,>(_k: string, fb: T) => fb,
      save: vi.fn(),
    };
    app.backgroundStages = { begin: beginStage, end: endStage };
    app.stagePercent = { next: nextPct, end: endPct };
    app.toast = toast;
    app.refresh = vi.fn();
    app.screen = { onLoadIdle };

    app.onStatus({ phase: 'download', sourceId: 's1', message: '' });
    expect(beginStage).toHaveBeenCalledWith('source:s1', expect.any(String), undefined);
    app.onStatus({ phase: 'idle', sourceId: 's1', message: '' });
    expect(endStage).toHaveBeenCalledWith('source:s1');
    expect(endPct).toHaveBeenCalledWith('source:s1');
    expect(toast).not.toHaveBeenCalled();

    // Verifica o mapeamento de phase 'idle' vindo de __tnThinSourceStatus
    const { thinSourcePhase } = await import('../src/ui/app');
    expect(thinSourcePhase('idle')).toBe('idle');
    expect(thinSourcePhase('done')).toBe('done');
    expect(thinSourcePhase('error')).toBe('error');
    expect(thinSourcePhase('download')).toBe('download');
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
      t.store.save('fetched', { rAbc: 1000 });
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

  it('etapa de idioma separa grupos apenas no toque e mantém um único .btns na TV', () => {
    const tv = setup({ sources: 1 });
    tv.state.step = 'language';
    tv.screen.refresh();
    const tvGroups = tv.root.all().filter(n => n.className.split(' ').includes('btns'));
    expect(tvGroups.length).toBe(1);
    expect(tvGroups[0].className).toBe('btns');
    expect(tvGroups[0].children.map(b => b.textContent)).toEqual(['Português', 'English', 'Español', 'onboarding.back', 'onboarding.next', 'onboarding.skip']);
    expect(tv.focused()).toBe('Português');
    tv.screen.onKey('right'); tv.screen.onKey('right'); tv.screen.onKey('right');
    expect(tv.focused()).toBe('onboarding.back');

    const touch = setup({ sources: 1, touch: true });
    touch.state.step = 'language';
    touch.screen.refresh();
    const groups = touch.root.all().filter(n => n.className.split(' ').includes('btns'));
    expect(groups.length).toBe(2);
    expect(groups[0].className.split(' ')).toContain('langs');
    expect(groups[0].children.map(b => b.textContent)).toEqual(['Português', 'English', 'Español']);
    expect(groups[1].className.split(' ')).not.toContain('langs');
    expect(groups[1].children.map(b => b.textContent)).toEqual(['onboarding.back', 'onboarding.next', 'onboarding.skip']);
  });
});

describe('primeira abertura no toque (celular e tablet)', () => {
  it('põe adicionar aqui primeiro (principal), depois Conta Tarsio e por último parear outro aparelho', async () => {
    const { overrideStrings } = await import('../src/ui/strings');
    const { TOUCH_STRINGS } = await import('../src/ui/touch-strings');
    overrideStrings(TOUCH_STRINGS);
    try {
      const t = setup({ touch: true, account: true, relayUrl: 'https://relay.example' });
      const labels = t.buttons().map(b => b.textContent);
      const addIdx = labels.indexOf('Adicionar lista aqui');
      const accIdx = labels.indexOf('Entrar na Conta Tarsio');
      const pairIdx = labels.indexOf('Parear outro aparelho');
      expect(addIdx).toBe(0);
      expect(accIdx).toBe(1);
      expect(pairIdx).toBe(2);
      expect(t.buttons()[addIdx].className.split(' ')).toContain('primary');
      expect(t.buttons()[pairIdx].className.split(' ')).not.toContain('primary');
      expect(t.focused()).toBe('Adicionar lista aqui');
      const texts = t.root.all().map(n => n.textContent);
      expect(texts.some(s => /QR code que aparece aqui/i.test(s))).toBe(false);
      expect(texts.some(s => /não fornece canais/i.test(s))).toBe(true);
    } finally {
      overrideStrings({});
    }
  });

  it('girar o tablet durante a primeira carga ou na sua falha mantém a mesma tela', async () => {
    const { App } = await import('../src/ui/app');
    const classes = new Set<string>(['touch', 'mobile', 'mobile-portrait']);
    let winW = 800;
    let winH = 1200;
    vi.stubGlobal('document', {
      documentElement: {
        clientWidth: 800,
        clientHeight: 1200,
        classList: {
          contains: (c: string) => classes.has(c),
          toggle: (c: string, f?: boolean) => {
            if (f === undefined) classes.has(c) ? classes.delete(c) : classes.add(c);
            else if (f) classes.add(c);
            else classes.delete(c);
          },
          add: (...cs: string[]) => cs.forEach(c => classes.add(c)),
          remove: (...cs: string[]) => cs.forEach(c => classes.delete(c)),
        },
      },
      body: { classList: { toggle() {}, add() {}, remove() {} } },
      activeElement: null,
      createElement: () => new Node_(),
      createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }),
      getElementById: () => null,
      querySelectorAll: () => [],
    });
    vi.stubGlobal('window', {
      get innerWidth() { return winW; },
      get innerHeight() { return winH; },
      screen: { width: 1200, height: 800 },
    });

    const t = setup({ diag: () => 'auth' });
    const app = Object.create(App.prototype) as any;
    app.stage = new Node_();
    app.core = t.ctx.core;
    app.screen = t.screen;
    app.screenKey = 'onboarding';
    app.modal = { repositionForViewport: vi.fn(), keepFocusVisible: vi.fn(), open: false };
    app.fitSize = null;
    app.fitKey = '';
    app.modalRepositioned = false;
    app.playback = undefined;
    app.refresh = () => {
      if (app.screenKey === '') {
        app.screenKey = 'onboarding';
        app.screen = new OnboardingScreen(t.ctx, t.type, t.openAccount, t.editSource);
      } else {
        app.screen.refresh();
      }
    };

    const texts = () => (app.screen.el as Node_).all().map(n => n.textContent);

    // 1. Primeira carga em curso -> gira para deitado e volta para em pé
    t.state.sources = [{ id: 's1', name: 'Lista' }];
    app.screen.refresh();
    expect(texts()).toContain('Carregando o conteúdo…');

    winW = 1200; winH = 800;
    app.fit();
    expect(texts()).toContain('Carregando o conteúdo…');
    expect(texts()).toContain('Continuar em segundo plano');
    expect(texts()).not.toContain('onboarding.next');

    // 2. Falha exibida -> gira de volta para em pé
    t.store.save('source_errors', { s1: 'auth' });
    app.screen.refresh();
    expect(texts()).toContain('Não foi possível carregar a lista.');

    winW = 800; winH = 1200;
    app.fit();
    expect(texts()).toContain('Não foi possível carregar a lista.');
    expect(texts()).not.toContain('onboarding.next');

    // Mesmo se a tela for remontada do zero durante a falha ou carga, mantém o fluxo de primeira abertura
    const remounted = new OnboardingScreen(t.ctx, t.type, t.openAccount, t.editSource);
    const remountTexts = (remounted.el as unknown as Node_).all().map(n => n.textContent);
    expect(remountTexts).toContain('Não foi possível carregar a lista.');
    expect(remountTexts).not.toContain('onboarding.next');
  });
});
