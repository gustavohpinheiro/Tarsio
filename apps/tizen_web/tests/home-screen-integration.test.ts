// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  buildSmartHubPreviewPayload,
  canPublishSmartHubPreview,
  parseSmartHubActionData,
  SmartHubPreviewController,
  type SmartHubBuildInput,
} from '../src/core/smart-hub-preview';
import { DEFAULT_PREFS } from '../src/core/storage';
import { createThinRaw, type ThinBridge } from '../src/core/thin';
import { applySmartHubPreviewConfig } from '../scripts/package-tizen.mjs';
import type { ResumeEntry } from '../src/core/resume';
import type { Item } from '../src/types';
import { App } from '../src/ui/app';

function makeInput(overrides: Partial<SmartHubBuildInput> = {}): SmartHubBuildInput {
  const entries: ResumeEntry[] = [
    { id: 'm1', kind: 'vod', name: 'Filme Aberto', img: 'https://img.example/m1.jpg', pos: 120, dur: 1200, at: 100 },
    {
      id: 'ep:s1:1',
      kind: 'episode',
      name: 'Piloto',
      series: 'Série Livre',
      seriesId: 's1',
      season: 1,
      number: 1,
      img: 'https://img.example/s1.jpg',
      pos: 300,
      dur: 2400,
      at: 200,
    },
  ];
  const items: Record<string, Item> = {
    m1: { id: 'm1', kind: 'vod', name: 'Filme Aberto', cat: 'acao', cover: 'https://img.example/m1.jpg' },
    s1: { id: 's1', kind: 'series', name: 'Série Livre', cat: 'drama', cover: 'https://img.example/s1.jpg' },
    'ep:s1:1': { id: 'ep:s1:1', kind: 'episode', name: 'Piloto', series: 's1', season: 1, number: 1, cover: 'https://img.example/ep1.jpg' },
  };
  return {
    policy: {
      enabled: true,
      authPending: false,
      activeProfileHasPin: false,
      anonymous: false,
      showImages: true,
    },
    sectionTitle: 'Continuar assistindo',
    entries,
    resolveItem: (id) => items[id] ?? null,
    canAccessResume: () => true,
    lockedVodCategories: new Set(),
    lockedSeriesCategories: new Set(),
    ...overrides,
  };
}

