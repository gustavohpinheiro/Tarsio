// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// The script injected before the page (src/shell.js), run against a minimal window.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';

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
