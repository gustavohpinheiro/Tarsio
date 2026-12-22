// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Mensagem de progresso enquanto uma categoria ainda não foi publicada. */
import { subscribeBootStages } from '../core/boot-metrics';
import type { Kind } from '../types';
import { h } from './dom';
import { loadingIndicator, setLoadingLabel } from './loading';
import { tr } from './strings';

export class CatalogLoading {
  readonly el = h('div', { class: 'empty-inline muted', attrs: { role: 'status', 'aria-live': 'polite' } });
  private readonly unsubscribe: () => void;
  constructor(kind: Kind, _count: () => number) {
    const indicator = loadingIndicator('', true);
    this.el.appendChild(indicator);
    this.el.style.display = 'none';
    this.unsubscribe = subscribeBootStages(stages => {
      const stage = stages.find(item => item.id === 'catalog.' + kind);
      const visible = stage?.status === 'running';
      this.el.style.display = visible ? '' : 'none';
      if (visible && stage) setLoadingLabel(indicator, tr('boot.kind_progress', tr(stage.label), stage.percent));
    });
  }
  dispose(): void { this.unsubscribe(); }
}
