// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Chromecast (transmissão para a TV/caixa de som) no casco Android.
 *
 * Só existe onde há um casco nativo com a ponte `window.TarsioCast` (Android com Play Services); no Tizen e no
 * navegador a ponte não existe e o botão Transmitir nunca aparece. Quem decide se um item pode ser transmitido é
 * o núcleo, no lado nativo (mesmo caminho de `playback_request`/`confirm_playback`: categoria bloqueada, perfil
 * infantil, sessão travada); a página só nomeia o item. O URL do stream tem credenciais e é o Chromecast que conecta ao
 * provedor: por isso o player local para antes e a página nunca registra o URL.
 *
 * Contrato da ponte (síncrona, como `TarsioVoice`):
 *   available(): boolean                      Play Services prontos?
 *   state(): string                           JSON `{available, devices, session, name, castingId, notice}`; a 1ª chamada inicia o framework
 *   startSession(): boolean                   abre a escolha de aparelho do sistema
 *   cast(id, optsJson): string                `ok` | `denied` | `nosession` | `unavailable` | `error`  (opts: startMs, title, image, url)
 *   stop(): void                              para e encerra a sessão
 *   revalidate(): void                        o acesso pode ter mudado (troca de perfil, trava): reconferir já
 * O estado volta por `window.__tnCast.onState(estado)`.
 */

export interface NativeCast {
  available(): boolean;
  state(): string;
  startSession(): boolean;
  cast(id: string, optsJson: string): string;
  stop(): void;
  revalidate?(): void;
}

export type CastSessionState = 'none' | 'connecting' | 'connected';

export interface CastState {
  /** Play Services com o framework de transmissão pronto. */
  available: boolean;
  /** Há aparelho de transmissão na rede. */
  devices: boolean;
  session: CastSessionState;
  /** Nome do aparelho conectado. */
  name: string;
  /** Item em transmissão ('' = nenhum). */
  castingId: string;
}

/** Aviso único vindo do casco: a transmissão parou por mudança de acesso, falhou, acabou ou foi recusada. */
export type CastNotice = 'access' | 'error' | 'ended' | 'denied';

/** Resposta de `start`: `pending` = abriu a escolha de aparelho e transmite assim que conectar. */
export type CastOutcome = 'ok' | 'pending' | 'denied' | 'unavailable' | 'error';

/** Parte de `window` que a transmissão usa (injetável nos testes). */
export interface CastHost {
  TarsioCast?: NativeCast;
  __tnCast?: { onState?: (state: unknown) => void };
}

export interface CastTarget {
  id: string;
  /** Posição inicial (VOD); ignorada ao vivo. */
  startMs: number;
  title: string;
  image: string;
  /** Variante do URL do núcleo (servidor alternativo, HLS): o casco só a aceita se for o mesmo stream. */
  url: string;
}

export const NO_CAST: CastState = { available: false, devices: false, session: 'none', name: '', castingId: '' };

/** Quanto tempo a escolha de aparelho espera a conexão antes de desistir do pedido. */
export const CAST_PENDING_MS = 60_000;

const NOTICES: CastNotice[] = ['access', 'error', 'ended', 'denied'];
const OUTCOMES = ['ok', 'denied', 'nosession', 'unavailable', 'error'];

function host(): CastHost | undefined {
  return typeof window === 'undefined' ? undefined : (window as unknown as CastHost);
}

export function nativeCast(win: CastHost | undefined = host()): NativeCast | null {
  try {
    const c = win?.TarsioCast;
    return c && typeof c.state === 'function' && typeof c.cast === 'function' ? c : null;
  } catch {
    return null;
  }
}

/** Lê o estado vindo do casco (objeto ou texto JSON). Nunca lança; lixo vira "sem transmissão". */
export function parseCastState(raw: unknown): { state: CastState; notice: CastNotice | '' } {
  let o: unknown = raw;
  if (typeof raw === 'string') {
    try { o = JSON.parse(raw); } catch { o = null; }
  }
  if (!o || typeof o !== 'object') return { state: NO_CAST, notice: '' };
  const r = o as Record<string, unknown>;
  const session = r.session === 'connected' || r.session === 'connecting' ? r.session : 'none';
  const notice = (NOTICES as string[]).includes(String(r.notice)) ? (r.notice as CastNotice) : '';
  return {
    state: {
      available: r.available === true,
      devices: r.devices === true,
      session,
      name: typeof r.name === 'string' ? r.name.slice(0, 120) : '',
      castingId: typeof r.castingId === 'string' ? r.castingId.slice(0, 512) : '',
    },
    notice,
  };
}

function sameState(a: CastState, b: CastState): boolean {
  return a.available === b.available && a.devices === b.devices && a.session === b.session && a.name === b.name && a.castingId === b.castingId;
}

interface Pending {
  target: CastTarget;
  onStarted?: () => void;
  timer: ReturnType<typeof setTimeout>;
}

/** Como o botão de transmissão aparece: escondido, "Transmitir" ou "Parar transmissão". Regra única do player e do detalhe. */
export type CastButton = 'hidden' | 'cast' | 'stop';

export function castButtonMode(cast: CastClient | undefined, itemId: string | null | undefined, allowed = true): CastButton {
  if (!cast || !itemId) return 'hidden'; // sem ponte (Tizen, navegador) o botão nunca existe
  if (cast.isCasting(itemId)) return 'stop';
  return allowed && cast.canCast() ? 'cast' : 'hidden';
}

/**
 * O receptor padrão do Chromecast não envia cabeçalhos próprios (`User-Agent`/`Referer`) nem toca MPEG-TS cru.
 * Itens com cabeçalhos ou canais ao vivo sem formato HLS/DASH ficam bloqueados para transmissão.
 */
