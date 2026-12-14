import page from '../public/index.html';
import phone from '../public/phone.js';
import protocol from '../public/protocol.js';
// The room transports opaque binary frames; clients hold all keys and plaintext.
export const MAX_FRAME = 64 * 1024;
export const MAX_PER_MINUTE = 120;
export const ROOM_TTL = 90 * 24 * 60 * 60 * 1000;
const security = {
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self' wss: ws:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
  'Cache-Control': 'no-store'
};
const response = (body, status) => new Response(body, { status, headers: security });

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const assets = { '/': [page, 'text/html; charset=utf-8'], '/phone.js': [phone, 'text/javascript; charset=utf-8'], '/protocol.js': [protocol, 'text/javascript; charset=utf-8'] };
    if (request.method === 'GET' && assets[url.pathname]) {
      const [body, type] = assets[url.pathname];
      return new Response(body, { headers: { ...security, 'Content-Type': type } });
    }
    const match = /^\/room\/([A-Za-z0-9_-]{22,128})$/.exec(url.pathname);
    if (!match) return response('Not found', 404);
    const origin = request.headers.get('Origin');
    // Packaged Tizen apps use the opaque file:// origin; phone browsers must be same-origin.
    if (origin && origin !== url.origin && !(origin === 'null' && url.searchParams.get('role') === 'tv')) return response('Forbidden', 403);
    if (request.headers.get('Upgrade')?.toLowerCase() !== 'websocket') return response('Upgrade required', 426);
    if (!['tv', 'phone'].includes(url.searchParams.get('role'))) return response('Invalid role', 400);
    return env.ROOMS.get(env.ROOMS.idFromName(match[1])).fetch(request);
  }
};

export class Room {
  constructor(state) {
    this.state = state;
    state.setWebSocketAutoResponse(new WebSocketRequestResponsePair('ping', 'pong'));
  }
  async fetch(request) {
    const role = new URL(request.url).searchParams.get('role');
    const last = await this.state.storage.get('last');
    if (last && Date.now() - last >= ROOM_TTL) {
      for (const socket of this.state.getWebSockets()) socket.close(1008, 'Expired');
      await this.state.storage.deleteAll();
    }
    if (this.state.getWebSockets(role).length) return response('Role occupied', 409);
    const pair = new WebSocketPair();
    const client = pair[0], server = pair[1];
    this.state.acceptWebSocket(server, [role]);
    server.serializeAttachment({ start: Date.now(), count: 0 });
    await this.touch();
    return new Response(null, { status: 101, webSocket: client });
  }
  async touch() {
    const now = Date.now();
    await this.state.storage.put('last', now);
    await this.state.storage.setAlarm(now + ROOM_TTL);
  }
  async webSocketMessage(socket, message) {
    if (message === 'revoke' && this.state.getTags(socket).includes('tv')) {
      for (const peer of this.state.getWebSockets()) peer.close(1008, 'Revoked');
      await this.state.storage.deleteAll();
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
    for (const peer of this.state.getWebSockets()) if (peer !== socket) peer.send(message);
    await this.touch();
  }
  webSocketClose(socket) { socket.close(); }
  webSocketError(socket) { socket.close(1011, 'Socket error'); }
  async alarm() {
    const last = await this.state.storage.get('last');
    if (!last) return;
    const expiry = last + ROOM_TTL;
    if (Date.now() < expiry) { await this.state.storage.setAlarm(expiry); return; }
    for (const socket of this.state.getWebSockets()) socket.close(1008, 'Expired');
    await this.state.storage.deleteAll();
  }
}
