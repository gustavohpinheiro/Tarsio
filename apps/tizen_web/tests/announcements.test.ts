// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { Announcements, announcementText, compareVersions, currentAnnouncements, parseAnnouncements, type AnnouncementsDeps } from '../src/core/announcements';
import { MemoryKV, Store } from '../src/core/storage';

const day = 86400;
const now = Date.parse('2027-01-01T00:00:00Z') / 1000;
const entry = (over: Record<string, unknown> = {}) => ({ id: 'a', level: 'info', starts_at: '2026-12-22T00:00:00Z', expires_at: '2027-01-22T00:00:00Z',
  platforms: ['tizen', 'web'], min_version: null, max_version: null, title: { 'pt-BR': 'Olá', en: 'Hello', es: 'Hola' }, body: { en: '<b>text</b>' }, extra: 1, ...over });
const file = (items: unknown[], extra: Record<string, unknown> = {}) => JSON.stringify({ version: 1, items, ...extra });

function setup(body: () => string, over: Partial<AnnouncementsDeps> = {}) {
  const clock = { now };
  const calls: number[] = [];
  const service = new Announcements({ store: new Store(new MemoryKV()), platform: 'tizen', appVersion: '0.1.0', nowSec: () => clock.now, enabled: () => true,
    fetch: async () => { calls.push(clock.now); return { bytes: new TextEncoder().encode(body()), etag: '' }; }, ...over });
  return { service, clock, calls };
}

describe('avisos', () => {
  it('valida tipos e tamanhos e ignora campos desconhecidos', () => {
    expect(parseAnnouncements('nada')).toBeNull();
    expect(parseAnnouncements(JSON.stringify({ version: 2, items: [] }))).toBeNull();
    const items = parseAnnouncements(file([entry(), entry({ id: 'b', level: 'urgent' }), entry({ id: 'c', title: 'x' }), entry({ id: 'd', title: { en: 'x'.repeat(121) } }),
      entry({ id: 'e', starts_at: 'ontem' }), entry({ id: 'f', min_version: 'v1' }), entry(), null], { other: true }))!;
    expect(items.map(a => a.id)).toEqual(['a']);
    expect(items[0]).not.toHaveProperty('extra');
    expect(announcementText(items[0].body, 'es')).toBe('<b>text</b>');
  });

  it('aplica os mesmos limites do painel', () => {
    const many = Array.from({ length: 25 }, (_, i) => entry({ id: 'n' + i }));
    expect(parseAnnouncements(file(many))).toHaveLength(20);
    expect(parseAnnouncements(file([entry({ body: { en: 'x'.repeat(1000) } })]))).toHaveLength(1);
    expect(parseAnnouncements(file([entry({ body: { en: 'x'.repeat(1001) } })]))).toHaveLength(0);
  });

  it('respeita plataforma, versão e datas', () => {
    const items = parseAnnouncements(file([entry(), entry({ id: 'future', starts_at: '2027-02-01T00:00:00Z' }), entry({ id: 'past', expires_at: '2026-12-31T00:00:00Z' }),
      entry({ id: 'android', platforms: ['android'] }), entry({ id: 'computer', platforms: ['desktop'] }), entry({ id: 'newer', min_version: '0.2' }), entry({ id: 'older', max_version: '0.0.9' })]))!;
    expect(currentAnnouncements(items, 'tizen', '0.1.0', now).map(a => a.id)).toEqual(['a']);
    expect(currentAnnouncements(items, 'android', '0.2.0', now).map(a => a.id)).toEqual(['android']);
    expect(currentAnnouncements(items, 'desktop', '0.1.0', now).map(a => a.id)).toEqual(['computer']);
    expect(compareVersions('0.10', '0.9')).toBe(1);
    expect(compareVersions('1.0', '1.0.0')).toBe(0);
  });

  it('consulta no máximo uma vez por dia e guarda o que foi visto', async () => {
    const { service, clock, calls } = setup(() => file([entry({ level: 'important' })]));
    expect(await service.check()).toBe(true);
    await service.check();
    clock.now += day - 1;
    await service.check();
    expect(calls).toHaveLength(1);
    expect(service.unseen('important').map(a => a.id)).toEqual(['a']);
    service.markSeen(['a']);
    clock.now += 1;
    await service.check();
    expect(calls).toHaveLength(2);
    expect(service.unseen('important')).toEqual([]);
    expect(service.current()).toHaveLength(1);
  });

  it('falha, arquivo grande ou inválido mantêm o anterior em silêncio', async () => {
    let body = file([entry()]);
    const { service, clock } = setup(() => { if (body === 'erro') throw new Error('rede'); return body; });
    await service.check();
    for (const next of ['erro', 'x', file([entry({ id: 'z' })]) + ' '.repeat(70_000)]) {
      body = next; clock.now += day;
      expect(await service.check()).toBe(false);
      expect(service.current().map(a => a.id)).toEqual(['a']);
    }
  });

  it('desligado não consulta nem sinaliza', async () => {
    const { service, calls } = setup(() => file([entry()]), { enabled: () => false });
    expect(await service.check()).toBe(false);
    expect(calls).toEqual([]);
    expect(service.unseen('info')).toEqual([]);
  });
});