describe('Tizen Smart Hub Preview (atrás de opção desligada)', () => {
  it('fica desligado por padrão nas preferências e no config.xml público', () => {
    expect(DEFAULT_PREFS.smartHubPreview).toBe(false);
    const configXml = readFileSync(resolve(import.meta.dirname, '../tizen/config.xml'), 'utf8');
    expect(configXml).not.toContain('tizen:service');
    expect(configXml).not.toContain('use.preview');

    const defaultOut = applySmartHubPreviewConfig(configXml, false);
    expect(defaultOut).not.toContain('tizen:service');
    expect(defaultOut).not.toContain('use.preview');

    const partnerOut = applySmartHubPreviewConfig(configXml, true);
    expect(partnerOut).toContain('http://samsung.com/tv/metadata/use.preview');
    expect(partnerOut).toContain('value="bg_service"');
    expect(partnerOut).toContain('<tizen:service id="TarsioIPTV.bg_service"');
    expect(partnerOut).toContain('reload="disable"');
  });

  it('monta JSON oficial da Samsung com tiles de continuar assistindo e imagens conhecidas', () => {
    const payload = buildSmartHubPreviewPayload(makeInput());
    expect(payload.sections).toHaveLength(1);
    expect(payload.sections[0].title).toBe('Continuar assistindo');
    expect(payload.sections[0].position).toBe(1);
    expect(payload.sections[0].tiles).toEqual([
      {
        title: 'Filme Aberto',
        image_url: 'https://img.example/m1.jpg',
        image_ratio: '2by3',
        action_data: JSON.stringify({ kind: 'vod', id: 'm1' }),
        is_playable: true,
        position: 1,
      },
      {
        title: 'Série Livre',
        subtitle: 'S1E1 · Piloto',
        image_url: 'https://img.example/ep1.jpg',
        image_ratio: '2by3',
        action_data: JSON.stringify({ kind: 'episode', id: 'ep:s1:1', seriesId: 's1' }),
        is_playable: true,
        position: 2,
      },
    ]);
  });

  it('respeita opção desligada, PIN no perfil, autenticação pendente e modo anônimo', () => {
    expect(buildSmartHubPreviewPayload(makeInput({
      policy: { enabled: false, authPending: false, activeProfileHasPin: false, anonymous: false, showImages: true },
    }))).toEqual({ sections: [] });
    expect(buildSmartHubPreviewPayload(makeInput({
      policy: { enabled: true, authPending: true, activeProfileHasPin: false, anonymous: false, showImages: true },
    }))).toEqual({ sections: [] });
    expect(buildSmartHubPreviewPayload(makeInput({
      policy: { enabled: true, authPending: false, activeProfileHasPin: true, anonymous: false, showImages: true },
    }))).toEqual({ sections: [] });
    expect(buildSmartHubPreviewPayload(makeInput({
      policy: { enabled: true, authPending: false, activeProfileHasPin: false, anonymous: true, showImages: true },
    }))).toEqual({ sections: [] });
    expect(canPublishSmartHubPreview({ enabled: true, authPending: false, activeProfileHasPin: false, anonymous: false, showImages: false })).toBe(true);
  });

  it('filtra categorias bloqueadas por PIN e itens não liberados para perfil infantil mesmo com sessão liberada', () => {
    const payload = buildSmartHubPreviewPayload(makeInput({
      canAccessResume: (id) => id === 'm1',
      lockedVodCategories: new Set(['acao']),
    }));
    expect(payload).toEqual({ sections: [] });

    const onlyEpisode = buildSmartHubPreviewPayload(makeInput({
      lockedVodCategories: new Set(['acao']),
      lockedSeriesCategories: new Set(),
    }));
    expect(onlyEpisode.sections[0].tiles.map((t) => t.title)).toEqual(['Série Livre']);

    const blockedSeries = buildSmartHubPreviewPayload(makeInput({
      lockedSeriesCategories: new Set(['drama']),
    }));
    expect(blockedSeries.sections[0].tiles.map((t) => t.title)).toEqual(['Filme Aberto']);
  });

  it('não publica sem imagem HTTP(S) conhecida nem faz rede (modo leve oculta imagens)', () => {
    const noImgs = buildSmartHubPreviewPayload(makeInput({
      policy: { enabled: true, authPending: false, activeProfileHasPin: false, anonymous: false, showImages: false },
    }));
    expect(noImgs).toEqual({ sections: [] });

    const badUrl = buildSmartHubPreviewPayload(makeInput({
      entries: [{ id: 'm1', kind: 'vod', name: 'Local', img: '/local.png', pos: 60, dur: 600, at: 1 }],
      resolveItem: () => ({ id: 'm1', kind: 'vod', name: 'Local', cover: 'file:///local.png' }),
    }));
    expect(badUrl).toEqual({ sections: [] });
  });

  it('controlador contem acrescimos e reordenacoes por 10 min mas publica na hora em remocao, troca de perfil ou mudanca de acesso', () => {
    const published: { json: string; clear: boolean }[] = [];
    let now = 1_000_000;
    const ctrl = new SmartHubPreviewController({ publish: (json, clear) => published.push({ json, clear }) }, () => now);
    const e1: ResumeEntry = { id: 'm1', kind: 'vod', name: 'Filme Aberto', img: 'https://img.example/m1.jpg', pos: 120, dur: 1200, at: 100 };
    const e2: ResumeEntry = { id: 'm2', kind: 'vod', name: 'Filme Extra', img: 'https://img.example/m2.jpg', pos: 60, dur: 1200, at: 200 };
    const items: Record<string, Item> = {
      m1: { id: 'm1', kind: 'vod', name: 'Filme Aberto', cat: 'acao', cover: 'https://img.example/m1.jpg' },
      m2: { id: 'm2', kind: 'vod', name: 'Filme Extra', cat: 'acao', cover: 'https://img.example/m2.jpg' },
    };
    const basePolicy = {
      enabled: true, authPending: false, activeProfileHasPin: false, anonymous: false, showImages: true,
      profileId: 'p1', child: false, accessKey: '1:;',
    };

    expect(ctrl.sync(makeInput({ policy: basePolicy, entries: [e1], resolveItem: (id) => items[id] ?? null }))).toBe(true);
    expect(published).toHaveLength(1);
    expect(published[0].clear).toBe(false);

    // Acréscimo dentro de 10 min respeita o limite
    now += 60_000;
    expect(ctrl.sync(makeInput({ policy: basePolicy, entries: [e2, e1], resolveItem: (id) => items[id] ?? null }))).toBe(false);
    expect(published).toHaveLength(1);

    // Após 10 min publica acréscimo [e2, e1]
    now += 10 * 60_000;
    expect(ctrl.sync(makeInput({ policy: basePolicy, entries: [e2, e1], resolveItem: (id) => items[id] ?? null }))).toBe(true);
    expect(published).toHaveLength(2);

    // Reordenação dentro de 10 min ([e2, e1] -> [e1, e2], sem saídas) respeita o limite
    now += 30_000;
    expect(ctrl.sync(makeInput({ policy: basePolicy, entries: [e1, e2], resolveItem: (id) => items[id] ?? null }))).toBe(false);
    expect(published).toHaveLength(2);

    // Remoção de tile sem mudança de accessKey ([e2, e1] -> [e1]) publica NA HORA sem esperar 10 min
    now += 5_000;
    expect(ctrl.sync(makeInput({ policy: basePolicy, entries: [e1], resolveItem: (id) => items[id] ?? null }))).toBe(true);
    expect(published).toHaveLength(3);
    expect(JSON.parse(published[2].json).sections[0].tiles).toHaveLength(1);

    // Remoção / ocultação por accessKey ([e1] + categoria fechada) publica NA HORA sem esperar 10 min
    now += 5_000;
    expect(ctrl.sync(makeInput({
      policy: { ...basePolicy, accessKey: '2:acao;' },
      entries: [e2, e1],
      resolveItem: (id) => items[id] ?? null,
    }))).toBe(true);
    expect(published).toHaveLength(4);

    // Troca de perfil adulto -> infantil sem PIN (mesmo sem esvaziar) publica NA HORA
    now += 5_000;
    expect(ctrl.sync(makeInput({
      policy: { ...basePolicy, profileId: 'kids', child: true, accessKey: '3:acao;' },
      entries: [e2],
      resolveItem: (id) => items[id] ?? null,
    }))).toBe(true);
    expect(published).toHaveLength(5);

    // Bloqueio / PIN limpa imediatamente {"sections":[]} sem esperar 10 min
    now += 5_000;
    expect(ctrl.sync(makeInput({
      policy: { ...basePolicy, profileId: 'kids', child: true, activeProfileHasPin: true, accessKey: '4:acao;' },
      entries: [e2],
      resolveItem: (id) => items[id] ?? null,
    }))).toBe(true);
    expect(published).toHaveLength(6);
    expect(published[5]).toEqual({ json: '{"sections":[]}', clear: true });
  });

  it('valida action_data de appcontrol sem aceitar payloads malformados', () => {
    expect(parseSmartHubActionData('{"kind":"vod","id":"m1"}')).toEqual({ kind: 'vod', id: 'm1' });
    expect(parseSmartHubActionData('{"kind":"episode","id":"ep:s1:1","seriesId":"s1"}')).toEqual({
      kind: 'episode',
      id: 'ep:s1:1',
      seriesId: 's1',
    });
    expect(parseSmartHubActionData('{"kind":"live","id":"c1"}')).toBeNull();
    expect(parseSmartHubActionData('{"kind":"vod","id":""}')).toBeNull();
    expect(parseSmartHubActionData('invalido')).toBeNull();
    expect(parseSmartHubActionData(null)).toBeNull();
  });
});

