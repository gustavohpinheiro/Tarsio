// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { LoadingStages, lightDots } from '../src/ui/loading';

describe('etapas de carregamento', () => {
  it('mantém tarefas concorrentes ao terminar uma delas', () => {
    const labels: string[] = [];
    const stages = new LoadingStages((stage) => labels.push(stage?.label ?? ''));
    stages.begin('source', 'Lista', 20);
    stages.begin('imdb', 'Notas', 40);
    stages.end('imdb');
    stages.end('source');
    expect(labels).toEqual(['Lista', 'Notas', 'Lista', '']);
  });
  it('oculta a barra de tarefas durante o player, mesmo com uma tarefa ativa', () => {
    const css = readFileSync(new URL('../src/ui/styles.css', import.meta.url), 'utf8');
    expect(css).toMatch(/body\.has-player\s+\.status-bar\s*\{\s*display:\s*none\s*;/);
  });
  it('alterna três quadros visíveis para o indicador leve', () => {
    expect([0, 1, 2, 3].map(lightDots)).toEqual(['•', '••', '•••', '•']);
  });
});
