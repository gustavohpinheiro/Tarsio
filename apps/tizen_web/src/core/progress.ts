// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Porcentagens da interface: sempre entre 0 e 100 e sem voltar atrás dentro da mesma etapa. */
export function clampPercent(value: number): number {
  return value > 0 ? Math.min(100, Math.round(value)) : 0;
}

export class MonotonicPercent {
  private last = new Map<string, { stage: string; percent: number }>();

  /** `stage` identifica a etapa dentro da tarefa `id`; etapa nova recomeça. Sem porcentagem conhecida, devolve `undefined`. */
  next(id: string, stage: string, percent: number | undefined): number | undefined {
    const previous = this.last.get(id);
    const same = !!previous && previous.stage === stage;
    if (percent === undefined) {
      if (!same) this.last.delete(id);
      return undefined;
    }
    const value = Math.max(clampPercent(percent), same ? previous!.percent : 0);
    this.last.set(id, { stage, percent: value });
    return value;
  }

  end(id: string): void { this.last.delete(id); }
}
