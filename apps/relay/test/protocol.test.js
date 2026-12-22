// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, it, expect } from 'vitest';
import { webcrypto } from 'node:crypto';
import { SecureChannel, derivePairSecret, randomBytes, base64url, unbase64url } from '../public/protocol.js';
if (!globalThis.crypto?.subtle) globalThis.crypto = webcrypto;

describe('secure protocol', () => {
  it('derives a persistent secret from the QR seed', async () => {
    const seed = randomBytes(32);
    expect(await derivePairSecret(seed)).toEqual(await derivePairSecret(unbase64url(base64url(seed))));
    expect(await derivePairSecret(seed)).not.toEqual(seed);
  });
  it('interoperates in both directions and never exposes plaintext in frames', async () => {
    const secret = await derivePairSecret(randomBytes(32));
    const tv = new SecureChannel(secret, 'tv'), phone = new SecureChannel(secret, 'phone');
    const msg = { type: 'source', url: 'https://private.example/password', text: 'x'.repeat(100000) };
    const frames = await phone.encrypt(msg);
    expect(frames.length).toBeGreaterThan(1);
    let output;
    for (const frame of frames) {
      expect(frame.byteLength).toBeLessThanOrEqual(65536);
      expect(Buffer.from(frame).includes(Buffer.from('private.example'))).toBe(false);
      output = await tv.decrypt(frame);
    }
    expect(output).toEqual(msg);
    const reply = (await tv.encrypt({ type: 'ok' }))[0];
    expect(await phone.decrypt(reply)).toEqual({ type: 'ok' });
    await expect(phone.decrypt(reply)).rejects.toThrow();
  });
  it('rejects tampered frames and another pairing secret', async () => {
    const a = new SecureChannel(await derivePairSecret(randomBytes(32)), 'phone');
    const b = new SecureChannel(await derivePairSecret(randomBytes(32)), 'tv');
    const frame = (await a.encrypt({ text: 'secret' }))[0];
    await expect(b.decrypt(frame)).rejects.toThrow();
    const other = new SecureChannel(a.secret, 'tv');
    const altered = frame.slice(0); new Uint8Array(altered)[30] ^= 1;
    await expect(other.decrypt(altered)).rejects.toThrow();
  });
  it('keeps replay protection across receiver restarts', async () => {
    const secret = await derivePairSecret(randomBytes(32));
    const phone = new SecureChannel(secret, 'phone');
    let saved = {};
    const tv = new SecureChannel(secret, 'tv', { onReceive: state => { saved = state; } });
    const frame = (await phone.encrypt({ type: 'key', key: 'ok' }))[0];
    await tv.decrypt(frame);
    await expect(new SecureChannel(secret, 'tv', { received: saved }).decrypt(frame)).rejects.toThrow('Replay');
  });
});
