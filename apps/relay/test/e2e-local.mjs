// Run with `wrangler dev --local --port 18987` already listening.
import { SecureChannel, derivePairSecret, randomBytes, base64url } from '../public/protocol.js';
const base = 'ws://127.0.0.1:18987/room/' + base64url(randomBytes(24));
const secret = await derivePairSecret(randomBytes(32));
const phone = new SecureChannel(secret, 'phone'), tv = new SecureChannel(secret, 'tv');
const receiver = new WebSocket(base + '?role=tv'), sender = new WebSocket(base + '?role=phone');
receiver.binaryType = 'arraybuffer';
const ready = socket => new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
const timer = setTimeout(() => { console.error('Timed out'); process.exit(1); }, 15000);
await Promise.all([ready(receiver), ready(sender)]);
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
receiver.close(); sender.close(); clearTimeout(timer);
