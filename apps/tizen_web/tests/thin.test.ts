// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { RecordingController, type RecordingControllerDeps } from '../src/core/recorder';
import { Net, isDesktopShell, isNativeShell } from '../src/core/net';
import { usesSystemKeyboard } from '../src/core/platform';
import { createThinRaw, loadThinCore, thinDevice, thinBridge, thinDeviceClass, thinImageUrl, thinSourceAction, type ThinBridge } from '../src/core/thin';
import { parseDeviceClass, perfProfile } from '../src/core/perf';
import { losesHiddenSecret } from '../src/core/source-edit';
import { imageUrl, setImageUrlRewriter } from '../src/ui/img';
import { PageCache } from '../src/ui/virtual';

/** Ponte simulada: responde no protocolo tipado (`s` texto, `n` número, `b` booleano, `u` indefinido). */
function bridge(replies: Record<string, string>, calls: [string, string][] = []): ThinBridge {
  return { call: (method, args) => { calls.push([method, args]); return replies[method] ?? 'u'; } };
}

describe('casco fino: EngineApi pela ponte nativa', () => {
  it('reconstrói o tipo de cada resposta e envia os argumentos em JSON', () => {
    const calls: [string, string][] = [];
    const raw = createThinRaw(bridge({ snapshot_json: 's{"screen":"home"}', seek_step_ms: 'n5000', has_pin: 'b1', anonymous: 'b0' }, calls));
    expect(raw.snapshot_json()).toBe('{"screen":"home"}');
    expect(raw.seek_step_ms(3)).toBe(5000);
    expect(raw.has_pin()).toBe(true);
    expect(raw.anonymous?.()).toBe(false);
    expect(calls[1]).toEqual(['seek_step_ms', '[3]']);
  });

  it('método não implementado no nativo devolve undefined (neutro)', () => {
    const raw = createThinRaw(bridge({}));
    expect(raw.metadata_get?.('x', 0)).toBeUndefined();
  });

  it('o Core tipado decodifica páginas e itens vindos da ponte', () => {
    const core = loadThinCore(bridge({
      items_page: 's{"total":1,"items":[{"id":"a","kind":"vod","name":"Filme"}]}',
      item: 'snull',
    }));
    expect(core.page('vod', '', 0, 10).items[0].name).toBe('Filme');
    expect(core.item('nenhum')).toBeNull();
  });

  it('a fila de legendas roda na página (é um objeto, não passa pela ponte)', () => {
    const calls: [string, string][] = [];
    const queue = createThinRaw(bridge({}, calls)).subtitle_queue();
    queue.add('Olá', 1000, 2000);
    expect(queue.text_at(1500, 0)).toBe('Olá');
    expect(queue.text_at(2500, 0)).toBe('');
    expect(queue.text_at(1500, 1000)).toBe('');
    queue.clear();
    expect(queue.text_at(1500, 0)).toBe('');
    expect(calls).toHaveLength(0);
  });
});

