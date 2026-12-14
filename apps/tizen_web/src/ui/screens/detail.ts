/** Detalhes de filme/série: sinopse, retomar, favoritar; séries: temporadas e episódios. */

import type { LogicalKey } from '../../input/keys';
import type { Item } from '../../types';
import type { SeriesInfo } from '../../core/engine';
import type { Ctx, Screen } from '../ctx';
import { clear, h, ICONS } from '../dom';
import { loadingIndicator } from '../loading';
import { MIN_RESUME_SEC } from '../../core/resume';
import { parseQuality } from '../../core/quality';
import { toggleWatched } from '../watched';
import { ratingText, votesText } from '../../core/imdb';
import { fmtDuration, getLang, tr } from '../strings';
import { VirtualView } from '../virtual';

export class DetailScreen implements Screen {
  readonly el: HTMLElement;
  private item: Item;
  private info: SeriesInfo | null = null;
  private btnIdx = 0;
  private zone: 'buttons' | 'seasons' | 'episodes' = 'buttons';
  private seasonIdx = 0;
  private epFocus = 0;
  private epView: VirtualView<Item> | null = null;
  private episodes: Item[] = [];
  private loadingEps = false;
  private body = h('div', { class: 'detail' });

  constructor(
    private readonly ctx: Ctx,
    item: Item,
    private readonly close: () => void,
  ) {
    this.item = item;
    this.el = h('div', { class: 'screen', style: { background: 'var(--app-gradient)', zIndex: '21' } }, h('div', { class: 'content', style: { padding: '48px 64px' } }, this.body));
    this.load();
  }

  private load(): void {
    if (this.item.kind === 'series') {
      this.info = this.ctx.core.seriesInfo(this.item.id);
      if (this.info && !this.info.loaded) {
        this.loadingEps = true;
        this.ctx.loader
          .ensureSeriesInfo(this.item.id)
          .catch((e) => this.ctx.toast(String(e instanceof Error ? e.message : e)))
          .then(() => {
            this.loadingEps = false;
            this.info = this.ctx.core.seriesInfo(this.item.id);
            this.render();
          });
      }
    } else {
      this.item = this.ctx.core.vodInfo(this.item.id) ?? this.item;
    }
    this.render();
  }

  private buttons(): { label: string; run: () => void; primary?: boolean; icon?: string }[] {
    const b: { label: string; run: () => void; primary?: boolean; icon?: string }[] = [];
    const versions = JSON.parse(this.ctx.core.raw.versions(this.item.id)) as (Item & { source?: string })[];
    if (versions.length > 1) b.push({ label: tr('detail.versions'), run: () => {
      this.ctx.modal.choose(tr('detail.versions'), versions.map(v => ({ label: v.name + ' · ' + (this.ctx.snap().sources.find(s => s.id === v.source)?.name ?? v.source ?? ''), value: v.id })), id => {
        this.ctx.core.raw.choose_version(id); this.ctx.persistUser();
        const chosen = versions.find(v => v.id === id);
        if (chosen) { this.item = chosen; this.info = null; this.load(); }
      });
    } });
    if (this.item.kind === 'vod') {
      const e = this.ctx.resume.get(this.item.id);
      const pos = e ? (e.done ? 0 : e.pos) : (this.item.pos ?? 0);
      if (pos >= MIN_RESUME_SEC) {
        b.push({ label: tr('detail.continue_from', fmtDuration(pos)), primary: true, run: () => this.ctx.playItem(this.item.id, 'resume') });
        b.push({ label: tr('detail.from_start'), run: () => this.ctx.playItem(this.item.id, 'start') });
      } else b.push({ label: tr('detail.watch'), primary: true, run: () => this.ctx.playItem(this.item.id, 'start') });
    }
    if (this.item.kind === 'vod' || this.item.kind === 'series') {
      b.push({
        label: this.ctx.resume.isWatched(this.item.id) ? tr('watched.unmark') : tr('watched.mark'),
        run: () => {
          toggleWatched(this.ctx, this.item);
          this.render();
        },
      });
    }
    if ((this.item.kind === 'vod' || this.item.kind === 'series') && this.ctx.core.raw.toggle_vote) {
      for (const vote of [1, -1]) {
        const selected = this.ctx.core.raw.vote?.(this.item.id) === vote;
        b.push({ icon: vote === 1 ? 'like' : 'dislike', label: (selected ? '✓ ' : '') + tr(vote === 1 ? 'recommend.like' : 'recommend.dislike'), run: () => {
          this.ctx.core.raw.toggle_vote?.(this.item.id, vote);
          this.ctx.persistUser();
          this.render();
        } });
      }
    }
    b.push({
      label: this.item.fav ? tr('detail.unfavorite') : tr('detail.favorite'),
      run: () => this.toggleFav(),
    });
    b.push({ label: tr('common.back'), run: () => this.close() });
    return b;
  }

