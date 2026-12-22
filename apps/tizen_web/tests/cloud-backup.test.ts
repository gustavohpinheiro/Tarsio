// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import {
  base64ToBytes,
  bytesToBase64,
  CLOUD_BACKUP_SECRET_KEY,
  cloudBackupRelayUrl,
  deleteCloudBackupRemote,
  downloadCloudBackup,
  mainProfileOf,
  uploadCloudBackup,
  type CloudBackupMeta,
} from '../src/core/cloud-backup';
import { DEFAULT_PREFS, MemoryKV, Store, type Prefs, type Secrets } from '../src/core/storage';
import { Core } from '../src/core/engine';
import { ModalHost } from '../src/ui/modal';
import { SettingsScreen } from '../src/ui/screens/settings';
import { setLang, tr } from '../src/ui/strings';
import type { Ctx } from '../src/ui/ctx';
import type { EngineApi } from '../src/types';

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

class FakeElement {
  children: FakeElement[] = [];
  parent: FakeElement | null = null;
  style: Record<string, string> & { setProperty?: (k: string, v: string) => void } = (() => {
    const s: Record<string, string> = {};
    Object.defineProperty(s, 'setProperty', {
      value: (k: string, v: string) => { s[k] = v; },
      enumerable: false,
    });
    return s;
  })();
  scrollWidth = 100;
  clientWidth = 200;
  dataset: Record<string, string> = {};
  className = '';
  textContent = '';
  innerHTML = '';
  attributes: Record<string, string> = {};
  scrollTop = 0;
  clientHeight = 800;
  scrollHeight = 800;
  value = '';
  type = 'text';
  autocomplete = '';
  inputMode = '';
  isConnected = true;
  offsetParent: unknown = {};
  offsetHeight = 100;
  listeners = new Map<string, ((...args: unknown[]) => void)[]>();
  classList = {
    add: (c: string) => { if (!this.className.split(' ').includes(c)) this.className = (this.className + ' ' + c).trim(); },
    remove: (c: string) => { this.className = this.className.split(' ').filter((x) => x !== c).join(' '); },
    contains: (c: string) => this.className.split(' ').includes(c),
    toggle: (c: string, force?: boolean) => {
      const on = force === undefined ? !this.classList.contains(c) : force;
      if (on) this.classList.add(c); else this.classList.remove(c);
      return on;
    },
  };
  appendChild(c: FakeElement) { this.children.push(c); c.parent = this; return c; }
  insertBefore(c: FakeElement, ref: FakeElement | null) {
    const idx = ref ? this.children.indexOf(ref) : -1;
    if (idx < 0) return this.appendChild(c);
    this.children.splice(idx, 0, c); c.parent = this; return c;
  }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((x) => x !== this); }
  addEventListener(ev: string, fn: (...args: unknown[]) => void) {
    const list = this.listeners.get(ev) ?? [];
    list.push(fn);
    this.listeners.set(ev, list);
  }
  dispatchEvent(ev: { type?: string }) {
    for (const fn of this.listeners.get(ev?.type ?? '') ?? []) fn(ev);
  }
  click() { this.dispatchEvent({ type: 'click' }); }
  focus() { /* no-op */ }
  blur() { /* no-op */ }
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  getAttribute(k: string) { return this.attributes[k] ?? null; }
  querySelector(sel: string): FakeElement | null {
    if (sel.startsWith('.')) return this.find((el) => el.classList.contains(sel.slice(1)));
    return this.find((el) => el.dataset.tag === sel);
  }
  querySelectorAll(): FakeElement[] { return []; }
  find(pred: (el: FakeElement) => boolean): FakeElement | null {
    if (pred(this)) return this;
    for (const c of this.children) { const r = c.find(pred); if (r) return r; }
    return null;
  }
  findAll(pred: (el: FakeElement) => boolean, out: FakeElement[] = []): FakeElement[] {
    if (pred(this)) out.push(this);
    for (const c of this.children) c.findAll(pred, out);
    return out;
  }
}

function stubDom(): { root: FakeElement; stage: FakeElement } {
  const root = new FakeElement();
  const stage = new FakeElement();
  stage.appendChild(root);
  vi.stubGlobal('window', {
    setTimeout,
    clearTimeout,
    requestAnimationFrame: (cb: () => void) => setTimeout(cb, 0),
    matchMedia: () => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }),
  });
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 0));
  vi.stubGlobal('document', {
    createElement: (tag: string) => { const el = new FakeElement(); el.dataset.tag = tag; return el; },
    createTextNode: (t: string) => { const el = new FakeElement(); el.textContent = t; return el; },
    getElementById: (id: string) => (id === 'stage' ? stage : null),
    querySelectorAll: () => [],
    documentElement: { lang: 'pt-BR', setAttribute: vi.fn(), classList: { toggle: vi.fn() } },
    body: { classList: { toggle: vi.fn() } },
  });
  return { root, stage };
}

