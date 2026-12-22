// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Perfil de desempenho: decide o "Modo leve" automático e os tamanhos de página para TVs antigas. */

export interface PerfEnv {
  /** Build wasm legado (WebAssembly MVP): TV antiga. */
  legacyWasm?: boolean;
  /** `navigator.deviceMemory` (GB), quando existir. */
  deviceMemory?: number;
  /** User-Agent (para extrair a versão do Tizen). */
  userAgent?: string;
}

/** Versão principal.menor do Tizen no UA (ex.: "Tizen 4.0" -> 4), ou `null`. */
export function tizenVersion(ua: string | undefined): number | null {
  const m = /Tizen[ /](\d+(?:\.\d+)?)/i.exec(ua ?? '');
  return m ? parseFloat(m[1]) : null;
}

/** O Modo leve é sempre uma escolha do usuário. */
export function shouldAutoLight(_env: PerfEnv): boolean {
  return false;
}

/** Aplica uma única vez a regra 4, preservando escolhas feitas depois da migração. */
export function lightModeAfterMigration(env: PerfEnv, checked: boolean, rule: number | undefined, enabled: boolean): boolean {
  if (!checked) return enabled || shouldAutoLight(env);
  const revision = rule ?? 1;
  if (revision >= 5 || !enabled) return enabled;
  // A regra 4 ativava automaticamente em aparelhos que informam até 1 GB.
  if (env.deviceMemory !== undefined && env.deviceMemory <= 1) return false;
  if (revision >= 4) return enabled;
  const tizen = tizenVersion(env.userAgent);
  const chrome = /(?:Chrome|Chromium)\/(\d+)/i.exec(env.userAgent ?? '');
  const legacyRule = revision < 2 && !!env.legacyWasm;
  const tizenRule = tizen !== null && tizen < (revision >= 3 ? 6 : 5);
  const chromeRule = revision >= 3 && chrome !== null && Number(chrome[1]) < 80;
  // A regra antiga não gravava a origem da escolha: nesses aparelhos desfaz uma vez.
  return !(legacyRule || tizenRule || chromeRule);
}

export interface PerfProfile {
  light: boolean;
  /** Atraso para atualizar imagens e detalhes do item focado. */
  focusDetailDelay: number;
  /** Itens por página pedida ao núcleo. */
  pageSize: number;
  /** Páginas mantidas em cache. */
  maxPages: number;
  /** Imagens decodificando ao mesmo tempo. */
  imgConcurrency: number;
  /** Capacidade do cache LRU de imagens já carregadas. */
  imgCache: number;
  /** Modo economia (aparelho com pouca RAM, decidido pelo casco nativo): orçamento menor, mesmo layout. */
  economy: boolean;
  /** Escala da largura pedida para as capas (1 = tamanho exibido x densidade; menor que 1 economiza memória). */
  coverScale: number;
  /** Prévia de vídeo no Ao vivo em 3 colunas. */
  livePreview: boolean;
}

/** Perfil de aparelho que o casco nativo informa (`device_profile`): só `economy` muda o orçamento. */
export type DeviceClass = 'normal' | 'economy';

export function parseDeviceClass(v: unknown): DeviceClass {
  return v === 'economy' ? 'economy' : 'normal';
}

export function perfProfile(light: boolean, economy = false): PerfProfile {
  if (economy) {
    // Parte do Modo leve (páginas de 40, 2 imagens ao mesmo tempo) mas ainda mais enxuto: 4 páginas em cache (leve: 6), cache de 16 imagens (leve: 24), capas a 0,75x e sem prévia de vídeo.
    return { light, focusDetailDelay: 140, pageSize: 40, maxPages: 4, imgConcurrency: 2, imgCache: 16, economy: true, coverScale: 0.75, livePreview: false };
  }
  return light
    ? { light: true, focusDetailDelay: 140, pageSize: 40, maxPages: 6, imgConcurrency: 2, imgCache: 24, economy: false, coverScale: 1, livePreview: true }
    : { light: false, focusDetailDelay: 100, pageSize: 100, maxPages: 12, imgConcurrency: 4, imgCache: 120, economy: false, coverScale: 1, livePreview: true };
}
