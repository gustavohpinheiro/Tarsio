// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Modo de depuração: renderiza a árvore DOM visível do palco `#stage` (1920x1080) num `<canvas>`
 * e devolve um PNG (`data:image/png;base64,...`), sem `html2canvas` e compatível com Chromium 85.
 *
 * Limitação documentada: imagens `<img>` de outra origem sem cabeçalho CORS (`Access-Control-Allow-Origin`)
 * sujariam o canvas e fariam `toDataURL()` falhar (`SecurityError`). Por isso cada `<img>` é testada
 * antes em um canvas de prova 1x1; se sujar, desenha-se um retângulo "capa" com `alt` ou a URL encurtada.
 */

import {
  effectiveZIndex,
  extractCssUrl,
  fitImageRects,
  isVisibleColor,
  shortenUrl,
  sortByPaintOrder,
  wrapTextLines,
  type PaintNode,
} from './snapshotCore';

const STAGE_W = 1920;
const STAGE_H = 1080;

interface StageTransform {
  left: number;
  top: number;
  sx: number;
  sy: number;
}

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

function toStageBox(r: ClientRect | DOMRect, tr: StageTransform): Box {
  return {
    x: (r.left - tr.left) / tr.sx,
    y: (r.top - tr.top) / tr.sy,
    w: r.width / tr.sx,
    h: r.height / tr.sy,
  };
}

/** Caminho de retângulo arredondado compatível com Chromium 85 (sem `ctx.roundRect`). */
function roundedRectPath(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, radius: number): void {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2));
  ctx.beginPath();
  if (r <= 0) {
    ctx.rect(x, y, w, h);
    return;
  }
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r);
  ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

function parsePx(v: string): number {
  const n = parseFloat(v);
  return Number.isFinite(n) ? n : 0;
}

function drawBorders(ctx: CanvasRenderingContext2D, cs: CSSStyleDeclaration, b: Box, radius: number): void {
  const topW = parsePx(cs.borderTopWidth);
  const rightW = parsePx(cs.borderRightWidth);
  const bottomW = parsePx(cs.borderBottomWidth);
  const leftW = parsePx(cs.borderLeftWidth);
  const topC = cs.borderTopColor;
  const rightC = cs.borderRightColor;
  const bottomC = cs.borderBottomColor;
  const leftC = cs.borderLeftColor;

  const sameW = topW === rightW && topW === bottomW && topW === leftW;
  const sameC = topC === rightC && topC === bottomC && topC === leftC;
  if (sameW && sameC && topW > 0 && isVisibleColor(topC)) {
    ctx.save();
    ctx.strokeStyle = topC;
    ctx.lineWidth = topW;
    const half = topW / 2;
    roundedRectPath(ctx, b.x + half, b.y + half, Math.max(0, b.w - topW), Math.max(0, b.h - topW), Math.max(0, radius - half));
    ctx.stroke();
    ctx.restore();
    return;
  }

  const sides: [number, string, number, number, number, number][] = [
    [topW, topC, b.x, b.y + topW / 2, b.x + b.w, b.y + topW / 2],
    [rightW, rightC, b.x + b.w - rightW / 2, b.y, b.x + b.w - rightW / 2, b.y + b.h],
    [bottomW, bottomC, b.x, b.y + b.h - bottomW / 2, b.x + b.w, b.y + b.h - bottomW / 2],
    [leftW, leftC, b.x + leftW / 2, b.y, b.x + leftW / 2, b.y + b.h],
  ];
  for (const [w, c, x1, y1, x2, y2] of sides) {
    if (w <= 0 || !isVisibleColor(c)) continue;
    ctx.save();
    ctx.strokeStyle = c;
    ctx.lineWidth = w;
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.lineTo(x2, y2);
    ctx.stroke();
    ctx.restore();
  }
}

function drawOutline(ctx: CanvasRenderingContext2D, cs: CSSStyleDeclaration, b: Box, radius: number): void {
  if (cs.outlineStyle === 'none') return;
  const ow = parsePx(cs.outlineWidth);
  if (ow <= 0 || !isVisibleColor(cs.outlineColor)) return;
  const offset = parsePx(cs.outlineOffset);
  const pad = offset + ow / 2;
  ctx.save();
  ctx.strokeStyle = cs.outlineColor;
  ctx.lineWidth = ow;
  roundedRectPath(ctx, b.x - pad, b.y - pad, b.w + pad * 2, b.h + pad * 2, radius > 0 ? radius + pad : 0);
  ctx.stroke();
  ctx.restore();
}

