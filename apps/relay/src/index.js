// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

import { tmdb } from './tmdb.js';
import { backup, cleanupBackup } from './backup.js';
import page from '../public/index.html';
import phone from '../public/phone.js';
import protocol from '../public/protocol.js';
import { MAX_FRAME, MAX_PER_MINUTE, ROOM_TTL } from './limits.js';
// The room transports opaque binary frames; clients hold all keys and plaintext.
const security = {
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
  'Strict-Transport-Security': 'max-age=31536000',
  'Cache-Control': 'no-store'
};
// Packaged Tizen apps send `null` on fetch but `file://` on WebSocket (seen on Tizen 5.5 and 6.5 TVs).
// The computer app serves the TV page from `http://tarsio.localhost` (Windows) or `tarsio://localhost` (Linux, macOS).
const TV_ORIGINS = ['null', 'file://', 'https://appassets.androidplatform.net', 'http://tarsio.localhost', 'tarsio://localhost'];
const response = (body, status) => new Response(body, { status, headers: security });

export default {
  async scheduled(_event, env, ctx) { ctx.waitUntil(cleanupBackup(env)); },
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname.startsWith('/tmdb/')) return tmdb(request, env);
    if (url.pathname.startsWith('/backup/')) return backup(request, env);
    const assets = { '/': [page, 'text/html; charset=utf-8'], '/phone.js': [phone, 'text/javascript; charset=utf-8'], '/protocol.js': [protocol, 'text/javascript; charset=utf-8'] };
    if (request.method === 'GET' && assets[url.pathname]) {
      const [body, type] = assets[url.pathname];
      return new Response(body, { headers: { ...security, 'Content-Type': type } });
    }
    const match = /^\/room\/([A-Za-z0-9_-]{22,128})$/.exec(url.pathname);
    if (!match) return response('Not found', 404);
    const origin = request.headers.get('Origin');
    // Packaged Tizen apps use the opaque file:// origin and the thin Android WebView shell serves the app from its own
    // fixed https origin; phone browsers must be same-origin. These exceptions apply to the TV role only.
    if (origin && origin !== url.origin && !(TV_ORIGINS.includes(origin) && url.searchParams.get('role') === 'tv')) return response('Forbidden', 403);
    if (request.headers.get('Upgrade')?.toLowerCase() !== 'websocket') return response('Upgrade required', 426);
    if (!['tv', 'phone'].includes(url.searchParams.get('role'))) return response('Invalid role', 400);
    const ip = request.headers.get('CF-Connecting-IP') || 'unknown';
    if (!(await env.CONNECTION_LIMIT.limit({ key: ip })).success) return response('Rate limit', 429);
    if (url.searchParams.get('create') === '1' && !(await env.CREATION_LIMIT.limit({ key: ip })).success) return response('Rate limit', 429);
    return env.ROOMS.get(env.ROOMS.idFromName(match[1])).fetch(request);
  }
};

