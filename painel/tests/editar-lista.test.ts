// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Editar uma lista já cadastrada: mesmo id, senha nunca exposta e nada gravado sem pedido. */

import { createRequire } from 'node:module';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { addTvDevice, createAccountFromPanel, emptyDrawer, saveDrawerPayload, type ExportedSource, type WasmCore } from '../src/api';
import { setLang, t } from '../src/i18n';
import { render, setWasmForTest, state } from '../src/main';
import { go, resetSession } from '../src/state';
import { setConfirmForTest } from '../src/ui';
import { maskUrl } from '../src/views/edit-list';
import { MockEl } from './fake-dom';
import { makeRelayBackend } from './relay-backend';

const { Engine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

afterEach(() => {
  setWasmForTest(null);
  resetSession();
  state.banner = null;
  vi.unstubAllGlobals();
});

const pause = (ms = 250) => new Promise((r) => setTimeout(r, ms));
const source = (over: Partial<ExportedSource>): ExportedSource => ({
  id: 's1',
  name: 'Casa',
  kind: 'xtream',
  url: 'http://um.invalid:8080',
  username: 'ana',
  secret: 'guardada',
  secret_required: false,
  ...over,
});
const lists: ExportedSource[] = [
  source({}),
  source({ id: 's2', name: 'Link', kind: 'm3u_url', url: 'http://dois.invalid/get.php?username=ana&password=segredo', username: null, secret: null }),
  source({ id: 's3', name: 'Arquivo', kind: 'm3u_file', url: 'canais.m3u', username: null, secret: null }),
];

async function open() {
  vi.stubGlobal('fetch', makeRelayBackend().fetchMock);
  const root = new MockEl('div');
  const focused: string[] = [];
  vi.stubGlobal('document', {
    documentElement: { lang: 'pt' },
    getElementById: (id: string) => {
      if (id === 'app') return root;
      const found = root.findAll((e) => e.attrs.id === id)[0];
      return found ? Object.assign(found, { focus: () => focused.push(id) }) : null;
    },
    createElement: (tag: string) => new MockEl(tag),
    createTextNode: (text: string) => ({ textContent: text }),
  });
  setLang('pt');
  const wasm: WasmCore = new Engine();
  setWasmForTest(wasm);
  const { session } = await createAccountFromPanel(wasm, 'https://relay.invalid', 'ana', 'estrela verde ponte lago');
  await addTvDevice(wasm, session, 'Sala');
  await addTvDevice(wasm, session, 'Quarto');
  const [sala, quarto] = session.index.devices.map((d) => d.id);
  for (const id of [sala, quarto]) {
    const draft = emptyDrawer(id, 'x', 1);
    draft.config.sources = JSON.parse(JSON.stringify(id === sala ? lists : [lists[0]]));
    draft.profiles = [{ id: 'p', name: 'Lena', child: false, favorites: [{ source_id: 's1', kind: 'live', id: 's1:7', name: 'Sete' }] }];
    await saveDrawerPayload(wasm, session, id, draft);
  }
  state.session = session;
  state.page = 'lists';
  state.selectedTvId = sala;
  await render();
  const find = (id: string) => root.findAll((e) => e.attrs.id === id)[0];
  const click = async (id: string) => {
    find(id).click();
    await pause(20);
    await render();
  };
  const type = (id: string, value: string) => {
    const input = find(id);
    input.value = value;
    for (const fn of input.listeners.input || []) fn();
  };
  const save = async () => {
    for (const fn of root.findAll((e) => e.attrs['aria-labelledby'] === 'edit-title')[0].listeners.submit) (fn as (e: unknown) => void)({ preventDefault() {} });
    await pause();
    await render();
  };
  const stored = (id = sala) => session.drawers[id].payload!;
  const writes: string[] = [];
  const relay = globalThis.fetch;
  vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
    if (init?.method === 'PUT') writes.push(String(url));
    return relay(url, init);
  });
  const texts = () => root.findAll((e) => Boolean(e.textContent)).map((e) => e.textContent);
  return { root, session, sala, quarto, focused, find, click, type, save, stored, writes, texts };
}

