// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it, vi } from 'vitest';
import { EffectExecutor } from '../src/core/effects';
import { Net, NetError, type FetchLike } from '../src/core/net';
import { MemoryKV, Store, loadPrefs } from '../src/core/storage';
import { mapKey, registerTizenKeys, TIZEN_KEYS_TO_REGISTER, RETURN_CODE } from '../src/input/keys';
const { Engine: KeyEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const keyCore = new KeyEngine();
import { allKeys, rowOf } from '../src/ui/strings';
import { computeWindow, itemRange, moveInGrid, PageCache, scrollForRow } from '../src/ui/virtual';
import { alignWindow, slotLayout } from '../src/ui/screens/guide';
import { streamType } from '../src/player/adapter';
import { computeMetrics, keepForKeyboard, rectMapperFor, shouldKeepStageForKeyboard, toScreenRect, viewportSize } from '../src/ui/layout';
import { keepFieldVisible } from '../src/ui/modal';
import { detectWasmFlavor, FEATURE_PROBES, missingWasmFeatures } from '../src/core/wasmfeatures';
import { SEARCH_DEBOUNCE_MS, searchKey } from '../src/ui/screens/search';
import { aboutRows, realignRowFocus } from '../src/ui/screens/settings';
import type { Effect } from '../src/types';

describe('mapa de teclas', () => {
  it('traduz setas, OK e voltar (Return 10009, Backspace, Escape)', () => {
    expect(mapKey(keyCore, { keyCode: 38 })).toBe('up');
    expect(mapKey(keyCore, { keyCode: 40 })).toBe('down');
    expect(mapKey(keyCore, { keyCode: 37 })).toBe('left');
    expect(mapKey(keyCore, { keyCode: 39 })).toBe('right');
    expect(mapKey(keyCore, { keyCode: 13 })).toBe('ok');
    for (const c of [RETURN_CODE, 8, 27]) expect(mapKey(keyCore, { keyCode: c })).toBe('back');
  });

  it('traduz cores, mídia, canal e dígitos', () => {
    expect([403, 404, 405, 406].map((c) => mapKey(keyCore, { keyCode: c }))).toEqual(['red', 'green', 'yellow', 'blue']);
    expect(mapKey(keyCore, { keyCode: 10252 })).toBe('play_pause');
    expect(mapKey(keyCore, { keyCode: 427 })).toBe('ch_up');
    expect(mapKey(keyCore, { keyCode: 428 })).toBe('ch_down');
    expect(mapKey(keyCore, { keyCode: 48 })).toBe('0');
    expect(mapKey(keyCore, { keyCode: 57 })).toBe('9');
    expect(mapKey(keyCore, { keyCode: 101 })).toBe('5'); // teclado numérico
    expect(mapKey(keyCore, { keyCode: 9999 })).toBeNull();
  });

  it('registra as teclas extras via tizen.tvinputdevice quando disponível', () => {
    const registered: string[] = [];
    const n = registerTizenKeys({ tvinputdevice: { registerKey: (k: string) => void registered.push(k) } });
    expect(n).toBe(TIZEN_KEYS_TO_REGISTER.length);
    expect(registered).toContain('ColorF0Red');
    expect(registered).toContain('ChannelUp');
    expect(registerTizenKeys(undefined)).toBe(0);
  });
});

describe('virtualização', () => {
  it('renderiza só a janela visível em 100k itens', () => {
    const w = computeWindow(50_000 * 76, 820, 76, 100_000, 2);
    expect(w.endRow - w.firstRow).toBeLessThan(20);
    expect(w.firstRow).toBeGreaterThan(49_990);
    const { from, to } = itemRange(computeWindow(0, 900, 430, 25_000, 1), 4, 100_000);
    expect(from).toBe(0);
    expect(to).toBeLessThanOrEqual(4 * 5);
  });

  it('limita a janela nas bordas e com lista vazia', () => {
    expect(computeWindow(0, 800, 76, 0)).toEqual({ firstRow: 0, endRow: 0, rows: 0 });
    const w = computeWindow(1e9, 800, 76, 10, 2);
    expect(w.endRow).toBe(10);
    expect(w.firstRow).toBeLessThanOrEqual(w.endRow);
  });

  it('rola o mínimo para manter o foco visível', () => {
    expect(scrollForRow(0, 0, 800, 100, 50)).toBe(0);
    expect(scrollForRow(30, 0, 800, 100, 50, 1)).toBe((30 + 1 + 1) * 100 - 800);
    expect(scrollForRow(49, 0, 800, 100, 50)).toBe(50 * 100 - 800);
  });

  it('navega em grade com bordas e última linha incompleta', () => {
    expect(moveInGrid(0, 'left', 4, 10)).toBeNull();
    expect(moveInGrid(3, 'right', 4, 10)).toBeNull();
    expect(moveInGrid(1, 'down', 4, 10)).toBe(5);
    expect(moveInGrid(7, 'down', 4, 10)).toBe(9); // vai ao último item
    expect(moveInGrid(9, 'down', 4, 10)).toBeNull();
    expect(moveInGrid(5, 'up', 4, 10)).toBe(1);
  });

  it('PageCache busca por blocos e descarta os mais antigos', () => {
    const calls: number[] = [];
    const cache = new PageCache<number>(
      (off, lim) => {
        calls.push(off);
        const items = Array.from({ length: Math.min(lim, 1000 - off) }, (_, i) => off + i);
        return { total: 1000, items };
      },
      100,
      2,
    );
    cache.reset();
    expect(cache.get(5)).toBe(5);
    expect(cache.get(250)).toBe(250);
    expect(cache.get(7)).toBe(7); // ainda em cache
    expect(cache.get(999)).toBe(999);
    expect(cache.cachedPages()).toBe(2);
    expect(cache.get(5000)).toBeUndefined();
  });
});

describe('guia', () => {
  it('alinha a janela e posiciona programas', () => {
    expect(alignWindow(3600 * 10 + 900) % 1800).toBe(0);
    expect(slotLayout({ s: 0, e: 100 }, 1000)).toBeNull();
    const l = slotLayout({ s: 900, e: 4500 }, 1800)!;
    expect(l.left).toBe(0);
    expect(l.width).toBeGreaterThan(0);
    // a escala da linha do tempo acompanha a largura da janela: meia hora a 4 px por minuto
    expect(slotLayout({ s: 1800, e: 3600 }, 1800, 4)).toEqual({ left: 0, width: 116 });
  });
});

describe('player', () => {
  it('detecta o tipo de fluxo', () => {
    expect(streamType('http://x/a/index.m3u8?t=1')).toBe('hls');
    expect(streamType('http://x/live/u/p/12.ts')).toBe('ts');
    expect(streamType('http://x/live/u/p/12')).toBe('ts');
    expect(streamType('http://x/movie/a.mp4')).toBe('file');
  });

  it('detecta o tipo pela URL original quando passa pelo proxy de desenvolvimento', () => {
    const p = (u: string) => `/__proxy?url=${encodeURIComponent(u)}&ua=Tarsio`;
    expect(streamType(p('http://srv/live/u/p/12.m3u8'))).toBe('hls');
    expect(streamType(p('http://srv/hls/abc/index.m3u8?token=1'))).toBe('hls');
    expect(streamType(`/__proxy?ua=x&url=${encodeURIComponent('http://srv/a/b.m3u8')}`)).toBe('hls');
    expect(streamType(p('http://srv/live/u/p/12.ts'))).toBe('ts');
    expect(streamType(p('http://srv/movie/u/p/1.mp4'))).toBe('file');
  });

  it('o vídeo HTML5 recebe retângulo em coordenadas base; só o AVPlay converte para a tela', () => {
    const m = computeMetrics(1280, 720); // escala 2/3
    const r = { x: 300, y: 150, w: 960, h: 540 };
    expect(rectMapperFor('html5', () => m)(r)).toEqual(r);
    expect(rectMapperFor('avplay', () => m)(r)).toEqual({ x: 200, y: 100, w: 640, h: 360 });
  });
});

describe('layout', () => {
  it('escala 1920x1080 e converte retângulos para o vídeo nativo', () => {
    const m = computeMetrics(1280, 720);
    expect(m.scale).toBeCloseTo(2 / 3);
    expect(toScreenRect({ x: 0, y: 0, w: 1920, h: 1080 }, m)).toEqual({ x: 0, y: 0, w: 1280, h: 720 });
    const wide = computeMetrics(2000, 720);
    expect(wide.offsetX).toBeGreaterThan(0);
  });

  it('não reescala o palco quando o teclado virtual encolhe a janela', () => {
    const full = { w: 1920, h: 1080 };
    expect(keepForKeyboard(full, { w: 1920, h: 540 }, true)).toBe(true);
    expect(keepForKeyboard(full, { w: 1920, h: 540 }, false)).toBe(false); // sem campo de texto: é redimensionamento de verdade
    expect(keepForKeyboard(full, { w: 1280, h: 540 }, true)).toBe(false); // largura mudou: janela mudou
    expect(keepForKeyboard(null, { w: 1920, h: 540 }, true)).toBe(false); // primeira medida
  });

  it('no celular (fluid UI) deixa o palco acompanhar o encolhimento do teclado; na TV/palco fixo mantém', () => {
    const tv = { w: 1920, h: 1080 };
    const phone = { w: 412, h: 839 };
    expect(shouldKeepStageForKeyboard(tv, { w: 1920, h: 540 }, true, false, false)).toBe(true);
    expect(shouldKeepStageForKeyboard(phone, { w: 412, h: 527 }, true, false, true)).toBe(false);
    expect(shouldKeepStageForKeyboard({ w: 863, h: 360 }, { w: 863, h: 180 }, true, false, true)).toBe(false);
    expect(shouldKeepStageForKeyboard(phone, { w: 412, h: 527 }, true, true, true)).toBe(false);
  });

  it('rolagem de modal com teclado mantém campo ativo e botão confirmar visíveis sem tirar o campo do topo', () => {
    const mk = (top: number, bottom: number, scrollTop = 0, clientHeight = bottom - top) => ({
      scrollTop,
      clientHeight,
      getBoundingClientRect: () => ({ top, bottom, height: bottom - top }),
    });
    // Caso 1: botão confirmar caiu abaixo da área visível, e há folga acima do campo para rolar ambos à vista
    const modal = mk(20, 480, 0, 460) as unknown as HTMLElement;
    const field = mk(220, 264) as unknown as HTMLElement;
    const submit = mk(490, 534) as unknown as HTMLElement;
    keepFieldVisible(modal, field, submit);
    expect(modal.scrollTop).toBe(62);

    // Caso 2: modal curto (celular deitado com teclado): mantém o campo ativo visível sem empurrá-lo para fora
    const shortModal = mk(10, 170, 0, 160) as unknown as HTMLElement;
    const lowField = mk(80, 124) as unknown as HTMLElement;
    const farSubmit = mk(260, 304) as unknown as HTMLElement;
    keepFieldVisible(shortModal, lowField, farSubmit);
    expect(shortModal.scrollTop).toBe(62);

    // Caso 3: campo ficou acima do topo visível após rolagem anterior -> sobe até ficar visível
    const upModal = mk(20, 300, 100, 280) as unknown as HTMLElement;
    const aboveField = mk(-10, 34) as unknown as HTMLElement;
    keepFieldVisible(upModal, aboveField, null);
    expect(upModal.scrollTop).toBe(62);
  });

  it('ignora a medida provisória da janela no primeiro boot da TV', () => {
    const full = { w: 1920, h: 1080 };
    // janela já montada: vale a medida da janela
    expect(viewportSize({ w: 1280, h: 720 }, full, full)).toEqual({ w: 1280, h: 720 });
    // janela provisória (palco ficaria numa faixa de ~25% da tela): cai para o documento ou a tela
    expect(viewportSize({ w: 480, h: 270 }, { w: 1920, h: 1080 }, full)).toEqual(full);
    expect(viewportSize({ w: 1920, h: 300 }, { w: 0, h: 0 }, full)).toEqual(full);
    // nada plausível: a maior medida, ou a base se tudo for zero
    expect(viewportSize({ w: 0, h: 0 }, { w: 0, h: 0 }, { w: 0, h: 0 })).toEqual({ w: 1920, h: 1080 });
  });
});

describe('textos', () => {
  it('todas as chaves têm pt-BR, en e es', () => {
    for (const k of allKeys()) {
      const r = rowOf(k)!;
      expect(r.length).toBe(3);
      for (const t of r) expect(t.trim().length, k).toBeGreaterThan(0);
    }
  });

  it('tela Sobre cita LGPL-2.1, fonte no GitHub e Apache-2.0 nos três idiomas e aparece só no casco Android', () => {
    const r = rowOf('ffmpeg.about')!;
    expect(r.length).toBe(3);
    for (const t of r) {
      expect(t).toContain('FFmpeg');
      expect(t).toContain('LGPL-2.1-or-later');
      expect(t).toContain('Apache-2.0');
      expect(t).toContain('decoder_ffmpeg');
      expect(t).toContain('https://github.com/gustavohpinheiro/Tarsio');
      expect(t).toContain('COPYING.LGPLv2.1');
    }
    const counts = { live: 1, vod: 2, series: 3 };
    vi.stubGlobal('location', { origin: 'file://' });
    try {
      const tizenLabels = aboutRows(counts, () => undefined).map((x) => x.label);
      expect(tizenLabels.some((l) => l.includes('FFmpeg'))).toBe(false);

      vi.stubGlobal('location', { origin: 'http://tarsio.localhost' });
      const desktopLabels = aboutRows(counts, () => undefined).map((x) => x.label);
      expect(desktopLabels.some((l) => l.includes('libmpv') && l.includes('THIRD_PARTY_NOTICES.md'))).toBe(true);
      expect(desktopLabels.some((l) => l.includes('decoder_ffmpeg'))).toBe(false);

      vi.stubGlobal('location', { origin: 'https://appassets.androidplatform.net' });
      const androidLabels = aboutRows(counts, () => undefined).map((x) => x.label);
      expect(androidLabels.some((l) => l.includes('FFmpeg') && l.includes('https://github.com/gustavohpinheiro/Tarsio'))).toBe(true);
      expect(androidLabels.some((l) => l.includes('DRM') && l.includes('GPL-3.0-or-later'))).toBe(true);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe('armazenamento versionado', () => {
  it('guarda, migra e ignora versões futuras', () => {
    const kv = new MemoryKV();
    const s = new Store(kv);
    expect(s.load('x', 7)).toBe(7);
    s.save('x', { a: 1 });
    expect(s.load('x', null)).toEqual({ a: 1 });
    kv.setItem('tarsio:fut', JSON.stringify({ v: 99, data: 'novo' }));
    expect(s.load('fut', 'padrão')).toBe('padrão');
    kv.setItem('tarsio:lixo', '{não é json');
    expect(s.load('lixo', 'ok')).toBe('ok');
  });
});

function resp(body: string, ok = true, status = 200): ReturnType<FetchLike> {
  const bytes = new TextEncoder().encode(body);
  return Promise.resolve({
    ok,
    status,
    headers: { get: () => String(bytes.length) },
    body: null,
    arrayBuffer: () => Promise.resolve(bytes.buffer.slice(0) as ArrayBuffer),
  });
}

describe('rede (fetch simulado)', () => {
  it('baixa bytes e usa o proxy somente em DEV', async () => {
    const urls: string[] = [];
    const f: FetchLike = (u) => {
      urls.push(u);
      return resp('#EXTM3U');
    };
    const prod = new Net({ fetchImpl: f, dev: false });
    expect(new TextDecoder().decode(await prod.fetchBytes('http://a/b.m3u'))).toBe('#EXTM3U');
    const dev = new Net({ fetchImpl: f, dev: true });
    await dev.fetchBytes('http://a/b.m3u', { userAgent: 'UA x' });
    expect(urls[0]).toBe('http://a/b.m3u');
    expect(urls[1]).toBe('/__proxy?url=http%3A%2F%2Fa%2Fb.m3u&ua=UA%20x');
    expect(() => prod.devFileUrl('/x.m3u')).toThrow(NetError);
    expect(dev.devFileUrl('C:/x.m3u')).toBe('/__dev/file?path=C%3A%2Fx.m3u');
  });

  it('classifica erro HTTP e tempo esgotado', async () => {
    const bad = new Net({ fetchImpl: () => resp('', false, 503) });
    await expect(bad.fetchBytes('http://a')).rejects.toMatchObject({ kind: 'http', status: 503 });
    const slow = new Net({
      fetchImpl: (_u, init) =>
        new Promise((_res, rej) => {
          init?.signal?.addEventListener('abort', () => rej(new Error('abort')));
        }),
    });
    await expect(slow.fetchBytes('http://a', { timeoutMs: 20 })).rejects.toMatchObject({ kind: 'timeout' });
  });
});

describe('executor de efeitos', () => {
  function setup(refresh: () => Promise<unknown>) {
    const store = new Store(new MemoryKV());
    const played: string[] = [];
    const dispatched: Record<string, unknown>[] = [];
    const toasts: string[] = [];
    const core = {
      dispatch: (a: Record<string, unknown>) => {
        dispatched.push(a);
        return [] as Effect[];
      },
      snapshot: () => ({ sources: [] }),
    };
    const ex = new EffectExecutor({
      core: core as never,
      store,
      loader: { refresh, forget: () => undefined } as never,
      player: { play: (_s, url) => void played.push(url), stop: () => undefined },
      onChange: () => undefined,
      toast: (t) => void toasts.push(t),
      failText: (n, e) => `${n}: ${e}`,
    });
    return { ex, store, played, dispatched, toasts };
  }

  it('persiste configurações e fontes e inicia a reprodução', () => {
    const { ex, store, played } = setup(() => Promise.resolve());
    ex.execute([
      { type: 'persist_settings', settings: { light_mode: true } },
      { type: 'persist_sources', sources: [{ id: 's1' } as never] },
      { type: 'play', session: 1, url: 'http://x/1.m3u8', headers: {} },
    ]);
    expect(store.load('settings', null)).toEqual({ light_mode: true });
    expect(store.load<unknown[]>('sources', [])).toHaveLength(1);
    expect(played).toEqual(['http://x/1.m3u8']);
  });

  it('atualiza fontes diferentes em sequência', async () => {
    const order: string[] = [];
    let release: (() => void) | undefined;
    const refresh = vi.fn(async (source: { id: string }) => {
      order.push(source.id);
      if (source.id === 'a') await new Promise<void>((resolve) => { release = resolve; });
    });
    const { ex } = setup(refresh as unknown as () => Promise<unknown>);
    const a = ex.fetchSource({ id: 'a', name: 'A' } as never);
    const b = ex.fetchSource({ id: 'b', name: 'B' } as never);
    await Promise.resolve();
    expect(order).toEqual(['a']);
    release?.();
    await Promise.all([a, b]);
    expect(order).toEqual(['a', 'b']);
  });

  it('falha de fonte vira ação do núcleo e aviso, sem duplicar pedidos em andamento', async () => {
    const refresh = vi.fn(() => Promise.reject(new Error('HTTP 500')));
    const { ex, store, dispatched, toasts } = setup(refresh);
    const src = { id: 's1', name: 'Lista' } as never;
    const p1 = ex.fetchSource(src);
    const p2 = ex.fetchSource(src);
    await Promise.all([p1, p2]);
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(dispatched).toContainEqual({ type: 'source_fetch_failed', source_id: 's1' });
    expect(toasts[0]).toBe('Lista: HTTP 500');
    expect(store.load<Record<string, { last: number; failures: number }>>('source_attempts', {}).s1).toMatchObject({ failures: 1, last: expect.any(Number) });
    expect(ex.isLoading()).toBe(false);
  });

  it('config_imported no casco fino não chama fetchSource, mas mantém aviso !secret', async () => {
    const refresh = vi.fn(() => Promise.resolve());
    const store = new Store(new MemoryKV());
    const toasts: string[] = [];
    const sources = [
      { id: 'm1', name: 'M3U', kind: 'm3u_url', url: 'http://x/a.m3u' },
      { id: 'xt1', name: 'Xtream', kind: 'xtream', url: 'http://x' },
    ];
    const ex = new EffectExecutor({
      core: { raw: {}, dispatch: () => [], snapshot: () => ({ screen: 'settings', sources }) } as never,
      store,
      loader: { refresh, forget: () => undefined } as never,
      player: { play: () => undefined, stop: () => undefined },
      onChange: () => undefined,
      toast: (t) => void toasts.push(t),
      failText: (n, e) => `${n}: ${e}`,
    });
    const prevWin = (globalThis as { window?: unknown }).window;
    const prevLoc = (globalThis as { location?: unknown }).location;
    try {
      (globalThis as { location?: unknown }).location = { origin: 'https://appassets.androidplatform.net' };
      (globalThis as { window?: unknown }).window = { TarsioCore: { call: () => 'u' } };
      ex.execute([{
        type: 'config_imported',
        sources: [{ id: 'm1', secret_required: false }, { id: 'xt1', secret_required: true }],
      }]);
      await Promise.resolve();
      expect(refresh).not.toHaveBeenCalled();
      expect(store.load('source_attempts', null)).toBeNull();
      expect(toasts).toEqual(['!secret']);
    } finally {
      if (prevWin === undefined) delete (globalThis as { window?: unknown }).window;
      else (globalThis as { window?: unknown }).window = prevWin;
      if (prevLoc === undefined) delete (globalThis as { location?: unknown }).location;
      else (globalThis as { location?: unknown }).location = prevLoc;
    }
  });
});

describe('detecção de WebAssembly (build moderno x legado)', () => {
  it('motor completo (Node atual) => moderno; sem WebAssembly => none', () => {
    expect(missingWasmFeatures(WebAssembly)).toEqual([]);
    expect(detectWasmFlavor(WebAssembly)).toBe('modern');
    expect(detectWasmFlavor(null)).toBe('none');
  });

  it('motor MVP (rejeita os módulos de teste) => legado, listando o que falta', () => {
    const mvpOnly = { validate: () => false };
    expect(detectWasmFlavor(mvpOnly)).toBe('legacy');
    expect(missingWasmFeatures(mvpOnly)).toEqual(Object.keys(FEATURE_PROBES));
    // basta faltar um recurso (ex.: reference-types em Chromium 85)
    const semRefTypes = { validate: (b: BufferSource) => Array.from(b as Uint8Array).join() !== FEATURE_PROBES['reference-types'].join() };
    expect(detectWasmFlavor(semRefTypes)).toBe('legacy');
    expect(missingWasmFeatures(semRefTypes)).toEqual(['reference-types']);
  });

  it('os módulos de teste são WebAssembly válido (cabeçalho e seções)', () => {
    for (const bytes of Object.values(FEATURE_PROBES)) {
      expect(bytes.slice(0, 8)).toEqual([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]);
    }
  });
});

describe('busca: não reexecutar consulta repetida', () => {
  it('a chave ignora espaços extras e muda com o catálogo', () => {
    const c = { live: 3, vod: 2, series: 1 };
    expect(searchKey('  casa   grande ', c)).toBe(searchKey('casa grande', c));
    expect(searchKey('casa', c)).not.toBe(searchKey('casa g', c));
    expect(searchKey('casa', c)).not.toBe(searchKey('casa', { ...c, series: 2 }));
    expect(SEARCH_DEBOUNCE_MS).toBeGreaterThanOrEqual(100);
  });
});

describe('configurações: foco da lista de linhas', () => {
  it('troca de seção começa na primeira linha acionável', () => {
    expect(realignRowFocus(['a', 'b'], 1, ['Nenhuma fonte', '+ M3U', '+ Xtream'], [false, true, true], true)).toBe(1);
  });

  it('fonte adicionada: mantém a mesma linha pelo rótulo, sem desalinhar', () => {
    const antes = ['Nenhuma fonte', '+ M3U', '+ Xtream'];
    const depois = ['Minha lista', '+ M3U', '+ Xtream'];
    // focado em "+ Xtream" (índice 2): continua nele depois que a lista muda
    expect(realignRowFocus(antes, 2, depois, [true, true, true], false)).toBe(2);
    // a linha focada desapareceu: cai no índice limitado se acionável, senão na primeira acionável
    expect(realignRowFocus(antes, 0, depois, [true, true, true], false)).toBe(0);
    expect(realignRowFocus(['x', 'y', 'z', 'w'], 3, ['n', '+ M3U'], [false, true], false)).toBe(1);
    expect(realignRowFocus(['x'], 0, [], [], false)).toBe(0);
  });

  it('Down x3 numa lista com 1 fonte percorre as linhas na ordem certa', () => {
    const rows = ['Fonte', '+ M3U (URL)', '+ M3U (arquivo)', '+ Xtream'];
    let idx = realignRowFocus([], 0, rows, [true, true, true, true], true);
    expect(idx).toBe(0);
    for (let i = 0; i < 3; i++) idx = Math.min(rows.length - 1, idx + 1);
    expect(rows[idx]).toBe('+ Xtream');
  });
});

it('migra aspecto legado para preferências sem sobrescrever envelope futuro', () => {
  const kv = new MemoryKV(); const store = new Store(kv);
  kv.setItem('tarsio:aspect','4:3'); expect(loadPrefs(store).aspect).toBe('4:3');
  expect(kv.getItem('tarsio:aspect')).toBeNull(); expect(store.load<{aspect:string}>('prefs',{aspect:''}).aspect).toBe('4:3');
  kv.setItem('tarsio:prefs', JSON.stringify({v:999,data:{aspect:'auto'}})); kv.setItem('tarsio:aspect','21:9');
  loadPrefs(store); expect(JSON.parse(kv.getItem('tarsio:prefs')!).v).toBe(999); expect(kv.getItem('tarsio:aspect')).toBe('21:9');
});
