import { afterEach, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { SecureChannel, base64url, randomBytes, derivePairSecret, deriveEntryToken } from '../public/protocol.js';

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.resetModules(); });

async function load(language = 'en') {
  vi.stubGlobal('crypto', webcrypto);
  const seed = randomBytes(32), room = base64url(randomBytes(24));
  const page = new URL('https://relay.example/#room=' + room + '&key=' + base64url(seed));
  const elements = new Map(), keys = [], linked = [];
  const element = id => { if (!elements.has(id)) elements.set(id, { value: '', textContent: '', dataset: {}, setAttribute() {}, addEventListener(type, fn) { this[type] = fn; } }); return elements.get(id); };
  for (const key of ['up', 'ok', 'back', 'play_pause', 'ch_up']) keys.push({ dataset: { key }, addEventListener(type, fn) { this.click = fn; } });
  const saved = new Map(), sockets = [];
  class FakeSocket {
    static OPEN = 1;
    constructor(url, token) { this.url = String(url); this.token = token; this.readyState = 0; this.sent = []; sockets.push(this); }
    send(data) { this.sent.push(data); }
    close() { this.readyState = 3; }
  }
  const query = selector => selector === '[data-key]' ? keys : selector === '[data-needs-link]' ? linked : [];
  const documentStub = { hidden: false, documentElement: {}, getElementById: element, querySelectorAll: query, addEventListener() {} };
  vi.stubGlobal('navigator', { language });
  vi.stubGlobal('location', page);
  vi.stubGlobal('history', { replaceState: vi.fn() });
  vi.stubGlobal('document', documentStub);
  vi.stubGlobal('localStorage', { getItem: key => saved.get(key) || null, setItem: (key, value) => saved.set(key, value), removeItem: key => saved.delete(key) });
  vi.stubGlobal('WebSocket', FakeSocket);
  for (let i = 0; i < 3; i++) linked.push({ disabled: false });
  await import('../public/phone.js');
  await vi.waitFor(() => expect(sockets.length).toBe(1));
  return { seed, element, keys, sockets, linked, saved, tv: async () => new SecureChannel(await derivePairSecret(seed), 'tv') };
}
async function open(ctx) { ctx.sockets[0].readyState = 1; ctx.sockets[0].onopen(); await Promise.resolve(); }

it('removes the QR fragment, authenticates without putting the token in the URL and sends ciphertext', async () => {
  const ctx = await load();
  const { seed, element, sockets } = ctx;
  await open(ctx);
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

it('sends remote-control keys encrypted, only while connected', async () => {
  const ctx = await load();
  const up = ctx.keys[0];
  up.click();
  expect(ctx.element('status').textContent).toBe('Not connected');
  expect(ctx.sockets[0].sent).toHaveLength(0);
  expect(ctx.linked.every(el => el.disabled)).toBe(true);
  await open(ctx);
  expect(ctx.linked.every(el => !el.disabled)).toBe(true);
  for (const key of ctx.keys) key.click();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(5));
  const tv = await ctx.tv();
  const messages = [];
  for (const frame of ctx.sockets[0].sent) messages.push(await tv.decrypt(frame));
  expect(messages).toEqual(['up', 'ok', 'back', 'play_pause', 'ch_up'].map(key => ({ type: 'key', key })));
  for (const frame of ctx.sockets[0].sent) expect(Buffer.from(frame).includes(Buffer.from('play_pause'))).toBe(false);
});

it('drops keys beyond the per-minute budget instead of queueing stale commands', async () => {
  const ctx = await load();
  await open(ctx);
  for (let i = 0; i < 100; i++) ctx.keys[0].click();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(100));
  ctx.keys[1].click();
  expect(ctx.element('status').textContent).toBe('Too many commands; wait a moment.');
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(ctx.sockets[0].sent).toHaveLength(100);
});

it('shows the television acknowledgement of text and source in the page language', async () => {
  const ctx = await load('es');
  await open(ctx);
  const tv = await ctx.tv();
  const deliver = async message => { for (const frame of await tv.encrypt(message)) ctx.sockets[0].onmessage({ data: frame }); await new Promise(resolve => setTimeout(resolve, 20)); };
  await deliver({ type: 'ack', of: 'text', ok: true });
  expect(ctx.element('status').textContent).toBe('Texto enviado');
  await deliver({ type: 'ack', of: 'text', ok: false, reason: 'nofield' });
  expect(ctx.element('status').textContent).toContain('campo de texto');
  await deliver({ type: 'ack', of: 'source', ok: false, reason: 'blocked' });
  expect(ctx.element('status').textContent).toContain('perfil infantil');
  await deliver({ type: 'key', key: 'up' });
  expect(ctx.element('status').textContent).toContain('perfil infantil');
  expect(JSON.parse([...ctx.saved.values()][0]).received).toBeTruthy();
});

it('ignores a replayed television frame', async () => {
  const ctx = await load();
  await open(ctx);
  const tv = await ctx.tv();
  const [frame] = await tv.encrypt({ type: 'ack', of: 'text', ok: true });
  ctx.sockets[0].onmessage({ data: frame }); await new Promise(resolve => setTimeout(resolve, 20));
  expect(ctx.element('status').textContent).toBe('Text sent');
  ctx.element('status').textContent = '';
  ctx.sockets[0].onmessage({ data: frame }); await new Promise(resolve => setTimeout(resolve, 20));
  expect(ctx.element('status').textContent).toBe('');
});
