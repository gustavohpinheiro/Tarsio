// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Lista "Gravações": exibe gravações em curso, agendamentos do EPG e gravações salvas,
 * permitindo assistir localmente, parar gravação ativa, cancelar agendamento e apagar arquivos.
 */

import { appendCover } from '../cover';
import { releaseImages } from '../img';
import { fmtBytes, fmtRecDuration } from '../../core/recorder';
import type { LogicalKey } from '../../input/keys';
import type { RecordingEntry } from '../../types';
import type { Ctx } from '../ctx';
import { h } from '../dom';
import { emptyState } from '../empty';
import { MainScreen } from '../shell';
import { tr } from '../strings';
import { VirtualView } from '../virtual';

function fmtDate(unixSec: number): string {
  try {
    const d = new Date(unixSec * 1000);
    const p = (n: number) => String(n).padStart(2, '0');
    return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
  } catch {
    return '';
  }
}

export class RecordingsScreen extends MainScreen {
  private entries: RecordingEntry[] = [];
  private view: VirtualView<RecordingEntry>;
  private summaryEl: HTMLElement;
  private activeBanner: HTMLElement;
  private activeText: HTMLElement;
  private activeStopBtn: HTMLElement;
  private emptyEl: HTMLElement;
  private offEl: HTMLElement;
  private offBtn: HTMLElement;
  private off = false;
  private hintEl: HTMLElement;
  private focusActiveBanner = false;
  private refreshTick: ReturnType<typeof setInterval> | undefined;

  constructor(ctx: Ctx) {
    super(ctx, 'recordings');
    this.summaryEl = h('div', { class: 'muted recordings-summary' });
    this.activeText = h('div', { class: 'ell rec-active-text' });
    this.activeStopBtn = h('span', { class: 'btn focusable rec-stop-btn', text: tr('rec.stop') });
    this.activeBanner = h('div', { class: 'rec-active-banner' }, h('span', { class: 'rec-dot', text: '● REC' }), this.activeText, this.activeStopBtn);
    this.activeBanner.style.display = 'none';
    this.activeStopBtn.addEventListener('mouseenter', () => {
      this.enterContent();
      this.focusActiveBanner = true;
      this.paintFocus();
    });
    this.activeStopBtn.addEventListener('click', () => {
      void this.ctx.recorder?.stopRecording('stopped').then(() => this.build());
    });

    this.view = new VirtualView<RecordingEntry>({
      rowH: 92,
      desktop: { rowH: 68 },
      viewportH: 700,
      showPosition: true,
      render: (el, rec) => this.renderRow(el, rec),
      onHover: (i) => {
        this.enterContent();
        this.focusActiveBanner = false;
        this.view.setFocus(i, false);
        this.paintFocus();
      },
      onPick: (i) => {
        this.enterContent();
        this.focusActiveBanner = false;
        this.view.setFocus(i, false);
        this.openActions(i);
      },
    });
    this.view.el.addEventListener(
      'click',
      (ev) => {
        const t = ev.target as HTMLElement;
        if (!t || !t.classList || !t.classList.contains('rec-del')) return;
        ev.stopPropagation();
        const i = this.view.indexOf(t);
        if (i >= 0) this.confirmDelete(i);
      },
      true,
    );

    this.emptyEl = emptyState(tr('rec.empty_title'), tr('rec.empty'));
    this.hintEl = h('div', { class: 'muted hint-line', text: tr('rec.hint') });
    this.offBtn = h('span', { class: 'btn primary focusable', text: tr('rec.off_action') });
    this.offBtn.addEventListener('mouseenter', () => this.enterContent());
    this.offBtn.addEventListener('click', () => this.openRecordingSettings());
    this.offEl = emptyState(tr('rec.off_title'), tr('rec.off_body'));
    this.offEl.appendChild(this.offBtn);
    this.offEl.style.display = 'none';

    this.content.appendChild(h('h1', { text: tr('rec.list_title') }));
    this.content.appendChild(this.summaryEl);
    this.content.appendChild(this.activeBanner);
    this.content.appendChild(this.view.el);
    this.content.appendChild(this.emptyEl);
    this.content.appendChild(this.offEl);
    this.content.appendChild(this.hintEl);
    this.build();
  }

