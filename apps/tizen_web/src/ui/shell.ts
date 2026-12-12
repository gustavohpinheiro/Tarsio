/** Base das telas principais: menu lateral + área de conteúdo, alternando o foco entre os dois. */

import type { LogicalKey } from '../input/keys';
import type { Ctx, Route, Screen } from './ctx';
import { h, ICONS, LOGO_SVG } from './dom';
import { tr } from './strings';

export const MENU: { route: Route; icon: string; key: string }[] = [
  { route: 'home', icon: 'home', key: 'nav.home' },
  { route: 'live', icon: 'live', key: 'nav.live' },
  { route: 'movies', icon: 'movies', key: 'nav.movies' },
  { route: 'series', icon: 'series', key: 'nav.series' },
  { route: 'guide', icon: 'guide', key: 'nav.guide' },
  { route: 'favorites', icon: 'favorites', key: 'nav.favorites' },
  { route: 'search', icon: 'search', key: 'nav.search' },
  { route: 'settings', icon: 'settings', key: 'nav.settings' },
];

export abstract class MainScreen implements Screen {
  readonly el: HTMLElement;
  protected readonly content: HTMLElement;
  protected zone: 'menu' | 'content' = 'content';
  private menuIdx: number;
  private items: HTMLElement[] = [];

  constructor(
    protected readonly ctx: Ctx,
    readonly route: Route,
    startInMenu = false,
  ) {
    this.menuIdx = Math.max(0, MENU.findIndex((m) => m.route === route));
    this.content = h('div', { class: 'content' });
    const menu = h('div', { class: 'menu' }, h('div', { class: 'brand', html: LOGO_SVG + '<span>Tarsio</span>' }));
    for (const m of MENU) {
      const it = h('div', { class: 'menu-item focusable', html: `${ICONS[m.icon]}<span>${tr(m.key)}</span>` });
      this.items.push(it);
      menu.appendChild(it);
    }
    this.el = h('div', { class: 'screen' }, menu, this.content);
    if (startInMenu) this.zone = 'menu';
    this.paintMenu();
  }

  protected setZone(z: 'menu' | 'content'): void {
    this.zone = z;
    this.paintMenu();
    this.zoneChanged();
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
  }

  /** Gancho para as subclasses pintarem o foco da área de conteúdo. */
  protected zoneChanged(): void {
    /* opcional */
  }

  private paintMenu(): void {
    this.items.forEach((it, i) => {
      it.classList.toggle('current', MENU[i].route === this.route);
      it.classList.toggle('focus', this.zone === 'menu' && i === this.menuIdx);
    });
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
          this.menuIdx = Math.min(MENU.length - 1, this.menuIdx + 1);
          break;
        case 'right':
          this.setZone('content');
          return true;
        case 'ok': {
          const target = MENU[this.menuIdx].route;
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
