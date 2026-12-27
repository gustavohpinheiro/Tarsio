// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Base das telas principais: menu lateral + área de conteúdo, alternando o foco entre os dois. */

import { isDesktopShell } from '../core/net';
import type { LogicalKey } from '../input/keys';
import type { Ctx, Route, Screen } from './ctx';
import { h, ICONS, LOGO_SVG } from './dom';
import { tr } from './strings';
import { isMobileUi, isTouchUi } from './touch';
import { avatarImage, type Avatar } from './avatar';

export const MENU: { route: Route; icon: string; key: string }[] = [
  { route: 'home', icon: 'home', key: 'nav.home' },
  { route: 'live', icon: 'live', key: 'nav.live' },
  { route: 'movies', icon: 'movies', key: 'nav.movies' },
  { route: 'series', icon: 'series', key: 'nav.series' },
  { route: 'continue', icon: 'play', key: 'nav.continue' },
  { route: 'watched', icon: 'watched', key: 'nav.watched' },
  { route: 'guide', icon: 'guide', key: 'nav.guide' },
  { route: 'favorites', icon: 'favorites', key: 'nav.favorites' },
  { route: 'recordings', icon: 'record', key: 'nav.recordings' },
  { route: 'search', icon: 'search', key: 'nav.search' },
  { route: 'settings', icon: 'settings', key: 'nav.settings' },
];

export abstract class MainScreen implements Screen {
  readonly el: HTMLElement;
  protected readonly content: HTMLElement;
  protected zone: 'menu' | 'content' = 'content';
  private menuIdx: number;
  private visibleMenu: typeof MENU;
  private items: HTMLElement[] = [];

  constructor(
    protected readonly ctx: Ctx,
    readonly route: Route,
    startInMenu = false,
    /** Menu só com ícones (abre por cima do conteúdo ao receber foco): sobra largura para colunas. */
    compactMenu = false,
  ) {
    const profileState = JSON.parse(ctx.core.raw.profiles()) as { active: string; profiles: { id: string; name: string; child?: boolean; has_pin: boolean; avatar?: Avatar }[] };
    const profile = profileState.profiles.find(p => p.id === profileState.active);
    this.visibleMenu = MENU.filter((m) => !(m.route === 'recordings' && (profile?.child || isDesktopShell())));
    this.menuIdx = Math.max(0, this.visibleMenu.findIndex((m) => m.route === route));
    this.content = h('div', { class: 'content' });
    const menu = h('div', { class: 'menu' }, h('div', { class: 'brand', html: `${LOGO_SVG}<span class="brand-words"><strong>TARSIO</strong><small>OPEN IPTV PLAYER</small></span>` }));
    this.visibleMenu.forEach((m, i) => {
      const it = h('div', { class: 'menu-item focusable' + (m.route === 'settings' ? ' menu-settings' : ''), html: `${ICONS[m.icon]}<span>${tr(m.key)}</span>`, attrs: { title: tr(m.key), 'aria-label': tr(m.key) } });
      // mouse: passar por cima foca; clicar abre (o D-pad continua valendo: o foco é um só)
      it.addEventListener('mouseenter', () => {
        if (this.zone === 'menu' && this.menuIdx === i) return;
        this.menuIdx = i;
        this.setZone('menu');
      });
      it.addEventListener('click', () => {
        this.menuIdx = i;
        if (m.route === this.route) this.setZone('content');
        else this.ctx.go(m.route);
      });
      this.items.push(it);
      menu.appendChild(it);
    });
    if (profile) {
      const index = this.items.length;
      const item = h('div', { class: 'menu-item menu-profile focusable', attrs: { title: profile.name, 'aria-label': profile.name } }, profile.avatar ? avatarImage(profile.avatar, profile.name) : h('div', { class: 'menu-profile-fallback', text: profile.name.slice(0, 1).toUpperCase() }), h('span', { class: 'ell', text: profile.name }), h('span', { class: 'anonymous-badge', text: '◉ ' + tr('anonymous.badge') }));
      item.addEventListener('mouseenter', () => { this.menuIdx = index; this.setZone('menu'); });
      item.addEventListener('click', () => this.openProfiles());
      this.items.push(item);
      menu.appendChild(item);
    }
    if (route !== 'home') {
      const back = h('div', { class: 'menu-back', text: tr('nav.back_btn') });
      back.addEventListener('click', () => this.ctx.pressBack());
      menu.appendChild(back);
    }
    this.el = h('div', { class: `screen screen-${route}${compactMenu ? ' compact-menu' : ''}` }, menu, this.content);
    // mouse: sair do menu recolhido o fecha (o foco volta ao conteúdo)
    if (compactMenu) menu.addEventListener('mouseleave', () => this.enterContent());
    // no toque não há hover: tocar no conteúdo é o que leva o foco para ele
    if (isTouchUi()) this.content.addEventListener('click', () => this.enterContent(), true);
    if (startInMenu) this.zone = 'menu';
    this.paintMenu();
  }

