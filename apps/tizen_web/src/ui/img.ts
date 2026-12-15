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

  constructor(
    private max = 4,
    private cacheSize = 120,
  ) {}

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
    if (this.loaded.has(url)) {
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
    }
  }

  private pump(): void {
    while (this.inflight.size < this.max && this.queue.length > 0) {
      const { img, url } = this.queue.pop() as { img: ImgLike; url: string }; // LIFO: o mais recente é o que está na tela
      this.inflight.set(img, url);
      this.started++;
      if (this.inflight.size > this.peak) this.peak = this.inflight.size;
      img.onload = () => {
        this.inflight.delete(img);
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
  if (url) images.request(img as unknown as ImgLike, url, () => (img.style.visibility = 'hidden'));
  else img.style.visibility = 'hidden';
  return img;
}

/** Cancela as imagens de um elemento que será reaproveitado ou descartado. */
export function releaseImages(el: HTMLElement): void {
  const list = el.getElementsByTagName('img');
  for (let i = list.length - 1; i >= 0; i--) images.cancel(list[i] as unknown as ImgLike);
}
