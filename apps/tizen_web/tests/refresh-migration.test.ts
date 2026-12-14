import { expect, it } from 'vitest';
import { MemoryKV, migrateSourceRefresh, Store } from '../src/core/storage';
import type { SourceRecord } from '../src/types';

it('migra 12 horas uma vez e preserva escolha posterior', () => {
  const store = new Store(new MemoryKV());
  const source = { id: 's', name: 'Teste', kind: 'm3u_url', url: '', username: null,
    secret_ref: null, user_agent: null, refresh_hours: 12 } as SourceRecord;
  store.save('sources', [source]);
  expect(migrateSourceRefresh(store)[0].refresh_hours).toBe(24);
  store.save('sources', [source]);
  expect(migrateSourceRefresh(store)[0].refresh_hours).toBe(12);
});