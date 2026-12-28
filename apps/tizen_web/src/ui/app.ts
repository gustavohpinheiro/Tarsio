// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Aplicação: inicialização, roteamento de telas, teclas, avisos e ciclo de atualização. */

import { Core } from '../core/engine';
import { readCoreAudio, sanitizeAudio, type AudioPrefs } from '../core/audio';
import { migrateAudioToCore } from '../core/audio-migration';
import { diagnosticKey } from '../core/errors';
import { ConnectionWarnings, rememberChannelFormat, sourceIdOfItem } from '../core/format-memory';
import { MaintenanceStamp } from '../core/maintenance-stamp';
import { autoRefreshDelay, nextMaintenanceCheck } from '../core/boot-delay';
import { bootMeasure, bootStart, bootTime, setBootStage, subscribeBootStages } from '../core/boot-metrics';
import { BootStageWatchdog } from '../core/boot-watchdog';
import { EffectExecutor } from '../core/effects';
import { isAndroidShell, isDesktopShell, Net } from '../core/net';
import { dnsParam } from '../core/dns';
import { lightModeAfterMigration } from '../core/perf';
import { isDevBrowser, isTizen } from '../core/platform';
import { followNewIds, trackedItems, ResumeStore, seriesIdOfEpisode } from '../core/resume';
import { buildNextUpPlan, NextUpPrefetcher } from '../core/nextup';
import { images } from './img';
import { detectWasmFlavor } from '../core/wasmfeatures';
import { SourceLoader, type StatusEvent } from '../core/sources';
import { EpgManager } from '../core/epg';
import { finishImdbAttempt, ImdbManager } from '../core/imdb';
import { TmdbManager } from '../core/tmdb';
import { WishlistBanner } from './wishlist_banner';
import { PackedBlobStore, tick } from '../core/blobs';
import { createBlobStore, createKV, loadPrefs, migrateSourceRefresh, effectiveRefreshHours, isReopen, REFRESH_ON_OPEN, Store, type Prefs, saveUserData } from '../core/storage';
import { isThinShell, thinMark, thinSourceAction } from '../core/thin';
import {
  parseSmartHubActionData,
  readTizenAppControlPayload,
  SmartHubPreviewController,
  TizenSmartHubTransport,
} from '../core/smart-hub-preview';
import { isDigit, mapKey, detectKeyProfile, registerTizenKeys, type LogicalKey } from '../input/keys';
import { createPlayer, isNativeVideo } from '../player';
import { androidBridge } from '../player/android';
import { installSamsungVoice, samsungVoiceApi } from '../input/samsung-voice';
import { deliverVoiceText, focusedVoiceField, isEditableVoiceField, routeVoiceCommand, type EditableVoiceField } from '../input/voice';
import { dictate, voiceSupported } from '../input/dictation';
import { CastClient, castItemEligible, type CastNotice } from '../core/cast';
import { altUrlForItem, reconcileAlt } from '../core/altserver';
import { withCastNotice, withVoiceNotice } from './voice-notice';
import type { Effect, Item, PlayRequest, Snapshot, SourceRecord } from '../types';
import { AltOfferGate, enabledOnly, isListEnabled, nextVersion } from '../core/source-gate';
import { profileIdentityKey, type Ctx, type Route, type Screen } from './ctx';
import { clear, h } from './dom';
import { loadingIndicator, LoadingStages, setLoadingLabel, withLoading } from './loading';
import { applyStage, rectMapperFor, shouldKeepStageForKeyboard, viewportSize } from './layout';
import { isDesktopUi } from './desktopmode';
import { isFluidUi, isMobileUi, isTouchUi, setImmersive } from './touch';
import { FULLSCREEN } from '../player/adapter';
import { ModalHost } from './modal';
import { PlaybackController } from './playback';
import { CatalogScreen } from './screens/catalog';
import { ContinueScreen } from './screens/continue';
import { DetailScreen } from './screens/detail';
import { FavoritesScreen } from './screens/favorites';
import { GuideScreen } from './screens/guide';
import { HomeScreen } from './screens/home';
import { LiveScreen } from './screens/live';
import { OnboardingScreen } from './screens/onboarding';
import { PlayerScreen } from './screens/player';
import { SearchScreen } from './screens/search';
import { APP_VERSION, SettingsScreen } from './screens/settings';
import { WatchedScreen } from './screens/watched';
import { RecordingsScreen } from './screens/recordings';
import { recordingEndKey, RecordingController } from '../core/recorder';
import type { ProgramInfo, RecordingEntry } from '../types';
import { browserDeviceLang, getLang, mapLocaleToLang, readTizenLocale, resolveInitialLangState, resolveSourceDiagnosis, setLang, sourceErrorText, sourceFailureText, tr, type Lang } from './strings';
import { setLight } from './perfstate';
import { applyTheme, watchSystemTheme } from './theme';
import { MonotonicPercent } from '../core/progress';
import { Announcements, ANNOUNCEMENTS_TIMEOUT_MS, DEFAULT_ANNOUNCEMENTS_URL, MAX_ANNOUNCEMENTS_BYTES } from '../core/announcements';
import { showAnnouncement } from './announcement-modal';
import { isVideoFilter } from '../core/video-filter';
import { TvRelay, allowRelayMessage, relayAccount, relayKey, relayText } from '../core/relay';
import { bindAccountDeletions, markAccountDirty } from '../core/account';
import { base64url, randomBytes } from '../../../relay/public/protocol.js';
import type { Secrets } from '../core/storage';

export function thinSourcePhase(phase: string): StatusEvent['phase'] {
  return phase === 'error' ? 'error' : phase === 'done' ? 'done' : phase === 'idle' ? 'idle' : 'download';
}

const RUST_SCREEN: Record<Route, string> = {
  home: 'home',
  live: 'live',
  movies: 'movies',
  series: 'series',
  continue: 'home',
  watched: 'home',
  guide: 'guide',
  favorites: 'home',
  recordings: 'home',
  search: 'search',
  settings: 'settings',
};

export class App implements Ctx {
  readonly relayUrl = ((import.meta.env.VITE_RELAY_URL as string | undefined) || '').trim();
  relay?: TvRelay;
  readonly store = new Store(createKV());
  readonly blobs = new PackedBlobStore(createBlobStore());
  net!: Net;
  loader!: SourceLoader;
  playback!: PlaybackController;
  resume!: ResumeStore;
  imdb!: ImdbManager;
  tmdb!: TmdbManager;
  epg!: EpgManager;
  recorder!: RecordingController;
  modal!: ModalHost;
  core!: Core;
  private wishlist!: WishlistBanner;
  private exec!: EffectExecutor;
  private stage = document.getElementById('stage') as HTMLElement;
  private ui = document.getElementById('ui') as HTMLElement;
  private screen: Screen | null = null;
  private screenKey = '';
  private mountedProfile = '';
  private voiceGeneration = -1;
  private pendingVoiceQuery: string | null = null;
  private playerScreen: PlayerScreen | null = null;
  private overlay: Screen | null = null;
  private detailHistory: Screen[] = [];
  private suspended: { key: string; screen: Screen } | null = null;
  private override: Route | null = null;
  private localRecordingOpen = false;
  private scheduledPromptedId: string | null = null;
  private lastRust = '';
  private lastNotice = '';
  private toastEl: HTMLElement | null = null;
  private undoAction: (() => void) | null = null;
  private undoScreen: Screen | null = null;
  private undoEl: HTMLElement | null = null;
  private statusEl: HTMLElement;
  private statusIndicator: HTMLElement | null = null;
  private statusProgress: HTMLElement | null = null;
  private backgroundStages = new LoadingStages((stage) => {
    if (stage) {
      if (!this.statusIndicator) {
        this.statusIndicator = loadingIndicator(stage.label, true);
        this.statusEl.appendChild(this.statusIndicator);
        this.statusProgress = h('div', { class: 'status-progress' });
        this.statusEl.appendChild(this.statusProgress);
      } else setLoadingLabel(this.statusIndicator, stage.label);
    } else {
      this.statusEl.textContent = '';
      this.statusIndicator = null;
      this.statusProgress = null;
    }
    document.body.classList.toggle('background-task-active', !!stage);
    this.statusEl.classList.toggle('active', !!stage);
    if (this.statusProgress) this.statusProgress.style.width = stage?.percent === undefined ? '100%' : Math.max(0, Math.min(100, stage.percent)) + '%';
  });
  private stagePercent = new MonotonicPercent();
  announcements!: Announcements;
  /** Próxima conferência dos avisos; o atraso inicial deixa a abertura terminar. */
  private newsAt = Date.now() + 15_000;
  private t0 = Date.now();
  /** Instante da "abertura" para a atualização "ao abrir"; renovado quando o app residente volta depois de oculto. */
  private openedAt = Date.now();
  private hiddenAt = 0;

  /** App residente (multitarefa/Instant On) que volta depois de ficar oculto por mais que o intervalo mínimo = nova abertura. */
  private reopenIfLong(now = Date.now()): boolean {
    const hidden = this.hiddenAt;
    this.hiddenAt = 0;
    if (!isReopen(hidden, now) || !this.bootReady) return false;
    this.openedAt = now;
    this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
    return true;
  }
  private readonly bootClock = performance.now();
  /** Chromecast: só é útil onde o casco tem a ponte `TarsioCast` (Android); no Tizen e no navegador nunca há botão. */
  readonly cast = new CastClient(undefined, (n) => this.castNotice(n));
  private lastInteraction = performance.now();
  private autoRefreshTimer: number | undefined;
  /** Lists to ask for again when nothing plays: id -> was it the user who asked. */
  private readonly deferredLists = new Map<string, boolean>();
  private maintenanceRunning = false;
  private accessPreparing = false;
  private lightApplied: boolean | null = null;
  private pointerOn = false;
  private userRev = 0;
  private userWritable = false;
  private entryTimer: ReturnType<typeof setTimeout> | undefined;
  private entryIndicator = h('div', { class: 'channel-entry-indicator' });
  private connectionWarnings!: ConnectionWarnings;
  private bootReady = false;
  private bootPreviewVisible: Record<'live' | 'vod' | 'series', boolean> = { live: false, vod: false, series: false };
  private bootCatalogReady = false;
  private navigationGeneration = 0;
  private navigationOverlay: HTMLElement | null = null;
  private detailPending = false;
  private detailsAwaitingId: string | null = null;
  private bootContinue: (() => void) | null = null;
  /** Pré-busca ociosa do próximo episódio e de "Continuar assistindo" (nunca toca no provedor com algo tocando). */
  private nextUp: NextUpPrefetcher | null = null;
  private playingNow: () => boolean = () => false;
  private prefetchWasPlaying = false;
  private sourcesKey = '';
  private xtreamAccountsCache: { rev: string; map: Record<string, { max: number; active: number; checkedAt: number }> } | null = null;
  private homeLinkRunning = false;
  private pendingHomeLink: { uri: string; profile: string; id: number } | null = null;
  private homeLinkId = 0;
  private smartHubPreview = new SmartHubPreviewController(new TizenSmartHubTransport());
  private smartHubEnabledBefore = false;

  private xtreamAccounts(): Record<string, { max: number; active: number; checkedAt: number }> {
    const rev = isThinShell()
      ? (this.core.raw.catalog_epoch?.() ?? String(this.core.snapshot().sources.length))
      : String(this.store.revision('xtream_account_info'));
    if (this.xtreamAccountsCache?.rev === rev) return this.xtreamAccountsCache.map;
    let map: Record<string, { max: number; active: number; checkedAt: number }> = {};
    if (isThinShell()) {
      const raw = this.core.raw.xtream_account_info?.();
      if (raw) {
        try { map = JSON.parse(raw) as typeof map; } catch { map = {}; }
      }
    } else {
      map = this.store.load<Record<string, { max: number; active: number; checkedAt: number }>>('xtream_account_info', {});
    }
    this.xtreamAccountsCache = { rev, map };
    return map;
  }

  /** Quando a reprodução começa, nenhum pedido de pré-busca (provedor ou imagem) pode continuar competindo com o vídeo. */
  private syncPlaying(): void {
    const playing = this.playingNow();
    if (playing && !this.prefetchWasPlaying) {
      this.nextUp?.abortProvider();
      this.loader?.abortHomePrefetch();
      images.suspendPrefetch();
    }
    this.prefetchWasPlaying = playing;
  }

  constructor() {
    this.statusEl = h('div', { class: 'status-bar' });
  }

  // ---------------------------------------------------------------- inicialização

