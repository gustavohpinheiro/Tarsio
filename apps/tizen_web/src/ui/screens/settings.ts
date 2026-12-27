// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { isThinShell, thinSourceAction } from '../../core/thin';
import { announcementText } from '../../core/announcements';
import { showAnnouncement } from '../announcement-modal';
import { clampPercent } from '../../core/progress';
import { detectKeyProfile, defaultBindings, keyName, isBackCode, remapKey } from '../../input/keys';
/** Configurações: fontes, EPG, player, controle parental, idioma/aparência, backup e sobre. */

import type { LogicalKey } from '../../input/keys';
import type { Effect, EpgSourceConfig, SourceRecord } from '../../types';
import {
  base64ToBytes,
  bytesToBase64,
  CLOUD_BACKUP_SECRET_KEY,
  CloudBackupClientError,
  cloudBackupRelayUrl,
  deleteCloudBackupRemote,
  downloadCloudBackup,
  mainProfileOf,
  uploadCloudBackup,
  type CloudBackupMeta,
  type CloudBackupOpenResult,
  type CloudBackupParseResult,
  type CloudBackupSealResult,
  type CloudBackupTokenResult,
} from '../../core/cloud-backup';
import {
  ACCOUNT_SESSION_SECRET_KEY,
  accountRelayBase,
  applyConfirmedDrawer,
  changeTvAccountPassword,
  createTvAccount,
  evaluateAccountPassword,
  finishTvSignInDevice,
  syncErrorKey,
  registerTvAsNewDevice,
  isFreshTv,
  isNativeAccountVault,
  readAccountInfo,
  recordTvDeviceSync,
  recoverTvAccountByCode,
  renameTvAccountDevice,
  rotateTvRecoveryCode,
  signOutTvAccount,
  syncTvAccountNow,
  unlockTvAccountPassword,
  type AccountDeviceEntry,
  type AccountEnvelopeDoc,
  type DeletionChoice,
  type PlannedDeletion,
} from '../../core/account';
import { customDnsKind, DNS_MODES, type DnsMode } from '../../core/dns';
import { altOwner, normalizeAltServer } from '../../core/altserver';
import { applyEdit, losesHiddenSecret, editFields } from '../../core/source-edit';
import { diagnosticKey } from '../../core/errors';
import { isTizen } from '../../core/platform';
import { isAndroidShell, isDesktopShell } from '../../core/net';
import { exportPlayerPrefs, importPlayerPrefs, randomSalt, readBlobArrayBuffer, REFRESH_ON_OPEN, type Secrets } from '../../core/storage';
import { fmtBytes, RECORDING_LIMIT_OPTIONS_MB } from '../../core/recorder';
import type { Ctx } from '../ctx';
import type { FormField } from '../modal';
import { EQ_PRESETS, GAIN_STEPS, NORMALIZATIONS, type AudioPrefs } from '../../core/audio';
import { keepFieldVisible, type ModalBase } from '../modal';
import { clear, h, ICONS } from '../dom';
import tmdbLogoUrl from '../../assets/brand/tmdb-logo.svg';
import { avatarImage, type Avatar } from '../avatar';
import { loadingIndicator, withLoading } from '../loading';
import { MainScreen } from '../shell';
import { estimateMb, type ImdbState } from '../../core/imdb';
import { TMDB_SITE } from '../../core/tmdb';
import { epgErrorText, getLang, setLang, sourceErrorText, storageName, tr, browserDeviceLang, mapLocaleToLang, readTizenLocale, type Lang } from '../strings';
import { applyTheme, THEME_PREFS, type ThemePref } from '../theme';
import { isDesktopUi, shellCall } from '../desktopmode';
import { isFluidUi, isMobileUi, isTouchUi } from '../touch';
import { VirtualView } from '../virtual';
import QRCode from 'qrcode';
import { isRelayConfigured } from '../../core/relay';
import { enabledOnly } from '../../core/source-gate';

export const APP_VERSION = '0.1.0';

/** Texto do amplificador: "Desligada" em 0 dB, senão "+6 dB". */
export function gainLabel(db: number): string {
  return db > 0 ? '+' + db + ' dB' : tr('audio.norm_off');
}

interface Row {
  label: string;
  avatar?: Avatar;
  logo?: string;
  value?: string;
  hint?: string;
  run?: () => void;
  /** Tecla de cor (yellow = remover etc.). */
  color?: Partial<Record<LogicalKey, () => void>>;
  /** Texto corrido (instruções): quebra linha e não recebe foco. */
  note?: boolean;
  /** Linha que recebe o foco ao entrar na seção (no lugar da primeira acionável). */
  first?: boolean;
  /** Nota que é título de um bloco de linhas. */
  title?: boolean;
  loading?: boolean;
  disabled?: boolean;
}

type SectionId = 'profiles' | 'sources' | 'relay' | 'epg' | 'imdb' | 'tmdb' | 'player' | 'recording' | 'network' | 'parental' | 'look' | 'account' | 'backup' | 'news' | 'about';

const SECTIONS: { id: SectionId; key: string }[] = [
  { id: 'profiles', key: 'profile.title' },
  { id: 'sources', key: 'set.sources' },
  ...(isRelayConfigured((import.meta.env.VITE_RELAY_URL as string | undefined) || '') ? [{ id: 'relay' as const, key: 'relay.title' }] : []),
  { id: 'epg', key: 'set.epg' },
  { id: 'imdb', key: 'imdb.title' },
  { id: 'tmdb', key: 'tmdb.title' },
  { id: 'player', key: 'set.player' },
  { id: 'recording', key: 'rec.title' },
  { id: 'network', key: 'set.network' },
  { id: 'parental', key: 'set.parental' },
  { id: 'look', key: 'set.appearance' },
  { id: 'account', key: 'account.title' },
  { id: 'backup', key: 'set.backup' },
  { id: 'news', key: 'news.title' },
  { id: 'about', key: 'set.about' },
];

const BUFFERS = [{ value: 1000, key: 'buffer.fast' }, { value: 2500, key: 'buffer.balanced' }, { value: 10000, key: 'buffer.unstable' }];
const SKIP_INTRO_OPTIONS = [0, 30, 45, 60, 75, 85, 90, 120];

/** Altura de `.settings-more` no CSS. */
const MORE_H = 76;
const moreHint = (): HTMLElement => h('div', { class: 'settings-more', html: ICONS.channelDown, attrs: { 'aria-hidden': 'true' } });

function newId(): string {
  return 's' + Date.now().toString(36) + Math.floor(Math.random() * 1296).toString(36);
}

/** Intervalo de atualização como escolha (OK troca a opção). */
function refreshField(value: number): FormField {
  const hours = [REFRESH_ON_OPEN, 6, 12, 24, 48, 0];
  if (hours.indexOf(value) < 0) hours.push(value);
  return {
    key: 'hours', label: tr('form.refresh'), type: 'select', value: String(value),
    options: hours.map((h) => ({ value: String(h), label: h === 0 ? tr('set.refresh_manual') : h === REFRESH_ON_OPEN ? tr('set.refresh_on_open') : tr('set.refresh_every', h) })),
  };
}

function cleartextWarning(url: string): string | undefined {
  return isHttp(url) ? tr('form.cleartext') : undefined;
}

function isHttp(url: string): boolean {
  return /^http:\/\//i.test(url.trim());
}

/**
 * Índice de foco da lista de linhas depois que ela é reconstruída (fonte adicionada/removida,
 * troca de seção...). Mantém a mesma linha (pelo rótulo) quando ela ainda existe; senão cai na
 * primeira linha acionável. `actionable[i]` diz se a linha i tem ação.
 */
export function realignRowFocus(prevLabels: string[], prevIdx: number, labels: string[], actionable: boolean[], sectionChanged: boolean): number {
  const first = Math.max(0, actionable.findIndex(Boolean));
  if (labels.length === 0) return 0;
  if (sectionChanged) return first;
  const prev = prevLabels[prevIdx];
  const same = prev === undefined ? -1 : labels.indexOf(prev);
  if (same >= 0) return same;
  const clamped = Math.min(Math.max(0, prevIdx), labels.length - 1);
  return actionable[clamped] ? clamped : first;
}

export function imdbProgressLines(st: ImdbState): string[] {
  const pct = clampPercent(st.fraction * 100);
  if (st.mode !== 'full') return [tr('imdb.running_ratings', pct)];
  const lines = [tr('imdb.running_full_head'), tr('imdb.running_download', pct)];
  if (st.matched !== null && st.needed > 0) {
    const matchPct = clampPercent((st.matched / st.needed) * 100);
    lines.push(tr('imdb.running_match', st.matched, st.needed, matchPct));
  }
  return lines;
}

/** O seletor de arquivo não existe no Tizen nem no WebView do app Android. */
export function canPickLocalFile(): boolean {
  return !isTizen() && !isAndroidShell();
}

/** Nome padrão do aparelho ao vincular ou criar conta, evitando "TV" fora da TV. */
export function defaultDeviceName(): string {
  const lang = getLang();
  if (isDesktopUi()) return lang === 'en' ? 'Computer' : lang === 'es' ? 'Equipo' : 'Computador';
  if (isTouchUi()) {
    if (!isMobileUi()) return 'Tablet';
    return lang === 'en' ? 'Phone' : lang === 'es' ? 'Móvil' : 'Celular';
  }
  return 'TV';
}

/** Aparelho preparado pelo painel e ainda sem TV tem `last_sync_at` zero. */
export function deviceLabel(device: AccountDeviceEntry): string {
  const name = device.name + ' (' + device.id.slice(0, 6) + ')';
  return device.last_sync_at ? name : name + ' · ' + tr('account.awaiting_tv');
}

export function scrollPositionForFocus(scrollTop: number, height: number, top: number, itemHeight: number): number {
  if (top - 6 < scrollTop) return Math.max(0, top - 6);
  if (top + itemHeight + 6 > scrollTop + height) return top + itemHeight + 6 - height;
  return scrollTop;
}

export function scrollbarMetrics(height: number, total: number, scrollTop: number): { size: number; top: number } {
  const size = total > height ? Math.max(20, height * height / total) : height;
  return { size, top: total > height ? scrollTop / (total - height) * (height - size) : 0 };
}

/** Linhas da seção Sobre; o crédito do FFmpeg entra somente no casco Android. */
export function aboutRows(
  counts: { live: number; vod: number; series: number },
  clearCache: () => void,
): Row[] {
  const rows: Row[] = [
    { label: tr('set.version', APP_VERSION) },
    { label: tr('home.counts', counts) },
    { label: tr('set.copyright'), note: true },
    { label: tr('about.disclaimer'), note: true },
  ];
  if (isAndroidShell()) rows.push({ label: tr('ffmpeg.about'), note: true });
  if (isDesktopShell()) rows.push({ label: tr('desktop.about'), note: true });
  rows.push(
    { label: tr('set.clear_cache'), run: clearCache },
    { label: tr('imdb.attribution'), note: true },
    { label: tr('imdb.noncommercial'), note: true },
    {
      label: tr('tmdb.attribution'),
      value: tr('tmdb.link_hint'),
      logo: tmdbLogoUrl,
      run: () => {
        try {
          window.open(TMDB_SITE, '_blank', 'noopener');
        } catch {
          /* sem navegador (TV): o endereço fica visível ao lado */
        }
      },
    },
    { label: tr('voice.about'), note: true },
  );
  return rows;
}

/** Onde o foco pousa ao entrar numa seção: a linha preferida, senão a primeira acionável. */
export function entryRow(rows: Row[]): number {
  const preferred = rows.findIndex((r) => r.first);
  return Math.max(0, preferred >= 0 ? preferred : rows.findIndex((r) => r.run));
}

