// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Limite para etapas assíncronas de inicialização que não podem deixar a UI parada. */
export const BOOT_STAGE_TIMEOUT_MS = 30_000;

export class BootTimeoutError extends Error {
  constructor() { super('boot_timeout'); this.name = 'BootTimeoutError'; }
}

/** A rejeição tardia da operação continua observada após o limite. */
export function bootTimeout<T>(work: Promise<T>, ms = BOOT_STAGE_TIMEOUT_MS): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new BootTimeoutError()), ms);
    work.then((value) => { clearTimeout(timer); resolve(value); }, (error) => { clearTimeout(timer); reject(error); });
  });
}

/** Reinicia o limite somente quando a etapa ou progresso muda. */
export class BootStageWatchdog {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private current = '';
  private activity: number | undefined;
  private done = false;
  constructor(private readonly onStall: (stage: string) => void, private readonly ms = BOOT_STAGE_TIMEOUT_MS) {}
  stage(label: string, activity?: number): void {
    if (this.done || (this.timer !== undefined && this.current === label && this.activity === activity)) return;
    this.current = label;
    this.activity = activity;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = setTimeout(() => { this.timer = undefined; if (!this.done) this.onStall(this.current); }, this.ms);
  }
  finish(): void { this.done = true; if (this.timer !== undefined) clearTimeout(this.timer); this.timer = undefined; }
}
