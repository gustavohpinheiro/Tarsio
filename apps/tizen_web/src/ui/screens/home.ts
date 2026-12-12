/**
 * Início: área de destaque (hero) com a arte do item focado e faixas horizontais — Continuar
 * assistindo, Favoritos, Canais recentes, Filmes e Séries. Esqueletos enquanto carrega e estado
 * vazio com chamada para adicionar fonte. No Modo leve: sem imagens e sem transições.
 */

import type { LogicalKey } from '../../input/keys';
import { episodeTag, type ResumeEntry } from '../../core/resume';
import type { Item } from '../../types';
import { cardOfItem, cardOfResume, fillCard, type CardData } from '../cards';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { lazyImg, releaseImages } from '../img';
import { HRail } from '../rail';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { toggleWatched } from '../watched';

const CARD_W = 168;
const IMG_H = 252;
const CARD_H = IMG_H + 64;
const GAP = 20;
const BLOCK_H = 40 + CARD_H + 24 + 10;
const RAIL_W = 1544;

type RailId = 'continue' | 'favorites' | 'recent' | 'movies' | 'series';

interface RailItem {
  card: CardData;
  item?: Item;
  entry?: ResumeEntry;
  kind: Item['kind'];
  name: string;
  meta: string;
  plot: string;
  art?: string | null;
}

interface RailState {
  id: RailId;
  title: string;
  items: RailItem[];
  view: HRail<RailItem>;
}

export function activateItem(ctx: Ctx, it: Item): void {
  if (it.kind === 'vod' || it.kind === 'series') ctx.openDetail(it);
  else ctx.playItem(it.id);
}

function metaOf(it: Item): string {
  const kind = it.kind === 'live' ? tr('nav.live') : it.kind === 'vod' ? tr('nav.movies') : tr('nav.series');
  return [kind, it.year ? String(it.year) : '', it.rating ? `★ ${it.rating}` : ''].filter(Boolean).join('  ·  ');
}

function railItemOfItem(ctx: Ctx, it: Item): RailItem {
  return { card: cardOfItem(it, ctx.resume), item: it, kind: it.kind, name: it.name, meta: metaOf(it), plot: it.plot ?? '', art: it.kind === 'live' ? it.logo : it.cover || it.logo };
}

function railItemOfEntry(e: ResumeEntry): RailItem {
  const tag = episodeTag(e);
  const title = e.kind === 'episode' && e.series ? e.series : e.name;
  return { card: cardOfResume(e), entry: e, kind: e.kind === 'episode' ? 'episode' : 'vod', name: title, meta: [tag, tag ? e.name : '', Math.round((e.pos / Math.max(1, e.dur)) * 100) + '%'].filter(Boolean).join('  ·  '), plot: '', art: e.img };
}

export class HomeScreen extends MainScreen {
  private rails: RailState[] = [];
  private r = 0;
  private cta: HTMLElement | null = null;
  private hero!: HTMLElement;
  private heroBg!: HTMLElement;
  private heroTitle!: HTMLElement;
  private heroMeta!: HTMLElement;
  private heroPlot!: HTMLElement;
  private stack!: HTMLElement;
  private heroTimer: ReturnType<typeof setTimeout> | undefined;
  private heroKey = '';
  private sig = '';

  constructor(ctx: Ctx) {
    super(ctx, 'home');
    this.build();
  }

  refresh(): void {
    this.build();
  }

  onHide(): void {
    if (this.heroTimer) clearTimeout(this.heroTimer);
    for (const r of this.rails) r.view.setItems([]);
  }

  private signature(): string {
    const snap = this.ctx.snap();
    const c = snap.counts;
    const cont = this.ctx.resume.continueList(12).map((e) => `${e.id}@${e.pos}`).join(',');
    const fav = this.ctx.core.favorites(12).map((i) => i.id).join(',');
    const rec = this.ctx.resume.recentLive(12).map((i) => i.id).join(',');
    return [snap.sources.length, c.live, c.vod, c.series, this.ctx.isLoading() ? 1 : 0, this.ctx.isLight() ? 1 : 0, cont, fav, rec, this.ctx.resume.watchedIds().length].join('|');
  }