  private toggleFav(): void {
    const on = this.ctx.core.raw.toggle_favorite(this.item.id);
    this.item = { ...this.item, fav: on };
    this.ctx.persistUser();
    this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
    this.render();
  }

  private seasonList(): { season: number; episodes: Item[] }[] {
    return this.info?.seasons ?? [];
  }

  /** "★ 7.8 · 151 mil votos" (IMDb) ou "sem nota ainda". */
  private imdbLine(it: Item): HTMLElement | null {
    if (it.imdb) {
      return h('div', { class: 'imdb-line' }, h('b', { class: 'imdb-star', text: '★' }), ` ${ratingText(it.imdb.r)}`, h('span', { class: 'muted', text: '  ·  ' + votesText(it.imdb.v, getLang()) + '  ·  IMDb' }));
    }
    if (it.imdb_pending) return h('div', { class: 'imdb-line muted', text: tr('imdb.pending') });
    return null;
  }

  private render(): void {
    clear(this.body);
    const it = this.item;
    const cover = h('div', { class: 'cover' });
    if (it.cover && this.ctx.snap().settings.logos) cover.style.backgroundImage = `url("${it.cover.replace(/"/g, '%22')}")`;
    const meta = [it.year ? String(it.year) : '', it.rating ? `★ ${it.rating}` : '', it.dur ? fmtDuration(it.dur) : ''].filter(Boolean).join('  ·  ');
    const btns = this.buttons();
    this.btnIdx = Math.min(this.btnIdx, btns.length - 1);
    const btnEls = btns.map((b, i) => {
      const el = h('span', { class: 'btn focusable' + (b.primary ? ' primary' : '') + (this.zone === 'buttons' && i === this.btnIdx ? ' focus' : ''), text: b.label });
      if (b.icon) el.insertBefore(h('span', { html: ICONS[b.icon], attrs: { 'aria-hidden': 'true' }, style: { marginRight: '8px' } }), el.firstChild);
      el.addEventListener('mouseenter', () => {
        if (this.zone === 'buttons' && this.btnIdx === i) return;
        this.zone = 'buttons';
        this.btnIdx = i;
        btnEls.forEach((x, j) => x.classList.toggle('focus', j === i));
        this.epView?.setActive(false);
      });
      el.addEventListener('click', () => b.run());
      return el;
    });
    const q = parseQuality(it.name, it.cat);
    const titleEl = h('h1', { text: (this.ctx.resume.isWatched(it.id) ? '✓ ' : '') + q.title });
    const badgesEl =
      q.badges.length > 0
        ? h('div', { class: 'detail-badges' }, ...q.badges.map((b) => h('span', { class: 'q-pill q-' + b.kind, text: b.label })))
        : null;
    const info = h(
      'div',
      { class: 'info' },
      badgesEl ? h('div', { class: 'detail-head' }, titleEl, badgesEl) : titleEl,
      this.ctx.resume.isWatched(it.id) ? h('div', { class: 'watched-tag', text: tr('watched.badge') }) : null,
      h('div', { class: 'meta', text: meta }),
      this.imdbLine(it),
      h('div', { class: 'plot', text: it.plot ?? '' }),
      h('div', { class: 'btns' }, ...btnEls),
    );
    if (it.kind === 'series') {
      info.appendChild(this.seriesBlock());
    }
    this.body.appendChild(cover);
    this.body.appendChild(info);
  }

