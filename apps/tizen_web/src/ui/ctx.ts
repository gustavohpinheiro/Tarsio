// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Contexto compartilhado pelas telas e contrato de tela. */

import type { Core } from '../core/engine';
import type { Net } from '../core/net';
import type { SourceLoader } from '../core/sources';
import type { Prefs, Store } from '../core/storage';
import type { ResumeStore } from '../core/resume';
import type { ImdbManager } from '../core/imdb';
import type { EpgManager } from '../core/epg';
import type { TmdbManager } from '../core/tmdb';
import type { LogicalKey } from '../input/keys';
import type { Effect, Item, Snapshot } from '../types';
import type { PlaybackController } from './playback';
import type { ModalHost } from './modal';
import type { TvRelay } from '../core/relay';

export type Route = 'home' | 'live' | 'movies' | 'series' | 'continue' | 'watched' | 'guide' | 'favorites' | 'recordings' | 'search' | 'settings';

export interface Ctx {
  relay?: TvRelay;
  relayUrl?: string;
  announcements?: import('../core/announcements').Announcements;
  core: Core;
  store: Store;
  net: Net;
  loader: SourceLoader;
  playback: PlaybackController;
  modal: ModalHost;
  resume: ResumeStore;
  imdb: ImdbManager;
  tmdb: TmdbManager;
  epg: EpgManager;
  recorder?: import('../core/recorder').RecordingController;
  startOrToggleRecording?(item: Item, programTitle?: string | null, scheduledEndAt?: number | null): void;
  scheduleRecording?(item: Item, prog: import('../types').ProgramInfo): void;
  playRecording?(rec: import('../types').RecordingEntry): void;
  askRecordingNotice?(onAccepted: () => void): void;
  snap(): Snapshot;
  dispatch(action: Record<string, unknown>): void;
  applyEffects?(effects: Effect[]): void;
  /** `section` abre uma seção específica das Configurações. */
  go(route: Route, section?: string): void;
  toast(text: string, ms?: number): void;
  offerUndo?(undo: () => void): void;
  prefs(): Prefs;
  savePrefs(p: Partial<Prefs>): void;
  /** Áudio do perfil ativo (guardado no núcleo, por perfil) e sua troca (salva e vale na hora). */
  audioPrefs(): import('../core/audio').AudioPrefs;
  setAudio(audio: import('../core/audio').AudioPrefs): void;
  nowSec(): number;
  persistUser(): void;
  withSuppressedAccountDirty?(fn: () => void): void;
  /** Uma fonte foi removida: esquece estados por fonte da casca (ex.: aviso de servidor alternativo). */
  sourceRemoved?(id: string): void;
  unlockPin(pin: string): boolean;
  selectProfile(id: string): void;
  discardHomeLink?(): void;
  setAnonymous?(enabled: boolean): void;
  /** Abre os detalhes de um filme/série. */
  openDetail(item: Item): void;
  /** Reproduz um programa passado (catch-up) de um canal. */
  playCatchup(channelId: string, url: string): void;
  /** Toca um item (filme/episódio/canal) pelo núcleo. `choice` evita a pergunta "Continuar / Do início". */
  playItem(id: string, choice?: 'resume' | 'start'): void;
  /** Abre a edição de uma fonte (respeitando PIN e perfil ativo). */
  editSource?(id: string): void;
  /** Equivale a apertar Voltar (botão "← Voltar" e clique direito). */
  pressBack(): void;
  /** Modo leve ativo (sem posters nas listas, sem sombras/transições). */
  isLight(): boolean;
  /** Re-lê o snapshot e redesenha a tela atual. */
  refresh(): void;
  /** Versão monotônica do estado de usuário/retomada (favoritos, assistidos, progresso). */
  stateRevision(): number;
  /** Rect do #stage em coordenadas base -> tela (para o vídeo nativo). */
  isLoading(): boolean;
  isSourceLoading?(id: string): boolean;
  /** Cache inicial ainda está sendo restaurado. */
  isBootLoading?(): boolean;
  /** A Busca recém-aberta pergunta (uma vez) se foi aberta pela tecla de voz do controle (começa a ouvir). */
  takeVoiceRequest?(): boolean;
  /** Termo falado pelo assistente da TV antes de abrir a Busca (uma vez). */
  takeVoiceQuery?(): string | null;
  /** Chromecast (só onde o casco tem a ponte `TarsioCast`; ausente no Tizen e no navegador). */
  cast?: import('../core/cast').CastClient;
  /** Transmite o item pelo Chromecast (o núcleo autoriza); `onStarted` roda quando o casco aceitou e o player local já parou. */
  castItem?(id: string, startMs?: number, onStarted?: () => void): void;
}

export interface Screen {
  readonly el: HTMLElement;
  /** Devolve `true` se consumiu a tecla. */
  onKey(k: LogicalKey): boolean;
  /** Chamado quando a tela entra em cena (já anexada ao DOM). */
  onShow?(): void;
  onHide?(): void;
  /** O snapshot ou o catálogo mudou. */
  refresh?(): void;
}

/** Chaves de perfil: `identity` identifica quem assiste; `access` inclui estado de PIN e modo anônimo. */
export function readProfileKeys(ctx: Pick<Ctx, 'core' | 'resume'>): { identity: string; access: string } {
  let active = '';
  let authPending = false;
  try {
    const state = JSON.parse(ctx.core.raw.profiles?.() ?? '') as { active?: string; auth_pending?: boolean };
    active = state.active ?? '';
    authPending = !!state.auth_pending;
  } catch {
    /* núcleo simulado sem profiles() válido */
  }
  const resumeProfile = ctx.resume.activeProfile?.() ?? '';
  const accessRev = ctx.core.raw.access_revision?.() ?? 0;
  const anon = ctx.core.raw.anonymous?.() ? 1 : 0;
  const identity = `${active}|${resumeProfile}`;
  return { identity, access: `${identity}|${authPending ? 1 : 0}|${accessRev}|${anon}` };
}

/** Identidade do perfil ativo (para descartar foco, filtros e telas suspensas só ao trocar de perfil). */
export function profileIdentityKey(ctx: Pick<Ctx, 'core' | 'resume'>): string {
  return readProfileKeys(ctx).identity;
}

/** Identidade do perfil ativo e seu estado de acesso, para isolar caches de tela e conteúdo visível. */
export function profileAccessKey(ctx: Pick<Ctx, 'core' | 'resume'>): string {
  return readProfileKeys(ctx).access;
}
