// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { MemoryKV, Store } from '../src/core/storage';

describe('restauração dos dados de usuário', () => {
  it('preserva uma cópia exata e impede a persistência após falha do núcleo', () => {
    const kv = new MemoryKV();
    const raw = '{"v":1,"data":{"favorites":"inválido"}}';
    kv.setItem('tarsio:user', raw);
    const store = new Store(kv);
    const writable = store.restoreUser(() => { throw new Error('formato'); }, 123);
    if (writable) store.save('user', {});
    expect(writable).toBe(false);
    expect(kv.getItem('tarsio:user')).toBe(raw);
    expect(kv.getItem('tarsio:user.corrupt.123')).toBe(raw);
  });
  it('preserva envelopes inválidos e de versões futuras', () => {
    for (const raw of ['{bad', '{"v":999,"data":{}}']) {
      const kv = new MemoryKV();
      kv.setItem('tarsio:user', raw);
      expect(new Store(kv).restoreUser(() => {}, 1)).toBe(false);
      expect(kv.getItem('tarsio:user')).toBe(raw);
      expect(kv.getItem('tarsio:user.corrupt.1')).toBe(raw);
    }
  });
  it('autoriza salvar quando o dado é válido ou ainda não existe', () => {
    const kv = new MemoryKV();
    const store = new Store(kv);
    expect(store.restoreUser(() => {}, 1)).toBe(true);
    store.save('user', { favorites: [] });
    let loaded = '';
    expect(store.restoreUser(value => { loaded = value; }, 2)).toBe(true);
    expect(JSON.parse(loaded)).toEqual({ favorites: [] });
  });
});
