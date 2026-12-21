import { describe, expect, it } from 'vitest';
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
    expect(partnerOut).toContain('<tizen:service id="Tarsio.bg_service"');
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

  it('controlador respeita intervalo de 10 min mas limpa na hora ao bloquear ou desligar', () => {
    const published: { json: string; clear: boolean }[] = [];
    let now = 1_000_000;
    const ctrl = new SmartHubPreviewController({ publish: (json, clear) => published.push({ json, clear }) }, () => now);

    expect(ctrl.sync(makeInput())).toBe(true);
    expect(published).toHaveLength(1);
    expect(published[0].clear).toBe(false);

    // Nova mudança dentro de 10 min é contida
    now += 60_000;
    expect(ctrl.sync(makeInput({ sectionTitle: 'Continuar' }))).toBe(false);
    expect(published).toHaveLength(1);

    // Bloqueio / PIN / desligar limpa imediatamente sem esperar 10 min
    expect(ctrl.sync(makeInput({
      policy: { enabled: true, authPending: false, activeProfileHasPin: true, anonymous: false, showImages: true },
    }))).toBe(true);
    expect(published).toHaveLength(2);
    expect(published[1]).toEqual({ json: '{"sections":[]}', clear: true });

    // Depois de 10 min volta a publicar
    now += 10 * 60_000;
    expect(ctrl.sync(makeInput())).toBe(true);
    expect(published).toHaveLength(3);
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
  it('encaminha take_home_link, resolve_home_link e home_refresh', () => {
    const calls: [string, string][] = [];
    const bridge: ThinBridge = {
      call: (m, a) => {
        calls.push([m, a]);
        if (m === 'take_home_link') return 'starsio://home/MOVIE/s1/m1?mode=play';
        if (m === 'resolve_home_link') return 's{"status":"ok","action":"play","item":{"id":"m1","kind":"vod","name":"Filme"}}';
        return 'u';
      },
    };
    const raw = createThinRaw(bridge);
    const uri = raw.take_home_link?.();
    expect(uri).toBe('tarsio://home/MOVIE/s1/m1?mode=play');
    const resolved = JSON.parse(raw.resolve_home_link?.(uri!, '') ?? '{}');
    expect(resolved).toMatchObject({ status: 'ok', action: 'play', item: { id: 'm1', kind: 'vod' } });
    raw.home_refresh?.();
    expect(calls.map(([m]) => m)).toEqual(['take_home_link', 'resolve_home_link', 'home_refresh']);
  });
});
