// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { SecureChannel, base64url, randomBytes, derivePairSecret, deriveEntryToken } from '../public/protocol.js';

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.resetModules(); });

async function load(language = 'en', { languages, choice, upload = false, hash = true, stored } = {}) {
  vi.stubGlobal('crypto', webcrypto);
  const seed = randomBytes(32), room = base64url(randomBytes(24));
  const page = new URL('https://relay.example/' + (hash ? '#room=' + room + '&key=' + base64url(seed) + (upload ? '&file=1' : '') : ''));
  const elements = new Map(), keys = [], linked = [];
  const element = id => { if (!elements.has(id)) elements.set(id, { value: '', textContent: '', dataset: {}, setAttribute() {}, addEventListener(type, fn) { this[type] = fn; } }); return elements.get(id); };
  for (const key of ['up', 'ok', 'back', 'play_pause', 'ch_up']) keys.push({ dataset: { key }, addEventListener(type, fn) { this[type] = fn; } });
  const saved = new Map(), sockets = [];
  class FakeSocket {
    static OPEN = 1;
    constructor(url, token) { this.url = String(url); this.token = token; this.readyState = 0; this.sent = []; sockets.push(this); }
    send(data) { this.sent.push(data); }
    close() { this.readyState = 3; }
  }
  const query = selector => selector === '[data-key]' ? keys : selector === '[data-needs-link]' ? linked : [];
  const documentStub = { hidden: false, documentElement: {}, getElementById: element, querySelectorAll: query, addEventListener() {} };
  vi.stubGlobal('navigator', { language, languages });
  if (choice) saved.set('tarsio.lang.choice', choice);
  if (stored) saved.set('tarsio.relay.pair.v1', stored);
  vi.stubGlobal('location', page);
  vi.stubGlobal('history', { replaceState: vi.fn() });
  vi.stubGlobal('document', documentStub);
  vi.stubGlobal('localStorage', { getItem: key => saved.get(key) || null, setItem: (key, value) => saved.set(key, value), removeItem: key => saved.delete(key) });
  vi.stubGlobal('WebSocket', FakeSocket);
  for (let i = 0; i < 3; i++) linked.push({ disabled: false });
  await import('../public/phone.js');
  if (hash) await vi.waitFor(() => expect(sockets.length).toBe(1));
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
  expect(messages.map(m => ({ type: m.type, key: m.key, seq: m.seq }))).toEqual(['up', 'ok', 'back', 'play_pause', 'ch_up'].map((key, i) => ({ type: 'key', key, seq: i + 1 })));
  for (const m of messages) expect(typeof m.at === 'number' && m.at >= 0).toBe(true);
  for (const frame of ctx.sockets[0].sent) expect(Buffer.from(frame).includes(Buffer.from('play_pause'))).toBe(false);
});

it('replaces pending text so only the latest value is sent when the queue is busy', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('text').value = 'primeiro'; ctx.element('sendText').onclick();
  ctx.element('text').value = 'segundo'; ctx.element('sendText').onclick();
  ctx.element('text').value = 'terceiro'; ctx.element('sendText').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(ctx.sockets[0].sent).toHaveLength(1);
  const tv = await ctx.tv();
  expect(await tv.decrypt(ctx.sockets[0].sent[0])).toEqual({ type: 'text', text: 'terceiro' });
});

it('resets key sequence and relative timestamp on reconnect and ignores Date jumps', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  let mono = 10_000, wall = 1_700_000_000_000;
  vi.spyOn(performance, 'now').mockImplementation(() => mono);
  vi.spyOn(Date, 'now').mockImplementation(() => wall);
  const ctx = await load();
  await open(ctx);
  mono = 15_000; wall += 600_000;
  ctx.keys[0].click();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  const tv = await ctx.tv();
  expect(await tv.decrypt(ctx.sockets[0].sent[0])).toEqual({ type: 'key', key: 'up', seq: 1, at: 5000 });
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  vi.advanceTimersByTime(1000);
  await vi.waitFor(() => expect(ctx.sockets.length).toBe(2));
  mono = 30_000;
  ctx.sockets[1].readyState = 1;
  ctx.sockets[1].onopen();
  mono = 30_250; wall -= 300_000;
  ctx.keys[1].click();
  await vi.waitFor(() => expect(ctx.sockets[1].sent.length).toBe(1));
  expect(await tv.decrypt(ctx.sockets[1].sent[0])).toEqual({ type: 'key', key: 'ok', seq: 1, at: 250 });
});