export class SettingsScreen extends MainScreen {
  private pairing = false;
  private pairPhone(): void {
    const relay = this.ctx.relay;
    if (!relay || this.pairing) return;
    this.pairing = true;
    void withLoading(tr('relay.loading'), () => relay.create()).then(url => {
      const state = JSON.parse(this.ctx.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      if (!state.profiles.some(p => p.id === state.active && !p.child)) { relay.revoke(); throw new Error('Profile changed'); }
      return QRCode.toDataURL(url, { width: 480, margin: 4 });
    }).then(src => {
      const state = JSON.parse(this.ctx.core.raw.profiles()) as { active: string; profiles: { id: string; child: boolean }[] };
      if (!state.profiles.some(p => p.id === state.active && !p.child)) { relay.revoke(); return; }
      const img = h('img', { class: 'pair-qr', attrs: { src, alt: tr('relay.scan') } });
      const el = h('div', { class: 'modal' }, h('h2', { text: tr('relay.scan') }), img);
      this.ctx.modal.show({ el, onKey: key => { if (key === 'back' || key === 'ok') { this.ctx.modal.closeTop(); this.refresh(); } return true; } });
    }).catch(() => this.ctx.toast(tr('relay.failed'))).finally(() => { this.pairing = false; });
  }
  private shortcuts(): void {
    const profile = detectKeyProfile(this.ctx.core.raw, navigator.userAgent);
    const overrides = this.ctx.prefs().keyOverrides || {};
    const bindings: Record<string, LogicalKey> = { ...defaultBindings(profile), ...overrides };
    const actions: LogicalKey[] = ['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'play', 'pause', 'stop', 'ff', 'rw', 'ch_up', 'ch_down', 'red', 'green', 'yellow', 'blue', 'info', 'guide', 'menu', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];
    this.ctx.modal.choose(tr('set.shortcuts'), [
      ...actions.map(action => ({ label: `${tr('key.' + action)}: ${Object.keys(bindings).filter(c => bindings[c] === action).map(c => keyName(Number(c))).join(', ') || '—'}`, value: action as string })),
      { label: tr('set.shortcuts_reset'), value: 'reset' },
    ], action => {
      if (action === 'reset') { this.ctx.savePrefs({ keyOverrides: {} }); this.shortcuts(); return; }
      const label = h('div', { text: tr('set.shortcuts_pick') });
      const modal: ModalBase = {
        el: h('div', { class: 'modal' }, h('h2', { text: tr('key.' + action) }), label),
        onKey: () => true,
        onRawKey: e => {
          if (e.repeat) return true;
          const current = this.ctx.prefs().keyOverrides || {};
          if (isBackCode(e.keyCode)) { this.ctx.modal.closeTop(); this.shortcuts(); return true; }
          const changed = remapKey(this.ctx.core.raw, e.keyCode, action as LogicalKey, current, profile);
          if (!changed) { label.textContent = tr('set.shortcuts_conflict'); return true; }
          this.ctx.savePrefs({ keyOverrides: changed }); this.ctx.modal.closeTop(); this.shortcuts(); return true;
        },
      };
      this.ctx.modal.show(modal);
    });
  }

  private lastSec = -1;
  private secIdx = 0;
  private rowIdx = 0;
  private area: 'sections' | 'rows' = 'sections';
  private secEls: HTMLElement[] = [];
  private panel = h('div', { class: 'settings-scroll', style: { flex: '1', minWidth: '0' } });
  private list = h('div', { class: 'settings-scroll', style: { width: '420px' } });
  private sectionThumb = h('div', { class: 'settings-thumb' });
  private rowThumb = h('div', { class: 'settings-thumb' });
  private rows: Row[] = [];
  /** Resultado da última "Testar chave" (texto pronto; nunca contém a chave). */
  private tmdbTest: string | null = null;
  private recStorages: import('../../types').RecordingStorageRoot[] = [];
  private recSummaryText = '';

  constructor(ctx: Ctx, section?: string) {
    super(ctx, 'settings');
    const shortcut = this.shortcutSection(section);
    if (shortcut >= 0) this.secIdx = shortcut;
    const list = this.list;
    list.addEventListener('scroll', () => this.updateThumb(list, this.sectionThumb));
    this.panel.addEventListener('scroll', () => this.updateThumb(this.panel, this.rowThumb));
    SECTIONS.forEach((s, i) => {
      const el = h('div', { class: 'setting focusable', text: tr(s.key) });
      // mouse: passar por cima troca a seção; clicar entra nas linhas
      el.addEventListener('mouseenter', () => {
        this.enterContent();
        if (this.area === 'sections' && this.secIdx === i) return;
        this.area = 'sections';
        this.secIdx = i;
        this.buildRows();
        this.paint();
      });
      el.addEventListener('click', () => {
        this.secIdx = i;
        this.buildRows();
        if (this.rows.some((r) => r.run)) {
          this.area = 'rows';
          this.rowIdx = entryRow(this.rows);
        }
        this.paint();
      });
      this.secEls.push(el);
      list.appendChild(el);
    });
    this.content.appendChild(h('h1', { text: tr('nav.settings') }));
    this.content.appendChild(h('div', { class: 'cols settings-cols' }, h('div', { class: 'settings-column', style: { width: '420px' } }, list, h('div', { class: 'settings-track' }, this.sectionThumb), moreHint()), h('div', { class: 'settings-column', style: { flex: '1', minWidth: '0' } }, this.panel, h('div', { class: 'settings-track' }, this.rowThumb), moreHint())));
    this.buildRows();
    // quem chegou por um atalho já quer mexer na seção, não escolhê-la
    if (shortcut >= 0 && this.rows.some((r) => r.run)) {
      this.area = 'rows';
      this.rowIdx = entryRow(this.rows);
    }
    this.paint();
  }

  onShow(): void {
    super.onShow();
    this.paint();
  }

  /** Texto do download estimado do que o botão faria agora. */
  private imdbEstimate(redo: boolean): string {
    if (redo && this.ctx.tmdb.hasKey()) return tr('imdb.estimate_ratings');
    const mb = estimateMb(this.ctx.core.raw, this.ctx.imdb.userPlan(redo));
    return mb >= 700 ? tr('imdb.estimate_full') : mb > 0 ? tr('imdb.estimate_ratings') : tr('imdb.estimate_none');
  }

  /** Confirma (mostrando o tamanho do download) e inicia o trabalho. */
  private runImdb(redo: boolean): void {
    const plan = this.ctx.imdb.userPlan(redo);
    const go = () => {
      void (async () => {
        const redoByServer = redo && await this.ctx.tmdb.redoForImdb();
        if (!redo && plan.full) {
          await this.ctx.tmdb.startBeforeImdb(true);
        }
        if (this.ctx.tmdb.stopUntil() > Date.now() / 1000 || this.ctx.tmdb.pausedByPlayer()) return false;
        if (redoByServer && this.ctx.tmdb.state.error && (!this.ctx.tmdb.canUseImdbFallback() || this.ctx.tmdb.counts.unapplied > 0)) {
          this.ctx.toast(this.ctx.tmdb.state.error);
          return false;
        }
        const nextPlan = redoByServer && !this.ctx.tmdb.state.error
          ? { redo: false, full: false, ratings: false }
          : this.ctx.imdb.userPlan(redo && !redoByServer);
        await this.ctx.imdb.run(nextPlan);
        return true;
      })().then(completed => {
        if (!completed) return;
        const s = this.ctx.imdb.state;
        if (s.error) this.ctx.toast(s.error);
        else this.ctx.toast(tr(s.upToDate ? 'imdb.up_to_date' : 'imdb.done'));
        this.ctx.refresh();
      });
      this.refresh();
    };
    if (estimateMb(this.ctx.core.raw, plan) >= 100) {
      this.ctx.imdb.schedule(plan);
      this.ctx.modal.confirm(this.imdbEstimate(redo) + '. ' + tr('imdb.attribution'), go, tr('common.ok'), true);
    }
    else go();
  }

  /** Progresso do trabalho em curso (chamado pelo App a cada passo). */
  onImdb(): void {
    if (SECTIONS[this.secIdx].id === 'imdb') this.refresh();
  }

  /** Progresso da conferência pelas capas (chamado pelo App a cada passo). */
  onTmdb(): void {
    if (SECTIONS[this.secIdx].id === 'tmdb') this.refresh();
  }

  /** Pede a chave (campo mascarado, sem valor inicial) e a guarda no cofre de segredos. */
  private askTmdbKey(): void {
    const tm = this.ctx.tmdb;
    this.ctx.modal.form(tr(tm.hasUserKey() ? 'tmdb.key_replace' : 'tmdb.key_set'), [{ key: 'key', label: tr('tmdb.key_field'), type: 'password', required: true }], tr('common.save'), (v) => {
      if (!v.key.trim()) return tr('tmdb.key_empty');
      tm.setKey(v.key);
      this.tmdbTest = null;
      this.ctx.toast(tr('tmdb.key_saved'));
      this.refresh();
    });
  }

  private removeTmdbKey(): void {
    this.ctx.modal.confirm(tr('tmdb.key_remove') + '?', () => {
      this.ctx.tmdb.clearKey();
      this.tmdbTest = null;
      this.ctx.toast(tr('tmdb.key_removed'));
      this.refresh();
    });
  }

  private testTmdbKey(): void {
    this.tmdbTest = tr('tmdb.testing');
    this.refresh();
    void this.ctx.tmdb.testKey().then((r) => {
      this.tmdbTest = r.ok ? tr('tmdb.test_ok') : tr('tmdb.test_fail', r.error ?? '');
      this.refresh();
    });
  }

  private runTmdb(force: boolean): void {
    void this.ctx.tmdb.run(force).then(() => {
      const s = this.ctx.tmdb.state;
      this.ctx.toast(s.error ? s.error : tr('tmdb.done'));
      this.ctx.refresh();
    });
    this.refresh();
  }

  refresh(): void {
    this.buildRows();
    this.paint();
  }

  protected zoneChanged(): void {
    this.paint();
  }

  /** Normalização, equalizador e amplificação do perfil; na TV Samsung (AVPlay) só a orientação para o som da TV. */
  private audioRows(rows: Row[]): void {
    const support = this.ctx.playback.audioSupport();
    if (support !== 'web' && support !== 'native') {
      if (support === 'tv') { rows.push({ label: tr('audio.tv_help1'), note: true }); rows.push({ label: tr('audio.tv_help2'), note: true }); }
      else rows.push({ label: tr('audio.none_help'), note: true });
      return;
    }
    const a = this.ctx.audioPrefs();
    const change = (patch: Partial<AudioPrefs>) => { this.ctx.setAudio({ ...this.ctx.audioPrefs(), ...patch }); this.refresh(); };
    rows.push({
      label: tr('audio.norm'), value: tr('audio.norm_' + a.normalization), hint: tr('audio.norm_hint') + (support === 'native' ? ' ' + tr('audio.direct_hint') : ''),
      run: () => this.ctx.modal.choose(tr('audio.norm'), NORMALIZATIONS.map(value => ({ label: tr('audio.norm_' + value), value, selected: value === a.normalization })), value => change({ normalization: value })),
    });
    rows.push({
      label: tr('audio.eq'), value: tr('audio.eq_' + a.equalizer),
      run: () => this.ctx.modal.choose(tr('audio.eq'), EQ_PRESETS.map(value => ({ label: tr('audio.eq_' + value), value, selected: value === a.equalizer })), value => change({ equalizer: value })),
    });
    rows.push({
      label: tr('audio.gain'), value: gainLabel(a.gainDb), hint: tr('audio.gain_hint'),
      run: () => this.ctx.modal.choose(tr('audio.gain'), GAIN_STEPS.map(value => ({ label: gainLabel(value), value, selected: value === a.gainDb })), value => change({ gainDb: value })),
    });
  }

  // ------------------------------------------------------------------ linhas

  private buildRows(): void {
    const snap = this.ctx.snap();
    const id = SECTIONS[this.secIdx].id;
    const rows: Row[] = [];
    const set = (patch: Record<string, unknown>) => this.ctx.dispatch({ type: 'set_settings', patch });
    switch (id) {
      case 'profiles': {
        if (this.ctx.core.raw.anonymous && this.ctx.core.raw.set_anonymous) rows.push({ label: tr('anonymous.mode'), value: tr(this.ctx.core.raw.anonymous() ? 'common.on' : 'common.off'), run: () => {
          const enabled = !this.ctx.core.raw.anonymous?.();
          if (enabled) this.ctx.modal.confirm(tr('anonymous.confirm_title'), () => { this.ctx.setAnonymous?.(true); this.refresh(); }, undefined, true, undefined, tr('anonymous.description'));
          else { this.ctx.setAnonymous?.(false); this.refresh(); }
        } });
        if (this.ctx.core.raw.clear_history) rows.push({ label: tr('history.clear'), run: () => {
          const profile = this.ctx.resume.activeProfile();
          this.ctx.modal.confirm(tr('history.clear_confirm'), () => {
            const state = JSON.parse(this.ctx.core.raw.profiles()) as { auth_pending: boolean };
            if (state.auth_pending || this.ctx.resume.activeProfile() !== profile) return;
            this.ctx.resume.clearHistory();
            this.ctx.core.raw.clear_history?.();
            this.ctx.persistUser();
            this.ctx.refresh();
            this.refresh();
          });
        } });
        const state = JSON.parse(this.ctx.core.raw.profiles()) as { profiles: { id: string; name: string; child: boolean; has_pin: boolean; ask_pin_on_open: boolean; avatar?: { gallery: number; tmdb_path?: string } }[]; active: string };
        for (const profile of state.profiles) {
          rows.push({ label: (profile.has_pin ? '🔒 ' : '') + profile.name, avatar: profile.avatar, value: profile.id === state.active ? '●' : '', run: () => {
            this.ctx.modal.choose(profile.name, [
              { label: tr('profile.select'), value: 'select' },
              { label: tr('profile.rename'), value: 'rename' },
              { label: tr('avatar.change'), value: 'avatar' },
              { label: tr(profile.has_pin ? 'profile.pin_change' : 'profile.pin_set'), value: 'pin' },
              ...(profile.has_pin ? [{ label: tr('profile.pin_remove'), value: 'pin_remove' }] : []),
              { label: tr(profile.child ? 'profile.child_off' : 'profile.child_on'), value: 'child' },
              ...(profile.child ? [{ label: tr('profile.child_categories'), value: 'categories' }] : []),
              { label: tr('profile.remove'), value: 'remove' },
            ], action => {
              if (action === 'select') { this.ctx.selectProfile(profile.id); return; }
              if (action === 'avatar') {
                if (profile.has_pin && profile.id !== state.active) { this.ctx.toast(tr('avatar.pin')); return; }
                this.ctx.modal.choose(tr('avatar.change'), [
                  { label: tr('avatar.gallery'), value: 'gallery' },
                  { label: tr(this.ctx.tmdb.hasKey() ? 'avatar.photo' : 'avatar.no_key'), value: 'tmdb', disabled: !this.ctx.tmdb.hasKey() },
                ], choice => {
                  if (choice === 'gallery') this.ctx.modal.avatarGrid(profile.avatar?.gallery ?? 0, gallery => {
                    try { this.ctx.core.raw.set_profile_avatar(profile.id, gallery); this.ctx.persistUser(); this.refresh(); }
                    catch { this.ctx.toast(tr('profile.error')); }
                  });
                  else if (this.ctx.tmdb.hasKey()) this.ctx.modal.form(tr('avatar.search'), [{ key: 'query', label: tr('avatar.query'), required: true }], tr('avatar.search_button'), values => {
                    void this.ctx.tmdb.searchAvatar(values.query).then(items => {
                      if (!items.length) { this.ctx.toast(tr('avatar.empty')); return; }
                      this.ctx.modal.choose(tr('avatar.pick_image'), items.map(item => ({ label: item.label, value: item.path, avatar: { gallery: profile.avatar?.gallery ?? 0, tmdb_path: item.path } })), path => {
                        try { this.ctx.core.raw.set_profile_avatar(profile.id, profile.avatar?.gallery ?? 0, path); this.ctx.persistUser(); this.refresh(); }
                        catch { this.ctx.toast(tr('profile.error')); }
                      });
                    }).catch(() => this.ctx.toast(tr('avatar.error')));
                  });
                });
                return;
              }
              if (action === 'pin' || action === 'pin_remove') {
                if (!this.ctx.core.raw.has_pin() && (!profile.has_pin || profile.id !== state.active)) {
                  this.ctx.modal.choose(tr('profile.set_parental_first'), [{ label: tr('profile.set_parental'), value: 'set' }], () => this.setPin());
                  return;
                }
                const proceed = (auth: string) => {
                  if (action === 'pin_remove') {
                    try { this.ctx.core.raw.set_profile_pin(profile.id, auth, '', true); this.ctx.persistUser(); this.refresh(); }
                    catch { this.ctx.persistUser(); return tr(this.ctx.core.raw.profile_pin_wait_seconds(profile.id) > 0 ? 'profile.pin_wait' : 'set.pin_wrong'); }
                    return;
                  }
                  window.setTimeout(() => this.ctx.modal.pin(tr('set.pin_new'), pin => {
                    window.setTimeout(() => this.ctx.modal.choose(tr('profile.pin_on_open'), [
                      { label: tr('common.yes'), value: true }, { label: tr('common.no'), value: false },
                    ], ask => {
                      try { this.ctx.core.raw.set_profile_pin(profile.id, auth, pin, ask); this.ctx.persistUser(); this.refresh(); }
                      catch { this.ctx.persistUser(); this.ctx.toast(tr(this.ctx.core.raw.profile_pin_wait_seconds(profile.id) > 0 ? 'profile.pin_wait' : 'set.pin_wrong')); }
                    }), 0);
                  }), 0);
                };
                this.ctx.modal.pin(tr('set.pin_unlock'), proceed);
                return;
              }
              if (action === 'child' || action === 'categories') {
                const run = (pin: string) => {
                  try {
                    if (action === 'child') {
                      if (!profile.child && state.active === profile.id) {
                        const session = this.ctx.snap().session;
                        if (session) this.ctx.dispatch({ type: 'close_session', session: session.id });
                      }
                      this.ctx.core.raw.configure_child(profile.id, !profile.child, pin);
                      this.ctx.persistUser(); this.refresh();
                    } else {
                      const options = this.ctx.core.raw.child_categories(profile.id, pin);
                      window.setTimeout(() => this.childCategories(profile.id, pin, options), 0);
                    }
                  } catch { this.ctx.persistUser(); return tr(this.ctx.core.raw.profile_pin_wait_seconds(profile.id) > 0 ? 'profile.pin_wait' : 'set.pin_wrong'); }
                };
                if (this.ctx.core.raw.has_pin()) this.ctx.modal.pin(tr('set.pin_unlock'), run);
                else if (profile.child || action === 'child') this.ctx.modal.choose(tr('profile.child_warning'), [
                  { label: tr('profile.continue'), value: 'continue' }, { label: tr('profile.set_parental'), value: 'set' },
                ], choice => { if (choice === 'set') this.setPin(); else run(''); });
                else run('');
                return;
              }
              if (action === 'rename') {
                this.ctx.modal.form(tr('profile.rename'), [{ key: 'name', label: tr('profile.name'), value: profile.name, required: true }], tr('common.save'), v => {
                  try { this.ctx.core.raw.rename_profile(profile.id, v.name); this.ctx.persistUser(); this.refresh(); }
                  catch { this.ctx.toast(tr('profile.error')); }
                });
                return;
              }
              this.ctx.modal.confirm(tr('profile.remove') + ': ' + profile.name + '?', () => {
                const finishRemove = () => {
                  this.ctx.core.raw.remove_profile(profile.id);
                  this.ctx.resume.removeProfile(profile.id);
                  const active = (JSON.parse(this.ctx.core.raw.profiles()) as { active: string }).active;
                  this.ctx.selectProfile(active);
                  // grava a marca da exclusão junto com os dados
                  this.ctx.persistUser();
                };
                if (this.ctx.recorder) {
                  void this.ctx.recorder
                    .cleanupProfileFiles(profile.id, finishRemove)
                    .then((ok) => {
                      if (!ok) this.ctx.toast(tr('rec.err_delete_file'));
                    })
                    .catch(() => {
                      this.ctx.toast(tr('profile.error'));
                    });
                } else {
                  try { finishRemove(); } catch { this.ctx.toast(tr('profile.error')); }
                }
              });
            });
          } });
        }
        rows.push({ label: '+ ' + tr('profile.add'), run: () => {
          this.ctx.modal.form(tr('profile.add'), [{ key: 'name', label: tr('profile.name'), required: true }], tr('common.save'), v => {
            try { this.ctx.core.raw.add_profile(newId(), v.name); this.ctx.persistUser(); this.refresh(); }
            catch { this.ctx.toast(tr('profile.error')); }
          });
        } });
        rows.push({ label: tr('profile.ask'), value: tr(this.ctx.prefs().askProfileOnOpen ? 'common.on' : 'common.off'), run: () => {
          this.ctx.savePrefs({ askProfileOnOpen: !this.ctx.prefs().askProfileOnOpen }); this.refresh();
        } });
        break;
      }
      case 'sources': {
        if (snap.sources.length === 0) rows.push({ label: tr('set.no_sources') });
        const errors = this.ctx.store.load<Record<string, string>>('source_errors', {});
        const fetched = this.ctx.store.load<Record<string, number>>('fetched', {});
        const results = this.ctx.store.load<Record<string, { added: number; removed: number }>>('source_results', {});
        for (const s of snap.sources) {
          const diagnosis = errors[s.id] ? diagnosticKey(this.ctx.core.raw, errors[s.id]) : null;
          const last = fetched[s.id] ? new Date(fetched[s.id] * 1000).toLocaleString() : tr('set.refresh_never');
          const counts = JSON.parse(this.ctx.core.raw.source_counts(s.id)) as { live: number; vod: number; series: number };
          const enabled = this.ctx.core.raw.source_enabled(s.id);
          const health = this.ctx.core.raw.source_health?.(enabled, fetched[s.id], !!errors[s.id], s.refresh_hours, Math.floor(Date.now() / 1000)) ?? (enabled ? 'working' : 'disabled');
          rows.push({
            label: s.name,
            value: `${tr('source.health.' + health)} · ${s.kind === 'xtream' ? tr('set.kind_xtream') : s.kind === 'm3u_file' ? tr('set.kind_m3u_file') : tr('set.kind_m3u_url')} · ${s.refresh_hours === 0 ? tr('set.refresh_manual') : s.refresh_hours === REFRESH_ON_OPEN ? tr('set.refresh_on_open') : tr('set.refresh_every', s.refresh_hours ?? 24)}`,
            hint: (errors[s.id] ? tr('set.source_error', diagnosis && diagnosis !== 'unknown' ? tr('diagnosis.' + diagnosis) : sourceErrorText(this.ctx.core.raw.sanitize_source_error?.(errors[s.id]) ?? errors[s.id])) : `${tr('set.last_refresh', last)}${results[s.id] ? ' · ' + tr('source.result', results[s.id].added, results[s.id].removed) : ''}`) + ` · ${tr('home.counts', counts)}. ${tr('set.source_actions', s.name)}`,
            run: () => this.sourceMenu(s.id, s.name),
            color: { yellow: () => this.removeSource(s.id, s.name) },
          });
        }
        if (snap.sources.length > 0) rows.push({
          label: tr('set.refresh_all'),
          run: () => { for (const source of enabledOnly(snap.sources, this.ctx.core.raw)) this.ctx.dispatch({ type: 'refresh_source', id: source.id }); },
        });
        if (snap.sources.length > 0) rows.push({ label: tr('source.enable_all'), run: () => {
          try { this.ctx.core.raw.enable_all_sources(); this.ctx.persistUser(); this.ctx.refresh(); this.refresh(); } catch { this.ctx.toast(tr('profile.error')); }
        } });
        rows.push({ label: '+ ' + tr('set.add_m3u_url'), run: () => this.addM3u() });
        if (canPickLocalFile()) rows.push({ label: '+ ' + tr('set.add_m3u_file'), run: () => this.addM3uFile() });
        rows.push({ label: '+ ' + tr('set.add_xtream'), run: () => this.addXtream() });
        break;
      }
      case 'relay': {
        if (!this.ctx.relay?.enabled) break;
        if (this.ctx.relay.paired) rows.push({ label: tr('relay.device'), run: () => this.ctx.modal.confirm(tr('relay.revoke'), () => { this.ctx.relay?.revoke(); this.refresh(); }) });
        rows.push({ label: '+ ' + tr('relay.pair'), run: () => this.pairPhone() });
        break;
      }
      case 'epg': {
        rows.push({
          label: tr('set.epg_shift'),
          value: String(snap.settings.epg_shift_hours),
          run: () =>
            this.ctx.modal.form(tr('set.epg_shift'), [{ key: 'h', label: tr('set.epg_shift'), value: String(snap.settings.epg_shift_hours), type: 'number' }], tr('common.save'), (v) => {
              const n = Number(v.h.replace(',', '.'));
              if (!Number.isFinite(n) || n < -24 || n > 24) return tr('form.required');
              set({ epg_shift_hours: n });
              this.ctx.refresh();
            }),
        });
        rows.push({ label: tr('set.epg_status', snap.counts.epg_matched), note: true });

        rows.push({ label: tr('epg.sources_title'), note: true, title: true });
        rows.push({ label: tr('epg.sources_hint'), note: true });
        rows.push({
          label: tr('epg.add_source'),
          run: () =>
            this.ctx.modal.form(
              tr('epg.add_source'),
              [
                { key: 'name', label: tr('epg.add_name') },
                { key: 'url', label: tr('epg.add_url'), type: 'url', required: true },
              ],
              tr('common.save'),
              (v) => {
                if (!/^https?:\/\//i.test(v.url.trim())) return tr('epg.bad_url');
                void this.ctx.epg.addSource(v.name.trim(), v.url.trim(), true).then(
                  () => this.ctx.refresh(),
                  (e) => this.ctx.toast(epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw)),
                );
              },
            ),
        });
        const epgSources = this.ctx.epg.sources();
        if (epgSources.length > 0) {
          const guideCounts = this.ctx.core.snapshot().counts;
          rows.push({ label: tr('epg.matched_count', guideCounts.epg_matched, guideCounts.live), note: true });
          rows.push({
            label: tr('epg.refresh_all'),
            value: this.ctx.epg.isRefreshing() ? '…' : undefined,
            run: () => {
              void this.ctx.epg.refreshAllEnabled().then(
                () => this.ctx.refresh(),
                (e) => this.ctx.toast(epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw)),
              );
            },
          });
          epgSources.forEach((src, i) => {
            const originTag = src.origin === 'auto_playlist' ? tr('epg.auto_badge') : tr('epg.manual_badge');
            const stateTag = src.enabled ? '' : ` · ${tr('epg.disabled_badge')}`;
            rows.push({
              label: `${i + 1}. ${src.name} [${originTag}${stateTag}]`,
              value: tr('epg.source_stats', src.channel_count, src.programme_count, this.fmtEpgOffset(src.offset_minutes)),
              hint: src.last_loaded_at ? tr('epg.last_update', new Date(src.last_loaded_at * 1000).toLocaleString()) : undefined,
              run: () => this.openEpgSourceMenu(src, i, epgSources.length),
            });
            if (src.last_error) {
              rows.push({
                label: tr('set.source_error', epgErrorText(src.last_error, this.ctx.core.raw)),
                note: true,
              });
            }
          });
        } else {
          rows.push({ label: tr('epg.source_empty'), note: true });
        }

        rows.push({ label: tr('epg.wishlist_title'), note: true, title: true });
        rows.push({ label: tr('epg.wishlist_hint'), note: true });
        rows.push({
          label: tr('epg.wishlist_add'),
          run: () =>
            this.ctx.modal.form(
              tr('epg.wishlist_add'),
              [{ key: 'kw', label: tr('epg.wishlist_prompt'), required: true }],
              tr('common.save'),
              (v) => {
                try {
                  this.ctx.epg.addWishlist(v.kw);
                  this.refresh();
                } catch (e) {
                  return epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw);
                }
              },
            ),
        });
        const wishes = this.ctx.epg.wishlist();
        if (wishes.length === 0) {
          rows.push({ label: tr('epg.wishlist_empty'), note: true });
        } else {
          for (const kw of wishes) {
            rows.push({
              label: `★ ${kw}`,
              value: tr('common.remove'),
              run: () => {
                this.ctx.epg.removeWishlist(kw);
                this.refresh();
              },
            });
          }
        }
        break;
      }
      case 'imdb': {
        // o trabalho de notas é do motor da página, que o casco fino não carrega
        if (isThinShell()) { rows.push({ label: tr('thin.ratings_unavailable'), note: true }); break; }
        const im = this.ctx.imdb;
        const st = im.state;
        const known = im.known();
        if (st.running) {
          rows.push({ label: tr('background.progress', clampPercent(st.fraction * 100)), note: true });
          imdbProgressLines(st).forEach((label, i) => rows.push({ label, note: true, loading: i === 0 }));
          rows.push({ label: tr('background.continue'), run: () => { this.area = 'sections'; this.paint(); } });
          rows.push({ label: tr('background.stop'), run: () => this.ctx.modal.confirm(tr('background.stop_hint'), () => im.cancel(), tr('background.stop')) });
        } else {
          rows.push({ label: tr('imdb.status', known, im.queue()), note: true });
          if (im.meta.auto || im.meta.updatedAt > 0) rows.push({ label: im.meta.auto && im.hasResume() ? (im.stopUntil() > Date.now() / 1000 ? tr('background.resume_at', new Date(im.stopUntil() * 1000).toLocaleString()) : tr(im.pausedByPlayer() ? 'background.paused' : 'imdb.waiting')) : im.meta.updatedAt > 0 ? tr('imdb.ready', new Date(im.meta.updatedAt * 1000).toLocaleDateString()) : tr('imdb.waiting'), note: true });
          rows.push({
            label: tr(im.meta.updatedAt > 0 ? 'imdb.update' : 'imdb.fetch'),
            value: this.imdbEstimate(false),
            run: () => this.runImdb(false),
          });
          rows.push({
            label: tr('imdb.redo'),
            hint: tr('imdb.redo_hint'),
            run: () => this.ctx.modal.confirm(tr('imdb.redo_hint'), () => this.runImdb(true), tr('imdb.redo')),
          });
          rows.push({
            label: tr('imdb.auto'),
            value: im.meta.auto ? tr('common.on') : tr('common.off'),
            run: () => {
              im.setAuto(!im.meta.auto);
              this.refresh();
            },
          });
          if (this.ctx.net.dev) {
            rows.push({
              label: tr('imdb.dev_dir'),
              value: this.ctx.prefs().imdbDir || '—',
              run: () =>
                this.ctx.modal.form(tr('imdb.dev_dir'), [{ key: 'dir', label: tr('imdb.dev_dir'), value: this.ctx.prefs().imdbDir ?? '', type: 'text' }], tr('common.save'), (v) => {
                  this.ctx.savePrefs({ imdbDir: v.dir.trim() });
                  this.refresh();
                }),
            });
          }
          if (st.error) rows.push({ label: tr('status.error', tr('imdb.title'), st.error), note: true });
          else if (st.upToDate) rows.push({ label: tr('imdb.up_to_date'), note: true });
          else if (im.meta.updatedAt > 0) rows.push({ label: tr('imdb.updated', new Date(im.meta.updatedAt * 1000).toLocaleDateString()), note: true });
        }
        if (isTizen()) rows.push({ label: tr('imdb.tizen_note'), note: true });
        rows.push({ label: tr('imdb.attribution'), note: true });
        rows.push({ label: tr('imdb.noncommercial'), note: true });
        rows.push({ label: tr('tmdb.attribution'), note: true });
        rows.push({ label: tr('tmdb.link'), value: tr('tmdb.link_hint'), note: true });
        break;
      }
      case 'tmdb': {
        if (isThinShell()) { rows.push({ label: tr('thin.ratings_unavailable'), note: true }); break; }
        const tm = this.ctx.tmdb;
        const st = tm.state;
        rows.push({ label: tr('tmdb.about'), note: true });
        if (!tm.supported) {
          rows.push({ label: tr('tmdb.unsupported'), note: true });
        } else if (st.running) {
          if (st.total) rows.push({ label: tr('background.progress', clampPercent(st.done * 100 / st.total)), note: true });
          rows.push({
            label: st.phase === 'ratings' ? tr('tmdb.running_ratings') : tr('tmdb.running_checking', st.done, st.total),
            note: true, loading: true,
          });
          rows.push({ label: tr('background.continue'), run: () => { this.area = 'sections'; this.paint(); } });
          rows.push({ label: tr('background.stop'), run: () => this.ctx.modal.confirm(tr('background.stop_hint'), () => tm.cancel(), tr('background.stop')) });
        } else {
          const hasUser = tm.hasUserKey();
          const hasDetail = tm.hasDetailKey();
          // a chave nunca é mostrada: só bolinhas (ou estado da chave embutida)
          rows.push({
            label: tr('tmdb.key'),
            value: hasUser ? '••••••••' : hasDetail ? tr('tmdb.server_automatic') : '—',
            run: () => this.askTmdbKey(),
          });
          if (hasDetail) {
            rows.push({ label: tr('tmdb.test'), run: () => this.testTmdbKey() });
            if (this.tmdbTest) rows.push({ label: this.tmdbTest, note: true, loading: this.tmdbTest === tr('tmdb.testing') });
          }
          if (tm.hasKey()) {
            const q = tm.queueCount(tm.meta.all);
            if (tm.meta.auto && tm.hasResume()) rows.push({ label: tm.stopUntil() > Date.now() / 1000 ? tr('background.resume_at', new Date(tm.stopUntil() * 1000).toLocaleString()) : tr(tm.pausedByPlayer() ? 'background.paused' : 'imdb.waiting'), note: true });
            else if (tm.readyAt() && (!tm.meta.auto || q === 0)) rows.push({ label: tr('imdb.ready', new Date(tm.readyAt() * 1000).toLocaleDateString()), note: true });
            if (hasUser) rows.push({ label: tr('tmdb.key_remove'), run: () => this.removeTmdbKey(), color: { yellow: () => this.removeTmdbKey() } });
            const c = tm.counts;
            rows.push({ label: tr('tmdb.confirmed', c.confirmed), note: true });
            if (tm.meta.auto && !tm.hasResume() && q > 0) rows.push({ label: tr('imdb.waiting'), note: true });
            if (q > 0) {
              const mins = Math.max(1, Math.ceil(tm.estimateSecs(q) / 60));
              rows.push({ label: tr('tmdb.estimate', q, mins), note: true });
            } else rows.push({ label: tr('tmdb.estimate_none'), note: true });
            rows.push({ label: tr('tmdb.run'), run: () => this.runTmdb(false) });
            rows.push({
              label: tr('tmdb.redo'),
              hint: tr('tmdb.redo_hint'),
              run: () => this.ctx.modal.confirm(tr('tmdb.redo_hint'), () => this.runTmdb(true), tr('tmdb.redo')),
            });
            rows.push({
              label: tr('tmdb.auto'),
              value: tm.meta.auto ? tr('common.on') : tr('common.off'),
              run: () => {
                tm.setAuto(!tm.meta.auto);
                this.refresh();
              },
            });
            rows.push({
              label: tr('tmdb.all'),
              value: tm.meta.all ? tr('common.on') : tr('common.off'),
              hint: tr('tmdb.all_hint'),
              run: () => {
                tm.setAll(!tm.meta.all);
                this.refresh();
              },
            });
          }
          if (st.error) rows.push({ label: tr('status.error', tr('tmdb.title'), st.error), note: true });
        }
        rows.push({ label: tr('tmdb.attribution'), note: true });
        rows.push({
          label: tr('tmdb.link'),
          value: tr('tmdb.link_hint'),
          run: () => {
            try {
              window.open(TMDB_SITE, '_blank', 'noopener');
            } catch {
              /* sem navegador (TV): o endereço fica visível ao lado */
            }
          },
        });
        break;
      }
      case 'player': {
        const position = this.ctx.prefs().videoPosition ?? 'auto';
        const positions = ['auto', 'normal', 'compat'] as const;
        rows.push({ label: tr('set.video_position'), value: tr('set.video_position_' + position), hint: tr('set.video_position_hint'), run: () => {
          this.ctx.modal.choose(tr('set.video_position'), positions.map(value => ({ label: tr('set.video_position_' + value), value, selected: value === position })), value => {
            this.ctx.savePrefs({ videoPosition: value }); this.ctx.playback.setVideoPosition(value); this.refresh();
          });
        } });
        rows.push({ label: tr('set.auto_next'), value: this.ctx.prefs().autoNextEpisode !== false ? tr('common.on') : tr('common.off'), run: () => { this.ctx.savePrefs({ autoNextEpisode: this.ctx.prefs().autoNextEpisode === false }); this.refresh(); } });
        const skipSec = this.ctx.prefs().manualSkipSeconds ?? 85;
        rows.push({
          label: tr('set.skip_intro_seconds'),
          value: skipSec > 0 ? `${skipSec} s` : tr('set.skip_intro_off'),
          run: () => {
            this.ctx.modal.choose(
              tr('set.skip_intro_seconds'),
              SKIP_INTRO_OPTIONS.map((v) => ({ label: v > 0 ? `${v} s` : tr('set.skip_intro_off'), value: v, selected: v === skipSec })),
              (v) => {
                this.ctx.savePrefs({ manualSkipSeconds: v });
                this.refresh();
              },
            );
          },
        });
        rows.push({ label: tr('set.invert_channels'), value: this.ctx.prefs().invertChannelKeys ? tr('common.on') : tr('common.off'), run: () => { this.ctx.savePrefs({ invertChannelKeys: !this.ctx.prefs().invertChannelKeys }); this.refresh(); } });
        rows.push({ label: tr('set.close_guide'), value: this.ctx.prefs().closeGuideOnSelect !== false ? tr('common.on') : tr('common.off'), run: () => { this.ctx.savePrefs({ closeGuideOnSelect: this.ctx.prefs().closeGuideOnSelect === false }); this.refresh(); } });
        const clockMode = this.ctx.prefs().playerClock ?? 'never';
        const clockModes = ['always', 'live', 'never'] as const;
        rows.push({
          label: tr('set.player_clock'),
          value: tr('set.player_clock_' + clockMode),
          run: () => {
            this.ctx.modal.choose(
              tr('set.player_clock'),
              clockModes.map((value) => ({ label: tr('set.player_clock_' + value), value, selected: value === clockMode })),
              (value) => {
                this.ctx.savePrefs({ playerClock: value, playerClockChosen: true });
                this.refresh();
              },
            );
          },
        });
        rows.push({ label: tr('set.shortcuts'), value: tr('set.profile_' + detectKeyProfile(this.ctx.core.raw, navigator.userAgent)), run: () => this.shortcuts() });
        rows.push({
          label: tr('set.buffer'),
          value: BUFFERS.find(b => b.value === snap.settings.buffer_ms) ? tr(BUFFERS.find(b => b.value === snap.settings.buffer_ms)!.key) : `${snap.settings.buffer_ms / 1000} s`,
          run: () =>
            this.ctx.modal.choose(
              tr('set.buffer'),
              BUFFERS.map((b) => ({ label: tr(b.key), value: b.value, selected: b.value === snap.settings.buffer_ms })),
              (b) => {
                set({ playback: { buffer_ms: b } });
                this.ctx.refresh();
              },
            ),
        });
        rows.push({
          label: tr('set.passthrough'),
          value: snap.settings.audio_passthrough ? tr('common.on') : tr('common.off'),
          run: () => {
            set({ playback: { audio_passthrough: !snap.settings.audio_passthrough } });
            this.ctx.refresh();
          },
        });
        this.audioRows(rows);
        const ua = this.ctx.prefs().userAgent;
        rows.push({
          label: tr('set.user_agent'),
          value: ua || '—',
          run: () =>
            this.ctx.modal.form(tr('set.user_agent'), [{ key: 'ua', label: 'User-Agent', value: ua }], tr('common.save'), (v) => {
              this.ctx.savePrefs({ userAgent: v.ua });
              this.refresh();
            }),
        });
        break;
      }
      case 'recording': {
        const rec = this.ctx.recorder;
        if (!rec || rec.isChildProfile()) break;
        const rp = rec.prefs();
        const activeStorage =
          (rp.storage_id ? this.recStorages.find((s) => s.id === rp.storage_id) : undefined) ?? this.recStorages[0];
        if (this.recStorages.length === 0 && !this.recSummaryText) {
          this.recSummaryText = ' ';
          void Promise.all([rec.storages(), rec.storageSummary()]).then(([roots, sum]) => {
            this.recStorages = roots;
            const limitTxt = sum.limit_mb > 0 ? fmtBytes(sum.limit_mb * 1024 * 1024) : tr('rec.limit_unlimited');
            this.recSummaryText = tr('rec.summary', fmtBytes(sum.used_bytes), limitTxt, fmtBytes(sum.free_bytes));
            if (SECTIONS[this.secIdx].id === 'recording') this.refresh();
          });
        }
        rows.push({
          label: tr('rec.enable'),
          value: rp.enabled && rp.notice_accepted ? tr('common.on') : tr('common.off'),
          hint: tr('rec.notice_body'),
          run: () => {
            if (rp.enabled && rp.notice_accepted) {
              try { rec.savePrefs({ enabled: false }); this.refresh(); } catch { this.ctx.toast(tr('profile.child_pin_required')); }
              return;
            }
            const enableNow = () => {
              try { rec.savePrefs({ enabled: true }); this.refresh(); } catch { this.ctx.toast(tr('profile.child_pin_required')); }
            };
            if (rp.notice_accepted) { enableNow(); return; }
            this.ctx.askRecordingNotice?.(() => enableNow());
          },
        });
        rows.push({
          label: tr('rec.notice_row'),
          value: tr(rp.notice_accepted ? 'rec.notice_accepted' : 'rec.notice_not_accepted'),
          run: () => {
            if (rp.notice_accepted) {
              this.ctx.modal.choose(tr('rec.notice_title'), [{ label: tr('rec.notice_body'), value: 'ok' }], () => {});
            } else {
              this.ctx.askRecordingNotice?.(() => this.refresh());
            }
          },
        });
        rows.push({
          label: tr('rec.storage'),
          value: activeStorage ? `${storageName(activeStorage)} (${tr('rec.storage_free', fmtBytes(activeStorage.freeBytes))})` : tr('rec.storage_none'),
          run: () => {
            void rec.storages().then((roots) => {
              this.recStorages = roots;
              if (!roots.length) { this.ctx.toast(tr('rec.storage_none')); return; }
              this.ctx.modal.choose(
                tr('rec.storage'),
                roots.map((r) => ({
                  label: `${storageName(r)} (${tr('rec.storage_free', fmtBytes(r.freeBytes))})`,
                  value: r.id,
                  selected: r.id === (rp.storage_id ?? roots[0].id),
                })),
                (storageId) => {
                  try { rec.savePrefs({ storage_id: storageId }); this.refresh(); } catch { this.ctx.toast(tr('profile.child_pin_required')); }
                },
              );
            });
          },
        });
        const limitVal = rp.limit_mb > 0 ? fmtBytes(rp.limit_mb * 1024 * 1024) : tr('rec.limit_unlimited');
        rows.push({
          label: tr('rec.limit'),
          value: limitVal,
          run: () => {
            this.ctx.modal.choose(
              tr('rec.limit'),
              RECORDING_LIMIT_OPTIONS_MB.map((mb) => ({
                label: mb > 0 ? fmtBytes(mb * 1024 * 1024) : tr('rec.limit_unlimited'),
                value: mb,
                selected: mb === rp.limit_mb,
              })),
              (mb) => {
                try { rec.savePrefs({ limit_mb: mb }); this.recSummaryText = ''; this.refresh(); } catch { this.ctx.toast(tr('profile.child_pin_required')); }
              },
            );
          },
        });
        const listCount = rec.list().length;
        rows.push({
          label: tr('rec.open_list'),
          value: String(listCount),
          hint: this.recSummaryText.trim() || undefined,
          run: () => this.ctx.go('recordings'),
        });
        const noteKey =
          rec.backend.kind === 'android'
            ? 'rec.platform_note_android'
            : rec.backend.kind === 'tizen'
              ? 'rec.platform_note_tizen'
              : 'rec.platform_note_unavailable';
        rows.push({ label: tr(noteKey), note: true });
        rows.push({ label: tr('rec.schedule_app_open_hint'), note: true });
        break;
      }
      case 'network': {
        const p = this.ctx.prefs();
        const names: Record<DnsMode, string> = { system: tr('set.dns_system'), google: tr('set.dns_google'), cloudflare: tr('set.dns_cloudflare'), custom: tr('set.dns_custom') };
        rows.push({
          label: tr('set.dns'),
          value: names[p.dnsMode] + (p.dnsMode === 'custom' && p.dnsCustom ? ` (${p.dnsCustom})` : ''),
          run: () =>
            this.ctx.modal.choose(
              tr('set.dns'),
              DNS_MODES.map((m) => ({ label: names[m], value: m, selected: m === p.dnsMode })),
              (m) => {
                if (m === 'custom') this.askCustomDns();
                else {
                  this.ctx.savePrefs({ dnsMode: m });
                  this.refresh();
                }
              },
            ),
        });
        if (p.dnsMode === 'custom') rows.push({ label: tr('set.dns_custom_value'), value: p.dnsCustom || '—', run: () => this.askCustomDns() });
        if (this.ctx.net.dev) rows.push({ label: tr('set.dns_dev_help'), note: true });
        else {
          rows.push({ label: tr('set.dns_tv_help1'), note: true });
          rows.push({ label: tr('set.dns_tv_help2'), note: true });
          rows.push({ label: tr('set.dns_tv_help3'), note: true });
        }
        break;
      }
      case 'parental': {
        if (!snap.has_pin) {
          rows.push({ label: tr('set.pin_set'), run: () => this.setPin() });
        } else {
          rows.push({ label: snap.unlocked ? tr('set.pin_lock') : tr('set.pin_unlock'), run: () => this.toggleLock() });
          rows.push({ label: tr('set.pin_change'), run: () => this.withPin(pin => this.setPin(pin)) });
          rows.push({ label: tr('set.pin_cats'), run: () => this.withPin(() => this.lockCategories()) });
          rows.push({ label: tr('set.pin_remove'), run: () => this.withPin(pin => this.removePin(pin)) });
        }
        break;
      }
      case 'look': {
        const p = this.ctx.prefs();
        const langMode = p.langMode ?? 'auto';
        const langLabel = (l: Lang) => (l === 'pt-BR' ? tr('set.lang_pt') : l === 'en' ? tr('set.lang_en') : tr('set.lang_es'));
        rows.push({
          label: tr('set.language'),
          value: langMode === 'auto' ? `${tr('set.lang_auto')} (${snap.settings.language})` : langLabel(langMode),
          run: () =>
            this.ctx.modal.choose<'auto' | Lang>(
              tr('set.language'),
              [
                { label: tr('set.lang_auto'), value: 'auto', selected: langMode === 'auto' },
                ...(['pt-BR', 'en', 'es'] as Lang[]).map((l) => ({ label: langLabel(l), value: l, selected: langMode === l })),
              ],
              (choice) => {
                this.ctx.savePrefs({ langMode: choice });
                const applyLang = (l: Lang) => {
                  this.ctx.dispatch({ type: 'set_language', lang: l });
                  setLang(l);
                  this.ctx.go('settings');
                };
                if (choice === 'auto') {
                  const fallback = browserDeviceLang();
                  readTizenLocale((loc) => applyLang(loc ? mapLocaleToLang(loc) : fallback));
                } else {
                  applyLang(choice);
                }
              },
            ),
        });
        const themeNames: Record<ThemePref, string> = {
          dark: tr('set.theme_dark'),
          light: tr('set.theme_light'),
          auto: tr('set.theme_auto'),
        };
        const curTheme: ThemePref = p.theme ?? 'dark';
        rows.push({
          label: tr('set.theme'),
          value: themeNames[curTheme],
          run: () =>
            this.ctx.modal.choose<ThemePref>(
              tr('set.theme'),
              THEME_PREFS.map((t) => ({ label: themeNames[t], value: t, selected: t === curTheme })),
              (t) => {
                this.ctx.savePrefs({ theme: t });
                applyTheme(t);
                this.refresh();
              },
            ),
        });
        rows.push({
          label: tr('set.light'),
          value: snap.settings.light_mode ? tr('common.on') : tr('common.off'),
          hint: tr('set.light_hint2'),
          run: () => {
            this.ctx.dispatch({ type: 'set_light_mode', on: !snap.settings.light_mode });
            this.ctx.refresh();
          },
        });
        rows.push({
          label: tr('set.reopen_live'),
          value: p.reopenLastLive ? tr('common.on') : tr('common.off'),
          run: () => {
            this.ctx.savePrefs({ reopenLastLive: !this.ctx.prefs().reopenLastLive });
            this.refresh();
          },
        });
        if (isTizen()) {
          rows.push({
            label: tr('set.smart_hub_preview'),
            value: p.smartHubPreview ? tr('common.on') : tr('common.off'),
            hint: tr('set.smart_hub_preview_hint'),
            run: () => {
              this.ctx.savePrefs({ smartHubPreview: !this.ctx.prefs().smartHubPreview });
              this.ctx.persistUser();
              this.refresh();
            },
          });
        }
        break;
      }
      case 'account': {
        this.accountRows(rows);
        break;
      }
      case 'backup': {
        this.cloudBackupRows(rows);
        if (this.ctx.core.raw.clear_recommendation_history) rows.push({ label: tr('recommend.clear'), run: () => this.ctx.modal.confirm(tr('recommend.clear_confirm'), () => { this.ctx.core.raw.clear_recommendation_history?.(Math.floor(Date.now() / 1000)); this.ctx.persistUser(); this.ctx.toast(tr('recommend.cleared')); this.ctx.refresh(); }) });
        rows.push({ label: tr('set.export'), run: () => this.exportConfig() });
        rows.push({
          label: tr('set.import_url'),
          run: () =>
            this.ctx.modal.form(tr('set.import_url'), [{ key: 'url', label: 'URL', type: 'url', required: true }], tr('common.ok'), (v) => {
              this.ctx.net.fetchText(v.url, { timeoutMs: 20_000 }).then(
                (txt) => this.importConfig(txt),
                (e) => this.ctx.toast(String(e instanceof Error ? e.message : e)),
              );
            }),
        });
        rows.push({
          label: tr('set.import_last'),
          run: () => {
            const j = this.ctx.store.load<string>('backup', '');
            if (!j) this.ctx.toast(tr('common.none'));
            else this.importConfig(j);
          },
        });
        rows.push({ label: tr('set.backup_note'), note: true });
        break;
      }
      case 'news': {
        const on = this.ctx.prefs().announcements !== false;
        rows.push({ label: tr('news.fetch'), value: on ? tr('common.on') : tr('common.off'), run: () => { this.ctx.savePrefs({ announcements: !on }); this.refresh(); } });
        const news = this.ctx.announcements;
        const items = news?.current() ?? [];
        const fresh = news?.unseen('info').map(a => a.id) ?? [];
        for (const item of items) rows.push({
          label: announcementText(item.title, getLang()),
          run: () => showAnnouncement(this.ctx.modal, item, () => { news?.markSeen([item.id]); this.refresh(); }),
        });
        if (!items.length) rows.push({ label: tr('news.none'), note: true });
        rows.push({ label: tr('news.privacy'), note: true });
        // a lista está na tela: os informativos contam como vistos e o ponto do menu some
        if (fresh.length) news?.markSeen(fresh);
        break;
      }
      case 'about': {
        rows.push(...aboutRows(snap.counts, () => this.clearCache()));
        break;
      }
    }
    this.rowIdx = realignRowFocus(
      this.rows.map((r) => r.label),
      this.rowIdx,
      rows.map((r) => r.label),
      rows.map((r) => !!r.run),
      this.lastSec !== this.secIdx,
    );
    this.lastSec = this.secIdx;
    this.rows = rows;
  }