  async start(core: Core): Promise<void> {
    this.core = core;
    this.connectionWarnings = new ConnectionWarnings(core.raw);
    // blobs do IndexedDB comprimidos pelo núcleo (formato `TNZ`+gzip; os antigos continuam legíveis)
    this.blobs.setCodec(core.codec ?? null);
    clear(this.ui);
    setImmersive(false);
    const bootIndicator = loadingIndicator(tr('boot.catalog_stage'));
    const bootOverlay = h('div', { class: 'splash boot-overlay' }, bootIndicator);
    this.stage.appendChild(bootOverlay);
    let overlayFinished = false;
    let continueButton: HTMLElement | null = null;
    let unsubscribeBoot = () => {};
    let profileReady = false;
    let lastLiveOffered = false;
    const offerAfterProfile = () => {
      if (!profileReady || !this.bootCatalogReady) return;
      this.recorder?.reconcileOnBoot();
      if (isThinShell()) void this.handleHomeLink();
      else if (isTizen()) this.handleTizenAppControl();
      if (lastLiveOffered) return;
      lastLiveOffered = true;
      if (!this.homeLinkRunning && !this.modal.open && !this.overlay && this.core.snapshot().screen === 'home') {
        this.offerLastLive();
      }
    };
    const watchdog = new BootStageWatchdog((stage) => {
      if (overlayFinished) return;
      setLoadingLabel(bootIndicator, tr('boot.stalled', stage));
      if (!continueButton) {
        continueButton = h('button', { class: 'btn primary focusable focus boot-continue', text: tr('boot.continue_anyway'), attrs: { type: 'button' } });
        continueButton.addEventListener('click', finishBootOverlay);
        bootOverlay.appendChild(continueButton);
      }
      bootOverlay.classList.add('stalled');
      this.bootContinue = finishBootOverlay;
    });
    const finishBootOverlay = () => {
      if (overlayFinished) return;
      overlayFinished = true;
      unsubscribeBoot();
      watchdog.finish();
      this.bootContinue = null;
      bootOverlay.classList.add('finished');
      window.setTimeout(() => {
        bootOverlay.remove();
        if (!this.userWritable) this.toast(tr('user.corrupt'));
        const profiles = JSON.parse(core.raw.profiles()) as { profiles: { id: string; name: string; has_pin: boolean; ask_pin_on_open: boolean; avatar?: { gallery: number; tmdb_path?: string } }[]; active: string; auth_pending: boolean };
        if (this.prefs().askProfileOnOpen || profiles.auth_pending) {
          const protectedProfiles = profiles.profiles.filter(p => p.has_pin);
          const choose = () => this.modal.choose(tr('profile.select'), [
            ...profiles.profiles.map(p => ({ label: (p.has_pin ? '🔒 ' : '') + p.name, avatar: p.avatar, value: { id: p.id, recovery: false }, selected: p.id === profiles.active })),
            ...(!core.raw.has_pin() && protectedProfiles.length ? [{ label: tr('profile.set_parental'), value: { id: '', recovery: true }, selected: false }] : []),
          ], choice => {
            if (choice.recovery) { recover(0, {}); return; }
            this.selectProfile(choice.id, () => { profileReady = true; offerAfterProfile(); }, profiles.auth_pending ? choose : undefined);
          }, () => {
            this.discardHomeLink();
            if (profiles.auth_pending) window.setTimeout(choose, 0);
            else { profileReady = true; offerAfterProfile(); }
          });
          const cancelRecovery = () => { this.discardHomeLink(); choose(); };
          const recover = (index: number, proofs: Record<string, string>) => {
            if (index === protectedProfiles.length) {
              this.modal.pin(tr('set.pin_new'), pin => {
                try { core.raw.set_pin_with_profiles(pin, JSON.stringify(proofs)); this.persistUser(); window.setTimeout(choose, 0); }
                catch { this.persistUser(); return tr(protectedProfiles.some(p => core.raw.profile_pin_wait_seconds(p.id) > 0) ? 'profile.pin_wait' : 'set.pin_wrong'); }
              }, 4, 8, cancelRecovery);
              return;
            }
            const profile = protectedProfiles[index];
            this.modal.pin(tr('set.pin_unlock') + ': ' + profile.name, pin => {
              proofs[profile.id] = pin; window.setTimeout(() => recover(index + 1, proofs), 0);
            }, 4, 8, cancelRecovery);
          };
          const prompt = profiles.auth_pending && profiles.profiles.some(p => p.id === profiles.active && p.ask_pin_on_open);
          if (prompt) this.selectProfile(profiles.active, () => { profileReady = true; offerAfterProfile(); }, choose);
          else choose();
        } else { profileReady = true; offerAfterProfile(); }
      }, 200);
    };
    unsubscribeBoot = subscribeBootStages(stages => {
      if (overlayFinished) return;
      const ratingsStage = stages.find(s => s.id === 'ratings' && s.status === 'running');
      const stage = ratingsStage ?? stages.filter(s => s.id.startsWith('catalog.') && s.status === 'running' && s.percent > 0).pop() ?? stages.find(s => s.id === 'catalog' && s.status === 'running');
      if (!stage) return;
      if (continueButton) { continueButton.remove(); continueButton = null; this.bootContinue = null; bootOverlay.classList.remove('stalled'); }
      const label = stage.id.startsWith('catalog.') ? tr('boot.kind_progress', tr(stage.label), stage.percent)
        : stage.label === 'boot.reading_mb' ? tr(stage.label, ((stage.activity ?? 0) / 1048576).toFixed(1))
        : stage.label === 'boot.reading_bytes' ? tr(stage.label, stage.percent)
        : stage.id === 'ratings' ? tr('boot.kind_progress', tr(stage.label), stage.percent)
        : tr(stage.label);
      setLoadingLabel(bootIndicator, label);
      watchdog.stage(label, stage.activity);
    });
    const dev = isDevBrowser();
    this.resume = new ResumeStore(this.store, () => this.nowSec(), () => this.core.raw.anonymous?.() ?? false, () => this.warnStorage());
    // progresso e "assistido" valem pelo objeto: o que se viu em qualquer fonte do mesmo título conta
    this.resume.setSiblings({
      of: (id) => { const raw = this.core.raw.version_siblings?.(id); return raw ? JSON.parse(raw) as string[] : []; },
      epoch: () => this.siblingEpoch,
    });
    this.net = new Net({ dev, dns: () => this.dnsParamNow() });
    const newsUrl = ((import.meta.env.VITE_ANNOUNCEMENTS_URL as string | undefined) || '').trim() || DEFAULT_ANNOUNCEMENTS_URL;
    this.announcements = new Announcements({
      store: this.store,
      platform: isTizen() ? 'tizen' : isAndroidShell() ? 'android' : isDesktopShell() ? 'desktop' : 'web',
      appVersion: APP_VERSION,
      nowSec: () => this.nowSec(),
      enabled: () => this.prefs().announcements !== false,
      fetch: async signal => {
        let etag = '';
        const bytes = await this.net.fetchBytes(newsUrl, { signal, cache: 'no-cache', timeoutMs: ANNOUNCEMENTS_TIMEOUT_MS, maxBytes: MAX_ANNOUNCEMENTS_BYTES,
          onResponse: response => { etag = response.headers.get('etag') ?? ''; } });
        return { bytes, etag };
      },
    });
    this.modal = new ModalHost(this.stage);
    this.imdb = new ImdbManager({
      core,
      net: this.net,
      store: this.store,
      blobs: this.blobs,
      nowSec: () => this.nowSec(),
      localDir: () => this.prefs().imdbDir ?? '',
      onChange: () => this.onImdbChange(),
      light: () => this.isLight(),
      ...(isTizen() ? { runWorker: (plan, meta, signal, progress, automatic) => this.loader.runRatingsInWorker(plan, meta, signal, progress, automatic) } : {}),
      autoAllowed: () => this.core.snapshot().screen !== 'player' && !this.exec.isLoading() && !['loading', 'buffering', 'playing', 'paused'].includes(this.playback?.state ?? 'idle') && performance.now() - this.lastInteraction >= 180_000,
    });
    this.tmdb = new TmdbManager({
      core,
      net: this.net,
      store: this.store,
      blobs: this.blobs,
      imdb: this.imdb,
      nowSec: () => this.nowSec(),
      onChange: () => this.onTmdbChange(),
      autoAllowed: () => this.core.snapshot().screen !== 'player' && !this.exec.isLoading() && !['loading', 'buffering', 'playing', 'paused'].includes(this.playback?.state ?? 'idle') && performance.now() - this.lastInteraction >= 180_000,
    });
    // gravação sem assistir também ocupa a conexão do provedor
    const isPlayingNow = () =>
      (this.recorder?.isBlockingPlayback() ?? false) ||
      this.core.snapshot().screen === 'player' ||
      ['loading', 'buffering', 'playing', 'paused'].includes(this.playback?.state ?? 'idle');
    this.epg = new EpgManager({
      core,
      net: this.net,
      store: this.store,
      blobs: this.blobs,
      nowSec: () => this.nowSec(),
      isPlaying: isPlayingNow,
      listEnabled: (id) => isListEnabled(this.core.raw, id),
      onUserDataChanged: () => this.persistUser(),
      onDeferred: () => this.toast(tr('update.deferred')),
      onUpdated: () => {
        this.wishlist?.poll(true);
        this.refresh();
      },
      status: (e) => this.onStatus(e),
    });
    this.wishlist = new WishlistBanner({
      epg: this.epg,
      modal: this.modal,
      isPlaying: isPlayingNow,
      onPlayChannel: (id) => this.playItem(id),
    });
    this.wishlist.mount(this.stage);
    this.loader = new SourceLoader({
      core,
      backgroundCore: isTizen(),
      net: this.net,
      blobs: this.blobs,
      store: this.store,
      nowSec: () => this.nowSec(),
      onStatus: (e) => this.onStatus(e),
      homeIds: () => this.homeExtraIds(),
      trackedIds: () => trackedItems(this.store, this.profileIds()),
      onRebound: (map) => this.followReboundIds(map),
      saveUser: () => {
        this.suppressAccountDirty = true;
        try { this.persistUser(); } finally { this.suppressAccountDirty = false; }
      },
      onHomeReady: () => { this.refresh(); finishBootOverlay(); },
      onDetailsReady: () => {
        if (this.detailsAwaitingId && this.core.item(this.detailsAwaitingId)?.plot) this.detailsAwaitingId = null;
        this.refresh();
      },
      onCacheProgress: (kind, percent) => {
        setBootStage({ id: 'catalog.' + kind, label: kind === 'vod' ? 'boot.movies' : kind === 'series' ? 'boot.series' : 'boot.live', status: 'running', percent });
        if (percent > 0 && !this.bootPreviewVisible[kind]) { this.bootPreviewVisible[kind] = true; this.refresh(); finishBootOverlay(); }
        else if (percent === 0 && this.bootPreviewVisible[kind]) { this.bootPreviewVisible[kind] = false; this.refresh(); }
        else if (this.detailsAwaitingId && this.core.item(this.detailsAwaitingId)?.plot) { this.detailsAwaitingId = null; this.refresh(); }
      },
      onBootBytes: (done, total) => setBootStage({ id: 'catalog', label: total ? 'boot.reading_bytes' : 'boot.reading_mb', status: 'running', percent: total ? 100 * done / total : 0, activity: done }),
      onEpgUrls: (urls, sourceId) => {
        this.epg.forgetProviderCandidate(sourceId);
        this.epg.registerAutoSources(urls);
        if (!isPlayingNow()) void this.epg.autoRefreshDue(false).catch(() => {});
      },
      onProviderEpgUrl: (url, sourceId) => { void this.epg.registerProviderSource(url, sourceId).catch(() => {}); },
      onProviderEpgRemoved: (sourceId) => this.epg.forgetProviderCandidate(sourceId),
      isPlaying: isPlayingNow,
      isBusy: () => performance.now() - this.lastInteraction < 1200,
      providerImageBusy: () => images.providerLowActive(url => this.loader.isProviderUrl(url)),
      // the provider gets one connection: no maintenance download runs while something plays
      refreshControl: () => ({ paused: isPlayingNow() }),
      isSourcePlaying: (id) => !!this.playback?.currentId?.startsWith(id + ':') && ['playing', 'paused', 'buffering'].includes(this.playback.state),
      sourceExists: (id) => this.core.snapshot().sources.some((source) => source.id === id),
      confirmShrink: (source, oldCount, newCount) => new Promise<boolean>((resolve) => {
        const message = tr('source.shrink', source.name, oldCount, newCount);
        if (this.core.snapshot().screen !== 'settings') this.toast(message);
        let finished = false;
        const finish = (accepted: boolean) => {
          if (finished) return;
          finished = true;
          clearInterval(poll);
          clearTimeout(deadline);
          resolve(accepted);
        };
        const show = () => {
          if (finished) return;
          if (!this.core.snapshot().sources.some((item) => item.id === source.id)) { finish(false); return; }
          if (this.core.snapshot().screen !== 'settings') return;
          clearInterval(poll);
          this.modal.choose(message, [
            { label: tr('source.shrink_keep'), value: false, selected: true },
            { label: tr('source.shrink_accept'), value: true },
          ], finish, () => finish(false));
        };
        const poll = setInterval(show, 1000);
        const deadline = setTimeout(() => finish(false), 15 * 60_000);
        show();
      }),
    });
    const adapter = createPlayer(core.raw);
    const host = document.getElementById('video-host') as HTMLElement;
    adapter.init(host);
    adapter.setVideoPosition?.(this.prefs().videoPosition ?? 'auto');
    document.body.classList.toggle('native-video', isNativeVideo(adapter.name));
    this.playback = new PlaybackController({
      core,
      net: this.net,
      adapter,
      beforeStream: () => this.holdForConnection(),
      onVideoVisibilityChanged: visible => document.body.classList.toggle('native-video-visible', isNativeVideo(adapter.name) && visible),
      ensureSeriesInfo: (id, signal) => this.loader.ensureSeriesInfo(id, signal),
      initialAspect: this.prefs().aspect,
      audio: () => this.audioPrefs(),
      onAspectChanged: (aspect) => this.savePrefs({ aspect }),
      videoFilter: () => {
        const saved = this.prefs().videoFilterByProfile?.[this.activeProfileId()];
        return isVideoFilter(saved) ? saved : 'normal';
      },
      onVideoFilterChanged: filter => this.savePrefs({ videoFilterByProfile: { ...this.prefs().videoFilterByProfile, [this.activeProfileId()]: filter } }),
      onVideoFilterFailed: () => this.toast(tr('filter.failed')),
      isRecording: id => !!this.recorder?.isRecordingChannel(id),
      onDropped: id => {
        if (this.recorder?.isRecordingChannel(id) && this.recorder.activeState()?.reusingPlayerConn) void this.recorder.stopRecording('stopped', 'interrupted');
      },
      formatFor: (id) => {
        const source = sourceIdOfItem(this.core.snapshot().sources.filter(s => s.kind === 'xtream'), id);
        if (!source) return null;
        const p = this.prefs();
        const value = this.core.raw.xtream_preferred_format?.(p.xtreamFormats?.[source.id], p.xtreamChannelFormats?.[id]);
        return value === 'hls' ? 'hls' : value === 'ts' ? 'ts' : p.xtreamChannelFormats?.[id] ?? p.xtreamFormats?.[source.id] ?? 'ts';
      },
      onFormatWorking: (id, format) => {
        if (this.core.raw.anonymous?.()) return;
        const source = sourceIdOfItem(this.core.snapshot().sources.filter(s => s.kind === 'xtream'), id);
        if (!source) return;
        const p = this.prefs();
        const updated = rememberChannelFormat(this.core.raw, p.xtreamChannelFormats, id, format, p.xtreamFormats?.[source.id] ?? 'ts');
        if (updated) this.savePrefs({ xtreamChannelFormats: updated });
      },
      connectionInfoFor: (id) => {
        const source = sourceIdOfItem(this.core.snapshot().sources.filter(s => s.kind === 'xtream'), id);
        return source ? this.xtreamAccounts()[source.id] : undefined;
      },
      onBeforeOpen: (id) => {
        const source = sourceIdOfItem(this.core.snapshot().sources.filter(s => s.kind === 'xtream'), id);
        if (!source) return;
        const info = this.xtreamAccounts()[source.id];
        if (info && this.connectionWarnings.shouldWarn(source.id, info, this.nowSec())) this.toast(tr('player.connection_limit', info.max));
      },
      // AVPlay desenha em coordenadas reais da tela; o <video> do HTML5 já fica no palco escalado por CSS
      toScreen: rectMapperFor(adapter.name),
      nowSec: () => this.nowSec(),
      onProgressSaved: () => this.persistUser(),
      resume: this.resume,
      altServers: () => {
        const p = this.prefs();
        return { servers: p.altServers ?? {}, hosts: p.srcHosts ?? {} };
      },
      tizen: isTizen(),
      onAccessChanged: () => {
        this.cast.revalidate();
        void this.recorder?.stopForAccessChange();
      },
      castActive: () => this.cast.isCasting() || (this.recorder?.isBlockingPlayback() ?? false),
      playbackBlocked: () => this.recorder?.isBlockingPlayback() ?? false,
      onPlaybackBlocked: () => {
        this.toast(tr('rec.blocked_playback'));
        if (this.core.snapshot().screen === 'player' && !this.localRecordingOpen) {
          this.dispatch({ type: 'key', key: 'back' });
        }
      },
    });
    this.recorder = new RecordingController({
      core,
      nowSec: () => this.nowSec(),
      persistUser: () => this.persistUser(),
      connectionInfoFor: (srcId) => this.xtreamAccounts()[srcId],
      isPlayerBusy: () => this.playback.providerBusy() || this.playback.isPreview(),
      isAppHidden: () => typeof document !== 'undefined' && !!document.hidden,
      playingChannelId: () => this.playback.currentId,
      beforeConnect: () => this.holdForConnection(),
      stopPlayer: () => {
        this.playback.stopAll(true);
        if (this.core.snapshot().screen === 'player' && !this.localRecordingOpen) {
          this.dispatch({ type: 'key', key: 'back' });
        }
      },
      onChange: () => this.refresh(),
      onFinished: (entry, reason) => {
        const key = recordingEndKey(entry, reason);
        if (key === 'rec.failed') this.toast(tr(key, reason || entry.error || 'erro'));
        else if (reason !== 'deleted' || key !== 'rec.stopped') this.toast(tr(key));
      },
    });
    images.setIdleCheck(() => !isPlayingNow() && !this.exec?.isLoading() && performance.now() - this.lastInteraction >= 800);
    const metaNow = (id: string) => this.core.metadataGet(id, this.nowSec());
    this.nextUp = new NextUpPrefetcher({
      isPlaying: isPlayingNow,
      isBusy: () => performance.now() - this.lastInteraction < 1200,
      now: () => Date.now(),
      signature: () => [this.playback.live ? '' : this.playback.currentId ?? '', this.resume.continueList(4).map(e => e.id).join(','), this.stateRevision()].join('|'),
      plan: () => buildNextUpPlan({
        current: this.playback.live ? null : this.playback.currentId,
        entries: this.resume.continueList(4).map(e => ({ id: e.id, kind: e.kind === 'episode' ? 'episode' as const : 'vod' as const, seriesId: e.seriesId, img: e.img })),
        seriesIdOf: id => this.resume.get(id)?.seriesId ?? seriesIdOfEpisode(id, s => this.core.item(s) !== null),
        seriesLoaded: sid => !!this.core.seriesInfo(sid)?.loaded,
        nextOf: id => { const n = this.playback.nextEpisodeCached(id); return n ? { id: n.id, cover: n.cover || n.logo, season: n.season } : null; },
        tmdbEnabled: this.tmdb.hasDetailKey(),
        hasMeta: id => { const m = metaNow(id); return !!m && m.origin !== 'provider'; },
        hasSeasonMeta: (sid, season) => !!metaNow(sid)?.seasons?.find(s => s.season === season)?.tmdb_loaded,
        loadSeries: (id, signal) => this.loader.prefetchSeriesInfo(id, signal),
        loadMeta: async (id, signal) => { await this.tmdb.fetchItemMetadata(id, getLang(), signal); },
        loadSeason: async (sid, season, signal) => { await this.tmdb.fetchSeasonMetadata(sid, season, getLang(), signal); },
        warmImages: urls => images.prefetch(urls),
      }),
    });
    // Pedido do usuário ao provedor toma a vez da pré-busca; capa do mesmo host do provedor só carrega com a pré-busca quieta.
    this.loader.onPreempt(() => this.nextUp?.abortProvider());
    images.setLowGate(url => !this.loader.isProviderUrl(url) || !this.loader.prefetchBusy());
    this.playingNow = isPlayingNow;
    this.playback.onChange(() => { this.nextUp?.poke(); this.syncPlaying(); this.sourceOutcome(); });
    this.exec = new EffectExecutor({
      core,
      store: this.store,
      loader: this.loader,
      player: this.playback,
      onChange: () => this.refresh(),
      toast: (t) => this.toast(t === '!secret' ? tr('toast.secret') : t),
      failText: (name, err) => sourceFailureText(name, err, diagnosticKey(core.raw, err)),
      onDeferred: (source, manual, announce) => {
        this.deferredLists.set(source.id, manual || this.deferredLists.get(source.id) === true);
        if (announce) this.toast(tr('update.interrupted', source.name));
      },
      onSourceTask: (source, state) => {
        const id = 'source:' + source.id;
        if (state !== 'done') this.backgroundStages.begin(id, tr(state === 'queued' ? 'loading.source_queued' : 'loading.source', source.name));
        else this.backgroundStages.end(id);
      },
    });

    // estado persistido -> núcleo
    const settings = this.store.load<unknown>('settings', null);
    if (settings) this.safeDispatch({ type: 'settings_loaded', settings });
    // casco fino: as fontes moram no núcleo nativo; não há cópia no armazenamento da página
    const thin = isThinShell();
    const sources = thin ? [] : migrateSourceRefresh(this.store);
    if (!thin) this.safeDispatch({ type: 'sources_loaded', sources: sources.map(({ ...s }) => s) });
    // gravado como objeto (antes era um texto JSON dentro do JSON, com todas as aspas escapadas)
    this.userWritable = thin ? true : this.store.restoreUser(json => core.raw.load_user_json(json), Date.now());
    // curtidas do formato antigo (sem data) passam a envelhecer a partir de agora
    if (!thin && this.userWritable && core.raw.stamp_undated_votes?.(this.nowSec())) this.persistUser();
    this.migrateAudio(thin);
    // sem conta conectada o núcleo não registra exclusões
    bindAccountDeletions(core.raw, this.store);
    const activeProfile = (JSON.parse(core.raw.profiles()) as { active: string }).active;
    this.resume.setProfile(activeProfile);
    if (!thin) this.seedCacheHistory(activeProfile);
    const rawPrefs = this.store.load<Partial<Prefs>>('prefs', {});
    const prefs = this.prefs();
    const coreLang = core.snapshot().settings.language as Lang;
    const initLang = resolveInitialLangState(rawPrefs.langMode, coreLang, settings !== null, browserDeviceLang());
    if (initLang.persistLangMode) this.savePrefs({ langMode: initLang.persistLangMode });
    if (coreLang !== initLang.lang) this.safeDispatch({ type: 'set_language', lang: initLang.lang });
    setLang(initLang.lang);
    if (initLang.mode === 'auto') {
      readTizenLocale((loc) => {
        if (!loc || this.prefs().langMode !== 'auto') return;
        const mapped = mapLocaleToLang(loc);
        if (mapped !== getLang()) {
          this.safeDispatch({ type: 'set_language', lang: mapped });
          setLang(mapped);
          this.screenKey = '';
          this.refresh();
        }
      });
    }
    applyTheme(prefs.theme);
    watchSystemTheme(() => {
      if (this.prefs().theme === 'auto') applyTheme('auto');
    });
    // Regra 4: só a memória liga automaticamente; desfaz a seleção antiga uma vez.
    const perfEnv = {
      legacyWasm: detectWasmFlavor() === 'legacy',
      deviceMemory: (navigator as unknown as { deviceMemory?: number }).deviceMemory,
      userAgent: navigator.userAgent,
    };
    const lightPrefs = this.prefs();
    if (!lightPrefs.lightChecked || (lightPrefs.lightRule ?? 1) < 5) {
      const currentLight = core.snapshot().settings.light_mode;
      const desiredLight = lightModeAfterMigration(perfEnv, lightPrefs.lightChecked, lightPrefs.lightRule, currentLight);
      this.savePrefs({ lightChecked: true, lightRule: 5 });
      if (desiredLight !== currentLight) this.safeDispatch({ type: 'set_light_mode', on: desiredLight });
    }
    this.lightApplied = core.snapshot().settings.light_mode;
    setLight(this.lightApplied);

    // Samsung (Tizen 6+): comandos do assistente da TV; sem a API (TV de 2020, outra marca) nada acontece.
    installSamsungVoice(samsungVoiceApi(), {
      isPlayer: () => this.core.snapshot().screen === 'player',
      canSearch: () => this.canStartVoiceSearch(),
      authorize: action => withVoiceNotice(this.store, this.modal, action),
      run: (cmd, text) => { routeVoiceCommand(cmd, {
        openSearch: (q) => this.openVoiceSearch(q),
        playerState: () => this.playback.state,
        togglePause: () => this.playback.togglePause(),
        seekBy: ms => this.playback.seekBy(ms),
      }, text); },
    });
    // Android (casco web): a tecla de voz/busca do controle chega por aqui (a Samsung usa a API acima).
    (window as unknown as { __tnVoiceKey?: () => boolean }).__tnVoiceKey = () => this.openVoiceSearch();
    window.addEventListener('keydown', (e) => this.onKeyDown(e));
    window.addEventListener('pointerdown', () => { this.lastInteraction = performance.now(); }, { passive: true });
    window.addEventListener('resize', () => this.fit());
    // the computer shell asks before using letters as shortcuts (search, catalog and dialogs take them)
    (window as unknown as { __tnTextExpected?: () => boolean }).__tnTextExpected = () =>
      this.modal.open || !!(this.screen as { typeChar?: unknown } | null)?.typeChar;
    (window as unknown as { __tnDialogOpen?: () => boolean }).__tnDialogOpen = () => this.modal.open;
    // mouse / ponteiro (PC e controle com ponteiro da Samsung): clique direito = voltar
    window.addEventListener(
      'mousemove',
      () => {
        this.lastInteraction = performance.now();
        if (!this.pointerOn) {
          this.pointerOn = true;
          document.body.classList.add('pointer');
        }
      },
      { passive: true },
    );
    window.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      this.pressBack();
    });
    // segurança dos dados: grava a posição ao sair/esconder e suspende o player (sem conexão oculto)
    const flush = () => this.playback.saveProgress(true);
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        flush();
        this.recorder?.stopForAccessChange();
        this.playback.suspendForBackground();
        this.hiddenAt = Date.now();
      } else {
        this.fit();
        this.playback.resumeFromBackground();
        this.reopenIfLong();
      }
    });
    window.addEventListener('pagehide', flush);
    window.addEventListener('beforeunload', flush);
    this.fit();
    // a TV pode terminar de montar a janela depois do primeiro quadro sem mandar `resize`: confere de novo
    window.addEventListener('load', () => this.fit());
    for (const ms of [0, 250, 1000, 3000]) setTimeout(() => this.fit(), ms);
    this.stage.appendChild(this.statusEl);
    this.stage.appendChild(this.entryIndicator);
    registerTizenKeys();
    this.relay = new TvRelay(this.relayUrl, message => { void this.receiveRelay(message).catch(() => {}); });
    this.refresh();
    watchdog.stage(tr('boot.catalog_stage'));

    // cache offline primeiro; depois atualiza o que faltar ou estiver vencido
    const loadCatalog = () => {
    if (thin) {
      // catálogo no SQLite nativo: redesenha a tela montada sem recriar o DOM (sem IndexedDB, wasm ou Workers)
      (window as unknown as { __tnThinChanged?: () => void }).__tnThinChanged = () => { this.userRev++; this.reconcileAltServers(); this.followNativeIds(); this.refresh(); this.epg.maintainNative(); };
      (window as unknown as { __tnThinSourceStatus?: (phase: string, sourceId: string, message: string, code?: string) => void }).__tnThinSourceStatus = (phase, sourceId, message, code) => {
        if (!sourceId) return;
        const d = message ? diagnosticKey(this.core.raw, message) : null;
        const errText = d && d !== 'unknown' ? message : (code || message || '');
        const p = thinSourcePhase(phase);
        this.onStatus({ phase: p, sourceId, message: errText });
        if (p === 'download' || p === 'idle') this.refresh();
      };
      (window as unknown as { __tnThinEpgFailed?: (message: string) => void }).__tnThinEpgFailed = (message) => { this.toast(message); this.refresh(); };
      (window as unknown as { __tnThinAccessChanged?: (profile: string) => void }).__tnThinAccessChanged = (profile) => {
        this.dropHomeLinkForProfile(profile);
        this.playback.checkAccess();
        this.userRev++;
        this.refresh();
      };
      (window as unknown as { __tnHomeLink?: () => void }).__tnHomeLink = () => { void this.handleHomeLink(); };
      this.reconcileAltServers();
      this.followNativeIds();
      this.syncAltServersToCore(this.prefs().altServers);
      // inicia o CastContext fora do caminho de abrir vídeo (assíncrono no lado nativo)
      if (this.cast.supported()) setTimeout(() => this.cast.getState(), 0);
      this.bootCatalogReady = true;
      this.bootReady = true;
      this.refresh();
      console.info('[thin] catálogo pronto na página');
      thinMark('catalog_ready');
      this.epg.maintainNative();
      setInterval(() => this.epg.maintainNative(), 60_000);
      finishBootOverlay();
      offerAfterProfile();
      return;
    }
    if (isTizen()) {
      window.addEventListener('appcontrol', () => this.handleTizenAppControl());
    }
    const cacheStart = bootTime();
    setBootStage({ id: 'catalog', label: 'boot.catalog', status: 'running', percent: 0 });
    for (const [id, label] of [['live', 'boot.live'], ['vod', 'boot.movies'], ['series', 'boot.series']]) setBootStage({ id: 'catalog.' + id, label, status: 'running', percent: 0 });
    setBootStage({ id: 'ratings', label: 'boot.ratings', status: 'running', percent: 0 });
    const imdbStart = bootTime();
    const ratings = this.imdb.restore((done, total) => setBootStage({ id: 'ratings', label: 'boot.ratings', status: 'running', percent: total ? 100 * done / total : 0, activity: done })).then(async n => {
      bootMeasure('restaurar IMDb', imdbStart);
      await this.tmdb.restoreMetadataCache();
      setBootStage({ id: 'ratings', label: 'boot.ratings', status: 'done', percent: 100 });
      if (n > 0) this.refresh();
    });
    void ratings.then(() => this.loader.loadAllFromCache(sources, true, (stage, done, total) => {
      setBootStage({ id: 'catalog', label: stage === 'search' ? 'boot.search_stage' : 'boot.catalog_stage', status: 'running', percent: total ? 100 * done / total : 0 });
      if (stage === 'catalog' && done > 0) this.refresh();
    })).then(async () => {
      await new Promise<void>(resolve => setTimeout(resolve, 0));
      setBootStage({ id: 'catalog', label: 'boot.catalog', status: 'done', percent: 100 });
      for (const [id, label] of [['live', 'boot.live'], ['vod', 'boot.movies'], ['series', 'boot.series']]) setBootStage({ id: 'catalog.' + id, label, status: 'done', percent: 100 });
      bootMeasure('cache e índices', cacheStart);
      this.persistUser();
      this.bootCatalogReady = true;
      this.loader.scheduleHomeWrite();
      this.refresh();
      finishBootOverlay();
      offerAfterProfile();
      await new Promise<void>(resolve => setTimeout(resolve, 0));
      await ratings;
      await new Promise<void>(resolve => setTimeout(resolve, 0));
      const epgStart = bootTime();
      setBootStage({ id: 'epg', label: 'boot.epg', status: 'running', percent: 0 });
      await this.epg.loadCachedAll().catch(() => undefined);
      bootMeasure('restaurar EPG', epgStart);
      this.refresh();
      await new Promise<void>(resolve => setTimeout(resolve, 0));
      const cacheWrite = this.loader.persistPendingParsed(sources).catch(() => undefined);
      await this.epg.autoRefreshDue(false).catch(() => undefined);
      bootMeasure('EPG automático', epgStart);
      setBootStage({ id: 'epg', label: 'boot.epg', status: 'done', percent: 100 });
      this.refresh();
      await cacheWrite;
      this.bootReady = true;
      this.autoRefresh(sources);
      // só no `npm run dev`: o Vite troca `import.meta.env.DEV` por `false` e remove este bloco do build
      if (import.meta.env.DEV && isDevBrowser() && sources.length === 0) {
        void import('../core/devbootstrap').then((m) =>
          m.devBootstrap({
            loader: this.loader,
            tmdb: this.tmdb,
            addSource: (src) => this.dispatch({ type: 'add_source', source: src }),
            hasSources: () => this.core.snapshot().sources.length > 0,
          }),
        );
      } else if (__TN_TEST__ && sources.length === 0) {
        // build de teste (`npm run teste:tv`): já abre com a playlist do PC e a chave do TMDb
        if (__TN_TEST__.tmdbKey) this.tmdb.setKey(__TN_TEST__.tmdbKey);
        if (__TN_TEST__.playlistUrl)
          this.dispatch({
            type: 'add_source',
            source: { id: 'stest', name: 'Playlist de teste', kind: 'm3u_url', url: __TN_TEST__.playlistUrl, username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN },
          });
      }
    }).catch((error) => {
      setBootStage({ id: 'catalog', label: 'boot.catalog', status: 'error', percent: 0 });
      for (const [id, label] of [['live', 'boot.live'], ['vod', 'boot.movies'], ['series', 'boot.series']]) setBootStage({ id: 'catalog.' + id, label, status: 'error', percent: 0 });
      console.error('Falha ao restaurar cache:', error);
      this.bootCatalogReady = true;
      this.refresh();
      finishBootOverlay();
      this.bootReady = true;
      this.autoRefresh(sources);
    });
    };
    let catalogStarted = false;
    const beginCatalog = () => { if (!catalogStarted) { catalogStarted = true; loadCatalog(); } };
    requestAnimationFrame(() => { bootMeasure('primeiro desenho', bootStart()); window.setTimeout(beginCatalog, 0); });
    // requestAnimationFrame pode parar quando o aplicativo está oculto.
    window.setTimeout(beginCatalog, 100);
    setInterval(() => this.tick(), 500);
    setInterval(() => { void this.pollScheduledRecordings(); }, 15_000);
    // casco fino: as fontes são do núcleo nativo; a página não importa nada sozinha
    if (!isThinShell()) setInterval(() => {
      this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
      if (this.epg.shortGuideDue()) void this.epg.autoRefreshDue(false).catch(() => {});
    }, 15 * 60_000);
  }

  private dnsParamNow(): string {
    const p = this.prefs();
    return dnsParam(p.dnsMode, p.dnsCustom);
  }

  /** Ao iniciar: oferece reabrir o último canal assistido. */
  private offerLastLive(): void {
    const snap = this.core.snapshot();
    if (this.modal.open || !this.prefs().reopenLastLive || snap.screen !== 'home' || snap.sources.length === 0) return;
    const l = this.resume.lastLive();
    if (!l || !this.core.item(l.id)) return;
    // reabrir não destrói nada: botão de ação, com o foco ainda em "Cancelar" para não abrir conexão sem querer
    this.modal.confirm(tr('resume.reopen_live', l.name), () => this.playItem(l.id), tr('resume.open'), false, tr('common.cancel'), undefined, false);
  }

  private immersive = false;

  private fitKey = '';
  private modalRepositioned = false;

  /** Escala o palco para a janela; só refaz se o tamanho mudou (barato para chamar no `tick`). */
  private fit(): void {
    const de = document.documentElement;
    // no celular a janela é a medida: em pé ela é estreita demais para os pisos de TV de `viewportSize`
    const v = isTouchUi() && window.innerWidth ? { w: window.innerWidth, h: window.innerHeight } : viewportSize(
      { w: window.innerWidth, h: window.innerHeight },
      { w: de.clientWidth, h: de.clientHeight },
      { w: window.screen?.width ?? 0, h: window.screen?.height ?? 0 },
    );
    const key = v.w + 'x' + v.h;
    if (key === this.fitKey) {
      if (this.modalRepositioned) {
        this.modal?.repositionForViewport(0);
        this.modalRepositioned = false;
      }
      return;
    }
    const a = document.activeElement as HTMLElement | null;
    const typing = !!a && (a.tagName === 'INPUT' || a.tagName === 'TEXTAREA' || a.isContentEditable);
    if (shouldKeepStageForKeyboard(this.fitSize, v, typing, isDesktopUi(), isFluidUi())) {
      if (isTouchUi()) {
        this.modal?.repositionForViewport(v.h);
        this.modalRepositioned = true;
      }
      return;
    }
    this.modal?.repositionForViewport(0);
    this.modalRepositioned = false;
    this.fitKey = key;
    this.fitSize = v;
    const wasMobile = isMobileUi();
    applyStage(this.stage, v.w, v.h);
    if (isFluidUi() && typing) this.modal?.keepFocusVisible();
    // computador e celular: o vídeo em tela cheia acompanha a janela
    if (isFluidUi() && this.playback && this.core.snapshot().screen === 'player') this.playback.setRect(FULLSCREEN);
    else this.playback?.refitRect();
    // as listas escolhem as medidas ao serem criadas: girar um tablet para dentro ou fora do arranjo de celular remonta a tela
    if (wasMobile !== isMobileUi() && this.screen && this.screenKey !== 'player') {
      if (this.screen instanceof OnboardingScreen) {
        this.screen.refresh();
      } else {
        this.screenKey = '';
        this.refresh();
      }
    }
  }
  private fitSize: { w: number; h: number } | null = null;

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
    if (isThinShell()) return;
    // "ao abrir": a lista é revalidada logo depois do boot (a 304 não baixa nada), sem esperar o minuto de folga
    const openFetched = this.store.load<Record<string, number>>('fetched', {});
    const openPending = enabledOnly(sources, this.core.raw).some(s => s.refresh_hours === REFRESH_ON_OPEN && (openFetched[s.id] ?? 0) * 1000 < this.openedAt);
    const delay = autoRefreshDelay(this.bootClock, performance.now(), this.bootReady, this.imdb.state.running || this.tmdb.state.running || this.maintenanceRunning || this.exec.isLoading(), openPending ? 3000 : 60_000);
    if (delay > 0) {
      if (this.autoRefreshTimer) clearTimeout(this.autoRefreshTimer);
      this.autoRefreshTimer = window.setTimeout(() => {
        this.autoRefreshTimer = undefined;
        this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
      }, delay);
      return;
    }
    if (this.autoRefreshTimer) { clearTimeout(this.autoRefreshTimer); this.autoRefreshTimer = undefined; }
    const refreshStart = bootTime();
    const fetched = this.store.load<Record<string, number>>('fetched', {});
    const playing = (this.recorder?.isBlockingPlayback() ?? false) || this.core.snapshot().screen === 'player' || ['loading', 'buffering', 'playing', 'paused'].includes(this.playback?.state ?? 'idle');
    const activity = playing ? (this.playback?.live === false ? 'vod' : 'live') : 'menu';
    const buffering = playing && !['playing', 'paused'].includes(this.playback?.state ?? 'idle');
    const idleMs = Math.max(0, performance.now() - this.lastInteraction);
    const attempts = this.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
    let retryIdle = false;
    let nextCheckMs = 15 * 60_000;
    const now = Date.now();
    const dueSources: SourceRecord[] = [];
    for (const record of enabledOnly(sources, this.core.raw)) { // desligada: sem agenda e sem conexão
      // "ao abrir" vale uma vez por sessão: depois de atualizada nesta abertura, a fonte fica sem agenda
      const source = { ...record, refresh_hours: effectiveRefreshHours(record.refresh_hours, fetched[record.id], this.openedAt) };
      const last = fetched[source.id];
      const lastMs = last === undefined ? undefined : last * 1000;
      const worker = isTizen() && typeof Worker !== 'undefined' && source.kind === 'm3u_url';
      nextCheckMs = nextMaintenanceCheck(nextCheckMs, now, lastMs, source.refresh_hours ?? 24, worker);
      const due = this.core.raw.refresh_in_window?.(source.refresh_hours, lastMs, Date.now(), activity, idleMs, buffering, false, worker)
        ?? this.core.raw.refresh_due?.(source.refresh_hours, lastMs, Date.now(), playing) ?? false;
      if (activity === 'vod' && buffering && worker && this.core.raw.refresh_due?.(source.refresh_hours, lastMs, now, false)) nextCheckMs = Math.min(nextCheckMs, 5000);
      const attempt = attempts[source.id];
      const retry = this.core.raw.refresh_retry_due?.(source.refresh_hours, attempt?.last, attempt?.failures ?? 0, Date.now()) ?? false;
      if (due && retry) dueSources.push(source);
      else if (activity === 'menu' && retry && idleMs < 180_000 && this.core.raw.refresh_due?.(source.refresh_hours, lastMs, Date.now(), false)) retryIdle = true;
    }
    const meta = this.imdb.meta;
    const worker = isTizen() && typeof Worker !== 'undefined';
    if (meta.auto && meta.updatedAt > 0) {
      nextCheckMs = nextMaintenanceCheck(nextCheckMs, now, (meta.checkedAt || meta.updatedAt) * 1000, 24, worker);
    }
    const notesAttempt = this.store.load<{ last: number; failures: number }>('imdb_attempt', { last: 0, failures: 0 });
    const notesRetry = this.core.raw.refresh_retry_due?.(24, notesAttempt.last || undefined, notesAttempt.failures, now) ?? false;
    const notesDue = notesRetry && (this.core.raw.maintenance_notes_due?.(meta.auto, this.imdb.hasResume() ? 0 : meta.updatedAt * 1000, this.imdb.hasResume() ? 0 : meta.checkedAt * 1000, Date.now(), activity, idleMs, buffering, false, worker) ?? false);
    if (activity === 'menu' && idleMs < 180_000 && this.core.raw.maintenance_notes_due?.(meta.auto, meta.updatedAt * 1000, meta.checkedAt * 1000, Date.now(), activity, 180_000, false, false, worker)) retryIdle = true;
    if (meta.auto && this.imdb.hasResume() && activity === 'menu' && idleMs < 180_000) retryIdle = true;
    // itens novos ainda sem conferência (marca vencida ou playlist mudou): volta quando o menu ficar ocioso
    if ((meta.auto || this.tmdb.meta.auto) && !this.maintenanceFresh() && activity === 'menu' && idleMs < 180_000) retryIdle = true;
    if (this.tmdb.meta.auto && this.tmdb.hasResume() && activity === 'menu' && idleMs < 180_000) retryIdle = true;
    // Casamento de títulos e conferência de capas só rodam quando a playlist mudou (ou a marca venceu).
    const queueDue = (!this.maintenanceFresh() || this.imdb.hasResume()) && notesRetry && (this.core.raw.maintenance_notes_due?.(meta.auto, 0, 0, now, activity, idleMs, buffering, false, worker) ?? false);
    if (dueSources.length || notesDue || queueDue || (this.tmdb.meta.auto && this.tmdb.hasResume() && activity === 'menu' && idleMs >= 180_000)) void this.runMaintenance(dueSources, notesDue, queueDue);
    if (retryIdle) nextCheckMs = Math.min(nextCheckMs, Math.max(1000, 180_000 - idleMs));
    this.autoRefreshTimer = window.setTimeout(() => {
      this.autoRefreshTimer = undefined;
      this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
    }, Math.max(1000, nextCheckMs));
    bootMeasure('agendar autoRefresh', refreshStart);
  }

  private async runMaintenance(sources: SourceRecord[], notesDue: boolean, queueDue: boolean): Promise<void> {
    if (this.maintenanceRunning) return;
    this.maintenanceRunning = true;
    this.maint.begin();
    try {
      for (const source of sources) await this.exec.fetchSource(source, false);
      while (this.exec.isLoading() || this.imdb.state.running || this.tmdb.state.running) await new Promise(resolve => setTimeout(resolve, 1000));
      const resume = this.tmdb.hasResume() || this.imdb.hasResume();
      if ((notesDue || queueDue) && this.imdb.meta.auto) {
        this.maint.evaluate('tmdb');
        if (await this.tmdb.startBeforeImdb()) return;
      }
      const imdbCalled = (notesDue || queueDue) && this.imdb.meta.auto;
      const startingNotes = imdbCalled && this.imdb.autoCheck(this.tmdb.canUseImdbFallback(), this.tmdb.hasKey() && this.tmdb.meta.auto ? 25 : 0);
      if (imdbCalled) this.maint.evaluate('imdb');
      if (!startingNotes && !this.imdb.state.running && this.core.snapshot().screen !== 'player' && !this.exec.isLoading() && (!this.maint.fresh() || resume)) {
        this.maint.evaluate('tmdb');
        this.tmdb.autoCheck();
      }
    } catch {
      // Uma próxima janela tenta novamente; o último estado válido continua guardado (sem carimbo).
      this.maint.begin();
    } finally {
      this.maintenanceRunning = false;
      // as filas foram medidas e estão vazias (ou a execução terminou limpa): grava a marca da chave do início
      this.maint.settle();
    }
  }

  private readonly maint = ((app: App) => new MaintenanceStamp({
    store: { load: (k, f) => this.store.load(k, f), save: (k, v) => this.store.save(k, v) },
    key: () => this.maintenanceKey(),
    nowSec: () => this.nowSec(),
    ready: () => this.bootCatalogReady,
    get imdb() { return app.imdb; },
    get tmdb() { return app.tmdb; },
  }))(this);

  /** Identidade do que a conferência de capas/casamento de notas depende: playlist, idioma, chave e opções. */
  private maintenanceKey(): string {
    const snap = this.core.snapshot();
    const http = this.store.load<Record<string, { fingerprint?: string }>>('source_http', {});
    const sources = snap.sources.map(s => `${s.id}:${http[s.id]?.fingerprint ?? ''}`).join(',');
    const c = snap.counts;
    return [this.store.load<number>('catalog_rev', 0), `${c.live}/${c.vod}/${c.series}`, sources, getLang(), this.tmdb.keyId(),
      this.tmdb.meta.auto ? 1 : 0, this.tmdb.meta.all ? 1 : 0, this.imdb.meta.auto ? 1 : 0].join('|');
  }

  private maintenanceFresh(): boolean { return this.maint.fresh(); }

  private tick(): void {
    this.fit();
    if (!this.core) return;
    const fx = this.core.dispatch({ type: 'tick', now_ms: Date.now() - this.t0 });
    // A casca usa timestamps persistidos e backoff; ignora apenas agendamentos lógicos do tick.
    if (fx.length) this.exec.execute(fx.filter((e) => e.type !== 'fetch_source'));
    const snap = this.core.snapshot();
    const playerOpen = snap.screen === 'player';
    const recording = this.recorder?.isBlockingPlayback() ?? false;
    const playing = recording || playerOpen || ['loading', 'buffering', 'playing', 'paused'].includes(this.playback?.state ?? 'idle');
    if (playing) {
      this.imdb.interrupt();
      this.tmdb.interrupt();
      this.epg.maintainNative();
    }
    if (playing) this.announcements?.abort();
    else this.pollAnnouncements(snap);
    if (!playing && this.wasWatching) {
      this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
      this.epg.maintainNative();
    }
    if (!playing && this.deferredLists.size) this.resumeDeferredLists();
    this.wasWatching = playing;
    if (playerOpen) {
      this.wishlist?.dismiss();
    } else {
      if (this.wasPlaying) {
        void this.epg?.autoRefreshDue(false).catch(() => {});
      }
      this.wishlist?.poll(false);
    }
    this.wasPlaying = playerOpen;
    if (snap.entry !== null || this.lastEntry) {
      this.lastEntry = snap.entry !== null;
      this.refresh();
    }
  }
  private lastEntry = false;

  /** Fora da reprodução: busca os avisos (uma vez por dia) e mostra o importante ainda não visto. */
  private pollAnnouncements(snap: Snapshot): void {
    if (!this.announcements || !this.bootCatalogReady || Date.now() < this.newsAt) return;
    this.newsAt = Date.now() + 5000;
    void this.announcements.check().then(changed => { if (changed && this.screen instanceof SettingsScreen) this.screen.refresh(); });
    if (this.modal.open || snap.screen === 'onboarding') return;
    const profiles = JSON.parse(this.core.raw.profiles()) as { auth_pending?: boolean };
    const next = profiles.auth_pending ? undefined : this.announcements.unseen('important')[0];
    if (next) showAnnouncement(this.modal, next, () => this.announcements.markSeen([next.id]));
  }
  private altOffers = new AltOfferGate();
  sourceRemoved(id: string): void { this.altOffers.forget(id); }

  /**
   * Playlist não recarregou: aviso sugerindo servidor alternativo (uma vez por fonte até a próxima falha
   * depois de um sucesso). OK (padrão) abre a edição da fonte já no campo do servidor alternativo.
   * O texto usa só o diagnóstico/erro já sem credenciais.
   */
  private offerAltServer(id: string, sanitized: string, raw: string): void {
    const source = this.core.snapshot().sources.find((s) => s.id === id);
    if (!source) return;
    const busy = this.core.snapshot().screen === 'player' || this.core.snapshot().screen === 'onboarding' || this.modal.open;
    const diagnosis = resolveSourceDiagnosis(this.core.raw, raw);
    const online = typeof navigator === 'undefined' || navigator.onLine !== false;
    if (!this.altOffers.failed(id, isListEnabled(this.core.raw, id), busy, diagnosis, online)) return;
    const hasAlt = !!this.prefs().altServers?.[id];
    const reason = diagnosis && diagnosis !== 'unknown' ? tr('diagnosis.' + diagnosis) : sourceErrorText(sanitized);
    this.modal.confirm(tr(hasAlt ? 'altoffer.have' : 'altoffer.none', source.name, reason), () => {
      this.go('settings');
      const screen = this.screen;
      if (screen instanceof SettingsScreen) screen.editSource(id, 'alt');
    }, tr('common.ok'), true, tr('altoffer.later'));
  }
  private wasPlaying = false;
  private wasWatching = false;
  private manualRefreshes = new Set<string>();

  private onStatus(e: StatusEvent): void {
    const src = this.core.snapshot().sources.find((s) => s.id === e.sourceId)?.name ?? e.message;
    let text = '';
    const taskId = 'source:' + (e.sourceId || 'global');
    const known = !!e.total && (e.loaded ?? 0) <= e.total;
    const percent = this.stagePercent.next(taskId, `${e.phase} ${e.message}`, known ? (e.loaded ?? 0) * 100 / e.total! : undefined);
    if (e.phase === 'download') {
      const amount = percent !== undefined ? ` ${percent}%` : e.loaded ? ` ${(e.loaded / 1048576).toFixed(1)} MB` : '';
      text = tr('status.downloading', src) + amount;
    } else if (e.phase === 'parse') text = tr('status.parsing', src);
    else if (e.phase === 'epg') text = tr('status.epg');
    else if (e.phase === 'idle') {
      text = '';
      if (e.sourceId) this.manualRefreshes?.delete(e.sourceId);
      if (this.screen instanceof OnboardingScreen) this.screen.onLoadIdle(e.sourceId);
    }
    else if (e.phase === 'done' && e.sourceId?.startsWith('epg:')) {
      // Guia (EPG): já foi publicado e recasado pelo gerenciador; nada de registro de lista, erro de lista nem novo recasamento.
      text = '';
      this.persistUser();
      this.toast(tr('status.done', src));
      this.refresh();
    } else if (e.phase === 'done') {
      text = '';
      this.persistUser();
      if (e.sourceId) {
        const f = this.store.load<Record<string, number>>('fetched', {});
        const first = !(e.sourceId in f);
        const manual = this.manualRefreshes?.delete(e.sourceId) ?? false;
        const thin = isThinShell();
        f[e.sourceId] = this.nowSec();
        this.store.save('fetched', f);
        const errors = this.store.load<Record<string, string>>('source_errors', {});
        delete errors[e.sourceId];
        this.store.save('source_errors', errors);
        this.altOffers.ok(e.sourceId);
        if (e.diff) {
          // playlist realmente mudou: a conferência de capas/casamento volta a valer
          if (e.diff.added.some(n => n > 0) || e.diff.removed.some(n => n > 0)) this.store.save('catalog_rev', this.store.load<number>('catalog_rev', 0) + 1);
          const results = this.store.load<Record<string, { added: number; removed: number }>>('source_results', {});
          results[e.sourceId] = { added: e.diff.added.reduce((a, b) => a + b, 0), removed: e.diff.removed.reduce((a, b) => a + b, 0) };
          this.store.save('source_results', results);
          if (!thin || first || manual) this.toast(tr('source.updated', src, e.diff.added[1], e.diff.added[2], e.diff.added[0]));
        } else if (!thin || first || manual) this.toast(tr('status.done', src));
        // No casco fino o núcleo nativo já atualiza o casamento do EPG ao gravar a fonte.
        if (!thin) void this.epg?.rematch().catch(() => {});
      }
      this.refresh();
    } else if (e.phase === 'error') {
      text = '';
      if (e.sourceId) {
        this.manualRefreshes?.delete(e.sourceId);
        const errors = this.store.load<Record<string, string>>('source_errors', {});
        errors[e.sourceId] = this.core.raw.sanitize_source_error?.(e.message) ?? e.message;
        this.store.save('source_errors', errors);
        this.offerAltServer(e.sourceId, errors[e.sourceId], e.message);
        this.refresh();
      }
    }
    if (text) this.backgroundStages.begin(taskId, text, percent);
    else { this.backgroundStages.end(taskId); this.stagePercent.end(taskId); }
  }

  /** O trabalho de notas do IMDb mudou: redesenha a tela de configurações/listas ao terminar. */
  private onImdbChange(): void {
    const s = this.imdb.state;
    if (s.running) {
      const percent = this.stagePercent.next('imdb', s.mode, s.fraction * 100)!;
      this.backgroundStages.begin('imdb', tr('loading.imdb', percent), percent);
    } else { this.backgroundStages.end('imdb'); this.stagePercent.end('imdb'); }
    const justFinished = this.lastImdbRunning && !s.running;
    if (s.running && !this.lastImdbRunning) {
      this.autoImdbRunning = true;
      const previous = this.store.load<{ last: number; failures: number }>('imdb_attempt', { last: 0, failures: 0 });
      this.autoImdbPrevious = previous;
      this.store.save('imdb_attempt', { last: Date.now(), failures: previous.failures + 1 });
    }
    if (justFinished && this.autoImdbRunning) {
      if (this.autoImdbPrevious) {
        const current = this.store.load('imdb_attempt', this.autoImdbPrevious);
        this.store.save('imdb_attempt', finishImdbAttempt(this.autoImdbPrevious, current, this.imdb.pausedByPlayer(), !s.error && !this.imdb.hasResume(), Date.now()));
      }
      this.autoImdbPrevious = null;
      this.autoImdbRunning = false;
    }
    if (justFinished) { this.userRev++; this.refresh(); }
    this.lastImdbRunning = s.running;
    if (!s.running && this.imdb.meta.auto && this.imdb.hasResume()) this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
    if (s.running) (this.screen as unknown as { onImdb?: () => void } | null)?.onImdb?.();
    else if (!s.error) this.refresh();
    // terminou sem erro (nem cancelamento): confere pelas capas o que ficou incerto
    if (justFinished && !s.error && !this.imdb.hasResume()) this.tmdb.schedule();
  }

  /** A conferência pelas capas mudou: progresso na tela de configurações; ao terminar, redesenha as listas. */
  private onTmdbChange(): void {
    const s = this.tmdb.state;
    if (s.running) {
      const label = s.phase === 'ratings' ? tr('tmdb.running_ratings') : tr('tmdb.running_checking', s.done, s.total);
      this.backgroundStages.begin('tmdb', label, this.stagePercent.next('tmdb', s.phase, s.phase === 'checking' && s.total ? s.done * 100 / s.total : undefined));
    } else { this.backgroundStages.end('tmdb'); this.stagePercent.end('tmdb'); }
    if (!s.running && this.tmdb.meta.auto && this.tmdb.hasResume()) this.autoRefresh(this.store.load<SourceRecord[]>('sources', []));
    if (s.running) (this.screen as unknown as { onTmdb?: () => void } | null)?.onTmdb?.();
    else if (this.lastTmdbRunning) { this.refresh(); this.autoRefresh(this.store.load<SourceRecord[]>('sources', [])); }
    this.lastTmdbRunning = s.running;
  }

  private lastTmdbRunning = false;

  private lastImdbRunning = false;
  private autoImdbRunning = false;
  private autoImdbPrevious: { last: number; failures: number } | null = null;

  // ----------------------------------------------------------------------- Ctx

  snap(): Snapshot {
    return this.core.snapshot();
  }

  dispatch(action: Record<string, unknown>): void {
    let fx;
    try {
      if (this.localRecordingOpen && action.type === 'key' && action.key === 'back') {
        this.localRecordingOpen = false;
        this.refresh();
        return;
      }
      if (action.type === 'key' && typeof action.key === 'string' && /^[0-9]$/.test(action.key)) {
        this.tick();
        if (this.entryTimer) clearTimeout(this.entryTimer);
        this.entryTimer = setTimeout(() => this.tick(), 1500);
      }
      if (action.type === 'refresh_source' && typeof action.id === 'string') {
        (this.manualRefreshes ??= new Set()).add(action.id);
      } else if (action.type === 'add_source' && action.source && typeof (action.source as { id?: unknown }).id === 'string') {
        (this.manualRefreshes ??= new Set()).add((action.source as { id: string }).id);
      }
      fx = this.core.dispatch(action);
    } catch (e) {
      this.toast(String(e instanceof Error ? e.message : e));
      return;
    }
    this.executeUnlessRecording(action, fx);
    this.refresh();
  }

  /** Before a video or a recording connects: every download in the background lets go of the provider first. */
  private holdForConnection(): Promise<void> | undefined {
    this.epg.holdForPlayback();
    return this.loader.interruptForPlayback();
  }

  private resumeDeferredLists(): void {
    const pending = Array.from(this.deferredLists);
    this.deferredLists.clear();
    const saved = this.store.load<SourceRecord[]>('sources', []);
    for (const [id, manual] of pending) {
      const source = saved.find(item => item.id === id);
      if (manual) this.dispatch({ type: 'refresh_source', id });
      else if (source) void this.exec.fetchSource(source, false);
    }
  }

  /** Durante a gravação sem assistir nenhuma lista é baixada: o pedido fica para quando ela terminar. */
  private executeUnlessRecording(action: Record<string, unknown>, fx: Effect[]): void {
    if (!(this.recorder?.isBlockingPlayback() ?? false)) { this.exec.execute(fx); return; }
    if (action.type === 'refresh_source' || action.type === 'add_source') this.toast(tr('update.deferred'));
    this.exec.execute(fx.filter((effect) => {
      if (effect.type !== 'fetch_source') return true;
      this.deferredLists.set((effect as unknown as { source: { id: string } }).source.id, true);
      return false;
    }));
  }

  applyEffects(effects: Effect[]): void {
    this.exec.execute(effects);
    if (isThinShell()) this.reconcileAltServers();
    this.refresh();
  }

  editSource(id: string): void {
    if (!this.core.raw.sensitive_allowed()) {
      let child = false;
      try {
        const st = JSON.parse(this.core.raw.profiles()) as { active: string; profiles: { id: string; child?: boolean }[] };
        child = !!st.profiles.find(p => p.id === st.active)?.child;
      } catch {
        child = false;
      }
      if (child) {
        this.toast(tr('profile.child_pin_required'));
        return;
      }
      this.modal.pin(tr('set.pin_unlock'), (pin) => {
        if (!this.unlockPin(pin)) return tr('set.pin_wrong');
        window.setTimeout(() => new SettingsScreen(this).editSource(id), 0);
      }, 4, 8);
      return;
    }
    new SettingsScreen(this).editSource(id);
  }

  private settingsSection?: string;

  go(route: Route, section?: string): void {
    if (route === 'settings' && !this.core.raw.sensitive_allowed()) {
      this.modal.pin(tr('set.pin_unlock'), pin => {
        const ok = this.unlockPin(pin);
        if (!ok) return tr('set.pin_wrong');
        this.go(route, section);
      }, 4, 8);
      return;
    }
    this.settingsSection = section;
    const generation = ++this.navigationGeneration;
    this.detailPending = false;
    this.navigationOverlay?.remove();
    this.navigationOverlay = null;
    this.closeOverlay();
    if (['movies', 'series', 'search', 'guide', 'watched', 'favorites', 'continue'].includes(route) && this.screenKey !== route) {
      const catalog = route === 'movies' || route === 'series';
      const label = catalog ? tr('loading.' + route) : tr('loading.route', tr('nav.' + route));
      const overlay = h('div', { class: catalog ? 'navigation-loading' : 'splash boot-overlay' }, loadingIndicator(label, catalog));
      this.navigationOverlay = overlay;
      this.stage.appendChild(overlay);
      requestAnimationFrame(() => window.setTimeout(() => {
        if (generation !== this.navigationGeneration) return;
        this.navigateTo(route);
        overlay.classList.add('finished');
        window.setTimeout(() => overlay.remove(), 200);
        if (this.navigationOverlay === overlay) this.navigationOverlay = null;
      }, 0));
      return;
    }
    this.navigateTo(route);
  }

  private voiceAuthPending(): boolean {
    try {
      return Boolean((JSON.parse(this.core.raw.profiles()) as { auth_pending?: boolean }).auth_pending);
    } catch {
      return false;
    }
  }

  private voiceSensitiveAllowed(): boolean {
    return this.core.raw.sensitive_allowed ? this.core.raw.sensitive_allowed() : true;
  }

  private canStartVoiceSearch(): boolean {
    if (this.core.snapshot().screen === 'player' || this.voiceAuthPending()) return false;
    const screen = this.core.snapshot().screen;
    const target = focusedVoiceField();
    if (target) return !((this.modal.open || screen === 'settings') && !this.voiceSensitiveAllowed());
    if (this.modal.open) return false;
    if (screen === 'settings' && !this.voiceSensitiveAllowed()) return false;
    return true;
  }

  private deliverVoice(text: string, preferred?: EditableVoiceField | null): boolean {
    const sc = this.screen as (Screen & { setVoiceQuery?: (q: string) => void }) | null;
    return deliverVoiceText(text, {
      isPlayer: () => this.core.snapshot().screen === 'player',
      isAuthPending: () => this.voiceAuthPending(),
      isModalOpen: () => this.modal.open,
      isSettings: () => this.core.snapshot().screen === 'settings',
      sensitiveAllowed: () => this.voiceSensitiveAllowed(),
      focusedField: () => (preferred && isEditableVoiceField(preferred) ? preferred : null) ?? focusedVoiceField(),
      onSearchScreen: () => this.screenKey === 'search' && typeof sc?.setVoiceQuery === 'function',
      setSearchScreenQuery: (q) => sc?.setVoiceQuery?.(q),
      openSearchWithQuery: (q) => {
        this.pendingVoiceQuery = q;
        this.voiceGeneration = this.navigationGeneration + 1;
        this.go('search');
      },
    });
  }

  /** Abre a Busca (com termo já falado, no campo em foco, ou ouvindo onde há microfone). */
  openVoiceSearch(query?: string): boolean {
    if (query !== undefined) return this.deliverVoice(query);
    if (!this.canStartVoiceSearch()) return false;
    const target = focusedVoiceField();
    if (target) {
      if (!voiceSupported()) return false;
      withVoiceNotice(this.store, this.modal, () => {
        void dictate(getLang()).then((r) => {
          if (r.status === 'ok') this.deliverVoice(r.text, target);
          else if (r.status === 'denied') this.toast(tr('voice.denied'));
          else if (r.status === 'unavailable') this.toast(tr('voice.unavailable'));
          else if (r.status === 'error') this.toast(tr('voice.error'));
        });
      });
      return true;
    }
    const sc = this.screen as (Screen & { speak?: () => void }) | null;
    if (!voiceSupported()) { this.pendingVoiceQuery = null; this.go('search'); return true; }
    if (this.screenKey === 'search' && sc?.speak) { sc.speak(); return true; }
    // o pedido vale só para a navegação que o criou: outra navegação (ou abertura manual da Busca) o invalida
    this.pendingVoiceQuery = null;
    this.voiceGeneration = this.navigationGeneration + 1;
    this.go('search');
    return true;
  }

  /** A Busca recém-aberta consulta (uma vez) se foi aberta por voz. */
  takeVoiceRequest(): boolean {
    if (this.pendingVoiceQuery !== null) return false;
    const r = this.voiceGeneration === this.navigationGeneration;
    this.voiceGeneration = -1;
    return r;
  }

  /** Termo falado pelo assistente antes de navegar para a Busca. */
  takeVoiceQuery(): string | null {
    if (this.voiceGeneration !== this.navigationGeneration) {
      this.pendingVoiceQuery = null;
      return null;
    }
    const q = this.pendingVoiceQuery;
    if (q === null) return null;
    this.pendingVoiceQuery = null;
    this.voiceGeneration = -1;
    return q;
  }

  /**
   * Chromecast: o núcleo autoriza no lado nativo (mesmo caminho de `playback_request`/`confirm_playback`); aqui só se
   * descreve o item. O URL do stream não é registrado nem mostrado. Quem chama (player/detalhe) recebe `onStarted` quando o
   * casco aceitou, o que já pôs o player local para parar.
   */
  castItem(id: string, startMs = 0, onStarted?: () => void): void {
    if (!this.cast.canCast()) return;
    let req: PlayRequest;
    try { req = this.core.playbackRequest(id); } catch { this.toast(tr('cast.denied')); return; }
    const live = req.live === true;
    const hasHeaders = Object.keys(req.headers ?? {}).length > 0;
    const toHls = (u: string) => this.core.raw?.xtream_live_format?.(u, 'hls');
    if (!castItemEligible(live, req.url, hasHeaders, null, toHls)) {
      this.toast(tr('cast.unavailable'));
      return;
    }
    const item = this.core.item(id);
    // o Chromecast não toca MPEG-TS cru: ao vivo (Xtream) vai em HLS quando o núcleo sabe converter, como no player local
    const base = (live ? toHls(req.url) : undefined) ?? req.url;
    const p = this.prefs();
    const url = altUrlForItem(base, id, { servers: p.altServers ?? {}, hosts: p.srcHosts ?? {} });
    withCastNotice(this.store, this.modal, () => {
      const outcome = this.cast.start({ id, startMs: live ? 0 : startMs, title: item?.name ?? req.name ?? '', image: item?.cover || item?.logo || '', url }, onStarted);
      if (outcome === 'ok') { const name = this.cast.getState().name; if (name) this.toast(tr('cast.to', name)); }
      else if (outcome === 'denied') this.toast(tr('cast.denied'));
      else if (outcome === 'unavailable') this.toast(tr('cast.unavailable'));
      else if (outcome === 'error') this.toast(tr('cast.error'));
    });
  }

  private castNotice(n: CastNotice): void {
    if (n === 'access') this.toast(tr('cast.access'));
    else if (n === 'denied') this.toast(tr('cast.denied'));
    else if (n === 'error') this.toast(tr('cast.error'));
  }

  private navigateTo(route: Route): void {
    if (route === 'recordings' && this.recorder?.isChildProfile()) {
      this.toast(tr('profile.child_pin_required'));
      return;
    }
    this.localRecordingOpen = false;
    this.override = route === 'favorites' || route === 'continue' || route === 'watched' || route === 'recordings' ? route : null;
    if (route === 'settings' && this.screenKey === 'settings') this.screenKey = '';
    this.dispatch({ type: 'navigate', screen: RUST_SCREEN[route] });
    this.lastRust = '';
    this.refresh();
  }

  askRecordingNotice(onAccepted: () => void): void {
    this.modal.confirm(
      tr('rec.notice_title'),
      () => {
        try {
          this.recorder.acceptNotice();
          onAccepted();
        } catch {
          this.toast(tr('profile.child_pin_required'));
        }
      },
      tr('rec.notice_accept'),
      false,
      undefined,
      tr('rec.notice_body'),
    );
  }

  private recordingErrorMessage(reason?: string): string {
    if (reason === 'connection_limit_reached') return tr('rec.err_conn_limit');
    if (reason === 'insufficient_storage' || reason === 'storage_limit_reached' || reason === 'storage_full') return tr('rec.err_space');
    if (reason === 'drm_protected') return tr('rec.err_drm');
    if (reason === 'hls_separate_audio') return tr('rec.err_hls_separate_audio');
    if (reason === 'hls_variant_changed') return tr('rec.err_hls_variant_changed');
    if (reason === 'fmp4_unsupported') return tr('rec.err_fmp4');
    if (reason === 'storage_unavailable') return tr('rec.err_unavailable');
    if (reason === 'recording_already_active') return tr('rec.active_stop_first');
    return tr('rec.failed', reason || 'erro');
  }

  startOrToggleRecording(item: Item, programTitle?: string | null, scheduledEndAt?: number | null): void {
    if (!this.recorder || this.recorder.isChildProfile()) return;
    if (this.recorder.isRecordingChannel(item.id)) {
      void this.recorder.stopRecording('stopped');
      return;
    }
    if (this.recorder.isRecording()) {
      this.toast(tr('rec.active_stop_first'));
      return;
    }
    const rp = this.recorder.prefs();
    if (!rp.notice_accepted) {
      this.askRecordingNotice(() => this.startOrToggleRecording(item, programTitle, scheduledEndAt));
      return;
    }
    if (!rp.enabled) {
      this.toast(tr('rec.enable'));
      return;
    }
    const watchingThis = this.playback.currentId === item.id && this.playback.providerBusy();
    if (watchingThis && this.recorder.backend.supportsLiveTap) {
      void this.recorder
        .startRecording({ item, programTitle, scheduledEndAt, reusingPlayerConn: true })
        .then((r) => {
          this.toast(r.ok ? tr('rec.started') : this.recordingErrorMessage(r.reason));
        });
      return;
    }
    if (!this.recorder.backend.supportsBackground) {
      this.toast(tr('rec.err_unavailable'));
      return;
    }
    const startBg = () => {
      let req: PlayRequest;
      try {
        req = this.core.playbackRequest(item.id);
      } catch {
        this.toast(tr('rec.failed', 'indisponível'));
        return;
      }
      const p = this.prefs();
      const url = altUrlForItem(req.url, item.id, { servers: p.altServers ?? {}, hosts: p.srcHosts ?? {} });
      void this.recorder
        .startRecording({
          item,
          programTitle,
          scheduledEndAt,
          reusingPlayerConn: false,
          playUrl: this.net.playbackUrl(url, req.headers['User-Agent']),
          userAgent: req.headers['User-Agent'] ?? '',
        })
        .then((r) => {
          this.toast(r.ok ? tr('rec.started') : this.recordingErrorMessage(r.reason));
        });
    };
    if (watchingThis && !this.recorder.backend.supportsLiveTap) {
      this.modal.confirm(tr('rec.tizen_no_watch'), startBg, tr('common.ok'), false);
      return;
    }
    if (this.playback.providerBusy() || this.playback.isPreview()) {
      this.modal.confirm(tr('rec.switch_to_record', item.name), startBg, tr('common.ok'), false);
      return;
    }
    startBg();
  }

  scheduleRecording(item: Item, prog: ProgramInfo): void {
    if (!this.recorder || this.recorder.isChildProfile()) return;
    if (!this.recorder.prefs().notice_accepted) {
      this.askRecordingNotice(() => this.scheduleRecording(item, prog));
      return;
    }
    try {
      this.recorder.scheduleProgram(item, prog);
      this.toast(tr('rec.scheduled_ok', prog.t));
    } catch (e) {
      this.toast(this.recordingErrorMessage(e instanceof Error ? e.message : undefined));
    }
  }

  playRecording(rec: RecordingEntry): void {
    if (this.recorder?.isBlockingPlayback()) {
      this.toast(tr('rec.blocked_playback'));
      return;
    }
    if (!rec.file_path) {
      this.toast(tr('rec.err_unavailable'));
      return;
    }
    this.localRecordingOpen = true;
    const title = rec.program_title?.trim() ? `${rec.channel_name} · ${rec.program_title}` : rec.channel_name;
    const uri = rec.file_path.startsWith('file://') ? rec.file_path : 'file://' + rec.file_path;
    void this.playback.playLocalFile(title, uri);
    this.refresh();
  }

  private async pollScheduledRecordings(): Promise<void> {
    if (!this.bootReady || !this.recorder) return;
    await this.recorder.pollScheduled(async (entry) => {
      const item = this.core.item(entry.channel_id);
      if (!item) return;
      const watchingThis = this.playback.currentId === entry.channel_id && this.playback.providerBusy();
      if (watchingThis && this.recorder.backend.supportsLiveTap) {
        const r = await this.recorder.startRecording({
          item,
          programTitle: entry.program_title ?? null,
          scheduledEndAt: entry.scheduled_end_at ?? null,
          reusingPlayerConn: true,
          existingId: entry.id,
        });
        this.toast(r.ok ? tr('rec.started') : this.recordingErrorMessage(r.reason));
        return;
      }
      if (!this.recorder.backend.supportsBackground) {
        this.toast(tr('rec.err_unavailable'));
        return;
      }
      const startScheduledBg = async () => {
        let req: PlayRequest;
        try {
          req = this.core.playbackRequest(item.id);
        } catch {
          this.toast(tr('rec.failed', 'indisponível'));
          return;
        }
        const p = this.prefs();
        const url = altUrlForItem(req.url, item.id, { servers: p.altServers ?? {}, hosts: p.srcHosts ?? {} });
        const r = await this.recorder.startRecording({
          item,
          programTitle: entry.program_title ?? null,
          scheduledEndAt: entry.scheduled_end_at ?? null,
          reusingPlayerConn: false,
          playUrl: this.net.playbackUrl(url, req.headers['User-Agent']),
          userAgent: req.headers['User-Agent'] ?? '',
          existingId: entry.id,
        });
        if (r.ok) {
          this.scheduledPromptedId = null;
          this.toast(tr('rec.started'));
        } else {
          this.scheduledPromptedId = null;
          this.toast(this.recordingErrorMessage(r.reason));
        }
      };
      if (!this.playback.providerBusy() && !this.playback.isPreview()) {
        await startScheduledBg();
        return;
      }
      // Nunca abre 2ª conexão ao provedor: se outro canal está tocando, pergunta antes de parar/trocar.
      if (this.scheduledPromptedId !== entry.id && !this.modal.open) {
        this.scheduledPromptedId = entry.id;
        this.modal.confirm(
          tr('rec.scheduled_prompt', entry.program_title ?? entry.channel_name, entry.channel_name),
          () => { void startScheduledBg(); },
          tr('common.ok'),
          false,
        );
      }
    });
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

  offerUndo(undo: () => void): void {
    this.undoEl?.remove();
    const el = h('div', { class: 'toast undo-toast', text: tr('history.removed_undo') });
    this.stage.appendChild(el);
    this.undoEl = el;
    this.undoAction = undo;
    this.undoScreen = this.screen;
    el.addEventListener('click', () => this.undo());
    window.setTimeout(() => { if (this.undoAction === undo) { this.undoAction = null; this.undoEl?.remove(); this.undoEl = null; this.undoScreen = null; } }, 5000);
  }

  private undo(): void {
    if (this.screen !== this.undoScreen || this.overlay || this.screenKey === 'player') return;
    const action = this.undoAction;
    this.undoAction = null;
    if (!action) return;
    this.undoEl?.remove(); this.undoEl = null; this.undoScreen = null;
    action();
  }

  prefs(): Prefs {
    return loadPrefs(this.store);
  }

  private activeProfileId(): string {
    try { return (JSON.parse(this.core.raw.profiles()) as { active: string }).active; } catch { return ''; }
  }

  savePrefs(p: Partial<Prefs>): void {
    const prev = this.prefs();
    this.store.save('prefs', { ...prev, ...p });
    if (p.altServers) this.syncAltServersToCore(p.altServers, prev.altServers);
  }

  /** Casco fino: as listas mudam no núcleo; a página solta o alternativo que era de outro servidor ou usuário. */
  private reconcileAltServers(): void {
    const kept = reconcileAlt(this.prefs(), this.core.snapshot().sources);
    if (kept) this.savePrefs(kept);
  }

  private syncAltServersToCore(next?: Record<string, string>, prev?: Record<string, string>): void {
    const setAlt = this.core?.raw?.set_alt_server;
    if (!setAlt) return;
    if (prev) for (const k of Object.keys(prev)) if (!(next && k in next)) setAlt(k, '');
    if (next) for (const k of Object.keys(next)) setAlt(k, next[k] ?? '');
  }

  /** Áudio (normalização, equalizador, amplificador) do perfil ativo: mora no núcleo, por perfil. */
  audioPrefs(): AudioPrefs {
    return readCoreAudio(this.core.raw, this.resume.activeProfile());
  }

  setAudio(a: AudioPrefs): void {
    const raw = this.core.raw;
    if (!raw.set_audio_prefs) return;
    try { raw.set_audio_prefs(this.resume.activeProfile(), JSON.stringify(sanitizeAudio(a))); }
    catch { this.toast(tr('profile.child_pin_required')); return; }
    this.persistUser();
    this.playback.applyAudio();
  }

  /** Importa o `prefs.audioByProfile` antigo para o núcleo uma única vez e para de gravá-lo no localStorage. */
  private migrateAudio(thin: boolean): void {
    if (!thin && !this.userWritable) return;
    const raw = this.core.raw;
    try {
      migrateAudioToCore(this.store, raw, () => thin || this.store.save('user', JSON.parse(raw.user_json()) as Record<string, unknown>));
    } catch { /* a cópia antiga fica e a próxima abertura tenta de novo */ }
  }

  setAnonymous(enabled: boolean): void {
    const state = JSON.parse(this.core.raw.profiles()) as { auth_pending: boolean };
    if (state.auth_pending || !this.core.raw.set_anonymous || !this.core.raw.anonymous) return;
    this.core.raw.set_anonymous(enabled);
    this.resume.setAnonymous(enabled);
    document.body.classList.toggle('anonymous', enabled);
    if (isThinShell()) this.core.raw.home_refresh?.();
    else this.syncSmartHubPreview();
  }

  selectProfile(id: string, onDone?: () => void, onCancel?: () => void): void {
    const state = JSON.parse(this.core.raw.profiles()) as { active: string; auth_pending: boolean; profiles: { id: string; child: boolean; has_pin: boolean }[] };
    if (id === state.active && !state.auth_pending) { this.resume.setProfile(id); this.playback.applyAudio(); this.nextUp?.reset(); this.seedCacheHistory(id); this.persistUser(); this.screenKey = ''; this.refresh(); onDone?.(); return; }
    const apply = async (pin: string) => {
      if (this.recorder?.isRecording() || this.recorder?.isBlockingPlayback()) {
        await this.recorder.stopForAccessChange();
      }
      const session = this.core.snapshot().session;
      if (session) this.safeDispatch({ type: 'close_session', session: session.id });
      try {
        this.core.raw.select_profile_with_pin(id, pin);
        this.recorder?.reconcileOnBoot();
        this.dropHomeLinkForProfile(id);
      }
      finally { this.persistUser(); }
      this.resume.setProfile(id);
      this.playback.applyAudio();
      this.nextUp?.reset();
      this.seedCacheHistory(id);
      this.persistUser();
      this.screenKey = '';
      this.refresh();
      if (onDone) window.setTimeout(() => onDone(), 0);
      else if (isThinShell() && this.bootCatalogReady) window.setTimeout(() => void this.handleHomeLink(), 0);
    };
    const needsPin = state.profiles.some(p => p.id === id && p.has_pin) || (id !== state.active && this.core.raw.has_pin() && state.profiles.some(p => p.id === state.active && p.child));
    if (needsPin) {
      const chooseAgain = () => {
        this.discardHomeLink();
        const current = JSON.parse(this.core.raw.profiles()) as { profiles: { id: string; name: string; has_pin: boolean; avatar?: { gallery: number; tmdb_path?: string } }[] };
        this.modal.choose(tr('profile.select'), current.profiles.map(p => ({ label: (p.has_pin ? '🔒 ' : '') + p.name, avatar: p.avatar, value: p.id })), selected => this.selectProfile(selected, onDone, chooseAgain), chooseAgain);
      };
      this.modal.pin(tr('set.pin_unlock'), pin => {
        // Verifica síncrono apenas o PIN antes de encerrar eventual gravação em andamento no perfil anterior.
        const session = this.core.snapshot().session;
        if (session) this.safeDispatch({ type: 'close_session', session: session.id });
        try {
          this.core.raw.select_profile_with_pin(id, pin);
          void this.recorder?.stopForAccessChange();
          this.recorder?.reconcileOnBoot();
          this.dropHomeLinkForProfile(id);
        } catch {
          return tr(this.core.raw.profile_pin_wait_seconds(id) > 0 ? 'profile.pin_wait' : 'set.pin_wrong');
        } finally {
          this.persistUser();
        }
        this.resume.setProfile(id);
        this.playback.applyAudio();
        this.nextUp?.reset();
        this.seedCacheHistory(id);
        this.persistUser();
        this.screenKey = '';
        this.refresh();
        if (onDone) window.setTimeout(() => onDone(), 0);
        else if (isThinShell() && this.bootCatalogReady) window.setTimeout(() => void this.handleHomeLink(), 0);
        return undefined;
      }, 4, 8, () => {
        this.discardHomeLink();
        if (onCancel) onCancel();
        else if (state.auth_pending) chooseAgain();
      });
    } else {
      void apply('').catch(() => {
        this.discardHomeLink();
        this.toast(tr('profile.pin_wait'));
        onCancel?.();
      });
    }
  }

  private suppressAccountDirty = false;

  withSuppressedAccountDirty(fn: () => void): void {
    this.suppressAccountDirty = true;
    try {
      fn();
    } finally {
      this.suppressAccountDirty = false;
    }
  }

  persistUser(): void {
    this.playback?.checkAccess();
    if (!this.userWritable) return;
    if (!this.suppressAccountDirty) markAccountDirty(this.core.raw, this.store, true);
    this.userRev++;
    if (isThinShell()) {
      this.scheduleTrackedIds();
      this.core.raw.home_refresh?.();
      return;
    }
    if (!saveUserData(this.store, this.core.raw)) this.warnStorage();
    if (this.bootCatalogReady) this.loader?.scheduleHomeWrite();
    this.syncSmartHubPreview();
  }

  private storageWarned = false;

  /** Uma vez por sessão: repetir a cada gravação cobriria o vídeo de avisos. */
  private warnStorage(): void {
    if (this.storageWarned) return;
    this.storageWarned = true;
    this.toast(tr('error.storage_full'));
  }

  discardHomeLink(): void {
    this.pendingHomeLink = null;
    if (isThinShell()) this.core.raw.discard_home_link?.();
  }

  private dropHomeLinkForProfile(profile: string): void {
    if (this.pendingHomeLink && this.pendingHomeLink.profile !== profile) this.pendingHomeLink = null;
  }

  private homeLinkProfile(): string | null {
    try {
      const state = JSON.parse(this.core.raw.profiles()) as { active: string; auth_pending?: boolean };
      return state.auth_pending ? null : state.active;
    } catch { return null; }
  }

  private async handleHomeLink(): Promise<void> {
    if (this.homeLinkRunning || !isThinShell()) return;
    const profile = this.homeLinkProfile();
    if (!profile) return;
    const take = this.core.raw.take_home_link;
    const resolve = this.core.raw.resolve_home_link;
    if (!take || !resolve) return;
    const uri = take.call(this.core.raw);
    if (!uri) return;
    const id = ++this.homeLinkId;
    this.pendingHomeLink = { uri, profile, id };
    this.homeLinkRunning = true;
    try {
      const openResolved = (action: string, item: Item): void => {
        if (this.pendingHomeLink?.id !== id) return;
        this.pendingHomeLink = null;
        if (this.homeLinkProfile() !== profile) return;
        if (action === 'detail') {
          if (this.core.snapshot().screen === 'player') {
            this.playback.stopAll();
            this.navigateTo('home');
          }
          this.openDetail(item);
        } else {
          this.playItem(item.id, 'resume');
        }
      };
      type HomeRes =
        | { status: 'ok'; action: 'play' | 'detail'; item: Item }
        | { status: 'pin_required' }
        | { status: 'pin_wrong'; wait?: number }
        | { status: 'unavailable' };
      const res = JSON.parse(resolve.call(this.core.raw, uri, '', profile)) as HomeRes;
      if (res.status === 'ok') {
        openResolved(res.action, res.item);
        return;
      }
      if (res.status === 'pin_required') {
        this.modal.pin(tr('set.pin_unlock'), (pin) => {
          if (this.pendingHomeLink?.id !== id) return;
          if (this.homeLinkProfile() !== profile) { this.pendingHomeLink = null; return; }
          try {
            const next = JSON.parse(resolve.call(this.core.raw, this.pendingHomeLink.uri, pin, profile)) as HomeRes;
            if (next.status === 'ok') {
              window.setTimeout(() => openResolved(next.action, next.item), 0);
              return;
            }
            if (next.status === 'pin_wrong') return tr(next.wait && next.wait > 0 ? 'profile.pin_wait' : 'set.pin_wrong');
            this.pendingHomeLink = null;
            window.setTimeout(() => this.toast(tr('common.none')), 0);
          } catch {
            return tr('set.pin_wrong');
          }
        }, 4, 8, () => { if (this.pendingHomeLink?.id === id) this.discardHomeLink(); });
      } else {
        this.pendingHomeLink = null;
        this.toast(tr('common.none'));
      }
    } catch {
      if (this.pendingHomeLink?.id === id) this.pendingHomeLink = null;
    } finally {
      this.homeLinkRunning = false;
    }
  }

  private lockedCategoriesFor(kind: 'vod' | 'series'): Set<string> {
    const out = new Set<string>();
    try {
      for (const c of this.core.categories(kind)) {
        if (c.locked) out.add(c.id);
      }
    } catch { /* sem fonte cadastrada */ }
    return out;
  }

  private syncSmartHubPreview(): void {
    if (!isTizen() || isThinShell() || !this.core || !this.resume) return;
    const enabled = this.prefs().smartHubPreview === true;
    if (!enabled && !this.smartHubEnabledBefore) return;
    this.smartHubEnabledBefore = enabled;
    try {
      const state = JSON.parse(this.core.raw.profiles()) as {
        active: string;
        auth_pending?: boolean;
        profiles: { id: string; has_pin: boolean; child?: boolean }[];
      };
      const active = state.profiles.find((p) => p.id === state.active);
      const snap = this.core.snapshot();
      const lockedVod = this.lockedCategoriesFor('vod');
      const lockedSeries = this.lockedCategoriesFor('series');
      const lockedKey = [
        Array.from(lockedVod).sort().join(','),
        Array.from(lockedSeries).sort().join(','),
      ].join(';');
      this.smartHubPreview.sync({
        policy: {
          enabled,
          authPending: !!state.auth_pending,
          activeProfileHasPin: active ? active.has_pin : true,
          anonymous: !!this.core.raw.anonymous?.(),
          showImages: !!snap.settings.logos && !this.isLight(),
          profileId: state.active,
          child: active?.child ?? false,
          accessKey: `${this.core.raw.access_revision?.() ?? 0}:${lockedKey}`,
        },
        sectionTitle: tr('home.continue'),
        entries: this.resume.continueList(20),
        resolveItem: (id) => this.core.item(id),
        canAccessResume: (id, sid) => this.core.raw.can_access_resume(id, sid),
        lockedVodCategories: lockedVod,
        lockedSeriesCategories: lockedSeries,
      });
    } catch { /* estado ainda indisponível */ }
  }

  private handleTizenAppControl(): void {
    if (!isTizen() || isThinShell() || this.prefs().smartHubPreview !== true) return;
    const action = parseSmartHubActionData(readTizenAppControlPayload());
    if (!action) return;
    const tryOpen = (): void => {
      const sid = action.seriesId ?? '';
      if (!this.core.raw.can_access_resume(action.id, sid)) { this.toast(tr('common.none')); return; }
      const item = this.core.item(action.id);
      if (!item) { this.toast(tr('common.none')); return; }
      if (action.kind === 'vod') {
        if (item.cat && this.lockedCategoriesFor('vod').has(item.cat)) { this.toast(tr('common.none')); return; }
      } else {
        const parent = sid ? this.core.item(sid) : null;
        if (sid && !parent) { this.toast(tr('common.none')); return; }
        const lockedSeries = this.lockedCategoriesFor('series');
        if ((parent?.cat && lockedSeries.has(parent.cat)) || (item.cat && lockedSeries.has(item.cat))) {
          this.toast(tr('common.none'));
          return;
        }
      }
      this.playItem(action.id, 'resume');
    };
    try {
      const state = JSON.parse(this.core.raw.profiles()) as {
        active: string;
        auth_pending?: boolean;
        profiles: { id: string; has_pin: boolean }[];
      };
      if (state.auth_pending) return;
      const active = state.profiles.find((p) => p.id === state.active);
      if (!active || active.has_pin) {
        // Verifica PIN do perfil sem trocar perfil nem incrementar `access_revision`, preservando a sessão atual.
        this.modal.pin(tr('set.pin_unlock'), (pin) => {
          const verify = this.core.raw.verify_current_profile_access;
          const ok = verify ? verify.call(this.core.raw, state.active, pin) : false;
          this.persistUser();
          if (ok) {
            window.setTimeout(() => { if (this.homeLinkProfile() === state.active) tryOpen(); }, 0);
            return;
          }
          return tr(this.core.raw.profile_pin_wait_seconds(state.active) > 0 ? 'profile.pin_wait' : 'set.pin_wrong');
        }, 4, 8);
        return;
      }
      tryOpen();
    } catch { /* ignorado */ }
  }

  private profileIds(): string[] {
    try { return (JSON.parse(this.core.raw.profiles()) as { profiles: { id: string }[] }).profiles.map((p) => p.id); } catch { return ['default']; }
  }

  /** `false` se o que a casca guarda não coube no armazenamento. */
  private followReboundIds(map: Record<string, string>): boolean {
    const saved = followNewIds(this.store, this.profileIds(), map, () => {
      this.core.raw.drop_rebinding_aids?.();
      if (!isThinShell()) saveUserData(this.store, this.core.raw);
    });
    if (!saved) this.warnStorage();
    this.resume.reload();
    this.persistUser();
    this.refresh();
    return saved;
  }

  /** Casco fino: o núcleo atualiza sozinho; a página busca os ids trocados e diz quais ainda guarda. */
  private followNativeIds(): void {
    const json = this.core.raw.take_rebound_ids?.() || '{}';
    const map = JSON.parse(json) as Record<string, string>;
    if (Object.keys(map).length) {
      // o núcleo só esquece depois de gravado aqui; receber de novo não muda nada
      if (this.followReboundIds(map)) this.core.raw.ack_rebound_ids?.(json);
    }
    this.pushTrackedIds();
  }

  private trackedIdsTimer: ReturnType<typeof setTimeout> | undefined;

  /** Várias gravações seguidas viram um envio só. */
  private scheduleTrackedIds(): void {
    if (this.trackedIdsTimer !== undefined) return;
    this.trackedIdsTimer = setTimeout(() => { this.trackedIdsTimer = undefined; this.pushTrackedIds(); }, 1000);
  }

  private pushTrackedIds(): void {
    this.core.raw.set_tracked_ids?.(JSON.stringify(trackedItems(this.store, this.profileIds())));
  }

  private homeExtraIds(): string[] {
    const ids: string[] = [];
    for (const id of this.profileIds()) {
      const prefix = id === 'default' ? '' : 'profile:' + id + ':';
      const recent = this.store.load<{ id: string }[]>(prefix + 'recentlive', []);
      if (Array.isArray(recent)) for (const item of recent) if (typeof item.id === 'string') ids.push(item.id);
      const resume = this.store.load<{ entries?: Record<string, { seriesId?: string; at?: number }> }>(prefix + 'resume', {});
      const entries = Object.entries(resume?.entries ?? {}).filter(([, entry]) => !!entry && typeof entry === 'object').sort((a, b) => (b[1].at ?? 0) - (a[1].at ?? 0)).slice(0, 50);
      for (const [id, entry] of entries) { ids.push(id); if (typeof entry.seriesId === 'string') ids.push(entry.seriesId); }
    }
    return ids;
  }

  private seedCacheHistory(profile: string): void {
    const importHistory = this.core.raw.cache_import_history;
    if (!this.userWritable || !importHistory) return;
    const prefix = profile === 'default' ? '' : 'profile:' + profile + ':';
    const resume = this.store.load<{ entries?: Record<string, { kind?: string; at?: number }> }>(prefix + 'resume', {});
    const events: { id: string; kind: string; at: number }[] = [];
    for (const [id, entry] of Object.entries(resume?.entries ?? {})) {
      if (entry && (entry.kind === 'vod' || entry.kind === 'episode') && Number.isSafeInteger(entry.at)) events.push({ id, kind: entry.kind, at: entry.at! });
    }
    const recent = this.store.load<{ id: string; at: number }[]>(prefix + 'recentlive', []);
    if (Array.isArray(recent)) for (const item of recent) if (item && typeof item.id === 'string' && Number.isSafeInteger(item.at)) events.push({ id: item.id, kind: 'live', at: item.at });
    try { if (importHistory.call(this.core.raw, JSON.stringify(events))) this.store.save('user', JSON.parse(this.core.raw.user_json()) as Record<string, unknown>); } catch { /* histórico antigo inválido não impede o boot */ }
  }

  unlockPin(pin: string): boolean {
    const result = this.core.raw.unlock(pin);
    this.persistUser();
    return result;
  }

  stateRevision(): number {
    return this.userRev + this.resume.recommendationRevision();
  }

  openDetail(item: Item): void {
    this.loader?.prioritizeDetails(item.kind === 'series');
    const generation = ++this.navigationGeneration;
    this.navigationOverlay?.remove();
    this.navigationOverlay = null;
    this.detailPending = true;
    if (this.overlay) {
      this.overlay.onHide?.();
      this.overlay.el.remove();
      this.detailHistory.push(this.overlay);
      this.overlay = null;
    }
    this.detailsAwaitingId = this.bootCatalogReady ? null : item.id;
    void withLoading(tr('loading.detail'), () => {
      if (generation !== this.navigationGeneration) return;
      this.detailPending = false;
      const d = new DetailScreen(this, item, () => { this.closeDetail(); this.refresh(); });
      this.overlay = d;
      this.refresh();
    }).catch((e) => {
      if (generation !== this.navigationGeneration) return;
      this.detailPending = false;
      this.closeDetail();
      this.refresh();
      this.toast(String(e instanceof Error ? e.message : e));
    });
  }

  private closeDetail(): void {
    this.overlay?.onHide?.();
    this.overlay?.el.remove();
    this.overlay = this.detailHistory.pop() ?? null;
    this.overlay?.onShow?.();
  }

  private closeOverlay(): void {
    this.detailsAwaitingId = null;
    this.overlay?.onHide?.();
    this.overlay?.el.remove();
    this.overlay = null;
    this.detailHistory.forEach(screen => screen.onHide?.());
    this.detailHistory = [];
  }

  private playGeneration = 0;
  /** Muda quando as fontes ou o catálogo mudam: o `ResumeStore` descarta as versões que guardou. */
  private siblingEpoch = '';
  /** Fontes do mesmo título já tentadas nesta reprodução (a oferta da próxima nunca repete). */
  private versionsTried = new Set<string>();
  private inVersionFallback = false;
  private versionOutcomeFor = '';

  private preferTimer: ReturnType<typeof setTimeout> | undefined;

  /** Reprodução estável grava a fonte como preferida (com atraso: não pesa na abertura); falha oferece a próxima. */
  private sourceOutcome(): void {
    const id = this.playback.currentId;
    const raw = this.core.raw;
    if (!id || !raw.versions || !raw.choose_version || this.playback.isPreview()) return;
    const state = this.playback.state;
    if (state !== 'playing' && state !== 'error') { return; }
    const mark = id + ':' + state;
    if (this.versionOutcomeFor === mark) return;
    this.versionOutcomeFor = mark;
    if (this.preferTimer) { clearTimeout(this.preferTimer); this.preferTimer = undefined; }
    const generation = this.playGeneration;
    if (state === 'playing') {
      this.preferTimer = setTimeout(() => {
        this.preferTimer = undefined;
        if (generation !== this.playGeneration || this.playback.currentId !== id || this.playback.state !== 'playing') return;
        try {
          const list = JSON.parse(raw.versions(id)) as unknown[];
          if (list.length > 1) { raw.choose_version(id); this.persistUser(); }
        } catch { /* sem preferência gravada */ }
      }, 8000);
      return;
    }
    let list: (Item & { source?: string })[];
    try { list = JSON.parse(raw.versions(id)) as (Item & { source?: string })[]; } catch { return; }
    if (list.length < 2) return;
    const next = nextVersion(list, this.versionsTried, id);
    if (!next) return;
    const name = this.core.snapshot().sources.find(s => s.id === next.source)?.name ?? next.source ?? '';
    this.modal.confirm(tr('source.fallback', name), () => {
      if (generation !== this.playGeneration) return; // a pessoa já abriu outro conteúdo
      this.inVersionFallback = true;
      try { this.playItem(next.id); } finally { this.inVersionFallback = false; }
    });
  }

  playItem(id: string, choice?: 'resume' | 'start'): void {
    if (this.recorder?.isBlockingPlayback()) {
      this.toast(tr('rec.blocked_playback'));
      return;
    }
    this.localRecordingOpen = false;
    if (!this.inVersionFallback) this.versionsTried.clear();
    this.versionOutcomeFor = '';
    const generation = ++this.playGeneration;
    const sid = this.resume.get(id)?.seriesId ?? seriesIdOfEpisode(id, s => this.core.item(s) !== null);
    if (sid && !this.core.item(id)) {
      const wait = new AbortController();
      const cap = setTimeout(() => wait.abort(), 20_000);
      void this.loader.ensureSeriesInfo(sid, wait.signal).then(() => {
        if (generation === this.playGeneration && this.core.item(id)) this.playItem(id, choice);
        else if (generation === this.playGeneration) this.toast('Episódio indisponível');
      }).catch(() => { if (generation === this.playGeneration) this.toast('Não foi possível carregar os episódios'); }).finally(() => clearTimeout(cap));
      return;
    }
    if (this.detailPending) { this.detailPending = false; this.navigationGeneration++; }
    this.playback.choice = choice ?? null;
    if (this.core.snapshot().screen === 'guide' && this.prefs().closeGuideOnSelect !== false) this.dispatch({ type: 'navigate', screen: 'live' });
    this.dispatch({ type: 'play_item', id });
  }

  pressBack(): void {
    this.route('back');
  }

  isLight(): boolean {
    return !!this.lightApplied;
  }

  playCatchup(channelId: string, url: string): void {
    this.playback.overrideNext = url;
    this.playItem(channelId);
  }

  private loadingSources(sourceId?: string): boolean {
    if (isThinShell()) {
      const raw = this.core.raw.busy_sources?.();
      if (typeof raw === 'string') {
        try {
          const ids = JSON.parse(raw) as unknown[];
          return sourceId === undefined ? ids.length > 0 : ids.includes(sourceId);
        } catch {}
      }
      return false;
    }
    return this.exec?.isLoading(sourceId) ?? false;
  }

  isLoading(): boolean { return this.loadingSources(); }

  isSourceLoading(id: string): boolean { return this.loadingSources(id); }

  isBootLoading(): boolean { return !this.bootCatalogReady; }

  refresh(): void {
    this.nextUp?.poke();
    this.syncPlaying();
    const sourcesKey = this.core.snapshot().sources.map(s => s.id).join(',');
    if (sourcesKey !== this.sourcesKey) { this.sourcesKey = sourcesKey; this.nextUp?.reset(); }
    this.playback.checkAccess();
    this.prepareAccess();
    const snap = this.core.snapshot();
    if (this.override === 'recordings' && this.recorder?.isChildProfile()) {
      this.override = null;
    }
    // as versões do mesmo título mudam com fontes, catálogo e acesso (perfil, PIN), sem invalidar por contagens de importação
    const catEpoch = this.core.raw.catalog_epoch?.() ?? sourcesKey;
    this.siblingEpoch = catEpoch + '|' + (this.core.raw.access_revision?.() ?? '');
    this.entryIndicator.textContent = snap.screen === 'live' ? snap.entry ?? '' : '';
    this.entryIndicator.style.display = this.entryIndicator.textContent ? 'block' : 'none';
    const key: string = this.localRecordingOpen ? 'player' : (this.override ?? snap.screen);
    const playing = key === 'player';
    document.body.classList.toggle('has-player', playing);
    if (playing !== this.immersive) {
      this.immersive = playing;
      setImmersive(playing);
    }
    if (this.lightApplied !== snap.settings.light_mode) {
      this.lightApplied = snap.settings.light_mode;
      setLight(snap.settings.light_mode);
    }
    if (snap.screen !== this.lastRust) {
      this.lastRust = snap.screen;
      if (snap.screen !== 'home') this.override = null;
    }
    if (snap.notice && snap.notice.key !== this.lastNotice) {
      if (!(key === 'onboarding' && snap.notice.key === 'notice.fetch_failed')) this.toast(snap.notice.text);
    }
    this.lastNotice = snap.notice?.key ?? '';

    // Com um detalhe aberto, a tela de baixo está coberta: não a refaz nem a refaz de novo a cada mudança.
    const covered = !!this.overlay && !playing;
    if (key !== this.screenKey) this.mount(key, snap);
    else if (!covered) this.screen?.refresh?.();
    if (this.overlay) {
      this.overlay.el.style.display = playing ? 'none' : '';
      if (!this.overlay.el.parentElement) this.ui.appendChild(this.overlay.el);
      // Escondido pelo player não há o que desenhar: redesenha uma vez só, na volta.
      if (!playing) this.overlay.refresh?.();
    }
  }

  private prepareAccess(): void {
    const step = this.core.raw.prepare_access_step;
    if (!step || this.accessPreparing) return;
    const wasVersionsReady = !!this.core.snapshot().versions_ready;
    if (step.call(this.core.raw, 64)) {
      if (!wasVersionsReady && this.core.snapshot().versions_ready) this.refresh();
      return;
    }
    this.accessPreparing = true;
    const run = async () => {
      try {
        let done = false;
        while (!done) {
          if (isThinShell()) {
            await new Promise<void>((resolve) => setTimeout(resolve, 30));
            done = step.call(this.core.raw, 64);
          } else {
            await tick();
            const start = performance.now();
            do { done = step.call(this.core.raw, 64); } while (!done && performance.now() - start < 8);
          }
        }
        if (!wasVersionsReady && this.core.snapshot().versions_ready) this.refresh();
      } finally { this.accessPreparing = false; }
    };
    void run().catch(() => { /* consultas preservam a verificação direta */ });
  }

  private mount(key: string, snap: Snapshot): void {
    document.body.classList.toggle('onboarding-active', key === 'onboarding');
    const profileKey = profileIdentityKey(this);
    const profileChanged = !!this.mountedProfile && profileKey !== this.mountedProfile;
    this.mountedProfile = profileKey;
    const previous = this.screen;
    const resumed = !profileChanged && this.suspended && this.suspended.key === key && this.overlay ? this.suspended : null;
    const keepBehind = !profileChanged && key === 'player' && !!previous && !!this.overlay && (this.screenKey === 'movies' || this.screenKey === 'series');
    if (!resumed && this.suspended) { this.suspended.screen.onHide?.(); this.suspended.screen.el.remove(); }
    this.suspended = null;
    const slide = !profileChanged && !resumed && !!previous && ['movies', 'series', 'live'].includes(key) && previous.el.classList.contains('screen');
    if (keepBehind && previous) {
      // Detalhe aberto por cima: guarda o catálogo montado (sem onHide) para voltar sem recriá-lo.
      this.suspended = { key: this.screenKey, screen: previous };
      previous.el.remove();
    } else previous?.onHide?.();
    images.clearPrefetch();
    if (keepBehind) {
      /* já guardada acima */
    } else if (slide && previous) {
      previous.el.classList.add('navigation-exit');
      window.setTimeout(() => previous.el.remove(), 220);
    } else previous?.el.remove();
    if (key !== 'live' && key !== 'player') this.playback.stopPreview();
    let s: Screen;
    if (resumed) s = resumed.screen;
    else switch (key) {
      case 'onboarding':
        s = new OnboardingScreen(this, () => this.chooseSourceType(), () => new SettingsScreen(this).openAccountSignIn(), (id) => this.editSource(id));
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
      case 'continue':
        s = new ContinueScreen(this);
        break;
      case 'watched':
        s = new WatchedScreen(this);
        break;
      case 'guide':
        s = new GuideScreen(this);
        break;
      case 'favorites':
        s = new FavoritesScreen(this);
        break;
      case 'recordings':
        s = new RecordingsScreen(this);
        break;
      case 'search':
        s = new SearchScreen(this);
        break;
      case 'settings':
        s = new SettingsScreen(this, this.settingsSection);
        this.settingsSection = undefined;
        break;
      case 'player':
        s = this.playerScreen ?? (this.playerScreen = new PlayerScreen(this));
        break;
      default:
        s = new HomeScreen(this);
    }
    this.screen = s;
    this.screenKey = key;
    if (slide) s.el.classList.add('navigation-enter');
    this.ui.insertBefore(s.el, this.ui.firstChild);
    if (slide) window.setTimeout(() => s.el.classList.remove('navigation-enter'), 220);
    if (!resumed) s.onShow?.();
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
    this.lastInteraction = performance.now();
    // o D-pad voltou a ser usado: esconde os controles de mouse
    if (this.pointerOn) {
      this.pointerOn = false;
      document.body.classList.remove('pointer');
    }
    if (this.modal.onRawKey(e)) { e.preventDefault(); return; }
    const active = document.activeElement;
    const typing = (active instanceof HTMLInputElement && active.type !== 'range') || active instanceof HTMLTextAreaElement;
    const k = mapKey(this.core.raw, e, this.prefs().keyOverrides, detectKeyProfile(this.core.raw, navigator.userAgent));
    if (typing) {
      // dentro de um campo de texto só OK, Voltar (Esc/Return), cima/baixo e Sair são navegação;
      // setas laterais, espaço, dígitos, Backspace e letras pertencem ao campo
      const nav = k === 'ok' || k === 'up' || k === 'down' || k === 'exit' || (k === 'back' && e.keyCode !== 8);
      if (!nav) return;
    }
    if (k === 'exit') {
      this.exitApp();
      return;
    }
    if (!k) {
      // letras com o foco fora de um campo: a tela de Busca joga no campo
      const sc = this.screen as (Screen & { typeChar?: (c: string) => boolean }) | null;
      if (!typing && !this.modal.open && e.key && e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && sc?.typeChar) {
        if (sc.typeChar(e.key)) e.preventDefault();
      }
      return;
    }
    const handled = this.route(k);
    if (handled) e.preventDefault();
  }

  private async receiveRelay(value: unknown): Promise<void> {
    if (!value || typeof value !== 'object') return;
    const m = value as Record<string, unknown>;
    let child = true;
    try {
      const profiles = JSON.parse(this.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      const active = profiles.profiles.find(p => p.id === profiles.active);
      child = !active || active.child;
    } catch { return; }
    // confirmação cifrada para a página do celular (só texto e fonte; teclas não têm resposta)
    const ack = (of: string, ok: boolean, reason?: string): void => { this.relay?.reply({ type: 'ack', of, ok, ...(!ok && reason ? { reason } : {}) }); };
    if (!allowRelayMessage(child, this.core.snapshot().screen, this.modal.open, m.type)) {
      if (m.type === 'text' || m.type === 'source' || m.type === 'account') ack(m.type, false, 'blocked');
      return;
    }
    const key = relayKey(m);
    if (key) { this.route(key); return; }
    if (m.type === 'text') {
      const text = relayText(m);
      if (text === null) ack('text', false, 'invalid');
      else ack('text', this.typeRemote(text), 'nofield');
      return;
    }
    if (m.type === 'account') {
      const acc = relayAccount(m);
      if (!acc) { ack('account', false, 'invalid'); return; }
      const helper = this.screen instanceof SettingsScreen ? this.screen : new SettingsScreen(this);
      await helper.receivePhoneAccount(acc, (ok, reason) => { if (ok) this.relay?.confirm(); ack('account', ok, reason); });
      return;
    }
    if (m.type !== 'source') return;
    if (child) { ack('source', false, 'blocked'); return; }
    const id = 'r' + base64url(randomBytes(12));
    const common = { id, name: tr('relay.source'), username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN };
    let source: SourceRecord, upload: string | null = null, password: string | null = null;
    if (m.kind === 'm3u' && typeof m.value === 'string' && /^https?:\/\//i.test(m.value)) source = { ...common, kind: 'm3u_url', url: m.value };
    else if (m.kind === 'm3u' && typeof m.value === 'string' && !isTizen() && m.value.trimStart().startsWith('#EXTM3U')) { source = { ...common, kind: 'm3u_file', url: 'relay.m3u' }; upload = m.value; }
    else if (m.kind === 'xtream' && typeof m.url === 'string' && /^https?:\/\//i.test(m.url) && typeof m.username === 'string' && !!m.username && typeof m.password === 'string' && !!m.password) {
      source = { ...common, kind: 'xtream', url: m.url.replace(/\/+$/, ''), username: m.username, secret_ref: 'src:' + id }; password = m.password;
    } else { ack('source', false, 'invalid'); return; }
    try {
      // no casco fino a senha e o arquivo vão na própria ação, direto para o núcleo
      const thin = isThinShell() ? thinSourceAction(source, password !== null ? { ['src:' + id]: password } : {}, upload ?? undefined) : null;
      const fx = this.core.dispatch(thin ? thin.action : { type: 'add_source', source });
      if (!this.core.snapshot().sources.some(s => s.id === id)) throw new Error(tr('form.required'));
      if (!thin && password !== null) { const secrets = this.store.load<Secrets>('secrets', {}); secrets['src:' + id] = password; this.store.save('secrets', secrets); }
      if (!thin && upload !== null) await this.loader.storeUpload(id, new TextEncoder().encode(upload));
      const state = JSON.parse(this.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      if (state.profiles.some(p => p.id === state.active && !p.child)) {
        if (this.recorder?.isBlockingPlayback()) this.executeUnlessRecording({ type: 'add_source' }, fx);
        else this.exec.execute(fx);
      }
    } catch (e) { this.toast(String(e instanceof Error ? e.message : e)); ack('source', false, 'rejected'); return; }
    this.relay?.confirm();
    this.refresh();
    ack('source', true);
  }

  /** Texto vindo do celular: substitui o campo em edição; sem campo ativo, a tela de busca/catálogo acrescenta (como o teclado físico). */
  private typeRemote(text: string): boolean {
    try {
      const target = document.activeElement;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
        const editable = target instanceof HTMLTextAreaElement || ['text', 'search', 'url', 'email', 'password'].includes(target.type);
        if (!editable || !target.isConnected || target.offsetParent === null) return false;
        target.value = text; target.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
      }
      const sc = this.screen as (Screen & { typeChar?: (c: string) => boolean }) | null;
      return !!text && !this.modal.open && !!sc?.typeChar && sc.typeChar(text);
    } catch {
      return false;
    }
  }

  private route(k: LogicalKey): boolean {
    if (this.bootContinue) {
      if (k === 'ok' || k === 'back') this.bootContinue();
      return true;
    }
    if (this.navigationOverlay && k === 'back') {
      this.navigationGeneration++;
      this.navigationOverlay.remove();
      this.navigationOverlay = null;
      return true;
    }
    if (this.detailPending && k === 'back') {
      this.detailPending = false;
      this.navigationGeneration++;
      this.closeDetail();
      this.refresh();
      return true;
    }
    if (this.modal.open) {
      if (this.screenKey === 'player') (this.screen as Screen & { modalKey?: () => void })?.modalKey?.();
      return this.modal.onKey(k);
    }
    if (k === 'blue' && this.undoAction && this.screen === this.undoScreen && !this.overlay && this.screenKey !== 'player') { this.undo(); return true; }
    // dígitos: troca de canal por número no Ao vivo
    if (isDigit(k) && this.screenKey === 'live') {
      this.dispatch({ type: 'key', key: k });
      return true;
    }
    if (this.overlay && this.lastRust !== 'player') return this.overlay.onKey(k);
    if (this.lastRust !== 'player' && this.wishlist?.handleKey(k)) return true;
    const handled = this.screen?.onKey(k) ?? false;
    if (!handled && k === 'back' && this.screenKey === 'home') {
      this.modal.confirm(tr('confirm.exit'), () => this.exitApp(), tr('common.ok'));
      return true;
    }
    return handled;
  }

  private exitApp(): void {
    this.playback.saveProgress(true);
    const t = (window as unknown as { tizen?: { application?: { getCurrentApplication(): { exit(): void } } } }).tizen;
    try {
      const native = androidBridge();
      if (native?.exitApp) native.exitApp();
      else if (t?.application) t.application.getCurrentApplication().exit();
      else if (!isTizen()) window.close();
    } catch {
      /* ignorado */
    }
  }

  /** Tela de abertura enquanto o wasm carrega. */
  static splash(text: string, busy = true): void {
    const ui = document.getElementById('ui');
    if (!ui) return;
    const stage = document.getElementById('stage');
    if (stage) stage.querySelectorAll('.boot-overlay').forEach((el) => el.remove());
    clear(ui);
    const indicator = loadingIndicator(text);
    if (!busy) indicator.querySelector('.loading-dots')?.remove();
    ui.appendChild(h('div', { class: 'splash' }, indicator));
  }
}

