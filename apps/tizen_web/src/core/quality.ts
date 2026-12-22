// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Reconhecimento de selos de qualidade/idioma (delegado ao núcleo Rust/wasm e memoizado). */

export type BadgeKind = 'res4k' | 'res_fhd' | 'res_hd' | 'res_sd' | 'hdr' | 'codec' | 'lang';

export interface QualityBadge {
  label: string;
  kind: BadgeKind;
}

export interface QualityInfo {
  title: string;
  badges: QualityBadge[];
}

export type RawQualityParser = (name: string, group?: string) => string;

let parser: RawQualityParser | null = null;
const cache = new Map<string, QualityInfo>();
const MAX_CACHE = 512;

export function setQualityParser(fn: RawQualityParser | null): void {
  parser = fn;
  cache.clear();
}

export function parseQuality(name: string, group?: string | null): QualityInfo {
  const cleanName = name ?? '';
  if (!parser) return { title: cleanName, badges: [] };
  const g = group ?? '';
  const key = cleanName + '\0' + g;
  const hit = cache.get(key);
  if (hit) {
    cache.delete(key);
    cache.set(key, hit);
    return hit;
  }
  let res: QualityInfo;
  try {
    const parsed = JSON.parse(parser(cleanName, g || undefined)) as Partial<QualityInfo>;
    res = {
      title: typeof parsed.title === 'string' && parsed.title ? parsed.title : cleanName,
      badges: Array.isArray(parsed.badges) ? parsed.badges : [],
    };
  } catch {
    res = { title: cleanName, badges: [] };
  }
  cache.set(key, res);
  if (cache.size > MAX_CACHE) {
    const oldest = cache.keys().next().value as string;
    cache.delete(oldest);
  }
  return res;
}
