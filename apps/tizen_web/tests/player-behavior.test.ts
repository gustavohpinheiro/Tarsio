// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';
import { PlayerScreen } from '../src/ui/screens/player';
import { ModalHost } from '../src/ui/modal';
import type { Ctx } from '../src/ui/ctx';
import type { TrackInfo } from '../src/player/adapter';
import { AvPlayAdapter, type AvPlayApi } from '../src/player/avplay';
import { Html5Adapter } from '../src/player/html5';
import { defaultBindings, mapKey, remapKey } from '../src/input/keys';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { hasKey } from '../src/ui/strings';
import { setEconomy } from '../src/ui/perfstate';

const { Engine: VideoEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const videoCore = new VideoEngine();

it('cadastra todas as chaves literais usadas pela interface', () => {
  const scan = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(e => e.isDirectory() ? scan(join(dir, e.name)) : e.name.endsWith('.ts') ? [join(dir, e.name)] : []);
  const missing: string[] = [];
  for (const file of scan('src/ui')) {
    const source = readFileSync(file, 'utf8');
    const re = /\btr\(\s*(['"])([^'"]+)\1\s*[,)]/g;
    let match: RegExpExecArray | null;
    while ((match = re.exec(source))) if (!hasKey(match[2])) missing.push(`${file}: ${match[2]}`);
  }
  expect(missing).toEqual([]);
});

it('mantém transparente a raiz da página sobre o vídeo nativo', () => {
  const css = readFileSync('src/ui/styles.css', 'utf8');
  expect(css).toMatch(/html\s*\{\s*background:\s*transparent/);
  expect(css).toMatch(/body\s*\{\s*background:\s*var\(--bg\)/);
  expect(css).toMatch(/body\.native-video\s*,\s*body\.native-video #stage\s*\{\s*background:\s*transparent/);
  expect(css).toContain('body:not(.native-video-visible):not(.has-player) #stage::before');
  expect(css).toContain('body.native-video-visible .detail-screen::before { display: none; }');
  expect(css).toContain('.col:not(.col-preview)::before');
});

it.each([false, true])('promove e devolve a prévia AVPlay sem fechar (já tocando: %s)', (alreadyPlaying) => {
  let ready = () => {};
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: (ok: () => void) => { ready = ok; }, getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  let screen = 'player';
  const req = { url: 'http://example.invalid/a', headers: {}, access_ticket: 1 };
  const deps = { adapter: new AvPlayAdapter(api, videoCore), core: { raw: { confirm_playback: (_id: string, ticket: number) => ticket === 1 || ticket === 2 }, playbackRequest: () => req, snapshot: () => ({ screen, session: { channel: { id: 'a', name: 'A', live: true } }, settings: { preview: true, buffer_ms: 1000 } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps);
  p.preview('a', { x: 10, y: 20, w: 300, h: 200 });
  if (alreadyPlaying) ready();
  p.play(1, req.url, {}, 'a', 2);
  p.stopPreview();
  expect(api.open).toHaveBeenCalledTimes(1); expect(api.stop).not.toHaveBeenCalled(); expect(api.close).not.toHaveBeenCalled();
  if (!alreadyPlaying) ready(); expect(api.play).toHaveBeenCalledTimes(1);
  screen = 'live'; p.stop(1); p.preview('a', { x: 10, y: 20, w: 300, h: 200 });
  expect(api.open).toHaveBeenCalledTimes(1); expect(api.stop).not.toHaveBeenCalled();
  p.stopAll();
});

it('sem prévia (modo economia), sair da tela cheia para o Ao vivo fecha o vídeo', () => {
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: vi.fn(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  const req = { url: 'http://example.invalid/a', headers: {} };
  const deps = { adapter: new AvPlayAdapter(api, videoCore), core: { raw: {}, playbackRequest: () => req, snapshot: () => ({ screen: 'live', session: { channel: { id: 'a', name: 'A', live: true } }, settings: { preview: true, buffer_ms: 1000 } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps);
  setEconomy(true);
  try {
    p.play(1, req.url, {}, 'a');
    p.stop(1);
    expect(p.currentId).toBeNull();
    expect(p.isPreview()).toBe(false);
  } finally { setEconomy(false); }
});

it('expira prévia sem resposta e tenta novamente em tela cheia', () => {
  vi.useFakeTimers();
  try {
    const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: vi.fn(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
    const req = { url: 'http://example.invalid/a', headers: {} };
    const deps = { adapter: new AvPlayAdapter(api, videoCore), core: { raw: {}, playbackRequest: () => req, snapshot: () => ({ session: { channel: { id: 'a', name: 'A', live: true } }, settings: { buffer_ms: 1000 } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
    const p = new PlaybackController(deps); p.preview('a', { x: 0, y: 0, w: 300, h: 200 });
    vi.advanceTimersByTime(15_000); expect(p.state).toBe('error');
    p.play(1, req.url, {}, 'a'); expect(api.open).toHaveBeenCalledTimes(2);
    p.stopAll();
  } finally { vi.useRealTimers(); }
});

class FakeElement {
  children: FakeElement[] = [];
  parent: FakeElement | null = null;
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  className = '';
  textContent = '';
  innerHTML = '';
  attributes: Record<string, string> = {};
  classList = {
    add: (c: string) => { if (!this.className.split(' ').includes(c)) this.className += ' ' + c; },
    remove: (c: string) => { this.className = this.className.split(' ').filter(x => x !== c).join(' '); },
    contains: (c: string) => this.className.split(' ').includes(c),
    toggle: (c: string, force?: boolean) => { const on = force === undefined ? !this.classList.contains(c) : force; if (on) this.classList.add(c); else this.classList.remove(c); return on; },
  };
  appendChild(c: FakeElement) { this.children.push(c); c.parent = this; return c; }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter(x => x !== this); }
  addEventListener() { /* not needed by keyboard tests */ }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  querySelector(sel: string): FakeElement | null { return this.find(x => sel[0] === '.' && x.classList.contains(sel.slice(1))); }
  find(f: (x: FakeElement) => boolean): FakeElement | null { for (const x of this.children) { if (f(x)) return x; const c = x.find(f); if (c) return c; } return null; }
  get offsetTop() { return 0; }
  scrollTop = 0;
}
const fakeDocument = { createElement: () => new FakeElement(), createTextNode: (s: string) => { const n = new FakeElement(); n.textContent = s; return n; } };
function setup() {
  const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
  const seekEngine = new Engine();
  const root = new FakeElement();
  const modal = new ModalHost(root as unknown as HTMLElement);
  const tracks: TrackInfo[] = [
    { index: 0, kind: 'audio', lang: 'pt', label: 'Português', selected: true },
    { index: 1, kind: 'audio', lang: 'en', label: 'English' },
    { index: 2, kind: 'subtitle', lang: 'pt', label: 'Português', selected: true },
  ];
  const seekTo = vi.fn(); const seekBy = vi.fn(); const selectTrack = vi.fn(); const dispatch = vi.fn();
  const prefs = {} as import('../src/core/storage').Prefs; const savePrefs = vi.fn((p: typeof prefs) => Object.assign(prefs, p));
  const adapter = { position: () => 100000, duration: () => 1000000, seekTo, selectTrack };
  let hasNext = false;
  const nextEpisodeOf = vi.fn(async () => hasNext ? { id: 'next' } : null);
  const playback = { live: false, state: 'playing', reconnecting: 0, currentId: 'id', adapter, tracks: () => tracks, stepEpisodeCached: (id: string, dir: 1 | -1) => { const ids = ['ep:series:1', 'ep:series:2', 'ep:series:3']; const j = ids.indexOf(id) + dir; return j < 0 ? { item: null, edge: 'first' } : j >= ids.length ? { item: null, edge: 'last' } : { item: { id: ids[j] }, edge: null }; }, nextEpisodeCached: () => hasNext ? { id: 'next' } : null, providerBusy: () => ['playing', 'paused', 'buffering', 'loading'].includes(playback.state), nextEpisodeOf: nextEpisodeOf, onChange: () => () => {}, onFinished: () => () => {}, videoFilters: () => ['normal'], videoFilter: 'normal', togglePause: vi.fn(), seekBy, saveProgress: vi.fn(), stopAll: vi.fn() };
  const ctx = { playback, modal, dispatch, core: { raw: seekEngine, item: (id: string) => id === 'series' ? {} : null }, playItem: vi.fn(), prefs: () => prefs, savePrefs, snap: () => ({ session: { channel: { id: 'id', name: 'Filme', live: false, catchup_days: 0 } } }), nowSec: () => 0, resume: { get: () => undefined }, toast: vi.fn() } as unknown as Ctx;
  const screen = new PlayerScreen(ctx); screen.onShow();
  const key = (k: Parameters<PlayerScreen['onKey']>[0]) => { if (modal.open) { screen.modalKey(); modal.onKey(k); } else screen.onKey(k); };
  return { screen, root, modal, key, seekTo, seekBy, prefs, savePrefs, ctx, selectTrack, dispatch, playback, setNext: (v: boolean) => { hasNext = v; } };
}
beforeEach(() => { vi.useFakeTimers(); vi.stubGlobal('document', fakeDocument); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });
describe('próximo episódio durante a reprodução', () => {
  it('com algo tocando e a lista ausente, o botão e o cartão não buscam no provedor; parado, busca', () => {
    const t = setup(); t.playback.currentId = 'ep:series:1'; t.setNext(false);
    t.screen.refresh(); t.screen.refresh();
    expect(t.playback.nextEpisodeOf).not.toHaveBeenCalled();
    t.playback.state = 'ended'; t.screen.refresh();
    expect(t.playback.nextEpisodeOf).toHaveBeenCalled();
  });
});
describe('CH+/CH− em série', () => {
  it('junta toques rápidos num só episódio, respeita inverter teclas e avisa na borda', () => {
    const t = setup(); t.playback.currentId = 'ep:series:1';
    t.key('ch_up'); t.key('ch_up');
    expect(t.ctx.playItem).not.toHaveBeenCalled();
    vi.advanceTimersByTime(600);
    expect(t.ctx.playItem).toHaveBeenCalledTimes(1);
    expect(t.ctx.playItem).toHaveBeenCalledWith('ep:series:3');
    t.playback.currentId = 'ep:series:3'; t.key('ch_up');
    expect(t.ctx.playItem).toHaveBeenCalledTimes(1);
    expect((t.screen.el as unknown as FakeElement).querySelector('.player-corner-note')?.textContent).toBe('Último episódio');
    t.prefs.invertChannelKeys = true; t.key('ch_up'); vi.advanceTimersByTime(600);
    expect(t.ctx.playItem).toHaveBeenLastCalledWith('ep:series:2');
  });
});
describe('OSD com player falso', () => {
  it('reutiliza o indicador ao mudar o percentual de buffer', () => {
    vi.stubGlobal('requestAnimationFrame', () => 0);
    const t = setup(); let percent = 10;
    Object.assign(t.playback.adapter, { bufferPercent: () => percent });
    t.playback.state = 'buffering'; t.screen.refresh();
    const status = (t.screen.el as unknown as FakeElement).querySelector('.player-status')!;
    const indicator = status.querySelector('.loading-indicator');
    expect(indicator).not.toBeNull();
    percent = 35; vi.setSystemTime(Date.now() + 600); t.screen.refresh();
    expect(status.querySelector('.loading-indicator')).toBe(indicator);
    expect(indicator?.querySelector('.loading-label')?.textContent).toContain('35%');
    t.screen.onHide();
  });
  it('navega, marca faixa selecionada, escolhe e fecha com Voltar', () => {
    const t = setup();
    t.key('right'); t.key('right'); t.key('ok');
    expect(t.modal.open).toBe(true);
    expect(t.root.find(x => x.textContent === '● Português')).not.toBeNull();
    t.key('down'); t.key('ok'); expect(t.selectTrack).toHaveBeenCalledWith(expect.objectContaining({ index: 1, kind: 'audio' }));
    t.key('right'); t.key('ok'); expect(t.modal.open).toBe(true);
    t.key('up'); t.key('ok'); expect(t.selectTrack).toHaveBeenCalledWith(expect.objectContaining({ index: -1, kind: 'subtitle' }));
    t.key('ok'); t.key('back'); expect(t.modal.open).toBe(false); expect(t.dispatch).not.toHaveBeenCalled();
    t.screen.onHide();
  });
  it('mantém menu aberto e reinicia o temporizador nas teclas', () => {
    const t = setup(); const osd = (t.screen.el as unknown as FakeElement).querySelector('.osd')!;
    vi.advanceTimersByTime(4000); t.key('right'); vi.advanceTimersByTime(4000); expect(osd.classList.contains('hidden')).toBe(false);
    t.key('right'); t.key('ok'); vi.advanceTimersByTime(11000); expect(osd.classList.contains('hidden')).toBe(false);
    t.key('back'); vi.advanceTimersByTime(4999); expect(osd.classList.contains('hidden')).toBe(false);
    vi.advanceTimersByTime(1); expect(osd.classList.contains('hidden')).toBe(true); t.screen.onHide();
  });
  it('preserva a ação focada quando próximo episódio aparece e desaparece', () => {
    const t = setup(); for (let i = 0; i < 12; i++) t.key('right');
    const focused = (t.screen.el as unknown as FakeElement).find(x => x.classList.contains('pbtn') && x.classList.contains('focus'));
    expect(focused?.attributes['aria-label']).toContain('Voltar');
    t.setNext(true); t.screen.refresh(); expect(focused?.classList.contains('focus')).toBe(true);
    t.setNext(false); t.screen.refresh(); expect(focused?.classList.contains('focus')).toBe(true); t.screen.onHide();
  });
  it('OK na linha do tempo sem busca pendente pausa ou retoma', () => {
    const t = setup(); t.key('up'); t.key('ok'); expect(t.playback.togglePause).toHaveBeenCalledTimes(1); t.screen.onHide();
  });
  it('configura salto comum e persiste, e Voltar cancela', () => {
    const t = setup(); t.key('left'); t.key('down'); t.key('down'); t.key('down'); t.key('ok');
    expect(t.prefs.seekStepSeconds).toBe(60); t.key('ok'); expect(t.seekBy).toHaveBeenLastCalledWith(-60000);
    t.key('right'); t.key('right'); t.key('ok'); expect(t.seekBy).toHaveBeenLastCalledWith(60000);
    t.key('down'); t.key('down'); t.key('back'); expect(t.prefs.seekStepSeconds).toBe(60);
    t.screen.onHide(); const another = new PlayerScreen(t.ctx); another.onShow();
    another.onKey('left'); another.onKey('ok'); expect(t.seekBy).toHaveBeenLastCalledWith(-60000); another.onHide();
  });
  it('abre os passos mesmo quando outro botão está na linha abaixo', () => {
    const t = setup();
    const screen = t.screen as unknown as { buttons: { el: FakeElement }[] };
    screen.buttons.forEach((button, i) => Object.assign(button.el, { getBoundingClientRect: () => ({ left: i * 50, right: i * 50 + 40, top: i > 2 ? 50 : 0 }) }));
    t.key('left');
    t.key('down');
    expect((t.screen.el as unknown as FakeElement).querySelector('.seek-options')).not.toBeNull();
    t.screen.onHide();
  });
  const openMore = (t: ReturnType<typeof setup>) => {
    const screen = t.screen as unknown as { buttons: { el: FakeElement }[]; focusedButton: FakeElement };
    screen.focusedButton = screen.buttons.find(b => b.el.dataset.more === '1')!.el;
    t.key('ok');
  };
  const labels = (t: ReturnType<typeof setup>) => {
    const list = t.root.find(x => x.className.includes('choose-list'))!;
    return list.children.map(row => row.textContent);
  };
  it('omite Zoom no AVPlay, pelo painel Mais', () => {
    const t = setup(); Object.assign(t.playback.adapter, { name: 'avplay' });
    openMore(t);
    expect(t.modal.open).toBe(true);
    expect(labels(t)[0]).toBe('Proporção');
    t.key('ok');
    expect(t.root.find(x => x.textContent === 'Zoom')).toBeNull(); t.screen.onHide();
  });
  it('o painel Mais só aparece ao clicar e fecha com Voltar sem sair do vídeo', () => {
    const t = setup();
    expect(t.modal.open).toBe(false);
    openMore(t);
    expect(labels(t).length).toBeGreaterThanOrEqual(3);
    t.key('back');
    expect(t.modal.open).toBe(false);
    expect(t.dispatch).not.toHaveBeenCalled(); t.screen.onHide();
  });
  it('oferece só os filtros que o reprodutor aplica', () => {
    const t = setup();
    const set = vi.fn(() => true);
    Object.assign(t.playback, { videoFilters: () => ['normal', 'warm', 'dim'], videoFilter: 'normal', setVideoFilter: set });
    openMore(t); t.key('ok');
    expect(labels(t)).toEqual(['● Normal', 'Quente/noturno', 'Escurecer']);
    t.key('down'); t.key('ok');
    expect(set).toHaveBeenCalledWith('warm'); t.screen.onHide();
  });
  it('mostra alvo, busca uma vez e cancela com Voltar', () => {
    const t = setup(); t.key('up'); for (let i=0;i<4;i++) t.key('right');
    expect(t.seekTo).not.toHaveBeenCalled(); vi.advanceTimersByTime(700); expect(t.seekTo).toHaveBeenCalledTimes(1); expect(t.seekTo).toHaveBeenCalledWith(160000);
    t.key('left'); t.key('back'); vi.advanceTimersByTime(700); expect(t.seekTo).toHaveBeenCalledTimes(1); expect(t.dispatch).not.toHaveBeenCalled(); t.screen.onHide();
  });
  it('limpa a fila de legendas ao confirmar um salto', () => {
    const t = setup();
    const queue = (t.screen as unknown as { subtitleQueue: import('../src/core/subtitles').SubtitleQueue }).subtitleQueue;
    t.key('up'); t.key('right');
    queue.add({ text: 'antiga', startMs: 100000, endMs: 101000 });
    expect(queue.textAt(100500, 0)).toBe('antiga');
    vi.advanceTimersByTime(700);
    expect(queue.textAt(100500, 0)).toBe('');
    t.screen.onHide();
  });
});
describe('retângulos dos adaptadores', () => {
  it('não inicia AVPlay quando a confirmação atrasada é recusada', async () => {
    let prepared = () => {};
    const play = vi.fn();
    const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play, setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), prepareAsync: (ok: () => void) => { prepared = ok; } } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore);
    let allowed = true;
    const opening = adapter.open('video.mp4', { live: false, bufferMs: 1000, canStart: () => allowed });
    allowed = false;
    prepared();
    await opening;
    expect(play).not.toHaveBeenCalled();
  });
  it('usa coordenadas de tela no AVPlay', async () => {
    const setDisplayRect = vi.fn(); const setDisplayMethod = vi.fn();
    const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect, setDisplayMethod, prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
    const a = new AvPlayAdapter(api, videoCore); a.setRect({ x: 100, y: 50, w: 1280, h: 720 }); await a.open('video.mp4', { live: false, bufferMs: 1000 }); a.setAspect('4:3');
    expect(setDisplayRect).toHaveBeenLastCalledWith(260, 50, 960, 720); expect(setDisplayMethod).toHaveBeenLastCalledWith('PLAYER_DISPLAY_MODE_FULL_SCREEN');
  });
  it('reaplica letterbox depois de preparar e após troca de resolução', async () => {
    const setDisplayRect = vi.fn(); const setDisplayMethod = vi.fn();
    let width = 1920; let height = 800; let hdr = 'HDR10'; let onTime = (_n: number) => {};
    const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: (l: {oncurrentplaytime: (ms: number) => void}) => { onTime = l.oncurrentplaytime; }, setDisplayRect, setDisplayMethod, prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [], getCurrentStreamInfo: () => [{index:0,type:'VIDEO',extra_info: JSON.stringify({Width:width,Height:height,fourCC:'hvc1',HDR:hdr,Bitrate:4500000})}] } as unknown as AvPlayApi;
    const a = new AvPlayAdapter(api, videoCore); a.setRect({x:0,y:0,w:1920,h:1080}); await a.open('video.mp4', {live:false,bufferMs:1000});
    expect(setDisplayRect).toHaveBeenLastCalledWith(0,140,1920,800); expect(setDisplayMethod).toHaveBeenLastCalledWith('PLAYER_DISPLAY_MODE_FULL_SCREEN');
    expect(a.videoQuality()).toMatchObject({width:1920,height:800,codec:'HEVC',hdr:true,bitrate:4500000});
    width=1440; height=1080; hdr='SDR'; vi.advanceTimersByTime(5000); onTime(1000); expect(a.videoQuality()?.hdr).toBe(false); expect(setDisplayRect).toHaveBeenLastCalledWith(0,0,1920,1080);
  });
  it('usa coordenadas do palco no HTML5', () => {
    const host = new FakeElement(); const a = new Html5Adapter(videoCore); a.init(host as unknown as HTMLElement); a.setRect({ x: 0, y: 0, w: 1920, h: 1080 }); a.setAspect('21:9');
    const video = host.children[0]; expect(video.style.left).toBe('0px'); expect(video.style.top).toBe('139px'); expect(video.style.width).toBe('1920px'); expect(video.style.height).toBe('803px'); expect(video.style.objectFit).toBe('contain');
  });
});
describe('remapeamento', () => {
  it('recusa conflito e mantém as funções essenciais', () => {
    const map = remapKey(videoCore, 65, 'play_pause', {}, 'pc')!; expect(mapKey(videoCore, { keyCode: 65 }, map, 'pc')).toBe('play_pause');
    expect(remapKey(videoCore, 37, 'play_pause', map, 'pc')).toBeNull();
    for (const c of [37, 38, 39, 40, 13, 27]) expect(mapKey(videoCore, { keyCode: c }, map, 'pc')).toBe(defaultBindings('pc')[c]);
    expect(mapKey(videoCore, { keyCode: 461 }, {}, 'webos')).toBe('back'); expect(mapKey(videoCore, { keyCode: 85 }, {}, 'android')).toBe('play_pause');
  });
});

it('aplica aspecto persistido antes de abrir e salva alterações via dependência', () => {
  const order: string[] = [];
  const adapter = { name:'html5', on:vi.fn(), setAspect:(m:string)=>order.push('aspect:' + m), setRect:vi.fn(), open:()=>{order.push('open'); return Promise.resolve();} };
  const save = vi.fn();
  const deps = { adapter, initialAspect:'4:3', onAspectChanged:save, core:{snapshot:()=>({session:{channel:{id:'a',name:'A',live:true}},settings:{buffer_ms:1000,audio_passthrough:false}})}, net:{playbackUrl:(u:string)=>u}, toScreen:(r:unknown)=>r, nowSec:()=>0, resume:{setLastLive:vi.fn()}, altServers:()=>({servers:{},hosts:{}}) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps); p.play(1,'https://example.invalid/video',{});
  expect(order).toEqual(['aspect:4:3','aspect:4:3','open']); p.setAspect('16:9'); expect(save).toHaveBeenCalledWith('16:9');
});

it('reposiciona o vídeo nativo quando a escala do palco muda', () => {
  let scale = 1;
  const setRect = vi.fn();
  const adapter = { name:'android', on:vi.fn(), setAspect:vi.fn(), setRect, stop:vi.fn(), open:vi.fn(async () => {}) };
  const core = { raw: {}, playbackRequest: () => ({url:'http://example.invalid/canal', headers:{}}), snapshot: () => ({session:{channel:{id:'a',name:'A',live:true}},settings:{buffer_ms:1000,audio_passthrough:false}}) };
  const deps = { adapter, core, onVideoVisibilityChanged:vi.fn(), net:{playbackUrl:(u:string)=>u}, toScreen:(r:{x:number;y:number;w:number;h:number})=>({x:r.x*scale,y:r.y*scale,w:r.w*scale,h:r.h*scale}), nowSec:()=>0, resume:{setLastLive:vi.fn()}, altServers:()=>({servers:{},hosts:{}}) } as unknown as PlaybackDeps;
  const player = new PlaybackController(deps);
  player.refitRect();
  expect(setRect).not.toHaveBeenCalled();
  player.preview('a', {x:100,y:100,w:400,h:300});
  scale = 0.5;
  player.refitRect();
  expect(setRect).toHaveBeenLastCalledWith({x:50,y:50,w:200,h:150});
});

it('sinaliza vídeo durante prévia, mini player e tela cheia até parar', () => {
  const visible = vi.fn();
  const adapter = { name:'avplay', on:vi.fn(), setAspect:vi.fn(), setRect:vi.fn(), stop:vi.fn(), open:vi.fn(async () => {}) };
  const core = { raw: {}, playbackRequest: () => ({url:'http://example.invalid/canal', headers:{}}), snapshot: () => ({session:{channel:{id:'a',name:'A',live:true}},settings:{buffer_ms:1000,audio_passthrough:false}}) };
  const deps = { adapter, core, onVideoVisibilityChanged:visible, net:{playbackUrl:(u:string)=>u}, toScreen:(r:unknown)=>r, nowSec:()=>0, resume:{setLastLive:vi.fn()}, altServers:()=>({servers:{},hosts:{}}) } as unknown as PlaybackDeps;
  const player = new PlaybackController(deps);
  player.preview('a', {x:100,y:100,w:400,h:300});
  expect(visible).toHaveBeenLastCalledWith(true);
  player.setRect({x:0,y:0,w:200,h:150});
  expect(visible).toHaveBeenLastCalledWith(true);
  player.stopPreview();
  expect(visible).toHaveBeenLastCalledWith(false);
  player.play(1,'http://example.invalid/canal',{},'a');
  expect(visible).toHaveBeenLastCalledWith(true);
  player.stopAll();
  expect(visible).toHaveBeenLastCalledWith(false);
});

it('interrompe reprodução quando uma revisão torna o item inacessível', () => {
  let revision = 1;
  let allowed = true;
  const stop = vi.fn();
  const adapter = { on: vi.fn(), setAspect: vi.fn(), setRect: vi.fn(), stop, open: vi.fn(async () => {}) };
  const core = { raw: { access_revision: () => revision, confirm_playback: () => allowed }, playbackRequest: () => { if (!allowed) throw Error('bloqueado'); return { url: 'x', headers: {}, access_ticket: revision }; }, snapshot: () => ({ session: { channel: { id: 'a', name: 'A', live: true } }, settings: { buffer_ms: 1000, audio_passthrough: false } }) };
  const deps = { adapter, core, net: { playbackUrl: (u: string) => u }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const player = new PlaybackController(deps);
  player.checkAccess();
  player.play(1, 'http://example.invalid/a', {}, 'a', 1);
  allowed = false;
  revision++;
  player.checkAccess();
  expect(stop).toHaveBeenCalled();
  expect(player.currentId).toBeNull();
});


describe('AVPlay aspecto automático e consultas nativas', () => {
  it.each([
    [1920, 800, 1920, 1080, 0, 140, 1920, 800, 'PLAYER_DISPLAY_MODE_FULL_SCREEN'],
    [3840, 1600, 1920, 1080, 0, 140, 1920, 800, 'PLAYER_DISPLAY_MODE_FULL_SCREEN'],
    [1440, 1080, 1920, 1080, 0, 0, 1920, 1080, 'PLAYER_DISPLAY_MODE_LETTER_BOX'],
    [1920, 1080, 1920, 1080, 0, 0, 1920, 1080, 'PLAYER_DISPLAY_MODE_LETTER_BOX'],
    [1920, 800, 1280, 720, 0, 94, 1280, 533, 'PLAYER_DISPLAY_MODE_FULL_SCREEN'],
  ])('centraliza %ix%i no palco %ix%i', async (width, height, w, h, x, y, rw, rh, method) => {
    let listener: { oncurrentplaytime?: (ms: number) => void } = {};
    const getCurrentStreamInfo = vi.fn(() => [{ index: 0, type: 'VIDEO', extra_info: JSON.stringify({ Width: width, Height: height }) }]);
    const setDisplayRect = vi.fn(); const setDisplayMethod = vi.fn();
    const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: (l: typeof listener) => { listener = l; }, setDisplayRect, setDisplayMethod, prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [], getCurrentStreamInfo, getDuration: () => 0 } as unknown as AvPlayApi;
    const a = new AvPlayAdapter(api, videoCore); a.setRect({ x: 0, y: 0, w, h });
    await a.open('video', { live: false, bufferMs: 1000 });
    expect(setDisplayRect).toHaveBeenLastCalledWith(x, y, rw, rh);
    expect(setDisplayMethod).toHaveBeenLastCalledWith(method);
    for (let i = 0; i < 600; i++) { listener.oncurrentplaytime?.(i * 100); a.videoQuality(); vi.advanceTimersByTime(100); }
    expect(getCurrentStreamInfo.mock.calls.length).toBeLessThanOrEqual(14);
    a.stop(); const count = getCurrentStreamInfo.mock.calls.length; listener.oncurrentplaytime?.(0); a.videoQuality(); expect(getCurrentStreamInfo).toHaveBeenCalledTimes(count);
  });
});


it('em TV Tizen 5.x deixa o LETTER_BOX centralizar ultrawide em tela cheia sem mexer na prévia', async () => {
  const getCurrentStreamInfo = vi.fn(() => [{ index: 0, type: 'VIDEO', extra_info: JSON.stringify({ Width: 1920, Height: 800 }) }]);
  const setDisplayRect = vi.fn(); const setDisplayMethod = vi.fn();
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect, setDisplayMethod, prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [], getCurrentStreamInfo, getDuration: () => 0 } as unknown as AvPlayApi;
  const a = new AvPlayAdapter(api, videoCore); a.setVideoPosition('compat'); a.setRect({ x: 0, y: 0, w: 1920, h: 1080 });
  await a.open('video', { live: false, bufferMs: 1000 });
  expect(setDisplayRect).toHaveBeenLastCalledWith(0, 0, 1920, 1080);
  expect(setDisplayMethod).toHaveBeenLastCalledWith('PLAYER_DISPLAY_MODE_LETTER_BOX');
  a.setRect({ x: 1313, y: 53, w: 546, h: 307 });
  const last = setDisplayRect.mock.calls[setDisplayRect.mock.calls.length - 1];
  expect(last[0]).toBe(657); expect(last[2]).toBe(546);
  a.stop();
});

it('localiza códigos de idiomas das faixas', async () => { const { trackLanguage, setLang } = await import('../src/ui/strings'); setLang('pt-BR'); expect(trackLanguage('por')).toBe('Português'); expect(trackLanguage('eng')).toBe('Inglês'); setLang('en'); expect(trackLanguage('eng')).toBe('English'); expect(trackLanguage('xyz')).toBe('XYZ'); setLang('pt-BR'); });


describe('reconexão com adaptador falso', () => {
  function player(fails: number, xtream = false) {
    const events: Record<string, (...args: any[]) => void> = {};
    let calls = 0; const saved = vi.fn();
    const adapter = { name: 'fake', on: (key: string, cb: (...args: any[]) => void) => { events[key] = cb; }, setAspect: vi.fn(), setRect: vi.fn(), position: () => 0, duration: () => 0, stop: vi.fn(),
      open: vi.fn(async () => { calls++; if (calls > 1 && calls <= fails + 1) { events.error('network'); throw new Error('network'); } events.state('playing'); }) };
    const core = { raw: { playback_retry_delay: videoCore.playback_retry_delay.bind(videoCore), playback_retry_count: videoCore.playback_retry_count.bind(videoCore), can_reconnect: videoCore.can_reconnect.bind(videoCore), player_error_kind: videoCore.player_error_kind.bind(videoCore), retryable_player_error: videoCore.retryable_player_error.bind(videoCore), alternate_live_format: videoCore.alternate_live_format.bind(videoCore), xtream_live_format: (url: string, format: string) => xtream ? url.replace(/\.(ts|m3u8)$/, format === 'hls' ? '.m3u8' : '.ts') : undefined }, snapshot: () => ({ session: { channel: { id: 's:1', name: 'Canal', live: true } }, settings: { buffer_ms: 2500, audio_passthrough: false } }) };
    const deps = { adapter, core, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }), formatFor: () => xtream ? 'ts' : null, onFormatWorking: saved } as unknown as PlaybackDeps;
    const p = new PlaybackController(deps); p.play(1, 'http://example.invalid/live/u/p/1.ts', {});
    return { p, adapter, events, saved };
  }
  it('faz três tentativas em 1, 3 e 6 segundos e apresenta erro após esgotar', async () => {
    const t = player(3); t.events.error('network');
    await vi.advanceTimersByTimeAsync(999); expect(t.adapter.open).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1); expect(t.adapter.open).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(3000); expect(t.adapter.open).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(6000); expect(t.adapter.open).toHaveBeenCalledTimes(4);
    expect(t.p.state).toBe('error'); expect(t.p.reconnecting).toBe(0); t.p.stopAll();
  });
  it('encerra após sucesso na segunda tentativa', async () => {
    const t = player(1); t.events.error('network');
    await vi.advanceTimersByTimeAsync(1000); expect(t.p.reconnecting).toBe(2);
    await vi.advanceTimersByTimeAsync(3000); expect(t.p.state).toBe('playing'); expect(t.p.reconnecting).toBe(0); t.p.stopAll();
  });
  it.each(['HTTP 401', 'HTTP 403', 'HTTP 404'])('não repete erro permanente %s após reprodução', async message => {
    const t = player(0); t.events.error(message);
    await vi.advanceTimersByTimeAsync(20000);
    expect(t.adapter.open).toHaveBeenCalledTimes(1);
    expect(t.p.reconnectTotal).toBe(0);
    expect(t.p.state).toBe('error'); t.p.stopAll();
  });
  it('parada durante a espera cancela todas as tentativas', async () => {
    const t = player(3); t.events.error('network'); t.p.stopAll();
    await vi.advanceTimersByTimeAsync(20000);
    expect(t.adapter.open).toHaveBeenCalledTimes(1);
  });
  it('tempo esgotado de segmento após iniciar tenta sem trocar formato', async () => {
    const t = player(0, true); t.events.error('timeout');
    await vi.advanceTimersByTimeAsync(1000);
    expect(t.adapter.open).toHaveBeenCalledTimes(2);
    expect(t.adapter.open).toHaveBeenLastCalledWith(expect.stringMatching(/\.ts$/), expect.anything());
    t.p.stopAll();
  });
  it('queda após iniciar conserva o formato e tenta o mesmo fluxo', async () => {
    const t = player(0, true); expect(t.saved).not.toHaveBeenCalled(); t.events.error('erro de mídia 4');
    await vi.advanceTimersByTimeAsync(1000);
    expect(t.adapter.open).toHaveBeenLastCalledWith(expect.stringMatching(/\.ts$/), expect.anything());
    expect(t.saved).not.toHaveBeenCalled(); t.p.stopAll();
  });
  it('mantém o formato ativo na queda mesmo se a preferência ainda não foi persistida', async () => {
    const t = player(0, true); t.events.error('PLAYER_ERROR_NOT_SUPPORTED_FORMAT');
    await vi.advanceTimersByTimeAsync(1000); expect(t.p.currentFormat).toBe('hls');
    t.events.error('network'); await vi.advanceTimersByTimeAsync(1000);
    expect(t.adapter.open).toHaveBeenLastCalledWith(expect.stringMatching(/\.m3u8$/), expect.anything()); t.p.stopAll();
  });
  it('aguarda a rede voltar sem gastar tentativas', async () => {
    const net = { onLine: false }; const handlers: Record<string, () => void> = {};
    vi.stubGlobal('navigator', net); vi.stubGlobal('window', { addEventListener: (k: string, f: () => void) => { handlers[k] = f; }, removeEventListener: (k: string) => { delete handlers[k]; } });
    const t = player(0); t.events.error('erro de mídia 4');
    await vi.advanceTimersByTimeAsync(10000); expect(t.adapter.open).toHaveBeenCalledTimes(1); expect(t.p.reconnectTotal).toBe(0);
    net.onLine = true; handlers.online(); await vi.advanceTimersByTimeAsync(999); expect(t.adapter.open).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1); expect(t.adapter.open).toHaveBeenCalledTimes(2); expect(t.p.state).toBe('playing'); t.p.stopAll();
  });
  it('aguarda se a rede cai durante a espera sem gastar tentativa', async () => {
    const net = { onLine: true }; const handlers: Record<string, () => void> = {};
    vi.stubGlobal('navigator', net); vi.stubGlobal('window', { addEventListener: (k: string, f: () => void) => { handlers[k] = f; }, removeEventListener: (k: string) => { delete handlers[k]; } });
    const t = player(0); t.events.error('network'); net.onLine = false;
    await vi.advanceTimersByTimeAsync(1000); expect(t.adapter.open).toHaveBeenCalledTimes(1); expect(t.p.reconnectTotal).toBe(0);
    net.onLine = true; handlers.online(); await vi.advanceTimersByTimeAsync(1000); expect(t.adapter.open).toHaveBeenCalledTimes(2); t.p.stopAll();
  });
  it('troca manual cancela a tentativa agendada', async () => {
    const t = player(0, true); t.events.error('network'); t.p.reopenFormat();
    expect(t.adapter.open).toHaveBeenCalledTimes(2); await vi.advanceTimersByTimeAsync(10000); expect(t.adapter.open).toHaveBeenCalledTimes(2); t.p.stopAll();
  });
  it('guarda HLS somente depois que a troca automática reproduz', async () => {
    const t = player(0, true); t.saved.mockClear(); t.events.error('PLAYER_ERROR_NOT_SUPPORTED_FORMAT');
    expect(t.saved).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(t.adapter.open).toHaveBeenLastCalledWith(expect.stringMatching(/\.m3u8$/), expect.anything());
    expect(t.saved).toHaveBeenCalledWith('s:1', 'hls'); t.p.stopAll();
  });
});


it.each([[1000, 12], [2500, 20], [10000, 40]])('aplica buffer %i e timeout %i no AVPlay', async (bufferMs, timeout) => {
  const setBufferingParam = vi.fn(); const setTimeoutForBuffer = vi.fn();
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam, setTimeoutForBuffer, setListener: vi.fn(), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  const adapter = new AvPlayAdapter(api, videoCore); await adapter.open('video', { live: true, bufferMs, bufferTimeoutSec: timeout });
  expect(setBufferingParam).toHaveBeenCalledWith('PLAYER_BUFFER_FOR_PLAY', 'PLAYER_BUFFER_SIZE_IN_SECOND', Math.max(1, Math.round(bufferMs / 1000)));
  expect(setTimeoutForBuffer).toHaveBeenCalledWith(timeout); adapter.stop();
});

it('expõe o percentual de buffer atual e o limpa ao terminar', async () => {
  let listener!: { onbufferingstart(): void; onbufferingprogress(n: number): void; onbufferingcomplete(): void };
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setBufferingParam: vi.fn(), setListener: (l: typeof listener) => { listener = l; }, setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  const adapter = new AvPlayAdapter(api, videoCore);
  await adapter.open('video', { live: true, bufferMs: 1000 });
  listener.onbufferingstart(); listener.onbufferingprogress(35);
  expect(adapter.bufferPercent()).toBe(35);
  listener.onbufferingcomplete(); expect(adapter.bufferPercent()).toBeNull();
  adapter.stop();
});


it('ignora rejeição tardia de uma abertura substituída', async () => {
  let rejectOld!: (error: Error) => void; const old = new Promise<void>((_, reject) => { rejectOld = reject; });
  const adapter = { name: 'fake', on: vi.fn(), setAspect: vi.fn(), setRect: vi.fn(), stop: vi.fn(), open: vi.fn().mockImplementationOnce(() => old).mockResolvedValue(undefined) };
  const deps = { adapter, core: { raw: {}, snapshot: () => ({ session: { channel: { id: 's:1', name: 'A', live: true } }, settings: { buffer_ms: 2500, audio_passthrough: false } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps); p.play(1, 'http://example.invalid/a', {}); p.play(1, 'http://example.invalid/b', {});
  rejectOld(new Error('network')); await Promise.resolve(); await Promise.resolve();
  expect(p.currentUrl).toBe('http://example.invalid/b'); expect(p.state).not.toBe('error'); expect(p.reconnecting).toBe(0); p.stopAll();
});

it('AVPlay ignora callbacks de uma abertura anterior', async () => {
  const listeners: { onerror?: (message: string) => void }[] = [];
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: (l: { onerror?: (message: string) => void }) => listeners.push(l), setDisplayRect: vi.fn(), setDisplayMethod: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  const a = new AvPlayAdapter(api, videoCore); const error = vi.fn(); a.on('error', error);
  await a.open('one', { live: true, bufferMs: 1000 }); await a.open('two', { live: true, bufferMs: 1000 });
  listeners[0].onerror?.('old'); expect(error).not.toHaveBeenCalled(); listeners[1].onerror?.('new'); expect(error).toHaveBeenCalledWith('new'); a.stop();
});
it('não avisa conexões em prévia e avisa ao promovê-la a tela cheia', () => {
  const openLive = vi.fn(); const adapter = { name: 'fake', on: vi.fn(), setAspect: vi.fn(), setRect: vi.fn(), stop: vi.fn(), open: vi.fn().mockResolvedValue(undefined) };
  const req = { url: 'http://example.invalid/live/u/p/1.ts', headers: {} };
  const deps = { adapter, onOpenLive: openLive, core: { raw: {}, playbackRequest: () => req, snapshot: () => ({ session: { channel: { id: 's:1', name: 'A', live: true } }, settings: { buffer_ms: 2500, audio_passthrough: false } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 0, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps); p.preview('s:1', { x: 0, y: 0, w: 100, h: 100 }); expect(openLive).not.toHaveBeenCalled();
  Object.assign(p, { state: 'playing' }); p.play(1, req.url, {}); expect(openLive).toHaveBeenCalledTimes(1); p.stopAll();
});

it('registra uso apenas ao reproduzir, sem contar prévia ou retomada', () => {
  const events: Record<string, (...args: any[]) => void> = {};
  const record = vi.fn(() => true); const save = vi.fn();
  const adapter = { name: 'fake', on: (key: string, cb: (...args: any[]) => void) => { events[key] = cb; }, setAspect: vi.fn(), setRect: vi.fn(), stop: vi.fn(), open: vi.fn().mockResolvedValue(undefined) };
  const req = { url: 'http://example.invalid/live/u/p/1.ts', headers: {} };
  const deps = { adapter, onProgressSaved: save, core: { raw: { cache_record_use: record }, playbackRequest: () => req, snapshot: () => ({ session: { channel: { id: 's:1', name: 'A', live: true } }, settings: { buffer_ms: 2500, audio_passthrough: false } }) }, net: { playbackUrl: (url: string) => url }, toScreen: (r: unknown) => r, nowSec: () => 123, resume: { setLastLive: vi.fn() }, altServers: () => ({ servers: {}, hosts: {} }) } as unknown as PlaybackDeps;
  const p = new PlaybackController(deps); p.preview('s:1', { x: 0, y: 0, w: 100, h: 100 });
  events.state('playing'); expect(record).not.toHaveBeenCalled();
  p.play(1, req.url, {}); expect(record).toHaveBeenCalledOnce(); expect(record).toHaveBeenCalledWith('s:1', 123); expect(save).toHaveBeenCalledOnce();
  events.state('buffering'); events.state('playing'); expect(record).toHaveBeenCalledOnce(); p.stopAll();
});

describe('conveniências com relógio e player falsos', () => {
  it('mostra contagem e abre o próximo episódio após dez segundos; cancelar impede abertura', () => {
    const t = setup(); t.playback.currentId = 'ep:series:1'; t.setNext(true);
    t.playback.adapter.position = () => 985000; t.screen.refresh();
    expect((t.screen.el as unknown as FakeElement).find(x => x.textContent === 'Próximo episódio em 10 s')).not.toBeNull();
    vi.advanceTimersByTime(10000); expect(t.ctx.playItem).toHaveBeenCalledWith('next', 'start');
    t.screen.onHide();
    const u = setup(); u.playback.currentId = 'ep:series:1'; u.setNext(true); u.playback.adapter.position = () => 985000; u.screen.refresh();
    u.key('back'); vi.advanceTimersByTime(11000); expect(u.ctx.playItem).not.toHaveBeenCalled(); u.screen.onHide();
  });
  it('salta abertura apenas dentro da marcação da série', () => {
    const t = setup(); t.playback.currentId = 'ep:series:2'; t.prefs.introBySeries = { series: { startMs: 0, endMs: 120000 } };
    const screen = t.screen as unknown as { skipIntro(): void };
    screen.skipIntro(); expect(t.seekTo).toHaveBeenCalledWith(120000);
    t.playback.adapter.position = () => 130000; screen.skipIntro(); expect(t.seekTo).toHaveBeenCalledTimes(1); t.screen.onHide();
  });
  it('avisa um minuto antes, permite estender e retorna ao menu no fim', () => {
    const t = setup(); const screen = t.screen as unknown as { sleepMenu(): void };
    screen.sleepMenu(); t.key('ok');
    vi.setSystemTime(Date.now() + 14 * 60000); t.screen.refresh(); expect(t.modal.open).toBe(true);
    t.key('ok'); vi.setSystemTime(Date.now() + 60000); t.screen.refresh(); expect(t.dispatch).not.toHaveBeenCalled();
    vi.setSystemTime(Date.now() + 15 * 60000); t.screen.refresh(); expect(t.dispatch).toHaveBeenCalledWith({ type: 'key', key: 'back' }); t.screen.onHide();
  });
});


describe('revisão das conveniências', () => {
  it('mantém oferta manual ao acabar com reprodução automática desligada', () => {
    const t = setup(); t.prefs.autoNextEpisode = false; t.playback.currentId = 'ep:series:1'; t.setNext(true);
    t.playback.state = 'ended'; t.screen.refresh(); vi.advanceTimersByTime(11000);
    expect(t.ctx.playItem).not.toHaveBeenCalled();
    expect((t.screen.el as unknown as FakeElement).find(x => x.textContent === 'Próximo episódio')).not.toBeNull();
    t.key('ok'); expect(t.ctx.playItem).toHaveBeenCalledWith('next', 'start'); t.screen.onHide();
  });
  it('esconde o cartão ao sair e conserva temporizador fora do player', () => {
    const t = setup(); t.playback.currentId = 'ep:series:1'; t.setNext(true); t.playback.adapter.position = () => 985000; t.screen.refresh();
    const card = (t.screen.el as unknown as FakeElement).querySelector('.next-episode-card')!;
    expect(card.style.display).toBe('block');
    (t.screen as unknown as { sleepMenu(): void }).sleepMenu(); t.key('ok'); t.screen.onHide(); expect(card.style.display).toBe('none');
    vi.setSystemTime(Date.now() + 15 * 60000); vi.advanceTimersByTime(1000);
    expect(t.playback.stopAll).toHaveBeenCalledTimes(1); expect(t.ctx.toast).toHaveBeenCalledWith('Temporizador encerrado'); expect(t.dispatch).not.toHaveBeenCalled();
  });
  it('usa créditos marcados na série em outro episódio', () => {
    const t = setup(); t.playback.currentId = 'ep:series:1'; t.playback.adapter.position = () => 300000;
    (t.screen as unknown as { markCredits(): void }).markCredits(); expect(t.prefs.creditsBySeries?.series).toBe(300000);
    t.playback.currentId = 'ep:series:2'; t.setNext(true); t.screen.refresh();
    expect((t.screen.el as unknown as FakeElement).querySelector('.next-episode-card')?.style.display).toBe('block'); t.screen.onHide();
  });
  it('liga e desliga o silêncio do AVPlay conforme a faixa selecionada', () => {
    const silent = vi.fn(); const api = { setSilentSubtitle: silent, setSelectTrack: vi.fn() } as unknown as AvPlayApi;
    const adapter = new AvPlayAdapter(api, videoCore); adapter.selectTrack({ index: 1, kind: 'subtitle', lang: 'pt', label: 'PT' });
    expect(silent).toHaveBeenLastCalledWith(false); adapter.selectTrack({ index: -1, kind: 'subtitle', lang: '', label: '' }); expect(silent).toHaveBeenLastCalledWith(true);
  });
  it('extrai cues futuras e mantém a faixa HTML em hidden', () => {
    const host = new FakeElement(); const adapter = new Html5Adapter(videoCore); adapter.init(host as unknown as HTMLElement);
    const track = { kind: 'subtitles', mode: 'showing', cues: [{ text: 'Fala', startTime: 10, endTime: 12.5 }] };
    Object.assign(host.children[0], { textTracks: [track] });
    expect(adapter.subtitleCues(7000)).toEqual([{ text: 'Fala', startMs: 10000, endMs: 12500 }]); expect(track.mode).toBe('hidden');
  });
});



it('corrige apenas a posição AVPlay nas TVs Tizen 5 e permite troca imediata', async () => {
  const { avplayFixFor, avplayRectFix } = await import('../src/player/avplay');
  const fix = avplayFixFor('auto', 'Mozilla/5.0 Tizen 5.5 Chrome/69');
  expect(fix).toEqual({ posScale: 0.5, sizeScale: 1 });
  expect(avplayRectFix({ x: 0, y: 0, w: 1920, h: 1080 }, fix)).toEqual({ x: 0, y: 0, w: 1920, h: 1080 });
  expect(avplayRectFix({ x: 1313, y: 53, w: 546, h: 307 }, fix)).toEqual({ x: 657, y: 27, w: 546, h: 307 });
  for (const ua of ['Tizen 6.5 Chrome/85', 'Tizen 4.0', '']) expect(avplayFixFor('auto', ua)).toEqual({ posScale: 1, sizeScale: 1 });
  expect(avplayFixFor('normal', 'Tizen 5.5').posScale).toBe(1);
  expect(avplayFixFor('compat', 'Tizen 6.5').posScale).toBe(0.5);
  const setDisplayRect = vi.fn();
  const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), setDisplayRect, setDisplayMethod: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
  const a = new AvPlayAdapter(api, videoCore);
  a.setRect({ x: 1313, y: 53, w: 546, h: 307 });
  await a.open('http://example.invalid/live', { bufferMs: 1000, live: true });
  a.setVideoPosition('compat');
  expect(setDisplayRect).toHaveBeenLastCalledWith(657, 27, 546, 307);
  a.setVideoPosition('normal');
  expect(setDisplayRect).toHaveBeenLastCalledWith(1313, 53, 546, 307);
});

describe('parada do AVPlay sem travar a interface', () => {
  it('fica ocioso na hora e conclui stop/close nativos depois; nova abertura conclui antes de abrir', async () => {
    vi.useFakeTimers();
    try {
      const calls: string[] = [];
      const api = { open: vi.fn(() => calls.push('open')), close: vi.fn(() => calls.push('close')), stop: vi.fn(() => calls.push('stop')), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
      const a = new AvPlayAdapter(api, videoCore);
      await a.open('a.mp4', { live: false, bufferMs: 1000 });
      a.stop();
      expect(api.stop).not.toHaveBeenCalled();
      vi.advanceTimersByTime(400);
      expect(calls).toEqual(['open', 'stop', 'close']);
      await a.open('b.mp4', { live: false, bufferMs: 1000 });
      a.stop();
      await a.open('c.mp4', { live: false, bufferMs: 1000 });
      expect(calls.slice(3)).toEqual(['open', 'stop', 'close', 'open']);
    } finally { vi.useRealTimers(); }
  });

  it('app oculto durante a janela do adiamento conclui a parada na hora', async () => {
    const listeners: (() => void)[] = [];
    const doc = { hidden: false, addEventListener: (_: string, f: () => void) => { listeners.push(f); } };
    (globalThis as unknown as { document?: unknown }).document = doc;
    try {
      const api = { open: vi.fn(), close: vi.fn(), stop: vi.fn(), play: vi.fn(), setStreamingProperty: vi.fn(), setBufferingParam: vi.fn(), setListener: vi.fn(), prepareAsync: (ok: () => void) => ok(), getTotalTrackInfo: () => [] } as unknown as AvPlayApi;
      const a = new AvPlayAdapter(api, videoCore);
      await a.open('a.mp4', { live: false, bufferMs: 1000 });
      a.stop();
      expect(api.close).not.toHaveBeenCalled();
      doc.hidden = true; listeners.forEach(f => f());
      expect(api.stop).toHaveBeenCalledTimes(1); expect(api.close).toHaveBeenCalledTimes(1);
    } finally { delete (globalThis as unknown as { document?: unknown }).document; }
  });
});
it('o botão Voltar do player tem só a seta do ícone', () => { expect(readFileSync('src/ui/screens/player.ts', 'utf8')).toContain("mk(tr('common.back'), 'back'"); });
it('dá nome à faixa sem idioma nem rótulo', async () => { const { trackName, setLang } = await import('../src/ui/strings'); setLang('pt-BR'); expect(trackName({ lang: '', label: '' }, 0, 'Áudio')).toBe('Áudio 1'); expect(trackName({ lang: '', label: 'Comentários' }, 1, 'Áudio')).toBe('Comentários'); expect(trackName({ lang: 'por', label: 'x' }, 0, 'Áudio')).toBe('Português'); });
