// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Abertura de trailers do YouTube:
 * - Na TV Samsung (Tizen): abre diretamente o app oficial do YouTube (ID `111299001912`)
 *   via `tizen.application.launchAppControl` com `ApplicationControlData('PAYLOAD', ['#play?v=<id>'])`
 *   e `uri: null` (formato de deep-link Samsung Tizen Web API, evitando abrir o navegador da TV).
 *   Fonte: Samsung Smart TV Seller Office / Tizen ApplicationControl (`launchAppControl` com
 *   appId `111299001912` e payload `#play?v=<id>` para o cliente YouTube Cobalt/Tizen).
 *   Se o app do YouTube não estiver instalado ou falhar, devolve `{ ok: false, reason: 'no_youtube' }`.
 * - No navegador do PC em modo DEV: abre `https://www.youtube.com/watch?v=<id>` em nova aba.
 */

import { isDevBrowser, isTizen } from './platform';

export const SAMSUNG_YOUTUBE_APP_ID = '111299001912';

export type TrailerResult =
  | { ok: true; via: 'tizen' | 'browser' }
  | { ok: false; reason: 'invalid_key' | 'no_youtube' | 'unavailable' };

export interface TizenAppApi {
  ApplicationControl?: new (
    operation: string,
    uri?: string | null,
    mime?: string | null,
    category?: string | null,
    data?: unknown[],
  ) => unknown;
  ApplicationControlData?: new (key: string, value: string[]) => unknown;
  application?: {
    launchAppControl?: (
      appControl: unknown,
      id: string | null,
      onSuccess?: () => void,
      onError?: (err: unknown) => void,
    ) => void;
    launch?: (id: string, onSuccess?: () => void, onError?: (err: unknown) => void) => void;
  };
}

export interface TrailerEnv {
  tizen?: TizenAppApi;
  isTizen?: boolean;
  isDevBrowser?: boolean;
  openTab?: (url: string) => unknown;
}

const VALID_YT_ID = /^[A-Za-z0-9_-]{6,20}$/;

/** Extrai o id do vídeo de uma chave pura ou URL do YouTube. */
export function normalizeYoutubeKey(raw: string | null | undefined): string | null {
  const s = (raw ?? '').trim();
  if (!s) return null;
  if (VALID_YT_ID.test(s)) return s;
  const short = /youtu\.be\/([A-Za-z0-9_-]{6,20})/i.exec(s);
  if (short) return short[1];
  const watch = /[?&]v=([A-Za-z0-9_-]{6,20})/i.exec(s);
  if (watch) return watch[1];
  const path = /youtube\.com\/(?:embed|shorts|v|live)\/([A-Za-z0-9_-]{6,20})/i.exec(s);
  if (path) return path[1];
  return null;
}

export function youtubeWatchUrl(key: string): string {
  return `https://www.youtube.com/watch?v=${encodeURIComponent(key)}`;
}

/** Abre o trailer com o id do vídeo no YouTube (Tizen app `111299001912` ou aba em DEV). */
export function openTrailer(rawKey: string | null | undefined, env: TrailerEnv = {}): Promise<TrailerResult> {
  const key = normalizeYoutubeKey(rawKey);
  if (!key) return Promise.resolve({ ok: false, reason: 'invalid_key' });

  const tizenFlag = env.isTizen ?? isTizen();
  const w = typeof window !== 'undefined' ? (window as unknown as { tizen?: TizenAppApi }) : undefined;
  const tizen = env.tizen ?? w?.tizen;

  if (tizenFlag) {
    const app = tizen?.application;
    if (
      !app ||
      typeof app.launchAppControl !== 'function' ||
      typeof tizen?.ApplicationControl !== 'function' ||
      typeof tizen?.ApplicationControlData !== 'function'
    ) {
      return Promise.resolve({ ok: false, reason: 'no_youtube' });
    }

    return new Promise<TrailerResult>((resolve) => {
      try {
        const payload = new tizen.ApplicationControlData!('PAYLOAD', [`#play?v=${key}`]);
        const ctrl = new tizen.ApplicationControl!(
          'http://tizen.org/appcontrol/operation/view',
          null,
          null,
          null,
          [payload],
        );
        app.launchAppControl!(
          ctrl,
          SAMSUNG_YOUTUBE_APP_ID,
          () => resolve({ ok: true, via: 'tizen' }),
          () => resolve({ ok: false, reason: 'no_youtube' }),
        );
      } catch {
        resolve({ ok: false, reason: 'no_youtube' });
      }
    });
  }

  const devFlag = env.isDevBrowser ?? isDevBrowser();
  if (devFlag) {
    try {
      const opener = env.openTab ?? ((u: string) => window.open(u, '_blank', 'noopener'));
      opener(youtubeWatchUrl(key));
      return Promise.resolve({ ok: true, via: 'browser' });
    } catch {
      return Promise.resolve({ ok: false, reason: 'unavailable' });
    }
  }

  return Promise.resolve({ ok: false, reason: 'unavailable' });
}
