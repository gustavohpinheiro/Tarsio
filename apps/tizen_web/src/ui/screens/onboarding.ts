// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Primeira execução: boas-vindas, idioma, primeira fonte e conclusão (textos vêm do núcleo Rust). */

import type { LogicalKey } from '../../input/keys';
import type { Ctx, Screen } from '../ctx';
import { clear, h, LOGO_SVG } from '../dom';
import { setLang, tr, type Lang } from '../strings';
import { REFRESH_ON_OPEN } from '../../core/storage';

/** Numeração como texto: TVs antigas podem não pintar marcadores ou pseudo-elementos. */
export function onboardingSteps(text: string): string[] {
  return text.split(/\s*[123]\.\s+/).filter(Boolean).map((step, i) => `${i + 1}. ${step.trim()}`);
}

export class OnboardingScreen implements Screen {
  readonly el = h('div', { class: 'screen', style: { flexDirection: 'column' } });
  private idx = 0;

  constructor(
    private readonly ctx: Ctx,
    private readonly openAddSource: () => void,
  ) {
    this.draw();
  }

  refresh(): void {
    this.draw();
  }

  private actions(): { label: string; run: () => void; primary?: boolean }[] {
    const snap = this.ctx.snap();
    const t = (k: string) => this.ctx.core.raw.t(k);
    const a: { label: string; run: () => void; primary?: boolean }[] = [];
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
    if (snap.onboarding.step === 'welcome' && demoUrl && /^https?:\/\//i.test(demoUrl)) {
      a.push({ label: tr('onb.demo'), run: () => this.ctx.dispatch({ type: 'add_source', source: { id: 'demo', name: tr('onb.demo'), kind: 'm3u_url', url: demoUrl, username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN } }) });
    }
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
    const acts = this.actions();
    this.idx = Math.min(this.idx, acts.length - 1);
    const btns = acts.map((a, i) => h('span', { class: 'btn focusable' + (a.primary ? ' primary' : '') + (i === this.idx ? ' focus' : ''), text: a.label }));
    btns.forEach((b, i) => {
      b.addEventListener('mouseenter', () => {
        this.idx = i;
        btns.forEach((x, j) => x.classList.toggle('focus', j === i));
      });
      b.addEventListener('click', () => acts[i].run());
    });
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

  onKey(k: LogicalKey): boolean {
    const acts = this.actions();
    if (k === 'left') this.idx = Math.max(0, this.idx - 1);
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
