import { afterEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { TvRelay, allowRelayMessage } from '../src/core/relay';

describe('relay restrictions', () => {
  it('blocks sources and settings controls for child profiles', () => {
    expect(allowRelayMessage(true, 'home', false, 'source')).toBe(false);
    expect(allowRelayMessage(true, 'settings', false, 'key')).toBe(false);
    expect(allowRelayMessage(true, 'home', true, 'text')).toBe(false);
    expect(allowRelayMessage(true, 'home', false, 'text')).toBe(false);
    expect(allowRelayMessage(true, 'home', false, 'key')).toBe(true);
    expect(allowRelayMessage(false, 'settings', false, 'source')).toBe(true);
  });
});

describe('relay connection', () => {
  afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });
  it('keeps the QR key out of WebSocket URLs, reconnects and revokes', async () => {
    const sockets: FakeSocket[] = [];
    class FakeSocket {
      static OPEN = 1;
      readyState = 1; binaryType = ''; sent: string[] = [];
      onopen?: () => void; onclose?: () => void;
      constructor(public url: string) { sockets.push(this); void Promise.resolve().then(() => this.onopen?.()); }
      send(value: string) { this.sent.push(value); }
      close() { this.readyState = 3; }
    }
    const saved = new Map<string, string>();
    vi.stubGlobal('crypto', webcrypto);
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.stubGlobal('document', { hidden: false, addEventListener: vi.fn() });
    vi.stubGlobal('localStorage', { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => saved.set(k, v), removeItem: (k: string) => saved.delete(k) });
    vi.useFakeTimers();
    const relay = new TvRelay('https://relay.example', () => {});
    const url = new URL(await relay.create());
    const key = new URLSearchParams(url.hash.slice(1)).get('key');
    expect(key).toBeTruthy();
    expect(sockets[0].url).not.toContain(key);
    vi.advanceTimersByTime(90000);
    expect(sockets[0].readyState).toBe(3);
    sockets[0].onclose?.();
    vi.advanceTimersByTime(1000);
    await vi.waitFor(() => expect(sockets).toHaveLength(2));
    relay.revoke();
    expect(sockets[1].sent.some(value => value.startsWith('revoke:tv.'))).toBe(true);
    expect(relay.paired).toBe(false);
    expect(saved.size).toBe(0);
  });
});
