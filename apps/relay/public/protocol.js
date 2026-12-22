// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Protocol v1: HKDF-SHA256 and independently keyed AES-GCM sender sessions.
// A session gets 128 random bits; its monotonically increasing nonce cannot repeat.
const enc = new TextEncoder();
const dec = new TextDecoder('utf-8', { fatal: true });
const INFO = enc.encode('tarsio/relay/pair/v1');
const CHUNK = 40 * 1024;
const MAX_MESSAGE = 4 * 1024 * 1024;
const MAX_PARTS = Math.ceil(MAX_MESSAGE / CHUNK);

export function randomBytes(size) { return crypto.getRandomValues(new Uint8Array(size)); }
export function base64url(bytes) {
  let s = ''; for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}
export function unbase64url(value) {
  if (!/^[A-Za-z0-9_-]+$/.test(value)) throw new Error('Invalid encoding');
  const s = atob(value.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - value.length % 4) % 4));
  return Uint8Array.from(s, c => c.charCodeAt(0));
}
async function hkdf(secret, salt, info) {
  const key = await crypto.subtle.importKey('raw', secret, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await crypto.subtle.deriveBits({name: 'HKDF', hash: 'SHA-256', salt, info}, key, 256));
}
export async function derivePairSecret(seed) {
  if (seed.length !== 32) throw new Error('Invalid seed');
  return hkdf(seed, new Uint8Array(32), INFO);
}
export async function deriveEntryToken(secret) {
  if (secret.length !== 32) throw new Error('Invalid secret');
  return 'tarsio.' + base64url(await hkdf(secret, new Uint8Array(32), enc.encode('tarsio/relay/entry/v1')));
}
async function sessionKey(secret, session, role, usage) {
  const bits = await hkdf(secret, session, enc.encode('tarsio/relay/session/v1/' + role));
  return crypto.subtle.importKey('raw', bits, 'AES-GCM', false, [usage]);
}
function nonce(counter) { const n = new Uint8Array(12); new DataView(n.buffer).setUint32(8, counter); return n; }

export class SecureChannel {
  constructor(secret, role, options = {}) {
    if (secret.length !== 32 || !['tv', 'phone'].includes(role)) throw new Error('Invalid channel');
    this.secret = secret; this.role = role; this.session = randomBytes(16); this.counter = 0;
    this.lastSession = '';
    this.received = new Map(Object.entries(options.received || {})); this.onReceive = options.onReceive; this.pending = new Map();
  }
  async encrypt(value) {
    const bytes = enc.encode(JSON.stringify(value));
    if (bytes.length > MAX_MESSAGE) throw new Error('Message too large');
    const total = Math.max(1, Math.ceil(bytes.length / CHUNK));
    const id = base64url(randomBytes(16));
    const key = await sessionKey(this.secret, this.session, this.role, 'encrypt');
    const frames = [];
    for (let i = 0; i < total; i++) {
      if (this.counter >= 0xffffffff) throw new Error('Session exhausted');
      const count = ++this.counter;
      const header = new Uint8Array(22); header[0] = 1; header[1] = this.role === 'tv' ? 1 : 2;
      header.set(this.session, 2); new DataView(header.buffer).setUint32(18, count);
      const payload = enc.encode(JSON.stringify({ id, i, total, data: base64url(bytes.slice(i * CHUNK, (i + 1) * CHUNK)) }));
      const encrypted = new Uint8Array(await crypto.subtle.encrypt({name: 'AES-GCM', iv: nonce(count), additionalData: header}, key, payload));
      const frame = new Uint8Array(header.length + encrypted.length); frame.set(header); frame.set(encrypted, header.length); frames.push(frame.buffer);
    }
    return frames;
  }
  async decrypt(frame) {
    const bytes = new Uint8Array(frame);
    if (bytes.length < 38 || bytes.length > 65536 || bytes[0] !== 1 || bytes[1] !== (this.role === 'tv' ? 2 : 1)) throw new Error('Invalid frame');
    const header = bytes.slice(0, 22), session = header.slice(2, 18), counter = new DataView(header.buffer).getUint32(18);
    const sid = base64url(session), previous = this.received.get(sid) || 0;
    if (!counter || counter <= previous) throw new Error('Replay');
    const other = this.role === 'tv' ? 'phone' : 'tv';
    const key = await sessionKey(this.secret, session, other, 'decrypt');
    const plain = await crypto.subtle.decrypt({name: 'AES-GCM', iv: nonce(counter), additionalData: header}, key, bytes.slice(22));
    const part = JSON.parse(dec.decode(plain));
    if (typeof part.id !== 'string' || !/^[A-Za-z0-9_-]{22}$/.test(part.id) || !Number.isInteger(part.total) || part.total < 1 || part.total > MAX_PARTS || !Number.isInteger(part.i) || part.i < 0 || part.i >= part.total || typeof part.data !== 'string') throw new Error('Invalid part');
    const data = part.data ? unbase64url(part.data) : new Uint8Array();
    if (data.length > CHUNK) throw new Error('Invalid part size');
    if (!this.received.has(sid) && this.received.size >= 16384) this.received.delete(this.received.keys().next().value);
    this.received.set(sid, counter);
    const id = sid + ':' + part.id;
    for (const [key, value] of this.pending) if (Date.now() - value.at > 120000) this.pending.delete(key);
    let entry = this.pending.get(id);
    if (!entry) {
      if (this.pending.size >= 4) throw new Error('Too many messages');
      entry = { total: part.total, parts: [], size: 0, at: Date.now() }; this.pending.set(id, entry);
    }
    if (entry.total !== part.total || entry.parts[part.i]) throw new Error('Invalid part sequence');
    entry.parts[part.i] = data; entry.size += data.length;
    if (entry.size > MAX_MESSAGE) { this.pending.delete(id); throw new Error('Message too large'); }
    if (entry.parts.filter(Boolean).length !== entry.total) return null;
    const result = new Uint8Array(entry.size); let offset = 0;
    for (const p of entry.parts) { result.set(p, offset); offset += p.length; }
    const value = JSON.parse(dec.decode(result));
    if (this.onReceive) {
      const received = {};
      for (const [key, counter] of this.received) received[key] = counter;
      this.onReceive(received);
    }
    this.lastSession = sid;
    this.pending.delete(id); return value;
  }
}
