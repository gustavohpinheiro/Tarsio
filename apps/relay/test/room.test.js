// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
vi.mock('../public/index.html', () => ({ default: '<html></html>' }));
vi.mock('../public/phone.js', () => ({ default: '' }));
vi.mock('../public/protocol.js', () => ({ default: '' }));
import worker, { Room, Admission } from '../src/index.js';
import { MAX_FRAME, MAX_PER_MINUTE, ROOM_TTL } from '../src/limits.js';

function socket() {
  return { send: vi.fn(), close: vi.fn(), serializeAttachment(v) { this.attachment = v; }, deserializeAttachment() { return this.attachment; } };
}
function state() {
  const data = new Map();
  return {
    sockets: [], setWebSocketAutoResponse: vi.fn(), getTags: s => [s.role], blockConcurrencyWhile: fn => fn(),
    getWebSockets(role) { return this.sockets.filter(s => !role || s.role === role); },
    storage: { get: async k => data.get(k), put: async (k, v) => data.set(k, v), deleteAll: vi.fn(async () => data.clear()), setAlarm: vi.fn() }
  };
}
beforeEach(() => { if (!globalThis.crypto?.subtle) globalThis.crypto = webcrypto; globalThis.WebSocketRequestResponsePair = class { constructor(request, response) { this.request = request; this.response = response; } }; });
const token = 'tarsio.' + 'A'.repeat(43);
const revokeSecret = 'tv.' + 'R'.repeat(43);
async function revocationHash(secret) { return 'tv.' + Buffer.from(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(secret))).toString('base64url'); }
const headers = { 'Sec-WebSocket-Protocol': token };
const admission = { ADMISSION: { idFromName: () => 'global', get: () => ({ fetch: async () => new Response('', {status: 200}) }) } };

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
  it('replaces a dead socket of the same role after authenticating', async () => {
    const s = state(), tv = socket(); tv.role = 'tv'; s.sockets = [tv];
    await s.storage.put('created', Date.now());
    await s.storage.put('tokenHash', Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token)))));
    s.acceptWebSocket = vi.fn();
    const request = new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=tv', {headers});
    const NativeResponse = globalThis.Response;
    vi.stubGlobal('WebSocketPair', class { constructor() { this[0] = socket(); this[1] = socket(); } });
    vi.stubGlobal('Response', class { constructor(_body, init) { this.status = init.status; } });
    try {
      const response = await new Room(s, admission).fetch(request);
      expect(response.status).toBe(101); expect(tv.close).toHaveBeenCalledWith(1008, 'Replaced');
    } finally { vi.stubGlobal('Response', NativeResponse); vi.unstubAllGlobals(); }
  });
  it('rejects a room id without the token and rejects a forged token', async () => {
    const s = state(); await s.storage.put('created', Date.now());
    await s.storage.put('tokenHash', Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token)))));
    const room = new Room(s, admission);
    expect((await room.fetch(new Request('https://relay.example/room/id?role=phone'))).status).toBe(403);
    expect((await room.fetch(new Request('https://relay.example/room/id?role=phone', { headers: { 'Sec-WebSocket-Protocol': 'tarsio.' + 'B'.repeat(43) } }))).status).toBe(403);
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
    await s.storage.put('created', Date.now() - ROOM_TTL - 1);
    await new Room(s).alarm();
    expect(a.close).toHaveBeenCalledWith(1008, 'Expired');
    expect(s.storage.deleteAll).toHaveBeenCalled();
  });
  it('lets the TV revoke both sockets and rejects a phone revocation', async () => {
    const s = state(), tv = socket(), phone = socket(); tv.role = 'tv'; phone.role = 'phone'; s.sockets = [tv, phone];
    const room = new Room(s);
    await s.storage.put('tokenHash', Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token)))));
    await s.storage.put('revokeHash', await revocationHash(revokeSecret));
    await room.webSocketMessage(phone, 'revoke:' + revokeSecret);
    expect(tv.close).not.toHaveBeenCalled();
    await room.webSocketMessage(tv, 'revoke:' + revokeSecret);
    expect(tv.close).toHaveBeenCalledWith(1008, 'Revoked');
    expect(phone.close).toHaveBeenCalledWith(1008, 'Revoked');
    expect(s.storage.deleteAll).toHaveBeenCalled();
  });
  it('does not revoke a room for a TV with a wrong token', async () => {
    const s = state(), tv = socket(), phone = socket(); tv.role = 'tv'; phone.role = 'phone'; s.sockets = [tv, phone];
    await s.storage.put('tokenHash', Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token)))));
    await s.storage.put('revokeHash', await revocationHash(revokeSecret));
    await new Room(s).webSocketMessage(tv, 'revoke:tv.' + 'B'.repeat(43));
    expect(tv.close).toHaveBeenCalledWith(1008, 'Forbidden');
    expect(phone.close).not.toHaveBeenCalled(); expect(s.storage.deleteAll).not.toHaveBeenCalled();
  });
  it('rejects other browser origins before accessing a room', async () => {
    const res = await worker.fetch(new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=phone', { headers: { Origin: 'https://evil.example', Upgrade: 'websocket' } }), {});
    expect(res.status).toBe(403);
  });
  it('permits an opaque packaged TV origin but not an opaque phone origin', async () => {
    const env = { CONNECTION_LIMIT: {limit: async () => ({success: true})}, ROOMS: { idFromName: name => name, get: () => ({ fetch: () => new Response('ok') }) } };
    const request = role => new Request(`https://relay.example/room/abcdefghijklmnopqrstuv?role=${role}`, { headers: { Origin: 'null', Upgrade: 'websocket' } });
    expect((await worker.fetch(request('tv'), env)).status).toBe(200);
    expect((await worker.fetch(request('phone'), env)).status).toBe(403);
  });
  it('permits the file:// origin that Tizen TVs send on WebSocket only for the TV role', async () => {
    const limit = { limit: async () => ({ success: true }) };
    const env = { CONNECTION_LIMIT: limit, CREATION_LIMIT: limit, ROOMS: { idFromName: x => x, get: () => ({ fetch: async () => new Response('room') }) } };
    const request = role => new Request(`https://relay.example/room/abcdefghijklmnopqrstuv?role=${role}`, { headers: { Origin: 'file://', Upgrade: 'websocket' } });
    expect((await worker.fetch(request('tv'), env)).status).toBe(200);
    expect((await worker.fetch(request('phone'), env)).status).toBe(403);
  });
  it('permits the thin Android WebView origin only for the TV role', async () => {
    const env = { CONNECTION_LIMIT: {limit: async () => ({success: true})}, ROOMS: { idFromName: name => name, get: () => ({ fetch: () => new Response('ok') }) } };
    const request = (role, origin) => new Request(`https://relay.example/room/abcdefghijklmnopqrstuv?role=${role}`, { headers: { Origin: origin, Upgrade: 'websocket' } });
    const shell = 'https://appassets.androidplatform.net';
    expect((await worker.fetch(request('tv', shell), env)).status).toBe(200);
    expect((await worker.fetch(request('phone', shell), env)).status).toBe(403);
    expect((await worker.fetch(request('tv', shell + ':8443'), env)).status).toBe(403);
    expect((await worker.fetch(request('tv', 'http://appassets.androidplatform.net'), env)).status).toBe(403);
  });
  it('permits the computer app origins only for the TV role', async () => {
    const env = { CONNECTION_LIMIT: {limit: async () => ({success: true})}, ROOMS: { idFromName: name => name, get: () => ({ fetch: () => new Response('ok') }) } };
    const request = (role, origin) => new Request(`https://relay.example/room/abcdefghijklmnopqrstuv?role=${role}`, { headers: { Origin: origin, Upgrade: 'websocket' } });
    for (const shell of ['http://tarsio.localhost', 'tarsio://localhost']) {
      expect((await worker.fetch(request('tv', shell), env)).status).toBe(200);
      expect((await worker.fetch(request('phone', shell), env)).status).toBe(403);
    }
    expect((await worker.fetch(request('tv', 'http://tarsio.localhost.evil.example'), env)).status).toBe(403);
  });
  it('enforces the per-IP binding and the global creation counter', async () => {
    const env = { CONNECTION_LIMIT: { limit: async () => ({ success: false }) } };
    const req = new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=phone', { headers: { Upgrade: 'websocket' } });
    expect((await worker.fetch(req, env)).status).toBe(429);
    const creation = { CONNECTION_LIMIT: {limit: async () => ({success: true})}, CREATION_LIMIT: {limit: async () => ({success: false})} };
    const createReq = new Request('https://relay.example/room/abcdefghijklmnopqrstuv?role=tv&create=1', {headers: {Upgrade: 'websocket'}});
    expect((await worker.fetch(createReq, creation)).status).toBe(429);
    let window;
    const gate = new Admission({ storage: { transaction: fn => fn({get: async () => window, put: async (_k, v) => { window = v; }}) } });
    for (let i = 0; i < 100; i++) expect((await gate.fetch()).status).toBe(200);
    expect((await gate.fetch()).status).toBe(429);
  });
});
