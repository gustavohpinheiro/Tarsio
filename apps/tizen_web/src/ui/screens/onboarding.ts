// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Primeira execução: boas-vindas, idioma, primeira fonte e conclusão (textos vêm do núcleo Rust). */

import QRCode from 'qrcode';
import { accountRelayBase } from '../../core/account';
import type { LogicalKey } from '../../input/keys';
import type { Ctx, Screen } from '../ctx';
import { clear, h, LOGO_SVG } from '../dom';
import { nativePlaylistPicker } from '../local-playlist';
import { isListEnabled, sourceHasStoredItems } from '../../core/source-gate';
import { isTouchUi } from '../touch';
import { resolveSourceErrorMessage, setLang, tr, type Lang } from '../strings';
import { loadingIndicator } from '../loading';
import { REFRESH_ON_OPEN } from '../../core/storage';

/** Numeração como texto: TVs antigas podem não pintar marcadores ou pseudo-elementos. */
export function onboardingSteps(text: string): string[] {
  return text.split(/\s*[123]\.\s+/).filter(Boolean).map((step, i) => `${i + 1}. ${step.trim()}`);
}

type PhonePhase = 'idle' | 'creating' | 'waiting' | 'failed';
/** Tempo da confirmação na tela antes de seguir para o carregamento. */
const CONFIRM_MS = 2500;
interface Action { label: string; run: () => void; primary?: boolean; small?: boolean; quiet?: boolean; group?: 'lang' }
interface OnboardingSession {
  empty: boolean;
  dismissedErrors: Map<string, string>;
}
/** Mantém o estado da primeira abertura em memória caso a tela seja remontada ao girar o tablet. */
const firstRunSessions = new WeakMap<object, OnboardingSession>();

export class OnboardingScreen implements Screen {
  readonly el = h('div', { class: 'screen', style: { flexDirection: 'column' } });
  private idx = 0;
  private step = '';
  private phone: PhonePhase = 'idle';
  private qr = '';
  /** A pessoa ainda quer o celular; `false` = o `create()` que terminar depois é descartado. */
  private wanted = false;
  private pending: Promise<void> | null = null;
  /** Primeira abertura: sem nenhuma fonte ao entrar. A lista que chegar conclui o assistente. */
  private readonly empty: boolean;
  private readonly sessionKey: object;
  private finished = false;
  private loading = false;
  private loadingId: string | null = null;
  private leftLoading = false;
  private failed: { id: string; error: string } | null = null;
  private dismissedErrors: Map<string, string>;
  private phoneClosed = false;

  constructor(
    private readonly ctx: Ctx,
    private readonly openAddSource: () => void,
    private readonly openAccount?: () => void,
    private readonly openEditSource?: (id: string) => void,
  ) {
    this.sessionKey = ctx.core ?? ctx;
    let session = firstRunSessions.get(this.sessionKey);
    if (!ctx.snap().sources?.length) {
      session = { empty: true, dismissedErrors: session?.dismissedErrors ?? new Map() };
      firstRunSessions.set(this.sessionKey, session);
    }
    this.empty = session?.empty ?? false;
    this.dismissedErrors = session?.dismissedErrors ?? new Map();
    this.syncState();
    this.draw();
  }

  refresh(): void {
    if (this.syncState()) return;
    this.draw();
  }