function createProbe(): { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D | null } {
  const canvas = document.createElement('canvas');
  canvas.width = 1;
  canvas.height = 1;
  return { canvas, ctx: canvas.getContext('2d') };
}

class SnapshotPainter {
  private probe = createProbe();

  constructor(
    private readonly ctx: CanvasRenderingContext2D,
    private readonly tr: StageTransform,
  ) {}

  private canDrawImageSafely(img: HTMLImageElement): boolean {
    if (!this.probe.ctx) return false;
    try {
      this.probe.ctx.clearRect(0, 0, 1, 1);
      this.probe.ctx.drawImage(img, 0, 0, 1, 1);
      this.probe.canvas.toDataURL('image/png');
      return true;
    } catch {
      // canvas de prova ficou sujo; cria um limpo para a próxima imagem
      this.probe = createProbe();
      return false;
    }
  }

  private drawFallbackCover(img: HTMLImageElement, b: Box): void {
    const ctx = this.ctx;
    ctx.save();
    ctx.fillStyle = '#1d242c';
    ctx.fillRect(b.x, b.y, b.w, b.h);
    ctx.strokeStyle = '#384452';
    ctx.lineWidth = 1.5;
    ctx.strokeRect(b.x + 1, b.y + 1, Math.max(0, b.w - 2), Math.max(0, b.h - 2));

    const label = (img.alt || '').trim() || shortenUrl(img.currentSrc || img.src || '');
    ctx.fillStyle = '#9aa8b8';
    const fontSize = Math.max(12, Math.min(18, Math.round(b.h * 0.1)));
    ctx.font = `500 ${fontSize}px system-ui, Arial, sans-serif`;
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'center';
    const maxW = Math.max(20, b.w - 16);
    const lines = wrapTextLines(label, maxW, (s) => ctx.measureText(s).width, { maxLines: 2, ellipsis: true });
    const lineH = fontSize * 1.3;
    const startY = b.y + b.h / 2 - ((lines.length - 1) * lineH) / 2;
    lines.forEach((ln, idx) => {
      ctx.fillText(ln, b.x + b.w / 2, startY + idx * lineH);
    });
    ctx.restore();
  }

  private drawBackgroundImage(bgImage: string, cs: CSSStyleDeclaration, b: Box, radius: number): void {
    const url = extractCssUrl(bgImage);
    if (!url) return;
    const im = new Image();
    im.src = url;
    if (!im.complete || im.naturalWidth <= 0 || im.naturalHeight <= 0) return;
    const ctx = this.ctx;
    ctx.save();
    roundedRectPath(ctx, b.x, b.y, b.w, b.h, radius);
    ctx.clip();
    if (!this.canDrawImageSafely(im)) {
      im.alt = '';
      this.drawFallbackCover(im, b);
    } else {
      const size = (cs.backgroundSize || '').trim().toLowerCase();
      const fit = size === 'cover' || size === 'contain' ? size : 'fill';
      const r = fitImageRects(im.naturalWidth, im.naturalHeight, b.x, b.y, b.w, b.h, fit);
      ctx.drawImage(im, r.sx, r.sy, r.sw, r.sh, r.dx, r.dy, r.dw, r.dh);
    }
    ctx.restore();
  }

  private drawImageElement(img: HTMLImageElement, cs: CSSStyleDeclaration, b: Box): void {
    if (!img.complete || img.naturalWidth <= 0 || img.naturalHeight <= 0) return;
    if (!this.canDrawImageSafely(img)) {
      this.drawFallbackCover(img, b);
      return;
    }
    const r = fitImageRects(img.naturalWidth, img.naturalHeight, b.x, b.y, b.w, b.h, cs.objectFit || 'fill');
    this.ctx.drawImage(img, r.sx, r.sy, r.sw, r.sh, r.dx, r.dy, r.dw, r.dh);
  }