  /** Índice da seção pedida por atalho; -1 se não há pedido ou se o perfil não a mostra. */
  private shortcutSection(section?: string): number {
    const i = SECTIONS.findIndex((s) => s.id === section);
    return i >= 0 && !this.sectionHidden(i) ? i : -1;
  }

  private sectionHidden(i: number): boolean {
    return SECTIONS[i]?.id === 'recording' && (isDesktopShell() || (this.ctx.recorder?.isChildProfile() ?? false));
  }

  private stepSection(from: number, dir: -1 | 1): number {
    let i = from + dir;
    while (i >= 0 && i < SECTIONS.length && this.sectionHidden(i)) i += dir;
    return i >= 0 && i < SECTIONS.length ? i : from;
  }

  private paint(): void {
    if (this.sectionHidden(this.secIdx)) {
      this.secIdx = Math.max(0, SECTIONS.findIndex((_, i) => !this.sectionHidden(i)));
      this.buildRows();
    }
    this.secEls.forEach((el, i) => {
      el.style.display = this.sectionHidden(i) ? 'none' : '';
      el.classList.toggle('current', i === this.secIdx);
      el.classList.toggle('focus', this.zone === 'content' && this.area === 'sections' && i === this.secIdx);
      el.style.color = !isDesktopUi() && i === this.secIdx ? 'var(--accent)' : '';
    });
    const newsAt = SECTIONS.findIndex(s => s.id === 'news');
    const dot = this.ctx.announcements?.unseen('info').length ? ' •' : '';
    if (this.secEls[newsAt]) this.secEls[newsAt].textContent = tr('news.title') + dot;
    const previousScroll = this.panel.scrollTop;
    clear(this.panel);
    const box = h('div');
    this.rows.forEach((r, i) => box.appendChild(this.rowEl(r, i)));
    const cur = this.rows[this.rowIdx];
    if (this.area === 'rows' && cur?.hint) box.appendChild(h('div', { class: 'muted settings-hint', text: cur.hint }));
    this.panel.appendChild(box);
    this.panel.scrollTop = previousScroll;
    const target = this.area === 'sections' ? this.secEls[this.secIdx] : box.children[this.rowIdx] as HTMLElement;
    const viewport = this.area === 'sections' ? this.list : this.panel;
    if (this.zone === 'content' && target) this.reveal(viewport, target);
    this.updateThumb(this.list, this.sectionThumb);
    this.updateThumb(this.panel, this.rowThumb);
  }

