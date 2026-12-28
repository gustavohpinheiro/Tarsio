// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Celular e tablet: escolha do arranjo, e nada disso na TV. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { dragScroll } from '../src/ui/drag';
import { isFluidUi, isMobileUi, isTouchUi, layoutKind, setImmersive } from '../src/ui/touch';

afterEach(() => vi.unstubAllGlobals());

describe('arranjo por tamanho de janela', () => {
  it('em pé (celular, tablet, janela dividida) é o de uma coluna', () => {
    expect(layoutKind(411, 866)).toBe('portrait');
    expect(layoutKind(800, 1232)).toBe('portrait');
    expect(layoutKind(640, 776)).toBe('portrait');
  });
  it('celular deitado não usa o palco reduzido; tablet deitado usa', () => {
    expect(layoutKind(866, 387)).toBe('landscape');
    expect(layoutKind(1280, 752)).toBe('stage');
  });
});

it('sem a marca do casco (TV e computador) nada é de toque', () => {
  vi.stubGlobal('document', { documentElement: { classList: { contains: () => false } } });
  expect([isTouchUi(), isMobileUi(), isFluidUi()]).toEqual([false, false, false]);
});

it('as barras do sistema só são pedidas ao casco no toque', () => {
  const calls: boolean[] = [];
  let touch = false;
  vi.stubGlobal('window', { TarsioWindow: { immersive: (on: boolean) => calls.push(on) } });
  vi.stubGlobal('document', { documentElement: { classList: { contains: () => touch } } });
  setImmersive(true);
  touch = true;
  setImmersive(true);
  setImmersive(false);
  expect(calls).toEqual([true, false]);
});

it('dispositivo híbrido: primeiro clique do mouse após arrasto por toque não é engolido', () => {
  const listeners = new Map<string, { fn: (e: unknown) => void; capture: boolean }[]>();
  const el = {
    offsetHeight: 200,
    offsetWidth: 200,
    getBoundingClientRect: () => ({ width: 200, height: 200 }),
    addEventListener: (type: string, fn: (e: unknown) => void, capture = false) => {
      const list = listeners.get(type) ?? [];
      list.push({ fn, capture });
      listeners.set(type, list);
    },
  } as unknown as HTMLElement;
  let moved = 0;
  vi.stubGlobal('requestAnimationFrame', () => 1);
  vi.stubGlobal('cancelAnimationFrame', () => {});
  dragScroll(el, 'y', { move: (d) => { moved += d; } });

  const emit = (type: string, ev: Record<string, unknown>) => {
    let stopped = false;
    const e = {
      stopPropagation: () => { stopped = true; },
      stopImmediatePropagation: () => { stopped = true; },
      ...ev,
    };
    for (const h of (listeners.get(type) ?? []).filter((x) => x.capture)) {
      h.fn(e);
      if (stopped) return false;
    }
    for (const h of (listeners.get(type) ?? []).filter((x) => !x.capture)) {
      h.fn(e);
      if (stopped) return false;
    }
    return true;
  };

  // Arrasto com o dedo (não dispara clique sintético no navegador)
  emit('pointerdown', { pointerType: 'touch', pointerId: 1, clientX: 50, clientY: 100 });
  emit('pointermove', { pointerType: 'touch', pointerId: 1, clientX: 50, clientY: 60 });
  emit('pointerup', { pointerType: 'touch', pointerId: 1, clientX: 50, clientY: 60 });
  expect(moved).toBeGreaterThan(0);

  // Primeiro clique do mouse em seguida precisa passar intacto
  emit('pointerdown', { pointerType: 'mouse', pointerId: 2, clientX: 50, clientY: 60 });
  emit('pointerup', { pointerType: 'mouse', pointerId: 2, clientX: 50, clientY: 60 });
  expect(emit('click', { pointerType: 'mouse' })).toBe(true);
});

it('.sf-clear e .epg-pick-btn têm altura mínima de 44 px no toque', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.touch[^{]*\.sf-clear[^}]*min-height:\s*44px/);
  expect(css).toMatch(/html\.touch[^{]*\.epg-pick-btn[^}]*min-height:\s*44px/);
  expect(css).not.toMatch(/html\.mobile\s+\.sf-clear[^}]*\bheight:\s*40px/);
  expect(css).not.toMatch(/html\.mobile\s+\.epg-pick-btn[^}]*min-height:\s*40px/);
});

