// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Pré-aquecimento do cálculo de recomendações.
 *
 * A primeira chamada de `recommendations_begin` em catálogo grande custava ~2 ms no PC (~12 ms com a
 * CPU 6x mais lenta da TV) contra ~0,15 ms nas seguintes: o código do núcleo ainda não tinha sido
 * executado nem compilado pelo motor do WebAssembly e as tabelas de normalização de texto estavam
 * frias. Executar o mesmo caminho uma vez, num motor descartável minúsculo e fora do caminho da
 * tela Início, deixa a primeira chamada real perto de uma repetição.
 *
 * Nada do perfil é tocado: o motor descartável é outra instância, com um catálogo de três filmes
 * fictícios, que é liberada logo depois. Sem dependências de execução, para poder rodar em Node.
 */

export interface WarmupEngine {
  load_m3u?(id: string, bytes: Uint8Array, base?: string | null): string;
  items_page?(kind: string, cat: string, off: number, lim: number): string;
  toggle_vote?(id: string, vote: number, now: number): number;
  recommendations_begin?(now: number, watched: string): boolean;
  recommendations_total?(): number;
  recommendations_step?(offset: number, limit: number): number;
  recommendations_finish?(): string;
  free?(): void;
}

const WARMUP_PLAYLIST =
  '#EXTM3U\n' +
  '#EXTINF:-1 group-title="FILMES | Ação",Origem (2010)\nhttp://warmup.invalid/movie/1.mp4\n' +
  '#EXTINF:-1 group-title="FILMES | Ação",Destino (2011)\nhttp://warmup.invalid/movie/2.mp4\n' +
  '#EXTINF:-1 group-title="FILMES | Ação",Retorno (2012)\nhttp://warmup.invalid/movie/3.mp4\n';

/** Roda o caminho completo uma vez; devolve `false` se o motor não oferece recomendações. */
export function warmRecommendations(create: () => WarmupEngine): boolean {
  let engine: WarmupEngine | undefined;
  try {
    engine = create();
    const e = engine;
    if (!e.load_m3u || !e.items_page || !e.toggle_vote || !e.recommendations_begin || !e.recommendations_total || !e.recommendations_step || !e.recommendations_finish) return false;
    e.load_m3u('warmup', new TextEncoder().encode(WARMUP_PLAYLIST), null);
    const first = (JSON.parse(e.items_page('vod', '', 0, 1)) as { items: { id: string }[] }).items[0];
    if (!first) return false;
    const now = Math.floor(Date.now() / 1000);
    e.toggle_vote(first.id, 1, now);
    if (e.recommendations_begin(now, '[]')) {
      const total = e.recommendations_total();
      for (let offset = 0; offset < total;) offset = e.recommendations_step(offset, 100);
      e.recommendations_finish();
    }
    return true;
  } catch {
    return false;
  } finally {
    try { engine?.free?.(); } catch { /* o motor descartável não importa mais */ }
  }
}

/** Agenda o aquecimento para um momento ocioso, sem atrasar a abertura nem a carga do catálogo. */
export function scheduleRecommendationWarmup(create: () => WarmupEngine, enabled = true, delayMs = 1500): void {
  if (!enabled || typeof setTimeout !== 'function') return;
  setTimeout(() => {
    const w = globalThis as { requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number };
    if (typeof w.requestIdleCallback === 'function') w.requestIdleCallback(() => { warmRecommendations(create); }, { timeout: 10_000 });
    else warmRecommendations(create);
  }, delayMs);
}
