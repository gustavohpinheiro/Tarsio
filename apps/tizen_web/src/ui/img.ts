// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Carga de imagens para TVs fracas: no máximo N por vez, a mais recente primeiro (o que o usuário
 * está vendo), cancelamento ao rolar para longe e cache LRU das URLs já carregadas.
 * A lógica não depende do DOM (`ImgLike`), então é testável sem navegador.
 */

export interface ImgLike {
  src: string;
  onload: ((ev?: unknown) => void) | null;
  onerror: ((ev?: unknown) => void) | null;
  removeAttribute(name: string): void;
}

export class ImageScheduler {
  private queue: { img: ImgLike; url: string }[] = [];
  private inflight = new Map<ImgLike, string>();
  private loaded = new Map<string, true>();
  private failed = new Map<string, true>();
  started = 0;
  cancelled = 0;
  peak = 0;
  /** Pré-carga em baixa prioridade (capas da próxima fileira/página): fila, em andamento e já carregadas. */
  private low: string[] = [];
  private lowInflight = new Map<ImgLike, string>();
  private prefetched = new Set<string>();
  private lowTimer: ReturnType<typeof setTimeout> | undefined;
  private idle: () => boolean = () => true;
  lowStarted = 0;
  lowCancelled = 0;

  constructor(
    private max = 4,
    private cacheSize = 120,
    private makeImg: () => ImgLike = () => new Image() as unknown as ImgLike,
  ) {}

  /** Total de imagens em andamento (visíveis + pré-carga): nunca passa de `max`. */
  busy(): number {
    return this.inflight.size + this.lowInflight.size;
  }

  private lowGate: (url: string) => boolean = () => true;

  /** Portão por URL da pré-carga (capa do host do provedor só carrega com a pré-busca do provedor quieta). */
  setLowGate(fn: (url: string) => boolean): void {
    this.lowGate = fn;
  }

  /** Há pré-carga em andamento numa URL para a qual `isProvider(url)` é verdadeiro. */
  providerLowActive(isProvider: (url: string) => boolean): boolean {
    for (const url of this.lowInflight.values()) if (isProvider(url)) return true;
    return false;
  }

  /** Pré-carga só roda quando `fn()` diz que está ocioso (nada tocando, sem teclas recentes). */
  setIdleCheck(fn: () => boolean): void {
    this.idle = fn;
  }

  /** Vaga da pré-carga: no máximo 1 imagem por vez e sempre deixando uma vaga para as capas visíveis. */
  private lowCap(): number {
    return this.max >= 2 ? 1 : 0;
  }

  /** Cabem na cota de pré-carga (um quarto do cache) sem expulsar capas que o usuário já viu. */
  private lowBudget(): number {
    return Math.max(4, Math.floor(this.cacheSize / 4));
  }

  /**
   * Pede capas que ainda não estão na tela (próxima fileira/página). Baixa prioridade: só carrega com a
   * fila visível vazia, ociosa, uma por vez e dentro da cota; quem pedir a mesma URL depois a encontra no cache.
   */
  prefetch(urls: (string | null | undefined)[]): void {
    for (const url of urls) {
      if (!url || this.loaded.has(url) || this.failed.has(url) || this.low.includes(url)) continue;
      if (this.low.length >= this.lowBudget()) break;
      this.low.push(url);
    }
    this.scheduleLow(0);
  }

  /**
   * A reprodução começou: cancela a pré-carga em andamento (nenhuma requisição de imagem concorre com o vídeo) e a
   * devolve ao início da fila; ela só volta quando `idle()` voltar a ser verdadeiro.
   */
  suspendPrefetch(): void {
    for (const img of [...this.lowInflight.keys()]) this.cancelLow(img, true);
    this.scheduleLow(500);
  }

  lowPending(): number {
    return this.low.length;
  }

