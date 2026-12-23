// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Avisos publicados em `announcements.json`, junto do painel. Só texto puro; campos desconhecidos são ignorados. */

import type { Lang } from './i18n';

export type AnnouncementLevel = 'info' | 'important';

export interface Announcement {
  id: string;
  level: AnnouncementLevel;
  starts_at: string;
  expires_at: string;
  platforms: string[];
  min_version: string | null;
  max_version: string | null;
  title: Record<string, string>;
  body: Record<string, string>;
}

/** Mesmos limites que o app aplica ao baixar o arquivo. */
export const MAX_FILE_BYTES = 64 * 1024;
export const MAX_ITEMS = 20;
export const MAX_TITLE_CHARS = 120;
export const MAX_BODY_CHARS = 1000;

const LANG_KEY: Record<Lang, string> = { pt: 'pt-BR', en: 'en', es: 'es' };

function isText(value: unknown, max: number): value is Record<string, string> {
  if (!value || typeof value !== 'object') return false;
  const rec = value as Record<string, unknown>;
  return ['pt-BR', 'en', 'es'].every((k) => typeof rec[k] === 'string' && [...(rec[k] as string)].length <= max);
}

/** Interpreta o texto do arquivo; grande demais ou ilegível vale como "sem avisos". */
export function parseAnnouncementsFile(text: string): unknown {
  if (new TextEncoder().encode(text).length > MAX_FILE_BYTES) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

/** Valida um item do arquivo; devolve `null` quando ele não segue o contrato. */
export function parseAnnouncement(raw: unknown): Announcement | null {
  if (!raw || typeof raw !== 'object') return null;
  const a = raw as Record<string, unknown>;
  const version = (v: unknown): boolean => v === null || v === undefined || (typeof v === 'string' && /^\d+(\.\d+)*$/.test(v));
  if (typeof a.id !== 'string' || !a.id) return null;
  if (a.level !== 'info' && a.level !== 'important') return null;
  if (typeof a.starts_at !== 'string' || Number.isNaN(Date.parse(a.starts_at))) return null;
  if (typeof a.expires_at !== 'string' || Number.isNaN(Date.parse(a.expires_at))) return null;
  if (!Array.isArray(a.platforms) || !a.platforms.every((p) => p === 'tizen' || p === 'android' || p === 'desktop' || p === 'web')) return null;
  if (!version(a.min_version) || !version(a.max_version)) return null;
  if (!isText(a.title, MAX_TITLE_CHARS) || !isText(a.body, MAX_BODY_CHARS)) return null;
  return {
    id: a.id,
    level: a.level,
    starts_at: a.starts_at,
    expires_at: a.expires_at,
    platforms: a.platforms as string[],
    min_version: (a.min_version as string | null) ?? null,
    max_version: (a.max_version as string | null) ?? null,
    title: a.title,
    body: a.body,
  };
}

function compareVersions(a: string, b: string): number {
  const left = a.split('.').map(Number);
  const right = b.split('.').map(Number);
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const diff = (left[i] || 0) - (right[i] || 0);
    if (diff !== 0) return Math.sign(diff);
  }
  return 0;
}

/** Avisos vigentes para o painel (plataforma `web`), os importantes primeiro. */
export function activeAnnouncements(doc: unknown, now: number, version: string): Announcement[] {
  const file = doc as { version?: unknown; items?: unknown } | null;
  if (!file || file.version !== 1 || !Array.isArray(file.items)) return [];
  return file.items
    .slice(0, MAX_ITEMS)
    .map(parseAnnouncement)
    .filter((a): a is Announcement => a !== null)
    .filter(
      (a) =>
        a.platforms.includes('web') &&
        now >= Date.parse(a.starts_at) &&
        now < Date.parse(a.expires_at) &&
        (a.min_version === null || compareVersions(version, a.min_version) >= 0) &&
        (a.max_version === null || compareVersions(version, a.max_version) <= 0)
    )
    .sort((a, b) => Number(b.level === 'important') - Number(a.level === 'important'));
}

export function announcementText(a: Announcement, lang: Lang): { title: string; body: string } {
  return { title: a.title[LANG_KEY[lang]], body: a.body[LANG_KEY[lang]] };
}
