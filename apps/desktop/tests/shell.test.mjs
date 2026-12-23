// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// The script injected before the page (src/shell.js), run against a minimal window.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';
import vm from 'node:vm';
import { serverWarning } from '../scripts/server-warning.mjs';

const source = readFileSync(new URL('../src/shell.js', import.meta.url), 'utf8');

/** Loads the script; returns the native calls it makes and a way to dispatch events. */
function load({ playing = true } = {}) {
  const calls = [];
  const listeners = {};
  class XHR {
    open(_method, path) { this.path = path; }
    send(body) {
      const [method, ...args] = JSON.parse(body);
      calls.push([method, ...args]);
      this.status = 200;
      this.responseText = JSON.stringify(method === 'isPlaying' ? playing : null);
    }
  }
  const window = { addEventListener: (type, listener) => { listeners[type] = listener; } };
  window.top = window;
  const location = { hostname: 'tarsio.localhost', protocol: 'http:' };
  vm.runInNewContext(source, { window, location, XMLHttpRequest: XHR, document: {}, setTimeout, clearTimeout });
  const dispatch = (type, fields) => {
    let prevented = false;
    listeners[type]({ target: {}, preventDefault: () => { prevented = true; }, stopImmediatePropagation() {}, ...fields });
    return prevented;
  };
  return { calls, window, dispatch, sent: () => calls.map(([method]) => method) };
}

test('every page load stops the player before the page runs', () => {
  assert.deepEqual(load().calls[0], ['pageStarted']);
});

test('F and M are shortcuts only while the page does not expect text', () => {
  const shell = load();
  shell.dispatch('keydown', { key: 'f' });
  shell.dispatch('keydown', { key: 'm' });
  assert.ok(shell.sent().includes('toggleFullscreen') && shell.sent().includes('toggleMute'));

  for (const context of [{ expected: true }, { target: { tagName: 'INPUT' } }]) {
    const typing = load();
    if (context.expected) typing.window.__tnTextExpected = () => true;
    for (const key of ['f', 'F', 'm', '+', '-', '[']) {
      assert.equal(typing.dispatch('keydown', { key, ...(context.target ? { target: context.target } : {}) }), false, key);
    }
    assert.deepEqual(typing.sent(), ['pageStarted']);
    // F11 is not a letter
    typing.dispatch('keydown', { key: 'F11' });
    assert.ok(typing.sent().includes('toggleFullscreen'));
  }
});

test('the volume slider does not hold the shortcuts', () => {
  const shell = load();
  const target = { tagName: 'INPUT', type: 'range' };
  for (const key of ['f', 'm', '-']) assert.equal(shell.dispatch('keydown', { key, target }), true, key);
});

test('a key held down does not switch full screen or open the file dialog again', () => {
  const shell = load();
  for (const fields of [{ key: 'f' }, { key: 'F11' }, { key: 'o', ctrlKey: true }]) assert.equal(shell.dispatch('keydown', { ...fields, repeat: true }), true);
  assert.deepEqual(shell.sent(), ['pageStarted']);
});

test('Escape closes an open dialog before leaving full screen', () => {
  const shell = load();
  shell.window.__tnDialogOpen = () => true;
  assert.equal(shell.dispatch('keydown', { key: 'Escape' }), false);
  assert.deepEqual(shell.sent(), ['pageStarted']);
});

test('without a menu, Ctrl+O and Ctrl+Q still work, even from a text field', () => {
  const shell = load();
  assert.equal(shell.dispatch('keydown', { key: 'o', ctrlKey: true, target: { tagName: 'INPUT' } }), true);
  assert.equal(shell.dispatch('keydown', { key: 'Q', ctrlKey: true }), true);
  assert.deepEqual(shell.sent(), ['pageStarted', 'openPlaylist', 'exitApp']);
});

test('the page gets the window bridge that draws the title bar and the player controls', () => {
  const shell = load();
  shell.window.TarsioShell.call('toggleMaximize', []);
  assert.deepEqual(shell.sent(), ['pageStarted', 'toggleMaximize']);
});

test('the context menu, which offers reload, only opens on text fields', () => {
  const shell = load();
  assert.equal(shell.dispatch('contextmenu', { target: { tagName: 'DIV' } }), true);
  assert.equal(shell.dispatch('contextmenu', { target: { tagName: 'INPUT' } }), false);
});

