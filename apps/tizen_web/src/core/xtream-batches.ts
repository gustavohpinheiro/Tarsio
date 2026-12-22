// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Divide o array JSON preservando strings, escapes e objetos aninhados. */
import { tick } from './blobs';

const space = (c: string) => c === ' ' || c === '\n' || c === '\r' || c === '\t';

export async function xtreamJsonBatches(text: string, emit: (items: string, last: boolean) => Promise<void>, yieldUi: () => Promise<void> = tick): Promise<void> {
  const stream = new XtreamJsonBatchStream(emit, yieldUi);
  await stream.pushText(text);
  await stream.finish();
}

/**
 * Parser incremental em fluxo para respostas de array JSON Xtream (`get_live_streams`,
 * `get_vod_streams`, `get_series`): consome pedaços `Uint8Array` sem acumular o texto inteiro.
 */
export class XtreamJsonBatchStream {
  private readonly decoder = new TextDecoder('utf-8');
  private mode: 'start' | 'array' | 'non_array' | 'done' = 'start';
  private nonArray = '';
  private parts: string[] = [];
  private batchBytes = 0;
  private itemParts: string[] = [];
  private itemStarted = false;
  private expectValue = false;
  private depth = 0;
  private quoted = false;
  private escaped = false;
  private sliceStart = performance.now();

  constructor(
    private readonly emit: (items: string, last: boolean) => Promise<void>,
    private readonly yieldUi: () => Promise<void> = tick,
  ) {}

  private async checkpoint(): Promise<void> {
    if (performance.now() - this.sliceStart >= 8) {
      await this.yieldUi();
      this.sliceStart = performance.now();
    }
  }

  private async flush(last: boolean): Promise<void> {
    const batch = '[' + this.parts.join(',') + ']';
    this.parts = [];
    this.batchBytes = 0;
    await this.emit(batch, last);
    await this.yieldUi();
    this.sliceStart = performance.now();
  }

  async push(chunk: Uint8Array): Promise<void> {
    if (!chunk.length) return;
    await this.pushText(this.decoder.decode(chunk, { stream: true }));
  }

  async pushText(text: string): Promise<void> {
    let i = 0;
    const n = text.length;
    if (this.mode === 'start') {
      while (i < n && space(text[i])) i++;
      if (i >= n) return;
      if (text[i] === '[') {
        this.mode = 'array';
        i++;
      } else {
        this.mode = 'non_array';
      }
    }

    if (this.mode === 'non_array') {
      this.nonArray += text.slice(i);
      if (this.nonArray.length > 65536) throw new Error('array Xtream inválido');
      return;
    }

    if (this.mode === 'done') {
      while (i < n) {
        if (!space(text[i])) throw new Error('array Xtream inválido');
        i++;
      }
      return;
    }

    while (i < n) {
      if (!this.itemStarted) {
        while (i < n && space(text[i])) {
          i++;
          if ((i & 4095) === 0) await this.checkpoint();
        }
        if (i >= n) break;
        if (text[i] === ']') {
          if (this.expectValue) throw new Error('array Xtream inválido');
          i++;
          this.mode = 'done';
          while (i < n) {
            if (!space(text[i])) throw new Error('array Xtream inválido');
            i++;
          }
          return;
        }
        this.itemStarted = true;
      }

      const segStart = i;
      for (; i < n; i++) {
        const c = text[i];
        if (this.quoted) {
          if (this.escaped) this.escaped = false;
          else if (c === '\\') this.escaped = true;
          else if (c === '"') this.quoted = false;
        } else if (c === '"') {
          this.quoted = true;
        } else if (c === '{' || c === '[') {
          this.depth++;
        } else if (c === '}' || (c === ']' && this.depth > 0)) {
          this.depth--;
          if (this.depth < 0) throw new Error('array Xtream inválido');
        } else if ((c === ',' || c === ']') && this.depth === 0) {
          break;
        }
        if ((i & 4095) === 0) await this.checkpoint();
      }

      if (i > segStart) this.itemParts.push(text.slice(segStart, i));
      if (i >= n) break;

      const item = this.itemParts.join('').trim();
      this.itemParts = [];
      this.itemStarted = false;
      if (!item) throw new Error('array Xtream inválido');
      this.parts.push(item);
      this.batchBytes += item.length;
      const comma = text[i] === ',';
      if (comma) i++;
      this.expectValue = comma;
      if (this.parts.length >= 100 || this.batchBytes >= 65536) {
        await this.flush(false);
      }
      if (!comma) {
        if (text[i] !== ']') throw new Error('array Xtream inválido');
        i++;
        this.mode = 'done';
        while (i < n) {
          if (!space(text[i])) throw new Error('array Xtream inválido');
          i++;
        }
        return;
      }
    }
  }

  async finish(): Promise<void> {
    const tail = this.decoder.decode();
    if (tail) await this.pushText(tail);
    if (this.mode === 'done') {
      await this.flush(true);
      return;
    }
    if (this.mode === 'non_array') {
      const trimmed = this.nonArray.trim();
      const parsed: unknown = JSON.parse(trimmed);
      const isEmptyNonArray = parsed === false || parsed === null
        || (typeof parsed === 'object' && !Array.isArray(parsed) && Object.keys(parsed as Record<string, unknown>).length === 0);
      if (!isEmptyNonArray) throw new Error('array Xtream inválido');
      await this.flush(true);
      return;
    }
    throw new Error('array Xtream truncado');
  }
}
