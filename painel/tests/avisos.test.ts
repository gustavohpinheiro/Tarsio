// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { activeAnnouncements, announcementText, parseAnnouncement } from '../src/announcements';

describe('Avisos', () => {
  const file = JSON.parse(readFileSync(new URL('../public/announcements.json', import.meta.url), 'utf8'));
  const item = {
    id: '2026-12-exemplo',
    level: 'info',
    starts_at: '2026-12-22T00:00:00Z',
    expires_at: '2027-01-22T00:00:00Z',
    platforms: ['tizen', 'android', 'web'],
    min_version: null,
    max_version: null,
    title: { 'pt-BR': 'Título', en: 'Title', es: 'Título' },
    body: { 'pt-BR': '<b>texto</b>', en: 'Body', es: 'Texto' },
    extra: 'ignored',
  };
  const now = Date.parse('2026-12-25T00:00:00Z');

  it('the published file follows the contract', () => {
    expect(file.version).toBe(1);
    expect(Array.isArray(file.items)).toBe(true);
    for (const entry of file.items) expect(parseAnnouncement(entry), JSON.stringify(entry)).not.toBeNull();
    expect(new Set(file.items.map((entry: { id: string }) => entry.id)).size).toBe(file.items.length);
  });

  it('shows only current web announcements, important first, as plain text', () => {
    const doc = {
      version: 1,
      items: [
        item,
        { ...item, id: 'late', expires_at: '2026-12-23T00:00:00Z' },
        { ...item, id: 'tv-only', platforms: ['tizen'] },
        { ...item, id: 'newer', min_version: '9.0' },
        { ...item, id: 'broken', title: { en: 'x' } },
        { ...item, id: 'urgent', level: 'important' },
      ],
    };
    const shown = activeAnnouncements(doc, now, '0.1.0');
    expect(shown.map((a) => a.id)).toEqual(['urgent', '2026-12-exemplo']);
    expect(announcementText(shown[1], 'pt').body).toBe('<b>texto</b>');
    expect(shown[1]).not.toHaveProperty('extra');
    expect(activeAnnouncements({ version: 2, items: [item] }, now, '0.1.0')).toEqual([]);
    expect(activeAnnouncements(null, now, '0.1.0')).toEqual([]);
  });
});