describe('Editar lista', () => {
  it('fills the form without the password and keeps id, order, favourites and password', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    expect(ctx.focused).toContain('f-edit-name');
    expect(ctx.find('f-edit-url').value).toBe('http://um.invalid:8080');
    expect(ctx.find('f-edit-user').value).toBe('ana');
    expect(ctx.find('f-edit-pass').value).toBe('');
    expect(ctx.texts()).toContain(t('list.pass_keep'));
    expect(ctx.texts()).toContain(t('list.edit_only_here', 'Quarto', 'Sala'));
    ctx.type('f-edit-name', 'Casa nova');
    ctx.focused.length = 0;
    await ctx.save();
    const after = ctx.stored();
    expect(after.config.sources.map((s) => [s.id, s.name])).toEqual([['s1', 'Casa nova'], ['s2', 'Link'], ['s3', 'Arquivo']]);
    expect(after.config.sources[0].secret).toBe('guardada');
    expect(after.profiles[0].favorites.map((f) => f.id)).toEqual(['s1:7']);
    expect(after.deletions || []).toEqual([]);
    expect(ctx.stored(ctx.quarto).config.sources[0].name).toBe('Casa');
    expect(ctx.focused).toContain('edit-s1');
    expect(state.editing).toBeNull();
    expect(state.form['edit.pass']).toBeUndefined();
  });

  it('asks for the password again when the user or the server changes', async () => {
    const ctx = await open();
    for (const [id, value] of [['f-edit-user', 'bia'], ['f-edit-url', 'http://outro.invalid']]) {
      await ctx.click('edit-s1');
      ctx.type(id, value);
      await ctx.save();
      expect(ctx.find('f-edit-pass').attrs['aria-invalid'], id).toBe('true');
      expect(ctx.writes).toEqual([]);
      await ctx.click('edit-cancel');
    }
    await ctx.click('edit-s1');
    ctx.type('f-edit-user', 'bia');
    ctx.type('f-edit-pass', 'nova senha');
    await ctx.save();
    expect(ctx.stored().config.sources[0]).toMatchObject({ id: 's1', username: 'bia', secret: 'nova senha', secret_required: false });
  });

  it('hides what the address carries, keeps it when untouched and refuses a half-masked one', async () => {
    const ctx = await open();
    await ctx.click('edit-s2');
    expect(ctx.find('f-edit-url').value).toBe(maskUrl(lists[1].url));
    expect(ctx.find('f-edit-url').value).not.toContain('segredo');
    ctx.type('f-edit-url', 'http://tres.invalid/get.php?username=ana&password=***');
    await ctx.save();
    expect(ctx.texts()).toContain(t('list.url_masked'));
    expect(ctx.writes).toEqual([]);
    ctx.type('f-edit-url', maskUrl(lists[1].url));
    ctx.type('f-edit-name', 'Outro nome');
    await ctx.save();
    expect(ctx.stored().config.sources[1]).toMatchObject({ name: 'Outro nome', url: lists[1].url });
  });

  it('keeps what was typed through a conflict and saves over the current content', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    ctx.type('f-edit-name', 'Minha');
    // outra aba troca o usuário enquanto o formulário está aberto
    const other = JSON.parse(JSON.stringify(ctx.stored()));
    other.config.sources[0].username = 'carla';
    const wasm = new Engine();
    const stale = { ...ctx.session.drawers[ctx.sala] };
    await saveDrawerPayload(wasm, ctx.session, ctx.sala, other);
    ctx.session.drawers[ctx.sala] = stale;
    await ctx.save();
    expect(state.banner?.kind).toBe('err');
    expect(ctx.find('f-edit-name').value).toBe('Minha');
    expect(ctx.find('f-edit-user').value).toBe('carla');
    await ctx.save();
    expect(ctx.stored().config.sources[0]).toMatchObject({ name: 'Minha', username: 'carla', secret: 'guardada' });
  });

  it('writes nothing on cancel and drops the draft when the TV or the screen changes', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    ctx.type('f-edit-pass', 'x');
    await ctx.click('edit-cancel');
    expect(ctx.focused).toContain('edit-s1');
    expect(ctx.find('edit-save')).toBeUndefined();
    await ctx.click('edit-s1');
    state.selectedTvId = ctx.quarto;
    await render();
    expect(state.editing).toBeNull();
    expect(ctx.find('edit-save')).toBeUndefined();
    state.selectedTvId = ctx.sala;
    await render();
    await ctx.click('edit-s1');
    ctx.type('f-edit-pass', 'x');
    go('tvs');
    expect(state.editing).toBeNull();
    expect(state.form['edit.pass']).toBeUndefined();
    expect(ctx.writes).toEqual([]);
  });

  it('does not offer to edit a file playlist, which only the TV can change', async () => {
    const ctx = await open();
    expect(ctx.find('edit-s3')).toBeUndefined();
    expect(ctx.texts()).toContain(t('list.file_note'));
  });
});

