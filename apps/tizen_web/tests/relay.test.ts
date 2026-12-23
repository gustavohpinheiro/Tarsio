// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { TvRelay, RelayKeyGuard, RELAY_KEY_STALE_MS, allowRelayMessage, relayKey, relayText, RELAY_KEYS, RELAY_TEXT_MAX } from '../src/core/relay';
import { SecureChannel, derivePairSecret, unbase64url } from '../../relay/public/protocol.js';
import { defaultBindings } from '../src/input/keys';

describe('relay remote control messages', () => {
  it('accepts only known logical keys, all of them mapped by the TV remote', () => {
    for (const key of RELAY_KEYS) expect(relayKey({ type: 'key', key })).toBe(key);
    expect(RELAY_KEYS).toEqual(expect.arrayContaining(['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'ch_up', 'ch_down']));
    const mapped = new Set(Object.values(defaultBindings('pc')));
    for (const key of RELAY_KEYS) expect(mapped.has(key)).toBe(true);
    for (const key of ['exit', 'red', 'volume_up', '__proto__', '', 5, null, undefined]) expect(relayKey({ type: 'key', key })).toBeNull();
    expect(relayKey({ type: 'text', key: 'up' })).toBeNull();
  });
  it('validates text length and type, allowing an empty text to clear the field', () => {
    expect(relayText({ type: 'text', text: 'olá' })).toBe('olá');
    expect(relayText({ type: 'text', text: '' })).toBe('');
    expect(relayText({ type: 'text', text: 'x'.repeat(RELAY_TEXT_MAX) })).not.toBeNull();
    expect(relayText({ type: 'text', text: 'x'.repeat(RELAY_TEXT_MAX + 1) })).toBeNull();
    expect(relayText({ type: 'text', text: 5 })).toBeNull();
    expect(relayText({ type: 'key', text: 'a' })).toBeNull();
  });
  it('lets a child profile use the playback keys but never text or sources', () => {
    expect(allowRelayMessage(true, 'player', false, 'key')).toBe(true);
    expect(allowRelayMessage(true, 'player', false, 'text')).toBe(false);
    expect(allowRelayMessage(true, 'player', false, 'source')).toBe(false);
    expect(allowRelayMessage(false, 'search', false, 'text')).toBe(true);
  });
});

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

describe('relay commands from the paired phone', () => {
  afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });
  function setup() {
    const sockets: FakeSocket[] = [];
    class FakeSocket {
      static OPEN = 1;
      readyState = 1; binaryType = ''; sent: (string | ArrayBuffer)[] = [];
      onopen?: () => void; onclose?: () => void; onmessage?: (e: { data: unknown }) => void;
      constructor(public url: string) { sockets.push(this); void Promise.resolve().then(() => this.onopen?.()); }
      send(value: string | ArrayBuffer) { this.sent.push(value); }
      close() { this.readyState = 3; }
    }
    const saved = new Map<string, string>();
    vi.stubGlobal('crypto', webcrypto);
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.stubGlobal('document', { hidden: false, addEventListener: vi.fn() });
    vi.stubGlobal('localStorage', { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => saved.set(k, v), removeItem: (k: string) => saved.delete(k) });
    const received: unknown[] = [];
    const relay = new TvRelay('https://relay.example', m => received.push(m));
    return { sockets, received, relay };
  }
  async function phoneFor(url: string) {
    const seed = unbase64url(new URLSearchParams(new URL(url).hash.slice(1)).get('key')!);
    return new SecureChannel(await derivePairSecret(seed), 'phone');
  }
  async function deliver(socket: { onmessage?: (e: { data: unknown }) => void }, channel: SecureChannel, message: unknown) {
    for (const frame of await channel.encrypt(message)) socket.onmessage?.({ data: frame });
  }

  it('delivers keys and text only from the paired room secret and stops after revocation', async () => {
    const { sockets, received, relay } = setup();
    const phone = await phoneFor(await relay.create());
    const stranger = new SecureChannel(await derivePairSecret(webcrypto.getRandomValues(new Uint8Array(32))), 'phone');
    await deliver(sockets[0], stranger, { type: 'key', key: 'ok', seq: 1, at: 0 });
    await deliver(sockets[0], phone, { type: 'key', key: 'play_pause', seq: 1, at: 0 });
    await deliver(sockets[0], phone, { type: 'text', text: 'canal' });
    await vi.waitFor(() => expect(received).toHaveLength(2));
    expect(received).toEqual([{ type: 'key', key: 'play_pause', seq: 1, at: 0 }, { type: 'text', text: 'canal' }]);
    relay.revoke();
    await deliver(sockets[0], phone, { type: 'key', key: 'ok', seq: 2, at: 100 });
    await new Promise(resolve => setTimeout(resolve, 30));
    expect(received).toHaveLength(2);
  });

  it('drops keys without order, out-of-order or delayed more than 3 s relative to connection start, surviving Date jumps', async () => {
    let mono = 100_000, wall = 1_700_000_000_000;
    vi.spyOn(performance, 'now').mockImplementation(() => mono);
    vi.spyOn(Date, 'now').mockImplementation(() => wall);
    const { sockets, received, relay } = setup();
    const url = await relay.create();
    const phone1 = await phoneFor(url);
    await deliver(sockets[0], phone1, { type: 'key', key: 'ok' });
    await deliver(sockets[0], phone1, { type: 'key', key: 'up', seq: 1, at: 0 });
    await vi.waitFor(() => expect(received).toHaveLength(1));
    // wall-clock jump (e.g. NTP sync) must not affect key acceptance
    mono = 101_000; wall += 600_000;
    await deliver(sockets[0], phone1, { type: 'key', key: 'down', seq: 2, at: 1000 });
    await vi.waitFor(() => expect(received).toHaveLength(2));
    mono = 105_000;
    // at=1500 arrived at t=5000 relative to baseline => 3500 ms late (> 3000 ms)
    await deliver(sockets[0], phone1, { type: 'key', key: 'left', seq: 3, at: 1500 });
    // on-time key after a delayed one still succeeds, while an older seq is dropped
    await deliver(sockets[0], phone1, { type: 'key', key: 'right', seq: 4, at: 5000 });
    await deliver(sockets[0], phone1, { type: 'key', key: 'ok', seq: 3, at: 5000 });
    // new phone session starts cleanly at seq=1, at=0
    const phone2 = await phoneFor(url);
    await deliver(sockets[0], phone2, { type: 'key', key: 'back', seq: 1, at: 0 });
    await vi.waitFor(() => expect(received).toHaveLength(4));
    expect(received.map(m => (m as { key: string }).key)).toEqual(['up', 'down', 'right', 'back']);
    relay.revoke();
  });

  it('validates seq and relative at in RelayKeyGuard', () => {
    const guard = new RelayKeyGuard();
    expect(guard.accept({ type: 'key', key: 'up', seq: 0, at: 0 }, 's1', 1000)).toBe(false);
    expect(guard.accept({ type: 'key', key: 'up', seq: 1, at: -1 }, 's1', 1000)).toBe(false);
    expect(guard.accept({ type: 'key', key: 'up', seq: 1, at: 100 }, 's1', 1000)).toBe(true);
    expect(guard.accept({ type: 'key', key: 'up', seq: 1, at: 200 }, 's1', 1100)).toBe(false);
    expect(guard.accept({ type: 'key', key: 'up', seq: 2, at: 200 }, 's1', 1100 + RELAY_KEY_STALE_MS + 1)).toBe(false);
  });

  it('answers with an encrypted acknowledgement only while paired and connected', async () => {
    const { sockets, relay } = setup();
    relay.reply({ type: 'ack', of: 'text', ok: true });
    await new Promise(resolve => setTimeout(resolve, 10));
    const phone = await phoneFor(await relay.create());
    await vi.waitFor(() => expect(sockets).toHaveLength(1));
    relay.reply({ type: 'ack', of: 'text', ok: false, reason: 'nofield' });
    await vi.waitFor(() => expect(sockets[0].sent.filter(v => typeof v !== 'string')).toHaveLength(1));
    const frame = sockets[0].sent.find(v => typeof v !== 'string') as ArrayBuffer;
    expect(Buffer.from(frame).includes(Buffer.from('nofield'))).toBe(false);
    expect(await phone.decrypt(frame)).toEqual({ type: 'ack', of: 'text', ok: false, reason: 'nofield' });
    relay.revoke();
    relay.reply({ type: 'ack', of: 'text', ok: true });
    await new Promise(resolve => setTimeout(resolve, 10));
    expect(sockets[0].sent.filter(v => typeof v !== 'string')).toHaveLength(1);
  });
});

describe('par provisório', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('descarta e revoga na abertura seguinte o que não recebeu nada; o confirmado fica', async () => {
    const sockets: { sent: string[] }[] = [];
    class FakeSocket {
      static OPEN = 1;
      readyState = 1; binaryType = ''; sent: string[] = [];
      onopen?: () => void; onclose?: () => void;
      constructor() { sockets.push(this); void Promise.resolve().then(() => this.onopen?.()); }
      send(value: string) { this.sent.push(value); }
      close() { this.readyState = 3; }
    }
    const saved = new Map<string, string>();
    vi.stubGlobal('crypto', webcrypto);
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.stubGlobal('document', { hidden: false, addEventListener: vi.fn() });
    vi.stubGlobal('localStorage', { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => saved.set(k, v), removeItem: (k: string) => saved.delete(k) });
    await new TvRelay('https://relay.example', () => {}).create({ provisional: true });
    // o app fecha com o QR aberto e abre de novo
    const next = new TvRelay('https://relay.example', () => {});
    expect(next.paired).toBe(false);
    await vi.waitFor(() => expect(saved.size).toBe(0));
    expect(sockets[1].sent.some(value => value.startsWith('revoke:tv.'))).toBe(true);

    const kept = new TvRelay('https://relay.example', () => {});
    await kept.create({ provisional: true });
    kept.confirm();
    expect(kept.provisional).toBe(false);
    const count = sockets.length;
    expect(new TvRelay('https://relay.example', () => {}).paired).toBe(true);
    // espera a reconexão dele antes de desfazer os substitutos globais
    await vi.waitFor(() => expect(sockets.length).toBeGreaterThan(count));
  });
});
