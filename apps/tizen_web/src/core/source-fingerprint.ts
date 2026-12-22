// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Resumo incremental da resposta para detectar conteúdo repetido sem guardar a playlist. */
export class SourceFingerprint {
  private first = 2166136261;
  private second = 0x9e3779b9;
  private length = 0;

  push(bytes: Uint8Array): void {
    this.length += bytes.length;
    for (const byte of bytes) {
      this.first = Math.imul(this.first ^ byte, 16777619);
      this.second = Math.imul(this.second ^ (byte + 1), 2246822519);
    }
  }

  value(): string {
    return `${this.length}:${(this.first >>> 0).toString(16)}:${(this.second >>> 0).toString(16)}`;
  }
}