test('every package ships the licence texts, and the platform files do not drop them', () => {
  const read = (name) => JSON.parse(readFileSync(new URL(`../${name}`, import.meta.url), 'utf8'));
  const base = read('tauri.conf.json').bundle.resources;
  assert.deepEqual(Object.values(base).sort(), ['LICENSE', 'LICENSE-EXCEPTION', 'THIRD_PARTY_NOTICES.md']);
  for (const source of Object.keys(base)) readFileSync(new URL(`../${source}`, import.meta.url));
  for (const system of ['windows', 'linux', 'macos']) {
    // platform files are merged over the base one: an array or null would replace the map
    const resources = read(`tauri.${system}.conf.json`).bundle.resources;
    assert.ok(resources === undefined || (resources !== null && !Array.isArray(resources)), system);
  }
});

test('the libmpv source lock describes the build that is downloaded', () => {
  const lock = JSON.parse(readFileSync(new URL('../libmpv-sources.lock.json', import.meta.url), 'utf8'));
  const fetcher = readFileSync(new URL('../scripts/fetch-libmpv.mjs', import.meta.url), 'utf8');
  assert.ok(fetcher.includes(lock.package.file) && fetcher.includes(lock.package.sha256));
  const names = new Set(lock.components.map((c) => c.name));
  for (const name of ['mpv', 'ffmpeg', 'libass', 'libplacebo', 'openssl', 'x265', 'curl']) assert.ok(names.has(name), name);
  for (const c of lock.components) assert.ok(c.commit ? /^[0-9a-f]{40}$/.test(c.commit) : /^sha(1|256):/.test(c.hash), c.name);
});

test('an archived copy of libmpv is only accepted with the pinned SHA-256', { skip: process.platform !== 'win32' }, () => {
  const folder = mkdtempSync(join(tmpdir(), 'libmpv-copy-'));
  writeFileSync(join(folder, 'other.7z'), 'not the pinned file');
  const script = fileURLToPath(new URL('../scripts/fetch-libmpv.mjs', import.meta.url));
  assert.throws(
    () => execFileSync(process.execPath, [script], {
      env: { ...process.env, TARSIO_LIBMPV_ARCHIVE: join(folder, 'other.7z'), TARSIO_LIBMPV_DIR: folder },
      stdio: 'pipe',
    }),
    /SHA-256 mismatch/,
  );
  rmSync(folder, { recursive: true, force: true });
});

test('the macOS libraries are pinned by version and hash', () => {
  const lock = JSON.parse(readFileSync(new URL('../macos-libmpv.lock.json', import.meta.url), 'utf8'));
  for (const name of ['mpv', 'ffmpeg', 'libass', 'libplacebo']) assert.ok(lock.formulae[name], name);
  for (const [name, formula] of Object.entries(lock.formulae)) {
    assert.ok(formula.version && /^[0-9a-f]{64}$/.test(formula.sha256) && formula.url.endsWith(formula.sha256), name);
  }
});

test('the workflow keeps no credentials and only runs by hand', () => {
  const workflow = readFileSync(new URL('../../../.github/workflows/desktop.yml', import.meta.url), 'utf8');
  const checkouts = workflow.match(/uses: actions\/checkout@[0-9a-f]{40}/g);
  assert.equal(workflow.match(/persist-credentials: false/g).length, checkouts.length);
  assert.ok(!/^\s+(push|pull_request|schedule):/m.test(workflow));
  for (const use of workflow.match(/uses: \S+/g)) assert.match(use, /@[0-9a-f]{40}$/);
});

test('the source bundle script (Python tests)', () => {
  const python = process.platform === 'win32' ? 'python' : 'python3';
  execFileSync(python, ['-B', fileURLToPath(new URL('./test_libmpv_sources.py', import.meta.url))], { stdio: 'pipe' });
});

test('the bridge offers what the page asks the player for, picture filters included', () => {
  const player = readFileSync(new URL('../../tizen_web/src/player/android.ts', import.meta.url), 'utf8');
  const offered = load().window.TarsioNative;
  const wanted = [...player.matchAll(/this\.bridge\.(player[A-Za-z]+)/g)].map((m) => m[1]);
  assert.ok(wanted.includes('playerFilter'));
  // suspending and grabbing the last frame are for systems that stop the app in the background
  for (const method of new Set(wanted)) {
    if (method !== 'playerLastFrame') assert.equal(typeof offered[method], 'function', method);
  }
});

test('packaging warns when the server address is missing, without repeating it', () => {
  for (const value of [undefined, '', 'http://relay.example.invalid', 'https://user:secret@relay.example.invalid', 'https://relay.example.invalid/path']) {
    const warning = serverWarning(value);
    assert.match(warning, /NO phone pairing and NO account/, String(value));
    assert.ok(!warning.includes('example.invalid') && !warning.includes('secret'));
  }
  assert.equal(serverWarning('https://relay.example.invalid'), null);
  assert.equal(serverWarning('https://relay.example.invalid/'), null);
});
