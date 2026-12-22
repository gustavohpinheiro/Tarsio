// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** "Sair" vale para todas as abas do painel neste navegador. */

const CHANNEL = 'tarsio-painel';
let channel: BroadcastChannel | null = null;

export function announceSignOut(): void {
  channel?.postMessage('signout');
}

export function onSignOutElsewhere(callback: () => void): void {
  if (typeof BroadcastChannel === 'undefined') return;
  channel?.close();
  channel = new BroadcastChannel(CHANNEL);
  channel.onmessage = (event) => {
    if (event.data === 'signout') callback();
  };
}
