import { afterEach, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { base64url, randomBytes, derivePairSecret, deriveEntryToken } from '../public/protocol.js';

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.resetModules(); });
it('removes the QR fragment, authenticates without putting the token in the URL and sends ciphertext', async () => {
  vi.stubGlobal('crypto', webcrypto);
  const seed = randomBytes(32), room = base64url(randomBytes(24));
  const page = new URL('https://relay.example/#room=' + room + '&key=' + base64url(seed));
  const elements = new Map();
  const element = id => { if (!elements.has(id)) elements.set(id, { value: '', textContent: '', dataset: {}, setAttribute() {}, addEventListener() {} }); return elements.get(id); };
  const saved = new Map(), sockets = [];
  class FakeSocket {
    static OPEN = 1;
    constructor(url, token) { this.url = String(url); this.token = token; this.readyState = 1; this.sent = []; sockets.push(this); }
    send(data) { this.sent.push(data); }
    close() { this.readyState = 3; }
  }
  vi.stubGlobal('navigator', { language: 'en' });
  vi.stubGlobal('location', page);
  vi.stubGlobal('history', { replaceState: vi.fn() });
  vi.stubGlobal('document', { hidden: false, documentElement: {}, getElementById: element, querySelector: () => element('direction'), querySelectorAll: () => [], addEventListener() {} });
  vi.stubGlobal('localStorage', { getItem: key => saved.get(key) || null, setItem: (key, value) => saved.set(key, value), removeItem: key => saved.delete(key) });
  vi.stubGlobal('WebSocket', FakeSocket);
  await import('../public/phone.js');
  await vi.waitFor(() => expect(sockets.length).toBe(1));
  expect(history.replaceState).toHaveBeenCalledWith(null, '', '/');
  expect(sockets[0].token).toBe(await deriveEntryToken(await derivePairSecret(seed)));
  expect(sockets[0].url).not.toContain(sockets[0].token);
  element('m3u').value = '#EXTM3U\n#EXTINF:-1,Test'; element('sendM3u').onclick();
  expect(element('status').textContent).toBe('Enter an M3U URL');
  expect(sockets[0].sent).toHaveLength(0);
  element('text').value = 'sensitive text'; element('sendText').onclick();
  await vi.waitFor(() => expect(sockets[0].sent.length).toBe(1));
  expect(Buffer.from(sockets[0].sent[0]).includes(Buffer.from('sensitive text'))).toBe(false);
});