  private reveal(viewport: HTMLElement, target: HTMLElement): void {
    const top = target.offsetTop - viewport.offsetTop;
    // notas e dica depois da última linha acionável não recebem foco: vai até o fim, sem tirar a linha da tela
    if (this.area === 'rows' && !this.rows.slice(this.rowIdx + 1).some((r) => r.run)) {
      viewport.scrollTop = viewport.scrollHeight;
      if (viewport.scrollTop > top) viewport.scrollTop = top;
      return;
    }
    viewport.scrollTop = scrollPositionForFocus(viewport.scrollTop, viewport.clientHeight - (isFluidUi() ? 0 : MORE_H), top, target.offsetHeight);
  }

  private updateThumb(viewport: HTMLElement, thumb: HTMLElement): void {
    const height = viewport.clientHeight;
    const total = viewport.scrollHeight;
    const metrics = scrollbarMetrics(height, total, viewport.scrollTop);
    thumb.style.height = metrics.size + 'px';
    thumb.style.top = metrics.top + 'px';
    thumb.style.display = total > height ? 'block' : 'none';
    // faixa "há mais abaixo": a lista nunca termina num item cortado sem aviso
    viewport.parentElement?.classList.toggle('more', total - viewport.scrollTop - height > 1);
  }

  /** Linha de configuração com ponteiro: passar por cima foca, clicar executa. */
  private rowEl(r: Row, i: number): HTMLElement {
    if (r.loading) return h('div', { class: 'setting-loading' }, loadingIndicator(r.label, true));
    if (r.note) return h('div', { class: r.title ? 'note note-title' : 'note', text: r.label });
    const focused = this.zone === 'content' && this.area === 'rows' && i === this.rowIdx;
    const line = r.logo
      ? h(
          'div',
          { class: 'setting setting-tmdb focusable' + (focused ? ' focus' : '') + (r.disabled ? ' disabled' : '') },
          h('img', { class: 'tmdb-logo', attrs: { src: r.logo, alt: 'TMDB' } }),
          h(
            'div',
            { class: 'tmdb-credit-body' },
            h('div', { class: 'tmdb-credit-text', text: r.label }),
            r.value ? h('div', { class: 'val tmdb-credit-url', text: r.value }) : null,
          ),
        )
      : h(
          'div',
          { class: 'setting focusable' + (focused ? ' focus' : '') + (r.disabled ? ' disabled' : '') },
          r.avatar ? avatarImage(r.avatar) : null,
          h('span', { class: 'ell', text: r.label }),
          h('span', { class: 'val ell' + (r.value === tr('common.on') ? ' on' : ''), style: { maxWidth: '560px' }, text: r.value ?? '' }),
        );
    if (r.disabled) line.setAttribute('aria-disabled', 'true');
    if (r.run) {
      line.addEventListener('mouseenter', () => {
        this.enterContent();
        if (this.area === 'rows' && this.rowIdx === i) return;
        this.area = 'rows';
        this.rowIdx = i;
        this.paint();
      });
      line.addEventListener('click', () => {
        this.area = 'rows';
        this.rowIdx = i;
        r.run?.();
        this.paint();
      });
    }
    return line;
  }

  // ------------------------------------------------------------------ ações