  /** Esquece a pré-carga pendente (troca de tela/lista). As já carregadas continuam no cache. */
  clearPrefetch(): void {
    this.low = [];
    if (this.lowTimer) clearTimeout(this.lowTimer);
    this.lowTimer = undefined;
    for (const img of [...this.lowInflight.keys()]) this.cancelLow(img, false);
  }

  private scheduleLow(delay = 250): void {
    if (this.lowTimer || (this.low.length === 0 && this.lowInflight.size === 0)) return;
    this.lowTimer = setTimeout(() => { this.lowTimer = undefined; this.pumpLow(); }, delay);
  }

  private cancelLow(img: ImgLike, requeue: boolean): void {
    const url = this.lowInflight.get(img);
    if (url === undefined) return;
    this.lowInflight.delete(img);
    img.onload = null;
    img.onerror = null;
    img.removeAttribute('src');
    this.lowCancelled++;
    if (requeue) this.low.unshift(url);
  }

  private pumpLow(): void {
    if (this.low.length === 0) return;
    if (this.queue.length > 0 || !this.idle()) { this.scheduleLow(500); return; }
    while (this.low.length > 0 && this.lowInflight.size < this.lowCap() && this.busy() < this.max) {
      const url = this.low.shift() as string;
      if (this.loaded.has(url) || this.failed.has(url)) continue;
      if (!this.lowGate(url)) { this.low.push(url); this.scheduleLow(1_500); if (this.low.every(u => !this.lowGate(u))) return; continue; }
      const img = this.makeImg();
      this.lowInflight.set(img, url);
      this.lowStarted++;
      if (this.busy() > this.peak) this.peak = this.busy();
      img.onload = () => {
        this.lowInflight.delete(img);
        img.onload = img.onerror = null;
        this.touch(url);
        this.prefetched.add(url);
        // Cota própria: capas pré-carregadas e nunca exibidas não ocupam o cache para sempre; a mais antiga sai primeiro.
        while (this.prefetched.size > this.lowBudget()) {
          const oldest = this.prefetched.values().next().value as string;
          this.prefetched.delete(oldest);
          this.loaded.delete(oldest);
        }
        this.scheduleLow(150);
      };
      img.onerror = () => {
        this.lowInflight.delete(img);
        img.onload = img.onerror = null;
        this.failed.set(url, true);
        this.scheduleLow(150);
      };
      img.src = url;
    }
  }

  configure(max: number, cacheSize: number): void {
    this.max = Math.max(1, max);
    this.cacheSize = Math.max(8, cacheSize);
  }

  /** Pede a imagem; `onFail` roda se a URL falhar (ou já falhou antes). */
  request(img: ImgLike, url: string, onFail?: () => void): void {
    const queued = this.queue.findIndex(entry => entry.img === img && entry.url === url);
    if (this.inflight.get(img) === url || queued >= 0) {
      if (queued >= 0) this.queue.push(this.queue.splice(queued, 1)[0]);
      (img as unknown as { __fail?: () => void }).__fail = onFail;
      return;
    }
    this.cancel(img);
    if (this.failed.has(url)) {
      onFail?.();
      return;
    }
    this.low = this.low.filter(u => u !== url);
    if (this.loaded.has(url)) {
      this.prefetched.delete(url);
      this.touch(url);
      img.src = url; // já veio da rede: o navegador serve do cache sem ocupar vaga
      return;
    }
    this.queue.push({ img, url });
    img.onerror = null;
    (img as unknown as { __fail?: () => void }).__fail = onFail;
    this.pump();
  }

  /** Cancela a imagem pendente ou em andamento deste elemento. */
  cancel(img: ImgLike): void {
    const qi = this.queue.findIndex((q) => q.img === img);
    if (qi >= 0) {
      this.queue.splice(qi, 1);
      this.cancelled++;
    }
    if (this.inflight.has(img)) {
      this.inflight.delete(img);
      img.onload = null;
      img.onerror = null;
      img.removeAttribute('src');
      this.cancelled++;
      this.pump();
    }
  }

