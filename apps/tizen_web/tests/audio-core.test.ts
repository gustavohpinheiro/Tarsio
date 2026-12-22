// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Áudio por perfil no núcleo: migração única do localStorage antigo, leitura/escrita pela
 * casca (App) e, se o wasm de nodejs estiver construído (`npm run wasm:node`), o binding real.
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, vi } from 'vitest';
import { migrateAudioToCore } from '../src/core/audio-migration';
import { readCoreAudio } from '../src/core/audio';
import { MemoryKV, Store } from '../src/core/storage';
import { App } from '../src/ui/app';

const night = { normalization: 'night', equalizer: 'voice', gainDb: 4 };
const legacyMap = { default: night, p2: { normalization: 'light', equalizer: 'flat', gainDb: 0 } };

function seeded(prefs: Record<string, unknown>) {
  const kv = new MemoryKV();
  const store = new Store(kv);
  store.save('prefs', prefs);
  return { kv, store };
}

describe('migração única do localStorage para o núcleo', () => {
  it('leva o mapa antigo ao núcleo, só depois grava o núcleo e então apaga a cópia antiga (sem perder as outras prefs)', () => {
    const { store } = seeded({ audioByProfile: legacyMap, volume: 40, theme: 'light' });
    const order: string[] = [];
    const raw = {
      audio_migrated: vi.fn(() => false),
      migrate_audio_prefs: vi.fn((json: string) => { order.push('migrou'); expect(JSON.parse(json)).toEqual(legacyMap); return 2; }),
    };
    const persist = vi.fn(() => { order.push('gravou'); expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toBeDefined(); return true; });
    expect(migrateAudioToCore(store, raw, persist)).toEqual({ moved: 2, cleaned: true });
    expect(order).toEqual(['migrou', 'gravou']);
    const after = store.load<Record<string, unknown>>('prefs', {});
    expect('audioByProfile' in after).toBe(false);
    expect(after.volume).toBe(40);
    expect(after.theme).toBe('light');
  });

  it('é única pela marca do núcleo: depois dela não migra de novo nem que audioByProfile continue lá', () => {
    const { store } = seeded({ audioByProfile: legacyMap });
    let migrated = false;
    const raw = {
      audio_migrated: vi.fn(() => migrated),
      migrate_audio_prefs: vi.fn(() => { migrated = true; return 1; }),
    };
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 1, cleaned: true });
    const save = vi.spyOn(store, 'save');
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 0, cleaned: true });
    expect(raw.migrate_audio_prefs).toHaveBeenCalledTimes(1);
    expect(save).not.toHaveBeenCalled();
  });

  it('se apagar audioByProfile no localStorage falhar (save retorna false), devolve cleaned=false e a marca do núcleo impede ressuscitar valor antigo', () => {
    const { store } = seeded({ audioByProfile: legacyMap, volume: 40 });
    let migrated = false;
    let audioInCore: Record<string, unknown> = {};
    const raw = {
      audio_migrated: vi.fn(() => migrated),
      migrate_audio_prefs: vi.fn((json: string) => {
        if (migrated) return 0;
        migrated = true;
        audioInCore = JSON.parse(json) as Record<string, unknown>;
        return Object.keys(audioInCore).length;
      }),
    };
    const saveSpy = vi.spyOn(store, 'save').mockReturnValueOnce(false);
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 2, cleaned: false });
    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toEqual(legacyMap);
    // usuário desliga o áudio depois da migração: a próxima abertura vê `audio_migrated=true` e não ressuscita
    audioInCore = {};
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 0, cleaned: true });
    expect(raw.migrate_audio_prefs).toHaveBeenCalledTimes(1);
    expect(audioInCore).toEqual({});
    const after = store.load<Record<string, unknown>>('prefs', {});
    expect('audioByProfile' in after).toBe(false);
    expect(after.volume).toBe(40);
  });

  it('se o núcleo não conseguiu gravar, a cópia antiga fica para a próxima abertura', () => {
    const { store } = seeded({ audioByProfile: legacyMap });
    const raw = { migrate_audio_prefs: vi.fn(() => 2) };
    expect(migrateAudioToCore(store, raw, () => false)).toEqual({ moved: 2, cleaned: false });
    expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toEqual(legacyMap);
    expect(migrateAudioToCore(store, raw, () => { throw new Error('quota'); })).toEqual({ moved: 2, cleaned: false });
    expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toEqual(legacyMap);
    // a próxima abertura tenta de novo e conclui
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 2, cleaned: true });
    expect('audioByProfile' in store.load<Record<string, unknown>>('prefs', {})).toBe(false);
  });

  it('se o núcleo recusa ou não tem a API, nada é apagado', () => {
    const { store } = seeded({ audioByProfile: legacyMap });
    const boom = { migrate_audio_prefs: vi.fn(() => { throw new Error('ruim'); }) };
    const persist = vi.fn(() => true);
    expect(migrateAudioToCore(store, boom, persist)).toEqual({ moved: 0, cleaned: false });
    expect(persist).not.toHaveBeenCalled();
    expect(migrateAudioToCore(store, { audio_migrated: () => { throw new Error('db'); }, migrate_audio_prefs: vi.fn() }, persist)).toEqual({ moved: 0, cleaned: false });
    expect(migrateAudioToCore(store, {}, persist)).toEqual({ moved: 0, cleaned: false });
    expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toEqual(legacyMap);
  });

  it('sem cópia antiga (ou prefs ilegível/de versão futura) não mexe em nada', () => {
    const raw = { migrate_audio_prefs: vi.fn(() => 0) };
    const empty = new Store(new MemoryKV());
    expect(migrateAudioToCore(empty, raw, () => true)).toEqual({ moved: 0, cleaned: true });
    const { store } = seeded({ volume: 10 });
    expect(migrateAudioToCore(store, raw, () => true)).toEqual({ moved: 0, cleaned: true });
    const future = new MemoryKV();
    future.setItem('tarsio:prefs', JSON.stringify({ v: 99, data: { audioByProfile: legacyMap } }));
    expect(migrateAudioToCore(new Store(future), raw, () => true)).toEqual({ moved: 0, cleaned: true });
    expect(JSON.parse(future.getItem('tarsio:prefs')!).v).toBe(99);
    const broken = new MemoryKV();
    broken.setItem('tarsio:prefs', '{lixo');
    expect(migrateAudioToCore(new Store(broken), raw, () => true)).toEqual({ moved: 0, cleaned: true });
    expect(broken.getItem('tarsio:prefs')).toBe('{lixo');
    expect(raw.migrate_audio_prefs).not.toHaveBeenCalled();
  });

  it('cópia antiga em formato estranho é entregue ao núcleo (que ignora o lixo) e depois apagada', () => {
    const { store } = seeded({ audioByProfile: 'lixo' });
    const raw = { migrate_audio_prefs: vi.fn(() => 0) };
    migrateAudioToCore(store, raw, () => true);
    expect(raw.migrate_audio_prefs).toHaveBeenCalledWith('"lixo"');
    expect('audioByProfile' in store.load<Record<string, unknown>>('prefs', {})).toBe(false);
  });
});

