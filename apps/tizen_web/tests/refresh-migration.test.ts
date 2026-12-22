// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { MemoryKV, migrateSourceRefresh, REFRESH_ON_OPEN, Store } from '../src/core/storage';
import type { SourceRecord } from '../src/types';
import { autoRefreshDelay } from '../src/core/boot-delay';

const base = { id: 's', name: 'Teste', kind: 'm3u_url', url: '', username: null,
  secret_ref: null, user_agent: null } as SourceRecord;

it('migra o padrão antigo (12 e 24 h) para "ao abrir" uma vez e preserva a escolha posterior', () => {
  const store = new Store(new MemoryKV());
  store.save('sources', [{ ...base, refresh_hours: 12 }]);
  expect(migrateSourceRefresh(store)[0].refresh_hours).toBe(REFRESH_ON_OPEN);
  store.save('sources', [{ ...base, refresh_hours: 12 }]);
  expect(migrateSourceRefresh(store)[0].refresh_hours).toBe(12);
  store.save('sources', [{ ...base, refresh_hours: 24 }, { ...base, id: 'm', refresh_hours: 0 }]);
  expect(migrateSourceRefresh(store).map(s => s.refresh_hours)).toEqual([24, 0]);
});

it('fonte sem intervalo vira "ao abrir"', () => {
  const store = new Store(new MemoryKV());
  store.save('sources', [{ ...base, refresh_hours: null }]);
  expect(migrateSourceRefresh(store)[0].refresh_hours).toBe(REFRESH_ON_OPEN);
});

it('a folga do boot encurta para a atualização ao abrir', () => {
  expect(autoRefreshDelay(0, 1000, true, false)).toBe(59_000);
  expect(autoRefreshDelay(0, 4000, true, false, 3000)).toBe(0);
});
