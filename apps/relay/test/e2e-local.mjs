// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Run with `wrangler dev --local --port 18987` already listening.
import { SecureChannel, derivePairSecret, deriveEntryToken, randomBytes, base64url } from '../public/protocol.js';
const base = 'ws://127.0.0.1:18987/room/' + base64url(randomBytes(24));
const secret = await derivePairSecret(randomBytes(32));
const phone = new SecureChannel(secret, 'phone'), tv = new SecureChannel(secret, 'tv');
const token = await deriveEntryToken(secret);
const revokeSecret = 'tv.' + base64url(randomBytes(32));
const revokeHash = 'tv.' + base64url(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(revokeSecret))));
const receiver = new WebSocket(base + '?role=tv&create=1', [token, revokeHash]);
receiver.binaryType = 'arraybuffer';
const ready = socket => new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
const timer = setTimeout(() => { console.error('Timed out'); process.exit(1); }, 15000);
await ready(receiver);
const sender = new WebSocket(base + '?role=phone', token);
await ready(sender);
const input = { type: 'source', value: 'private-credential-' + 'a'.repeat(100000) };
let count = 0;
const result = new Promise((resolve, reject) => {
  let queue = Promise.resolve();
  receiver.onmessage = event => {
    count++;
    queue = queue.then(async () => { const value = await tv.decrypt(event.data); if (value) resolve(value); }).catch(reject);
  };
});
for (const frame of await phone.encrypt(input)) sender.send(frame);
const output = await result;
if (JSON.stringify(output) !== JSON.stringify(input) || count < 2) throw Error('Incorrect relay result');
console.log(`Encrypted multipart relay completed in ${count} frames`);
// Remote control: a key from the phone reaches the TV, and the TV's acknowledgement reaches the phone.
const tvInbox = new Promise(resolve => { receiver.onmessage = async event => { const value = await tv.decrypt(event.data); if (value) resolve(value); }; });
for (const frame of await phone.encrypt({ type: 'key', key: 'play_pause', seq: 1, at: 0 })) sender.send(frame);
const key = await tvInbox;
if (key.type !== 'key' || key.key !== 'play_pause') throw Error('Key was not relayed');
sender.binaryType = 'arraybuffer';
const phoneInbox = new Promise(resolve => { sender.onmessage = async event => { const value = await phone.decrypt(event.data); if (value) resolve(value); }; });
for (const frame of await tv.encrypt({ type: 'ack', of: 'text', ok: true })) receiver.send(frame);
const ack = await phoneInbox;
if (ack.type !== 'ack' || ack.of !== 'text' || ack.ok !== true) throw Error('Acknowledgement was not relayed');
console.log('Key and acknowledgement relayed');
const closed = new Promise(resolve => { receiver.onclose = resolve; });
const replacement = new WebSocket(base + '?role=tv&create=1', [token, revokeHash]);
await ready(replacement);
const firstClose = await closed;
if (firstClose.reason !== 'Replaced') throw Error('Old TV was not replaced');
const phoneClosed = new Promise(resolve => { sender.onclose = resolve; });
replacement.send('revoke:' + revokeSecret);
const end = await phoneClosed;
if (end.reason !== 'Revoked') throw Error('Phone was not revoked');
replacement.close(); sender.close(); clearTimeout(timer);
