/** Mensagem de progresso enquanto uma categoria ainda não foi publicada. */
import { subscribeBootStages } from '../core/boot-metrics';
import type { Kind } from '../types';
import { h } from './dom';
import { tr } from './strings';

export class CatalogLoading {
  readonly el = h('div', { class: 'empty-inline muted', attrs: { role: 'status', 'aria-live': 'polite' } });
  private readonly unsubscribe: () => void;
  constructor(kind: Kind, count: () => number) {
    this.el.style.display = 'none';
    this.unsubscribe = subscribeBootStages(stages => {
      const stage = stages.find(item => item.id === 'catalog.' + kind);
      const visible = stage?.status === 'running' && count() === 0;
      this.el.style.display = visible ? '' : 'none';
      this.el.textContent = visible && stage ? tr('boot.kind_progress', tr(stage.label), stage.percent) : '';
    });
  }
  dispose(): void { this.unsubscribe(); }
}
