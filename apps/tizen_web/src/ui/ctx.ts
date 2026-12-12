/** Contexto compartilhado pelas telas e contrato de tela. */

import type { Core } from '../core/engine';
import type { Net } from '../core/net';
import type { SourceLoader } from '../core/sources';
import type { Prefs, Store } from '../core/storage';
import type { LogicalKey } from '../input/keys';
import type { Item, Snapshot } from '../types';
import type { PlaybackController } from './playback';
import type { ModalHost } from './modal';

export type Route = 'home' | 'live' | 'movies' | 'series' | 'guide' | 'favorites' | 'search' | 'settings';

export interface Ctx {
  core: Core;
  store: Store;
  net: Net;
  loader: SourceLoader;
  playback: PlaybackController;
  modal: ModalHost;
  snap(): Snapshot;
  dispatch(action: Record<string, unknown>): void;
  go(route: Route): void;
  toast(text: string, ms?: number): void;
  prefs(): Prefs;
  savePrefs(p: Partial<Prefs>): void;
  nowSec(): number;
  persistUser(): void;
  /** Abre os detalhes de um filme/série. */
  openDetail(item: Item): void;
  /** Reproduz um programa passado (catch-up) de um canal. */
  playCatchup(channelId: string, url: string): void;
  /** Toca um item (filme/episódio/canal) pelo núcleo. */
  playItem(id: string): void;
  /** Re-lê o snapshot e redesenha a tela atual. */
  refresh(): void;
  /** Rect do #stage em coordenadas base -> tela (para o vídeo nativo). */
  isLoading(): boolean;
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