  /** OK na fonte: atualizar, servidor alternativo ou remover. */
  private sourceMenu(id: string, name: string): void {
    const alt = (this.ctx.prefs().altServers ?? {})[id];
    this.ctx.modal.choose<'refresh' | 'edit' | 'interval' | 'alt' | 'format' | 'remove' | 'categories' | 'toggle' | 'only'>(
      `${tr('set.source_menu')}: ${name}`,
      [
        { label: this.ctx.store.load<Record<string, string>>('source_errors', {})[id] ? tr('player.retry') : tr('set.refresh_now'), value: 'refresh' },
        { label: tr('set.edit_source'), value: 'edit' },
        { label: tr('set.refresh_interval'), value: 'interval' },
        { label: tr('categories.organize'), value: 'categories' },
        { label: tr(this.ctx.core.raw.source_enabled(id) ? 'source.disable' : 'source.enable'), value: 'toggle' },
        { label: tr('source.only'), value: 'only' },
        { label: tr('set.alt_edit') + (alt ? `  (${tr('set.alt_value', alt)})` : ''), value: 'alt' },
        ...(this.ctx.snap().sources.find(s => s.id === id)?.kind === 'xtream' ? [{ label: tr('player.format'), value: 'format' as const }] : []),
        { label: tr('common.remove'), value: 'remove', danger: true, divider: true },
      ],
      (v) => {
        if (v === 'refresh') { if (this.ctx.core.raw.source_enabled(id)) this.ctx.dispatch({ type: 'refresh_source', id }); else this.ctx.toast(tr('source.off_notice')); }
        else if (v === 'edit') this.editSource(id);
        else if (v === 'interval') this.editRefreshInterval(id, name);
        else if (v === 'categories') this.ctx.modal.choose(tr('categories.organize'), ['live', 'vod', 'series'].map(kind => ({ label: tr(kind === 'live' ? 'nav.live' : kind === 'vod' ? 'nav.movies' : 'nav.series'), value: kind })), kind => this.organizeCategories(id, kind, false, []));
        else if (v === 'toggle' || v === 'only') {
          try {
            if (v === 'only') this.ctx.core.raw.use_only_source(id);
            else this.ctx.core.raw.set_source_enabled(id, !this.ctx.core.raw.source_enabled(id));
            this.ctx.persistUser(); this.ctx.refresh(); this.refresh();
          } catch { this.ctx.toast(tr('profile.error')); }
        }
        else if (v === 'alt') this.editAlt(id, name);
        else if (v === 'format') this.ctx.modal.choose(tr('player.format'), ['ts', 'hls'].map(format => ({ label: format.toUpperCase(), value: format as 'ts' | 'hls', selected: (this.ctx.prefs().xtreamFormats?.[id] ?? 'ts') === format })), format => { const p = this.ctx.prefs(); this.ctx.savePrefs({ xtreamFormats: { ...p.xtreamFormats, [id]: format } }); });
        else this.removeSource(id, name);
      },
    );
  }

  private organizeCategories(source: string, kind: string, showHidden: boolean, selected: string[]): void {
    let items: { id: string; name: string; hidden: boolean }[];
    try { items = JSON.parse(this.ctx.core.raw.organize_categories(source, kind, showHidden)) as typeof items; }
    catch { this.ctx.toast(tr('profile.error')); return; }
    const actions = ['hide', 'show', 'up', 'down', 'top'];
    this.ctx.modal.choose(tr('categories.organize'), [
      { label: tr(showHidden ? 'categories.hide_hidden' : 'categories.show_hidden'), value: 'toggle' },
      ...actions.map(action => ({ label: tr('categories.' + action), value: 'action:' + action })),
      ...items.map((item, i) => ({ label: (selected.indexOf(item.id) >= 0 ? '✓ ' : '○ ') + item.name + (item.hidden ? ' · ' + tr('common.off') : ''), value: 'item:' + i })),
    ], value => {
      if (value === 'toggle') { this.organizeCategories(source, kind, !showHidden, selected); return; }
      if (value.indexOf('item:') === 0) {
        const id = items[Number(value.slice(5))].id;
        const next = selected.indexOf(id) >= 0 ? selected.filter(x => x !== id) : selected.concat([id]);
        this.organizeCategories(source, kind, showHidden, next); return;
      }
      try {
        this.ctx.core.raw.organize_categories_batch(source, kind, JSON.stringify(selected), value.slice(7));
        this.ctx.persistUser(); this.ctx.refresh();
        this.organizeCategories(source, kind, showHidden, []);
      } catch { this.ctx.toast(tr('profile.error')); }
    });
  }

  private editRefreshInterval(id: string, name: string): void {
    this.ctx.modal.choose<number>(`${tr('set.refresh_interval')}: ${name}`, [
      { label: tr('set.refresh_on_open'), value: REFRESH_ON_OPEN },
      ...[6, 12, 24, 48].map((hours) => ({ label: tr('set.refresh_every', hours), value: hours })),
      { label: tr('set.refresh_manual'), value: 0 },
    ], (hours) => {
      const sources = isThinShell() ? this.ctx.snap().sources as SourceRecord[] : this.ctx.store.load<SourceRecord[]>('sources', []);
      const next = sources.map((source) => source.id === id ? { ...source, refresh_hours: hours } : source);
      if (!isThinShell()) this.ctx.store.save('sources', next);
      this.ctx.dispatch({ type: 'sources_loaded', sources: next });
      this.refresh();
    });
  }

  /**
   * Edita a lista cadastrada sem recadastrar: o formulário abre com os dados atuais. A senha guardada
   * nunca volta para a tela (campo vazio): só é trocada se a pessoa digitar outra.
   */
  editSource(id: string, focusKey?: string): void {
    if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
    const rec = this.sourceRecord(id);
    if (!rec) return;
    // no casco fino a senha guardada não vem para a página: basta saber que existe
    const stored: Secrets = isThinShell()
      ? (rec.secret_ref ? { [rec.secret_ref]: '*' } : {})
      : this.ctx.store.load<Secrets>('secrets', {});
    const hasPass = !!(rec.secret_ref && stored[rec.secret_ref]);
    const fields: FormField[] = editFields(rec, hasPass, (this.ctx.prefs().altServers ?? {})[id]).map((f) => f.key === 'hours'
      ? refreshField(Number(f.value))
      : { key: f.key, label: tr(f.labelKey), type: f.type, value: f.value, required: f.required, advanced: f.key === 'ua' || f.key === 'alt', warn: f.key === 'url' ? cleartextWarning : undefined });
    this.ctx.modal.form(`${tr('set.edit_source')} — ${rec.name}`, fields, tr('common.save'), (v) => {
      const r = applyEdit(rec, v, isThinShell() ? stored : this.ctx.store.load<Secrets>('secrets', {}));
      if ('error' in r) return tr(r.error);
      const ref = r.next.secret_ref;
      // no casco fino só a senha nova fica na página, e apenas até a ação levá-la ao cofre
      const pass = isThinShell() ? v.pass || undefined : ref ? r.secrets[ref] : undefined;
      const save = (): void => {
        const old = (this.ctx.prefs().altServers ?? {})[id];
        // trocou de servidor ou usuário sem mexer no alternativo: ele era da conta anterior
        const stale = !!old && altOwner(rec) !== altOwner(r.next) && r.alt === normalizeAltServer(old);
        const alt = stale ? null : r.alt;
        this.commitSource(r.next, undefined, () => { if (alt !== undefined) this.setAlt(id, alt, r.next); },
          ref && pass !== undefined ? { [ref]: pass } : undefined);
        this.ctx.toast(tr(stale ? 'set.alt_removed' : 'set.source_saved'));
      };
      const hidden = !!(rec as SourceRecord & { url_redacted?: boolean }).url_redacted;
      // depois que o formulário fecha, senão a confirmação seria fechada junto
      if (isThinShell() && losesHiddenSecret(rec.url, hidden, v.url ?? rec.url)) {
        window.setTimeout(() => this.ctx.modal.confirm(tr('set.url_hidden_lost'), save), 0);
      } else save();
    }, undefined, focusKey);
  }

  private setAlt(id: string, alt: string | null, source: SourceRecord | undefined = this.sourceRecord(id)): void {
    const prefs = this.ctx.prefs();
    const map = { ...(prefs.altServers ?? {}) };
    const owners = { ...(prefs.altOwners ?? {}) };
    if (alt) map[id] = alt;
    else delete map[id];
    if (alt && source) owners[id] = altOwner(source);
    else delete owners[id];
    this.ctx.savePrefs({ altServers: map, altOwners: owners });
  }

  private editAlt(id: string, name: string): void {
    const cur = (this.ctx.prefs().altServers ?? {})[id] ?? '';
    this.ctx.modal.form(`${tr('set.alt_edit')} — ${name}`, [{ key: 'alt', label: tr('form.alt'), value: cur }], tr('common.save'), (v) => {
      const alt = normalizeAltServer(v.alt);
      if (v.alt && !alt) return tr('set.alt_bad');
      this.setAlt(id, alt);
      this.ctx.toast(tr('set.alt_saved'));
      this.refresh();
    });
  }

  private askCustomDns(): void {
    const p = this.ctx.prefs();
    this.ctx.modal.form(tr('set.dns_custom_value'), [{ key: 'v', label: tr('set.dns_custom_value'), value: p.dnsCustom, required: true }], tr('common.save'), (v) => {
      if (!customDnsKind(v.v)) return tr('set.dns_custom_bad');
      this.ctx.savePrefs({ dnsMode: 'custom', dnsCustom: v.v.trim() });
      this.refresh();
    });
  }

  private removeSource(id: string, name: string): void {
    if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
    this.ctx.modal.confirm(tr('confirm.remove', name), () => {
      if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
      this.ctx.dispatch({ type: 'remove_source', id });
      this.forgetRemovedSource(id);
      // grava a marca da exclusão junto com os dados
      this.ctx.persistUser();
      this.ctx.refresh();
    });
  }

  /** O que a casca guarda de uma lista, depois de o núcleo apagá-la. */
  private forgetRemovedSource(id: string): void {
    this.setAlt(id, null);
    const prefs = this.ctx.prefs();
    const formats = { ...prefs.xtreamFormats }; delete formats[id];
    const channels = { ...prefs.xtreamChannelFormats };
    for (const key of Object.keys(channels)) if (key.startsWith(id + ':')) delete channels[key];
    this.ctx.savePrefs({ xtreamFormats: formats, xtreamChannelFormats: channels });
    this.ctx.sourceRemoved?.(id);
    this.ctx.loader.forget(id);
    const fetched = this.ctx.store.load<Record<string, number>>('fetched', {});
    if (id in fetched) {
      delete fetched[id];
      this.ctx.store.save('fetched', fetched);
    }
    const secrets = this.ctx.store.load<Secrets>('secrets', {});
    delete secrets['src:' + id];
    this.ctx.store.save('secrets', secrets);
  }

  private isPlaying(): boolean {
    return this.ctx.snap().screen === 'player' || ['loading', 'buffering', 'playing', 'paused'].includes(this.ctx.playback?.state ?? 'idle');
  }

  /** Registro da lista para editar: no casco fino quem guarda é o núcleo (endereço sem segredos). */
  private sourceRecord(id: string): SourceRecord | undefined {
    if (!isThinShell()) return this.ctx.store.load<SourceRecord[]>('sources', []).find((s) => s.id === id);
    const found = this.ctx.snap().sources.find((s) => s.id === id) as SourceRecord | undefined;
    return found && { ...found, secret_ref: found.kind === 'xtream' ? 'src:' + id : null };
  }

  private commitSource(src: SourceRecord, content?: string, after?: () => void, password?: Secrets): void {
    void withLoading(tr('loading.add_source'), () => {
      const errs = this.ctx.store.load<Record<string, string>>('source_errors', {});
      if (src.id in errs) { delete errs[src.id]; this.ctx.store.save('source_errors', errs); }
      // junto com a lista nova: uma atualização em curso nunca manda a senha nova ao servidor antigo
      if (password) this.ctx.store.save('secrets', { ...this.ctx.store.load<Secrets>('secrets', {}), ...password });
      if (isThinShell()) {
        const secrets = this.ctx.store.load<Secrets>('secrets', {});
        const thin = thinSourceAction(src, secrets, content);
        if (thin.secretsChanged) this.ctx.store.save('secrets', secrets);
        this.ctx.dispatch(thin.action);
      } else this.ctx.dispatch({ type: 'add_source', source: src });
      // só depois: o núcleo apaga o alternativo anterior ao receber a lista nova
      after?.();
      this.ctx.refresh();
    }).catch((e) => this.ctx.toast(String(e instanceof Error ? e.message : e)));
  }

