import { describe, expect, it } from 'vitest';
import { decodeVsrcRawId, ResumeStore, type ResumeMeta, type SiblingResolver } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import { cardOfItem } from '../src/ui/cards';

/**
 * progresso de retomada e "assistido" valem pelo objeto. O mesmo título em listas diferentes tem ids
 * diferentes (`A1` na lista A, `B1` na B); `version_siblings` do núcleo diz quais são o mesmo título.
 */
const GROUPS = [['A1', 'B1', 'C1'], ['SA', 'SB']];

function resolver(calls: { n: number }, epoch = () => 'e1'): SiblingResolver {
  return {
    of: (id) => {
      calls.n++;
      const group = GROUPS.find((g) => g.includes(id));
      return group ? group.filter((x) => x !== id) : [];
    },
    epoch,
  };
}

function setup(): { rs: ResumeStore; clock: { now: number }; calls: { n: number } } {
  const clock = { now: 1000 };
  const calls = { n: 0 };
  const rs = new ResumeStore(new Store(new MemoryKV()), () => clock.now);
  rs.setSiblings(resolver(calls));
  return { rs, clock, calls };
}

function meta(id: string, extra: Partial<ResumeMeta> = {}): ResumeMeta {
  return { id, kind: 'vod', name: 'Filme Bom', ...extra };
}