  onShow(): void {
    super.onShow();
    this.build();
    if (!this.refreshTick) {
      this.refreshTick = setInterval(() => {
        if (this.ctx.recorder?.isRecording()) this.build();
      }, 1000);
    }
  }

  onHide(): void {
    if (this.refreshTick) {
      clearInterval(this.refreshTick);
      this.refreshTick = undefined;
    }
  }

  refresh(): void {
    this.build();
  }

  private build(): void {
    const rec = this.ctx.recorder;
    if (!rec || rec.isChildProfile()) {
      this.entries = [];
      this.activeBanner.style.display = 'none';
      this.view.setData(0, () => undefined);
      this.view.el.style.display = 'none';
      this.emptyEl.style.display = 'flex';
      this.hintEl.style.display = 'none';
      this.offEl.style.display = 'none';
      this.off = false;
      this.summaryEl.textContent = '';
      this.settleFocus();
      return;
    }

    const active = rec.activeState();
    if (active) {
      this.activeBanner.style.display = 'flex';
      this.activeText.textContent = `${active.channelName}${active.programTitle ? ' · ' + active.programTitle : ''} · ${fmtRecDuration(active.durationSecs)} · ${fmtBytes(active.sizeBytes)}`;
    } else {
      this.activeBanner.style.display = 'none';
      this.focusActiveBanner = false;
    }

    const keep = this.view.focusIndex;
    this.entries = rec.list();
    this.view.setData(this.entries.length, (i) => this.entries[i]);
    // gravando sem nada salvo ainda, o Parar é o único alvo
    if (active && !this.entries.length) this.focusActiveBanner = true;
    if (this.entries.length > 0) {
      this.view.setFocus(Math.max(0, Math.min(keep, this.entries.length - 1)));
    }
    // gravação desligada e nada salvo: em vez de ensinar a usar, leva a ligar
    this.off = !this.entries.length && !active && !rec.isRecordingEnabled();
    this.offEl.style.display = this.off ? 'flex' : 'none';
    this.emptyEl.style.display = this.entries.length || this.off ? 'none' : 'flex';
    this.view.el.style.display = this.entries.length ? '' : 'none';
    this.hintEl.style.display = this.entries.length ? '' : 'none';

    if (this.off) this.summaryEl.textContent = '';
    else void rec.storageSummary().then((sum) => {
      const limitText = sum.limit_mb > 0 ? fmtBytes(sum.limit_mb * 1024 * 1024) : tr('rec.limit_unlimited');
      this.summaryEl.textContent = `${tr('rec.summary', fmtBytes(sum.used_bytes), limitText, fmtBytes(sum.free_bytes))} · ${tr('rec.schedule_app_open_hint')}`;
    });

    this.paintFocus();
    this.settleFocus();
  }

  private renderRow(el: HTMLElement, r: RecordingEntry | undefined): void {
    el.className = 'vcell row rec-row focusable';
    releaseImages(el);
    el.textContent = '';
    if (!r) return;
    const thumb = h('div', { class: 'rec-thumb' });
    const logo = this.ctx.snap().settings.logos ? this.ctx.core.item(r.channel_id)?.logo : null;
    appendCover(thumb, logo, 96, 64, 'rec-logo', 'recording');
    el.appendChild(thumb);
    const title = r.program_title?.trim() || tr('rec.manual_label');
    const subParts = [fmtDate(r.started_at)];
    if (r.duration_secs > 0) subParts.push(fmtRecDuration(r.duration_secs));
    if (r.size_bytes > 0) subParts.push(fmtBytes(r.size_bytes));
    if (r.error && r.status === 'failed') subParts.push(r.error);

    el.appendChild(
      h(
        'div',
        { class: 'rec-main' },
        h('div', { class: 'rec-title ell', text: `${r.channel_name} · ${title}` }),
        h('div', { class: 'rec-meta ell', text: subParts.join(' · ') }),
      ),
    );
    el.appendChild(h('span', { class: 'rec-badge rec-badge-' + r.status, text: tr(r.status === 'stopped' && (r.error === 'interrupted' || r.error === 'network_interrupted') ? 'rec.status_interrupted' : 'rec.status_' + r.status) }));
    el.appendChild(h('span', { class: 'rec-del', text: '✕', attrs: { title: tr('rec.delete') } }));
  }

