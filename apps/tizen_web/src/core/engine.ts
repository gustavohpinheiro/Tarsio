// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { BlobCodec } from './blobs';
import type {
  CategoryInfo,
  Effect,
  EngineApi,
  Item,
  Kind,
  MediaMetadata,
  NowNext,
  Page,
  PlayRequest,
  ProgramInfo,
  Snapshot,
  TmdbSessionApi,
  XtreamApiUrl,
} from '../types';

export interface SeriesInfo extends Item {
  loaded: boolean;
  seasons?: { season: number; episodes: Item[] }[];
}

/** Envoltório tipado sobre o `Engine` wasm: converte JSON em objetos e vice-versa. */
export class Core {
  constructor(
    readonly raw: EngineApi,
    readonly xtreamUrl: XtreamApiUrl,
    /** Compressão dos blobs do IndexedDB (ausente em testes com núcleo simulado). */
    readonly codec?: BlobCodec,
    /** Abre a conferência de um item pela capa (ausente em builds sem TMDb e em núcleos simulados). */
    readonly tmdbSession?: (itemJson: string) => TmdbSessionApi,
  ) {}

  snapshot(): Snapshot {
    return JSON.parse(this.raw.snapshot_json()) as Snapshot;
  }

  /** Envia uma ação ao núcleo e devolve os efeitos que a casca precisa executar. */
  dispatch(action: Record<string, unknown>): Effect[] {
    return JSON.parse(this.raw.dispatch(JSON.stringify(action))) as Effect[];
  }

  categories(kind: Kind): CategoryInfo[] {
    return JSON.parse(this.raw.categories(kind)) as CategoryInfo[];
  }

  page(kind: Kind, category: string, offset: number, limit: number, cursor?: string): Page {
    const s = cursor ? this.raw.items_page(kind, category, offset, limit, cursor) : this.raw.items_page(kind, category, offset, limit);
    return JSON.parse(s) as Page;
  }

  /** Página com ordem por nota do IMDb (`rating`) e nota mínima x10. */
  pageSorted(kind: Kind, category: string, offset: number, limit: number, sort: string, min10: number, cursor?: string): Page {
    const s = cursor ? this.raw.items_page_sorted(kind, category, offset, limit, sort, min10, cursor) : this.raw.items_page_sorted(kind, category, offset, limit, sort, min10);
    return JSON.parse(s) as Page;
  }

  item(id: string): Item | null {
    const s = this.raw.item(id);
    return s ? (JSON.parse(s) as Item) : null;
  }

  search(q: string, limit = 60): Item[] {
    return JSON.parse(this.raw.search(q, limit)) as Item[];
  }

  channelByNumber(n: number): Item | null {
    const s = this.raw.channel_by_number(n);
    return s ? (JSON.parse(s) as Item) : null;
  }

  vodInfo(id: string): Item | null {
    const s = this.raw.vod_info(id);
    return s ? (JSON.parse(s) as Item) : null;
  }

  seriesInfo(id: string): SeriesInfo | null {
    const s = this.raw.series_info(id);
    return s ? (JSON.parse(s) as SeriesInfo) : null;
  }

  metadataGet(id: string, nowSec: number): MediaMetadata | null {
    const s = this.raw.metadata_get?.(id, nowSec);
    return s ? (JSON.parse(s) as MediaMetadata) : null;
  }

  metadataClear(): void {
    this.raw.metadata_clear?.();
  }

  nowNext(ids: string[], nowSec: number): Record<string, NowNext> {
    if (ids.length === 0) return {};
    return JSON.parse(this.raw.now_next(JSON.stringify(ids), nowSec)) as Record<string, NowNext>;
  }

  epgWindow(ids: string[], from: number, to: number): Record<string, ProgramInfo[]> {
    if (ids.length === 0) return {};
    return JSON.parse(this.raw.epg_window(JSON.stringify(ids), from, to)) as Record<string, ProgramInfo[]>;
  }

  playbackRequest(id: string): PlayRequest {
    return JSON.parse(this.raw.playback_request(id)) as PlayRequest;
  }

  catchupUrl(channelId: string, start: number, stop: number, nowSec: number): string {
    return this.raw.catchup_url(channelId, start, stop, nowSec);
  }

  continueWatching(limit = 20): Item[] {
    return JSON.parse(this.raw.continue_watching(limit)) as Item[];
  }

  favorites(limit = 40): Item[] {
    return JSON.parse(this.raw.favorites(limit)) as Item[];
  }
}
