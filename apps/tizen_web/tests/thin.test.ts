import { describe, expect, it } from 'vitest';
import { createThinRaw, loadThinCore, type ThinBridge } from '../src/core/thin';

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