  protected setZone(z: 'menu' | 'content'): void {
    this.zone = z;
    this.paintMenu();
    this.zoneChanged();
  }

  /** O ponteiro entrou na área de conteúdo: o foco passa para lá (sem rolar nada). */
  protected enterContent(): void {
    if (this.zone !== 'content') this.setZone('content');
  }

  /** Há algo na área de conteúdo que possa receber foco? */
  protected hasFocusTarget(): boolean {
    return this.content.querySelector('.focusable') !== null;
  }

  /**
   * Regra "foco sempre visível": sem elementos focáveis na área de conteúdo (Início sem
   * faixas, Favoritos vazio, Guia sem canais...), o foco fica no menu lateral.
   */
  protected settleFocus(): void {
    if (this.zone === 'content' && !this.hasFocusTarget()) this.setZone('menu');
  }

  onShow(): void {
    this.settleFocus();
    this.revealMenuItem();
  }

  /** Celular em pé: a barra de baixo rola de lado, e o item desta tela tem de aparecer nela. */
  private revealMenuItem(): void {
    const menu = this.items[this.menuIdx]?.parentElement;
    if (!menu || !isMobileUi() || menu.scrollWidth <= menu.clientWidth) return;
    const item = this.items[this.menuIdx]!.getBoundingClientRect();
    menu.scrollLeft += item.left + item.width / 2 - (menu.getBoundingClientRect().left + menu.clientWidth / 2);
  }

  /** Gancho para as subclasses pintarem o foco da área de conteúdo. */
  protected zoneChanged(): void {
    /* opcional */
  }

  private openProfiles(): void {
    const state = JSON.parse(this.ctx.core.raw.profiles()) as { active: string; profiles: { id: string; name: string; has_pin: boolean; avatar?: Avatar }[] };
    this.ctx.modal.choose(tr('profile.select'), [
      ...state.profiles.map(p => ({ label: (p.has_pin ? '🔒 ' : '') + p.name, avatar: p.avatar, value: p.id, selected: p.id === state.active })),
      ...(this.ctx.core.raw.anonymous && this.ctx.core.raw.set_anonymous ? [{ label: tr('anonymous.mode') + ': ' + tr(this.ctx.core.raw.anonymous() ? 'common.on' : 'common.off'), value: '__anonymous__', selected: false }] : []),
    ], id => {
      if (id !== '__anonymous__') { this.ctx.selectProfile(id); return; }
      if (this.ctx.core.raw.anonymous?.()) this.ctx.setAnonymous?.(false);
      else this.ctx.modal.confirm(tr('anonymous.confirm_title'), () => this.ctx.setAnonymous?.(true), undefined, true, undefined, tr('anonymous.description'));
    }, () => this.ctx.discardHomeLink?.());
  }

  private paintMenu(): void {
    this.el?.classList.toggle('menu-open', this.zone === 'menu');
    for (let i = 0; i < this.items.length; i++) {
      const it = this.items[i];
      const current = i < this.visibleMenu.length && this.visibleMenu[i].route === this.route;
      it.classList.toggle('current', current);
      if (current) it.setAttribute?.('aria-current', 'page');
      else it.removeAttribute?.('aria-current');
      it.classList.toggle('focus', this.zone === 'menu' && i === this.menuIdx);
    }
  }

  /** Tecla na área de conteúdo; `false` deixa a base tratar (esquerda/voltar -> menu). */
  protected abstract contentKey(k: LogicalKey): boolean;

  onKey(k: LogicalKey): boolean {
    this.settleFocus();
    if (this.zone === 'menu') {
      switch (k) {
        case 'up':
          this.menuIdx = Math.max(0, this.menuIdx - 1);
          break;
        case 'down':
          this.menuIdx = Math.min(this.items.length - 1, this.menuIdx + 1);
          break;
        case 'right':
          this.setZone('content');
          return true;
        case 'ok': {
          if (this.menuIdx >= this.visibleMenu.length) { this.openProfiles(); return true; }
          const target = this.visibleMenu[this.menuIdx].route;
          if (target === this.route) this.setZone('content');
          else this.ctx.go(target);
          return true;
        }
        case 'back':
          if (this.route !== 'home') this.ctx.go('home');
          return true;
        default:
          return false;
      }
      this.paintMenu();
      return true;
    }
    if (this.contentKey(k)) return true;
    if (k === 'left' || k === 'back') {
      this.setZone('menu');
      return true;
    }
    return false;
  }
}
