/** Player em tela cheia: OSD (canal, programa, progresso, próximos), troca de canal e menu de faixas. */

import type { LogicalKey } from '../../input/keys';
import { isDigit } from '../../input/keys';
import type { AspectMode } from '../../player/adapter';
import type { Ctx, Screen } from '../ctx';
import { clear, h } from '../dom';
import { fmtClock, fmtDuration, tr } from '../strings';

const OSD_MS = 5000;

export class PlayerScreen implements Screen {
  readonly el: HTMLElement;
  private osd: HTMLElement;
  private clock: HTMLElement;
  private entry: HTMLElement;
  private status: HTMLElement;
  private osdTimer: ReturnType<typeof setTimeout> | undefined;
  private tick: ReturnType<typeof setInterval> | undefined;
  private osdVisible = true;

  constructor(private readonly ctx: Ctx) {
    this.osd = h('div', { class: 'osd' });
    this.clock = h('div', { class: 'player-clock' });
    this.entry = h('div', { class: 'player-entry' });
    this.status = h('div', { class: 'player-status' });
    this.el = h('div', { class: 'player' }, this.clock, this.entry, this.status, this.osd);
    this.draw();
  }

  onShow(): void {
    this.showOsd();
    this.tick = setInterval(() => this.draw(), 1000);
    this.ctx.playback.onChange(() => this.draw());
  }

  onHide(): void {
    if (this.tick) clearInterval(this.tick);
    if (this.osdTimer) clearTimeout(this.osdTimer);
  }

  refresh(): void {
    this.draw();
  }

  private showOsd(): void {
    this.osdVisible = true;
    this.osd.classList.remove('hidden');
    if (this.osdTimer) clearTimeout(this.osdTimer);
    this.osdTimer = setTimeout(() => {
      this.osdVisible = false;
      this.osd.classList.add('hidden');
    }, OSD_MS);
  }

  private draw(): void {
    const snap = this.ctx.snap();
    const pb = this.ctx.playback;
    const ch = snap.session?.channel;
    this.clock.textContent = fmtClock(this.ctx.nowSec());
    this.entry.textContent = snap.entry ?? '';
    const st = pb.state;
    this.status.style.display = st === 'buffering' || st === 'loading' || st === 'error' ? 'block' : 'none';
    this.status.textContent = st === 'error' ? `${tr('player.error')} ${pb.lastError}` : tr('player.buffering');
    clear(this.osd);
    if (!ch) return;
    const top = h('div', { class: 'top' }, ch.number ? h('span', { class: 'chnum', text: String(ch.number) }) : null, h('span', { class: 'chname ell', text: ch.name }));
    this.osd.appendChild(top);
    if (pb.live && ch.live) {
      const nn = this.ctx.core.nowNext([ch.id], this.ctx.nowSec())[ch.id];
      if (nn?.now) {
        this.osd.appendChild(h('div', { class: 'prog', text: `${fmtClock(nn.now.s)}–${fmtClock(nn.now.e)}  ${nn.now.t}` }));
        this.osd.appendChild(h('div', { class: 'bar' }, h('i', { style: { width: `${Math.round((nn.now.p ?? 0) * 100)}%` } })));
        if (nn.next) this.osd.appendChild(h('div', { class: 'next', text: `${tr('live.next')}: ${fmtClock(nn.next.s)} ${nn.next.t}` }));
      } else this.osd.appendChild(h('div', { class: 'next', text: tr('live.noepg') }));
    } else {
      const pos = pb.adapter.position() / 1000;
      const dur = pb.adapter.duration() / 1000;
      this.osd.appendChild(h('div', { class: 'bar' }, h('i', { style: { width: `${dur > 0 ? Math.min(100, (pos / dur) * 100) : 0}%` } })));
      this.osd.appendChild(h('div', { class: 'times' }, h('span', { text: fmtDuration(pos) }), h('span', { text: st === 'paused' ? '❚❚' : '' }), h('span', { text: fmtDuration(dur) })));
    }
    this.osd.appendChild(h('div', { class: 'hints', text: tr('player.hints') }));
  }