it('no Ao vivo em pé canal sem número não deixa espaço vazio antes do logotipo', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile-portrait\s+\.screen-live\s+\.row\s+\.num:empty\s*\{\s*display:\s*none;\s*\}/);
  expect(css).toMatch(/html\.mobile-portrait\s+\.screen-live\s+\.row\s+\.num:empty\s*\+\s*\*\s*\{\s*margin-left:\s*0;\s*\}/);
});

it('primeira abertura no celular usa uma coluna, mascote menor em cima, áreas seguras, rolagem e texto >= 14px', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.first-run\s*\{[^}]*flex-direction:\s*column/);
  expect(css).toMatch(/html\.mobile\s+\.first-run\s*\{[^}]*justify-content:\s*flex-start/);
  expect(css).toMatch(/html\.mobile\s+\.first-run\s*\{[^}]*safe-area-inset-/);
  expect(css).toMatch(/html\.mobile\s+\.first-mascot\s*\{[^}]*display:\s*block[^}]*order:\s*-1/);
  expect(css).not.toMatch(/html\.mobile\s+\.first-mascot\s*\{\s*display:\s*none/);
  expect(css).not.toMatch(/html\.mobile\s+\.first-main\s+\.onboarding-steps\s*\{[^}]*font-size:\s*1[0-3]px/);
  expect(css).not.toMatch(/html\.mobile\s+\.(?:first-main\s+\.)?disclaimer\s*\{[^}]*font-size:\s*1[0-3]px/);
  expect(css).toMatch(/html\.mobile\s+\.first-done\s+h1\s*\{[^}]*font-size:\s*(?:1[4-9]|[2-3]\d)px/);
});

it('telas da Conta e recuperação adaptam código, QR, LGPD, resumo e rótulos para leitura e toque', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.backup-code\s*\{[^}]*font-size:\s*(?:1[4-9]|20)px[^}]*word-break:\s*break-all/);
  expect(css).toMatch(/html\.mobile\s+\.backup-qr\s*\{[^}]*width:\s*(?:1[4-9]\d|200)px/);
  expect(css).toMatch(/html\.mobile\s+\.account-lgpd\s*\{[^}]*font-size:\s*1[4-9]px/);
  expect(css).toMatch(/html\.mobile\s+\.account-diff\s*\{[^}]*font-size:\s*1[4-9]px/);
  expect(css).toMatch(/\.field\s*>\s*span[^}]*font-size:\s*1[4-9]px/);
});

it('avisos, estado vazio e gravações têm rolagem, texto >= 14px e botão apagar >= 44px', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.news-body\s*\{[^}]*overflow-y:\s*auto[^}]*font-size:\s*1[4-9]px/);
  expect(css).toMatch(/html\.mobile\s+\.rec-del\s*\{[^}]*min-width:\s*44px[^}]*min-height:\s*44px/);
  expect(css).toMatch(/html\.mobile\s+\.rec-title\s*\{[^}]*font-size:\s*1[4-9]px/);
  expect(css).toMatch(/html\.mobile\s+\.empty-art\s*\{[^}]*font-size:\s*64px/);
  expect(css).toMatch(/html\.mobile\s+\.empty-state\s+p\s*\{[^}]*font-size:\s*1[4-9]px/);
});

it('seletor de perfil, grade de avatares e diálogo de PIN cabem no celular com alvos >= 44px', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.avatar-grid\s*\{[^}]*grid-template-columns:\s*repeat\(4,/);
  expect(css).toMatch(/html\.mobile\s+\.avatar-choice\s*\{[^}]*min-width:\s*48px[^}]*min-height:\s*48px/);
  expect(css).toMatch(/html\.mobile\s+\.pin-modal\s+\.search-box\.pin-slots\s*\{[^}]*height:\s*48px/);
  expect(css).toMatch(/html\.mobile\s+\.numpad\s*\{[^}]*grid-template-columns:\s*repeat\(3,\s*minmax\(/);
  expect(css).toMatch(/html\.mobile\s+\.numpad\s+\.key\s*\{[^}]*min-height:\s*4[48]px/);
  expect(css).toMatch(/html\.mobile\s+\.choose-list\s*\{[^}]*touch-action:\s*pan-y/);
});

