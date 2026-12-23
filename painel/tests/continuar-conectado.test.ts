// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { addTvDevice, changePanelPassword, createAccountFromPanel, restorePanelSession, type WasmCore } from '../src/api';
import {
  forgetSession,
  purgeExpiredSession,
  loadRememberedSession,
  rememberSession,
  rememberSupported,
  setRememberStoreForTest,
  REMEMBER_MS,
  type RememberRecord,
} from '../src/remember';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const makeWasm = (): WasmCore & Record<string, any> => new Engine();
const RELAY = 'https://relay.invalid';
const PASSWORD = 'estrela verde ponte lago';

afterEach(() => {
  vi.unstubAllGlobals();
  setRememberStoreForTest(null);
});

function memoryStore() {
  let record: RememberRecord | undefined;
  return {
    get: async () => record,
    put: async (next: RememberRecord) => {
      record = next;
    },
    clear: async () => {
      record = undefined;
    },
    peek: () => record,
  };
}

describe('Continuar conectado', () => {
  it('stores no password, encrypts with a non-extractable key, expires in 30 days and can be erased', async () => {
    const store = memoryStore();
    setRememberStoreForTest(store);
    expect(await rememberSupported()).toBe(true);
    const session = { accountId: 'A', writeToken: 'tbk.t', dekB64: 'ZGVr', username: 'ana' };
    await rememberSession({ ...session, password: PASSWORD } as typeof session, 1000);

    const record = store.peek()!;
    expect(record.key.extractable).toBe(false);
    expect(Buffer.from(record.data).toString('latin1')).not.toContain('tbk.t');
    expect(record.expiresAt).toBe(1000 + REMEMBER_MS);
    expect(await loadRememberedSession(2000)).toEqual(session);
    expect(await loadRememberedSession(1000 + REMEMBER_MS)).toBeNull();
    expect(store.peek()).toBeUndefined();

    await rememberSession(session);
    await forgetSession();
    expect(await loadRememberedSession()).toBeNull();
  });

  it('erases an expired record while the dashboard stays open, and reports when it cannot erase', async () => {
    const store = memoryStore();
    setRememberStoreForTest(store);
    await rememberSession({ accountId: 'A', writeToken: 't', dekB64: 'k', username: 'ana' }, 1000);
    await purgeExpiredSession(1000 + REMEMBER_MS - 1);
    expect(store.peek()).toBeDefined();
    await purgeExpiredSession(1000 + REMEMBER_MS);
    expect(store.peek()).toBeUndefined();

    setRememberStoreForTest({ ...store, clear: async () => Promise.reject(new Error('quota')) });
    await expect(forgetSession()).rejects.toThrow('auth.forget_failed');
  });

  it('is not offered without a working IndexedDB', async () => {
    expect(await rememberSupported()).toBe(false);
    vi.stubGlobal('indexedDB', {
      open: () => {
        throw new Error('denied');
      },
    });
    expect(await rememberSupported()).toBe(false);
  });

  it('reopens the session without the password and stops working after a password change', async () => {
    const srv = makeRelayBackend();
    vi.stubGlobal('fetch', srv.fetchMock);
    const wasm = makeWasm();
    const { session } = await createAccountFromPanel(wasm, RELAY, 'ana', PASSWORD);
    await addTvDevice(wasm, session, 'Sala');
    const saved = { accountId: session.accountId, writeToken: session.writeToken, dekB64: session.dekB64, username: session.username };

    const restored = await restorePanelSession(wasm, RELAY, saved);
    expect(restored.index.devices.map((d) => d.name)).toEqual(['Sala']);

    await changePanelPassword(wasm, session, 'montanha vento livro rio');
    await expect(restorePanelSession(wasm, RELAY, saved)).rejects.toThrow('auth.invalid_cred');
  });
});