describe('App: áudio no núcleo, nunca mais no localStorage', () => {
  const proto = App.prototype as unknown as {
    audioPrefs(): unknown;
    setAudio(a: unknown): void;
    migrateAudio(thin: boolean): void;
  };

  function host(overrides: Record<string, unknown> = {}) {
    const raw = {
      audio_prefs: vi.fn(() => JSON.stringify(night)),
      set_audio_prefs: vi.fn(),
      migrate_audio_prefs: vi.fn(() => 1),
      user_json: vi.fn(() => '{"profiles":[]}'),
    };
    const { store } = seeded({ audioByProfile: legacyMap });
    const self = {
      core: { raw }, resume: { activeProfile: () => 'p9' }, persistUser: vi.fn(), toast: vi.fn(),
      playback: { applyAudio: vi.fn() }, store, userWritable: true, ...overrides,
    };
    return { self, raw, store };
  }

  it('lê o áudio do perfil ativo no núcleo', () => {
    const { self, raw } = host();
    expect(proto.audioPrefs.call(self)).toEqual(night);
    expect(raw.audio_prefs).toHaveBeenCalledWith('p9');
  });

  it('grava no núcleo (valor validado), persiste o usuário, reaplica no player e não escreve em prefs', () => {
    const { self, raw, store } = host();
    const save = vi.spyOn(store, 'save');
    proto.setAudio.call(self, { normalization: 'light', equalizer: 'bass', gainDb: 99 });
    expect(raw.set_audio_prefs).toHaveBeenCalledWith('p9', JSON.stringify({ normalization: 'light', equalizer: 'bass', gainDb: 12 }));
    expect(self.persistUser).toHaveBeenCalledOnce();
    expect(self.playback.applyAudio).toHaveBeenCalledOnce();
    expect(save).not.toHaveBeenCalled();
  });

  it('perfil que o núcleo não deixa editar (PIN) avisa e não reaplica', () => {
    const { self, raw } = host();
    raw.set_audio_prefs.mockImplementation(() => { throw new Error('PIN necessário'); });
    proto.setAudio.call(self, night);
    expect(self.toast).toHaveBeenCalledOnce();
    expect(self.persistUser).not.toHaveBeenCalled();
    expect(self.playback.applyAudio).not.toHaveBeenCalled();
  });

  it('núcleo sem a API: não faz nada nem grava no localStorage', () => {
    const { self, raw, store } = host();
    delete (raw as Record<string, unknown>).set_audio_prefs;
    const save = vi.spyOn(store, 'save');
    proto.setAudio.call(self, night);
    expect(save).not.toHaveBeenCalled();
    expect(self.playback.applyAudio).not.toHaveBeenCalled();
  });

  it('migra na abertura: grava o usuário do núcleo antes de apagar a cópia antiga', () => {
    const { self, raw, store } = host();
    proto.migrateAudio.call(self, false);
    expect(raw.migrate_audio_prefs).toHaveBeenCalledOnce();
    expect(store.load<Record<string, unknown>>('user', null as never)).toEqual({ profiles: [] });
    expect('audioByProfile' in store.load<Record<string, unknown>>('prefs', {})).toBe(false);
  });

  it('usuário do núcleo não gravável (dado corrompido): não migra e a cópia antiga fica', () => {
    const { self, raw, store } = host({ userWritable: false });
    proto.migrateAudio.call(self, false);
    expect(raw.migrate_audio_prefs).not.toHaveBeenCalled();
    expect(store.load<Record<string, unknown>>('prefs', {}).audioByProfile).toEqual(legacyMap);
  });

  it('casco fino: o núcleo nativo já grava sozinho (não há user_json)', () => {
    const { self, raw, store } = host({ userWritable: false });
    (raw as Record<string, unknown>).user_json = () => undefined;
    proto.migrateAudio.call(self, true);
    expect(raw.migrate_audio_prefs).toHaveBeenCalledOnce();
    expect('audioByProfile' in store.load<Record<string, unknown>>('prefs', {})).toBe(false);
  });

  it('falha inesperada na migração não derruba a abertura', () => {
    const { self, raw } = host();
    raw.migrate_audio_prefs.mockImplementation(() => { throw new Error('boom'); });
    expect(() => proto.migrateAudio.call(self, false)).not.toThrow();
  });
});

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');

