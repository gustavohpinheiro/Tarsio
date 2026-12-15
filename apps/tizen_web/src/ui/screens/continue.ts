/** Continuar assistindo: filmes e episódios em andamento (>= 30 s e < 95 %), mais recentes primeiro. */

import type { LogicalKey } from '../../input/keys';
import type { ResumeEntry } from '../../core/resume';
import { cardOfContinue, fillCard, resolveContinueItem } from '../cards';
import type { Ctx } from '../ctx';
import { h } from '../dom';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { moveInGrid, VirtualView } from '../virtual';
import { toggleWatched, watchToggleClick } from '../watched';
import { activateItem } from './home';

const COLS = 6;
const CELL_W = 250;
const CELL_H = 424;

export class ContinueScreen extends MainScreen {
  private entries: ResumeEntry[] = [];
  private grid: VirtualView<ResumeEntry>;
  private empty: HTMLElement;
  private hint: HTMLElement;
  private sig = '';

  constructor(ctx: Ctx) {
    super(ctx, 'continue');
    this.grid = new VirtualView<ResumeEntry>({
      rowH: CELL_H,
      cellW: CELL_W,
      cols: COLS,
      viewportH: 848,
      cellClass: 'poster focusable',
      focusRerender: () => this.ctx.isLight(),
      showPosition: true,
      render: (el, e, i) => {
        el.style.width = `${CELL_W - 24}px`;
        el.style.height = `${CELL_H - 16}px`;
        if (!e) {
          el.textContent = '';
          return;
        }
        const light = this.ctx.isLight() && !(i === this.grid?.focusIndex && this.zone === 'content');
        const item = resolveContinueItem(this.ctx.core, e);
        const card = cardOfContinue(e, item, this.ctx.resume);
        fillCard(el, card, { w: CELL_W - 24, imgH: 336, light });
        el.appendChild(h('span', { class: card.toggle ? 'card-x card-x-paired' : 'card-x', text: '✕', attrs: { title: tr('cont.remove') } }));
        if (item) {
          el.appendChild(h('span', { class: card.toggle ? 'card-i card-i-paired' : 'card-i', text: 'i', attrs: { title: tr('cont.details') } }));
        }
      },
      onHover: (i) => {
        this.enterContent();
        this.grid.setFocus(i, false);
      },
      onPick: (i) => {
        this.grid.setFocus(i, false);
        this.resumeAt(i);
      },
    });
    watchToggleClick(this.grid.el, (n) => this.grid.indexOf(n), (i) => this.toggleAt(i));
    // o ✕ remove da lista e o ⓘ abre os detalhes (capturam antes do clique de "retomar")
    this.grid.el.addEventListener(
      'click',
      (ev) => {
        const t = ev.target as HTMLElement;
        if (!t || !t.classList) return;
        if (t.classList.contains('card-x')) {
          ev.stopPropagation();
          const i = this.grid.indexOf(t);
          if (i >= 0) this.removeAt(i);
        } else if (t.classList.contains('card-i')) {
          ev.stopPropagation();
          const i = this.grid.indexOf(t);
          if (i >= 0) this.openDetailAt(i);
        }
      },
      true,
    );
    this.empty = h(
      'div',
      { class: 'empty-state' },
      h('div', { class: 'empty-art', html: '<svg viewBox="0 0 64 64" width="1em" height="1em"><circle cx="32" cy="32" r="24" fill="none" stroke="currentColor" stroke-width="3"/><path d="M26 22l16 10-16 10z" fill="currentColor"/></svg>' }),
      h('p', { text: tr('cont.empty') }),
    );
    this.hint = h('div', { class: 'muted hint-line', text: tr('cont.hint') });
    this.content.appendChild(h('h1', { text: tr('cont.title') }));
    this.content.appendChild(this.grid.el);
    this.content.appendChild(this.empty);
    this.content.appendChild(this.hint);
    this.build();
  }

  refresh(): void {
    const c = this.ctx.snap().counts;
    const sig = `${this.ctx.stateRevision()}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    if (sig === this.sig) return;
    this.build();
  }

  private build(): void {
    const c = this.ctx.snap().counts;
    this.sig = `${this.ctx.stateRevision()}|${c.vod}|${c.series}|${this.ctx.isLight() ? 1 : 0}`;
    const keep = this.grid.focusIndex;
    this.entries = this.ctx.resume.continueList(60).filter(e => this.ctx.core.raw.can_access_resume(e.id, e.seriesId ?? ''));
    this.grid.setData(this.entries.length, (i) => this.entries[i]);
    if (this.entries.length > 0) this.grid.setFocus(Math.max(0, Math.min(keep, this.entries.length - 1)));
    this.empty.style.display = this.entries.length ? 'none' : 'flex';
    this.grid.el.style.display = this.entries.length ? '' : 'none';
    this.hint.style.display = this.entries.length ? '' : 'none';
    this.grid.setActive(this.zone === 'content');
    this.settleFocus();
  }

  protected zoneChanged(): void {
    this.grid.setActive(this.zone === 'content');
    if (this.ctx.isLight()) this.grid.rerender(this.grid.focusIndex);
  }

  private resumeAt(i: number): void {
    const e = this.entries[i];
    if (e) this.ctx.playItem(e.id, 'resume');
  }

  private openDetailAt(i: number): void {
    const e = this.entries[i];
    if (!e) return;
    const item = resolveContinueItem(this.ctx.core, e);
    if (item) activateItem(this.ctx, item);
  }

  private toggleAt(i: number): void {
    const e = this.entries[i];
    if (!e) return;
    const item = resolveContinueItem(this.ctx.core, e);
    if (!item || item.kind === 'live') return;
    void toggleWatched(this.ctx, item).then(() => this.build()).catch(() => this.ctx.toast('Não foi possível carregar os episódios'));
  }

  private removeAt(i: number): void {
    const e = this.entries[i];
    if (!e) return;
    this.ctx.resume.remove(e.id);
    this.ctx.toast(tr('cont.removed'));
    this.build();
  }

  protected contentKey(k: LogicalKey): boolean {
    const g = this.grid;
    switch (k) {
      case 'up':
      case 'down':
      case 'left':
      case 'right': {
        const n = moveInGrid(g.focusIndex, k, COLS, g.itemCount);
        if (n === null) return k !== 'left';
        g.setFocus(n);
        return true;
      }
      case 'ch_up':
      case 'ch_down':
        g.setFocus(g.focusIndex + (k === 'ch_up' ? -COLS * 2 : COLS * 2));
        return true;
      case 'ok':
        this.resumeAt(g.focusIndex);
        return true;
      case 'info':
      case 'menu':
        this.openDetailAt(g.focusIndex);
        return true;
      case 'yellow':
        this.toggleAt(g.focusIndex);
        return true;
      case 'red':
        this.removeAt(g.focusIndex);
        return true;
      default:
        return false;
    }
  }
}