  private drawInputElement(el: HTMLInputElement | HTMLTextAreaElement, cs: CSSStyleDeclaration, b: Box): void {
    const raw = el instanceof HTMLInputElement && el.type === 'password' ? '•'.repeat(el.value.length) : el.value;
    const text = raw || el.placeholder || '';
    if (!text) return;
    const isPlaceholder = !raw;
    const padL = parsePx(cs.paddingLeft);
    const padR = parsePx(cs.paddingRight);
    const maxW = Math.max(0, b.w - padL - padR);
    const fontSize = parsePx(cs.fontSize) || 22;
    const ctx = this.ctx;
    ctx.save();
    ctx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    ctx.fillStyle = isPlaceholder ? '#8b97a5' : cs.color || '#e8edf2';
    ctx.textBaseline = 'middle';
    ctx.textAlign = 'left';
    const lines = wrapTextLines(text, maxW, (s) => ctx.measureText(s).width, { nowrap: true, ellipsis: true });
    if (lines[0]) ctx.fillText(lines[0], b.x + padL, b.y + b.h / 2);
    void fontSize;
    ctx.restore();
  }

  private drawSvgElement(svg: SVGSVGElement, cs: CSSStyleDeclaration, b: Box): void {
    if (typeof Path2D === 'undefined') return;
    const vbAttr = svg.getAttribute('viewBox');
    let vbX = 0;
    let vbY = 0;
    let vbW = 24;
    let vbH = 24;
    if (vbAttr) {
      const parts = vbAttr.trim().split(/[\s,]+/).map(Number);
      if (parts.length === 4 && parts.every(Number.isFinite)) {
        [vbX, vbY, vbW, vbH] = parts;
      }
    }
    if (vbW <= 0 || vbH <= 0) return;

    const ctx = this.ctx;
    const scaleX = b.w / vbW;
    const scaleY = b.h / vbH;
    const scale = Math.min(scaleX, scaleY);
    const offX = b.x + (b.w - vbW * scale) / 2 - vbX * scale;
    const offY = b.y + (b.h - vbH * scale) / 2 - vbY * scale;

    const resolvePaint = (attr: string | null, fallback: string): string | null => {
      const v = attr !== null ? attr.trim() : fallback;
      if (!v || v === 'none') return null;
      if (v === 'currentColor') return cs.color || '#e8edf2';
      return v;
    };

    const rootFill = svg.getAttribute('fill') ?? 'currentColor';
    const rootStroke = svg.getAttribute('stroke') ?? 'none';
    const rootStrokeW = parsePx(svg.getAttribute('stroke-width') || '1');

    ctx.save();
    ctx.translate(offX, offY);
    ctx.scale(scale, scale);

    const shapes = svg.querySelectorAll('path, rect, circle');
    for (let i = 0; i < shapes.length; i++) {
      const sh = shapes[i];
      const fill = resolvePaint(sh.getAttribute('fill'), rootFill);
      const stroke = resolvePaint(sh.getAttribute('stroke'), rootStroke);
      const op = parseFloat(sh.getAttribute('stroke-opacity') || sh.getAttribute('opacity') || '1');
      ctx.save();
      if (Number.isFinite(op) && op < 1) ctx.globalAlpha *= op;
      const tag = sh.tagName.toLowerCase();
      if (tag === 'path') {
        const d = sh.getAttribute('d');
        if (d) {
          const p = new Path2D(d);
          if (fill) {
            ctx.fillStyle = fill;
            ctx.fill(p);
          }
          if (stroke) {
            ctx.strokeStyle = stroke;
            ctx.lineWidth = parsePx(sh.getAttribute('stroke-width') || String(rootStrokeW)) || 1.5;
            ctx.lineCap = (sh.getAttribute('stroke-linecap') as CanvasLineCap) || 'butt';
            ctx.lineJoin = (sh.getAttribute('stroke-linejoin') as CanvasLineJoin) || 'miter';
            ctx.stroke(p);
          }
        }
      } else if (tag === 'rect') {
        const rx = parsePx(sh.getAttribute('x') || '0');
        const ry = parsePx(sh.getAttribute('y') || '0');
        const rw = parsePx(sh.getAttribute('width') || '0');
        const rh = parsePx(sh.getAttribute('height') || '0');
        const rr = parsePx(sh.getAttribute('rx') || '0');
        roundedRectPath(ctx, rx, ry, rw, rh, rr);
        if (fill) {
          ctx.fillStyle = fill;
          ctx.fill();
        }
        if (stroke) {
          ctx.strokeStyle = stroke;
          ctx.lineWidth = parsePx(sh.getAttribute('stroke-width') || String(rootStrokeW)) || 1.5;
          ctx.stroke();
        }
      } else if (tag === 'circle') {
        const cx = parsePx(sh.getAttribute('cx') || '0');
        const cy = parsePx(sh.getAttribute('cy') || '0');
        const cr = parsePx(sh.getAttribute('r') || '0');
        ctx.beginPath();
        ctx.arc(cx, cy, cr, 0, Math.PI * 2);
        if (fill) {
          ctx.fillStyle = fill;
          ctx.fill();
        }
        if (stroke) {
          ctx.strokeStyle = stroke;
          ctx.lineWidth = parsePx(sh.getAttribute('stroke-width') || String(rootStrokeW)) || 1.5;
          ctx.stroke();
        }
      }
      ctx.restore();
    }
    ctx.restore();
  }

