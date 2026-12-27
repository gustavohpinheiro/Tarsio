// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Escala do palco 1920x1080 para o viewport e conversão de coordenadas para o vídeo nativo. */

import { FULLSCREEN, isNativeVideo, type Rect } from '../player/adapter';
import { applyLayoutKind, isFluidUi, isMobileUi, isTouchUi, layoutKind } from './touch';

export const BASE_W = 1920;
export const BASE_H = 1080;

export interface StageMetrics {
  scale: number;
  offsetX: number;
  offsetY: number;
}

let metrics: StageMetrics = { scale: 1, offsetX: 0, offsetY: 0 };

export function computeMetrics(vw: number, vh: number): StageMetrics {
  const scale = Math.min(vw / BASE_W, vh / BASE_H) || 1;
  return {
    scale,
    offsetX: Math.round((vw - BASE_W * scale) / 2),
    offsetY: Math.round((vh - BASE_H * scale) / 2),
  };
}

/** Menor janela aceita como real; abaixo disso a medida é provisória (TV ainda montando a janela). */
const MIN_W = 640;
const MIN_H = 360;

function plausible(w: number, h: number): boolean {
  return w >= MIN_W && h >= MIN_H;
}

/**
 * Tamanho da janela para escalar o palco. Na primeira abertura a TV (Tizen) pode informar em
 * `innerWidth/innerHeight` um tamanho provisório, bem menor que a tela, e nem sempre manda `resize`
 * depois: o palco ficava encolhido numa faixa da tela. Usa a primeira medida plausível entre a
 * janela, o documento e a tela inteira (o app roda em tela cheia).
 */
export function viewportSize(
  inner: { w: number; h: number },
  client: { w: number; h: number },
  screen: { w: number; h: number },
): { w: number; h: number } {
  for (const c of [inner, client, screen]) if (plausible(c.w, c.h)) return c;
  return { w: Math.max(inner.w, client.w, screen.w) || BASE_W, h: Math.max(inner.h, client.h, screen.h) || BASE_H };
}

/**
 * O teclado virtual da TV encolhe a janela (só a altura) enquanto se digita: reescalar o palco nesse
 * momento deixava o app inteiro espremido na metade de cima. Nesse caso mantém a medida anterior; o
 * teclado fica por cima da parte de baixo do palco, como nos outros apps de TV.
 */
export function keepForKeyboard(prev: { w: number; h: number } | null, next: { w: number; h: number }, typing: boolean): boolean {
  return !!prev && typing && next.w === prev.w && next.h < prev.h;
}

/** No celular (`fluid`), o palco acompanha o encolhimento causado pelo teclado para que modais caibam acima dele. */
export function shouldKeepStageForKeyboard(
  prev: { w: number; h: number } | null,
  next: { w: number; h: number },
  typing: boolean,
  desktop: boolean,
  fluid: boolean,
): boolean {
  return !desktop && !fluid && keepForKeyboard(prev, next, typing);
}

/** Faixa reservada no alto do player em pé (relógio e aviso); o mesmo valor está em `mobile.css`. */
export const PORTRAIT_VIDEO_TOP = 40;

/** Onde o vídeo do player fica: a janela toda, ou uma faixa 16:9 no alto quando o celular está em pé. */
export function playerArea(vw: number, vh: number): Rect {
  if (isMobileUi() && vh > vw) return { x: 0, y: PORTRAIT_VIDEO_TOP, w: vw, h: Math.round((vw * 9) / 16) };
  return { x: 0, y: 0, w: vw, h: vh };
}

export function applyStage(stage: HTMLElement, vw: number, vh: number): StageMetrics {
  if (isTouchUi()) applyLayoutKind(layoutKind(vw, vh));
  if (isFluidUi()) {
    // computador e celular: o palco é a própria janela, sem escala nem faixas
    metrics = { scale: 1, offsetX: 0, offsetY: 0 };
    stage.style.width = `${vw}px`;
    stage.style.height = `${vh}px`;
    stage.style.transform = '';
    Object.assign(FULLSCREEN, playerArea(vw, vh));
    return metrics;
  }
  if (isTouchUi()) {
    // volta do arranjo de celular (tablet girado, janela dividida)
    stage.style.width = '';
    stage.style.height = '';
    Object.assign(FULLSCREEN, { x: 0, y: 0, w: BASE_W, h: BASE_H });
  }
  metrics = computeMetrics(vw, vh);
  stage.style.transform = `translate(${metrics.offsetX}px, ${metrics.offsetY}px) scale(${metrics.scale})`;
  return metrics;
}

export function stageMetrics(): StageMetrics {
  return metrics;
}

/** Retângulo base (1920x1080) -> tela real (para `setDisplayRect` do AVPlay). */
export function toScreenRect(r: Rect, m: StageMetrics = metrics): Rect {
  return {
    x: Math.round(r.x * m.scale + m.offsetX),
    y: Math.round(r.y * m.scale + m.offsetY),
    w: Math.round(r.w * m.scale),
    h: Math.round(r.h * m.scale),
  };
}

/**
 * Mapeador de retângulos por motor de vídeo: o AVPlay desenha em coordenadas reais da tela
 * (precisa de `toScreenRect`); o <video> HTML5 vive dentro do palco escalado por CSS e, portanto,
 * já recebe coordenadas base (converter de novo escalaria duas vezes).
 */
export function rectMapperFor(adapterName: string, m?: () => StageMetrics): (r: Rect) => Rect {
  return isNativeVideo(adapterName) ? (r) => toScreenRect(r, m ? m() : metrics) : (r) => r;
}

/** Retângulo de um elemento em coordenadas base do palco. */
export function baseRectOf(el: Element, m: StageMetrics = metrics): Rect {
  const b = el.getBoundingClientRect();
  return {
    x: Math.round((b.left - m.offsetX) / m.scale),
    y: Math.round((b.top - m.offsetY) / m.scale),
    w: Math.round(b.width / m.scale),
    h: Math.round(b.height / m.scale),
  };
}
