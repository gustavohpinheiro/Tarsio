// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Avisos do projeto: um arquivo estático (`announcements.json`), lido no máximo uma vez por dia. Nada sobre a pessoa é
 * enviado; só há o acesso normal ao endereço. Qualquer falha é silenciosa e o que já estava guardado continua valendo.
 */

export const DEFAULT_ANNOUNCEMENTS_URL = 'https://gustavohpinheiro.github.io/Tarsio/announcements.json';
export const MAX_ANNOUNCEMENTS_BYTES = 64 * 1024;
export const ANNOUNCEMENTS_TIMEOUT_MS = 5000;
const INTERVAL_SEC = 86400;
// os mesmos limites do painel
const MAX_ITEMS = 20;
const MAX_TITLE = 120;
const MAX_BODY = 1000;
const MAX_SEEN = 200;
const STORE_KEY = 'announcements';

export type AnnouncementPlatform = 'tizen' | 'android' | 'desktop' | 'web';
export type AnnouncementLang = 'pt-BR' | 'en' | 'es';
type Texts = Record<AnnouncementLang, string>;

export interface Announcement {
  id: string;
  level: 'info' | 'important';
  starts_at: number | null;
  expires_at: number | null;
  platforms: string[] | null;
  min_version: string | null;
  max_version: string | null;
  title: Texts;
  body: Texts;
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

function texts(value: unknown, max: number): Texts | null {
  const r = record(value);
  if (!r) return null;
  const out = { 'pt-BR': '', en: '', es: '' };
  for (const lang of Object.keys(out) as AnnouncementLang[]) {
    const text = r[lang];
    if (text === undefined) continue;
    if (typeof text !== 'string' || text.length > max) return null;
    out[lang] = text.trim();
  }
  return out.en || out['pt-BR'] || out.es ? out : null;
}

/** Data ISO → segundos; ausente/nula = sem limite; inválida = `undefined` (descarta o aviso). */
function instant(value: unknown): number | null | undefined {
  if (value === undefined || value === null) return null;
  const ms = typeof value === 'string' ? Date.parse(value) : NaN;
  return Number.isFinite(ms) ? ms / 1000 : undefined;
}

function version(value: unknown): string | null | undefined {
  if (value === undefined || value === null) return null;
  return typeof value === 'string' && /^\d{1,6}(\.\d{1,6}){0,3}$/.test(value) ? value : undefined;
}

function item(value: unknown): Announcement | null {
  const r = record(value);
  if (!r || typeof r.id !== 'string' || !r.id || r.id.length > 64 || (r.level !== 'info' && r.level !== 'important')) return null;
  const title = texts(r.title, MAX_TITLE);
  const body = texts(r.body, MAX_BODY);
  const starts = instant(r.starts_at), expires = instant(r.expires_at);
  const min = version(r.min_version), max = version(r.max_version);
  const platforms = r.platforms === undefined || r.platforms === null ? null
    : Array.isArray(r.platforms) && r.platforms.every(p => typeof p === 'string') ? r.platforms as string[] : undefined;
  if (!title || !body || starts === undefined || expires === undefined || min === undefined || max === undefined || platforms === undefined) return null;
  return { id: r.id, level: r.level, starts_at: starts, expires_at: expires, platforms, min_version: min, max_version: max, title, body };
}

/** `null` quando o arquivo não segue o contrato (versão 1); itens inválidos são ignorados. */
export function parseAnnouncements(text: string): Announcement[] | null {
  let root: Record<string, unknown> | null;
  try { root = record(JSON.parse(text)); } catch { return null; }
  if (!root || root.version !== 1 || !Array.isArray(root.items)) return null;
  const out: Announcement[] = [];
  for (const raw of root.items.slice(0, MAX_ITEMS)) {
    const parsed = item(raw);
    if (parsed && !out.some(a => a.id === parsed.id)) out.push(parsed);
  }
  return out;
}

export function compareVersions(a: string, b: string): number {
  const x = a.split('.').map(Number), y = b.split('.').map(Number);
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const diff = (x[i] || 0) - (y[i] || 0);
    if (diff) return diff < 0 ? -1 : 1;
  }
  return 0;
}

