/**
 * Player em tela cheia: OSD (canal, programa, progresso), controles clicáveis (play/pause, ±10 s,
 * barra de progresso, faixas, voltar), indicador "Reconectando…", pergunta de retomada e oferta do
 * próximo episódio. O DOM do OSD é criado uma vez e só atualizado (clique/hover não se perdem).
 */

import type { LogicalKey } from '../../input/keys';
import { isDigit } from '../../input/keys';
import { episodeTag, ratioOf } from '../../core/resume';
import type { AspectMode } from '../../player/adapter';
import { PlaybackController } from '../playback';
import type { Ctx, Screen } from '../ctx';
import { h } from '../dom';
import { fmtClock, fmtDuration, tr } from '../strings';

const OSD_MS = 5000;

export class PlayerScreen implements Screen {
  readonly el: HTMLElement;
  private osd: HTMLElement;
  private clock: HTMLElement;
  private entry: HTMLElement;
  private status: HTMLElement;
  private chNum: HTMLElement;
  private chName: HTMLElement;
  private progLine: HTMLElement;
  private nextLine: HTMLElement;
  private bar: HTMLElement;
  private barFill: HTMLElement;
  private times: HTMLElement;
  private tPos: HTMLElement;
  private tState: HTMLElement;
  private tDur: HTMLElement;
  private hints: HTMLElement;
  private btnPlay: HTMLElement;
  private btnRew: HTMLElement;
  private btnFwd: HTMLElement;
  private btnUp: HTMLElement;
  private btnDown: HTMLElement;
  private osdTimer: ReturnType<typeof setTimeout> | undefined;
  private tick: ReturnType<typeof setInterval> | undefined;
  private osdVisible = true;
  private unsub: (() => void)[] = [];
  private promptOpen = false;
  private last: Record<string, string> = {};

  constructor(private readonly ctx: Ctx) {
    this.clock = h('div', { class: 'player-clock' });
    this.entry = h('div', { class: 'player-entry' });
    this.status = h('div', { class: 'player-status' });
    this.chNum = h('span', { class: 'chnum' });
    this.chName = h('span', { class: 'chname ell' });
    this.progLine = h('div', { class: 'prog' });
    this.nextLine = h('div', { class: 'next' });
    this.barFill = h('i');
    this.bar = h('div', { class: 'bar' }, this.barFill);
    this.tPos = h('span');
    this.tState = h('span');
    this.tDur = h('span');
    this.times = h('div', { class: 'times' }, this.tPos, this.tState, this.tDur);
    this.hints = h('div', { class: 'hints', text: tr('player.hints') });
    const mk = (label: string, run: () => void, cls = '') => {
      const b = h('span', { class: 'pbtn ' + cls, text: label });
      b.addEventListener('click', (e) => {
        e.stopPropagation();
        run();
        this.showOsd();
      });
      return b;
    };
    this.btnRew = mk('⏪ ' + tr('player.rew'), () => ctx.playback.seekBy(-10_000));
    this.btnPlay = mk(tr('player.pause'), () => ctx.playback.togglePause(), 'main');
    this.btnFwd = mk(tr('player.fwd') + ' ⏩', () => ctx.playback.seekBy(10_000));
    this.btnUp = mk('▲ CH', () => ctx.dispatch({ type: 'key', key: 'ch_up' }));
    this.btnDown = mk('▼ CH', () => ctx.dispatch({ type: 'key', key: 'ch_down' }));
    const btnTracks = mk(tr('player.options'), () => this.tracksMenu());
    const btnBack = mk(tr('player.back'), () => this.onKey('back'), 'back');
    const ctl = h('div', { class: 'ctl' }, this.btnRew, this.btnPlay, this.btnFwd, this.btnDown, this.btnUp, btnTracks, btnBack);
    // clique na barra = ir para aquele ponto (somente VOD)
    this.bar.addEventListener('click', (e) => {
      e.stopPropagation();
      if (ctx.playback.live) return;
      const r = this.bar.getBoundingClientRect();
      if (r.width > 0) ctx.playback.seekToFraction(Math.max(0, Math.min(1, ((e as MouseEvent).clientX - r.left) / r.width)));
      this.showOsd();
    });
    this.osd = h('div', { class: 'osd' }, h('div', { class: 'top' }, this.chNum, this.chName), this.progLine, this.nextLine, this.bar, this.times, ctl, this.hints);
    this.osd.addEventListener('click', (e) => e.stopPropagation());
    this.el = h('div', { class: 'player' }, this.clock, this.entry, this.status, this.osd);
    // mouse: mexer mostra o OSD; clicar no vídeo pausa/retoma (VOD) ou mostra o OSD (ao vivo)
    this.el.addEventListener('mousemove', () => this.pokeOsd());
    this.el.addEventListener('click', () => {
      if (!ctx.playback.live) ctx.playback.togglePause();
      this.showOsd();
    });
    this.draw();
  }

  onShow(): void {
    this.showOsd();
    this.tick = setInterval(() => this.draw(), 1000);
    this.unsub.push(this.ctx.playback.onChange(() => this.draw()));
    this.unsub.push(this.ctx.playback.onFinished((e) => this.offerNext(e.id)));
    this.checkPrompt();
  }

