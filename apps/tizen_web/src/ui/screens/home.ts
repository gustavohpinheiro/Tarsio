/** Início: faixas "Continuar assistindo" e "Favoritos", resumo das fontes e estado vazio. */

import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';

export function cardFor(it: Item, withLogos: boolean): HTMLElement {
  const url = it.cover || it.logo;
  const img = h('div', { class: 'img' + (it.kind === 'live' ? ' wide' : '') });
  if (url && withLogos) img.style.backgroundImage = `url("${url.replace(/"/g, '%22')}")`;
  else img.textContent = it.name.slice(0, 2).toUpperCase();
  const cap = h('div', { class: 'cap ell', text: it.kind === 'live' && it.n ? `${it.n}  ${it.name}` : it.name });
  const card = h('div', { class: 'card focusable' }, img, cap);
  if (it.pos && it.dur) {
    card.appendChild(h('div', { class: 'mini-progress' }, h('i', { style: { width: `${Math.min(100, (it.pos / it.dur) * 100)}%` } })));
  }
  return card;
}

export function activateItem(ctx: Ctx, it: Item): void {
  if (it.kind === 'vod' || it.kind === 'series') ctx.openDetail(it);
  else ctx.playItem(it.id);
}

export class HomeScreen extends MainScreen {
  private rails: { title: string; items: Item[] }[] = [];
  private r = 0;
  private c = 0;
  private cards: HTMLElement[][] = [];
  private cta: HTMLElement | null = null;

  constructor(ctx: Ctx) {
    super(ctx, 'home');
    this.build();
  }

  refresh(): void {
    this.build();
  }

  private build(): void {
    const snap = this.ctx.snap();
    clear(this.content);
    this.cards = [];
    this.cta = null;
    if (snap.sources.length === 0) {
      const t = this.ctx.core.raw.t.bind(this.ctx.core.raw);
      this.cta = h('span', { class: 'btn primary focusable', text: tr('empty.cta') });
      this.content.appendChild(
        h(
          'div',
          { class: 'center-box' },
          h('h1', { text: t('empty.title') }),
          h('p', { text: t('empty.body') }),
          h('p', { text: t('empty.hint') }),
          this.cta,
          h('div', { class: 'disclaimer', text: tr('onb.disclaimer') }),
        ),
      );
      this.paint();
      return;
    }
    const c = snap.counts;
    this.content.appendChild(h('h1', { text: tr('nav.home') }));
    this.content.appendChild(h('div', { class: 'muted', style: { marginTop: '-12px', marginBottom: '22px', fontSize: '24px' }, text: tr('home.counts', { live: c.live, vod: c.vod, series: c.series }) }));
    this.rails = [
      { title: tr('home.continue'), items: this.ctx.core.continueWatching(12) },
      { title: tr('home.favorites'), items: this.ctx.core.favorites(12) },
    ].filter((r) => r.items.length > 0);
    for (const rail of this.rails) {
      const row = h('div', { class: 'rail-row' });
      const cs = rail.items.map((it) => cardFor(it, snap.settings.logos));
      cs.forEach((x) => row.appendChild(x));
      this.cards.push(cs);
      this.content.appendChild(h('div', { class: 'rail' }, h('h2', { text: rail.title }), row));
    }
    if (this.rails.length === 0) {
      this.content.appendChild(h('div', { class: 'muted', style: { fontSize: '26px' }, text: tr('home.hint') }));
    }
    this.r = Math.min(this.r, Math.max(0, this.cards.length - 1));
    this.c = Math.min(this.c, Math.max(0, (this.cards[this.r]?.length ?? 1) - 1));
    this.paint();
    this.settleFocus();
  }

  protected zoneChanged(): void {
    this.paint();
  }

  private paint(): void {
    this.cta?.classList.toggle('focus', this.zone === 'content');
    this.cards.forEach((row, ri) =>
      row.forEach((el, ci) => el.classList.toggle('focus', this.zone === 'content' && ri === this.r && ci === this.c)),
    );
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.cta) {
      if (k === 'ok') {
        this.ctx.go('settings');
        return true;
      }
      return false;
    }
    if (this.cards.length === 0) return false;
    const row = this.cards[this.r];
    switch (k) {
      case 'right':
        this.c = Math.min(row.length - 1, this.c + 1);
        break;
      case 'left':
        if (this.c === 0) return false;
        this.c -= 1;
        break;
      case 'down':
        this.r = Math.min(this.cards.length - 1, this.r + 1);
        this.c = Math.min(this.c, this.cards[this.r].length - 1);
        break;
      case 'up':
        this.r = Math.max(0, this.r - 1);
        this.c = Math.min(this.c, this.cards[this.r].length - 1);
        break;
      case 'ok':
        activateItem(this.ctx, this.rails[this.r].items[this.c]);
        return true;
      case 'red': {
        const it = this.rails[this.r].items[this.c];
        const on = this.ctx.core.raw.toggle_favorite(it.id);
        this.ctx.persistUser();
        this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        this.build();
        return true;
      }
      default:
        return false;
    }
    this.paint();
    return true;
  }
}
