/** Aplicação: inicialização, roteamento de telas, teclas, avisos e ciclo de atualização. */

import { Core } from '../core/engine';
import { EffectExecutor } from '../core/effects';
import { Net } from '../core/net';
import { isDevBrowser, isTizen } from '../core/platform';
import { SourceLoader, type StatusEvent } from '../core/sources';
import { createBlobStore, createKV, loadPrefs, Store, type Prefs } from '../core/storage';
import { isDigit, mapKey, registerTizenKeys, type LogicalKey } from '../input/keys';
import { createPlayer } from '../player';
import type { Item, Snapshot, SourceRecord } from '../types';
import type { Ctx, Route, Screen } from './ctx';
import { clear, h, LOGO_SVG } from './dom';
import { applyStage, toScreenRect } from './layout';
import { ModalHost } from './modal';
import { PlaybackController } from './playback';
import { CatalogScreen } from './screens/catalog';
import { DetailScreen } from './screens/detail';
import { FavoritesScreen } from './screens/favorites';
import { GuideScreen } from './screens/guide';
import { HomeScreen } from './screens/home';
import { LiveScreen } from './screens/live';
import { OnboardingScreen } from './screens/onboarding';
import { PlayerScreen } from './screens/player';
import { SearchScreen } from './screens/search';
import { SettingsScreen } from './screens/settings';
import { setLang, tr, type Lang } from './strings';

const RUST_SCREEN: Record<Route, string> = {
  home: 'home',
  live: 'live',
  movies: 'movies',
  series: 'series',
  guide: 'guide',
  favorites: 'home',
  search: 'search',
  settings: 'settings',
};

export class App implements Ctx {
  readonly store = new Store(createKV());
  readonly blobs = createBlobStore();
  net!: Net;
  loader!: SourceLoader;
  playback!: PlaybackController;
  modal!: ModalHost;
  core!: Core;
  private exec!: EffectExecutor;
  private stage = document.getElementById('stage') as HTMLElement;
  private ui = document.getElementById('ui') as HTMLElement;
  private screen: Screen | null = null;
  private screenKey = '';
  private overlay: Screen | null = null;
  private override: Route | null = null;
  private lastRust = '';
  private lastNotice = '';
  private toastEl: HTMLElement | null = null;
  private statusEl: HTMLElement;
  private t0 = Date.now();

  constructor() {
    this.statusEl = h('div', { class: 'status-bar' });
  }

  // ---------------------------------------------------------------- inicialização

  async start(core: Core): Promise<void> {
    this.core = core;
    clear(this.ui);
    const dev = isDevBrowser();
    this.net = new Net({ dev });
    this.modal = new ModalHost(this.stage);
    this.loader = new SourceLoader({
      core,
      net: this.net,
      blobs: this.blobs,
      store: this.store,
      nowSec: () => this.nowSec(),
      onStatus: (e) => this.onStatus(e),
    });
    const adapter = createPlayer();
    const host = document.getElementById('video-host') as HTMLElement;
    adapter.init(host);
    document.body.classList.toggle('native-video', adapter.name === 'avplay');
    this.playback = new PlaybackController({
      core,
      net: this.net,
      adapter,
      // AVPlay desenha em coordenadas reais da tela; o <video> do HTML5 já fica no palco escalado por CSS
      toScreen: adapter.name === 'avplay' ? toScreenRect : (r) => r,
      nowSec: () => this.nowSec(),
      onProgressSaved: () => this.persistUser(),
    });
    this.exec = new EffectExecutor({
      core,
      store: this.store,
      loader: this.loader,
      player: this.playback,
      onChange: () => this.refresh(),
      toast: (t) => this.toast(t === '!secret' ? tr('toast.secret') : t),
      failText: (name, err) => tr('status.error', name, err),
    });

    // estado persistido -> núcleo
    const settings = this.store.load<unknown>('settings', null);
    if (settings) this.safeDispatch({ type: 'settings_loaded', settings });
    const sources = this.store.load<SourceRecord[]>('sources', []);
    this.safeDispatch({ type: 'sources_loaded', sources: sources.map(({ ...s }) => s) });
    const user = this.store.load<string>('user', '');
    if (user) {
      try {
        core.raw.load_user_json(user);
      } catch {
        /* dados do usuário corrompidos: segue com os padrões */
      }
    }
    setLang(core.snapshot().settings.language as Lang);
    document.body.classList.toggle('light', core.snapshot().settings.light_mode);

    window.addEventListener('keydown', (e) => this.onKeyDown(e));
    window.addEventListener('resize', () => this.fit());
    this.fit();
    this.stage.appendChild(this.statusEl);
    registerTizenKeys();
    this.refresh();

    // cache offline primeiro; depois atualiza o que faltar ou estiver vencido
    void this.loader.loadAllFromCache(sources).then(() => {
      this.refresh();
      this.autoRefresh(sources);
    });
    setInterval(() => this.tick(), 500);
  }