  addM3u(): void {
    this.ctx.modal.form(
      tr('set.add_m3u_url'),
      [
        { key: 'name', label: tr('form.name'), required: true },
        { key: 'url', label: tr('form.url'), type: 'url', required: true, warn: cleartextWarning },
        refreshField(REFRESH_ON_OPEN),
        { key: 'ua', label: tr('form.ua'), advanced: true },
        { key: 'alt', label: tr('form.alt'), advanced: true },
      ],
      tr('form.submit'),
      (v) => {
        if (!/^https?:\/\//i.test(v.url)) return tr('form.required');
        if (![0, 1, 6, 12, 24, 48].includes(Number(v.hours))) return tr('set.refresh_invalid');
        const alt = normalizeAltServer(v.alt);
        if (v.alt && !alt) return tr('set.alt_bad');
        const id = newId();
        if (alt) this.setAlt(id, alt);
        this.commitSource({
          id,
          name: v.name,
          kind: 'm3u_url',
          url: v.url,
          username: null,
          secret_ref: null,
          user_agent: v.ua || null,
          refresh_hours: Number(v.hours),
        });
      },
    );
  }

  /** Arquivo local: em DEV por caminho do disco; fora da TV também por seletor de arquivo do navegador. */
  addM3uFile(): void {
    // no computador a casca abre o diálogo do sistema e importa a lista
    if (isDesktopUi()) {
      shellCall('openPlaylist');
      return;
    }
    const dev = this.ctx.net.dev;
    const fields = [{ key: 'name', label: tr('form.name'), required: true }];
    if (dev) fields.push({ key: 'path', label: tr('form.path'), required: false } as never);
    this.ctx.modal.form(tr('set.add_m3u_file'), fields, tr('form.submit'), (v) => {
      const id = newId();
      if (dev && v.path) {
        this.commitSource({ id, name: v.name, kind: 'm3u_file', url: v.path, username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN });
        return;
      }
      this.pickFile(id, v.name);
    });
  }

  private pickFile(id: string, name: string): void {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.m3u,.m3u8,.txt';
    input.style.display = 'none';
    input.onchange = () => {
      const f = input.files?.[0];
      if (!f) return;
      void withLoading(tr('loading.read_file'), async () => {
        const buf = await readBlobArrayBuffer(f);
        const content = isThinShell() ? new TextDecoder().decode(new Uint8Array(buf)) : undefined;
        if (content === undefined) await this.ctx.loader.storeUpload(id, new Uint8Array(buf));
        this.commitSource({ id, name, kind: 'm3u_file', url: f.name, username: null, secret_ref: null, user_agent: null, refresh_hours: REFRESH_ON_OPEN }, content);
      }).catch((e) => this.ctx.toast(String(e instanceof Error ? e.message : e)));
    };
    document.body.appendChild(input);
    input.click();
  }

  addXtream(): void {
    this.ctx.modal.form(
      tr('set.add_xtream'),
      [
        { key: 'name', label: tr('form.name'), required: true },
        { key: 'server', label: tr('form.server'), type: 'url', required: true, warn: cleartextWarning },
        { key: 'user', label: tr('form.user'), required: true },
        { key: 'pass', label: tr('form.pass'), type: 'password', required: true },
        refreshField(REFRESH_ON_OPEN),
        { key: 'alt', label: tr('form.alt'), advanced: true },
      ],
      tr('form.submit'),
      (v) => {
        if (!/^https?:\/\//i.test(v.server)) return tr('form.required');
        if (![0, 1, 6, 12, 24, 48].includes(Number(v.hours))) return tr('set.refresh_invalid');
        const alt = normalizeAltServer(v.alt);
        if (v.alt && !alt) return tr('set.alt_bad');
        const id = newId();
        if (alt) this.setAlt(id, alt);
        const ref = 'src:' + id;
        const secrets = this.ctx.store.load<Secrets>('secrets', {});
        secrets[ref] = v.pass;
        this.ctx.store.save('secrets', secrets);
        this.commitSource({
          id,
          name: v.name,
          kind: 'xtream',
          url: v.server.replace(/\/+$/, ''),
          username: v.user,
          secret_ref: ref,
          user_agent: null,
          refresh_hours: Number(v.hours),
        });
      },
    );
  }

  // --------------------------------------------------------------- parental

  private childCategories(profile: string, pin: string, json: string): void {
    type Grant = { source: string; kind: string; id: string; name: string; allowed: boolean };
    const items = JSON.parse(json) as Grant[];
    if (!items.length) { this.ctx.toast(tr('set.no_sources')); return; }
    this.ctx.modal.choose(tr('profile.child_categories'), items.map((item, i) => ({
      label: (item.allowed ? '✓ ' : '○ ') + (this.ctx.snap().sources.find(s => s.id === item.source)?.name ?? item.source) + ' · ' + tr(item.kind === 'live' ? 'nav.live' : item.kind === 'vod' ? 'nav.movies' : 'nav.series') + ' · ' + item.name,
      value: i,
    })), index => {
      const item = items[index];
      try {
        this.ctx.core.raw.set_child_grant(profile, item.source, item.kind, item.id, !item.allowed, pin);
        this.ctx.persistUser();
        this.childCategories(profile, pin, this.ctx.core.raw.child_categories(profile, pin));
      } catch { this.ctx.toast(tr('profile.error')); }
    });
  }

  private withPin(then: (pin: string) => void): void {
    this.ctx.modal.pin(tr('set.pin_unlock'), (pin) => {
      if (this.ctx.unlockPin(pin)) {
        window.setTimeout(() => then(pin), 0);
        return;
      }
      return tr('set.pin_wrong');
    });
  }

  private setPin(current?: string): void {
    const profiles = (JSON.parse(this.ctx.core.raw.profiles()) as { profiles: { id: string; name: string; has_pin: boolean }[] }).profiles.filter(p => p.has_pin);
    const proofs: Record<string, string> = {};
    const enterNew = () => this.ctx.modal.pin(tr('set.pin_new'), (pin) => {
      try {
        if (current !== undefined) this.ctx.core.raw.change_pin(current, pin, randomSalt());
        else if (profiles.length) this.ctx.core.raw.set_pin_with_profiles(pin, JSON.stringify(proofs));
        else this.ctx.core.raw.set_pin(pin, randomSalt());
        this.ctx.unlockPin(pin); this.ctx.persistUser(); this.ctx.refresh();
      } catch { this.ctx.persistUser(); return tr(profiles.some(p => this.ctx.core.raw.profile_pin_wait_seconds(p.id) > 0) ? 'profile.pin_wait' : 'set.pin_wrong'); }
    });
    const ask = (index: number) => {
      if (index === profiles.length) { enterNew(); return; }
      this.ctx.modal.pin(tr('set.pin_unlock') + ': ' + profiles[index].name, pin => {
        proofs[profiles[index].id] = pin;
        window.setTimeout(() => ask(index + 1), 0);
      });
    };
    if (current === undefined && profiles.length) ask(0); else enterNew();
  }

  private removePin(current: string): void {
    try {
      this.ctx.core.raw.change_pin(current, '', '');
      this.ctx.persistUser();
      this.ctx.refresh();
    } catch { this.ctx.toast(tr('profile.child_pin_required')); }
  }

  private toggleLock(): void {
    const snap = this.ctx.snap();
    if (snap.unlocked) {
      this.ctx.core.raw.lock_now();
      this.ctx.persistUser();
      this.ctx.refresh();
    } else this.withPin(() => this.ctx.refresh());
  }

  private lockCategories(): void {
    const all: { label: string; id: string; locked: boolean }[] = [];
    for (const [k, key] of [['live', 'nav.live'], ['vod', 'nav.movies'], ['series', 'nav.series']] as const) {
      for (const c of this.ctx.core.categories(k)) all.push({ label: `${tr(key)} · ${c.name}`, id: c.id, locked: c.locked });
    }
    let idx = 0;
    const view = new VirtualView<(typeof all)[number]>({
      rowH: 60,
      desktop: { rowH: 40 },
      viewportH: 700,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.appendChild(h('span', { class: 'name ell', text: (c.locked ? '🔒 ' : '☐ ') + c.label }));
      },
    });
    view.setData(all.length, (i) => all[i]);
    view.setFocus(0);
    view.setActive(true);
    const modal: ModalBase = {
      el: h('div', { class: 'modal' }, h('h2', { text: tr('set.pin_cats') }), view.el),
      onKey: (k) => {
        if (k === 'up') idx = Math.max(0, idx - 1);
        else if (k === 'down') idx = Math.min(all.length - 1, idx + 1);
        else if (k === 'ok' && all[idx]) {
          const want = !all[idx].locked;
          try {
            this.ctx.core.raw.set_category_locked(all[idx].id, want);
            all[idx].locked = want;
          } catch {
            // falhou: o estado exibido continua o real
            this.ctx.toast(tr('profile.error'));
          }
          this.ctx.persistUser();
          view.refreshVisible();
        } else if (k === 'back') {
          this.ctx.modal.closeTop();
          return true;
        }
        view.setFocus(idx);
        return true;
      },
    };
    if (all.length === 0) {
      this.ctx.toast(tr('common.none'));
      return;
    }
    this.ctx.modal.show(modal);
  }

  // ----------------------------------------------------------------- backup

  private exportConfig(): void {
    void withLoading(tr('loading.export'), () => this.exportConfigNow()).catch((e) => this.ctx.toast(String(e instanceof Error ? e.message : e)));
  }

  private exportConfigNow(): void {
    const rawJson = this.ctx.core.raw.export_config();
    let json = rawJson;
    try {
      const obj = JSON.parse(rawJson) as Record<string, unknown>;
      obj.player_prefs = exportPlayerPrefs(this.ctx.prefs());
      json = JSON.stringify(obj, null, 2);
    } catch { /* mantém exportação padrão do núcleo */ }
    this.ctx.store.save('backup', json);
    if (!isTizen() && typeof Blob !== 'undefined') {
      const a = document.createElement('a');
      a.href = URL.createObjectURL(new Blob([json], { type: 'application/json' }));
      a.download = 'tarsio-config.json';
      document.body.appendChild(a);
      a.click();
      a.remove();
    }
    this.ctx.toast(tr('set.exported'));
  }

  private importConfig(text: string): void {
    if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
    void withLoading(tr('loading.import'), () => this.importConfigNow(text));
  }

  private applyImportedPlayerPrefs(raw: unknown): void {
    if (raw === undefined || raw === null) return;
    const imported = importPlayerPrefs(raw);
    if (Object.keys(imported).length > 0) {
      this.ctx.savePrefs(imported);
      if (imported.aspect) this.ctx.playback.setAspect(imported.aspect);
      if (imported.videoPosition) this.ctx.playback.setVideoPosition(imported.videoPosition);
      if (imported.theme) applyTheme(imported.theme);
    }
  }

  private importConfigNow(text: string): void {
    if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
    try {
      this.ctx.dispatch({ type: 'import_config', json: text });
      try {
        const obj = JSON.parse(text) as { player_prefs?: unknown };
        if (obj && typeof obj === 'object') this.applyImportedPlayerPrefs(obj.player_prefs);
      } catch { /* mantém apenas o importado pelo núcleo */ }
      // o arquivo pode trazer o áudio dos perfis: grava o estado do núcleo e reaplica no player
      this.ctx.persistUser();
      this.ctx.playback.applyAudio();
      this.ctx.toast(tr('set.imported'));
    } catch (e) {
      this.ctx.toast(String(e instanceof Error ? e.message : e));
    }
  }

  // ----------------------------------------------------------- backup nuvem

  private hasCloudBackupCode(): boolean {
    if (this.ctx.core.raw.cloud_backup_has_code) return this.ctx.core.raw.cloud_backup_has_code();
    const s = this.ctx.store.load<Secrets>('secrets', {});
    return typeof s[CLOUD_BACKUP_SECRET_KEY] === 'string' && s[CLOUD_BACKUP_SECRET_KEY].length > 0;
  }

  private cloudBackupRows(rows: Row[]): void {
    const relayUrl = cloudBackupRelayUrl(this.ctx.relayUrl);
    if (!relayUrl) {
      rows.push({
        label: tr('cloud_backup.title'),
        value: tr('cloud_backup.disabled_badge'),
        disabled: true,
        run: () => this.ctx.toast(tr('cloud_backup.no_server')),
      });
      rows.push({ label: tr('cloud_backup.no_server'), note: true });
      return;
    }
    const hasCode = this.hasCloudBackupCode();
    const meta = hasCode ? this.ctx.store.load<CloudBackupMeta | null>('cloud_backup', null) : null;
    rows.push({ label: tr('cloud_backup.title'), note: true, title: true });
    rows.push({
      label: tr(hasCode ? 'cloud_backup.update' : 'cloud_backup.now'),
      value: meta?.updatedAt ? new Date(meta.updatedAt * 1000).toLocaleDateString() : undefined,
      run: () => this.cloudBackupNow(),
    });
    if (hasCode) {
      rows.push({
        label: tr('cloud_backup.view_code'),
        run: () => this.viewCloudBackupCode(),
      });
    }
    rows.push({
      label: tr('cloud_backup.restore'),
      hint: tr('cloud_backup.restore_hint'),
      run: () => this.restoreCloudBackup(),
    });
    rows.push({
      label: tr('cloud_backup.delete'),
      hint: tr('cloud_backup.delete_hint'),
      run: () => this.deleteCloudBackup(),
    });
    rows.push({ label: tr('cloud_backup.warning'), note: true });
  }

  private cloudBackupErrorText(err: unknown): string {
    if (err instanceof CloudBackupClientError && err.key) return tr(err.key);
    const msg = err instanceof Error ? err.message : String(err);
    if (/código de backup inválido/i.test(msg)) return tr('cloud_backup.invalid_code');
    if (/código incorreto|adulterado/i.test(msg)) return tr('cloud_backup.bad_blob');
    if (/grande demais/i.test(msg)) return tr('cloud_backup.too_large');
    return msg;
  }

  private withMainProfilePin(then: (pin: string) => void): void {
    if (!this.ctx.core.raw.sensitive_allowed()) {
      this.ctx.toast(tr('profile.child_pin_required'));
      return;
    }
    const main = mainProfileOf(this.ctx.core.raw);
    if (!main || !main.hasPin) {
      then('');
      return;
    }
    this.ctx.modal.pin(tr('set.pin_unlock'), (pin) => {
      const verifyMain = this.ctx.core.raw.verify_main_profile_pin;
      const verifyCur = this.ctx.core.raw.verify_current_profile_access;
      const ok = verifyMain
        ? verifyMain.call(this.ctx.core.raw, pin)
        : (verifyCur ? verifyCur.call(this.ctx.core.raw, main.id, pin) : false);
      this.ctx.persistUser();
      if (ok) {
        window.setTimeout(() => then(pin), 0);
        return;
      }
      return tr(this.ctx.core.raw.profile_pin_wait_seconds(main.id) > 0 ? 'profile.pin_wait' : 'set.pin_wrong');
    });
  }

  cloudBackupNow(): void {
    const relayUrl = cloudBackupRelayUrl(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      void this.runCloudBackupSave(relayUrl, this.hasCloudBackupCode(), pin);
    });
  }

  private async runCloudBackupSave(relayUrl: string, isUpdate: boolean, pin: string): Promise<void> {
    try {
      const nativeVault = !!this.ctx.core.raw.cloud_backup_saved_code;
      const createdCode = await withLoading(tr('cloud_backup.loading_save'), async () => {
        if (!this.ctx.core.raw.cloud_backup_seal) throw new Error(tr('profile.error'));
        const allSecrets = this.ctx.store.load<Secrets>('secrets', {});
        const code = isUpdate
          ? (nativeVault ? '' : (allSecrets[CLOUD_BACKUP_SECRET_KEY] || ''))
          : (this.ctx.core.raw.cloud_backup_generate?.() || '');
        if (!isUpdate && !code) throw new Error(tr('profile.error'));
        const playerPrefsJson = JSON.stringify(exportPlayerPrefs(this.ctx.prefs()));
        // Só segredos de fonte seguem na carga (Android lê do cofre nativo e ignora este JSON).
        const secretsJson = nativeVault ? '{}' : JSON.stringify(allSecrets);
        const sealed = JSON.parse(
          this.ctx.core.raw.cloud_backup_seal(code, playerPrefsJson, secretsJson, pin),
        ) as CloudBackupSealResult;
        await uploadCloudBackup(relayUrl, sealed.id, sealed.token, base64ToBytes(sealed.blob));
        if (!nativeVault && !isUpdate && sealed.code) {
          const cur = this.ctx.store.load<Secrets>('secrets', {});
          cur[CLOUD_BACKUP_SECRET_KEY] = sealed.code;
          this.ctx.store.save('secrets', cur);
        }
        this.ctx.store.save('cloud_backup', { updatedAt: Math.floor(Date.now() / 1000) } as CloudBackupMeta);
        return isUpdate ? '' : sealed.code;
      });
      this.ctx.toast(tr(isUpdate ? 'cloud_backup.updated' : 'cloud_backup.code_saved'));
      this.refresh();
      if (createdCode) void this.showCloudBackupCodeModal(createdCode);
    } catch (e) {
      this.ctx.toast(this.cloudBackupErrorText(e));
    }
  }

  viewCloudBackupCode(): void {
    if (!this.hasCloudBackupCode()) { this.ctx.toast(tr('common.none')); return; }
    this.withMainProfilePin((pin) => {
      const code = this.ctx.core.raw.cloud_backup_saved_code
        ? this.ctx.core.raw.cloud_backup_saved_code(pin)
        : (this.ctx.store.load<Secrets>('secrets', {})[CLOUD_BACKUP_SECRET_KEY] || '');
      if (!code) { this.ctx.toast(tr('common.none')); return; }
      void this.showCloudBackupCodeModal(code);
    });
  }

  private async showCloudBackupCodeModal(code: string): Promise<void> {
    const qrSrc = await QRCode.toDataURL(code, { width: 280, margin: 3 }).catch(() => '');
    const okBtn = h('span', { class: 'btn primary focusable focus', text: tr('common.ok') });
    okBtn.addEventListener('click', () => this.ctx.modal.closeTop());
    const el = h(
      'div',
      { class: 'modal' },
      h('h2', { text: tr('cloud_backup.code_title') }),
      h('div', { class: 'backup-code', text: code }),
      qrSrc ? h('img', { class: 'backup-qr', attrs: { src: qrSrc, alt: tr('cloud_backup.code_title') } }) : null,
      h('div', { class: 'warn', text: tr('cloud_backup.warning') }),
      h('div', { class: 'btns', style: { marginTop: '18px' } }, okBtn),
    );
    this.ctx.modal.show({
      el,
      onKey: (k) => {
        if (k === 'ok' || k === 'back') this.ctx.modal.closeTop();
        return true;
      },
    });
  }