  private syncState(): boolean {
    const snap = this.ctx.snap();
    if (this.finished || snap.onboarding.step === 'language') return false;
    const fetched = this.ctx.store?.load<Record<string, number>>('fetched', {}) ?? {};
    const errors = this.ctx.store?.load<Record<string, string>>('source_errors', {}) ?? {};
    for (const [id, err] of this.dismissedErrors) {
      if (errors[id] !== err) this.dismissedErrors.delete(id);
    }
    const sources = snap.sources ?? [];
    const enabled = sources.filter(s => isListEnabled(this.ctx.core.raw, s.id));
    let target: { id: string } | undefined;
    let targetErr = '';
    for (let i = enabled.length - 1; i >= 0; i--) {
      const s = enabled[i];
      const err = typeof errors[s.id] === 'string' && errors[s.id].length > 0 ? errors[s.id] : '';
      if (err && this.dismissedErrors.get(s.id) === err) continue;
      target = s;
      targetErr = err;
      break;
    }
    if (!this.empty) return false;
    if (!sources.length) {
      this.loading = false;
      this.loadingId = null;
      this.failed = null;
      this.dismissedErrors.clear();
      return false;
    }
    // a lista chegou pelo celular com o formulário de digitação aberto: ele não tem mais o que fazer
    if (this.cameFromPhone() && !this.phoneClosed) {
      this.phoneClosed = true;
      this.ctx.modal?.closeAll();
    }
    const succeeded = enabled.some(s => (fetched[s.id] ?? 0) > 0);
    if (succeeded) {
      this.failed = null;
      this.loading = false;
      this.loadingId = null;
      this.finished = true;
      // confirma só depois da primeira carga concluir; seguir leva à Início
      setTimeout(() => {
        firstRunSessions.delete(this.sessionKey);
        this.ctx.dispatch({ type: 'onboarding_skip' });
      }, CONFIRM_MS);
    } else if (target && targetErr && !this.ctx.isSourceLoading?.(target.id)) {
      if (!this.failed || this.failed.id !== target.id || this.failed.error !== targetErr) this.idx = 0;
      this.failed = { id: target.id, error: targetErr };
      this.loading = false;
      this.loadingId = null;
    } else if (!this.leftLoading) {
      if (enabled.length === 0) {
        this.leaveLoading();
        return true;
      }
      if (!target) {
        this.failed = null;
        this.loading = false;
        this.loadingId = null;
        return false;
      }
      if (!targetErr && this.coreIdleFor(target.id) && this.sourceHasContent(target.id)) {
        this.leaveLoading();
        return true;
      }
      this.failed = null;
      if (!this.loading || this.loadingId !== target.id) this.idx = 0;
      this.loading = true;
      this.loadingId = target.id;
    }
    return false;
  }

  private coreIdleFor(id: string): boolean {
    if (this.ctx.isSourceLoading) return !this.ctx.isSourceLoading(id);
    const rawBusy = this.ctx.core.raw.busy_sources?.();
    if (typeof rawBusy === 'string') {
      try {
        const list = JSON.parse(rawBusy) as unknown;
        if (Array.isArray(list)) return !list.includes(id);
      } catch {
        /* ignore malformed reply */
      }
    }
    return typeof this.ctx.isLoading === 'function' ? !this.ctx.isLoading() : false;
  }

  private sourceHasContent(id: string): boolean {
    return sourceHasStoredItems(this.ctx.core.raw, id, this.ctx.snap().counts);
  }

  private importErrorReason(rawErr: string): string {
    return resolveSourceErrorMessage(this.ctx.core.raw, rawErr, 'first.import_failed_hint');
  }

  private retryImport(id: string): void {
    this.dismissedErrors.delete(id);
    this.failed = null;
    this.loading = true;
    this.loadingId = id;
    this.idx = 0;
    this.draw();
    this.ctx.dispatch({ type: 'refresh_source', id });
  }

  private leaveLoading(): void {
    if (this.leftLoading) return;
    this.leftLoading = true;
    this.loading = false;
    this.loadingId = null;
    firstRunSessions.delete(this.sessionKey);
    this.ctx.dispatch({ type: 'onboarding_skip' });
  }

  /** Sai da tela de carregamento quando a carga termina sem sucesso nem erro (cancelada, adiada ou desligada). */
  onLoadIdle(sourceId?: string): void {
    if (!this.loading) return;
    if (sourceId && this.loadingId && this.loadingId !== sourceId) return;
    if (this.loadingId && this.ctx.store?.load<Record<string, string>>('source_errors', {})[this.loadingId]) {
      this.refresh();
      return;
    }
    const sources = this.ctx.snap().sources ?? [];
    if (!sourceId || sources.some(s => s.id === sourceId)) this.leaveLoading();
  }

  private leaveFailure(): void {
    if (!this.failed) return;
    this.dismissedErrors.set(this.failed.id, this.failed.error);
    this.failed = null;
    this.loadingId = null;
    this.idx = 0;
    if (this.ctx.snap().onboarding.step !== 'welcome') this.ctx.dispatch({ type: 'onboarding_back' });
    this.draw();
  }