export function castItemEligible(
  live: boolean,
  url: string | null | undefined,
  hasHeaders: boolean,
  format: 'ts' | 'hls' | null,
  toHls?: (u: string) => string | undefined,
): boolean {
  if (hasHeaders) return false;
  if (!live) return true;
  if (format === 'hls') return true;
  if (!url) return false;
  if (/\.(m3u8|mpd)(\?|$)/i.test(url)) return true;
  return !!(toHls && toHls(url));
}

/** Estado e ações de transmissão da página; todas as chamadas à ponte são protegidas (nunca lançam). */
export class CastClient {
  private state: CastState = NO_CAST;
  private asked = false;
  private listeners: (() => void)[] = [];
  private pending: Pending | null = null;

  constructor(
    private readonly win: CastHost | undefined = host(),
    private readonly onNotice: (notice: CastNotice) => void = () => {},
  ) {
    if (nativeCast(win) && win) {
      const callbacks = (win.__tnCast ??= {});
      callbacks.onState = (s) => this.apply(parseCastState(s));
    }
  }

  /** A ponte existe? (não consulta nada; no Tizen e no navegador é sempre falso) */
  supported(): boolean {
    return nativeCast(this.win) !== null;
  }

  /** Pergunta o estado ao casco uma vez (inicia o framework, que é preguiçoso); depois só vale o que o casco avisa. */
  private poll(): void {
    if (this.asked) return;
    const bridge = nativeCast(this.win);
    if (!bridge) return;
    this.asked = true;
    try { this.apply(parseCastState(bridge.state())); } catch { /* casco sem estado: segue sem transmissão */ }
  }

  getState(): CastState {
    this.poll();
    return this.state;
  }

  /** O botão Transmitir existe: ponte presente, framework pronto e há aparelho (ou já há sessão conectada). */
  canCast(): boolean {
    const s = this.getState();
    return this.supported() && s.available && (s.devices || s.session === 'connected');
  }

  /** Há transmissão em andamento (do item `id`, se informado)? */
  isCasting(id?: string): boolean {
    const s = this.getState();
    return s.castingId !== '' && (id === undefined || s.castingId === id);
  }

  onChange(cb: () => void): () => void {
    this.listeners.push(cb);
    return () => { this.listeners = this.listeners.filter((l) => l !== cb); };
  }

  private apply(r: { state: CastState; notice: CastNotice | '' }): void {
    const changed = !sameState(this.state, r.state);
    this.state = r.state;
    if (r.notice) {
      this.clearPending();
      try { this.onNotice(r.notice); } catch { /* o aviso é só cortesia */ }
    }
    if (this.pending && r.state.session === 'connected') this.runPending();
    if (changed) for (const l of [...this.listeners]) { try { l(); } catch { /* ouvinte com defeito não derruba os outros */ } }
  }

  private send(t: CastTarget): CastOutcome | 'nosession' {
    const bridge = nativeCast(this.win);
    if (!bridge) return 'unavailable';
    try {
      const r = String(bridge.cast(t.id, JSON.stringify({ startMs: Math.max(0, Math.floor(t.startMs) || 0), title: t.title, image: t.image, url: t.url })));
      return (OUTCOMES.includes(r) ? r : 'error') as CastOutcome | 'nosession';
    } catch {
      return 'error';
    }
  }

  /**
   * Transmite o item. Sem sessão, abre a escolha de aparelho do sistema e transmite ao conectar (`pending`). `onStarted`
   * roda quando o casco aceitou (o player local já foi parado por ele): a tela fecha o player/atualiza o botão.
   */
  start(target: CastTarget, onStarted?: () => void): CastOutcome {
    const bridge = nativeCast(this.win);
    if (!bridge) return 'unavailable';
    this.clearPending();
    const r = this.send(target);
    if (r === 'ok') {
      // marca castingId na hora (antes do onState assíncrono) para barrar prévia ao fechar o player
      this.markCasting(target.id);
      onStarted?.();
      return 'ok';
    }
    if (r !== 'nosession') return r;
    if (this.state.session !== 'connecting') {
      let opened = false;
      try { opened = bridge.startSession() === true; } catch { opened = false; }
      if (!opened) return 'unavailable';
    }
    this.pending = { target, onStarted, timer: setTimeout(() => this.clearPending(), CAST_PENDING_MS) };
    return 'pending';
  }

  private clearPending(): void {
    if (this.pending) clearTimeout(this.pending.timer);
    this.pending = null;
  }

  private markCasting(id: string): void {
    if (this.state.castingId === id) return;
    this.state = { ...this.state, castingId: id };
    for (const l of [...this.listeners]) { try { l(); } catch { /* cortesia */ } }
  }

  private runPending(): void {
    const p = this.pending;
    if (!p) return;
    this.clearPending();
    const r = this.send(p.target);
    if (r === 'ok') {
      this.markCasting(p.target.id);
      p.onStarted?.();
    } else try { this.onNotice(r === 'denied' ? 'denied' : 'error'); } catch { /* cortesia */ }
  }

  /** Para a transmissão e encerra a sessão. */
  stop(): void {
    this.clearPending();
    try { nativeCast(this.win)?.stop(); } catch { /* já parado */ }
  }

  /** O acesso pode ter mudado (troca de perfil, trava): o casco reconfere e encerra se for o caso. */
  revalidate(): void {
    if (!this.state.castingId) return;
    try { nativeCast(this.win)?.revalidate?.(); } catch { /* a conferência periódica do casco cobre */ }
  }
}