  onHide(): void {
    if (this.tick) clearInterval(this.tick);
    if (this.osdTimer) clearTimeout(this.osdTimer);
    for (const u of this.unsub) u();
    this.unsub = [];
  }

  refresh(): void {
    this.draw();
    this.checkPrompt();
  }

  private pokeOsd(): void {
    if (!this.osdVisible) this.showOsd();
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

  /** Escreve só se mudou (evita trabalho de layout a cada segundo). */
  private set(key: string, el: HTMLElement, text: string): void {
    if (this.last[key] === text) return;
    this.last[key] = text;
    el.textContent = text;
  }

  private draw(): void {
    const snap = this.ctx.snap();
    const pb = this.ctx.playback;
    const ch = snap.session?.channel;
    this.set('clock', this.clock, fmtClock(this.ctx.nowSec()));
    this.set('entry', this.entry, snap.entry ?? '');
    const st = pb.state;
    let msg = '';
    if (pb.reconnecting > 0) msg = tr('player.reconnecting', pb.reconnecting, PlaybackController.MAX_RETRIES);
    else if (st === 'error') msg = pb.errorMessage();
    else if (st === 'buffering' || st === 'loading') msg = tr('player.buffering');
    this.status.style.display = msg ? 'block' : 'none';
    this.set('status', this.status, msg);
    this.status.classList.toggle('err', st === 'error' && pb.reconnecting === 0);
    if (!ch) return;
    const live = pb.live && ch.live;
    this.set('num', this.chNum, ch.number ? String(ch.number) : '');
    const entry = pb.currentId ? this.ctx.resume.get(pb.currentId) : undefined;
    const tag = entry ? episodeTag(entry) : '';
    this.set('name', this.chName, tag ? `${ch.name}  ·  ${tag}` : ch.name);
    this.btnRew.style.display = this.btnFwd.style.display = live ? 'none' : '';
    this.btnUp.style.display = this.btnDown.style.display = live ? '' : 'none';
    this.set('play', this.btnPlay, st === 'paused' ? '▶ ' + tr('player.play') : '⏸ ' + tr('player.pause'));
    this.btnPlay.style.display = live ? 'none' : '';
    if (live) {
      const nn = this.ctx.core.nowNext([ch.id], this.ctx.nowSec())[ch.id];
      if (nn?.now) {
        this.set('prog', this.progLine, `${fmtClock(nn.now.s)}–${fmtClock(nn.now.e)}  ${nn.now.t}`);
        this.barFill.style.width = `${Math.round((nn.now.p ?? 0) * 100)}%`;
        this.set('next', this.nextLine, nn.next ? `${tr('live.next')}: ${fmtClock(nn.next.s)} ${nn.next.t}` : '');
      } else {
        this.set('prog', this.progLine, '');
        this.barFill.style.width = '0%';
        this.set('next', this.nextLine, tr('live.noepg'));
      }
      this.times.style.display = 'none';
    } else {
      const pos = pb.adapter.position() / 1000;
      const dur = pb.adapter.duration() / 1000;
      this.set('prog', this.progLine, '');
      this.set('next', this.nextLine, '');
      const w = dur > 0 ? Math.min(100, (pos / dur) * 100) : entry ? ratioOf(entry) * 100 : 0;
      this.barFill.style.width = `${w}%`;
      this.times.style.display = '';
      this.set('tpos', this.tPos, fmtDuration(pos));
      this.set('tstate', this.tState, st === 'paused' ? '❚❚' : '');
      this.set('tdur', this.tDur, fmtDuration(dur));
    }
    this.checkPrompt();
  }

  /** Pergunta "Continuar de 12:34 / Do início" quando o item tem retomada pendente. */
  private checkPrompt(): void {
    const pb = this.ctx.playback;
    if (!pb.pending || this.promptOpen || this.ctx.modal.open) return;
    this.promptOpen = true;
    const pos = pb.pending.entry.pos;
    this.ctx.modal.choose<boolean>(
      tr('resume.title'),
      [
        { label: tr('resume.continue', fmtDuration(pos)), value: false, selected: true },
        { label: tr('resume.start'), value: true },
      ],
      (fromStart) => {
        this.promptOpen = false;
        pb.startPending(fromStart);
      },
      () => {
        // Voltar na pergunta: desiste de abrir e volta à tela anterior
        this.promptOpen = false;
        pb.cancelPending();
        this.ctx.dispatch({ type: 'key', key: 'back' });
      },
    );
  }

  /** Terminou um episódio: oferece o próximo. */
  private offerNext(id: string): void {
    const next = this.ctx.playback.nextEpisodeOf(id);
    if (!next) return;
    const label = (next.season && next.number ? `S${next.season}E${next.number} ` : '') + next.name;
    this.ctx.modal.confirm(tr('player.next_ep', label), () => this.ctx.playItem(next.id, 'start'), tr('player.play'), true);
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
      case 'stop':
        pb.saveProgress(true);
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
