// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { SecureChannel, base64url, derivePairSecret, deriveEntryToken, randomBytes, unbase64url } from '../../../relay/public/protocol.js';
import { isTizen } from './platform';
import type { LogicalKey } from '../input/keys';

const STORE = 'tarsio.relay.tv.v1';
const TTL = 90 * 86400000;
/** `provisional`: QR das boas-vindas sem nada recebido ainda; se o app fechar assim, o par é descartado na próxima abertura. */
type Pair = { room: string; secret: string; revoke: string; created: number; provisional?: boolean; received?: Record<string, number> };

export function allowRelayMessage(child: boolean, screen: string, modalOpen: boolean, type: unknown): boolean {
  return !child || (type !== 'source' && type !== 'text' && type !== 'account' && screen !== 'settings' && !modalOpen);
}

export interface RelayAccountMessage {
  op: 'create' | 'login';
  username: string;
  password: string;
  deviceName?: string;
}

export function relayAccount(message: unknown): RelayAccountMessage | null {
  if (!message || typeof message !== 'object') return null;
  const m = message as Record<string, unknown>;
  if (m.type !== 'account') return null;
  const op = m.op === 'create' || m.op === 'login' ? m.op : null;
  if (!op || typeof m.username !== 'string' || typeof m.password !== 'string') return null;
  const username = m.username.trim();
  if (!username || !m.password) return null;
  const deviceName = typeof m.deviceName === 'string' && m.deviceName.trim() ? m.deviceName.trim() : undefined;
  return { op, username, password: m.password, deviceName };
}
/** Teclas do controle remoto da página do celular (as mesmas teclas lógicas do controle da TV). Volume não entra: é do sistema. */
export const RELAY_KEYS: readonly LogicalKey[] = ['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'ff', 'rw', 'ch_up', 'ch_down'];
export const RELAY_TEXT_MAX = 4096;
export const RELAY_KEY_STALE_MS = 3000;
/** Descarta teclas fora de ordem (seq por sessão) ou atrasadas (> 3 s relativo ao início da conexão). */
export class RelayKeyGuard {
  private sessions = new Map<string, { lastSeq: number; origin: number }>();
  accept(m: Record<string, unknown>, session: string, now = performance.now()): boolean {
    const seq = m.seq, at = m.at;
    if (typeof seq !== 'number' || !Number.isSafeInteger(seq) || seq < 1) return false;
    if (typeof at !== 'number' || !Number.isFinite(at) || at < 0) return false;
    let state = this.sessions.get(session);
    if (!state) {
      if (this.sessions.size >= 16384) {
        const oldest = this.sessions.keys().next().value;
        if (oldest !== undefined) this.sessions.delete(oldest);
      }
      state = { lastSeq: 0, origin: now - at };
      this.sessions.set(session, state);
    }
    if (seq <= state.lastSeq) return false;
    state.lastSeq = seq;
    state.origin = Math.min(state.origin, now - at);
    return now - state.origin - at <= RELAY_KEY_STALE_MS;
  }
  reset(): void { this.sessions.clear(); }
}
/** Tecla lógica de uma mensagem `key`, ou null se não for um comando conhecido. */
export function relayKey(m: Record<string, unknown>): LogicalKey | null {
  return m.type === 'key' && typeof m.key === 'string' && (RELAY_KEYS as readonly string[]).includes(m.key) ? m.key as LogicalKey : null;
}
/** Texto de uma mensagem `text` (pode ser vazio, para limpar o campo), ou null se inválida. */
export function relayText(m: Record<string, unknown>): string | null {
  return m.type === 'text' && typeof m.text === 'string' && m.text.length <= RELAY_TEXT_MAX ? m.text : null;
}
export function isRelayConfigured(base: string): boolean {
  try {
    const parsed = new URL(base);
    return parsed.protocol === 'https:' && !parsed.username && !parsed.password && parsed.pathname === '/' && !parsed.search && !parsed.hash;
  } catch { return false; }
}

export class TvRelay {
  private pair: Pair | null = null;
  private channel: SecureChannel | null = null;
  private socket: WebSocket | null = null;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private ping: ReturnType<typeof setInterval> | undefined;
  private delay = 1000;
  private generation = 0;
  private queue = Promise.resolve();
  private outbox = Promise.resolve();
  private keyGuard = new RelayKeyGuard();
  private token = '';
  private ready: (() => void) | null = null;
  /** Reconectando só para revogar o par que sobrou da abertura anterior. */
  private discarding = false;
  readonly enabled: boolean;
  constructor(private readonly base: string, private readonly receive: (message: unknown) => void) {
    this.enabled = isRelayConfigured(base);
    if (!this.enabled) return;
    try {
      const p = JSON.parse(localStorage.getItem(STORE) || 'null') as Pair | null;
      if (p && p.created && /^tv\.[A-Za-z0-9_-]{43}$/.test(p.revoke) && Date.now() - p.created < TTL && /^[A-Za-z0-9_-]{22,128}$/.test(p.room) && unbase64url(p.secret).length === 32) this.pair = p;
      else localStorage.removeItem(STORE);
    } catch { localStorage.removeItem(STORE); }
    this.discarding = !!this.pair?.provisional;
    if (this.pair) { this.channel = this.makeChannel(this.pair); void this.prepare(this.pair); }
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.disconnect(); else this.connect(); });
  }
  get paired(): boolean { return !!this.pair && !this.discarding; }
  get provisional(): boolean { return !!this.pair?.provisional; }
  /** A lista ou a conta chegou pelo celular: o par fica. */
  confirm(): void {
    if (!this.pair?.provisional) return;
    delete this.pair.provisional;
    localStorage.setItem(STORE, JSON.stringify(this.pair));
  }
  async create(options: { provisional?: boolean } = {}): Promise<string> {
    this.revoke();
    const seed = randomBytes(32), room = base64url(randomBytes(24));
    this.pair = { room, secret: base64url(await derivePairSecret(seed)), revoke: 'tv.' + base64url(randomBytes(32)), created: Date.now(), ...(options.provisional ? { provisional: true } : {}) };
    localStorage.setItem(STORE, JSON.stringify(this.pair));
    this.channel = this.makeChannel(this.pair);
    const registered = new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => { this.ready = null; reject(new Error('Pairing timed out')); }, 15000);
      this.ready = () => { clearTimeout(timer); this.ready = null; resolve(); };
    });
    try { await this.prepare(this.pair); await registered; } catch (e) { this.revoke(); throw e; }
    const url = new URL('/', this.base); url.hash = new URLSearchParams({ room, key: base64url(seed), file: isTizen() ? '0' : '1' }).toString();
    return url.toString();
  }
  revoke(): void {
    // Closing the old room and rotating its random identifier fences old peers.
    if (this.socket?.readyState === WebSocket.OPEN && this.pair) this.socket.send('revoke:' + this.pair.revoke);
    this.disconnect(); this.keyGuard.reset(); this.discarding = false; this.pair = null; this.channel = null; this.token = ''; localStorage.removeItem(STORE);
  }
  /** Resposta cifrada à página do celular (confirmação de texto/fonte). Só com a sala pareada e o socket aberto. */
  reply(message: unknown): void {
    const ws = this.socket, channel = this.channel, pair = this.pair, generation = this.generation;
    if (!ws || !channel || !pair || ws.readyState !== WebSocket.OPEN) return;
    this.outbox = this.outbox.then(async () => {
      for (const frame of await channel.encrypt(message)) {
        if (generation !== this.generation || this.pair !== pair || this.socket !== ws || ws.readyState !== WebSocket.OPEN) return;
        ws.send(frame);
      }
    }).catch(() => {});
  }
  private async prepare(pair: Pair): Promise<void> {
    const token = await deriveEntryToken(unbase64url(pair.secret));
    if (this.pair !== pair) return;
    this.token = token; this.connect();
  }
  private makeChannel(pair: Pair): SecureChannel {
    return new SecureChannel(unbase64url(pair.secret), 'tv', { received: pair.received, onReceive: received => {
      if (this.pair === pair) { pair.received = received; localStorage.setItem(STORE, JSON.stringify(pair)); }
    } });
  }
  private disconnect(): void {
    ++this.generation; clearTimeout(this.retry); clearInterval(this.ping);
    this.socket?.close(); this.socket = null;
  }
  private connect(): void {
    if (!this.enabled || !this.pair || !this.channel || !this.token || document.hidden || this.socket) return;
    if (Date.now() - this.pair.created >= TTL) { this.revoke(); return; }
    const generation = ++this.generation;
    const url = new URL('/room/' + this.pair.room, this.base); url.protocol = 'wss:'; url.searchParams.set('role', 'tv'); url.searchParams.set('create', '1');
    const pair = this.pair;
    void crypto.subtle.digest('SHA-256', new TextEncoder().encode(pair.revoke)).then(digest => {
      if (generation !== this.generation || this.pair !== pair) return;
      this.openSocket(url, generation, pair, 'tv.' + base64url(new Uint8Array(digest)));
    }).catch(() => {});
  }
  private openSocket(url: URL, generation: number, pair: Pair, revokeHash: string): void {
    if (generation !== this.generation || this.pair !== pair || this.socket) return;
    const ws = this.socket = new WebSocket(url.toString(), [this.token, revokeHash]); ws.binaryType = 'arraybuffer';
    let lastPong = Date.now();
    ws.onopen = () => { if (this.discarding) { this.revoke(); return; } this.delay = 1000; this.ready?.(); this.ping = setInterval(() => { if (ws.readyState === WebSocket.OPEN) { if (Date.now() - lastPong > 70000) ws.close(); else ws.send('ping'); } }, 30000); };
    ws.onmessage = e => {
      if (e.data === 'pong') { lastPong = Date.now(); return; }
      if (!(e.data instanceof ArrayBuffer)) return;
      this.queue = this.queue.then(async () => {
        if (generation !== this.generation || !this.channel || !this.pair) return;
        const msg = await this.channel.decrypt(e.data);
        if (msg !== null && generation === this.generation && Date.now() - this.pair.created < TTL) {
          if (typeof msg === 'object' && (msg as Record<string, unknown>).type === 'key' && !this.keyGuard.accept(msg as Record<string, unknown>, this.channel.lastSession || 'default')) return;
          this.receive(msg);
        }
      }).catch(() => {});
    };
    ws.onclose = () => {
      if (generation !== this.generation) return;
      clearInterval(this.ping); this.socket = null;
      if (!document.hidden && this.pair) { this.retry = setTimeout(() => this.connect(), this.delay); this.delay = Math.min(this.delay * 2, 30000); }
    };
  }
}