  private fit(): void {
    applyStage(this.stage, window.innerWidth, window.innerHeight);
  }

  nowSec(): number {
    return Math.floor(Date.now() / 1000);
  }

  private safeDispatch(a: Record<string, unknown>): void {
    try {
      this.exec ? this.exec.execute(this.core.dispatch(a)) : this.core.dispatch(a);
    } catch (e) {
      console.error('dispatch', e);
    }
  }

  private autoRefresh(sources: SourceRecord[]): void {
    const fetched = this.store.load<Record<string, number>>('fetched', {});
    for (const s of sources) {
      const hours = s.refresh_hours ?? 0;
      const last = fetched[s.id];
      const stale = last === undefined || (hours > 0 && this.nowSec() - last > hours * 3600);
      if (stale) void this.exec.fetchSource(s);
    }
    void this.loader.autoEpg().then(() => this.refresh()).catch(() => undefined);
  }

  private tick(): void {
    if (!this.core) return;
    const fx = this.core.dispatch({ type: 'tick', now_ms: Date.now() - this.t0 });
    if (fx.length) this.exec.execute(fx);
    const snap = this.core.snapshot();
    if (snap.entry !== null || this.lastEntry) {
      this.lastEntry = snap.entry !== null;
      this.refresh();
    }
  }
  private lastEntry = false;

  private onStatus(e: StatusEvent): void {
    const src = this.core.snapshot().sources.find((s) => s.id === e.sourceId)?.name ?? e.message;
    let text = '';
    if (e.phase === 'download') {
      const pct = e.total ? ` ${Math.round(((e.loaded ?? 0) / e.total) * 100)}%` : e.loaded ? ` ${(e.loaded / 1048576).toFixed(1)} MB` : '';
      text = tr('status.downloading', src) + pct;
    } else if (e.phase === 'parse') text = tr('status.parsing', src);
    else if (e.phase === 'epg') text = tr('status.epg');
    else if (e.phase === 'done') {
      text = '';
      if (e.sourceId) {
        const f = this.store.load<Record<string, number>>('fetched', {});
        f[e.sourceId] = this.nowSec();
        this.store.save('fetched', f);
        this.toast(tr('status.done', src));
      }
      this.refresh();
    } else if (e.phase === 'error') text = '';
    this.statusEl.textContent = text;
  }

  // ----------------------------------------------------------------------- Ctx

  snap(): Snapshot {
    return this.core.snapshot();
  }

  dispatch(action: Record<string, unknown>): void {
    let fx;
    try {
      fx = this.core.dispatch(action);
    } catch (e) {
      this.toast(String(e instanceof Error ? e.message : e));
      return;
    }
    this.exec.execute(fx);
    this.refresh();
  }

  go(route: Route): void {
    this.closeOverlay();
    this.override = route === 'favorites' ? 'favorites' : null;
    this.dispatch({ type: 'navigate', screen: RUST_SCREEN[route] });
    this.lastRust = '';
    this.refresh();
  }

  toast(text: string, ms = 3500): void {
    this.toastEl?.remove();
    const el = h('div', { class: 'toast', text });
    this.toastEl = el;
    this.stage.appendChild(el);
    setTimeout(() => {
      if (this.toastEl === el) {
        el.remove();
        this.toastEl = null;
      }
    }, ms);
  }

  prefs(): Prefs {
    return loadPrefs(this.store);
  }

  savePrefs(p: Partial<Prefs>): void {
    this.store.save('prefs', { ...this.prefs(), ...p });
  }

  persistUser(): void {
    this.store.save('user', this.core.raw.user_json());
  }

  openDetail(item: Item): void {
    this.closeOverlay();
    const d = new DetailScreen(this, item, () => this.closeOverlay());
    this.overlay = d;
    this.refresh();
  }

  private closeOverlay(): void {
    if (this.overlay) {
      this.overlay.el.remove();
      this.overlay = null;
    }
  }

  playItem(id: string): void {
    this.dispatch({ type: 'play_item', id });
  }

  playCatchup(channelId: string, url: string): void {
    this.playback.overrideNext = url;
    this.playItem(channelId);
  }

