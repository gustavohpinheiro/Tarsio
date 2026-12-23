// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Cada tela tem no máximo uma ação principal. */

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { addTvDevice, createAccountFromPanel, type WasmCore } from '../src/api';
import { setLang } from '../src/i18n';
import { render, setWasmForTest, state } from '../src/main';
import { resetSession, type Page } from '../src/state';
import { MockEl } from './fake-dom';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

afterEach(() => {
  setWasmForTest(null);
  resetSession();
  vi.unstubAllGlobals();
});

describe('Ações principais', () => {
  it('shows a single main action on each screen, however many TVs there are', async () => {
    vi.stubGlobal('fetch', makeRelayBackend().fetchMock);
    const root = new MockEl('div');
    vi.stubGlobal('document', {
      documentElement: { lang: 'pt' },
      getElementById: (id: string) => (id === 'app' ? root : null),
      createElement: (tag: string) => new MockEl(tag),
      createTextNode: (text: string) => ({ textContent: text }),
    });
    setLang('pt');
    const wasm: WasmCore = new Engine();
    setWasmForTest(wasm);
    const { session } = await createAccountFromPanel(wasm, 'https://relay.invalid', 'ana', 'estrela verde ponte lago');
    for (const name of ['Sala', 'Quarto', 'Praia']) await addTvDevice(wasm, session, name);
    state.session = session;

    const primary = () => root.findAll((e) => /\bprimary\b/.test(e.className || e.attrs.class || '')).length;
    for (const page of ['tvs', 'lists', 'profiles', 'transfer', 'account'] as Page[]) {
      state.page = page;
      await render();
      expect(primary(), page).toBe(1);
    }
    state.page = 'tvs';
    state.addingTv = true;
    await render();
    expect(primary(), 'adding a TV').toBe(1);
  });
});
