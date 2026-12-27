// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

import './ui/styles.css';
import { bootMeasure, bootTime } from './core/boot-metrics';
import { bootTimeout, BootTimeoutError } from './core/boot-watchdog';
import { installAndroidKeys } from './input/android-keys';
import { createKV, loadPrefs, Store, type Prefs } from './core/storage';
import { loadCore } from './core/wasm';
import { loadThinCore, thinBridge, thinDevice, thinImageUrl } from './core/thin';
import { setImageUrlRewriter } from './ui/img';
import { profile, setEconomy } from './ui/perfstate';
import { App } from './ui/app';
import { browserDeviceLang, overrideStrings, resolveInitialLangState, setLang, tr, type Lang } from './ui/strings';
import { TOUCH_STRINGS } from './ui/touch-strings';
import { applyTheme } from './ui/theme';
import { isDesktopShell } from './core/net';
import { installDesktop } from './ui/desktop';
import { shellCall } from './ui/desktopmode';

function buildStage(): void {
  const app = document.getElementById('app') as HTMLElement;
  app.innerHTML = '<div id="stage"><div id="video-host"></div><div id="ui"></div></div>';
}

if (import.meta.env.DEV || __TN_TEST__) {
  void import('./devtools/snapshot').then((m) => m.installSnapshot());
}

/** Marca a interface de computador; a folha de estilo dela quem serve é a casca (nada pesa na TV). */
async function markDesktop(): Promise<void> {
  const preview = import.meta.env.DEV && new URLSearchParams(location.search).has('desktop');
  if (!isDesktopShell() && !preview) return;
  document.documentElement.classList.add('desktop');
  if (preview) await import('./ui/desktop.css');
}

/** Celular e tablet: textos sem teclas do controle e arranjo que acompanha a largura (ver `ui/touch.ts`). */
async function markTouch(): Promise<void> {
  document.documentElement.classList.add('touch');
  document.querySelector('meta[name=viewport]')?.setAttribute('content', 'width=device-width, initial-scale=1, minimum-scale=1, maximum-scale=1, user-scalable=no');
  overrideStrings(TOUCH_STRINGS);
  await import('./ui/mobile.css');
}

async function boot(): Promise<void> {
  try {
  installAndroidKeys();
  await markDesktop();
  buildStage();
  if (import.meta.env.DEV && new URLSearchParams(location.search).has('touch')) await markTouch();
  document.addEventListener('visibilitychange', () => document.body.classList.toggle('page-hidden', document.hidden));
  const kvStore = new Store(createKV());
  const rawPrefs = kvStore.load<Partial<Prefs>>('prefs', {});
  const savedSettings = kvStore.load<{ language?: Lang } | null>('settings', null);
  const prefs = loadPrefs(kvStore);
  applyTheme(prefs.theme);
  const initLang = resolveInitialLangState(rawPrefs.langMode, savedSettings?.language, savedSettings !== null, browserDeviceLang());
  setLang(initLang.lang);
  App.splash(tr('boot.core_stage'));
    const wasmStart = bootTime();
    // casco Android fino: o núcleo é o nativo (ponte `TarsioCore`); a página não carrega o wasm
    const bridge = thinBridge();
    if (bridge) {
      // orçamento de memória antes de criar a interface (tamanho de página, cache e capas)
      const dev = thinDevice(bridge);
      setEconomy(dev.cls === 'economy');
      if (dev.flags.includes('touch')) await markTouch();
      if (!dev.flags.includes('noproxy')) setImageUrlRewriter((u, w) => thinImageUrl(u, w, window.devicePixelRatio || 1, profile().coverScale));
    }
    const core = bridge ? loadThinCore(bridge) : await bootTimeout(loadCore(false, { warmup: true }));
    bootMeasure(bridge ? 'núcleo nativo' : 'carregar wasm', wasmStart);
    const app = new App();
    (window as unknown as { __tarsio?: App }).__tarsio = app;
    installDesktop(() => app.pressBack());
    await app.start(core);
    shellCall('pageReady');
  } catch (e) {
    const detail = e instanceof BootTimeoutError ? tr('boot.timeout_error', tr('boot.core_stage')) : e instanceof Error ? e.message : String(e);
    try { App.splash(tr('boot.error', detail), false); }
    catch { const app = document.getElementById('app'); if (app) app.textContent = tr('boot.error', detail); }
    console.error(e);
  }
}

void boot();
