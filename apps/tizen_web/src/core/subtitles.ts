// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Texto simples de legenda; tempos em milissegundos na linha do vídeo. */
export interface SubtitleCue { text: string; startMs: number; endMs: number }
export type SubtitleSize = 's' | 'm' | 'l' | 'xl';
export type SubtitleColor = 'white' | 'yellow' | 'cyan';
export type SubtitleBackground = 'none' | 'shadow' | 'box';
export interface SubtitleStyle { size: SubtitleSize; color: SubtitleColor; background: SubtitleBackground; high: boolean }
export const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = { size: 'm', color: 'white', background: 'shadow', high: false };
export function subtitleCss(style: SubtitleStyle): { fontSize: string; color: string; textShadow: string; background: string; bottom: string } {
  return { fontSize: ({ s: '32px', m: '42px', l: '54px', xl: '68px' })[style.size] || '42px', color: ({ white: '#fff', yellow: '#ffeb3b', cyan: '#00ffff' })[style.color] || '#fff', textShadow: style.background === 'shadow' ? '2px 2px 4px #000, -1px -1px 3px #000' : 'none', background: style.background === 'box' ? 'rgba(0,0,0,.7)' : 'transparent', bottom: style.high ? '25%' : '10%' };
}
/** Fila limitada; deslocamento positivo atrasa a apresentação. */
export type SubtitleRules = Pick<import('../types').EngineApi, 'subtitle_queue' | 'subtitle_delay'>;
export class SubtitleQueue {
  private readonly cues: ReturnType<SubtitleRules['subtitle_queue']>;
  constructor(core: SubtitleRules) { this.cues = core.subtitle_queue(); }
  clear(): void { this.cues.clear(); }
  add(cue: SubtitleCue): void {
    if (!Number.isFinite(cue.startMs) || !Number.isFinite(cue.endMs)) return;
    this.cues.add(cue.text, cue.startMs, cue.endMs);
  }
  textAt(positionMs: number, delayMs: number): string { return this.cues.text_at(positionMs, delayMs); }
}

/** Escapa toda marcação, liberando apenas ênfase e quebra sem atributos. */
export function safeSubtitleMarkup(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
    .replace(/&lt;(\/?(?:i|b)|br\s*\/?)&gt;/gi, (_whole, tag: string) => '<' + tag.toLowerCase() + '>');
}
export function effectiveSubtitleDelay(core: SubtitleRules, delayMs: number, adapterName: string): number {
  return core.subtitle_delay(delayMs, adapterName === 'avplay' || adapterName === 'android');
}