/** Outra aba grava sem que esta saiba: o próximo envio daqui dá conflito. */
async function changeElsewhere(ctx: Awaited<ReturnType<typeof open>>, mutate: (p: ReturnType<typeof ctx.stored>) => void) {
  const other = JSON.parse(JSON.stringify(ctx.stored()));
  mutate(other);
  const stale = { ...ctx.session.drawers[ctx.sala] };
  await saveDrawerPayload(new Engine(), ctx.session, ctx.sala, other);
  ctx.session.drawers[ctx.sala] = stale;
}

describe('Editar lista, revisão', () => {
  afterEach(() => setConfirmForTest(null));

  it('forgets a typed password when the user or server changed elsewhere, and says why', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    ctx.type('f-edit-pass', 'senha da ana');
    await changeElsewhere(ctx, (p) => (p.config.sources[0].username = 'carla'));
    await ctx.save();
    expect(ctx.find('f-edit-pass').value).toBe('');
    expect(ctx.texts()).toContain(t('list.pass_cleared'));
    ctx.type('f-edit-name', 'Minha');
    await ctx.save();
    expect(ctx.stored().config.sources[0]).toMatchObject({ name: 'Minha', username: 'carla', secret: 'guardada' });
  });

  it('shows one message under the password, matching what is required, tied to the field', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    const hint = () => ctx.find('f-edit-pass-hint');
    expect(hint().textContent).toBe(t('list.pass_keep'));
    expect(ctx.find('f-edit-pass').attrs['aria-describedby']).toBe('f-edit-pass-hint');
    ctx.type('f-edit-user', 'bia');
    expect(hint().textContent).toBe(t('list.need_new_pass'));
    await ctx.save();
    expect(hint().attrs.hidden).toBe('');
    expect(ctx.find('f-edit-pass').attrs['aria-describedby']).toBe('f-edit-pass-error');
    ctx.type('f-edit-pass', 'x');
    expect(hint().attrs.hidden).toBeUndefined();
    expect(ctx.find('f-edit-pass').attrs['aria-describedby']).toBe('f-edit-pass-hint');
    expect(ctx.texts()).toContain(t('list.other_provider'));
  });

  it('says the playlist was removed elsewhere instead of calling it a conflict', async () => {
    const ctx = await open();
    await ctx.click('edit-s1');
    ctx.type('f-edit-name', 'Minha');
    await changeElsewhere(ctx, (p) => (p.config.sources = p.config.sources.filter((s) => s.id !== 's1')));
    await ctx.save();
    expect(state.banner?.text).toBe(t('list.gone', 'Casa'));
    expect(ctx.texts()).toContain(t('list.gone', 'Casa'));
    expect(state.editing).toBeNull();
    expect(ctx.stored().config.sources.map((s) => s.id)).toEqual(['s2', 's3']);
  });

  it('asks before an unsaved draft is dropped by another Edit or by Delete', async () => {
    const ctx = await open();
    const asked: string[] = [];
    let answer = false;
    setConfirmForTest(async (opts) => {
      asked.push(opts.title);
      return answer;
    });
    await ctx.click('edit-s1');
    await ctx.click('edit-s2');
    expect(asked).toEqual([]);
    ctx.type('f-edit-name', 'Rascunho');
    await ctx.click('edit-s1');
    await ctx.click('del-s1');
    expect(asked).toEqual([t('list.discard_title'), t('list.discard_title')]);
    expect(ctx.find('f-edit-name').value).toBe('Rascunho');
    answer = true;
    await ctx.click('edit-s1');
    expect(ctx.find('f-edit-name').value).toBe('Casa');
    expect(ctx.writes).toEqual([]);
  });

  it('deletes the list being edited without reporting it as removed elsewhere', async () => {
    const ctx = await open();
    setConfirmForTest(async () => true);
    await ctx.click('edit-s1');
    await ctx.click('del-s1');
    await pause();
    expect(state.banner?.text).toBe(t('list.deleted'));
    expect(state.editing).toBeNull();
  });
});
