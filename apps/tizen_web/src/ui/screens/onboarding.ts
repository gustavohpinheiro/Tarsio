// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Primeira execução: boas-vindas, idioma, primeira fonte e conclusão (textos vêm do núcleo Rust). */

import QRCode from 'qrcode';
import { accountRelayBase } from '../../core/account';
import type { LogicalKey } from '../../input/keys';
import type { Ctx, Screen } from '../ctx';
import { clear, h, LOGO_SVG } from '../dom';
import { setLang, tr, type Lang } from '../strings';
import { loadingIndicator } from '../loading';
import { REFRESH_ON_OPEN } from '../../core/storage';

/** Numeração como texto: TVs antigas podem não pintar marcadores ou pseudo-elementos. */
export function onboardingSteps(text: string): string[] {
  return text.split(/\s*[123]\.\s+/).filter(Boolean).map((step, i) => `${i + 1}. ${step.trim()}`);
}

type PhonePhase = 'idle' | 'creating' | 'waiting' | 'failed';
/** Tempo da confirmação na tela antes de seguir para o carregamento. */
const CONFIRM_MS = 2500;
interface Action { label: string; run: () => void; primary?: boolean; small?: boolean }

export class OnboardingScreen implements Screen {
  readonly el = h('div', { class: 'screen', style: { flexDirection: 'column' } });
  private idx = 0;
  private step = '';
  private phone: PhonePhase = 'idle';
  private qr = '';
  /** Primeira abertura: sem nenhuma fonte ao entrar. A lista que chegar conclui o assistente. */
  private readonly empty: boolean;
  private finished = false;

  constructor(
    private readonly ctx: Ctx,
    private readonly openAddSource: () => void,
    private readonly openAccount?: () => void,
  ) {
    this.empty = !ctx.snap().sources?.length;
    this.draw();
  }

  refresh(): void {
    const snap = this.ctx.snap();
    if (this.empty && !this.finished && snap.sources?.length && snap.onboarding.step !== 'language') {
      this.finished = true;
      // confirma na própria tela; concluir leva à Início, que mostra o carregamento
      setTimeout(() => this.ctx.dispatch({ type: 'onboarding_skip' }), CONFIRM_MS);
    }
    this.draw();
  }