  private drawTextNode(node: Text, parentEl: Element, cs: CSSStyleDeclaration, parentBox: Box): void {
    const raw = node.nodeValue ?? '';
    if (!raw.trim()) return;
    const ctx = this.ctx;
    const fontSize = parsePx(cs.fontSize) || 20;
    const lineHeight = cs.lineHeight && cs.lineHeight !== 'normal' ? parsePx(cs.lineHeight) : fontSize * 1.25;
    const padL = parsePx(cs.paddingLeft);
    const padR = parsePx(cs.paddingRight);
    const padT = parsePx(cs.paddingTop);
    const padB = parsePx(cs.paddingBottom);
    const contentX = parentBox.x + padL;
    const contentY = parentBox.y + padT;
    const contentW = Math.max(0, parentBox.w - padL - padR);
    const contentH = Math.max(0, parentBox.h - padT - padB);

    let box: Box = { x: contentX, y: contentY, w: contentW, h: contentH };
    if (typeof document.createRange === 'function') {
      const range = document.createRange();
      range.selectNodeContents(node);
      const r = range.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) {
        const sb = toStageBox(r, this.tr);
        box = {
          x: sb.x,
          y: sb.y,
          w: cs.whiteSpace === 'nowrap' ? Math.max(0, parentBox.x + parentBox.w - padR - sb.x) : Math.max(sb.w, contentW - Math.max(0, sb.x - contentX)),
          h: sb.h,
        };
      }
    }
    if (box.w <= 0) return;

    ctx.save();
    ctx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    ctx.fillStyle = cs.color || '#e8edf2';
    ctx.textBaseline = 'top';

    const nowrap = cs.whiteSpace === 'nowrap';
    const ellipsis = cs.textOverflow === 'ellipsis';
    const maxLines = contentH > 0 && !nowrap ? Math.max(1, Math.floor((contentH + 2) / lineHeight)) : undefined;
    const lines = wrapTextLines(raw, box.w, (s) => ctx.measureText(s).width, {
      nowrap,
      ellipsis,
      maxLines,
    });
    if (lines.length === 0) {
      ctx.restore();
      return;
    }

    const align = cs.textAlign;
    let tx = box.x;
    if (align === 'center') {
      ctx.textAlign = 'center';
      tx = contentX + contentW / 2;
    } else if (align === 'right' || align === 'end') {
      ctx.textAlign = 'right';
      tx = contentX + contentW;
    } else {
      ctx.textAlign = 'left';
    }