it('does not lose pending text queued on a new connection when an older task finishes after reconnect', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const ctx = await load();
  await open(ctx);
  const origEncrypt = webcrypto.subtle.encrypt.bind(webcrypto.subtle);
  let releaseFirst;
  const gate = new Promise(resolve => { releaseFirst = resolve; });
  let first = true;
  vi.spyOn(webcrypto.subtle, 'encrypt').mockImplementation(async (...args) => {
    if (first) { first = false; await gate; }
    return origEncrypt(...args);
  });
  ctx.element('m3u').value = 'https://example.test/a.m3u'; ctx.element('sendM3u').onclick();
  await Promise.resolve();
  ctx.element('text').value = 'old'; ctx.element('sendText').onclick();
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  vi.advanceTimersByTime(1000);
  await vi.waitFor(() => expect(ctx.sockets.length).toBe(2));
  ctx.sockets[1].readyState = 1;
  ctx.sockets[1].onopen();
  ctx.element('text').value = 'new'; ctx.element('sendText').onclick();
  releaseFirst();
  await vi.waitFor(() => expect(ctx.sockets[1].sent.length).toBe(1));
  const tv = await ctx.tv();
  expect(await tv.decrypt(ctx.sockets[1].sent[0])).toEqual({ type: 'text', text: 'new' });
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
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

it('sends encrypted account create/login credentials and renders TV ack', async () => {
  const ctx = await load('pt');
  await open(ctx);
  ctx.element('accOp').value = 'create';
  ctx.element('accUser').value = 'maria';
  ctx.element('accPass').value = 'sol chuva ponte rio';
  ctx.element('accDevice').value = 'Sala';
  ctx.element('sendAccount').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  const tv = await ctx.tv();
  const payload = await tv.decrypt(ctx.sockets[0].sent[0]);
  expect(payload).toEqual({
    type: 'account',
    op: 'create',
    username: 'maria',
    password: 'sol chuva ponte rio',
    deviceName: 'Sala',
  });
  for (const frame of await tv.encrypt({ type: 'ack', of: 'account', ok: true })) {
    ctx.sockets[0].onmessage({ data: frame });
  }
  await vi.waitFor(() => expect(ctx.element('status').textContent).toContain('Credenciais enviadas'));
});

it('picks the saved language, then the browser list, then English, and repaints on change', async () => {
  expect((await load('de-DE', { hash: false })).element('status').textContent).toBe('Scan the QR on the TV to pair.');
  vi.resetModules();
  expect((await load('fr', { hash: false, languages: ['fr-FR', 'es-AR'] })).element('status').textContent).toContain('Escanea el QR');
  vi.resetModules();
  const ctx = await load('es-ES', { hash: false, choice: 'pt' });
  expect(document.documentElement.lang).toBe('pt-BR');
  expect(ctx.element('status').textContent).toBe('Leia o QR na TV para parear.');
  ctx.element('lang').value = 'en'; ctx.element('lang').onchange();
  expect(ctx.element('status').textContent).toBe('Scan the QR on the TV to pair.');
  expect(ctx.saved.get('tarsio.lang.choice')).toBe('en');
});

it('shows how to pair instead of dead controls, and says when the QR expired', async () => {
  const none = await load('en', { hash: false });
  expect(none.element('controls').hidden).toBe(true);
  expect(none.element('nopair').hidden).toBe(false);
  vi.resetModules();
  const ctx = await load();
  await open(ctx);
  expect(ctx.element('controls').hidden).toBe(false);
  ctx.sockets[0].onclose({ code: 1008, reason: 'Expired' });
  expect(ctx.element('status').textContent).toBe('This pairing expired or was ended.');
  expect(ctx.element('help').textContent).toContain('open the QR again');
  expect(ctx.element('controls').hidden).toBe(true);
});

it('asks for complete Xtream data before sending', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('url').value = 'http://vod.invalid';
  ctx.element('sendXtream').onclick();
  expect(ctx.element('status').textContent).toBe('Enter address, username and password.');
  expect(ctx.sockets[0].sent).toHaveLength(0);
});

