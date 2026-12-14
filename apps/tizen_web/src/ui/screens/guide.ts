/** Guia: grade tempo x canais virtualizada (só as linhas visíveis existem no DOM). */

import type { LogicalKey } from '../../input/keys';
import type { Item, ProgramInfo } from '../../types';
import type { Ctx } from '../ctx';
import { clear, h } from '../dom';
import { MainScreen } from '../shell';
import { fmtClock, tr } from '../strings';
import { PageCache, VirtualView } from '../virtual';

const WINDOW_MIN = 180;
const SLOTS_W = 1180;
const PPM = SLOTS_W / WINDOW_MIN; // pixels por minuto

/** Início da janela alinhado a 30 minutos. */
export function alignWindow(nowSec: number): number {
  return Math.floor(nowSec / 1800) * 1800 - 1800;
}

/** Layout de um programa dentro da janela [start, start+WINDOW). Devolve `null` se fora dela. */
export function slotLayout(p: { s: number; e: number }, winStart: number, windowMin = WINDOW_MIN, ppm = PPM): { left: number; width: number } | null {
  const winEnd = winStart + windowMin * 60;
  if (p.e <= winStart || p.s >= winEnd) return null;
  const s = Math.max(p.s, winStart);
  const e = Math.min(p.e, winEnd);
  return { left: ((s - winStart) / 60) * ppm, width: Math.max(8, ((e - s) / 60) * ppm - 4) };
}

export class GuideScreen extends MainScreen {
  private cache: PageCache<Item>;
  private view: VirtualView<Item>;
  private winStart: number;
  private cursor: number;
  private head: HTMLElement;
  private empty: HTMLElement;
  private nowLine: HTMLElement;

  constructor(ctx: Ctx) {
    super(ctx, 'guide');
    const now = ctx.nowSec();
    this.winStart = alignWindow(now);
    this.cursor = now;
    this.cache = new PageCache<Item>((o, l) => ctx.core.page('live', '', o, l));
    this.head = h('div', { class: 'guide-head' });
    this.nowLine = h('div', { class: 'now-line' });
    this.empty = h('div', { class: 'muted', style: { fontSize: '26px', margin: '12px 0' }, text: tr('guide.no_epg') });
    this.view = new VirtualView<Item>({
      rowH: 76,
      viewportH: 820,
      showPosition: true,
      render: (el, it) => this.renderRow(el, it),
      onHover: (i) => {
        this.enterContent();
        if (this.view.focusIndex !== i) {
          this.view.setFocus(i, false);
          this.view.refreshVisible();
        }
      },
      onPick: (i) => {
        this.enterContent();
        this.view.setFocus(i, false);
        this.contentKey('ok');
      },
    });
    this.content.appendChild(h('h1', { text: tr('guide.title') }));
    this.content.appendChild(this.empty);
    this.content.appendChild(h('div', { class: 'guide' }, this.head, this.view.el));
    this.build();
  }

  private build(): void {
    this.cache.reset();
    this.view.setData(this.cache.total, (i) => this.cache.get(i));
    this.view.setFocus(0);
    this.empty.style.display = this.ctx.snap().counts.epg_matched > 0 ? 'none' : 'block';
    this.drawHead();
    this.view.setActive(this.zone === 'content');
    this.settleFocus();
  }

  refresh(): void {
    this.build();
  }

  private drawHead(): void {
    clear(this.head);
    for (let m = 0; m < WINDOW_MIN; m += 30) {
      const t = h('div', { class: 'tick', text: fmtClock(this.winStart + m * 60) });
      t.style.left = `${m * PPM}px`;
      this.head.appendChild(t);
    }
    const now = this.ctx.nowSec();
    const x = ((now - this.winStart) / 60) * PPM;
    if (x >= 0 && x <= SLOTS_W) {
      this.nowLine.style.left = `${260 + x}px`;
      this.head.appendChild(this.nowLine);
    }
  }

  private programmes(it: Item): ProgramInfo[] {
    const to = this.winStart + WINDOW_MIN * 60;
    return this.ctx.core.epgWindow([it.id], this.winStart, to)[it.id] ?? [];
  }

