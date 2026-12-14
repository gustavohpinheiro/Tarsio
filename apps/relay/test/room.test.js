import { beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
vi.mock('../public/index.html', () => ({ default: '<html></html>' }));
vi.mock('../public/phone.js', () => ({ default: '' }));
vi.mock('../public/protocol.js', () => ({ default: '' }));
import worker, { Room } from '../src/index.js';
import { MAX_FRAME, MAX_PER_MINUTE, ROOM_TTL } from '../src/limits.js';

function socket() {
  return { send: vi.fn(), close: vi.fn(), serializeAttachment(v) { this.attachment = v; }, deserializeAttachment() { return this.attachment; } };
}
function state() {
  const data = new Map();
  return {
    sockets: [], setWebSocketAutoResponse: vi.fn(), getTags: s => [s.role],
    getWebSockets(role) { return this.sockets.filter(s => !role || s.role === role); },
    storage: { get: async k => data.get(k), put: async (k, v) => data.set(k, v), deleteAll: vi.fn(async () => data.clear()), setAlarm: vi.fn() }
  };
}
beforeEach(() => { globalThis.WebSocketRequestResponsePair = class { constructor(request, response) { this.request = request; this.response = response; } }; });

describe('room', () => {
  it('configures automatic ping and forwards binary frames without inspecting them', async () => {
    const s = state(), a = socket(), b = socket(); s.sockets = [a, b];
    const room = new Room(s), frame = new Uint8Array([42, 11, 3]).buffer;
    await room.webSocketMessage(a, frame);
    expect(b.send).toHaveBeenCalledWith(frame);
    expect(a.send).not.toHaveBeenCalled();
    expect(s.setWebSocketAutoResponse.mock.calls[0][0]).toMatchObject({ request: 'ping', response: 'pong' });
  });
  it('relays encrypted multipart messages between phone and television', async () => {
    if (!globalThis.crypto?.subtle) globalThis.crypto = webcrypto;
    const { SecureChannel, derivePairSecret, randomBytes } = await vi.importActual('../public/protocol.js');
    const secret = await derivePairSecret(randomBytes(32));
    const phone = new SecureChannel(secret, 'phone'), tv = new SecureChannel(secret, 'tv');
    const s = state(), a = socket(), b = socket(); s.sockets = [a, b];
    const room = new Room(s), input = { type: 'source', value: 'sensitive-password-' + 'x'.repeat(100000) };
    const frames = await phone.encrypt(input);
    for (const frame of frames) await room.webSocketMessage(a, frame);
    expect(b.send).toHaveBeenCalledTimes(frames.length);
    let result;
    for (const [frame] of b.send.mock.calls) {
      expect(Buffer.from(frame).includes(Buffer.from('sensitive-password'))).toBe(false);
      result = await tv.decrypt(frame);
    }
    expect(result).toEqual(input);
  });
  it('rejects oversized and text frames', async () => {
    const s = state(), a = socket(), b = socket(); s.sockets = [a, b];
    const room = new Room(s);
    await room.webSocketMessage(a, new ArrayBuffer(MAX_FRAME + 1));
    await room.webSocketMessage(a, 'plaintext');
    expect(a.close).toHaveBeenCalledTimes(2);
    expect(b.send).not.toHaveBeenCalled();
  });
  it('does not admit a duplicate role after hibernation', async () => {
    const s = state(), tv = socket(); tv.role = 'tv'; s.sockets = [tv];
    const room = new Room(s);
    const response = await room.fetch(new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=tv'));
    expect(response.status).toBe(409);
  });
  it('keeps rate counters in the socket attachment across object reconstruction', async () => {
    const s = state(), a = socket(), b = socket(); s.sockets = [a, b];
    const first = new Room(s);
    for (let i = 0; i < MAX_PER_MINUTE; i++) await first.webSocketMessage(a, new ArrayBuffer(1));
    await new Room(s).webSocketMessage(a, new ArrayBuffer(1));
    expect(a.close).toHaveBeenCalledWith(1008, 'Rate limit');
  });
  it('enforces per-connection limits and permits chunks', async () => {
    const s = state(), a = socket(), b = socket(); s.sockets = [a, b];
    const room = new Room(s);
    for (let i = 0; i <= MAX_PER_MINUTE; i++) await room.webSocketMessage(a, new ArrayBuffer(10));
    expect(b.send).toHaveBeenCalledTimes(MAX_PER_MINUTE);
    expect(a.close).toHaveBeenCalledWith(1008, 'Rate limit');
  });
  it('expires inactive rooms and closes their sockets', async () => {
    const s = state(), a = socket(); s.sockets = [a];
    await s.storage.put('last', Date.now() - ROOM_TTL - 1);
    await new Room(s).alarm();
    expect(a.close).toHaveBeenCalledWith(1008, 'Expired');
    expect(s.storage.deleteAll).toHaveBeenCalled();
  });
  it('lets the TV revoke both sockets and rejects a phone revocation', async () => {
    const s = state(), tv = socket(), phone = socket(); tv.role = 'tv'; phone.role = 'phone'; s.sockets = [tv, phone];
    const room = new Room(s);
    await room.webSocketMessage(phone, 'revoke');
    expect(tv.close).not.toHaveBeenCalled();
    await room.webSocketMessage(tv, 'revoke');
    expect(tv.close).toHaveBeenCalledWith(1008, 'Revoked');
    expect(phone.close).toHaveBeenCalledWith(1008, 'Revoked');
    expect(s.storage.deleteAll).toHaveBeenCalled();
  });
  it('rejects other browser origins before accessing a room', async () => {
    const res = await worker.fetch(new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=phone', { headers: { Origin: 'https://evil.example', Upgrade: 'websocket' } }), {});
    expect(res.status).toBe(403);
  });
  it('permits an opaque packaged TV origin but not an opaque phone origin', async () => {
    const env = { ROOMS: { idFromName: name => name, get: () => ({ fetch: () => new Response('ok') }) } };
    const request = role => new Request(`https://relay.example/room/abcdefghijklmnopqrstuv?role=${role}`, { headers: { Origin: 'null', Upgrade: 'websocket' } });
    expect((await worker.fetch(request('tv'), env)).status).toBe(200);
    expect((await worker.fetch(request('phone'), env)).status).toBe(403);
  });
});