describe('modo economia (aparelho de pouca RAM)', () => {
  it('o casco informa o perfil e o valor desconhecido vira normal', () => {
    expect(thinDeviceClass(bridge({ device_profile: 'seconomy' }))).toBe('economy');
    expect(thinDeviceClass(bridge({ device_profile: 'snormal' }))).toBe('normal');
    expect(thinDeviceClass(bridge({}))).toBe('normal');
    expect(parseDeviceClass('qualquer')).toBe('normal');
    expect(thinDevice(bridge({ device_profile: 'seconomy;noproxy' }))).toEqual({ cls: 'economy', flags: ['noproxy'] });
  });

  it('economia usa orçamento menor e sem prévia; o normal não muda', () => {
    const normal = perfProfile(false);
    const eco = perfProfile(false, true);
    expect(normal).toMatchObject({ pageSize: 100, maxPages: 12, imgConcurrency: 4, imgCache: 120, coverScale: 1, livePreview: true, economy: false });
    expect(eco.economy).toBe(true);
    expect(eco.livePreview).toBe(false);
    expect(eco.pageSize).toBeLessThan(normal.pageSize);
    expect(eco.imgCache).toBeLessThan(normal.imgCache);
    expect(eco.coverScale).toBeLessThan(1);
    expect(perfProfile(true)).toMatchObject({ pageSize: 40, livePreview: true, economy: false });
  });

  it('capa vai pelo proxy nativo no tamanho exibido; URL local fica como está', () => {
    expect(thinImageUrl('http://h/c/1.jpg?a=b', 150, 2, 1)).toBe('/__proxy?url=' + encodeURIComponent('http://h/c/1.jpg?a=b') + '&w=300');
    expect(thinImageUrl('http://h/c.jpg', 150, 2, 0.75)).toContain('&w=225');
    expect(thinImageUrl('/avatars/1.png', 150, 2, 1)).toBe('/avatars/1.png');
    expect(imageUrl('http://x/y.jpg', 100)).toBe('http://x/y.jpg');
    setImageUrlRewriter((u, w) => u + '#' + w);
    expect(imageUrl('http://x/y.jpg', 100)).toBe('http://x/y.jpg#100');
    setImageUrlRewriter(null);
  });
});

describe('perfil e PIN pela ponte', () => {
  it('erro de método de perfil lança (nunca vira sucesso silencioso)', () => {
    const raw = createThinRaw(bridge({ select_profile_with_pin: 'xPIN inválido', select_profile: 'u' }));
    expect(() => raw.select_profile_with_pin('2', '0000')).toThrow('PIN inválido');
    expect(raw.select_profile('1')).toBeUndefined();
  });

  it('envia os argumentos de troca de perfil em JSON', () => {
    const calls: [string, string][] = [];
    const raw = createThinRaw(bridge({ select_profile_with_pin: 'u' }, calls));
    raw.select_profile_with_pin('3', '1234');
    expect(calls[0]).toEqual(['select_profile_with_pin', '["3","1234"]']);
  });
});

describe('cursor sequencial e versions_ready', () => {
  it('o Core encaminha cursor para items_page e items_page_sorted e lê versions_ready', () => {
    const calls: [string, string][] = [];
    const core = loadThinCore(bridge({
      snapshot_json: 's{"screen":"movies","versions_ready":false,"counts":{"live":0,"vod":2,"series":0}}',
      items_page: 's{"total":2,"items":[{"id":"a","kind":"vod","name":"F1"}],"next":"c1"}',
      items_page_sorted: 's{"total":2,"items":[{"id":"b","kind":"vod","name":"F2"}],"next":"c2"}',
    }, calls));
    expect(core.snapshot().versions_ready).toBe(false);
    const p = core.page('vod', '', 1, 1, 'cur0');
    expect(p.next).toBe('c1');
    expect(calls.find(([m]) => m === 'items_page')?.[1]).toBe('["vod","",1,1,"cur0"]');
    const ps = core.pageSorted('vod', '', 1, 1, 'rating', 70, 'cur1');
    expect(ps.next).toBe('c2');
    expect(calls.find(([m]) => m === 'items_page_sorted')?.[1]).toBe('["vod","",1,1,"rating",70,"cur1"]');
  });

  it('PageCache propaga next em páginas consecutivas e omite quando há salto', () => {
    const seen: { offset: number; cursor?: string }[] = [];
    const cache = new PageCache<{ id: string }>((offset, limit, cursor) => {
      seen.push({ offset, cursor });
      const p = Math.floor(offset / limit);
      return {
        total: 10,
        items: Array.from({ length: limit }, (_, i) => ({ id: `${offset + i}` })),
        next: `cur-${p + 1}`,
      };
    }, 2, 12);
    cache.reset();
    expect(cache.get(0)?.id).toBe('0');
    expect(cache.get(2)?.id).toBe('2');
    expect(cache.get(4)?.id).toBe('4');
    expect(cache.get(8)?.id).toBe('8');
    expect(seen).toEqual([
      { offset: 0, cursor: undefined },
      { offset: 0, cursor: undefined },
      { offset: 2, cursor: 'cur-1' },
      { offset: 4, cursor: 'cur-2' },
      { offset: 8, cursor: undefined },
    ]);
  });
});

