import { h, LOGO_SVG } from './dom';

let dotsTimer: ReturnType<typeof setTimeout> | undefined;
let dotsFrame = 0;

/** Um relógio leve para todos os indicadores, ativo somente enquanto há carregamentos. */
function scheduleLightDots(): void {
  if (dotsTimer !== undefined || typeof document === 'undefined') return;
  dotsTimer = setTimeout(() => {
    dotsTimer = undefined;
    const dots = document.querySelectorAll<HTMLElement>('.loading-dots');
    if (!dots.length) return;
    if (!document.hidden && document.body.classList.contains('light')) {
      dotsFrame = (dotsFrame + 1) % 3;
      for (let i = 0; i < dots.length; i++) {
        if (dots[i].getClientRects().length) dots[i].textContent = lightDots(dotsFrame);
      }
    }
    scheduleLightDots();
  }, 500);
}

export function lightDots(frame: number): string { return '•'.repeat((frame % 3 + 3) % 3 + 1); }

/** Indicador compartilhado: o texto é fornecido pela operação em andamento. */
export function loadingIndicator(label: string, compact = false): HTMLElement {
  const el = h('div', { class: 'loading-indicator' + (compact ? ' compact' : ''), attrs: { role: 'status', 'aria-live': 'polite' } },
    h('div', { class: 'loading-mark', html: LOGO_SVG }),
    h('div', { class: 'loading-ring', attrs: { 'aria-hidden': 'true' } }),
    h('div', { class: 'loading-label-window' }, h('div', { class: 'loading-label', text: label })),
    h('span', { class: 'loading-dots', text: lightDots(dotsFrame), attrs: { 'aria-hidden': 'true' } }));
  scheduleLightDots();
  measureLabel(el);
  return el;
}

function measureLabel(el: HTMLElement): void {
  requestAnimationFrame(() => {
    const text = el.querySelector('.loading-label') as HTMLElement | null;
    const windowEl = el.querySelector('.loading-label-window') as HTMLElement | null;
    if (text && windowEl) {
      text.classList.toggle('scrolling', text.scrollWidth > windowEl.clientWidth);
      text.style.setProperty('--scroll-distance', Math.min(0, windowEl.clientWidth - text.scrollWidth) + 'px');
    }
  });
}

export function setLoadingLabel(el: HTMLElement, label: string): void {
  const target = el.querySelector('.loading-label');
  if (target && target.textContent !== label) {
    target.textContent = label;
    const windowEl = target.parentElement;
    if (windowEl) {
      windowEl.classList.remove('label-change');
      void windowEl.offsetWidth;
      windowEl.classList.add('label-change');
    }
  }
  measureLabel(el);
}

export interface LoadingStage { label: string; percent?: number; }

/** Registro por operação: uma atualização não encerra outra tarefa concorrente. */
export class LoadingStages {
  private stages = new Map<string, LoadingStage>();
  constructor(private readonly changed: (stage: LoadingStage | null) => void) {}
  begin(id: string, label: string, percent?: number): void {
    this.stages.delete(id);
    this.stages.set(id, { label, percent });
    this.publish();
  }
  end(id: string): void { this.stages.delete(id); this.publish(); }
  private publish(): void {
    const values = Array.from(this.stages.values());
    this.changed(values.length ? values[values.length - 1] : null);
  }
}

/** Mostra uma etapa antes de executar trabalho que possa bloquear a pintura. */
export function withLoading<T>(label: string, work: () => T | Promise<T>): Promise<T> {
  const stage = document.getElementById('stage');
  if (!stage) return Promise.resolve().then(work);
  const overlay = h('div', { class: 'splash boot-overlay' }, loadingIndicator(label));
  stage.appendChild(overlay);
  const finish = () => {
    overlay.classList.add('finished');
    window.setTimeout(() => overlay.remove(), 200);
  };
  return new Promise<void>((resolve) => {
    let started = false;
    const begin = () => { if (!started) { started = true; resolve(); } };
    requestAnimationFrame(() => window.setTimeout(begin, 0));
    window.setTimeout(begin, 100);
  }).then(work).then((result) => { finish(); return result; }, (error) => { finish(); throw error; });
}
