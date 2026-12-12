/** Detecção de plataforma e ambiente (TV Samsung x navegador de desenvolvimento). */

interface TizenWindow {
  tizen?: unknown;
  webapis?: { avplay?: unknown };
}

export function hasAvPlay(): boolean {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as TizenWindow | undefined;
  return !!(w && w.webapis && w.webapis.avplay);
}

export function isTizen(): boolean {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as TizenWindow | undefined;
  return !!(w && (w.tizen || hasAvPlay()));
}

/** `true` só no servidor de desenvolvimento Vite, fora da TV (as rotas de proxy só existem aí). */
export function isDevBrowser(): boolean {
  let dev = false;
  try {
    dev = !!import.meta.env?.DEV;
  } catch {
    dev = false;
  }
  return dev && !isTizen();
}