it('sends a chosen playlist file as the same encrypted m3u message, and waits for the TV', async () => {
  const ctx = await load('en', { upload: true });
  await open(ctx);
  const file = text => ({ size: text.length, text: async () => text });
  ctx.element('file').files = [file('<html>')];
  await ctx.element('sendFile').onclick();
  expect(ctx.element('status').textContent).toBe('This file is not an M3U playlist.');
  ctx.element('file').files = [{ size: 4 * 1024 * 1024, text: async () => '#EXTM3U' }];
  await ctx.element('sendFile').onclick();
  expect(ctx.element('status').textContent).toContain('too large');
  ctx.element('file').files = [file('\uFEFF#EXTM3U\n#EXTINF:-1,Test\nhttp://a.invalid/1')];
  await ctx.element('sendFile').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  expect(ctx.element('help').textContent).toContain('Waiting for the TV');
  const tv = await ctx.tv();
  expect(await tv.decrypt(ctx.sockets[0].sent[0])).toEqual({ type: 'source', kind: 'm3u', value: '#EXTM3U\n#EXTINF:-1,Test\nhttp://a.invalid/1' });
  for (const frame of await tv.encrypt({ type: 'ack', of: 'source', ok: true })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(ctx.element('status').textContent).toBe('The TV got it: playlist added'));
  expect(ctx.element('help').textContent).toBe('');
});

it('tells the person when the TV does not answer', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const ctx = await load();
  await open(ctx);
  ctx.element('m3u').value = 'https://tv.invalid/a.m3u';
  ctx.element('sendM3u').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  await vi.advanceTimersByTimeAsync(14000);
  expect(ctx.element('help').textContent).toContain('Waiting for the TV');
  await vi.advanceTimersByTimeAsync(1000);
  expect(ctx.element('help').textContent).toContain('has not answered');
});

it('counts the answer deadline from the last frame, not from the tap', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const ctx = await load();
  await open(ctx);
  const origEncrypt = webcrypto.subtle.encrypt.bind(webcrypto.subtle);
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  vi.spyOn(webcrypto.subtle, 'encrypt').mockImplementation(async (...args) => { await gate; return origEncrypt(...args); });
  ctx.element('m3u').value = 'https://tv.invalid/a.m3u';
  ctx.element('sendM3u').onclick();
  await vi.advanceTimersByTimeAsync(25000);
  expect(ctx.element('help').textContent).toContain('Waiting for the TV');
  release();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.filter(frame => typeof frame !== 'string').length).toBe(1));
  await vi.advanceTimersByTimeAsync(15000);
  expect(ctx.element('help').textContent).toContain('has not answered');
});

it('says it does not know whether the TV got it when the connection drops before the answer', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const ctx = await load();
  await open(ctx);
  ctx.element('m3u').value = 'https://tv.invalid/a.m3u';
  ctx.element('sendM3u').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  expect(ctx.element('help').textContent).toContain('check on the TV');
  await vi.advanceTimersByTimeAsync(1000);
  await vi.waitFor(() => expect(ctx.sockets.length).toBe(2));
  ctx.sockets[1].readyState = 1;
  ctx.sockets[1].onopen();
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
  expect(ctx.element('help').textContent).toContain('check on the TV');
});

it('clears the account password once the TV got it', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('accUser').value = 'maria';
  ctx.element('accPass').value = 'sol chuva ponte rio';
  ctx.element('accOp').value = 'login';
  ctx.element('sendAccount').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  const tv = await ctx.tv();
  for (const frame of await tv.encrypt({ type: 'ack', of: 'account', ok: true })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(ctx.element('accPass').value).toBe(''));
});

it('opens on the playlist view and keeps the remote first after a playlist was accepted', async () => {
  const ctx = await load();
  await open(ctx);
  expect(ctx.element('listPane').hidden).toBe(false);
  expect(ctx.element('remotePane').hidden).toBe(true);
  expect(ctx.element('views').hidden).toBe(false);
  ctx.element('viewRemote').onclick();
  expect(ctx.element('remotePane').hidden).toBe(false);
  expect(ctx.element('listPane').hidden).toBe(true);
  const tv = await ctx.tv();
  for (const frame of await tv.encrypt({ type: 'ack', of: 'source', ok: true })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(JSON.parse(ctx.saved.get('tarsio.relay.pair.v1')).listSent).toBe(true));
  const stored = ctx.saved.get('tarsio.relay.pair.v1');
  vi.resetModules();
  const again = await load('en', { hash: false, stored });
  await vi.waitFor(() => expect(again.sockets.length).toBe(1));
  expect(again.element('remotePane').hidden).toBe(false);
  expect(again.element('listPane').hidden).toBe(true);
});

