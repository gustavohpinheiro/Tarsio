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

/**
 * TVs Tizen 5.x ou anteriores, Chromium anterior ao 80, ou até 1 GB de RAM: Modo leve ligado de início.
 * O build wasm legado sozinho não liga: o Chromium 85 da Tizen 6.5 (TVs de 2021, 2 GB) também cai
 * no build legado e perdia as capas sem precisar.
 */
export function shouldAutoLight(env: PerfEnv): boolean {
  if (env.deviceMemory !== undefined && env.deviceMemory <= 1) return true;
  const v = tizenVersion(env.userAgent);
  if (v !== null && v < 6) return true;
  const chrome = /(?:Chrome|Chromium)\/(\d+)/i.exec(env.userAgent ?? '');
  return chrome !== null && Number(chrome[1]) < 80;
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
}

export function perfProfile(light: boolean): PerfProfile {
  return light
    ? { light: true, focusDetailDelay: 140, pageSize: 40, maxPages: 6, imgConcurrency: 2, imgCache: 24 }
    : { light: false, focusDetailDelay: 100, pageSize: 100, maxPages: 12, imgConcurrency: 4, imgCache: 120 };
}
