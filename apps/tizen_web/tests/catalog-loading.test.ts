// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { setBootStage } from '../src/core/boot-metrics';
import { CatalogLoading } from '../src/ui/catalog-loading';
import { setLang } from '../src/ui/strings';
vi.mock('../src/ui/loading', () => ({
  loadingIndicator: () => ({ textContent: '' }),
  setLoadingLabel: (el: { textContent: string }, text: string) => { el.textContent = text; },
}));

afterEach(() => vi.unstubAllGlobals());
describe('progresso de catálogo', () => {
  it('mostra a etapa por tipo e desaparece quando o tipo é publicado', () => {
    vi.stubGlobal('document', { createElement: () => ({ className: '', style: { display: '' }, textContent: '', child: null as { textContent: string } | null, appendChild(child: { textContent: string }) { this.child = child; }, setAttribute: () => undefined }) });
    setLang('pt-BR'); let total = 0;
    setBootStage({ id: 'catalog.vod', label: 'boot.movies', status: 'running', percent: 12 });
    const view = new CatalogLoading('vod', () => total);
    expect((view.el as unknown as { child: { textContent: string } }).child.textContent).toContain('12%'); expect(view.el.style.display).toBe('');
    total = 1;
    setBootStage({ id: 'catalog.vod', label: 'boot.movies', status: 'running', percent: 13 });
    expect(view.el.style.display).toBe('');
    setBootStage({ id: 'catalog.vod', label: 'boot.movies', status: 'done', percent: 100 });
    expect(view.el.style.display).toBe('none');
    view.dispose();
    setBootStage({ id: 'catalog.vod', label: 'boot.movies', status: 'running', percent: 14 });
    expect(view.el.style.display).toBe('none');
  });
});
