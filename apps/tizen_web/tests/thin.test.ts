import { describe, expect, it } from 'vitest';
import { createThinRaw, loadThinCore, thinDevice, thinDeviceClass, thinImageUrl, type ThinBridge } from '../src/core/thin';
import { parseDeviceClass, perfProfile } from '../src/core/perf';
import { imageUrl, setImageUrlRewriter } from '../src/ui/img';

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