export function currentAnnouncements(items: Announcement[], platform: AnnouncementPlatform, appVersion: string, nowSec: number): Announcement[] {
  return items.filter(a =>
    (a.starts_at === null || nowSec >= a.starts_at)
    && (a.expires_at === null || nowSec < a.expires_at)
    && (a.platforms === null || a.platforms.indexOf(platform) >= 0)
    && (a.min_version === null || compareVersions(appVersion, a.min_version) >= 0)
    && (a.max_version === null || compareVersions(appVersion, a.max_version) <= 0));
}

export function announcementText(texts: Texts, lang: AnnouncementLang): string {
  return texts[lang] || texts.en || texts['pt-BR'] || texts.es;
}

interface Saved { checkedAt: number; etag: string; items: Announcement[]; seen: string[] }

export interface AnnouncementsDeps {
  store: { load<T>(key: string, fallback: T): T; save(key: string, value: unknown): unknown };
  /** Baixa o arquivo com teto de tamanho e tempo limite. */
  fetch(signal: AbortSignal | undefined): Promise<{ bytes: Uint8Array; etag: string }>;
  platform: AnnouncementPlatform;
  appVersion: string;
  nowSec(): number;
  enabled(): boolean;
}

export class Announcements {
  private running: AbortController | null = null;
  private checking = false;

  constructor(private readonly d: AnnouncementsDeps) {}

  private saved(): Saved {
    const s = this.d.store.load<Partial<Saved>>(STORE_KEY, {});
    return { checkedAt: Number(s.checkedAt) || 0, etag: String(s.etag ?? ''), items: Array.isArray(s.items) ? s.items : [], seen: Array.isArray(s.seen) ? s.seen : [] };
  }

  due(): boolean {
    if (this.checking || !this.d.enabled()) return false;
    const age = this.d.nowSec() - this.saved().checkedAt;
    return age >= INTERVAL_SEC || age < 0;
  }

  /** A reprodução começou: solta a conexão; a próxima tentativa fica para o dia seguinte. */
  abort(): void { this.running?.abort(); }

  /** Marca a tentativa antes da rede (uma por dia, com ou sem sucesso). Nunca lança. */
  async check(): Promise<boolean> {
    if (!this.due()) return false;
    this.checking = true;
    this.running = typeof AbortController !== 'undefined' ? new AbortController() : null;
    try {
      this.d.store.save(STORE_KEY, { ...this.saved(), checkedAt: this.d.nowSec() });
      const res = await this.d.fetch(this.running?.signal);
      if (res.bytes.length > MAX_ANNOUNCEMENTS_BYTES) return false;
      const before = this.saved();
      if (res.etag && res.etag === before.etag) return false;
      const items = parseAnnouncements(new TextDecoder().decode(res.bytes));
      if (!items) return false;
      this.d.store.save(STORE_KEY, { ...before, etag: res.etag, items });
      return true;
    } catch {
      return false;
    } finally {
      this.running = null;
      this.checking = false;
    }
  }

  current(): Announcement[] {
    return currentAnnouncements(this.saved().items, this.d.platform, this.d.appVersion, this.d.nowSec());
  }

  unseen(level: Announcement['level']): Announcement[] {
    if (!this.d.enabled()) return [];
    const seen = this.saved().seen;
    return this.current().filter(a => a.level === level && seen.indexOf(a.id) < 0);
  }

  markSeen(ids: string[]): void {
    const s = this.saved();
    const fresh = ids.filter(id => s.seen.indexOf(id) < 0);
    if (fresh.length) this.d.store.save(STORE_KEY, { ...s, seen: s.seen.concat(fresh).slice(-MAX_SEEN) });
  }
}