  private renderRow(el: HTMLElement, it: Item | undefined): void {
    el.className = 'vcell guide-row';
    el.textContent = '';
    if (!it) return;
    el.appendChild(h('div', { class: 'guide-ch' }, h('span', { class: 'accent', text: it.n ? String(it.n) : '' }), h('span', { class: 'ell', text: it.name })));
    const slots = h('div', { class: 'guide-slots' });
    const now = this.ctx.nowSec();
    const list = this.programmes(it);
    const focusedRow = this.view.focusIndex >= 0 && this.cache.get(this.view.focusIndex)?.id === it.id;
    if (list.length === 0) {
      const s = h('div', { class: 'slot focusable' + (focusedRow && this.zone === 'content' ? ' focus' : ''), text: tr('guide.no_programme') });
      s.style.left = '0px';
      s.style.width = `${SLOTS_W - 4}px`;
      s.style.color = 'var(--muted)';
      slots.appendChild(s);
    }
    for (const p of list) {
      const lay = slotLayout(p, this.winStart);
      if (!lay) continue;
      const selected = focusedRow && this.cursor >= p.s && this.cursor < p.e;
      const s = h(
        'div',
        { class: 'slot focusable' + (p.s <= now && now < p.e ? ' now' : '') + (selected && this.zone === 'content' ? ' focus' : '') },
        h('div', { class: 'ell', text: p.t }),
        h('div', { class: 'ts', text: `${fmtClock(p.s)}–${fmtClock(p.e)}` }),
      );
      s.style.left = `${lay.left}px`;
      s.style.width = `${lay.width}px`;
      slots.appendChild(s);
    }
    el.appendChild(slots);
  }

  protected zoneChanged(): void {
    this.view.setActive(this.zone === 'content');
    this.view.refreshVisible();
  }

  private current(): { it: Item; prog: ProgramInfo | null } | null {
    const it = this.cache.get(this.view.focusIndex);
    if (!it) return null;
    const prog = this.programmes(it).find((p) => this.cursor >= p.s && this.cursor < p.e) ?? null;
    return { it, prog };
  }

  protected contentKey(k: LogicalKey): boolean {
    const v = this.view;
    switch (k) {
      case 'up':
      case 'down':
        v.setFocus(v.focusIndex + (k === 'up' ? -1 : 1));
        v.refreshVisible();
        return true;
      case 'ch_up':
      case 'ch_down':
        v.setFocus(v.focusIndex + (k === 'ch_up' ? -8 : 8));
        v.refreshVisible();
        return true;
      case 'left': {
        const c = this.current();
        if (!c || !c.prog) {
          // sem programa: recua meia hora
          this.cursor -= 1800;
        } else {
          const prev = this.programmes(c.it).filter((p) => p.e <= c.prog!.s).pop();
          if (!prev && c.prog.s <= this.winStart) {
            this.winStart -= 3600;
            this.cursor = c.prog.s - 1;
            this.drawHead();
            v.refreshVisible();
            return true;
          }
          this.cursor = prev ? prev.s : c.prog.s - 1;
        }
        if (this.cursor < this.winStart) {
          this.winStart -= 3600;
          this.drawHead();
        }
        v.refreshVisible();
        return true;
      }
      case 'right': {
        const c = this.current();
        const winEnd = this.winStart + WINDOW_MIN * 60;
        if (!c || !c.prog) this.cursor += 1800;
        else this.cursor = c.prog.e;
        if (this.cursor >= winEnd) {
          this.winStart += 3600;
          this.drawHead();
        }
        v.refreshVisible();
        return true;
      }
      case 'ok': {
        const c = this.current();
        if (!c) return true;
        const now = this.ctx.nowSec();
        if (!c.prog || (c.prog.s <= now && now < c.prog.e) || c.prog.s > now) {
          this.ctx.playItem(c.it.id);
        } else if ((c.it.catchup ?? 0) > 0) {
          try {
            const url = this.ctx.core.catchupUrl(c.it.id, c.prog.s, c.prog.e, now);
            this.ctx.playCatchup(c.it.id, url);
          } catch (e) {
            this.ctx.toast(tr('player.catchup_fail', e instanceof Error ? e.message : String(e)));
          }
        } else this.ctx.toast(tr('player.catchup_none'));
        return true;
      }
      default:
        return false;
    }
  }
}