it('player móvel adapta cartão estacionado, status de reconexão, selo REC e próximo episódio', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.player-pause-card\s*\{[^}]*max-height:\s*92%[^}]*overflow-y:\s*auto/);
  expect(css).toMatch(/html\.mobile\s+\.player-pause-thumb\.live-logo\s*\{[^}]*width:\s*64px/);
  expect(css).toMatch(/html\.mobile\s+\.player-pause-meta,\s*html\.mobile\s+\.player-pause-btn\s*\{[^}]*font-size:\s*14px/);
  expect(css).toMatch(/html\.mobile\s+\.player-status\s+\.loading-label\s*\{[^}]*font-size:\s*14px/);
  expect(css).toMatch(/html\.mobile\s+\.player-rec-badge\s*\{[^}]*font-size:\s*12px/);
  expect(css).toMatch(/html\.mobile\s+\.next-episode-card\s+\.btn\s*\{[^}]*min-height:\s*44px/);
});

it('player em pé coloca Voltar no canto superior esquerdo sobre o vídeo (>=44px, área segura) e controles numa única linha', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile-portrait\s+\.player\s*>\s*\.pbtn\.back\s*\{[^}]*position:\s*absolute[^}]*top:\s*calc\(48px\s*\+\s*env\(safe-area-inset-top[^}]*left:\s*calc\(10px\s*\+\s*env\(safe-area-inset-left[^}]*width:\s*44px[^}]*height:\s*44px/);
  expect(css).toMatch(/html\.mobile-portrait\s+\.osd\s+\.ctl\s*\{[^}]*flex-wrap:\s*nowrap[^}]*overflow-x:\s*visible/);
  expect(css).toMatch(/html\.mobile-portrait\s+\.osd\s+\.ctl\s+\.pbtn\s*\{[^}]*width:\s*44px[^}]*height:\s*44px/);
  expect(css).toMatch(/html\.mobile-portrait\s+\.osd\s+\.ctl\s+\.pbtn-label\s*\{\s*display:\s*none;\s*\}/);
});

it('primeira abertura móvel alinha mascote e aviso com texto à esquerda, adapta deitado e separa grupos do idioma', () => {
  const css = readFileSync(join(__dirname, '../src/ui/mobile.css'), 'utf8');
  expect(css).toMatch(/html\.mobile\s+\.first-mascot\s*\{[^}]*text-align:\s*left/);
  expect(css).toMatch(/html\.mobile\s+\.first-main\s+\.disclaimer\s*\{[^}]*text-align:\s*left/);
  expect(css).toMatch(/html\.mobile-land\s+\.first-run\s*\{[^}]*flex-direction:\s*row[^}]*overflow-y:\s*auto/);
  expect(css).toMatch(/html\.mobile\s+\.first-run::-webkit-scrollbar\s*\{/);
  expect(css).toMatch(/html\.mobile\s+\.langs\s*\{[^}]*flex-wrap:\s*wrap/);
});