describe('retomada pelo objeto (versões do mesmo título)', () => {
  it('o progresso de uma versão vale para as outras e o título aparece uma vez em Continuar assistindo', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 100, 600);
    // o detalhe da versão B (nunca tocada) retoma de onde a A parou
    expect(rs.get('B1')).toBeUndefined();
    expect(rs.objectEntry('B1')).toMatchObject({ id: 'A1', pos: 100 });
    expect(rs.continueList().map((e) => e.id)).toEqual(['A1']);
    // depois a B: vale a mais recente, sem duplicar o título
    clock.now = 2000;
    rs.save(meta('B1'), 250, 600);
    expect(rs.continueList().map((e) => `${e.id}@${e.pos}`)).toEqual(['B1@250']);
    expect(rs.objectEntry('A1')).toMatchObject({ id: 'B1', pos: 250 });
    expect(rs.objectEntry('C1')).toMatchObject({ id: 'B1', pos: 250 });
    // título sem versões não muda nada
    clock.now = 2500;
    rs.save(meta('SOLO'), 60, 600);
    expect(rs.continueList().map((e) => e.id)).toEqual(['SOLO', 'B1']);
    expect(rs.objectEntry('SOLO')).toMatchObject({ id: 'SOLO' });
  });

  it('concluir outra versão depois tira o título da lista; assistir de novo o devolve', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 100, 600);
    clock.now = 2000;
    rs.save(meta('B1'), 590, 600); // 98 %: concluído
    expect(rs.continueList()).toEqual([]);
    expect(rs.isWatched('A1')).toBe(true);
    expect(rs.isWatched('B1')).toBe(true);
    expect(rs.isWatched('C1')).toBe(true);
    // reassistindo a A depois: em andamento, deixa de ser assistido em todas e volta à lista
    clock.now = 3000;
    rs.save(meta('A1'), 200, 600);
    expect(rs.isWatched('A1')).toBe(false);
    expect(rs.isWatched('B1')).toBe(false);
    expect(rs.continueList().map((e) => e.id)).toEqual(['A1']);
  });

  it('marcar à mão uma versão vale para todas e desmarcar limpa o objeto inteiro', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 100, 600);
    clock.now = 1500;
    rs.setWatched('B1', true);
    expect(rs.isWatched('A1')).toBe(true);
    expect(rs.isWatched('C1')).toBe(true);
    expect(rs.continueList()).toEqual([]);
    rs.setWatched('A1', false);
    expect(rs.isWatched('A1')).toBe(false);
    expect(rs.isWatched('B1')).toBe(false);
    expect(rs.get('A1')).toBeUndefined();
    expect(rs.watchedIds()).toEqual([]);
  });

  it('a tela Assistidos conta o objeto uma vez (a versão mais recente)', () => {
    const { rs, clock } = setup();
    rs.setWatched('A1', true);
    clock.now = 2000;
    rs.setWatched('B1', true);
    rs.setWatched('OUTRO', true);
    const ids = rs.watchedSummary().map((e) => e.id);
    expect(ids).toHaveLength(2);
    expect(ids).toContain('OUTRO');
    expect(ids.filter((id) => id !== 'OUTRO')).toEqual(['B1']);
  });

  it('episódio: o mesmo S1E2 em duas versões da série aparece uma vez; outro episódio continua separado', () => {
    const { rs, clock } = setup();
    const ep = (id: string, sid: string, number: number): ResumeMeta => ({ id, kind: 'episode', name: 'Ep ' + number, seriesId: sid, series: 'Serie', season: 1, number });
    rs.save(ep('ep:SA:2', 'SA', 2), 100, 600);
    clock.now = 2000;
    rs.save(ep('ep:SB:2', 'SB', 2), 50, 600);
    rs.save(ep('ep:SB:3', 'SB', 3), 40, 600);
    const list = rs.continueList().map((e) => e.id).sort();
    expect(list).toEqual(['ep:SB:2', 'ep:SB:3']);
  });

  it('desenhar cartões não consulta o núcleo: só os ids com dados são resolvidos, uma vez por catálogo', () => {
    const { rs, calls } = setup();
    rs.save(meta('A1'), 100, 600);
    for (let i = 0; i < 500; i++) rs.isWatched('X' + i);
    const first = calls.n;
    expect(first).toBeLessThanOrEqual(2);
    for (let i = 0; i < 500; i++) { rs.isWatched('B1'); rs.objectEntry('C1'); rs.continueList(); }
    expect(calls.n).toBe(first);
  });

  it('catálogo novo (outra época) refaz as versões; sem resolvedor tudo vale por id como antes', () => {
    const calls = { n: 0 };
    let epoch = 'e1';
    const clock = { now: 1000 };
    const rs = new ResumeStore(new Store(new MemoryKV()), () => clock.now);
    rs.setSiblings(resolver(calls, () => epoch));
    rs.save(meta('A1'), 100, 600);
    expect(rs.objectEntry('B1')?.id).toBe('A1');
    // a lista B sai do catálogo: as versões mudam
    GROUPS[0] = ['A1'];
    epoch = 'e2';
    expect(rs.objectEntry('B1')).toBeUndefined();
    GROUPS[0] = ['A1', 'B1', 'C1'];
    rs.setSiblings(null);
    expect(rs.objectEntry('B1')).toBeUndefined();
    expect(rs.continueList().map((e) => e.id)).toEqual(['A1']);
    expect(rs.isWatched('B1')).toBe(false);
  });

  it('remover o título de Continuar assistindo tira também as versões em andamento (e dá para desfazer)', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 100, 600);
    clock.now = 2000;
    rs.save(meta('B1'), 250, 600);
    const removed = rs.removeObject('B1');
    expect(removed.map((e) => e.id)).toEqual(['B1', 'A1']);
    expect(rs.continueList()).toEqual([]);
    for (const e of removed) rs.restoreEntry('default', e);
    expect(rs.continueList().map((e) => e.id)).toEqual(['B1']);
  });

  it('cardOfItem mostra o progresso e o selo assistido vindos de outra versão', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 150, 600);
    const cardB = cardOfItem({ id: 'B1', kind: 'vod', name: 'Filme Bom (2020) DUB' }, rs);
    expect(cardB.ratio).toBeCloseTo(0.25);
    expect(cardB.watched).toBe(false);
    clock.now = 2000;
    rs.save(meta('A1'), 590, 600);
    const cardBDone = cardOfItem({ id: 'B1', kind: 'vod', name: 'Filme Bom (2020) DUB' }, rs);
    expect(cardBDone.watched).toBe(true);
    expect(cardBDone.ratio).toBe(0);
  });

  it('desmarcar uma irmã ou usar setWatchedMany preserva retomada em andamento de outra versão', () => {
    const { rs, clock } = setup();
    rs.save(meta('A1'), 150, 600);
    clock.now = 2000;
    rs.save(meta('B1'), 590, 600);
    expect(rs.isWatched('A1')).toBe(true);
    rs.setWatched('B1', false);
    expect(rs.get('A1')?.pos).toBe(150);
    expect(rs.get('B1')).toBeUndefined();
    expect(rs.isWatched('A1')).toBe(false);

    clock.now = 3000;
    rs.setWatched('B1', true);
    rs.setWatchedMany(['B1'], false);
    expect(rs.get('A1')?.pos).toBe(150);
  });

  it('marcação manual antiga sem watched_at não perde para progresso de irmã', () => {
    const calls = { n: 0 };
    const kv = new MemoryKV();
    const store = new Store(kv);
    store.save('watched', ['A1']);
    const rs = new ResumeStore(store, () => 5000);
    rs.setSiblings(resolver(calls));
    rs.save(meta('B1'), 120, 600);
    expect(rs.isWatched('A1')).toBe(true);
    expect(rs.isWatched('B1')).toBe(true);
  });

  it('séries antigas gravadas com id cru continuam casando depois que ganham vsrc:', () => {
    const kv = new MemoryKV();
    const store = new Store(kv);
    const rs = new ResumeStore(store, () => 6000);
    const raw = 'ser-colisao';
    const vsrcA = 'vsrc:1:a:ser-colisao';
    const vsrcB = 'vsrc:1:b:ser-colisao';
    const map: Record<string, string[]> = {
      [raw]: [vsrcA, vsrcB],
      [vsrcA]: [vsrcB],
      [vsrcB]: [vsrcA],
    };
    rs.setSiblings({ of: (id) => map[id] ?? [], epoch: () => 'e1' });

    expect(decodeVsrcRawId(vsrcA)).toBe(raw);
    expect(decodeVsrcRawId('vsrc:2:á:raw')).toBe('raw');
    expect(decodeVsrcRawId('vsrc:3:€:raw')).toBe('raw');
    expect(decodeVsrcRawId('comum')).toBeNull();

    // Episódio marcado e total gravado antes da segunda lista (id cru)
    rs.setSeriesTotal(raw, 2);
    rs.setWatched('ep:' + raw + ':1', true);
    expect(rs.watchedCount(vsrcA)).toBe(1);
    expect(rs.watchedEpisodeIds(vsrcA)).toEqual(['ep:' + raw + ':1']);
    expect(rs.seriesTotal(vsrcA)).toBe(2);
    expect(rs.isWatched(vsrcA)).toBe(false);

    rs.save({ id: 'ep2', kind: 'episode', name: 'Ep 2', seriesId: raw, series: 'S', season: 1, number: 2 }, 98, 100);
    expect(rs.watchedCount(vsrcA)).toBe(2);
    expect(rs.isWatched(vsrcA)).toBe(true);
    expect(rs.isWatched(vsrcB)).toBe(true);

    // watchedSummary resolve o id cru para a cópia vsrc: sem duplicar
    rs.setWatched(vsrcB, true);
    const summaryIds = rs.watchedSummary().map((e) => e.id);
    expect(summaryIds).toHaveLength(1);
    expect([vsrcA, vsrcB]).toContain(summaryIds[0]);

    // Marcação manual gravada no id cru é vista e desmarcada pelo vsrc:
    const rs2 = new ResumeStore(new Store(new MemoryKV()), () => 7000);
    rs2.setSiblings({ of: (id) => map[id] ?? [], epoch: () => 'e1' });
    rs2.setWatched(raw, true);
    expect(rs2.isWatched(vsrcA)).toBe(true);
    expect(rs2.isWatched(vsrcB)).toBe(true);
    rs2.setWatched(vsrcA, false);
    expect(rs2.isWatched(raw)).toBe(false);
    expect(rs2.isWatched(vsrcB)).toBe(false);
  });
});