  private build(): void {
    const snap = this.ctx.snap();
    const sig = this.signature();
    if (sig === this.sig && this.rails.length + (this.cta ? 1 : 0) > 0) return; // nada mudou
    this.sig = sig;
    if (this.heroTimer) clearTimeout(this.heroTimer);
    clear(this.content);
    this.rails = [];
    this.cta = null;
    this.heroKey = '';
    if (snap.sources.length === 0) {
      const t = this.ctx.core.raw.t.bind(this.ctx.core.raw);
      this.cta = h('span', { class: 'btn primary focusable', text: tr('empty.cta') });
      this.cta.addEventListener('mouseenter', () => this.enterContent());
      this.cta.addEventListener('click', () => this.ctx.go('settings'));
      this.content.appendChild(
        h(
          'div',
          { class: 'center-box' },
          h('div', { class: 'empty-art', html: '<svg viewBox="0 0 64 64" width="1em" height="1em"><rect x="6" y="14" width="52" height="34" rx="5" fill="none" stroke="currentColor" stroke-width="3"/><path d="M22 54h20M32 48v6" stroke="currentColor" stroke-width="3" stroke-linecap="round"/><path d="M27 24l12 7-12 7z" fill="currentColor"/></svg>' }),
          h('h1', { text: t('empty.title') }),
          h('p', { text: t('empty.body') }),
          h('p', { text: t('empty.hint') }),
          this.cta,
          h('div', { class: 'disclaimer', text: tr('onb.disclaimer') }),
        ),
      );
      this.cta.classList.toggle('focus', this.zone === 'content');
      this.settleFocus();
      return;
    }

    const light = this.ctx.isLight();
    this.heroBg = h('div', { class: 'hero-bg' });
    this.heroTitle = h('div', { class: 'hero-title ell' });
    this.heroMeta = h('div', { class: 'hero-meta ell' });
    this.heroPlot = h('div', { class: 'hero-plot' });
    this.hero = h('div', { class: 'hero' }, this.heroBg, h('div', { class: 'hero-info' }, this.heroTitle, this.heroMeta, this.heroPlot));
    this.stack = h('div', { class: 'rails-stack' });
    const viewport = h('div', { class: 'rails-view' }, this.stack);
    viewport.addEventListener(
      'wheel',
      (e) => {
        if (e.defaultPrevented || this.rails.length < 2) return;
        e.preventDefault();
        this.enterContent();
        this.moveRail((e as WheelEvent).deltaY > 0 ? 1 : -1);
      },
      { passive: false },
    );
    this.content.appendChild(this.hero);
    this.content.appendChild(viewport);

    const defs = this.railDefs();
    for (let ri = 0; ri < defs.length; ri++) {
      const d = defs[ri];
      const view = new HRail<RailItem>({
        cardW: CARD_W,
        cardH: CARD_H,
        gap: GAP,
        viewportW: RAIL_W,
        render: (el, it) => fillCard(el, it.card, { w: CARD_W, imgH: IMG_H, light }),
        onHover: (i) => {
          this.enterContent();
          this.focusRail(this.rails.findIndex((x) => x.view === view), i, false);
        },
        onPick: (i) => {
          this.focusRail(this.rails.findIndex((x) => x.view === view), i, false);
          this.activate();
        },
      });
      view.setItems(d.items);
      this.rails.push({ id: d.id, title: d.title, items: d.items, view });
      this.stack.appendChild(h('div', { class: 'rail-block' }, h('h2', { class: 'rail-title', text: d.title }), view.el));
    }

    if (this.rails.length === 0) {
      // sem nada ainda: esqueletos enquanto carrega, ou dica
      if (this.ctx.isLoading() || snap.counts.live + snap.counts.vod + snap.counts.series === 0) {
        for (let i = 0; i < 2; i++) {
          const row = h('div', { class: 'skel-row' });
          for (let k = 0; k < 8; k++) row.appendChild(h('div', { class: 'skel-card' }));
          this.stack.appendChild(h('div', { class: 'rail-block' }, h('div', { class: 'skel-title' }), row));
        }
        this.heroTitle.textContent = tr('common.loading');
      } else {
        this.heroTitle.textContent = tr('nav.home');
        this.heroPlot.textContent = tr('home.hint');
      }
    } else {
      this.heroMeta.textContent = tr('home.counts', { live: snap.counts.live, vod: snap.counts.vod, series: snap.counts.series });
    }
    this.r = Math.max(0, Math.min(this.r, this.rails.length - 1));
    this.paint();
    this.settleFocus();
  }