it('reopens on the view last picked for this pairing, over the playlist history', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('viewRemote').onclick();
  const reopen = async stored => {
    vi.resetModules();
    const again = await load('en', { hash: false, stored });
    await vi.waitFor(() => expect(again.sockets.length).toBe(1));
    return again;
  };
  const again = await reopen(ctx.saved.get('tarsio.relay.pair.v1'));
  expect(again.element('remotePane').hidden).toBe(false);
  again.element('viewList').onclick();
  const stored = JSON.parse(again.saved.get('tarsio.relay.pair.v1'));
  const third = await reopen(JSON.stringify({ ...stored, listSent: true }));
  expect(third.element('listPane').hidden).toBe(false);
  third.element('forget').onclick();
  expect(third.saved.has('tarsio.relay.pair.v1')).toBe(true);
  third.element('forgetYes').onclick();
  expect(third.saved.has('tarsio.relay.pair.v1')).toBe(false);
  // A new QR starts a new pairing: no view carries over.
  vi.resetModules();
  const fresh = await load();
  expect(JSON.parse(fresh.saved.get('tarsio.relay.pair.v1')).view).toBeUndefined();
});

it('names the view switcher in the three languages', () => {
  const page = readFileSync(new URL('../public/index.html', import.meta.url), 'utf8');
  const script = readFileSync(new URL('../public/phone.js', import.meta.url), 'utf8');
  expect(page).toContain('id="views" role="group" data-i18n-label="viewsLabel"');
  expect(script.match(/viewsLabel: '[^']+'/g)).toHaveLength(3);
});

it('asks before forgetting the TV', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('forget').onclick();
  expect(ctx.element('forgetBox').hidden).toBe(false);
  ctx.element('forgetNo').onclick();
  expect(ctx.element('forgetBox').hidden).toBe(true);
  expect(ctx.saved.has('tarsio.relay.pair.v1')).toBe(true);
});

it('repeats a held arrow every 600 ms until it is released, and vibrates', async () => {
  const ctx = await load();
  const vibrate = vi.fn();
  navigator.vibrate = vibrate;
  await open(ctx);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const [up, ok] = ctx.keys;
  expect(ok.pointerdown).toBeUndefined();
  up.pointerdown();
  vi.advanceTimersByTime(399);
  expect(vibrate).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  vi.advanceTimersByTime(599);
  expect(vibrate).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(1);
  expect(vibrate).toHaveBeenCalledTimes(2);
  up.pointerup();
  up.click({ detail: 1 });
  vi.advanceTimersByTime(3000);
  expect(vibrate).toHaveBeenCalledTimes(2);
  up.click({ detail: 1 });
  expect(vibrate).toHaveBeenCalledTimes(3);
  up.pointerdown();
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  vi.advanceTimersByTime(3000);
  expect(vibrate).toHaveBeenCalledTimes(3);
});

it('labels Back and places it right under the arrows, with a round OK', () => {
  const page = readFileSync(new URL('../public/index.html', import.meta.url), 'utf8');
  expect(page).toMatch(/<\/div>\n<button class="back" data-key="back"[^\n]*<span data-i18n="back"><\/span><\/button>\n<div class="keys">/);
  expect(page).toContain('justify-self:center;width:80px;height:80px');
});

it('holds the send button until the TV answers, then offers the remote', async () => {
  const ctx = await load();
  await open(ctx);
  ctx.element('sent').hidden = true;
  const button = ctx.element('sendM3u');
  button.id = 'sendM3u';
  ctx.element('m3u').value = 'https://example.invalid/list.m3u';
  button.onclick();
  expect(button.disabled).toBe(true);
  expect(button.textContent).toBe('Sending…');
  const tv = await ctx.tv();
  for (const frame of await tv.encrypt({ type: 'ack', of: 'source', ok: true })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(button.disabled).toBe(false));
  expect(button.textContent).toBe('Send playlist');
  expect(ctx.element('sent').hidden).toBe(false);
  ctx.element('goRemote').onclick();
  expect(ctx.element('remotePane').hidden).toBe(false);
});

