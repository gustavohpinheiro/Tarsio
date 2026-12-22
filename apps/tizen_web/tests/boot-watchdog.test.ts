// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { bootTimeout, BootStageWatchdog, BootTimeoutError } from '../src/core/boot-watchdog';

afterEach(() => vi.useRealTimers());

describe('limite da inicialização', () => {
  it('mostra erro quando o núcleo não resolve e ignora sua conclusão tardia', async () => {
    vi.useFakeTimers();
    let finish!: (value: string) => void;
    const pending = new Promise<string>((resolve) => { finish = resolve; });
    const result = bootTimeout(pending, 100);
    const rejected = expect(result).rejects.toBeInstanceOf(BootTimeoutError);
    await vi.advanceTimersByTimeAsync(100);
    await rejected;
    finish('tarde');
    await expect(result).rejects.toBeInstanceOf(BootTimeoutError);
  });

  it('não dispara aviso após o catálogo vazio ou com fontes terminar', async () => {
    vi.useFakeTimers();
    for (const count of [0, 2]) {
      const stalled = vi.fn();
      const watch = new BootStageWatchdog(stalled, 100);
      watch.stage('Lendo catálogo');
      if (count) watch.stage('Lendo catálogo 50%');
      watch.stage('Montando busca');
      watch.finish();
      await vi.advanceTimersByTimeAsync(150);
      expect(stalled).not.toHaveBeenCalled();
    }
  });

  it('apresenta a etapa parada e reinicia o limite ao haver progresso', async () => {
    vi.useFakeTimers();
    const stalled = vi.fn();
    const watch = new BootStageWatchdog(stalled, 100);
    watch.stage('Lendo catálogo 0%');
    await vi.advanceTimersByTimeAsync(80);
    watch.stage('Lendo catálogo 50%');
    await vi.advanceTimersByTimeAsync(99);
    expect(stalled).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(stalled).toHaveBeenCalledOnce();
    expect(stalled).toHaveBeenCalledWith('Lendo catálogo 50%');
    watch.finish();
  });

  it('renova o prazo com bytes novos mesmo quando a porcentagem não muda', async () => {
    vi.useFakeTimers();
    const stalled = vi.fn();
    const watch = new BootStageWatchdog(stalled, 100);
    watch.stage('Lendo notas 1%', 1000);
    await vi.advanceTimersByTimeAsync(80);
    watch.stage('Lendo notas 1%', 2000);
    await vi.advanceTimersByTimeAsync(80);
    expect(stalled).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(20);
    expect(stalled).toHaveBeenCalledOnce();
    watch.finish();
  });
});