it('esconde o cartão "Conectando… 0%" ao chegar o primeiro quadro e move Voltar no modo em pé', async () => {
  class El {
    children: El[] = [];
    parentElement: El | null = null;
    className = ''; textContent = ''; innerHTML = ''; style: Record<string, string> = {}; dataset: Record<string, string> = {}; attributes: Record<string, string> = {};
    classList = {
      contains: (c: string) => this.className.split(/\s+/).includes(c),
      toggle: (c: string, force?: boolean) => {
        const set = new Set(this.className.split(/\s+/).filter(Boolean));
        const on = force !== undefined ? force : !set.has(c);
        if (on) set.add(c); else set.delete(c);
        this.className = Array.from(set).join(' ');
      },
      add: (c: string) => this.classList.toggle(c, true),
      remove: (c: string) => this.classList.toggle(c, false),
    };
    appendChild(c: El) {
      if (c.parentElement) c.parentElement.removeChild(c);
      this.children.push(c); c.parentElement = this; return c;
    }
    removeChild(c: El) { this.children = this.children.filter(x => x !== c); if (c.parentElement === this) c.parentElement = null; return c; }
    insertBefore(c: El) { return this.appendChild(c); }
    addEventListener() {}
    removeAttribute(k: string) { delete this.attributes[k]; }
    setAttribute(k: string, v: string) { this.attributes[k] = v; }
    querySelector(sel: string): El | null {
      const cls = sel.startsWith('.') ? sel.slice(1) : sel;
      for (const c of this.children) {
        if (c.classList.contains(cls)) return c;
        const found = c.querySelector(sel);
        if (found) return found;
      }
      return null;
    }
    getBoundingClientRect() { return { left: 0, top: 0, width: 360, height: 640 }; }
    all(): El[] { return [this as El].concat(...this.children.map(c => c.all())); }
  }
  const classes = new Set<string>(['touch', 'mobile', 'mobile-portrait']);
  vi.stubGlobal('document', {
    documentElement: { classList: { contains: (c: string) => classes.has(c) } },
    body: { classList: { toggle() {}, add() {}, remove() {} } },
    createElement: () => new El(),
    createTextNode: (s: string) => Object.assign(new El(), { textContent: s }),
  });
  vi.stubGlobal('window', {});
  const listeners = new Map<string, ((...a: unknown[]) => void)[]>();
  const adapter = {
    name: 'android',
    audioSupport: 'none',
    init() {},
    open: async () => {},
    play() {}, pause() {}, stop() {}, seekTo() {},
    position: () => 0, duration: () => 0, bufferPercent: () => 0, tracks: () => [],
    setRect() {}, setAspect() {},
    on: (ev: string, cb: (...a: unknown[]) => void) => {
      const arr = listeners.get(ev) ?? []; arr.push(cb); listeners.set(ev, arr);
    },
    destroy() {},
  };
  const { PlaybackController } = await import('../src/ui/playback');
  const { PlayerScreen } = await import('../src/ui/screens/player');
  const pb = new PlaybackController({
    core: { raw: { video_resolution: () => '', subtitle_delay: (ms: number) => ms, access_revision: () => '1', buffer_timeout_seconds: () => 15, subtitle_queue: () => ({ add() {}, text_at: () => '', clear() {}, free() {} }) }, snapshot: () => ({ settings: { buffer_ms: 2000 } }), item: () => null } as never,
    net: { playbackUrl: (u: string) => u } as never,
    adapter: adapter as never,
    resume: { activeProfile: () => 'p1', get: () => undefined, set() {} } as never,
    altServers: () => ({ servers: {}, hosts: {} }),
    toScreen: r => r,
    nowSec: () => 1000,
    onProgressSaved() {},
  });
  const ctx = {
    core: { raw: { t: (k: string) => k, video_resolution: () => '', subtitle_delay: (ms: number) => ms, sleep_due: () => false, sleep_warning: () => false, next_offer: () => false, next_episode_due: () => false, subtitle_queue: () => ({ add() {}, text_at: () => '', clear() {}, free() {} }) }, nowNext: () => ({}), item: () => null },
    snap: () => ({ session: { id: 1, channel: { id: 'c1', name: 'Canal', live: true, catchup_days: 0 } }, entry: null, settings: {} }),
    playback: pb,
    prefs: () => ({}),
    resume: { get: () => undefined },
    modal: { open: false, confirm() {} },
    nowSec: () => 1000,
    toast() {}, dispatch() {}, savePrefs() {},
  } as never;
  const screen = new PlayerScreen(ctx);
  const root = screen.el as unknown as El;
  const statusEl = root.children.find(c => c.classList.contains('player-status'))!;
  const backEl = root.all().find(c => c.classList.contains('back'))!;
  expect(backEl.parentElement).toBe(root);

  classes.delete('mobile-portrait');
  screen.refresh();
  const ctlEl = root.all().find(c => c.classList.contains('ctl'))!;
  expect(backEl.parentElement).toBe(ctlEl);

  pb.state = 'loading';
  screen.refresh();
  expect(statusEl.style.display).toBe('block');

  for (const cb of listeners.get('firstFrame') ?? []) cb();
  screen.refresh();
  expect(pb.frameRendered).toBe(true);
  expect(statusEl.style.display).toBe('none');

  for (const cb of listeners.get('state') ?? []) cb('playing');
  for (const cb of listeners.get('state') ?? []) cb('buffering');
  screen.refresh();
  expect(statusEl.style.display).toBe('block');
});