  isLoading(): boolean {
    return this.exec.isLoading();
  }

  refresh(): void {
    const snap = this.core.snapshot();
    if (document.body.classList.contains('light') !== snap.settings.light_mode) {
      document.body.classList.toggle('light', snap.settings.light_mode);
    }
    if (snap.screen !== this.lastRust) {
      this.lastRust = snap.screen;
      if (snap.screen !== 'home') this.override = null;
    }
    if (snap.notice && snap.notice.key !== this.lastNotice) {
      this.toast(snap.notice.text);
    }
    this.lastNotice = snap.notice?.key ?? '';

    const key: string = this.override ?? snap.screen;
    if (key !== this.screenKey) this.mount(key, snap);
    else this.screen?.refresh?.();
    if (this.overlay) {
      this.overlay.el.style.display = snap.screen === 'player' ? 'none' : '';
      if (!this.overlay.el.parentElement) this.ui.appendChild(this.overlay.el);
      this.overlay.refresh?.();
    }
  }

  private mount(key: string, snap: Snapshot): void {
    this.screen?.onHide?.();
    this.screen?.el.remove();
    if (key !== 'live' && key !== 'player') this.playback.stopPreview();
    let s: Screen;
    switch (key) {
      case 'onboarding':
        s = new OnboardingScreen(this, () => this.chooseSourceType());
        break;
      case 'live':
        s = new LiveScreen(this);
        break;
      case 'movies':
        s = new CatalogScreen(this, 'vod');
        break;
      case 'series':
        s = new CatalogScreen(this, 'series');
        break;
      case 'guide':
        s = new GuideScreen(this);
        break;
      case 'favorites':
        s = new FavoritesScreen(this);
        break;
      case 'search':
        s = new SearchScreen(this);
        break;
      case 'settings':
        s = new SettingsScreen(this);
        break;
      case 'player':
        s = new PlayerScreen(this);
        break;
      default:
        s = new HomeScreen(this);
    }
    this.screen = s;
    this.screenKey = key;
    this.ui.insertBefore(s.el, this.ui.firstChild);
    s.onShow?.();
    void snap;
  }

  private chooseSourceType(): void {
    const helper = new SettingsScreen(this);
    this.modal.choose(
      tr('empty.cta'),
      [
        { label: tr('set.add_m3u_url'), value: 'm3u' },
        { label: tr('set.add_xtream'), value: 'xt' },
      ],
      (v) => (v === 'm3u' ? helper.addM3u() : helper.addXtream()),
    );
  }

  // --------------------------------------------------------------------- teclas

  private onKeyDown(e: KeyboardEvent): void {
    const active = document.activeElement;
    const typing = active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement;
    if (typing && e.keyCode === 8) return; // Backspace apaga texto no campo
    const k = mapKey(e);
    if (k === 'exit') {
      this.exitApp();
      return;
    }
    if (!k) {
      // letras: teclado físico na busca
      if (!typing && e.key && e.key.length === 1 && /[a-z]/i.test(e.key) && this.screen instanceof SearchScreen) {
        if (this.screen.typeChar(e.key)) e.preventDefault();
      }
      return;
    }
    const handled = this.route(k);
    if (handled) e.preventDefault();
  }

  private route(k: LogicalKey): boolean {
    if (this.modal.open) return this.modal.onKey(k);
    // dígitos: troca de canal por número no Ao vivo
    if (isDigit(k) && this.screenKey === 'live') {
      this.dispatch({ type: 'key', key: k });
      return true;
    }
    if (this.overlay && this.lastRust !== 'player') return this.overlay.onKey(k);
    const handled = this.screen?.onKey(k) ?? false;
    if (!handled && k === 'back' && this.screenKey === 'home') {
      this.modal.confirm(tr('confirm.exit'), () => this.exitApp(), tr('common.ok'));
      return true;
    }
    return handled;
  }

  private exitApp(): void {
    this.playback.saveProgress();
    const t = (window as unknown as { tizen?: { application?: { getCurrentApplication(): { exit(): void } } } }).tizen;
    try {
      if (t?.application) t.application.getCurrentApplication().exit();
      else if (!isTizen()) window.close();
    } catch {
      /* ignorado */
    }
  }

  /** Tela de abertura enquanto o wasm carrega. */
  static splash(text: string): void {
    const ui = document.getElementById('ui');
    if (!ui) return;
    clear(ui);
    ui.appendChild(h('div', { class: 'splash' }, h('div', { html: LOGO_SVG }), h('div', { text })));
  }
}