  private child(): boolean {
    try {
      const state = JSON.parse(this.ctx.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      return !state.profiles.some(p => p.id === state.active && !p.child);
    } catch { return true; }
  }

  /** O celular cria a fonte com um id próprio ('r…'); digitada na TV começa com 's'. */
  private cameFromPhone(): boolean {
    return this.phone !== 'idle' && !!this.ctx.snap().sources?.some(s => /^r/.test(s.id));
  }

  /** A sala de pareamento só é criada aqui, quando a pessoa escolhe o celular. */
  private startPhone(): void {
    const relay = this.ctx.relay;
    if (!relay?.enabled || this.phone === 'creating' || this.phone === 'waiting' || this.child()) return;
    this.wanted = true;
    this.phone = 'creating';
    this.idx = 0;
    this.draw();
    // uma criação em andamento é aproveitada: outra por cima faria a primeira derrubar a segunda ao expirar
    if (this.pending) return;
    this.pending = relay.create({ provisional: true }).then(url => QRCode.toDataURL(url, { width: 560, margin: 4 })).then(src => {
      this.pending = null;
      if (!this.wanted) { relay.revoke(); return; }
      if (this.child()) { relay.revoke(); throw new Error('Profile changed'); }
      this.qr = src;
      this.phone = 'waiting';
      this.idx = 0;
      this.draw();
    }).catch(() => {
      this.pending = null;
      if (!this.wanted) return;
      this.phone = 'failed';
      this.idx = 0;
      this.draw();
    });
  }

  /** Desistiu do celular: a sala não fica aberta. */
  private closePhone(): void {
    this.wanted = false;
    if (this.phone === 'waiting') this.ctx.relay?.revoke();
    this.phone = 'idle';
    this.idx = 0;
  }

  /** Saiu das boas-vindas sem nada vindo do celular (digitou, demonstração, pulou): revoga. Com lista ou conta, o par fica. */
  onHide(): void {
    // durante a criação o par ainda não existe (ou ainda não é provisório para o relé): cancela também
    if (this.phone === 'creating' || this.ctx.relay?.provisional !== false) this.closePhone();
  }

  private firstRun(): boolean {
    if (this.finished || this.loading || this.failed) return true;
    const step = this.ctx.snap().onboarding.step;
    return this.empty && (step === 'welcome' || step === 'addsource');
  }

  private actions(): Action[] {
    const snap = this.ctx.snap();
    const t = (k: string) => this.ctx.core.raw.t(k);
    const a: Action[] = [];
    if (this.failed) {
      const id = this.failed.id;
      a.push({ label: tr('first.retry'), primary: true, run: () => this.retryImport(id) });
      if (this.openEditSource) a.push({ label: tr('first.edit_playlist'), run: () => this.openEditSource!(id) });
      a.push({ label: t('onboarding.skip'), run: () => { firstRunSessions.delete(this.sessionKey); this.ctx.dispatch({ type: 'onboarding_skip' }); } });
      return a;
    }
    if (this.loading) {
      a.push({ label: tr('first.continue_background'), primary: true, run: () => this.leaveLoading() });
      return a;
    }
    if (snap.onboarding.step === 'language') {
      for (const l of ['pt-BR', 'en', 'es'] as Lang[]) {
        a.push({
          label: l === 'pt-BR' ? 'Português' : l === 'en' ? 'English' : 'Español',
          group: 'lang',
          run: () => {
            this.ctx.savePrefs({ langMode: l });
            this.ctx.dispatch({ type: 'set_language', lang: l });
            setLang(l);
          },
        });
      }
    }
    const demoUrl = import.meta.env.VITE_DEMO_PLAYLIST_URL as string | undefined;
    const demo: Action | null = demoUrl && /^https?:\/\//i.test(demoUrl)
      ? { label: tr('onb.demo'), run: () => this.ctx.dispatch({ type: 'add_source', source: { id: 'demo', name: tr('onb.demo'), kind: 'm3u_url', url: demoUrl, username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN } }) }
      : null;
    if (this.firstRun()) {
      const child = this.child();
      const touch = isTouchUi();
      const qrOpen = this.phone === 'waiting' || this.phone === 'creating';
      if (!touch && this.ctx.relay?.enabled && !child) {
        // com o QR aberto, o primeiro botão o fecha: o foco não passa para "Digitar na TV" como se fosse o principal
        if (qrOpen) a.push({ label: tr('first.close_qr'), quiet: true, run: () => { this.closePhone(); this.draw(); } });
        else a.push({ label: tr(this.phone === 'failed' ? 'first.retry' : 'first.phone'), run: () => this.startPhone(), primary: true });
      }
      if (touch && qrOpen) {
        a.push({ label: tr('first.close_qr'), quiet: true, run: () => { this.closePhone(); this.draw(); } });
      }
      a.push({ label: tr('first.type'), run: this.openAddSource, primary: touch ? !qrOpen : !a.length });
      const pickNative = nativePlaylistPicker();
      if (pickNative && !child) a.push({ label: tr('set.open_m3u_file'), run: pickNative });
      const openAccount = this.openAccount;
      if (openAccount && !child && accountRelayBase(this.ctx.relayUrl)) a.push({ label: tr('first.account'), run: () => { this.closePhone(); this.draw(); openAccount(); } });
      if (touch && this.ctx.relay?.enabled && !child && !qrOpen) {
        a.push({ label: tr(this.phone === 'failed' ? 'first.retry' : 'first.phone'), run: () => this.startPhone() });
      }
      if (demo) a.push({ ...demo, small: true });
      a.push({ label: tr('set.language'), run: () => this.ctx.dispatch({ type: snap.onboarding.step === 'welcome' ? 'onboarding_next' : 'onboarding_back' }), small: true });
      a.push({ label: t('onboarding.skip'), run: () => this.ctx.dispatch({ type: 'onboarding_skip' }), small: true });
      return a;
    }
    if (snap.onboarding.step === 'welcome' && demo) a.push(demo);
    if (snap.onboarding.step === 'addsource') {
      a.push({ label: tr('empty.cta'), run: this.openAddSource, primary: true });
    }
    if (snap.onboarding.step !== 'welcome') a.push({ label: t('onboarding.back'), run: () => this.ctx.dispatch({ type: 'onboarding_back' }) });
    a.push({
      label: snap.onboarding.last ? t('onboarding.finish') : t('onboarding.next'),
      run: () => this.ctx.dispatch({ type: 'onboarding_next' }),
      primary: snap.onboarding.step !== 'addsource',
    });
    if (!snap.onboarding.last) a.push({ label: t('onboarding.skip'), run: () => this.ctx.dispatch({ type: 'onboarding_skip' }) });
    return a;
  }

  private draw(): void {
    const snap = this.ctx.snap();
    clear(this.el);
    if (snap.onboarding.step !== this.step) { this.step = snap.onboarding.step; this.idx = 0; }
    const acts = this.actions();
    this.idx = Math.min(this.idx, acts.length - 1);
    const btns = acts.map((a, i) => h('span', { class: 'btn focusable' + (a.primary ? ' primary' : '') + (a.small ? ' small' : '') + (a.quiet ? ' quiet' : '') + (i === this.idx ? ' focus' : ''), text: a.label }));
    btns.forEach((b, i) => {
      b.addEventListener('mouseenter', () => {
        this.idx = i;
        btns.forEach((x, j) => x.classList.toggle('focus', j === i));
      });
      b.addEventListener('click', () => acts[i].run());
    });
    if (this.finished) {
      const received = this.cameFromPhone();
      this.el.appendChild(h('div', { class: 'center-box first-done' },
        h('h1', { text: tr(received ? 'first.received' : 'first.added') }),
        loadingIndicator(tr('first.loading'))));
      return;
    }
    if (this.failed) {
      this.el.appendChild(h('div', { class: 'center-box first-done first-error' },
        h('h1', { text: tr('first.import_failed') }),
        h('p', { class: 'first-error-reason', text: this.importErrorReason(this.failed.error) }),
        h('div', { class: 'btns', style: { justifyContent: 'center' } }, ...btns)));
      return;
    }
    if (this.loading) {
      this.el.appendChild(h('div', { class: 'center-box first-done' },
        loadingIndicator(tr('first.loading')),
        h('div', { class: 'btns', style: { justifyContent: 'center' } }, ...btns)));
      return;
    }
    if (this.firstRun()) {
      this.el.appendChild(this.firstRunView(acts, btns));
      return;
    }
    const langBtns = isTouchUi() ? btns.filter((_, i) => acts[i].group === 'lang') : [];
    const navBtns = langBtns.length ? btns.filter((_, i) => acts[i].group !== 'lang') : btns;
    this.el.appendChild(
      h(
        'div',
        { class: 'center-box' },
        h('div', { html: LOGO_SVG, style: { fontSize: '110px' } }),
        h('h1', { text: snap.onboarding.title }),
        snap.onboarding.step === 'welcome'
          ? h('ol', { class: 'onboarding-steps' }, ...onboardingSteps(tr('onb.instructions')).map(step => h('li', { text: step })))
          : h('p', { text: snap.onboarding.body }),
        langBtns.length ? h('div', { class: 'btns langs', style: { justifyContent: 'center' } }, ...langBtns) : null,
        navBtns.length ? h('div', { class: 'btns', style: { justifyContent: 'center' } }, ...navBtns) : null,
        h('div', { class: 'disclaimer', text: tr('onb.disclaimer') }),
      ),
    );
  }

  private firstRunView(acts: Action[], btns: HTMLElement[]): HTMLElement {
    const phoneAvailable = !!this.ctx.relay?.enabled && !this.child();
    const steps = this.phone === 'creating' || this.phone === 'waiting' ? ['first.qr_step1', 'first.qr_step2', 'first.qr_step3']
      : phoneAvailable && !isTouchUi() ? ['first.step1', 'first.step2', 'first.step3'] : ['first.type_step1', 'first.type_step2', 'first.step3'];
    const panel = this.phone === 'creating' ? h('div', { class: 'first-phone' }, loadingIndicator(tr('relay.loading')))
      : this.phone === 'waiting' ? h('div', { class: 'first-phone' }, h('h2', { text: tr('relay.scan') }), h('img', { class: 'first-qr', attrs: { src: this.qr, alt: tr('relay.scan') } }), h('p', { text: tr('first.waiting') }))
      : this.phone === 'failed' ? h('div', { class: 'first-phone' }, h('h2', { text: tr('first.failed') }), h('p', { text: tr('first.failed_hint') }))
      : null;
    return h('div', { class: 'first-run' },
      h('div', { class: 'first-main' },
        h('div', { class: 'first-head' }, panel ? h('div', { class: 'first-logo', html: LOGO_SVG }) : null, h('h1', { text: tr('first.title') })),
        h('p', { class: 'first-sub', text: tr('first.subtitle') }),
        h('ol', { class: 'onboarding-steps' }, ...steps.map((key, i) => h('li', { text: `${i + 1}. ${tr(key)}` }))),
        h('div', { class: 'first-actions' }, ...btns.filter((_, i) => !acts[i].small)),
        h('div', { class: 'first-more' }, ...btns.filter((_, i) => acts[i].small)),
        h('div', { class: 'disclaimer', text: tr('onb.disclaimer') })),
      // sem o QR, o mascote ocupa o lado direito
      panel ?? h('div', { class: 'first-mascot', html: LOGO_SVG }));
  }

  onKey(k: LogicalKey): boolean {
    if (this.finished) return true;
    if (this.loading) {
      if (k === 'ok' || k === 'back') this.leaveLoading();
      return true;
    }
    const acts = this.actions();
    const vertical = !this.failed && this.firstRun();
    if (k === 'left' || (vertical && k === 'up')) this.idx = Math.max(0, this.idx - 1);
    else if (vertical && k === 'down') this.idx = Math.min(acts.length - 1, this.idx + 1);
    else if (k === 'right') this.idx = Math.min(acts.length - 1, this.idx + 1);
    else if (k === 'ok') {
      acts[this.idx]?.run();
      return true;
    } else if (k === 'back') {
      if (this.failed) {
        this.leaveFailure();
        return true;
      }
      this.ctx.dispatch({ type: 'onboarding_back' });
      return true;
    } else return false;
    this.draw();
    return true;
  }
}