it('tablet deitado restaura altura e posicionamento do diálogo depois que o teclado fecha', async () => {
  vi.resetModules();
  const classes = new Set(['touch']);
  const inp = { tagName: 'INPUT', isContentEditable: false } as unknown as HTMLElement;
  let winH = 800;
  class MEl {
    tagName = 'DIV';
    className = '';
    style: Record<string, string> = {};
    children: MEl[] = [];
    parentElement: MEl | null = null;
    classList = {
      contains: (c: string) => classes.has(c),
      toggle: (c: string, f?: boolean) => { if (f === undefined) classes.has(c) ? classes.delete(c) : classes.add(c); else f ? classes.add(c) : classes.delete(c); },
      add: (...cs: string[]) => cs.forEach(c => classes.add(c)),
      remove: (...cs: string[]) => cs.forEach(c => classes.delete(c)),
    };
    appendChild(c: MEl) { c.parentElement = this; this.children.push(c); return c; }
    remove() { this.parentElement = null; }
    contains() { return false; }
    setAttribute() {}
    addEventListener() {}
    querySelector() { return null; }
    getBoundingClientRect() { return { top: 0, bottom: 0, height: 0, width: 0 }; }
  }
  const docEl = new MEl();
  vi.stubGlobal('document', {
    documentElement: docEl,
    activeElement: inp,
    createElement: () => new MEl(),
    createTextNode: (t: string) => Object.assign(new MEl(), { textContent: t }),
    querySelectorAll: () => [],
  });
  vi.stubGlobal('window', {
    get innerWidth() { return 1280; },
    get innerHeight() { return winH; },
    screen: { width: 1280, height: 800 },
  });

  const { ModalHost } = await import('../src/ui/modal');
  const { App } = await import('../src/ui/app');
  const modalEl = new MEl() as unknown as HTMLElement;
  const host = new ModalHost(new MEl() as unknown as HTMLElement);
  host.show({ el: modalEl, onKey: () => false });

  const app = Object.create(App.prototype) as any;
  app.stage = new MEl();
  app.modal = host;
  app.fitKey = '';
  app.fitSize = null;
  app.playback = null;
  app.screen = null;

  app.fit();
  expect(modalEl.style.maxHeight || '').toBe('');

  winH = 420;
  app.fit();
  expect(modalEl.style.maxHeight).toMatch(/^\d+px$/);
  expect(modalEl.style.overflow).toBe('auto');

  winH = 800;
  app.fit();
  expect(modalEl.style.maxHeight).toBe('');
  expect(modalEl.style.overflow).toBe('');
});

it('controles em retrato cabem em 360 px sem rolagem oculta e levam ações secundárias para Mais', async () => {
  vi.resetModules();
  const classes = new Set(['touch', 'mobile', 'mobile-portrait']);
  class PEl {
    tagName = 'DIV';
    className = '';
    textContent = '';
    innerHTML = '';
    style: Record<string, string> = {};
    dataset: Record<string, string> = {};
    attributes: Record<string, string> = {};
    children: PEl[] = [];
    parentElement: PEl | null = null;
    listeners: Record<string, ((e?: { stopPropagation?: () => void }) => void)[]> = {};
    classList = {
      contains: (c: string) => classes.has(c) || this.className.split(/\s+/).includes(c),
      toggle: (c: string, f?: boolean) => { if (f !== undefined) { const has = this.className.split(/\s+/).includes(c); if (f && !has) this.className += ' ' + c; if (!f && has) this.className = this.className.split(/\s+/).filter(x => x !== c).join(' '); } },
      add: (...cs: string[]) => cs.forEach(c => { this.className = (this.className + ' ' + c).trim(); }),
      remove: (...cs: string[]) => { this.className = this.className.split(/\s+/).filter(x => !cs.includes(x)).join(' '); },
    };
    appendChild(c: PEl) { if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c); c.parentElement = this; this.children.push(c); return c; }
    insertBefore(c: PEl, ref: PEl | null) {
      if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c);
      c.parentElement = this;
      const idx = ref ? this.children.indexOf(ref) : -1;
      if (idx >= 0) this.children.splice(idx, 0, c);
      else this.children.push(c);
      return c;
    }
    setAttribute(k: string, v: string) { this.attributes[k] = v; }
    addEventListener(ev: string, fn: (e?: { stopPropagation?: () => void }) => void) { (this.listeners[ev] ??= []).push(fn); }
    click() { for (const fn of this.listeners.click ?? []) fn({ stopPropagation() {} }); }
    querySelector(sel: string) { return this.all().find(n => n.className.split(/\s+/).includes(sel.replace(/^\./, ''))) ?? null; }
    getBoundingClientRect() { return { left: 0, width: 100 }; }
    all(): PEl[] { return [this as PEl].concat(...this.children.map(c => c.all())); }
  }
  vi.stubGlobal('document', {
    documentElement: { classList: { contains: (c: string) => classes.has(c) } },
    createElement: () => new PEl(),
    createTextNode: (t: string) => Object.assign(new PEl(), { textContent: t }),
    querySelectorAll: () => [],
    hidden: false,
  });

  const { PlayerScreen } = await import('../src/ui/screens/player');
  const choose = vi.fn();
  const ctx = {
    core: {
      raw: {
        t: (k: string) => k,
        video_resolution: () => '',
        subtitle_delay: (ms: number) => ms,
        sleep_due: () => false,
        sleep_warning: () => false,
        next_offer: () => false,
        next_episode_due: () => false,
        subtitle_queue: () => ({ add() {}, text_at: () => '', clear() {}, free() {} }),
      },
      nowNext: () => ({}),
      item: () => null,
    },
    snap: () => ({
      session: { id: 1, channel: { id: 'c1', name: 'Canal', live: true, catchup_days: 7 } },
      entry: null,
      settings: {},
    }),
    playback: {
      state: 'playing',
      live: true,
      reconnecting: 0,
      frameRendered: true,
      hasPlayed: true,
      currentId: 'c1',
      currentUrl: 'http://example.com/a.m3u8',
      hasCustomHeaders: false,
      currentFormat: 'hls',
      adapter: { name: 'android', duration: () => 0, position: () => 0, bufferPercent: () => null },
      videoFilters: () => ['normal'],
      videoFilter: 'normal',
      aspect: 'auto',
      errorMessage: () => '',
      position: () => 0,
      nextEpisodeCached: () => null,
      providerBusy: () => false,
      onChange: () => () => {},
      tracks: () => [],
    },
    recorder: { activeState: () => null, isRecordingEnabled: () => true, isRecordingChannel: () => false },
    cast: { canCast: () => true, isCasting: () => false, state: () => ({ available: true }), onChange: () => () => {} },
    prefs: () => ({}),
    resume: { get: () => undefined },
    modal: { open: false, confirm() {}, choose },
    nowSec: () => 1000,
    toast() {}, dispatch() {}, savePrefs() {},
  } as never;

  const screen = new PlayerScreen(ctx);
  const root = screen.el as unknown as PEl;
  const ctl = root.all().find(c => c.classList.contains('ctl'))!;
  const visibleCtl = () => ctl.children.filter(b => b.style.display !== 'none');

  expect(visibleCtl().length).toBeLessThanOrEqual(6);
  const moreBtn = visibleCtl().find(b => b.dataset.more === '1')!;
  moreBtn.click();
  expect(choose).toHaveBeenCalledTimes(1);
  const labels = (choose.mock.calls[0][1] as { label: string }[]).map(o => o.label);
  expect(labels.length).toBeGreaterThanOrEqual(6);

  // Sem modo em pé mantém todos os botões na barra
  classes.delete('mobile-portrait');
  screen.refresh();
  expect(visibleCtl().length).toBeGreaterThanOrEqual(8);
});