it('gives the send button back after 15 seconds or when the link drops', async () => {
  const ctx = await load();
  await open(ctx);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const button = ctx.element('sendM3u');
  button.id = 'sendM3u';
  ctx.element('m3u').value = 'https://example.invalid/list.m3u';
  button.onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  vi.advanceTimersByTime(15000);
  expect(button.disabled).toBe(false);
  button.onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(2));
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  expect(button.textContent).toBe('Send playlist');
});

it('tells how to get past a refusal and returns to the connected card after six seconds', async () => {
  const ctx = await load();
  await open(ctx);
  const tv = await ctx.tv();
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  for (const frame of await tv.encrypt({ type: 'ack', of: 'source', ok: false, reason: 'blocked' })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(ctx.element('status').textContent).toContain('adult profile'));
  vi.advanceTimersByTime(6000);
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
  expect(ctx.element('help').textContent).toContain('adult profile');
});

it('uses the menu names shown by the TV to explain pairing', () => {
  const script = readFileSync(new URL('../public/phone.js', import.meta.url), 'utf8');
  const tv = readFileSync(new URL('../../tizen_web/src/ui/strings.ts', import.meta.url), 'utf8');
  for (const key of ['relay.title', 'relay.pair']) {
    const [, pt, en, es] = tv.match(new RegExp(`'${key.replace('.', '\\.')}': \\['([^']+)', '([^']+)', '([^']+)'\\]`));
    for (const name of [pt, en, es]) expect(script).toContain(name);
  }
});

it('words the password rule without symbols', () => {
  const script = readFileSync(new URL('../public/phone.js', import.meta.url), 'utf8');
  expect(script.match(/'account\.weak': '[^']*12 [^']*4 [^']*'/g)).toHaveLength(3);
});

it('shows the chosen file name under its own button', async () => {
  const ctx = await load('en', { upload: true });
  expect(ctx.element('fileName').textContent).toBe('No file chosen');
  ctx.element('file').files = [{ name: 'channels.m3u' }];
  ctx.element('file').onchange();
  expect(ctx.element('fileName').textContent).toBe('channels.m3u');
});

it('drops the previous result from the card while the next one is pending', async () => {
  const ctx = await load();
  await open(ctx);
  const tv = await ctx.tv();
  ctx.element('text').value = 'um'; ctx.element('sendText').onclick();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  for (const frame of await tv.encrypt({ type: 'ack', of: 'text', ok: true })) ctx.sockets[0].onmessage({ data: frame });
  await vi.waitFor(() => expect(ctx.element('status').textContent).toBe('Text sent'));
  ctx.element('text').value = 'dois'; ctx.element('sendText').onclick();
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
  expect(ctx.element('help').textContent).toContain('Waiting for the TV');
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(2));
});

const SENDS = ['sendM3u', 'sendXtream', 'sendFile', 'sendAccount'];
const answer = async (ctx, tv, message) => {
  for (const frame of await tv.encrypt(message)) ctx.sockets[0].onmessage({ data: frame });
  await new Promise(resolve => setTimeout(resolve, 20));
};

it('allows one playlist or account send at a time, locked before the file is read', async () => {
  const ctx = await load('en', { upload: true });
  await open(ctx);
  let read;
  ctx.element('file').files = [{ size: 10, text: () => new Promise(resolve => { read = resolve; }) }];
  const pending = ctx.element('sendFile').onclick();
  for (const id of SENDS) expect(ctx.element(id).disabled, id).toBe(true);
  ctx.element('m3u').value = 'https://example.invalid/list.m3u';
  ctx.element('sendM3u').onclick();
  read('#EXTM3U\n');
  await pending;
  await vi.waitFor(() => expect(ctx.sockets[0].sent.length).toBe(1));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(ctx.sockets[0].sent).toHaveLength(1);
  const tv = await ctx.tv();
  // An answer about something else does not free the buttons nor wipe what was typed.
  await answer(ctx, tv, { type: 'ack', of: 'account', ok: true });
  for (const id of SENDS) expect(ctx.element(id).disabled, id).toBe(true);
  await answer(ctx, tv, { type: 'ack', of: 'source', ok: true });
  for (const id of SENDS) expect(ctx.element(id).disabled, id).toBe(false);
});