describe('casco fino Android: deep link da tela inicial pela ponte', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('encaminha o perfil da resolução, o descarte e a atualização', () => {
    const calls: [string, string][] = [];
    const bridge: ThinBridge = {
      call: (m, a) => {
        calls.push([m, a]);
        if (m === 'take_home_link') return 'starsio://home/MOVIE/s1/m1?mode=play';
        if (m === 'resolve_home_link') return 's{"status":"ok","action":"play","item":{"id":"m1","kind":"vod","name":"Filme"}}';
        if (m === 'discard_home_link') return 'b1';
        return 'u';
      },
    };
    const raw = createThinRaw(bridge);
    const uri = raw.take_home_link?.();
    expect(uri).toBe('tarsio://home/MOVIE/s1/m1?mode=play');
    const resolved = JSON.parse(raw.resolve_home_link?.(uri!, '', '1') ?? '{}');
    expect(resolved).toMatchObject({ status: 'ok', action: 'play', item: { id: 'm1', kind: 'vod' } });
    expect(raw.discard_home_link?.()).toBe(true);
    raw.home_refresh?.();
    expect(calls).toEqual([
      ['take_home_link', '[]'], ['resolve_home_link', JSON.stringify([uri, '', '1'])],
      ['discard_home_link', '[]'], ['home_refresh', '[]'],
    ]);
  });

  function homeLinkApp(authPending = false) {
    vi.stubGlobal('location', { origin: 'https://appassets.androidplatform.net' });
    vi.stubGlobal('window', { TarsioCore: { call: vi.fn() }, setTimeout });
    const uri = 'tarsio://home/MOVIE/s1/m1';
    const resolveLink = vi.fn((_uri: string, pin: string, _profile: string) => pin
      ? '{"status":"ok","action":"play","item":{"id":"m1"}}'
      : '{"status":"pin_required"}');
    const discard = vi.fn();
    const take = vi.fn(() => uri);
    const modalPin = vi.fn((_title: string, _submit: (pin: string) => unknown, _min: number, _max: number, _cancel: () => void) => {});
    const app = Object.assign(Object.create(App.prototype) as Pick<App, 'selectProfile' | 'playItem'> & {
      handleHomeLink(): Promise<void>;
      dropHomeLinkForProfile(profile: string): void;
    }, {
      homeLinkRunning: false, homeLinkId: 0, pendingHomeLink: null,
      core: { raw: {
        profiles: () => JSON.stringify({ active: '1', auth_pending: authPending, profiles: [{ id: '1', has_pin: true }] }),
        take_home_link: take, resolve_home_link: resolveLink, discard_home_link: discard,
      } },
      modal: { pin: modalPin }, playItem: vi.fn(),
    });
    return { app, modalPin, resolveLink, discard, take };
  }

  it('descarta o link da página e o nativo ao cancelar o PIN do deep link', async () => {
    const { app, modalPin, resolveLink, discard } = homeLinkApp();
    await app.handleHomeLink();
    const [, submit,,, cancel] = modalPin.mock.calls[0];
    cancel();
    submit('1234');
    expect(discard).toHaveBeenCalledOnce();
    expect(resolveLink).toHaveBeenCalledOnce();
    expect(app.playItem).not.toHaveBeenCalled();
  });

  it('abre o deep link após confirmar o PIN no mesmo perfil', async () => {
    const { app, modalPin, resolveLink } = homeLinkApp();
    await app.handleHomeLink();
    modalPin.mock.calls[0][1]('1234');
    await new Promise<void>(done => setTimeout(done, 0));
    expect(resolveLink).toHaveBeenLastCalledWith('tarsio://home/MOVIE/s1/m1', '1234', '1');
    expect(app.playItem).toHaveBeenCalledWith('m1', 'resume');
  });

  it('descarta o link retido no nativo ao cancelar a seleção protegida', async () => {
    const { app, modalPin, take, discard } = homeLinkApp(true);
    await app.handleHomeLink();
    const onCancel = vi.fn();
    app.selectProfile('1', undefined, onCancel);
    modalPin.mock.calls[0][4]();
    expect(take).not.toHaveBeenCalled();
    expect(discard).toHaveBeenCalledOnce();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it('invalida o PIN do deep link quando outro caminho troca o perfil', async () => {
    const { app, modalPin, resolveLink } = homeLinkApp();
    await app.handleHomeLink();
    app.dropHomeLinkForProfile('2');
    app.dropHomeLinkForProfile('1');
    modalPin.mock.calls[0][1]('1234');
    expect(resolveLink).toHaveBeenCalledOnce();
    expect(app.playItem).not.toHaveBeenCalled();
  });
});
