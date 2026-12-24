// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// O servidor alternativo guardado é de um servidor e um usuário: nunca recebe a senha de outros.

import { describe, expect, it, vi } from 'vitest';
import { altOwner, reconcileAlt } from '../src/core/altserver';
import { EffectExecutor } from '../src/core/effects';
import { MemoryKV, Store } from '../src/core/storage';
import { SettingsScreen } from '../src/ui/screens/settings';
import { tr } from '../src/ui/strings';
import type { SourceRecord } from '../src/types';

const source: SourceRecord = { id: 'l', name: 'Lista', kind: 'xtream', url: 'http://antigo.invalid:8080', username: 'ana', secret_ref: 'src:l', user_agent: null, refresh_hours: 24 };
const alt = 'espelho.invalid:8080';

/** O que chega da conta, de um backup ou de um arquivo importado: a lista com o mesmo id. */
function received(change: Partial<SourceRecord>): Record<string, string> {
  const store = new Store(new MemoryKV());
  store.save('sources', [source]);
  store.save('prefs', { altServers: { l: alt } });
  const exec = new EffectExecutor({ store, core: {} as never, loader: {} as never, player: {} as never, onChange: () => {}, toast: () => {}, failText: () => '' });
  exec.execute([{ type: 'persist_sources', sources: [{ ...source, ...change }] }]);
  return store.load<{ altServers: Record<string, string> }>('prefs', { altServers: {} }).altServers;
}

describe('lista alterada pela conta ou por importação', () => {
  it('perde o alternativo quando muda o servidor, o esquema, a porta ou o usuário', () => {
    for (const change of [{ url: 'http://novo.invalid:8080' }, { url: 'https://antigo.invalid:8080' }, { url: 'http://antigo.invalid:8081' }, { username: 'bia' }]) {
      expect(received(change), JSON.stringify(change)).toEqual({});
    }
  });

  it('mantém o alternativo quando só muda o nome, o caminho ou a porta padrão escrita', () => {
    for (const change of [{ name: 'Outro nome' }, { url: 'HTTP://Antigo.invalid:8080/painel' }]) expect(received(change)).toEqual({ l: alt });
  });

  it('numa M3U o usuário é o do endereço', () => {
    const list = { url: 'http://a.invalid/get.php?username=ana&password=1' };
    expect(altOwner(list)).toBe(altOwner({ url: 'http://a.invalid:80/get.php?username=ana&password=2' }));
    expect(altOwner(list)).not.toBe(altOwner({ url: 'http://a.invalid/get.php?username=bia&password=1' }));
  });

  it('lê o usuário do endereço como o núcleo: `+`, `%40` e `%` que não forma byte', () => {
    const of = (user: string) => altOwner({ url: `http://a.invalid/get.php?username=${user}&password=1` });
    const named = (username: string) => altOwner({ url: 'http://a.invalid/get.php', username });
    expect(of('ana%40casa.invalid')).toBe(named('ana@casa.invalid'));
    expect(of('ana+maria')).toBe(named('ana maria'));
    expect(of('100%zz%2')).toBe(named('100%zz%2'));
  });

  it('no casco fino o dono anotado vale sem a lista anterior', () => {
    const prefs = { altServers: { l: alt }, altOwners: { l: altOwner(source) } };
    expect(reconcileAlt(prefs, [source])).toBeNull();
    expect(reconcileAlt(prefs, [{ ...source, username: 'bia' }])).toEqual({ altServers: {}, altOwners: {} });
  });
});

/** Envia o formulário de edição da TV com os campos preenchidos, trocando o que for dado. */
function edit(values: Record<string, string>) {
  const toast = vi.fn();
  let prefs = { altServers: { l: alt } as Record<string, string>, altOwners: {} as Record<string, string> };
  let submit: (v: Record<string, string>) => unknown = () => {};
  let sent: Record<string, string> = {};
  const screen = Object.create(SettingsScreen.prototype) as any;
  screen.ctx = {
    core: { raw: { sensitive_allowed: () => true } },
    store: new Store(new MemoryKV()),
    prefs: () => prefs,
    savePrefs: (p: object) => { prefs = { ...prefs, ...p }; },
    toast,
    modal: { form: (_t: string, fields: { key: string; value?: string }[], _s: string, done: typeof submit) => {
      sent = Object.fromEntries(fields.map((f) => [f.key, f.value ?? '']));
      submit = done;
    } },
  };
  screen.sourceRecord = () => source;
  screen.commitSource = (_src: unknown, _content: unknown, after?: () => void) => after?.();
  screen.ctx.store.save('secrets', { 'src:l': 'senha' });
  screen.editSource('l');
  expect(submit({ ...sent, ...values })).toBeUndefined();
  return { alt: prefs.altServers.l, toast };
}

describe('edição na TV', () => {
  it('apaga o alternativo que sobrou e avisa', () => {
    const done = edit({ url: 'http://novo.invalid' });
    expect(done.alt).toBeUndefined();
    expect(done.toast).toHaveBeenCalledWith(tr('set.alt_removed'));
  });

  it('vale o alternativo digitado no mesmo formulário', () => {
    expect(edit({ url: 'http://novo.invalid', alt: 'outro.invalid' }).alt).toBe('outro.invalid');
  });

  it('mantém o alternativo quando o servidor e o usuário não mudam', () => {
    const done = edit({ name: 'Sala' });
    expect(done.alt).toBe(alt);
    expect(done.toast).toHaveBeenCalledWith(tr('set.source_saved'));
  });
});