  restoreCloudBackup(): void {
    const relayUrl = cloudBackupRelayUrl(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.ctx.modal.form(
        tr('cloud_backup.restore'),
        [{ key: 'code', label: tr('cloud_backup.code_label'), required: true }],
        tr('common.ok'),
        (v) => {
          let parsed: CloudBackupParseResult;
          try {
            if (!this.ctx.core.raw.cloud_backup_parse) return tr('profile.error');
            parsed = JSON.parse(this.ctx.core.raw.cloud_backup_parse(v.code)) as CloudBackupParseResult;
          } catch {
            return tr('cloud_backup.invalid_code');
          }
          void this.runCloudBackupRestore(relayUrl, parsed.id, parsed.code, pin);
        },
        tr('cloud_backup.restore_hint') + ' ' + tr('cloud_backup.warning'),
      );
    });
  }

  private async runCloudBackupRestore(relayUrl: string, id: string, code: string, pin: string): Promise<void> {
    try {
      await withLoading(tr('cloud_backup.loading_restore'), async () => {
        if (!this.ctx.core.raw.cloud_backup_open) throw new Error(tr('profile.error'));
        const bytes = await downloadCloudBackup(relayUrl, id);
        const res = JSON.parse(this.ctx.core.raw.cloud_backup_open(code, bytesToBase64(bytes), pin)) as CloudBackupOpenResult;
        if (res.secrets && Object.keys(res.secrets).length > 0) {
          const cur = this.ctx.store.load<Secrets>('secrets', {});
          const cleanSecrets = { ...res.secrets };
          delete cleanSecrets[CLOUD_BACKUP_SECRET_KEY];
          this.ctx.store.save('secrets', { ...cur, ...cleanSecrets });
        }
        this.applyImportedPlayerPrefs(res.player_prefs);
        // O aparelho que restaura não adota o código da origem para evitar sobrescrever outro backup depois.
        if (Array.isArray(res.effects) && res.effects.length > 0) {
          this.ctx.applyEffects?.(res.effects as Effect[]);
        }
        this.ctx.persistUser();
        this.ctx.playback.applyAudio();
      });
      this.ctx.toast(tr('cloud_backup.restored'));
      this.refresh();
    } catch (e) {
      this.ctx.toast(this.cloudBackupErrorText(e));
    }
  }

  deleteCloudBackup(): void {
    const relayUrl = cloudBackupRelayUrl(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      if (this.hasCloudBackupCode()) {
        this.ctx.modal.confirm(tr('cloud_backup.delete_confirm'), () => {
          void this.runCloudBackupDelete(relayUrl, null, pin);
        });
        return;
      }
      this.ctx.modal.form(
        tr('cloud_backup.delete'),
        [{ key: 'code', label: tr('cloud_backup.code_label'), required: true }],
        tr('common.remove'),
        (v) => {
          try {
            if (!this.ctx.core.raw.cloud_backup_parse) return tr('profile.error');
            const parsed = JSON.parse(this.ctx.core.raw.cloud_backup_parse(v.code)) as CloudBackupParseResult;
            void this.runCloudBackupDelete(relayUrl, parsed.code, pin);
          } catch {
            return tr('cloud_backup.invalid_code');
          }
        },
        tr('cloud_backup.delete_hint'),
      );
    });
  }

  private async runCloudBackupDelete(relayUrl: string, explicitCode: string | null, pin: string): Promise<void> {
    try {
      await withLoading(tr('cloud_backup.loading_delete'), async () => {
        if (!this.ctx.core.raw.cloud_backup_token) throw new Error(tr('profile.error'));
        const nativeVault = !!this.ctx.core.raw.cloud_backup_forget_code;
        const code = explicitCode ?? (nativeVault ? '' : (this.ctx.store.load<Secrets>('secrets', {})[CLOUD_BACKUP_SECRET_KEY] || ''));
        const tok = JSON.parse(this.ctx.core.raw.cloud_backup_token(code, pin)) as CloudBackupTokenResult;
        await deleteCloudBackupRemote(relayUrl, tok.id, tok.token);
        if (nativeVault) {
          this.ctx.core.raw.cloud_backup_forget_code!(tok.id, pin);
          if (!this.hasCloudBackupCode()) this.ctx.store.remove('cloud_backup');
        } else {
          const cur = this.ctx.store.load<Secrets>('secrets', {});
          const savedCode = cur[CLOUD_BACKUP_SECRET_KEY];
          if (savedCode) {
            try {
              const savedParsed = JSON.parse(this.ctx.core.raw.cloud_backup_parse!(savedCode)) as CloudBackupParseResult;
              if (savedParsed.id === tok.id) {
                delete cur[CLOUD_BACKUP_SECRET_KEY];
                this.ctx.store.save('secrets', cur);
                this.ctx.store.remove('cloud_backup');
              }
            } catch { /* ignora código salvo inválido */ }
          }
        }
      });
      this.ctx.toast(tr('cloud_backup.deleted'));
      this.refresh();
    } catch (e) {
      this.ctx.toast(this.cloudBackupErrorText(e));
    }
  }

  private clearCache(): void {
    if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
    this.ctx.modal.confirm(tr('confirm.clear'), () => {
      if (!this.ctx.core.raw.sensitive_allowed()) { this.ctx.toast(tr('profile.child_pin_required')); return; }
      for (const s of this.ctx.snap().sources) this.ctx.loader.forget(s.id);
      this.ctx.core.raw.clear_epg();
      this.ctx.core.metadataClear();
      void this.ctx.tmdb.persistMetadataCache();
      this.ctx.toast(tr('common.ok'));
      this.ctx.refresh();
    });
  }

  /** Próxima linha na direção `d`, pulando textos explicativos. */
  private stepRow(d: number): number {
    let i = this.rowIdx + d;
    while (i >= 0 && i < this.rows.length && this.rows[i].note) i += d;
    return i >= 0 && i < this.rows.length ? i : this.rowIdx;
  }

  // ------------------------------------------------------------------- teclas

  protected contentKey(k: LogicalKey): boolean {
    if (this.area === 'sections') {
      switch (k) {
        case 'up':
          this.secIdx = this.stepSection(this.secIdx, -1);
          this.buildRows();
          break;
        case 'down':
          this.secIdx = this.stepSection(this.secIdx, 1);
          this.buildRows();
          break;
        case 'right':
        case 'ok':
          if (this.rows.length > 0) {
            this.area = 'rows';
            this.buildRows();
            this.rowIdx = entryRow(this.rows); // sempre começa na primeira linha acionável
          }
          break;
        default:
          return false;
      }
      this.paint();
      return true;
    }
    switch (k) {
      case 'up':
        this.rowIdx = this.stepRow(-1);
        break;
      case 'down':
        this.rowIdx = this.stepRow(1);
        break;
      case 'left':
      case 'back':
        this.area = 'sections';
        break;
      case 'ok':
        this.rows[this.rowIdx]?.run?.();
        break;
      default: {
        const fn = this.rows[this.rowIdx]?.color?.[k];
        if (!fn) return false;
        fn();
      }
    }
    this.paint();
    return true;
  }

  private fmtEpgOffset(minutes: number): string {
    if (minutes === 0) return '0h';
    const sign = minutes > 0 ? '+' : '-';
    const abs = Math.abs(minutes);
    const h = Math.floor(abs / 60);
    const m = abs % 60;
    return m === 0 ? `${sign}${h}h` : `${sign}${h}h${String(m).padStart(2, '0')}`;
  }

  private openEpgSourceMenu(src: EpgSourceConfig, index: number, total: number): void {
    const opts: { label: string; value: () => Promise<unknown> | void }[] = [
      {
        label: src.enabled ? tr('epg.disable') : tr('epg.enable'),
        value: () => this.ctx.epg.setSourceEnabled(src.id, !src.enabled),
      },
    ];
    if (index > 0) {
      opts.push({ label: tr('epg.move_up'), value: () => this.ctx.epg.moveSource(src.id, -1) });
    }
    if (index + 1 < total) {
      opts.push({ label: tr('epg.move_down'), value: () => this.ctx.epg.moveSource(src.id, 1) });
    }
    opts.push(
      { label: tr('epg.offset_minus'), value: () => this.ctx.epg.setSourceOffset(src.id, src.offset_minutes - 30) },
      { label: tr('epg.offset_plus'), value: () => this.ctx.epg.setSourceOffset(src.id, src.offset_minutes + 30) },
      { label: tr('epg.reload_one'), value: () => this.ctx.epg.refreshSource(src.id) },
      { label: tr('epg.clear_cache'), value: () => this.ctx.epg.clearSourceCache(src.id) },
      { label: tr('epg.remove_source'), value: () => this.ctx.epg.removeSource(src.id) },
    );
    this.ctx.modal.choose(`${src.name}`, opts, (run) => {
      void Promise.resolve(run()).then(
        () => this.ctx.refresh(),
        (e) => this.ctx.toast(epgErrorText(e instanceof Error ? e.message : String(e), this.ctx.core.raw)),
      );
    });
  }

  // ------------------------------------------------------------ Conta Tarsio (conhecimento zero)

  private accountErrorText(err: unknown): string {
    const msg = err instanceof Error ? err.message : String(err);
    if (msg.indexOf('account.') === 0 || msg.indexOf('form.') === 0 || msg.indexOf('profile.') === 0) {
      return tr(msg);
    }
    if (/senha muito fraca/i.test(msg)) return tr('account.rule_hint');
    if (/usuário inválido/i.test(msg)) return tr('form.required');
    if (/código de recuperação inválido/i.test(msg)) return tr('cloud_backup.invalid_code');
    if (/decifrar/i.test(msg)) return tr('account.invalid_cred');
    return msg;
  }

  private accountRows(rows: Row[]): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    const info = readAccountInfo(this.ctx.core.raw, this.ctx.store);
    if (info.connected) {
      const synced = info.last_sync_at > 0
        ? tr('account.status_synced', new Date(info.last_sync_at * 1000).toLocaleString())
        : tr('account.status_dirty');
      rows.push({ label: tr('account.status_on', info.username_display || 'Tarsio', info.device_name || info.device_id), note: true });
      rows.push({ label: info.dirty ? tr('account.status_dirty') : synced, note: true });
      rows.push({
        label: tr('account.sync_now'),
        hint: relayUrl ? undefined : tr('cloud_backup.no_server'),
        disabled: !relayUrl,
        run: () => { void this.runAccountSync(); },
      });
      rows.push({
        label: tr('account.device_name'),
        value: info.device_name,
        disabled: !relayUrl,
        run: () => this.openRenameAccountDevice(info.device_name),
      });
      rows.push({
        label: tr('account.change_pw'),
        disabled: !relayUrl,
        run: () => this.openChangeAccountPassword(info.username_display),
      });
      rows.push({
        label: tr('account.rotate_recovery'),
        disabled: !relayUrl,
        run: () => { void this.runRotateRecoveryCode(); },
      });
      if (!isNativeAccountVault(this.ctx.core.raw)) {
        rows.push({
          label: tr('account.tizen_storage_warn'),
          hint: info.remembered === false ? tr('account.tizen_session_ram') : tr('account.tizen_storage_hint'),
          disabled: true,
          run: () => {},
        });
      }
      rows.push({
        label: tr('account.signout'),
        run: () => this.confirmAccountSignOut(),
      });
    } else {
      rows.push({ label: tr('account.status_off'), note: true });
      if (!isNativeAccountVault(this.ctx.core.raw)) rows.push({ label: tr('account.tizen_storage_warn'), note: true });
      rows.push({
        label: tr('account.create'),
        hint: relayUrl ? tr('account.rule_hint') : tr('cloud_backup.no_server'),
        disabled: !relayUrl,
        run: () => this.openCreateAccountModal(),
      });
      rows.push({
        label: tr('account.signin'),
        disabled: !relayUrl,
        run: () => this.openSignInAccountModal(),
      });
      rows.push({
        label: tr('account.recover'),
        disabled: !relayUrl,
        run: () => this.openRecoverAccountModal(),
      });
      if (this.ctx.relay?.enabled) {
        rows.push({
          label: tr('account.via_phone'),
          hint: tr('account.via_phone_sub'),
          first: true,
          run: () => this.pairPhone(),
        });
      }
    }
    rows.push({
      label: tr('account.lgpd_btn'),
      run: () => this.showAccountLgpdModal(),
    });
  }

  private openPasswordFormModal(
    title: string,
    opts: {
      initialUser?: string;
      userEditable: boolean;
      askCode?: boolean;
      askDevice?: boolean;
      initialDevice?: string;
      confirmPw?: boolean;
      askRemember?: boolean;
      submitLabel: string;
      requireStrong: boolean;
    },
    onSubmit: (v: { code: string; username: string; password: string; deviceName: string; remember: boolean }) => Promise<void>
  ): void {
    const codeInput = opts.askCode ? h('input', { attrs: { type: 'text', placeholder: 'XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX', autocomplete: 'off' } }) as HTMLInputElement : null;
    const userInput = h('input', { attrs: { type: 'text', autocomplete: 'username', value: opts.initialUser || '', ...(opts.userEditable ? {} : { readonly: 'readonly' }) } }) as HTMLInputElement;
    const pwInput = h('input', { attrs: { type: 'password', autocomplete: 'new-password' } }) as HTMLInputElement;
    const pw2Input = opts.confirmPw ? h('input', { attrs: { type: 'password', autocomplete: 'new-password' } }) as HTMLInputElement : null;
    const devInput = opts.askDevice ? h('input', { attrs: { type: 'text', placeholder: tr('account.device_placeholder'), value: opts.initialDevice || defaultDeviceName() } }) as HTMLInputElement : null;
    let rememberSession = true;
    const rememberBtn = opts.askRemember && !isNativeAccountVault(this.ctx.core.raw)
      ? h('span', { class: 'btn focusable', text: tr('account.tizen_remember', tr('common.yes')) })
      : null;
    if (rememberBtn) {
      rememberBtn.addEventListener('click', () => {
        rememberSession = !rememberSession;
        rememberBtn.textContent = tr('account.tizen_remember', rememberSession ? tr('common.yes') : tr('common.no'));
      });
    }

    const meterFill = h('div', { class: 'account-meter-fill' });
    const meterText = h('div', { class: 'hint', text: tr('account.rule_hint') });
    const errEl = h('div', { class: 'warn', text: '' });
    errEl.style.display = 'none';

    const updateStrength = (): void => {
      if (!opts.requireStrong) return;
      const st = evaluateAccountPassword(this.ctx.core.raw, pwInput.value, userInput.value);
      const pct = Math.min(100, Math.max(10, Math.round((st.score / Math.max(1, st.max_score)) * 100)));
      meterFill.style.width = pwInput.value ? pct + '%' : '0%';
      meterFill.className = 'account-meter-fill score-' + st.score;
      const lvl = tr('account.level_' + st.level);
      meterText.textContent = pwInput.value
        ? tr('account.strength_label', lvl, st.score) + (st.accepted ? '' : ' — ' + tr('account.rule_hint'))
        : tr('account.rule_hint');
    };
    pwInput.addEventListener('input', updateStrength);
    userInput.addEventListener('input', updateStrength);

    const submitBtn = h('span', { class: 'btn primary focusable focus', text: opts.submitLabel });
    const cancelBtn = h('span', { class: 'btn focusable', text: tr('common.cancel') });
    cancelBtn.addEventListener('click', () => this.ctx.modal.closeTop());

    const submit = (): void => {
      const username = userInput.value.trim();
      const password = pwInput.value;
      const code = codeInput ? codeInput.value.trim() : '';
      const deviceName = devInput ? devInput.value.trim() : '';
      if ((opts.askCode && !code) || !username || !password || (opts.askDevice && !deviceName)) {
        errEl.textContent = tr('form.required');
        errEl.style.display = 'block';
        return;
      }
      if (opts.requireStrong) {
        const st = evaluateAccountPassword(this.ctx.core.raw, password, username);
        if (!st.accepted) {
          errEl.textContent = tr('account.rule_hint');
          errEl.style.display = 'block';
          return;
        }
        if (pw2Input && pw2Input.value !== password) {
          errEl.textContent = tr('account.password_mismatch');
          errEl.style.display = 'block';
          return;
        }
      }
      this.ctx.modal.closeTop();
      void onSubmit({ code, username, password, deviceName, remember: rememberSession });
    };
    submitBtn.addEventListener('click', submit);

    const focusables: HTMLElement[] = [];
    const wrapField = (label: string, input: HTMLInputElement): HTMLElement => {
      input.classList.add('focusable');
      const fi = focusables.length;
      focusables.push(input);
      input.addEventListener('focus', () => {
        if (idx !== fi) {
          focusables[idx]?.classList.remove('focus');
          idx = fi;
          input.classList.add('focus');
        }
        if (isTouchUi()) {
          keepFieldVisible(el, input, submitBtn);
          window.setTimeout(() => keepFieldVisible(el, input, submitBtn), 250);
        }
      });
      return h('label', { class: 'field' }, h('span', { text: label }), input);
    };
    const bodyChildren: (HTMLElement | null)[] = [h('h2', { text: title })];
    if (codeInput) bodyChildren.push(wrapField(tr('account.recovery_code'), codeInput));
    bodyChildren.push(wrapField(tr('account.username'), userInput));
    bodyChildren.push(wrapField(opts.requireStrong && !opts.userEditable ? tr('account.password_new') : tr('account.password'), pwInput));
    if (opts.requireStrong) {
      bodyChildren.push(h('div', { class: 'account-meter' }, meterFill));
      bodyChildren.push(meterText);
    }
    if (pw2Input) bodyChildren.push(wrapField(tr('account.password_confirm'), pw2Input));
    if (devInput) bodyChildren.push(wrapField(tr('account.device_name'), devInput));
    if (rememberBtn) {
      focusables.push(rememberBtn);
      bodyChildren.push(h('div', { class: 'btns', style: { marginTop: '10px' } }, rememberBtn));
      bodyChildren.push(h('div', { class: 'hint', text: tr('account.tizen_storage_hint') }));
    }
    bodyChildren.push(errEl);
    const btnRow = h('div', { class: 'btns', style: { marginTop: '14px' } }, submitBtn, cancelBtn);
    focusables.push(submitBtn, cancelBtn);
    bodyChildren.push(btnRow);

    const el = h('div', { class: 'modal' }, ...bodyChildren);
    let idx = 0;
    const setFocus = (next: number, focusInput = true): void => {
      if (focusables[idx]) focusables[idx].classList.remove('focus');
      idx = Math.max(0, Math.min(focusables.length - 1, next));
      const cur = focusables[idx];
      if (cur) {
        cur.classList.add('focus');
        if (focusInput && cur instanceof HTMLInputElement) cur.focus();
      }
    };
    setFocus(0, !isTouchUi());

    this.ctx.modal.show({
      el,
      keepFocusVisible: () => {
        const cur = focusables[idx];
        if (cur instanceof HTMLInputElement) keepFieldVisible(el, cur, submitBtn);
      },
      onKey: (k) => {
        if (k === 'back') { this.ctx.modal.closeTop(); return true; }
        if (k === 'down' || k === 'right') { setFocus(idx + 1); return true; }
        if (k === 'up' || k === 'left') { setFocus(idx - 1); return true; }
        if (k === 'ok') {
          const cur = focusables[idx];
          if (cur === cancelBtn) this.ctx.modal.closeTop();
          else if (cur === rememberBtn) {
            rememberSession = !rememberSession;
            rememberBtn.textContent = tr('account.tizen_remember', rememberSession ? tr('common.yes') : tr('common.no'));
          } else if (cur === submitBtn) submit();
          else if (cur instanceof HTMLInputElement) cur.focus();
          return true;
        }
        return false;
      },
    });
  }

  private openCreateAccountModal(): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.openPasswordFormModal(
        tr('account.create'),
        { userEditable: true, askDevice: true, confirmPw: true, askRemember: true, submitLabel: tr('account.create'), requireStrong: true },
        async ({ username, password, deviceName, remember }) => {
          try {
            const created = await withLoading(tr('account.loading_create'), async () => {
              const prefsJson = JSON.stringify(exportPlayerPrefs(this.ctx.prefs()));
              return await createTvAccount(this.ctx.core.raw, this.ctx.store, relayUrl, username, password, deviceName, prefsJson, pin, remember);
            });
            this.refresh();
            await this.showRecoveryCodeMandatoryModal(created.recovery_code);
            // grava a identidade dos perfis que acabou de subir
            this.ctx.withSuppressedAccountDirty?.(() => this.ctx.persistUser());
            this.ctx.toast(tr(created.session_saved ? 'account.created_ok' : 'account.not_saved'));
          } catch (e) {
            this.ctx.toast(this.accountErrorText(e));
          }
        }
      );
    });
  }

  async showRecoveryCodeMandatoryModal(recoveryCode: string): Promise<void> {
    const qrSrc = await QRCode.toDataURL(recoveryCode, { width: 260, margin: 3 }).catch(() => '');
    const ackBtn = h('span', { class: 'btn primary focusable focus', text: tr('account.recovery_confirm') });
    let resolved = false;
    await new Promise<void>((resolve) => {
      const done = (): void => {
        if (resolved) return;
        resolved = true;
        this.ctx.modal.closeTop();
        resolve();
      };
      ackBtn.addEventListener('click', done);
      const el = h(
        'div',
        { class: 'modal' },
        h('h2', { text: tr('account.recovery_title') }),
        h('div', { class: 'backup-code', text: recoveryCode }),
        qrSrc ? h('img', { class: 'backup-qr', attrs: { src: qrSrc, alt: tr('account.recovery_title') } }) : null,
        h('div', { class: 'warn', text: tr('account.recovery_warn') }),
        h('div', { class: 'btns', style: { marginTop: '18px' } }, ackBtn),
      );
      this.ctx.modal.show({
        el,
        onKey: (k) => {
          // Exige confirmação explícita de que o código de recuperação foi anotado.
          if (k === 'ok') done();
          return true;
        },
      });
    });
  }

  /** Entrar na Conta Tarsio a partir das boas-vindas (mesmo fluxo dos Ajustes). */
  openAccountSignIn(): void { this.openSignInAccountModal(); }

  private openSignInAccountModal(): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.openPasswordFormModal(
        tr('account.signin'),
        { userEditable: true, askRemember: true, submitLabel: tr('account.signin'), requireStrong: false },
        async ({ username, password, remember }) => {
          try {
            const unlocked = await withLoading(tr('account.loading_auth'), async () =>
              await unlockTvAccountPassword(this.ctx.core.raw, relayUrl, username, password, pin)
            );
            this.promptBindDeviceAndSync(relayUrl, unlocked, pin, remember);
          } catch (e) {
            this.ctx.toast(this.accountErrorText(e));
          }
        }
      );
    });
  }

  promptBindDeviceAndSync(
    relayUrl: string,
    unlocked: {
      account_id: string;
      write_token: string;
      username_display: string;
      dek_b64: string;
      envelope: AccountEnvelopeDoc;
      remoteVersion: number;
      devices: AccountDeviceEntry[];
    },
    pin: string,
    remember = true
  ): void {
    const complete = (deviceId: string, deviceName: string): void => {
      void withLoading(tr('account.loading_sync'), async () => {
        const bound = await finishTvSignInDevice(this.ctx.core.raw, this.ctx.store, relayUrl, unlocked, deviceId, deviceName, pin, remember);
        this.ctx.toast(tr('account.signed_in_ok', unlocked.username_display, bound.device_name));
        this.refresh();
        await this.performAccountSync(relayUrl, pin);
      }).catch((e) => this.ctx.toast(this.accountErrorText(e)));
    };
    const opts: { label: string; value: () => void }[] = (unlocked.devices || []).map((d) => ({
      label: deviceLabel(d),
      value: () => complete(d.id, d.name),
    }));
    opts.push({
      label: '+ ' + tr('account.new_device'),
      value: () => {
        this.ctx.modal.form(
          tr('account.device_name'),
          [{ key: 'name', label: tr('account.device_name'), value: defaultDeviceName() }],
          tr('common.ok'),
          (v) => {
            const name = v.name.trim();
            if (!name) return tr('form.required');
            complete('', name);
          }
        );
      },
    });
    this.ctx.modal.choose(tr('account.choose_device'), opts, (run) => run());
  }

  private openRecoverAccountModal(): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.openPasswordFormModal(
        tr('account.recover'),
        {
          userEditable: true,
          askCode: true,
          askDevice: true,
          askRemember: true,
          confirmPw: true,
          submitLabel: tr('account.recover'),
          requireStrong: true,
        },
        async ({ code, username, password, deviceName, remember }) => {
          try {
            await withLoading(tr('account.loading_auth'), async () =>
              await recoverTvAccountByCode(this.ctx.core.raw, this.ctx.store, relayUrl, code, username, password, deviceName, pin, remember)
            );
            this.ctx.toast(tr('account.recovered_ok'));
            this.refresh();
            await this.performAccountSync(relayUrl, pin);
          } catch (e) {
            this.ctx.toast(this.accountErrorText(e));
          }
        }
      );
    });
  }

  private async runRotateRecoveryCode(): Promise<void> {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      void (async () => {
        try {
          const rotated = await withLoading(tr('account.loading_rec'), async () =>
            await rotateTvRecoveryCode(this.ctx.core.raw, this.ctx.store, relayUrl, pin)
          );
          await this.showRecoveryCodeMandatoryModal(rotated.recovery_code);
          this.ctx.toast(tr('account.recovery_rotated'));
          this.refresh();
        } catch (e) {
          this.ctx.toast(this.accountErrorText(e));
        }
      })();
    });
  }

  private openChangeAccountPassword(currentUser: string): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.openPasswordFormModal(
        tr('account.change_pw'),
        {
          initialUser: currentUser,
          userEditable: false,
          confirmPw: true,
          submitLabel: tr('common.save'),
          requireStrong: true,
        },
        async ({ username, password }) => {
          try {
            await withLoading(tr('account.loading_pw'), async () =>
              await changeTvAccountPassword(this.ctx.core.raw, this.ctx.store, relayUrl, username, password, pin)
            );
            this.ctx.toast(tr('account.pw_changed'));
            this.refresh();
          } catch (e) {
            this.ctx.toast(this.accountErrorText(e));
          }
        }
      );
    });
  }

  private openRenameAccountDevice(currentName: string): void {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      this.ctx.modal.form(
        tr('account.device_name'),
        [{ key: 'name', label: tr('account.device_name'), value: currentName }],
        tr('common.save'),
        (v) => {
          const name = v.name.trim();
          if (!name) return tr('form.required');
          void withLoading(tr('account.loading_sync'), async () => {
            const saved = await renameTvAccountDevice(this.ctx.core.raw, this.ctx.store, relayUrl, name, pin);
            this.ctx.toast(tr('account.renamed_ok', saved));
            this.refresh();
          }).catch((e) => this.ctx.toast(this.accountErrorText(e)));
        }
      );
    });
  }

  private async runAccountSync(): Promise<void> {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl) { this.ctx.toast(tr('cloud_backup.no_server')); return; }
    this.withMainProfilePin((pin) => {
      void this.performAccountSync(relayUrl, pin);
    });
  }

  private async performAccountSync(relayUrl: string, pin: string): Promise<void> {
    try {
      const outcome = await withLoading(tr('account.loading_sync'), async () => {
        const prefsJson = JSON.stringify(exportPlayerPrefs(this.ctx.prefs()));
        return await syncTvAccountNow(this.ctx.core.raw, this.ctx.store, relayUrl, prefsJson, pin);
      });
      if (outcome.kind === 'device_removed') {
        this.ctx.toast(tr('account.device_removed'));
        this.refresh();
        return;
      }
      // o núcleo pode ter dado identidade a perfis ao montar a gaveta
      this.ctx.withSuppressedAccountDirty?.(() => this.ctx.persistUser());
      if (outcome.kind === 'in_sync') {
        this.ctx.toast(tr('account.in_sync'));
        this.refresh();
        return;
      }
      if (outcome.kind === 'pushed') {
        // o núcleo anotou que a conta recebeu as exclusões
        this.ctx.withSuppressedAccountDirty?.(() => this.ctx.persistUser());
        this.ctx.toast(tr('account.pushed', outcome.version));
        this.refresh();
        return;
      }
      // Mudança remota precisa SEMPRE de confirmação explícita na TV (e aviso se conflito descartou locais).
      // TV sem dados próprios (aparelho preparado pelo painel): nada se perde; basta dizer o que vai chegar.
      const profiles = JSON.parse(this.ctx.core.raw.profiles()) as { profiles: unknown[] };
      const fresh = isFreshTv(readAccountInfo(this.ctx.core.raw, this.ctx.store).last_synced_version, this.ctx.snap().sources.length, profiles.profiles.length);
      const summary = fresh ? tr('account.arriving', outcome.summary.sources_count, outcome.summary.profiles_count) : tr(
        'account.apply_summary',
        outcome.summary.device_name || outcome.summary.device_id,
        outcome.summary.sources_count,
        outcome.summary.sources_added,
        outcome.summary.sources_updated,
        outcome.summary.profiles_count,
        outcome.summary.favorites_count
      );
      const yesBtn = h('span', { class: 'btn primary focusable focus', text: tr('common.ok') });
      const noBtn = h('span', { class: 'btn focusable', text: tr('common.cancel') });
      const deletions = outcome.summary.deletions || [];
      const playing = this.isPlaying();
      const removable = playing ? [] : deletions.filter((d) => !d.blocked);
      const label = (d: PlannedDeletion): string => {
        let text = tr(d.kind === 'source' ? 'account.del_source' : 'account.del_profile', d.name);
        if (d.child) text = tr('account.del_child', text);
        if (d.has_pin) text = tr('account.del_pin', text);
        return text;
      };
      const apply = async (choice: DeletionChoice = removable.length > 0 ? 'delete' : 'defer'): Promise<void> => {
        this.ctx.modal.closeTop();
        try {
          // como na exclusão manual, a gravação em andamento de um perfil que sai é encerrada antes
          if (choice === 'delete' && removable.some((d) => d.kind === 'profile')) await this.ctx.recorder?.stopForProfileRemoval();
          const applied = applyConfirmedDrawer(
            this.ctx.core.raw,
            this.ctx.store,
            outcome.blobB64,
            outcome.remoteVersion,
            outcome.remoteClock,
            pin,
            choice,
            this.isPlaying(),
            removable
          );
          if (applied.secrets && Object.keys(applied.secrets).length > 0) {
            const cur = this.ctx.store.load<Secrets>('secrets', {});
            const cleanSecrets = { ...applied.secrets };
            delete cleanSecrets[CLOUD_BACKUP_SECRET_KEY];
            delete cleanSecrets[ACCOUNT_SESSION_SECRET_KEY];
            this.ctx.store.save('secrets', { ...cur, ...cleanSecrets });
          }
          this.ctx.withSuppressedAccountDirty?.(() => {
            this.applyImportedPlayerPrefs(applied.player_prefs);
            if (Array.isArray(applied.effects) && applied.effects.length > 0) {
              this.ctx.applyEffects?.(applied.effects as Effect[]);
            }
            for (const id of applied.deletedSources) this.forgetRemovedSource(id);
            for (const id of applied.deletedProfiles) this.ctx.resume.removeProfile(id);
            this.ctx.persistUser();
            this.ctx.playback.applyAudio();
          });
          this.ctx.toast(tr('account.applied'));
          this.refresh();
          void this.finishAccountApply(relayUrl, pin, applied);
        } catch (e) {
          this.ctx.toast(this.accountErrorText(e));
        }
      };
      yesBtn.addEventListener('click', () => void apply());
      noBtn.addEventListener('click', () => this.ctx.modal.closeTop());
      const buttons = [yesBtn, noBtn];
      if (removable.length > 0) {
        const keepBtn = h('span', { class: 'btn focusable', text: tr('account.del_keep') });
        keepBtn.addEventListener('click', () => void apply('keep'));
        buttons.push(keepBtn);
      }
      // Quem nunca sincronizou pode recusar de vez, sem ouvir a mesma pergunta a cada sincronização.
      if (!readAccountInfo(this.ctx.core.raw, this.ctx.store).last_synced_version) {
        const newBtn = h('span', { class: 'btn focusable', text: tr('account.register_new') });
        newBtn.addEventListener('click', () => { this.ctx.modal.closeTop(); this.openRegisterNewDevice(relayUrl, pin); });
        buttons.push(newBtn);
      }
      const protectionWarnings: string[] = [];
      if (outcome.summary.child_restrictions_added && outcome.summary.child_restrictions_added.length > 0) {
        protectionWarnings.push(tr('account.child_added', outcome.summary.child_restrictions_added.join(', ')));
      }
      if (outcome.summary.child_unlock_ignored && outcome.summary.child_unlock_ignored.length > 0) {
        protectionWarnings.push(tr('account.child_kept', outcome.summary.child_unlock_ignored.join(', ')));
      }
      if (outcome.summary.pin_profiles_unchanged && outcome.summary.pin_profiles_unchanged.length > 0) {
        protectionWarnings.push(tr('account.pin_kept', outcome.summary.pin_profiles_unchanged.join(', ')));
      }
      const deletionLines: HTMLElement[] = [];
      if (removable.length > 0) {
        deletionLines.push(h('div', { class: 'warn', text: tr('account.del_intro', removable.map(label).join(', ')) }));
        if (removable.some((d) => d.kind === 'profile')) deletionLines.push(h('div', { class: 'hint', text: tr('account.del_recordings') }));
      }
      if (playing && deletions.length > 0) deletionLines.push(h('div', { class: 'warn', text: tr('account.del_playing') }));
      const active = deletions.filter((d) => d.blocked === 'active');
      if (active.length > 0) deletionLines.push(h('div', { class: 'hint', text: tr('account.del_blocked_active', active.map(label).join(', ')) }));
      const stays = deletions.filter((d) => d.blocked === 'main' || d.blocked === 'last_adult');
      if (stays.length > 0) deletionLines.push(h('div', { class: 'hint', text: tr('account.del_blocked_keeps', stays.map(label).join(', ')) }));
      const modalEl = h(
        'div',
        { class: 'modal' },
        h('h2', { text: tr('account.apply_title') }),
        outcome.discardedLocal && !fresh ? h('div', { class: 'warn', text: tr('account.conflict_discarded') }) : null,
        h('div', { class: 'account-diff', text: summary }),
        protectionWarnings.length > 0 ? h('div', { class: 'warn', text: protectionWarnings.join('\n') }) : null,
        ...deletionLines,
        h('div', { class: 'btns', style: { marginTop: '16px' } }, ...buttons),
      );
      // com algo a apagar, o foco começa em cancelar: um OK por engano não apaga nada
      let focused = removable.length > 0 ? 1 : 0;
      buttons.forEach((b, i) => b.classList.toggle('focus', i === focused));
      this.ctx.modal.show({
        el: modalEl,
        onKey: (k) => {
          if (k === 'back') { this.ctx.modal.closeTop(); return true; }
          if (k === 'left' || k === 'right') {
            focused = (focused + (k === 'left' ? buttons.length - 1 : 1)) % buttons.length;
            buttons.forEach((b, i) => b.classList.toggle('focus', i === focused));
            return true;
          }
          if (k === 'ok') {
            buttons[focused].click();
            return true;
          }
          return true;
        },
      });
    } catch (e) {
      const key = syncErrorKey(e);
      this.ctx.toast(key ? tr(key) : this.accountErrorText(e), key ? 12_000 : undefined);
    }
  }

  /** Depois de aplicar: marca a primeira sincronização e envia o que a conta ainda não sabe. */
  private async finishAccountApply(relayUrl: string, pin: string, applied: { publish: boolean; firstSync: boolean }): Promise<void> {
    try {
      if (applied.firstSync) await recordTvDeviceSync(this.ctx.core.raw, this.ctx.store, relayUrl, pin);
      if (!applied.publish) return;
      const prefsJson = JSON.stringify(exportPlayerPrefs(this.ctx.prefs()));
      await syncTvAccountNow(this.ctx.core.raw, this.ctx.store, relayUrl, prefsJson, pin);
      this.ctx.withSuppressedAccountDirty?.(() => this.ctx.persistUser());
      this.refresh();
    } catch (e) {
      // o envio fica pendente para a próxima sincronização
      this.ctx.toast(this.accountErrorText(e));
    }
  }

  private openRegisterNewDevice(relayUrl: string, pin: string): void {
    this.ctx.modal.form(
      tr('account.register_new'),
      [{ key: 'name', label: tr('account.device_name'), value: isDesktopUi() ? (getLang() === 'en' ? 'Computer' : getLang() === 'es' ? 'Equipo' : 'Computador') : 'TV' }],
      tr('common.ok'),
      (v) => {
        const name = v.name.trim();
        if (!name) return tr('form.required');
        void withLoading(tr('account.loading_sync'), () => registerTvAsNewDevice(this.ctx.core.raw, this.ctx.store, relayUrl, name, pin))
          .then(() => this.performAccountSync(relayUrl, pin))
          .catch((e) => this.ctx.toast(this.accountErrorText(e)));
      }
    );
  }

  private confirmAccountSignOut(): void {
    this.withMainProfilePin((pin) => {
      this.ctx.modal.confirm(tr('account.signout_confirm'), () => {
        try {
          signOutTvAccount(this.ctx.core.raw, this.ctx.store, pin);
          this.refresh();
        } catch (e) {
          this.ctx.toast(this.accountErrorText(e));
        }
      });
    });
  }

  private showAccountLgpdModal(): void {
    const okBtn = h('span', { class: 'btn primary focusable focus', text: tr('common.ok') });
    okBtn.addEventListener('click', () => this.ctx.modal.closeTop());
    const el = h(
      'div',
      { class: 'modal' },
      h('h2', { text: tr('account.lgpd_title') }),
      h('div', { class: 'account-lgpd', text: tr('account.lgpd_body') }),
      h('div', { class: 'btns', style: { marginTop: '14px' } }, okBtn),
    );
    this.ctx.modal.show({
      el,
      onKey: (k) => {
        if (k === 'ok' || k === 'back') this.ctx.modal.closeTop();
        return true;
      },
    });
  }

  async receivePhoneAccount(
    req: { op: 'create' | 'login'; username: string; password: string; deviceName?: string },
    ack: (ok: boolean, reason?: string) => void
  ): Promise<void> {
    const relayUrl = accountRelayBase(this.ctx.relayUrl);
    if (!relayUrl || !this.ctx.core.raw.sensitive_allowed()) {
      ack(false, 'blocked');
      return;
    }
    this.ctx.toast(tr('account.phone_received'));
    this.withMainProfilePin((pin) => {
      void (async () => {
        if (req.op === 'create') {
          const st = evaluateAccountPassword(this.ctx.core.raw, req.password, req.username);
          if (!st.accepted) {
            ack(false, 'weak');
            this.ctx.toast(tr('account.rule_hint'));
            return;
          }
          try {
            const devName = req.deviceName || (isDesktopUi() ? (getLang() === 'en' ? 'Computer' : getLang() === 'es' ? 'Equipo' : 'Computador') : 'TV');
            const created = await withLoading(tr('account.loading_create'), async () => {
              const prefsJson = JSON.stringify(exportPlayerPrefs(this.ctx.prefs()));
              return await createTvAccount(
                this.ctx.core.raw,
                this.ctx.store,
                relayUrl,
                req.username,
                req.password,
                devName,
                prefsJson,
                pin
              );
            });
            ack(true);
            this.ctx.refresh();
            await this.showRecoveryCodeMandatoryModal(created.recovery_code);
            // grava a identidade dos perfis que acabou de subir
            this.ctx.withSuppressedAccountDirty?.(() => this.ctx.persistUser());
            this.ctx.toast(tr(created.session_saved ? 'account.created_ok' : 'account.not_saved'));
          } catch (e) {
            const msg = e instanceof Error ? e.message : String(e);
            ack(false, msg === 'account.invalid_cred' ? 'invalid_cred' : 'rejected');
            this.ctx.toast(this.accountErrorText(e));
          }
        } else {
          try {
            const unlocked = await withLoading(tr('account.loading_auth'), async () =>
              await unlockTvAccountPassword(this.ctx.core.raw, relayUrl, req.username, req.password, pin)
            );
            ack(true);
            this.promptBindDeviceAndSync(relayUrl, unlocked, pin);
          } catch (e) {
            const msg = e instanceof Error ? e.message : String(e);
            ack(false, msg === 'account.invalid_cred' ? 'invalid_cred' : 'rejected');
            this.ctx.toast(this.accountErrorText(e));
          }
        }
      })();
    });
  }
}