    // centralização vertical leve quando a linha única vem de Range menor que lineHeight
    const yOffset = lines.length === 1 && box.h > fontSize * 1.15 ? (box.h - fontSize) / 2 : 0;
    for (let i = 0; i < lines.length; i++) {
      ctx.fillText(lines[i], tx, box.y + yOffset + i * lineHeight);
    }
    void parentEl;
    ctx.restore();
  }

  paint(el: Element, parentAlpha: number, parentIsFlexOrGrid: boolean): void {
    const cs = getComputedStyle(el);
    if (cs.display === 'none') return;

    const op = parseFloat(cs.opacity);
    const alpha = parentAlpha * (Number.isFinite(op) ? op : 1);
    if (alpha <= 0.001) return;

    const visible = cs.visibility !== 'hidden' && cs.visibility !== 'collapse';
    const b = toStageBox(el.getBoundingClientRect(), this.tr);
    const radius = parsePx(cs.borderTopLeftRadius);
    const clip = cs.overflow === 'hidden' || cs.overflowX === 'hidden' || cs.overflowY === 'hidden';
    if (clip && (b.w <= 0 || b.h <= 0)) return;

    const ctx = this.ctx;
    ctx.save();
    ctx.globalAlpha = alpha;

    if (clip && b.w > 0 && b.h > 0) {
      roundedRectPath(ctx, b.x, b.y, b.w, b.h, radius);
      ctx.clip();
    }

    if (visible && b.w > 0 && b.h > 0) {
      if (isVisibleColor(cs.backgroundColor)) {
        ctx.fillStyle = cs.backgroundColor;
        roundedRectPath(ctx, b.x, b.y, b.w, b.h, radius);
        ctx.fill();
      }
      if (cs.backgroundImage && cs.backgroundImage !== 'none') {
        this.drawBackgroundImage(cs.backgroundImage, cs, b, radius);
      }
      drawBorders(ctx, cs, b, radius);

      const tag = el.tagName.toLowerCase();
      if (tag === 'img') {
        this.drawImageElement(el as HTMLImageElement, cs, b);
      } else if (tag === 'input' || tag === 'textarea') {
        this.drawInputElement(el as HTMLInputElement | HTMLTextAreaElement, cs, b);
      } else if (tag === 'svg') {
        this.drawSvgElement(el as SVGSVGElement, cs, b);
      }
    }

    if (el.tagName.toLowerCase() !== 'svg') {
      const display = cs.display || '';
      const childIsFlexOrGrid = display.indexOf('flex') >= 0 || display.indexOf('grid') >= 0;

      // nós de texto diretos e filhos ordenados por z-index
      const elems: PaintNode<Element>[] = [];
      let order = 0;
      for (let i = 0; i < el.childNodes.length; i++) {
        const ch = el.childNodes[i];
        if (ch.nodeType === 3 /* TEXT_NODE */) {
          if (visible) this.drawTextNode(ch as Text, el, cs, b);
        } else if (ch.nodeType === 1 /* ELEMENT_NODE */) {
          const childEl = ch as Element;
          const childCs = getComputedStyle(childEl);
          elems.push({
            node: childEl,
            zIndex: effectiveZIndex(childCs.zIndex, childCs.position, childIsFlexOrGrid),
            order: order++,
          });
        }
      }
      for (const childEl of sortByPaintOrder(elems)) {
        this.paint(childEl, alpha, childIsFlexOrGrid);
      }
    }

    ctx.restore();

    // contorno de foco fica fora do recorte de `overflow: hidden` do próprio elemento
    if (visible && b.w > 0 && b.h > 0) {
      ctx.save();
      ctx.globalAlpha = alpha;
      drawOutline(ctx, cs, b, radius);
      ctx.restore();
    }
    void parentIsFlexOrGrid;
  }
}

/** Desenha `#stage` (1920x1080) num `<canvas>` e devolve PNG (`data:image/png;base64,...`). */
export function snapshotStage(stageEl?: HTMLElement | null): string {
  const stage = stageEl || document.getElementById('stage');
  if (!stage) throw new Error('#stage não encontrado');

  const canvas = document.createElement('canvas');
  canvas.width = STAGE_W;
  canvas.height = STAGE_H;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('contexto 2D indisponível');

  const sr = stage.getBoundingClientRect();
  const tr: StageTransform = {
    left: sr.left,
    top: sr.top,
    sx: sr.width > 0 ? sr.width / STAGE_W : 1,
    sy: sr.height > 0 ? sr.height / STAGE_H : 1,
  };

  const stageBg = getComputedStyle(stage).backgroundColor;
  const bodyBg = getComputedStyle(document.body).backgroundColor;
  ctx.fillStyle = isVisibleColor(stageBg) ? stageBg : isVisibleColor(bodyBg) ? bodyBg : '#121417';
  ctx.fillRect(0, 0, STAGE_W, STAGE_H);

  const painter = new SnapshotPainter(ctx, tr);
  painter.paint(stage, 1, false);
  return canvas.toDataURL('image/png');
}

/** Expõe `window.__tnSnapshot()` apenas em builds de dev/teste. */
export function installSnapshot(): void {
  (window as unknown as { __tnSnapshot?: () => string }).__tnSnapshot = () => snapshotStage();
}