  pending(): number {
    return this.queue.length;
  }

  active(): number {
    return this.inflight.size;
  }

  private touch(url: string): void {
    this.loaded.delete(url);
    this.loaded.set(url, true);
    while (this.loaded.size > this.cacheSize) {
      const oldest = this.loaded.keys().next().value as string;
      this.loaded.delete(oldest);
      this.prefetched.delete(oldest);
    }
  }

  private pump(): void {
    // Capa visível tem prioridade: se só a pré-carga ocupa a vaga, ela cede.
    if (this.queue.length > 0 && this.busy() >= this.max && this.lowInflight.size > 0) this.cancelLow(this.lowInflight.keys().next().value as ImgLike, true);
    while (this.busy() < this.max && this.queue.length > 0) {
      const { img, url } = this.queue.pop() as { img: ImgLike; url: string }; // LIFO: o mais recente é o que está na tela
      this.inflight.set(img, url);
      this.started++;
      if (this.busy() > this.peak) this.peak = this.busy();
      img.onload = () => {
        this.inflight.delete(img);
        this.prefetched.delete(url);
        this.touch(url);
        img.onload = img.onerror = null;
        if (typeof HTMLImageElement !== 'undefined' && img instanceof HTMLImageElement) {
          img.classList.add('image-arrived');
          window.setTimeout(() => img.classList.remove('image-arrived'), 250);
        }
        this.pump();
      };
      img.onerror = () => {
        this.inflight.delete(img);
        this.failed.set(url, true);
        if (this.failed.size > 500) this.failed.delete(this.failed.keys().next().value as string);
        img.onload = img.onerror = null;
        (img as unknown as { __fail?: () => void }).__fail?.();
        this.pump();
      };
      img.src = url;
    }
  }
}

export const images = new ImageScheduler();

/**
 * Reescrita da URL da imagem pelo casco (WebView fino): http(s) externo vai pela rota nativa `/__proxy`, que busca,
 * reduz ao tamanho exibido e guarda em disco. Sem reescrita (Tizen e navegador) a URL segue como veio.
 */
let urlRewriter: ((url: string, w: number) => string) | null = null;
export function setImageUrlRewriter(fn: ((url: string, w: number) => string) | null): void {
  urlRewriter = fn;
}
export function imageUrl(url: string, w: number): string {
  return urlRewriter ? urlRewriter(url, w) : url;
}

/**
 * Cria um <img> com tamanho fixo (sem reflow) e carga agendada.
 *
 * A imagem não é escondida enquanto carrega: com `alt=""` o navegador não desenha nada até chegarem os
 * dados nem quando a URL falha. Esconder com `visibility` e revelar no `load` deixava as capas invisíveis
 * na TV (Tizen 6.5): a fileira fica numa camada de composição (`will-change: transform`) e o Chromium da TV
 * não repintava a camada só pela troca de visibilidade; a capa só aparecia quando o foco escalava o cartão.
 * Pelo mesmo motivo a decodificação é a padrão (síncrona): `decoding="async"` deixava a pintura para depois.
 */
export function lazyImg(url: string | null | undefined, w: number, h: number, cls = ''): HTMLImageElement {
  const img = document.createElement('img');
  if (cls) img.className = cls;
  img.width = w;
  img.height = h;
  img.alt = '';
  img.draggable = false;
  if (url) images.request(img as unknown as ImgLike, imageUrl(url, w), () => (img.style.visibility = 'hidden'));
  else img.style.visibility = 'hidden';
  return img;
}

/** Cancela as imagens de um elemento que será reaproveitado ou descartado. */
export function releaseImages(el: HTMLElement): void {
  const list = el.getElementsByTagName('img');
  for (let i = list.length - 1; i >= 0; i--) images.cancel(list[i] as unknown as ImgLike);
}
