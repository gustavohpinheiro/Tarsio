// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Funções puras de layout, quebra de texto, ordem de pintura e recorte de imagem para o snapshot DOM->Canvas. */

export interface PaintNode<T> {
  node: T;
  zIndex: number;
  order: number;
}

/** Calcula o z-index efetivo (elementos estáticos fora de flex/grid ignoram z-index no CSS). */
export function effectiveZIndex(rawZ: string, position: string, isFlexOrGridChild: boolean): number {
  if (!rawZ || rawZ === 'auto') return 0;
  if (position === 'static' && !isFlexOrGridChild) return 0;
  const n = Number(rawZ);
  return Number.isFinite(n) ? n : 0;
}

/** Ordena irmãos pela ordem de pintura CSS: z-index crescente e desempate pela ordem no DOM. */
export function sortByPaintOrder<T>(items: PaintNode<T>[]): T[] {
  return items
    .slice()
    .sort((a, b) => a.zIndex - b.zIndex || a.order - b.order)
    .map((x) => x.node);
}

/** Encurta `text` com reticências (`…`) para caber em `maxWidth`. */
export function fitTextEllipsis(text: string, maxWidth: number, measure: (s: string) => number): string {
  if (maxWidth <= 0) return '';
  if (measure(text) <= maxWidth) return text;
  const ell = '…';
  if (measure(ell) > maxWidth) return '';
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (measure(text.slice(0, mid) + ell) <= maxWidth) lo = mid;
    else hi = mid - 1;
  }
  return text.slice(0, lo).replace(/\s+$/, '') + ell;
}

export interface WrapOpts {
  nowrap?: boolean;
  ellipsis?: boolean;
  maxLines?: number;
}

/** Quebra texto por largura (e opcionalmente aplica `nowrap` / `maxLines` / reticências). */
export function wrapTextLines(
  rawText: string,
  maxWidth: number,
  measure: (s: string) => number,
  opts: WrapOpts = {},
): string[] {
  const normalized = rawText.replace(/\r\n/g, '\n');
  if (opts.nowrap) {
    const single = normalized.replace(/\s+/g, ' ').trim();
    if (!single) return [];
    if (maxWidth > 0 && measure(single) > maxWidth && opts.ellipsis) {
      return [fitTextEllipsis(single, maxWidth, measure)];
    }
    return [single];
  }

  const lines: string[] = [];
  const paragraphs = normalized.split('\n');
  for (const para of paragraphs) {
    const trimmed = para.replace(/\s+/g, ' ').trim();
    if (!trimmed) {
      lines.push('');
      continue;
    }
    if (maxWidth <= 0) {
      lines.push(trimmed);
      continue;
    }
    const words = trimmed.split(' ');
    let cur = '';
    for (const word of words) {
      const candidate = cur ? cur + ' ' + word : word;
      if (measure(candidate) <= maxWidth) {
        cur = candidate;
        continue;
      }
      if (cur) {
        lines.push(cur);
        cur = '';
      }
      if (measure(word) <= maxWidth) {
        cur = word;
      } else {
        // palavra maior que a largura: quebra por caractere
        let part = '';
        for (let i = 0; i < word.length; i++) {
          const ch = word.charAt(i);
          if (part && measure(part + ch) > maxWidth) {
            lines.push(part);
            part = ch;
          } else {
            part += ch;
          }
        }
        cur = part;
      }
    }
    if (cur) lines.push(cur);
  }

  while (lines.length > 0 && lines[lines.length - 1] === '') lines.pop();

  const maxLines = opts.maxLines && opts.maxLines > 0 ? opts.maxLines : 0;
  if (maxLines > 0 && lines.length > maxLines) {
    const kept = lines.slice(0, maxLines);
    if (opts.ellipsis) {
      const last = kept[kept.length - 1];
      kept[kept.length - 1] = fitTextEllipsis(last + ' …', maxWidth, measure);
    }
    return kept;
  }
  return lines;
}

/** Extrai a URL de `background-image: url(...)` simples (ignora gradientes/`none`). */
export function extractCssUrl(bgImage: string | null | undefined): string | null {
  if (!bgImage) return null;
  const m = /\burl\(\s*(?:"([^"]+)"|'([^']+)'|([^)\s]+))\s*\)/i.exec(bgImage);
  if (!m) return null;
  const u = (m[1] || m[2] || m[3] || '').trim();
  return u || null;
}

/** Encurta URL de capa sem CORS para caber no cartão de substituição. */
export function shortenUrl(rawUrl: string, maxLen = 36): string {
  const s = (rawUrl || '').trim();
  if (!s) return 'capa';
  let clean = s.replace(/^https?:\/\//i, '');
  const q = clean.indexOf('?');
  if (q >= 0) clean = clean.slice(0, q);
  if (clean.length <= maxLen) return clean;
  const slash = clean.indexOf('/');
  if (slash > 0) {
    const host = clean.slice(0, slash);
    const lastSlash = clean.lastIndexOf('/');
    const file = clean.slice(lastSlash + 1);
    if (file && host.length + file.length + 3 <= maxLen) {
      return `${host}/…/${file}`;
    }
  }
  return clean.slice(0, Math.max(1, maxLen - 1)) + '…';
}

/** Retorna `true` se a cor CSS não é totalmente transparente. */
export function isVisibleColor(color: string | null | undefined): boolean {
  if (!color) return false;
  const c = color.trim().toLowerCase();
  if (!c || c === 'transparent' || c === 'none') return false;
  const rgba = /^rgba\(\s*\d+\s*,\s*\d+\s*,\s*\d+\s*,\s*([0-9.]+)\s*\)$/.exec(c);
  if (rgba && Number(rgba[1]) <= 0) return false;
  return true;
}

export interface DrawRects {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
  dx: number;
  dy: number;
  dw: number;
  dh: number;
}

/** Calcula retângulos de origem/destino para `object-fit: contain | cover | fill`. */
export function fitImageRects(
  natW: number,
  natH: number,
  boxX: number,
  boxY: number,
  boxW: number,
  boxH: number,
  objectFit: string,
): DrawRects {
  if (natW <= 0 || natH <= 0 || boxW <= 0 || boxH <= 0) {
    return { sx: 0, sy: 0, sw: natW, sh: natH, dx: boxX, dy: boxY, dw: boxW, dh: boxH };
  }
  const natRatio = natW / natH;
  const boxRatio = boxW / boxH;
  if (objectFit === 'contain' || objectFit === 'scale-down') {
    let dw = boxW;
    let dh = boxH;
    if (natRatio > boxRatio) dh = boxW / natRatio;
    else dw = boxH * natRatio;
    return {
      sx: 0,
      sy: 0,
      sw: natW,
      sh: natH,
      dx: boxX + (boxW - dw) / 2,
      dy: boxY + (boxH - dh) / 2,
      dw,
      dh,
    };
  }
  if (objectFit === 'cover') {
    let sw = natW;
    let sh = natH;
    let sx = 0;
    let sy = 0;
    if (natRatio > boxRatio) {
      sw = natH * boxRatio;
      sx = (natW - sw) / 2;
    } else {
      sh = natW / boxRatio;
      sy = (natH - sh) / 2;
    }
    return { sx, sy, sw, sh, dx: boxX, dy: boxY, dw: boxW, dh: boxH };
  }
  return { sx: 0, sy: 0, sw: natW, sh: natH, dx: boxX, dy: boxY, dw: boxW, dh: boxH };
}