function makeCtx(raw: EngineApi, store: Store, relayUrl: string, root: FakeElement) {
  const prefs: Prefs = { ...DEFAULT_PREFS };
  const modal = new ModalHost(root as unknown as HTMLElement);
  const toasts: string[] = [];
  const effects: unknown[] = [];
  const core = new Core(raw, () => '');
  const ctx = {
    relayUrl,
    core,
    store,
    modal,
    prefs: () => prefs,
    savePrefs: (p: Partial<Prefs>) => Object.assign(prefs, p),
    dispatch: (a: Record<string, unknown>) => core.dispatch(a),
    applyEffects: (fx: unknown[]) => effects.push(...fx),
    persistUser: vi.fn(),
    refresh: vi.fn(),
    toast: (m: string) => toasts.push(m),
    snap: () => core.snapshot(),
    playback: { audioSupport: () => 'tv', applyAudio: vi.fn(), setAspect: vi.fn(), setVideoPosition: vi.fn() },
    resume: { activeProfile: () => 'default' },
    nowSec: () => Math.floor(Date.now() / 1000),
  } as unknown as Ctx;
  return { ctx, prefs, modal, toasts, effects };
}

describe('backup na nuvem — transporte e UI', () => {
  beforeEach(() => setLang('pt-BR'));
  afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

  it('valida URL do Worker e helpers Base64', () => {
    expect(cloudBackupRelayUrl('')).toBe('');
    expect(cloudBackupRelayUrl('http://inseguro.invalid')).toBe('');
    expect(cloudBackupRelayUrl('https://relay.example/')).toBe('https://relay.example');
    const bytes = new Uint8Array([1, 2, 3, 250, 251, 255]);
    expect(base64ToBytes(bytesToBase64(bytes))).toEqual(bytes);
  });

  it('mostra opção desabilitada com explicação quando VITE_RELAY_URL está ausente', () => {
    const { root } = stubDom();
    const raw = new WasmEngine() as EngineApi;
    const store = new Store(new MemoryKV());
    const { ctx, toasts } = makeCtx(raw, store, '', root);
    const settings = new SettingsScreen(ctx, 'backup');
    const el = settings.el as unknown as FakeElement;
    expect(el.find((x) => x.textContent.includes(tr('cloud_backup.disabled_badge')))).not.toBeNull();
    expect(el.find((x) => x.textContent.includes(tr('cloud_backup.no_server')))).not.toBeNull();
    const disabledRow = el.find((x) => x.classList.contains('disabled'));
    expect(disabledRow).not.toBeNull();
    disabledRow!.click();
    expect(toasts).toContain(tr('cloud_backup.no_server'));
  });

  it('faz backup cifrado, exibe indicador antes do KDF, não grava código em tarsio:cloud_backup, restaura em B sem adotar código e apaga', async () => {
    const { root: root1, stage: stage1 } = stubDom();
    const serverStore = new Map<string, { token: string; blob: Uint8Array }>();
    vi.stubGlobal('fetch', vi.fn(async (input: string, init?: { method?: string; headers?: Record<string, string>; body?: ArrayBuffer }) => {
      const id = input.split('/backup/')[1];
      const method = init?.method ?? 'GET';
      const auth = init?.headers?.Authorization ?? '';
      if (method === 'PUT') {
        const existing = serverStore.get(id);
        if (existing && existing.token !== auth) return { ok: false, status: 403, arrayBuffer: async () => new ArrayBuffer(0) };
        serverStore.set(id, { token: auth, blob: new Uint8Array(init!.body!) });
        return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(0) };
      }
      if (method === 'GET') {
        const row = serverStore.get(id);
        if (!row) return { ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0) };
        return { ok: true, status: 200, arrayBuffer: async () => row.blob.buffer.slice(row.blob.byteOffset, row.blob.byteOffset + row.blob.byteLength) };
      }
      if (method === 'DELETE') {
        const row = serverStore.get(id);
        if (!row) return { ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0) };
        if (row.token !== auth) return { ok: false, status: 403, arrayBuffer: async () => new ArrayBuffer(0) };
        serverStore.delete(id);
        return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(0) };
      }
      return { ok: false, status: 405, arrayBuffer: async () => new ArrayBuffer(0) };
    }));

    const raw1 = new WasmEngine() as EngineApi;
    let overlayVisibleBeforeSeal = false;
    const origSeal = raw1.cloud_backup_seal!.bind(raw1);
    raw1.cloud_backup_seal = (...args) => {
      overlayVisibleBeforeSeal = stage1.find((x) => x.classList.contains('loading-indicator')) !== null;
      return origSeal(...args);
    };
    const store1 = new Store(new MemoryKV());
    raw1.dispatch(JSON.stringify({
      type: 'add_source',
      source: { id: 'x1', name: 'Xtream', kind: 'xtream', url: 'http://painel.invalid:8080', username: 'user1', secret_ref: 'src:x1', user_agent: null, refresh_hours: 1 },
    }));
    store1.save<Secrets>('secrets', { 'src:x1': 'minha-senha' });

    const { ctx: ctx1, prefs: prefs1, toasts: toasts1, modal: modal1 } = makeCtx(raw1, store1, 'https://relay.example', root1);
    prefs1.manualSkipSeconds = 90;
    const screen1 = new SettingsScreen(ctx1, 'backup');
    expect((screen1.el as unknown as FakeElement).find((x) => x.textContent === tr('cloud_backup.now'))).not.toBeNull();
    expect((screen1.el as unknown as FakeElement).find((x) => x.textContent === tr('cloud_backup.warning'))).not.toBeNull();

    screen1.cloudBackupNow();
    await vi.waitFor(() => expect(toasts1).toContain(tr('cloud_backup.code_saved')));
    await vi.waitFor(() => expect(modal1.open).toBe(true));
    expect(overlayVisibleBeforeSeal).toBe(true);

    // Metadado público não armazena o código em texto claro; no Tizen, vai no Store de segredos
    const meta1 = store1.load<CloudBackupMeta | null>('cloud_backup', null);
    expect(meta1).not.toBeNull();
    expect((meta1 as unknown as Record<string, unknown>).code).toBeUndefined();
    const savedCode1 = store1.load<Secrets>('secrets', {})[CLOUD_BACKUP_SECRET_KEY];
    expect(savedCode1).toMatch(/^[2-9A-HJ-NP-Z]{4}(?:-[2-9A-HJ-NP-Z]{4}){5}$/);
    const codeBox = root1.find((x) => x.classList.contains('backup-code'));
    const qrImg = root1.find((x) => x.classList.contains('backup-qr'));
    expect(codeBox?.textContent).toBe(savedCode1);
    expect(qrImg?.attributes.src).toContain('data:image/png;base64,');
    expect(root1.find((x) => x.textContent === tr('cloud_backup.warning'))).not.toBeNull();
    expect(serverStore.size).toBe(1);
    modal1.closeTop();

    // Outro aparelho B restaura pelo código de A, sem adotar o código de A
    const { root: root2 } = stubDom();
    const raw2 = new WasmEngine() as EngineApi;
    const store2 = new Store(new MemoryKV());
    const { ctx: ctx2, prefs: prefs2, toasts: toasts2, modal: modal2, effects: effects2 } = makeCtx(raw2, store2, 'https://relay.example', root2);
    const screen2 = new SettingsScreen(ctx2, 'backup');
    screen2.restoreCloudBackup();
    expect(modal2.open).toBe(true);
    const input = root2.find((x) => x.dataset.tag === 'input');
    input!.value = savedCode1.toLowerCase().replace(/-/g, ' ');
    const okBtn = root2.find((x) => x.textContent === tr('common.ok'));
    okBtn!.click();

    await vi.waitFor(() => expect(toasts2.length).toBeGreaterThan(0));
    expect(toasts2).toEqual([tr('cloud_backup.restored')]);
    expect(store2.load<Secrets>('secrets', {})['src:x1']).toBe('minha-senha');
    expect(store2.load<Secrets>('secrets', {})[CLOUD_BACKUP_SECRET_KEY]).toBeUndefined();
    expect(store2.load<CloudBackupMeta | null>('cloud_backup', null)).toBeNull();
    expect(prefs2.manualSkipSeconds).toBe(90);
    expect(effects2.some((e) => (e as { type?: string }).type === 'config_imported')).toBe(true);
    expect((screen2.el as unknown as FakeElement).find((x) => x.textContent === tr('cloud_backup.now'))).not.toBeNull();

    // B só pode apagar o backup de A informando o código explicitamente
    screen2.deleteCloudBackup();
    expect(modal2.open).toBe(true);
    const delInput = root2.find((x) => x.dataset.tag === 'input');
    expect(delInput).not.toBeNull();
    delInput!.value = savedCode1;
    const delBtn = root2.find((x) => x.textContent === tr('common.remove'));
    delBtn!.click();
    await vi.waitFor(() => expect(toasts2).toContain(tr('cloud_backup.deleted')));
    expect(serverStore.size).toBe(0);
  });

  it('exige PIN do perfil principal para ver o código e para restaurar (inclusive no núcleo)', async () => {
    const { root } = stubDom();
    const raw = new WasmEngine() as EngineApi;
    raw.profiles();
    raw.set_pin('1234', 'salt');
    raw.set_profile_pin('default', '1234', '4321', true);
    const store = new Store(new MemoryKV());
    const code = raw.cloud_backup_generate!();
    store.save<Secrets>('secrets', { [CLOUD_BACKUP_SECRET_KEY]: code });
    store.save<CloudBackupMeta>('cloud_backup', { updatedAt: 100 });
    const { ctx, modal } = makeCtx(raw, store, 'https://relay.example', root);
    expect(mainProfileOf(raw)).toEqual({ id: 'default', hasPin: true });
    expect(() => raw.cloud_backup_token!(code, '')).toThrow();
    expect(() => raw.cloud_backup_seal!(code, '{}', '{}', '0000')).toThrow();
    const screen = new SettingsScreen(ctx, 'backup');

    // Ver código exige PIN do perfil principal
    screen.viewCloudBackupCode();
    expect(modal.open).toBe(true);
    expect(root.find((x) => x.textContent === tr('set.pin_unlock'))).not.toBeNull();
    // PIN errado não libera
    for (const d of ['0', '0', '0', '0', 'ok'] as const) modal.onKey(d);
    expect(root.find((x) => x.textContent === tr('set.pin_wrong'))).not.toBeNull();
    expect(root.find((x) => x.classList.contains('backup-code'))).toBeNull();
    // PIN correto libera e mostra o código
    for (const d of ['4', '3', '2', '1', 'ok'] as const) modal.onKey(d);
    await vi.waitFor(() => expect(root.find((x) => x.classList.contains('backup-code'))).not.toBeNull());
    modal.closeTop();

    // Restaurar também exige PIN do perfil principal antes de abrir o formulário de código
    screen.restoreCloudBackup();
    expect(modal.open).toBe(true);
    expect(root.find((x) => x.textContent === tr('set.pin_unlock'))).not.toBeNull();
    for (const d of ['4', '3', '2', '1', 'ok'] as const) modal.onKey(d);
    await vi.waitFor(() => expect(root.find((x) => x.textContent === tr('cloud_backup.restore'))).not.toBeNull());
  });

  it('mapeia erros HTTP 404, 403, 413, 429 e 507 nas chamadas de rede', async () => {
    const fetchMock = vi.fn(async () => ({ ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0) }));
    await expect(downloadCloudBackup('https://relay.example', '23456789AB', fetchMock)).rejects.toMatchObject({ key: 'cloud_backup.not_found' });
    fetchMock.mockResolvedValueOnce({ ok: false, status: 403, arrayBuffer: async () => new ArrayBuffer(0) });
    await expect(uploadCloudBackup('https://relay.example', '23456789AB', 'tok', new Uint8Array(70), fetchMock)).rejects.toMatchObject({ key: 'cloud_backup.forbidden' });
    fetchMock.mockResolvedValueOnce({ ok: false, status: 413, arrayBuffer: async () => new ArrayBuffer(0) });
    await expect(uploadCloudBackup('https://relay.example', '23456789AB', 'tok', new Uint8Array(70), fetchMock)).rejects.toMatchObject({ key: 'cloud_backup.too_large' });
    fetchMock.mockResolvedValueOnce({ ok: false, status: 429, arrayBuffer: async () => new ArrayBuffer(0) });
    await expect(deleteCloudBackupRemote('https://relay.example', '23456789AB', 'tok', fetchMock)).rejects.toMatchObject({ key: 'cloud_backup.rate_limit' });
    fetchMock.mockResolvedValueOnce({ ok: false, status: 507, arrayBuffer: async () => new ArrayBuffer(0) });
    await expect(uploadCloudBackup('https://relay.example', '23456789AB', 'tok', new Uint8Array(70), fetchMock)).rejects.toMatchObject({ key: 'cloud_backup.storage_full' });
    fetchMock.mockResolvedValueOnce({ ok: false, status: 404, arrayBuffer: async () => new ArrayBuffer(0) });
    await expect(deleteCloudBackupRemote('https://relay.example', '23456789AB', 'tok', fetchMock)).resolves.toBe('not_found');
  });
});