it('starts the unlock deadline when the last frame leaves, not at the tap', async () => {
  const ctx = await load();
  await open(ctx);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const origEncrypt = webcrypto.subtle.encrypt.bind(webcrypto.subtle);
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  vi.spyOn(webcrypto.subtle, 'encrypt').mockImplementation(async (...args) => { await gate; return origEncrypt(...args); });
  ctx.element('m3u').value = 'https://example.invalid/list.m3u';
  ctx.element('sendM3u').onclick();
  await vi.advanceTimersByTimeAsync(61000);
  expect(ctx.element('sendM3u').disabled).toBe(true);
  release();
  await vi.waitFor(() => expect(ctx.sockets[0].sent.filter(frame => typeof frame !== 'string').length).toBe(1));
  await vi.advanceTimersByTimeAsync(14000);
  expect(ctx.element('sendM3u').disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  expect(ctx.element('sendM3u').disabled).toBe(false);
});

it('frees the buttons when the file cannot be read or the link drops while reading', async () => {
  const ctx = await load('en', { upload: true });
  await open(ctx);
  ctx.element('file').files = [{ size: 10, text: async () => { throw Error('gone'); } }];
  await ctx.element('sendFile').onclick();
  expect(ctx.element('status').textContent).toContain('Could not read');
  for (const id of SENDS) expect(ctx.element(id).disabled, id).toBe(false);
  let read;
  ctx.element('file').files = [{ size: 10, text: () => new Promise(resolve => { read = resolve; }) }];
  const pending = ctx.element('sendFile').onclick();
  ctx.sockets[0].readyState = 3;
  ctx.sockets[0].onclose({ code: 1006, reason: '' });
  expect(ctx.element('sendFile').textContent).toBe('Send file');
  read('#EXTM3U\n');
  await pending;
  expect(ctx.element('status').textContent).toContain('Disconnected');
});

it('keeps the next key after a long press that ended without a click', async () => {
  const ctx = await load();
  const vibrate = vi.fn();
  navigator.vibrate = vibrate;
  await open(ctx);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const [up, ok] = ctx.keys;
  up.pointerdown();
  vi.advanceTimersByTime(400);
  up.pointercancel();
  ok.click({ detail: 1 });
  expect(vibrate).toHaveBeenCalledTimes(2);
  up.click({ detail: 0 });
  expect(vibrate).toHaveBeenCalledTimes(3);
});

it('stops repeating a held arrow with room left in the minute for other commands', async () => {
  const ctx = await load();
  const vibrate = vi.fn();
  navigator.vibrate = vibrate;
  await open(ctx);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const [up, ok] = ctx.keys;
  up.pointerdown();
  vi.advanceTimersByTime(400 + 600 * 120);
  expect(vibrate).toHaveBeenCalledTimes(80);
  ok.click({ detail: 1 });
  expect(vibrate).toHaveBeenCalledTimes(81);
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
});

it('moves focus with the forget question and wipes what was typed on forgetting', async () => {
  const ctx = await load();
  await open(ctx);
  const focused = [];
  for (const id of ['forget', 'forgetNo']) ctx.element(id).focus = () => focused.push(id);
  ctx.element('forget').onclick();
  ctx.element('forgetNo').onclick();
  expect(focused).toEqual(['forgetNo', 'forget']);
  const secrets = ['m3u', 'url', 'username', 'password', 'accUser', 'accPass', 'accDevice', 'text', 'file'];
  for (const id of secrets) ctx.element(id).value = 'secret';
  ctx.element('forgetYes').onclick();
  for (const id of secrets) expect(ctx.element(id).value, id).toBe('');
});

it('does not let an earlier refusal cut the next one short', async () => {
  const ctx = await load();
  await open(ctx);
  const tv = await ctx.tv();
  const refuse = async () => {
    for (const frame of await tv.encrypt({ type: 'ack', of: 'text', ok: false, reason: 'blocked' })) ctx.sockets[0].onmessage({ data: frame });
    await vi.waitFor(() => expect(ctx.element('status').textContent).toContain('refused'));
  };
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  await refuse();
  vi.advanceTimersByTime(4000);
  ctx.element('status').textContent = '';
  await refuse();
  vi.advanceTimersByTime(3000);
  expect(ctx.element('status').textContent).toContain('refused');
  vi.advanceTimersByTime(3000);
  expect(ctx.element('status').textContent).toBe('Connected to the TV');
});