  private child(): boolean {
    try {
      const state = JSON.parse(this.ctx.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      return !state.profiles.some(p => p.id === state.active && !p.child);
    } catch { return true; }
  }

  /** A sala de pareamento só é criada aqui, quando a pessoa escolhe o celular. */
  private startPhone(): void {
    const relay = this.ctx.relay;
    if (!relay?.enabled || this.phone === 'creating' || this.phone === 'waiting' || this.child()) return;
    this.phone = 'creating';
    this.draw();
    void relay.create().then(url => QRCode.toDataURL(url, { width: 400, margin: 4 })).then(src => {
      if (this.child()) { relay.revoke(); throw new Error('Profile changed'); }
      this.qr = src;
      this.phone = 'waiting';
      this.draw();
    }).catch(() => {
      this.phone = 'failed';
      this.idx = 0;
      this.draw();
    });
  }

  private firstRun(): boolean {
    if (this.finished) return true;
    const step = this.ctx.snap().onboarding.step;
    return this.empty && (step === 'welcome' || step === 'addsource');
  }

  private actions(): Action[] {
    const snap = this.ctx.snap();
    const t = (k: string) => this.ctx.core.raw.t(k);
    const a: Action[] = [];
    if (snap.onboarding.step === 'language') {
      for (const l of ['pt-BR', 'en', 'es'] as Lang[]) {
        a.push({
          label: l === 'pt-BR' ? 'Português' : l === 'en' ? 'English' : 'Español',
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
      if (this.ctx.relay?.enabled && !child && this.phone !== 'waiting') {
        a.push({ label: tr(this.phone === 'failed' ? 'first.retry' : 'first.phone'), run: () => this.startPhone(), primary: true });
      }
      a.push({ label: tr('first.type'), run: this.openAddSource, primary: !a.length });
      if (this.openAccount && !child && accountRelayBase(this.ctx.relayUrl)) a.push({ label: tr('first.account'), run: this.openAccount });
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
    const btns = acts.map((a, i) => h('span', { class: 'btn focusable' + (a.primary ? ' primary' : '') + (a.small ? ' small' : '') + (i === this.idx ? ' focus' : ''), text: a.label }));
    btns.forEach((b, i) => {
      b.addEventListener('mouseenter', () => {
        this.idx = i;
        btns.forEach((x, j) => x.classList.toggle('focus', j === i));
      });
      b.addEventListener('click', () => acts[i].run());
    });
    if (this.finished) {
      // o celular cria a fonte com um id próprio ('r…'); digitada na TV começa com 's'
      const received = this.phone !== 'idle' && !!snap.sources?.some(s => /^r/.test(s.id));
      this.el.appendChild(h('div', { class: 'center-box first-done' },
        h('h1', { text: tr(received ? 'first.received' : 'first.added') }),
        loadingIndicator(tr('first.loading'))));
      return;
    }
    if (this.firstRun()) {
      this.el.appendChild(this.firstRunView(acts, btns));
      return;
    }
    this.el.appendChild(
      h(
        'div',
        { class: 'center-box' },
        h('div', { html: LOGO_SVG, style: { fontSize: '110px' } }),
        h('h1', { text: snap.onboarding.title }),
        snap.onboarding.step === 'welcome'
          ? h('ol', { class: 'onboarding-steps' }, ...onboardingSteps(tr('onb.instructions')).map(step => h('li', { text: step })))
          : h('p', { text: snap.onboarding.body }),
        h('div', { class: 'btns', style: { justifyContent: 'center' } }, ...btns),
        h('div', { class: 'disclaimer', text: tr('onb.disclaimer') }),
      ),
    );
  }

  private firstRunView(acts: Action[], btns: HTMLElement[]): HTMLElement {
    const snap = this.ctx.snap();
    const phoneAvailable = !!this.ctx.relay?.enabled && !this.child();
    const steps = phoneAvailable ? ['first.step1', 'first.step2', 'first.step3'] : ['first.type_step1', 'first.type_step2', 'first.step3'];
    const panel = this.phone === 'creating' ? h('div', { class: 'first-phone' }, loadingIndicator(tr('relay.loading')))
      : this.phone === 'waiting' ? h('div', { class: 'first-phone' }, h('h2', { text: tr('relay.scan') }), h('img', { class: 'first-qr', attrs: { src: this.qr, alt: tr('relay.scan') } }), h('p', { text: tr('first.waiting') }))
      : this.phone === 'failed' ? h('div', { class: 'first-phone' }, h('h2', { text: tr('first.failed') }), h('p', { text: tr('first.failed_hint') }))
      : null;
    return h('div', { class: 'first-run' },
      h('div', { class: 'first-main' },
        h('div', { class: 'first-logo', html: LOGO_SVG }),
        h('h1', { text: snap.onboarding.title }),
        h('ol', { class: 'onboarding-steps' }, ...steps.map((key, i) => h('li', { text: `${i + 1}. ${tr(key)}` }))),
        h('div', { class: 'first-actions' }, ...btns.filter((_, i) => !acts[i].small)),
        h('div', { class: 'first-more' }, ...btns.filter((_, i) => acts[i].small)),
        h('div', { class: 'disclaimer', text: tr('onb.disclaimer') })),
      panel);
  }

  onKey(k: LogicalKey): boolean {
    if (this.finished) return true;
    const acts = this.actions();
    const vertical = this.firstRun();
    if (k === 'left' || (vertical && k === 'up')) this.idx = Math.max(0, this.idx - 1);
    else if (vertical && k === 'down') this.idx = Math.min(acts.length - 1, this.idx + 1);
    else if (k === 'right') this.idx = Math.min(acts.length - 1, this.idx + 1);
    else if (k === 'ok') {
      acts[this.idx]?.run();
      return true;
    } else if (k === 'back') {
      this.ctx.dispatch({ type: 'onboarding_back' });
      return true;
    } else return false;
    this.draw();
    return true;
  }
}