describe('computer shell', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('recognizes its own origin on each system, and nothing else', () => {
    for (const location of [
      { origin: 'http://tarsio.localhost', protocol: 'http:', hostname: 'tarsio.localhost' },
      { origin: 'null', protocol: 'tarsio:', hostname: 'localhost' },
    ]) {
      vi.stubGlobal('location', location);
      expect(isDesktopShell()).toBe(true);
      expect(isNativeShell()).toBe(true);
    }
    vi.stubGlobal('location', { origin: 'http://localhost:5173', protocol: 'http:', hostname: 'localhost' });
    expect(isNativeShell()).toBe(false);
  });

  it('offers no recording', () => {
    vi.stubGlobal('location', { origin: 'http://tarsio.localhost', protocol: 'http:', hostname: 'tarsio.localhost' });
    const profiles = JSON.stringify({ active: '1', profiles: [{ id: '1', child: false }] });
    const controller = new RecordingController({ core: { raw: { profiles: () => profiles } } } as unknown as RecordingControllerDeps);
    expect(controller.isFeatureVisible()).toBe(false);
    expect(controller.isRecordingEnabled()).toBe(false);
  });

  it('uses the native core and the native proxy, without the TV on-screen keyboard', () => {
    vi.stubGlobal('location', { origin: 'http://tarsio.localhost', protocol: 'http:', hostname: 'tarsio.localhost' });
    vi.stubGlobal('window', { TarsioCore: { call: () => 'u' } });
    expect(thinBridge()).not.toBeNull();
    expect(new Net().resolve('http://example.invalid/a.png')).toBe('/__proxy?url=http%3A%2F%2Fexample.invalid%2Fa.png');
    expect(usesSystemKeyboard()).toBe(false);
  });
});

describe('casco fino: cadastro de lista', () => {
  it('manda a senha e o arquivo na própria ação e tira a senha da página', () => {
    const secrets = { 'src:a': 'segredo', outra: 'x' };
    const source = { id: 'a', secret_ref: 'src:a' };
    expect(thinSourceAction(source, secrets)).toEqual({ action: { type: 'add_source', source, password: 'segredo' }, secretsChanged: true });
    expect(secrets).toEqual({ outra: 'x' });
    expect(thinSourceAction({ id: 'f' }, secrets, '#EXTM3U').action).toEqual({ type: 'add_source', source: { id: 'f' }, content: '#EXTM3U' });
  });

  it('ação recusada pelo nativo vira erro com o motivo', () => {
    const raw = createThinRaw(bridge({ dispatch: 'edispatch: PIN necessário' }));
    expect(() => raw.dispatch('{}')).toThrow('PIN necessário');
  });
});

describe('casco fino: endereço com senha escondida', () => {
  it('avisa só quando salvar apagaria o que não é mostrado', () => {
    const shown = 'http://u@h.invalid/l.m3u';
    expect(losesHiddenSecret(shown, true, shown)).toBe(false);
    expect(losesHiddenSecret(shown, true, 'http://u@h.invalid/outra.m3u')).toBe(true);
    expect(losesHiddenSecret(shown, true, 'http://u:nova@h.invalid/outra.m3u')).toBe(false);
    expect(losesHiddenSecret(shown, true, 'http://h.invalid/l.m3u?token=abc')).toBe(false);
    expect(losesHiddenSecret(shown, false, 'http://h.invalid/outra.m3u')).toBe(false);
  });
});
