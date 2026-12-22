// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { EpgManager } from '../core/epg';
import type { WishlistMatch } from '../types';
import type { ModalHost } from './modal';
import { h } from './dom';
import { tr } from './strings';

export interface WishlistBannerDeps {
  epg: EpgManager;
  modal: ModalHost;
  isPlaying: () => boolean;
  onPlayChannel: (channelId: string) => void;
}

/**
 * Faixa não intrusiva de alertas agrupados da lista de desejos (fora do player).
 * O alerta só é exibido uma vez por `(título, horário)` e persiste em disco via `epg_wishlist_seen`.
 */
export class WishlistBanner {
  readonly el: HTMLElement;
  private current: WishlistMatch | null = null;
  private hideTimer: ReturnType<typeof setTimeout> | null = null;
  private lastPollMs = 0;

  constructor(private readonly d: WishlistBannerDeps) {
    this.el = h('div', { class: 'wishlist-banner' });
    this.el.style.display = 'none';
    this.el.addEventListener('click', () => this.activate());
  }

  mount(host: HTMLElement): void {
    host.appendChild(this.el);
  }

  poll(force = false): void {
    if (this.d.isPlaying()) {
      this.dismiss();
      return;
    }
    const nowMs = Date.now();
    if (!force && nowMs - this.lastPollMs < 25_000) return;
    this.lastPollMs = nowMs;

    const matches = this.d.epg.wishlistMatches();
    if (matches.length === 0) return;
    this.show(matches[0]);
  }

  show(m: WishlistMatch): void {
    if (this.d.isPlaying()) return;
    this.current = m;
    // Grava como já avisado ao exibir para nunca repetir após reiniciar o app.
    this.d.epg.markWishlistSeen(m.alert_key);

    this.el.innerHTML = '';
    const when = m.is_live ? tr('epg.wish_live') : tr('epg.wish_soon', m.minutes_until);
    const channelSummary =
      m.channels && m.channels.length > 1
        ? tr('epg.wish_multi_channels', m.channels.length)
        : m.channel_number != null
          ? `${m.channel_number} ${m.channel_name}`
          : m.channel_name;

    const btn = h('button', { class: 'btn small wishlist-btn', text: tr('epg.wish_watch') });
    btn.addEventListener('click', (ev) => {
      ev.stopPropagation();
      this.activate();
    });

    this.el.appendChild(h('span', { class: 'wishlist-dot', text: when }));
    this.el.appendChild(h('strong', { class: 'wishlist-title', text: m.programme_title }));
    this.el.appendChild(h('span', { class: 'wishlist-ch', text: channelSummary }));
    this.el.appendChild(btn);
    this.el.style.display = 'flex';

    if (this.hideTimer !== null) clearTimeout(this.hideTimer);
    this.hideTimer = setTimeout(() => this.dismiss(), 18_000);
  }

  dismiss(): void {
    if (this.hideTimer !== null) {
      clearTimeout(this.hideTimer);
      this.hideTimer = null;
    }
    this.current = null;
    this.el.style.display = 'none';
  }

  handleKey(k: string): boolean {
    if (this.d.isPlaying()) {
      this.dismiss();
      return false;
    }
    if (!this.current) return false;
    if (k === 'green') {
      this.activate();
      return true;
    }
    if (k === 'back' || k === 'escape') {
      this.dismiss();
      return true;
    }
    return false;
  }

  private activate(): void {
    const m = this.current;
    if (!m) return;
    this.dismiss();
    const opts =
      m.channels && m.channels.length > 0
        ? m.channels
        : [{ channel_id: m.channel_id, channel_name: m.channel_name, channel_number: m.channel_number }];
    if (opts.length === 1) {
      this.d.onPlayChannel(opts[0].channel_id);
      return;
    }
    this.d.modal.choose(
      `${m.programme_title} — ${tr('epg.wish_choose_channel')}`,
      opts.map((o) => ({
        label: o.channel_number != null ? `${o.channel_number} · ${o.channel_name}` : o.channel_name,
        value: o.channel_id,
      })),
      (channelId) => this.d.onPlayChannel(channelId),
    );
  }
}