interface Eng {
  profiles(): string;
  add_profile(id: string, name: string): void;
  remove_profile(id: string): void;
  audio_prefs(id: string): string;
  set_audio_prefs(id: string, json: string): void;
  migrate_audio_prefs(json: string): number;
  audio_migrated(): boolean;
  user_json(): string;
  load_user_json(json: string): void;
  export_config(): string;
  dispatch(action: string): string;
}

describe('áudio por perfil no wasm real', () => {
  const make = () => {
    if (!fs.existsSync(glue)) {
      throw new Error(`wasm-node ausente em ${glue}: rode "npm run wasm:node" antes do vitest.`);
    }
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.profiles();
    return e;
  };

  it('ida e volta, migração, remoção, usuário salvo e exportação', () => {
    const e = make();
    e.add_profile('ana', 'Ana');
    e.add_profile('neutro', 'Criança');
    expect(e.audio_migrated()).toBe(false);
    // migração do mapa antigo do localStorage: só perfis existentes
    expect(e.migrate_audio_prefs(JSON.stringify({ default: night, ana: legacyMap.p2, fantasma: night }))).toBe(2);
    expect(e.audio_migrated()).toBe(true);
    expect(readCoreAudio(e, 'default')).toEqual(night);
    expect(readCoreAudio(e, 'ana').normalization).toBe('light');
    expect(e.migrate_audio_prefs(JSON.stringify({ default: legacyMap.p2 }))).toBe(0);
    expect(readCoreAudio(e, 'default')).toEqual(night);
    // grava, persiste no JSON do usuário e restaura
    e.set_audio_prefs('ana', JSON.stringify({ normalization: 'night', equalizer: 'cinema', gainDb: 8 }));
    const saved = e.user_json();
    const other = make();
    other.load_user_json(saved);
    expect(other.audio_migrated()).toBe(true);
    expect(readCoreAudio(other, 'ana')).toEqual({ normalization: 'night', equalizer: 'cinema', gainDb: 8 });
    expect(readCoreAudio(other, 'default')).toEqual(night);
    // exportação inclui apenas perfis com áudio não neutro; perfil neutro (Criança) fica de fora
    const doc = JSON.parse(e.export_config()) as { audio_profiles: { profile: string; audio: unknown }[] };
    expect(doc.audio_profiles).toHaveLength(2);
    expect(doc.audio_profiles.some((p) => p.profile === 'Criança')).toBe(false);
    const fresh = make();
    fresh.add_profile('x', 'ANA');
    fresh.dispatch(JSON.stringify({ type: 'import_config', json: JSON.stringify(doc) }));
    expect(readCoreAudio(fresh, 'x')).toEqual({ normalization: 'night', equalizer: 'cinema', gainDb: 8 });
    // remover o perfil apaga a preferência dele
    e.remove_profile('ana');
    expect(JSON.parse(e.user_json()).profiles).toHaveLength(2);
    expect(e.user_json()).not.toContain('cinema');
    expect(() => e.audio_prefs('ana')).toThrow();
  });
});