it('pular abertura fica diretamente visível em retrato e fora de Mais, cabendo em 360 px', async () => {
  vi.resetModules();
  const classes = new Set(['touch', 'mobile', 'mobile-portrait']);
  class PEl {
    tagName = 'DIV';
    className = '';
    textContent = '';
    innerHTML = '';
    style: Record<string, string> = {};
    dataset: Record<string, string> = {};
    attributes: Record<string, string> = {};
    children: PEl[] = [];
    parentElement: PEl | null = null;
    listeners: Record<string, ((e?: { stopPropagation?: () => void }) => void)[]> = {};
    classList = {
      contains: (c: string) => classes.has(c) || this.className.split(/\s+/).includes(c),
      toggle: (c: string, f?: boolean) => { if (f !== undefined) { const has = this.className.split(/\s+/).includes(c); if (f && !has) this.className += ' ' + c; if (!f && has) this.className = this.className.split(/\s+/).filter(x => x !== c).join(' '); } },
      add: (...cs: string[]) => cs.forEach(c => { this.className = (this.className + ' ' + c).trim(); }),
      remove: (...cs: string[]) => { this.className = this.className.split(/\s+/).filter(x => !cs.includes(x)).join(' '); },
    };
    appendChild(c: PEl) { if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c); c.parentElement = this; this.children.push(c); return c; }
    insertBefore(c: PEl, ref: PEl | null) {
      if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c);
      c.parentElement = this;
      const idx = ref ? this.children.indexOf(ref) : -1;
      if (idx >= 0) this.children.splice(idx, 0, c);
      else this.children.push(c);
      return c;
    }
    setAttribute(k: string, v: string) { this.attributes[k] = v; }
    addEventListener(ev: string, fn: (e?: { stopPropagation?: () => void }) => void) { (this.listeners[ev] ??= []).push(fn); }
    click() { for (const fn of this.listeners.click ?? []) fn({ stopPropagation() {} }); }
    querySelector(sel: string) { return this.all().find(n => n.className.split(/\s+/).includes(sel.replace(/^\./, ''))) ?? null; }
    getBoundingClientRect() { return { left: 0, width: 100 }; }
    all(): PEl[] { return [this as PEl].concat(...this.children.map(c => c.all())); }
  }
  vi.stubGlobal('document', {
    documentElement: { classList: { contains: (c: string) => classes.has(c) } },
    createElement: () => new PEl(),
    createTextNode: (t: string) => Object.assign(new PEl(), { textContent: t }),
    querySelectorAll: () => [],
    hidden: false,
  });

  const { PlayerScreen } = await import('../src/ui/screens/player');
  const { setLang, tr } = await import('../src/ui/strings');
  setLang('pt-BR');
  const choose = vi.fn();
  const pb = {
    state: 'playing',
    live: false,
    reconnecting: 0,
    frameRendered: true,
    hasPlayed: true,
    currentId: 'ep:ser1:1',
    currentUrl: 'http://example.com/ep.mp4',
    hasCustomHeaders: false,
    currentFormat: 'mp4',
    adapter: { name: 'android', duration: () => 1_000_000, position: () => 10_000, bufferPercent: () => null },
    videoFilters: () => ['normal'],
    videoFilter: 'normal',
    aspect: 'auto',
    errorMessage: () => '',
    position: () => 10_000,
    duration: () => 1_000_000,
    nextEpisodeCached: () => null,
    nextEpisodeOf: async () => null,
    providerBusy: () => false,
    onChange: () => () => {},
    tracks: () => [],
  };
  const ctx = {
    core: {
      raw: {
        t: (k: string) => k,
        video_resolution: () => '',
        subtitle_delay: (ms: number) => ms,
        sleep_due: () => false,
        sleep_warning: () => false,
        next_offer: () => false,
        next_episode_due: () => false,
        subtitle_queue: () => ({ add() {}, text_at: () => '', clear() {}, free() {} }),
      },
      nowNext: () => ({}),
      item: (id: string) => (id === 'ser1' ? { id: 'ser1', kind: 'series', name: 'Série' } : null),
    },
    snap: () => ({
      session: { id: 1, channel: { id: 'ep:ser1:1', name: 'Ep 1', live: false, catchup_days: 0 } },
      entry: null,
      settings: {},
    }),
    playback: pb,
    recorder: { activeState: () => null, isRecordingEnabled: () => true, isRecordingChannel: () => false },
    cast: { canCast: () => true, isCasting: () => false, state: () => ({ available: true }), onChange: () => () => {} },
    prefs: () => ({ manualSkipSeconds: 85 }),
    resume: { get: () => undefined },
    modal: { open: false, confirm() {}, choose },
    nowSec: () => 1000,
    toast() {}, dispatch() {}, savePrefs() {},
  } as never;

  const screen = new PlayerScreen(ctx);
  const root = screen.el as unknown as PEl;
  const ctl = root.all().find(c => c.classList.contains('ctl'))!;
  const visibleCtl = () => ctl.children.filter(b => b.style.display !== 'none');

  const skipBtn = visibleCtl().find(b => b.attributes['aria-label'] === tr('series.skip_intro_manual', 85));
  expect(skipBtn).toBeDefined();
  // 7 botões x (44 + 2 px margem) = 322 px <= 336 px disponíveis em 360 px
  expect(visibleCtl().length).toBeLessThanOrEqual(7);

  const moreBtn = visibleCtl().find(b => b.dataset.more === '1')!;
  moreBtn.click();
  expect(choose).toHaveBeenCalledTimes(1);
  const labels = (choose.mock.calls[0][1] as { label: string }[]).map(o => o.label);
  expect(labels).not.toContain(tr('series.skip_intro_manual', 85));
  expect(labels).not.toContain(tr('series.skip_intro'));

  pb.state = 'error';
  screen.refresh();
  expect(visibleCtl().length).toBeLessThanOrEqual(7);
});