  private seriesBlock(): HTMLElement {
    const wrap = h('div', { style: { marginTop: '24px', display: 'flex', gap: '24px' } });
    if (this.loadingEps) {
      wrap.appendChild(loadingIndicator(tr('detail.loading_eps'), true));
      return wrap;
    }
    const seasons = this.seasonList();
    if (seasons.length === 0) {
      wrap.appendChild(h('div', { class: 'muted', text: tr('common.none') }));
      return wrap;
    }
    this.seasonIdx = Math.min(this.seasonIdx, seasons.length - 1);
    const sl = h('div', { style: { width: '300px' } }, h('div', { class: 'col-title', text: tr('detail.seasons') }));
    const total = seasons.reduce((n, s) => n + s.episodes.length, 0);
    this.ctx.resume.setSeriesTotal(this.item.id, total);
    seasons.forEach((s, i) => {
      const done = s.episodes.filter((e) => this.ctx.resume.isWatched(e.id)).length;
      // nome numa linha (sem quebrar "Temporada 1" em duas) e o progresso embaixo, menor
      const row = h('div', { class: 'row focusable season-row' + (i === this.seasonIdx ? ' current' : '') + (this.zone === 'seasons' && i === this.seasonIdx ? ' focus' : ''), style: { height: '76px' } },
        h('div', { class: 'season-text' },
          h('div', { class: 'name ell', text: tr('detail.season', s.season) }),
          // "0/24" parecia erro: mostra o total e só fala em vistos quando houver algum
          h('div', { class: 'season-sub ell', text: done === 0 ? tr('detail.season_eps', s.episodes.length) : done >= s.episodes.length ? tr('detail.season_done') : tr('detail.season_seen', done, s.episodes.length) }),
        ),
      );
      row.addEventListener('mouseenter', () => {
        if (this.zone === 'seasons' && this.seasonIdx === i) return;
        this.zone = 'seasons';
        this.seasonIdx = i;
        this.epFocus = 0;
        this.render();
      });
      row.addEventListener('click', () => {
        this.seasonIdx = i;
        this.zone = 'episodes';
        this.epFocus = 0;
        this.render();
      });
      sl.appendChild(row);
    });
    this.episodes = seasons[this.seasonIdx].episodes;
    const ev = new VirtualView<Item>({
      rowH: 64,
      viewportH: 380,
      render: (el, e) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!e) return;
        el.appendChild(h('span', { class: 'num', text: String(e.number ?? '') }));
        el.appendChild(h('span', { class: 'name ell', text: e.name }));
        const r = this.ctx.resume.get(e.id);
        if (this.ctx.resume.isWatched(e.id)) el.appendChild(h('span', { class: 'ok-mark', text: '✓' }));
        else if (r && r.dur) el.appendChild(h('span', { class: 'sub', text: `${Math.round((r.pos / r.dur) * 100)}%` }));
        else if (e.pos && e.dur) el.appendChild(h('span', { class: 'sub', text: `${Math.round((e.pos / e.dur) * 100)}%` }));
      },
      onHover: (i) => {
        if (this.zone !== 'episodes') {
          this.zone = 'episodes';
          this.epFocus = i;
          this.render();
        } else {
          this.epFocus = i;
          this.epView?.setFocus(i, false);
        }
      },
      onPick: (i) => {
        this.epFocus = i;
        const e = this.episodes[i];
        if (e) this.ctx.playItem(e.id);
      },
    });
    ev.setData(this.episodes.length, (i) => this.episodes[i]);
    ev.setFocus(Math.min(this.epFocus, Math.max(0, this.episodes.length - 1)));
    ev.setActive(this.zone === 'episodes');
    this.epView = ev;
    wrap.appendChild(sl);
    wrap.appendChild(h('div', { style: { flex: '1', minWidth: '0' } }, ev.el));
    return wrap;
  }

  onKey(k: LogicalKey): boolean {
    if (k === 'back') {
      if (this.zone !== 'buttons') {
        this.zone = 'buttons';
        this.render();
      } else this.close();
      return true;
    }
    if (this.zone === 'buttons') {
      const btns = this.buttons();
      if (k === 'left') this.btnIdx = Math.max(0, this.btnIdx - 1);
      else if (k === 'right') this.btnIdx = Math.min(btns.length - 1, this.btnIdx + 1);
      else if (k === 'ok') {
        btns[this.btnIdx].run();
        return true;
      } else if (k === 'down' && this.item.kind === 'series' && this.seasonList().length) {
        this.zone = 'seasons';
      } else return true;
      this.render();
      return true;
    }
    if (this.zone === 'seasons') {
      const n = this.seasonList().length;
      if (k === 'up') {
        if (this.seasonIdx === 0) this.zone = 'buttons';
        else this.seasonIdx--;
      } else if (k === 'down') this.seasonIdx = Math.min(n - 1, this.seasonIdx + 1);
      else if (k === 'right' || k === 'ok') this.zone = 'episodes';
      this.render();
      return true;
    }
    const ev = this.epView;
    if (!ev) return true;
    if (k === 'up') {
      if (ev.focusIndex === 0) this.zone = 'buttons';
      else ev.setFocus(ev.focusIndex - 1);
      this.epFocus = Math.max(0, ev.focusIndex);
      if (this.zone === 'buttons') this.render();
    } else if (k === 'down') {
      ev.setFocus(ev.focusIndex + 1);
      this.epFocus = ev.focusIndex;
    } else if (k === 'yellow') {
      const e = this.episodes[ev.focusIndex];
      if (e) {
        this.ctx.resume.setWatched(e.id, !this.ctx.resume.isWatched(e.id));
        this.render();
      }
    }
    else if (k === 'left') {
      this.zone = 'seasons';
      this.render();
    } else if (k === 'ok') {
      const e = this.episodes[ev.focusIndex];
      if (e) this.ctx.playItem(e.id);
    }
    return true;
  }

  refresh(): void {
    if (this.item.kind === 'vod') this.item = this.ctx.core.vodInfo(this.item.id) ?? this.ctx.core.item(this.item.id) ?? this.item;
    else {
      this.item = this.ctx.core.item(this.item.id) ?? this.item;
      this.info = this.ctx.core.seriesInfo(this.item.id);
    }
    this.render();
  }
}