export class Room {
  constructor(state, env) {
    this.state = state;
    this.env = env;
    state.setWebSocketAutoResponse(new WebSocketRequestResponsePair('ping', 'pong'));
  }
  async fetch(request) {
    return this.state.blockConcurrencyWhile(() => this.accept(request));
  }
  async accept(request) {
    const role = new URL(request.url).searchParams.get('role');
    const protocols = (request.headers.get('Sec-WebSocket-Protocol') || '').split(',').map(x => x.trim());
    const token = protocols[0];
    if (!/^tarsio\.[A-Za-z0-9_-]{43}$/.test(token)) return response('Forbidden', 403);
    const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token)));
    if (await this.state.storage.get('closed')) return response('Expired', 410);
    const created = await this.state.storage.get('created');
    if (created && Date.now() - created >= ROOM_TTL) {
      for (const socket of this.state.getWebSockets()) socket.close(1008, 'Expired');
      await this.state.storage.deleteAll();
      await this.state.storage.put('closed', true);
      return response('Expired', 410);
    }
    const stored = await this.state.storage.get('tokenHash');
    if (!stored) {
      if (role !== 'tv' || new URL(request.url).searchParams.get('create') !== '1') return response('Forbidden', 403);
      const revokeHash = protocols[1];
      if (!/^tv\.[A-Za-z0-9_-]{43}$/.test(revokeHash || '')) return response('Forbidden', 403);
      const admission = this.env.ADMISSION.get(this.env.ADMISSION.idFromName('global'));
      if (!(await admission.fetch('https://internal/')).ok) return response('Rate limit', 429);
      await this.state.storage.put('tokenHash', Array.from(hash));
      await this.state.storage.put('revokeHash', revokeHash);
      await this.state.storage.put('created', Date.now());
      await this.state.storage.setAlarm(Date.now() + ROOM_TTL);
    } else if (!equalHash(hash, stored)) return response('Forbidden', 403);
    for (const old of this.state.getWebSockets(role)) old.close(1008, 'Replaced');
    const pair = new WebSocketPair();
    const client = pair[0], server = pair[1];
    this.state.acceptWebSocket(server, [role]);
    server.serializeAttachment({ start: Date.now(), count: 0 });
    return new Response(null, { status: 101, webSocket: client, headers: { 'Sec-WebSocket-Protocol': token } });
  }
  async webSocketMessage(socket, message) {
    if (typeof message === 'string' && message.startsWith('revoke:') && this.state.getTags(socket).includes('tv')) {
      const secret = message.slice(7);
      if (!/^tv\.[A-Za-z0-9_-]{43}$/.test(secret)) { socket.close(1008, 'Forbidden'); return; }
      const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(secret)));
      const encoded = 'tv.' + btoa(String.fromCharCode(...digest)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
      const stored = await this.state.storage.get('revokeHash');
      const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(encoded)));
      const expected = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(stored || '')));
      if (!stored || !equalHash(hash, expected)) { socket.close(1008, 'Forbidden'); return; }
      for (const peer of this.state.getWebSockets()) peer.close(1008, 'Revoked');
      await this.state.storage.deleteAll();
      await this.state.storage.put('closed', true);
      return;
    }
    if (!(message instanceof ArrayBuffer) || message.byteLength > MAX_FRAME || !message.byteLength) {
      socket.close(1009, 'Invalid frame');
      return;
    }
    const now = Date.now();
    let rate = socket.deserializeAttachment() || { start: now, count: 0 };
    if (now - rate.start >= 60000) rate = { start: now, count: 0 };
    if (++rate.count > MAX_PER_MINUTE) { socket.close(1008, 'Rate limit'); return; }
    socket.serializeAttachment(rate);
    for (const peer of this.state.getWebSockets()) if (peer !== socket && (typeof peer.readyState !== 'number' || peer.readyState === 1)) {
      try { peer.send(message); } catch { /* a concurrent disconnect is not a failed sender */ }
    }
  }
  webSocketClose(socket) { socket.close(); }
  webSocketError(socket) { socket.close(1011, 'Socket error'); }
  async alarm() {
    const created = await this.state.storage.get('created');
    if (!created) return;
    const expiry = created + ROOM_TTL;
    if (Date.now() < expiry) { await this.state.storage.setAlarm(expiry); return; }
    for (const socket of this.state.getWebSockets()) socket.close(1008, 'Expired');
    await this.state.storage.deleteAll();
    await this.state.storage.put('closed', true);
  }
}

function equalHash(a, b) {
  let difference = a.length ^ b.length;
  for (let i = 0; i < 32; i++) difference |= (a[i] || 0) ^ (b[i] || 0);
  return difference === 0;
}

// One globally serialized counter; the per-IP bindings are independently scoped per location.
export class Admission {
  constructor(state) { this.state = state; }
  async fetch() {
    const allowed = await this.state.storage.transaction(async txn => {
      const minute = Math.floor(Date.now() / 60000);
      const previous = await txn.get('window');
      const count = previous?.minute === minute ? previous.count : 0;
      if (count >= 100) return false;
      await txn.put('window', { minute, count: count + 1 });
      return true;
    });
    return response('', allowed ? 200 : 429);
  }
}
