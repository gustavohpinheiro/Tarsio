import { SecureChannel, base64url, derivePairSecret, randomBytes, unbase64url } from '../../../relay/public/protocol.js';

const STORE = 'tarsio.relay.tv.v1';
const TTL = 90 * 86400000;
type Pair = { room: string; secret: string; last: number; received?: Record<string, number> };

export function allowRelayMessage(child: boolean, screen: string, modalOpen: boolean, type: unknown): boolean {
  return !child || (type !== 'source' && screen !== 'settings' && !modalOpen);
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
  readonly enabled: boolean;
  constructor(private readonly base: string, private readonly receive: (message: unknown) => void) {
    this.enabled = isRelayConfigured(base);
    if (!this.enabled) return;
    try {
      const p = JSON.parse(localStorage.getItem(STORE) || 'null') as Pair | null;
      if (p && Date.now() - p.last < TTL && /^[A-Za-z0-9_-]{22,128}$/.test(p.room) && unbase64url(p.secret).length === 32) this.pair = p;
      else localStorage.removeItem(STORE);
    } catch { localStorage.removeItem(STORE); }
    if (this.pair) { this.channel = this.makeChannel(this.pair); this.connect(); }
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.disconnect(); else this.connect(); });
  }
  get paired(): boolean { return !!this.pair; }
  async create(): Promise<string> {
    this.revoke();
    const seed = randomBytes(32), room = base64url(randomBytes(24));
    this.pair = { room, secret: base64url(await derivePairSecret(seed)), last: Date.now() };
    localStorage.setItem(STORE, JSON.stringify(this.pair));
    this.channel = this.makeChannel(this.pair);
    this.connect();
    const url = new URL('/', this.base); url.hash = new URLSearchParams({ room, key: base64url(seed) }).toString();
    return url.toString();
  }
  revoke(): void {
    // Closing the old room and rotating its random identifier fences old peers.
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send('revoke');
    this.disconnect(); this.pair = null; this.channel = null; localStorage.removeItem(STORE);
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
    if (!this.enabled || !this.pair || !this.channel || document.hidden || this.socket) return;
    if (Date.now() - this.pair.last >= TTL) { this.revoke(); return; }
    const generation = ++this.generation;
    const url = new URL('/room/' + this.pair.room, this.base); url.protocol = 'wss:'; url.searchParams.set('role', 'tv');
    const ws = this.socket = new WebSocket(url.toString()); ws.binaryType = 'arraybuffer';
    ws.onopen = () => { this.delay = 1000; this.ping = setInterval(() => { if (ws.readyState === WebSocket.OPEN) ws.send('ping'); }, 30000); };
    ws.onmessage = e => {
      if (!(e.data instanceof ArrayBuffer)) return;
      this.queue = this.queue.then(async () => {
        if (generation !== this.generation || !this.channel || !this.pair) return;
        const msg = await this.channel.decrypt(e.data);
        if (msg !== null && generation === this.generation) { this.pair.last = Date.now(); localStorage.setItem(STORE, JSON.stringify(this.pair)); this.receive(msg); }
      }).catch(() => {});
    };
    ws.onclose = () => {
      if (generation !== this.generation) return;
      clearInterval(this.ping); this.socket = null;
      if (!document.hidden && this.pair) { this.retry = setTimeout(() => this.connect(), this.delay); this.delay = Math.min(this.delay * 2, 30000); }
    };
  }
}
