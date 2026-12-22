// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Decodificação do formato antigo fora da interface, sem acesso a rede ou armazenamento. */
type LegacyState = { records?: unknown[]; seen?: unknown[]; tmdb?: unknown[] };
let state: Required<LegacyState> | null = null;
self.onmessage = (event: MessageEvent<{ id: number; method: string; bytes?: ArrayBuffer; offset?: number; limit?: number }>) => {
  const { id, method } = event.data;
  try {
    if (method === 'begin') {
      const value: unknown = JSON.parse(new TextDecoder('utf-8').decode(event.data.bytes));
      const input: LegacyState = Array.isArray(value) ? { records: value } : value as LegacyState;
      if (!input || !Array.isArray(input.records) || (input.seen !== undefined && !Array.isArray(input.seen)) || (input.tmdb !== undefined && !Array.isArray(input.tmdb))) throw new Error('estado inválido');
      state = { records: input.records, seen: input.seen ?? [], tmdb: input.tmdb ?? [] };
      self.postMessage({ id, value: { seen: state.records.length + state.seen.length, tmdb: state.tmdb.length } });
    } else if (method === 'page' && state) {
      const offset = Math.max(0, event.data.offset ?? 0), limit = Math.max(1, event.data.limit ?? 64);
      const total = state.records.length + state.seen.length + state.tmdb.length;
      const end = Math.min(total, offset + limit);
      const records: unknown[] = [], seen: unknown[] = [], tmdb: unknown[] = [];
      for (let i = offset; i < end; i++) {
        if (i < state.records.length) records.push(state.records[i]);
        else if (i < state.records.length + state.seen.length) seen.push(state.seen[i - state.records.length]);
        else tmdb.push(state.tmdb[i - state.records.length - state.seen.length]);
      }
      self.postMessage({ id, value: { records, seen, tmdb, next: end, more: end < total } });
    } else throw new Error('operação inválida');
  } catch (error) {
    self.postMessage({ id, error: error instanceof Error ? error.message : 'estado inválido' });
  }
};