  protected hasFocusTarget(): boolean {
    return this.entries.length > 0 || this.off || !!this.ctx.recorder?.activeState();
  }

  private openRecordingSettings(): void {
    this.ctx.go('settings', 'recording');
  }

  protected zoneChanged(): void {
    this.paintFocus();
  }

  private paintFocus(): void {
    const inContent = this.zone === 'content';
    const showBannerFocus = inContent && this.focusActiveBanner && !!this.ctx.recorder?.activeState();
    this.activeStopBtn.classList.toggle('focus', showBannerFocus);
    this.view.setActive(inContent && !showBannerFocus);
    this.offBtn.classList.toggle('focus', inContent && this.off);
  }

  private openActions(i: number): void {
    const r = this.entries[i];
    if (!r) return;
    if (r.status === 'recording') {
      void this.ctx.recorder?.stopRecording('stopped').then(() => this.build());
      return;
    }
    if (r.status === 'scheduled') {
      this.ctx.modal.choose(
        `${r.channel_name} · ${r.program_title ?? ''}`,
        [{ label: tr('rec.cancel_schedule'), value: 'delete' }],
        () => {
          void this.ctx.recorder?.deleteRecording(r.id).then((ok) => {
            if (!ok) this.ctx.toast(tr('rec.err_delete_file'));
            this.build();
          });
        },
      );
      return;
    }
    const opts: { label: string; value: 'watch' | 'delete' }[] = [];
    if ((r.status === 'completed' || r.status === 'stopped') && r.file_path) {
      opts.push({ label: tr('rec.watch'), value: 'watch' });
    }
    opts.push({ label: tr('rec.delete'), value: 'delete' });
    this.ctx.modal.choose(`${r.channel_name} · ${r.program_title ?? tr('rec.manual_label')}`, opts, (choice) => {
      if (choice === 'watch') this.ctx.playRecording?.(r);
      else this.confirmDelete(i);
    });
  }

  private confirmDelete(i: number): void {
    const r = this.entries[i];
    if (!r) return;
    const label = r.program_title?.trim() ? `${r.channel_name} — ${r.program_title}` : r.channel_name;
    this.ctx.modal.confirm(tr('rec.delete_confirm', label), () => {
      void this.ctx.recorder?.deleteRecording(r.id).then((ok) => {
        if (!ok) this.ctx.toast(tr('rec.err_delete_file'));
        this.build();
      });
    });
  }

  protected contentKey(k: LogicalKey): boolean {
    const hasBanner = !!this.ctx.recorder?.activeState();
    if (this.focusActiveBanner && hasBanner) {
      if (k === 'ok') {
        void this.ctx.recorder?.stopRecording('stopped').then(() => this.build());
        return true;
      }
      if (k === 'down' && this.entries.length > 0) {
        this.focusActiveBanner = false;
        this.view.setFocus(0);
        this.paintFocus();
        return true;
      }
      return false;
    }
    if (this.off) {
      if (k !== 'ok') return false;
      this.openRecordingSettings();
      return true;
    }
    switch (k) {
      case 'up':
        if (this.view.focusIndex <= 0 && hasBanner) {
          this.focusActiveBanner = true;
          this.paintFocus();
          return true;
        }
        this.view.setFocus(this.view.focusIndex - 1);
        return true;
      case 'down':
        this.view.setFocus(this.view.focusIndex + 1);
        return true;
      case 'ch_up':
      case 'ch_down':
        this.view.setFocus(this.view.focusIndex + (k === 'ch_up' ? -6 : 6));
        return true;
      case 'ok':
        this.openActions(this.view.focusIndex);
        return true;
      case 'red':
      case 'yellow':
        this.confirmDelete(this.view.focusIndex);
        return true;
      default:
        return false;
    }
  }
}