it('player resolve série de episódio do casco fino (id sem prefixo ep:) para Pular abertura', async () => {
  vi.resetModules();
  const classes = new Set(['touch', 'mobile', 'mobile-portrait']);
  class PEl {
    tagName = 'DIV';
    className = '';
    textContent = '';
    innerHTML = '';
    style: Record<string, string> = {};
    dataset: Record<string, string> = {};
    attributes: Record<string, string> = {};
    children: PEl[] = [];
    parentElement: PEl | null = null;
    listeners: Record<string, ((e?: { stopPropagation?: () => void }) => void)[]> = {};
    classList = {
      contains: (c: string) => classes.has(c) || this.className.split(/\s+/).includes(c),
      toggle: (c: string, f?: boolean) => { if (f !== undefined) { const has = this.className.split(/\s+/).includes(c); if (f && !has) this.className += ' ' + c; if (!f && has) this.className = this.className.split(/\s+/).filter(x => x !== c).join(' '); } },
      add: (...cs: string[]) => cs.forEach(c => { this.className = (this.className + ' ' + c).trim(); }),
      remove: (...cs: string[]) => { this.className = this.className.split(/\s+/).filter(x => !cs.includes(x)).join(' '); },
    };
    appendChild(c: PEl) { if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c); c.parentElement = this; this.children.push(c); return c; }
    insertBefore(c: PEl, ref: PEl | null) {
      if (c.parentElement) c.parentElement.children = c.parentElement.children.filter(x => x !== c);
      c.parentElement = this;
      const idx = ref ? this.children.indexOf(ref) : -1;
      if (idx >= 0) this.children.splice(idx, 0, c);
      else this.children.push(c);
      return c;
    }
    setAttribute(k: string, v: string) { this.attributes[k] = v; }
    addEventListener(ev: string, fn: (e?: { stopPropagation?: () => void }) => void) { (this.listeners[ev] ??= []).push(fn); }
    click() { for (const fn of this.listeners.click ?? []) fn({ stopPropagation() {} }); }
    querySelector(sel: string) { return this.all().find(n => n.className.split(/\s+/).includes(sel.replace(/^\./, ''))) ?? null; }
    getBoundingClientRect() { return { left: 0, width: 100 }; }
    all(): PEl[] { return [this as PEl].concat(...this.children.map(c => c.all())); }
  }
  vi.stubGlobal('document', {
    documentElement: { classList: { contains: (c: string) => classes.has(c) } },
    createElement: () => new PEl(),
    createTextNode: (t: string) => Object.assign(new PEl(), { textContent: t }),
    querySelectorAll: () => [],
    hidden: false,
  });

  const { PlayerScreen } = await import('../src/ui/screens/player');
  const { setLang, tr } = await import('../src/ui/strings');
  setLang('pt-BR');
  const pb = {
    state: 'playing',
    live: false,
    reconnecting: 0,
    frameRendered: true,
    hasPlayed: true,
    currentId: 'e12345678',
    currentUrl: 'http://example.com/ep.mp4',
    hasCustomHeaders: false,
    currentFormat: 'mp4',
    adapter: { name: 'android', duration: () => 1_000_000, position: () => 5_000, bufferPercent: () => null },
    videoFilters: () => ['normal'],
    videoFilter: 'normal',
    aspect: 'auto',
    errorMessage: () => '',
    position: () => 5_000,
    duration: () => 1_000_000,
    nextEpisodeCached: () => null,
    nextEpisodeOf: async () => null,
    providerBusy: () => false,
    onChange: () => () => {},
    tracks: () => [],
  };
  const ctx = {
    core: {
      raw: {
        t: (k: string) => k,
        video_resolution: () => '',
        subtitle_delay: (ms: number) => ms,
        sleep_due: () => false,
        sleep_warning: () => false,
        next_offer: () => false,
        next_episode_due: () => false,
        subtitle_queue: () => ({ add() {}, text_at: () => '', clear() {}, free() {} }),
      },
      nowNext: () => ({}),
      item: (id: string) => id === 'e12345678'
        ? { id: 'e12345678', kind: 'episode', name: 'Ep 1', series: 'm3u-cam' }
        : id === 'm3u-cam'
          ? { id: 'm3u-cam', kind: 'series', name: 'Caminandes' }
          : null,
    },
    snap: () => ({
      session: { id: 1, channel: { id: 'e12345678', name: 'Ep 1', live: false, catchup_days: 0 } },
      entry: null,
      settings: {},
    }),
    playback: pb,
    recorder: { activeState: () => null, isRecordingEnabled: () => false, isRecordingChannel: () => false },
    cast: { canCast: () => false, isCasting: () => false, state: () => ({ available: false }), onChange: () => () => {} },
    prefs: () => ({ manualSkipSeconds: 85 }),
    resume: { get: () => undefined },
    modal: { open: false, confirm() {}, choose: vi.fn() },
    nowSec: () => 1000,
    toast() {}, dispatch() {}, savePrefs() {},
  } as never;

  const screen = new PlayerScreen(ctx);
  const root = screen.el as unknown as PEl;
  const ctl = root.all().find(c => c.classList.contains('ctl'))!;
  const visibleCtl = () => ctl.children.filter(b => b.style.display !== 'none');
  expect(visibleCtl().find(b => b.attributes['aria-label'] === tr('series.skip_intro_manual', 85))).toBeDefined();
});