  private railDefs(): { id: RailId; title: string; items: RailItem[] }[] {
    const c = this.ctx;
    const defs: { id: RailId; title: string; items: RailItem[] }[] = [
      { id: 'continue', title: tr('home.continue'), items: c.resume.continueList(12).map(railItemOfEntry) },
      { id: 'favorites', title: tr('home.favorites'), items: c.core.favorites(12).map((i) => railItemOfItem(c, i)) },
      {
        id: 'recent',
        title: tr('home.recent'),
        items: c.resume
          .recentLive(12)
          .map((r) => c.core.item(r.id))
          .filter((i): i is Item => !!i)
          .map((i) => railItemOfItem(c, i)),
      },
      { id: 'movies', title: tr('home.movies'), items: c.core.page('vod', '', 0, 12).items.map((i) => railItemOfItem(c, i)) },
      { id: 'series', title: tr('home.series'), items: c.core.page('series', '', 0, 12).items.map((i) => railItemOfItem(c, i)) },
    ];
    return defs.filter((d) => d.items.length > 0);
  }

  protected zoneChanged(): void {
    this.cta?.classList.toggle('focus', this.zone === 'content');
    this.paint();
  }

  private focusRail(ri: number, i: number, scroll: boolean): void {
    if (ri < 0 || ri >= this.rails.length) return;
    this.r = ri;
    this.rails[ri].view.setFocus(i, scroll);
    this.paint();
  }

  private moveRail(d: number): void {
    const n = Math.max(0, Math.min(this.rails.length - 1, this.r + d));
    if (n === this.r) return;
    const idx = this.rails[this.r].view.focusIndex;
    this.r = n;
    const v = this.rails[n].view;
    v.setFocus(v.focusIndex >= 0 ? v.focusIndex : Math.min(idx, v.length - 1));
    this.paint();
  }

  /** Foco visual + deslocamento vertical das faixas + hero. */
  private paint(): void {
    if (this.stack) this.stack.style.transform = `translateY(${-Math.min(this.r, Math.max(0, this.rails.length - 1)) * BLOCK_H}px)`;
    this.rails.forEach((r, i) => {
      if (this.zone === 'content' && i === this.r && r.view.focusIndex < 0) r.view.setFocus(0);
      r.view.setActive(this.zone === 'content' && i === this.r);
    });
    this.scheduleHero();
  }

  private current(): RailItem | undefined {
    const r = this.rails[this.r];
    return r ? r.items[r.view.focusIndex] : undefined;
  }

  /** Atualiza o destaque (com pequena espera para não carregar imagem a cada tecla). */
  private scheduleHero(): void {
    const it = this.current();
    const key = it ? it.card.id : '';
    if (key === this.heroKey) return;
    this.heroKey = key;
    if (this.heroTimer) clearTimeout(this.heroTimer);
    this.heroTimer = setTimeout(() => this.drawHero(), this.ctx.isLight() ? 60 : 140);
  }

  private drawHero(): void {
    const it = this.current();
    if (!it || !this.heroBg) return;
    releaseImages(this.heroBg);
    this.heroBg.textContent = '';
    this.heroTitle.textContent = it.name;
    this.heroMeta.textContent = it.meta;
    this.heroPlot.textContent = it.plot;
    if (it.art && !this.ctx.isLight()) this.heroBg.appendChild(lazyImg(it.art, 360, 300, 'hero-photo'));
  }

  private activate(): void {
    const it = this.current();
    if (!it) return;
    if (it.entry) this.ctx.playItem(it.entry.id, 'resume');
    else if (it.item) activateItem(this.ctx, it.item);
  }

  protected contentKey(k: LogicalKey): boolean {
    if (this.cta) {
      if (k === 'ok') {
        this.ctx.go('settings');
        return true;
      }
      return false;
    }
    if (this.rails.length === 0) return false;
    const view = this.rails[this.r].view;
    switch (k) {
      case 'right':
        view.setFocus(view.focusIndex + 1);
        break;
      case 'left':
        if (view.focusIndex <= 0) return false;
        view.setFocus(view.focusIndex - 1);
        break;
      case 'down':
        this.moveRail(1);
        break;
      case 'up':
        this.moveRail(-1);
        break;
      case 'ok':
        this.activate();
        return true;
      case 'yellow': {
        const it = this.current();
        if (it && it.item && it.item.kind !== 'live') {
          toggleWatched(this.ctx, it.item);
          this.sig = '';
          this.build();
        }
        return true;
      }
      case 'red': {
        const rs = this.rails[this.r];
        const it = this.current();
        if (!it) return true;
        if (rs.id === 'continue' && it.entry) {
          this.ctx.resume.remove(it.entry.id);
          this.ctx.toast(tr('cont.removed'));
        } else if (it.item) {
          const on = this.ctx.core.raw.toggle_favorite(it.item.id);
          this.ctx.persistUser();
          this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        }
        this.sig = '';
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