  onKey(k: LogicalKey): boolean {
    const pb = this.ctx.playback;
    const snap = this.ctx.snap();
    const live = pb.live;
    if (isDigit(k)) {
      this.ctx.dispatch({ type: 'key', key: k });
      return true;
    }
    switch (k) {
      case 'back':
        pb.saveProgress();
        this.ctx.dispatch({ type: 'key', key: 'back' });
        return true;
      case 'ok':
        if (!this.osdVisible) this.showOsd();
        else if (!live) pb.togglePause();
        else this.showOsd();
        return true;
      case 'info':
        this.showOsd();
        return true;
      case 'play_pause':
        if (!live) pb.togglePause();
        this.showOsd();
        return true;
      case 'play':
        pb.adapter.play();
        return true;
      case 'pause':
        pb.adapter.pause();
        return true;
      case 'stop':
        pb.saveProgress();
        this.ctx.dispatch({ type: 'key', key: 'back' });
        return true;
      case 'up':
      case 'ch_up':
        if (live) this.ctx.dispatch({ type: 'key', key: 'ch_up' });
        this.showOsd();
        return true;
      case 'down':
      case 'ch_down':
        if (live) this.ctx.dispatch({ type: 'key', key: 'ch_down' });
        this.showOsd();
        return true;
      case 'left':
      case 'rw':
        if (!live) pb.seekBy(k === 'rw' ? -30_000 : -10_000);
        this.showOsd();
        return true;
      case 'right':
      case 'ff':
        if (!live) pb.seekBy(k === 'ff' ? 30_000 : 10_000);
        this.showOsd();
        return true;
      case 'red': {
        const id = snap.session?.channel.id;
        if (id) {
          const on = this.ctx.core.raw.toggle_favorite(id);
          this.ctx.persistUser();
          this.ctx.toast(on ? tr('toast.fav_on') : tr('toast.fav_off'));
        }
        return true;
      }
      case 'yellow':
        this.ctx.dispatch({ type: 'key', key: 'last' });
        return true;
      case 'green':
        this.catchupMenu();
        return true;
      case 'blue':
      case 'menu':
        this.tracksMenu();
        return true;
      default:
        return false;
    }
  }

  private tracksMenu(): void {
    const pb = this.ctx.playback;
    const opts: { label: string; value: () => void; selected?: boolean }[] = [];
    for (const t of pb.tracks().filter((x) => x.kind === 'audio')) {
      opts.push({ label: `${tr('player.audio')}: ${t.label}`, selected: t.selected, value: () => pb.adapter.selectTrack(t) });
    }
    for (const t of pb.tracks().filter((x) => x.kind === 'subtitle')) {
      opts.push({ label: `${tr('player.subtitles')}: ${t.label}`, selected: t.selected, value: () => pb.adapter.selectTrack(t) });
    }
    const aspects: AspectMode[] = ['auto', '16:9', '4:3', 'fill'];
    for (const a of aspects) {
      opts.push({ label: `${tr('player.aspect')}: ${a}`, selected: pb.aspect === a, value: () => pb.setAspect(a) });
    }
    this.ctx.modal.choose(tr('player.tracks'), opts, (fn) => fn());
  }

  private catchupMenu(): void {
    const snap = this.ctx.snap();
    const ch = snap.session?.channel;
    if (!ch || ch.catchup_days <= 0) {
      this.ctx.toast(tr('player.catchup_none'));
      return;
    }
    const now = this.ctx.nowSec();
    const list = (this.ctx.core.epgWindow([ch.id], now - ch.catchup_days * 86400, now)[ch.id] ?? []).filter((p) => p.e <= now).reverse().slice(0, 60);
    if (list.length === 0) {
      this.ctx.toast(tr('live.noepg'));
      return;
    }
    this.ctx.modal.choose(
      tr('player.catchup'),
      list.map((p) => ({ label: `${fmtClock(p.s)}  ${p.t}`, value: p })),
      (p) => {
        try {
          this.ctx.playCatchup(ch.id, this.ctx.core.catchupUrl(ch.id, p.s, p.e, now));
        } catch (e) {
          this.ctx.toast(tr('player.catchup_fail', e instanceof Error ? e.message : String(e)));
        }
      },
    );
  }
}
