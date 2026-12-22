// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Integração: carrega o wasm real (alvo nodejs) e processa uma playlist sintética de 100 mil
 * entradas gerada no próprio teste. Requer `npm run wasm:node` (o teste é pulado se faltar).
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import { PlaybackController, type PlaybackDeps } from '../src/ui/playback';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Eng {
  set_anonymous(enabled: boolean): void;
  anonymous(): boolean;
  set_progress(id: string, pos: number, dur: number, at: number): void;
  remove_progress(id: string): void;
  restore_progress(id: string, pos: number, dur: number, at: number): void;
  clear_history(): void;
  profiles(): string;
  add_profile(id: string, name: string): void;
  set_profile_avatar(id: string, gallery: number, path?: string): void;
  select_profile(id: string): void;
  toggle_favorite(id: string): boolean;
  user_json(): string;
  load_user_json(json: string): void;
  unlock(pin: string): boolean;
  set_pin(pin: string, salt: string): void;
  set_profile_pin(id: string, auth: string, pin: string, ask: boolean): void;
  configure_child(id: string, child: boolean, pin: string): void;
  set_child_grant(id: string, source: string, kind: string, category: string, allow: boolean, pin: string): void;
  select_profile_with_pin(id: string, pin: string): void;
  verify_current_profile_access(id: string, pin: string): boolean;
  access_revision(): number;
  item(id: string): string | undefined;
  favorite_folder_create(id: string, name: string): void;
  favorite_folder_transfer(origin: string, destination: string, ids: string, moving: boolean): void;
  favorite_folder_items(id: string): string;
  set_favorites_batch(ids: string, on: boolean): void;
  load_m3u(id: string, bytes: Uint8Array, base?: string | null): string;
  prepare_access_step(budget: number): boolean;
  counts(): string;
  categories(kind: string): string;
  organize_categories(source: string, kind: string, hidden: boolean): string;
  organize_categories_batch(source: string, kind: string, ids: string, action: string): void;
  use_only_source(source: string): void;
  enable_all_sources(): void;
  versions(id: string): string;
  choose_version(id: string): void;
  version_siblings(id: string): string;
  continue_watching(limit: number): string;
  items_page(kind: string, cat: string, off: number, lim: number): string;
  search(q: string, limit: number): string;
  channel_by_number(n: number): string | undefined;
  playback_request(id: string): string;
  dispatch(a: string): string;
  snapshot_json(): string;
}

function synthetic(n: number): Uint8Array {
  const parts: string[] = ['#EXTM3U x-tvg-url="http://epg.example/g.xml.gz"\n'];
  for (let i = 1; i <= n; i++) {
    parts.push(`#EXTINF:-1 tvg-id="c${i}" tvg-chno="${i}" tvg-logo="http://l/${i}.png" group-title="Grupo ${i % 50}",Canal Sintetico ${i}\nhttp://srv.example/live/u/p/${i}.ts\n`);
  }
  return new TextEncoder().encode(parts.join(''));
}

describe.skipIf(!available)('ponte wasm (Node)', () => {
  it('não grava histórico anônimo, preserva favoritos e reinicia normalmente', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const first = new Engine();
    first.set_progress('filme', 40, 100, 1);
    first.set_anonymous(true);
    first.set_progress('filme', 90, 100, 2);
    first.set_progress('privado', 50, 100, 2);
    first.toggle_favorite('favorito');
    const saved = JSON.parse(first.user_json());
    expect(saved.progress).toEqual({ filme: [40, 100, 1] });
    expect(saved.favorites).toContain('favorito');
    const second = new Engine();
    second.load_user_json(first.user_json());
    expect(second.anonymous()).toBe(false);
    second.set_progress('privado', 50, 100, 3);
    expect(JSON.parse(second.user_json()).progress.privado).toEqual([50, 100, 3]);
  });

  it('fluxo do player não escreve progresso no armazenamento anônimo', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const engine = new Engine();
    const kv = new MemoryKV();
    const resume = new ResumeStore(new Store(kv), () => 10, () => engine.anonymous());
    const meta = { id: 'f', kind: 'vod' as const, name: 'Filme' };
    resume.save(meta, 40, 100);
    engine.set_progress('f', 40, 100, 1);
    const beforeResume = kv.getItem('tarsio:resume');
    const beforeUser = engine.user_json();
    let writes = 0;
    const deps = { adapter: { on: () => {}, setAspect: () => {} }, core: { raw: engine }, resume, nowSec: () => 10, onProgressSaved: () => { writes++; } } as unknown as PlaybackDeps;
    const player = new PlaybackController(deps);
    player.live = false; player.currentId = 'f';
    (player as unknown as { meta: typeof meta }).meta = meta;
    engine.set_anonymous(true);
    player.saveProgress(true, 80000, 100000);
    resume.setLastLive('privado', 'Canal');
    expect(kv.getItem('tarsio:resume')).toBe(beforeResume);
    expect(kv.getItem('tarsio:lastlive')).toBeNull();
    expect(engine.user_json()).toBe(beforeUser);
    expect(writes).toBe(0);
  });
  it('persiste a escolha de avatar e protege outro perfil com PIN', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const first = new Engine();
    first.add_profile('ana', 'Ana');
    first.set_profile_avatar('ana', 7, '/foto.jpg');
    const second = new Engine();
    second.load_user_json(first.user_json());
    expect(JSON.parse(second.profiles()).profiles[1].avatar).toEqual({ gallery: 7, tmdb_path: '/foto.jpg' });
    second.set_pin('1234', 'salt');
    second.set_profile_pin('ana', '1234', '4321', true);
    expect(() => second.set_profile_avatar('ana', 2)).toThrow();
  });
  it('mantém espera de PIN entre reinicializações', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const first = new Engine();
    first.set_pin('1234', 'salt');
    for (let n = 0; n < 5; n++) expect(first.unlock('0000')).toBe(false);
    const second = new Engine();
    second.load_user_json(first.user_json());
    expect(second.unlock('1234')).toBe(false);
  });
  it('exige PIN do perfil ao trocar e ao reabrir, com recuperação parental', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const first = new Engine();
    first.set_pin('123456', 'salt');
    expect(() => first.set_pin('0000', 'other')).toThrow();
    first.add_profile('ana', 'Ana');
    first.set_profile_pin('ana', '123456', '4321', true);
    expect(() => first.select_profile('ana')).toThrow();
    expect(() => first.dispatch(JSON.stringify({ type: 'select_profile', id: 'ana' }))).toThrow();
    expect(JSON.parse(first.profiles()).active).toBe('default');
    first.select_profile_with_pin('ana', '4321');
    const second = new Engine();
    second.load_user_json(first.user_json());
    expect(JSON.parse(second.profiles()).auth_pending).toBe(true);
    expect(() => second.select_profile('ana')).toThrow();
    second.select_profile_with_pin('ana', '123456');
    expect(JSON.parse(second.profiles()).auth_pending).toBe(false);
  });
  it('não bloqueia o PIN parental quando o PIN pessoal é usado corretamente', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.set_pin('123456', 'salt');
    e.add_profile('ana', 'Ana');
    e.set_profile_pin('ana', '123456', '4321', true);
    for (let i = 0; i < 6; i++) {
      e.select_profile_with_pin('ana', '4321');
      e.select_profile('default');
    }
    e.select_profile_with_pin('ana', '123456');
    expect(JSON.parse(e.profiles()).active).toBe('ana');
  });
  it('exige escolha de perfil mesmo quando o pedido direto ao abrir está desligado', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.profiles();
    e.set_pin('123456', 'salt');
    e.set_profile_pin('default', '123456', '4321', false);
    const reopened = new Engine();
    reopened.load_user_json(e.user_json());
    const state = JSON.parse(reopened.profiles());
    expect(state.auth_pending).toBe(true);
    expect(state.profiles[0].ask_pin_on_open).toBe(false);
    expect(() => reopened.select_profile('default')).toThrow();
    reopened.select_profile_with_pin('default', '4321');
  });
  it('não sai de perfil infantil protegido na abertura usando PIN pessoal', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.set_pin('123456', 'salt');
    e.add_profile('kids', 'Kids');
    e.configure_child('kids', true, '123456');
    e.set_profile_pin('kids', '123456', '4321', true);
    e.select_profile_with_pin('kids', '4321');
    const reopened = new Engine();
    reopened.load_user_json(e.user_json());
    expect(() => reopened.select_profile_with_pin('default', '4321')).toThrow();
    reopened.select_profile_with_pin('default', '123456');
    expect(JSON.parse(reopened.profiles()).active).toBe('default');
  });
  it('permite sair do infantil sem PIN parental', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="G",Canal\nhttp://x/1.ts\n'), null);
    const item = JSON.parse(e.items_page('live', '', 0, 10)).items[0].id as string;
    e.add_profile('kids', 'Kids');
    e.configure_child('kids', true, '');
    e.select_profile('kids');
    expect(e.item(item)).toBeFalsy();
    e.select_profile('default');
    expect(e.item(item)).toBeTruthy();
    expect(JSON.parse(e.profiles()).active).toBe('default');
  });
  it('comuta listas sem apagar conteúdo e escolhe versão', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('a', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="F",Filme (2020) HD\nhttp://x/movie/a.mp4\n'), null);
    e.load_m3u('b', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="F",Filme (2020) DUB\nhttp://x/movie/b.mp4\n'), null);
    expect(JSON.parse(e.items_page('vod', '', 0, 10)).total).toBe(2);
    while (!e.prepare_access_step(256)) {}
    const first = JSON.parse(e.items_page('vod', '', 0, 10));
    expect(first.total).toBe(1);
    const versions = JSON.parse(e.versions(first.items[0].id)) as { id: string }[];
    expect(versions).toHaveLength(2);
    e.choose_version(versions[1].id);
    expect(JSON.parse(e.items_page('vod', '', 0, 10)).items[0].id).toBe(versions[1].id);
    e.use_only_source('a');
    expect(JSON.parse(e.versions(first.items[0].id))).toHaveLength(1);
    e.enable_all_sources();
    expect(JSON.parse(e.versions(first.items[0].id))).toHaveLength(2);
  });
  it('retomada e assistido valem pelo objeto: version_siblings do wasm unifica o ResumeStore e o continuar assistindo', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('a', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="F",Filme (2020) HD\nhttp://x/movie/a.mp4\n#EXTINF:-1 group-title="F",Outro (2019)\nhttp://x/movie/c.mp4\n'), null);
    e.load_m3u('b', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="F",Filme (2020) DUB\nhttp://y/movie/b.mp4\n'), null);
    while (!e.prepare_access_step(256)) {}
    const first = JSON.parse(e.items_page('vod', '', 0, 10)).items[0].id as string;
    const [a, b] = (JSON.parse(e.versions(first)) as { id: string; source: string }[]).sort((x, y) => x.source.localeCompare(y.source)).map((v) => v.id);
    expect(JSON.parse(e.version_siblings(a))).toEqual([b]);
    expect(JSON.parse(e.version_siblings('nao-existe'))).toEqual([]);
    const clock = { now: 1000 };
    const resume = new ResumeStore(new Store(new MemoryKV()), () => clock.now);
    resume.setSiblings({ of: (id) => JSON.parse(e.version_siblings(id)) as string[], epoch: () => 'catalogo-1' });
    const play = (id: string, pos: number): void => {
      resume.save({ id, kind: 'vod', name: 'Filme' }, pos, 600);
      e.set_progress(id, pos, 600, clock.now);
    };
    play(a, 100);
    clock.now = 2000;
    play(b, 250);
    // um cartão só, da versão mais recente, no app e no núcleo; o detalhe de qualquer versão retoma de 250 s
    expect(resume.continueList().map((x) => `${x.id}@${x.pos}`)).toEqual([`${b}@250`]);
    expect((JSON.parse(e.continue_watching(10)) as { id: string }[]).map((x) => x.id)).toEqual([b]);
    expect(resume.objectEntry(a)?.pos).toBe(250);
    // marcar assistido numa versão vale para a outra, e desmarcar limpa as duas
    clock.now = 3000;
    resume.setWatched(a, true);
    expect(resume.isWatched(b)).toBe(true);
    expect(resume.continueList()).toEqual([]);
    resume.setWatched(b, false);
    expect(resume.isWatched(a)).toBe(false);
  });
  it('oculta e reordena categorias em lote e volta a mostrá-las', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="A",A\nhttp://x/a.ts\n#EXTINF:-1 group-title="B",B\nhttp://x/b.ts\n'), null);
    const categories = JSON.parse(e.organize_categories('s1', 'live', true)) as {id: string}[];
    e.organize_categories_batch('s1', 'live', JSON.stringify([categories[1].id]), 'top');
    expect(JSON.parse(e.organize_categories('s1', 'live', true))[0].id).toBe(categories[1].id);
    e.organize_categories_batch('s1', 'live', JSON.stringify([categories[0].id]), 'hide');
    expect(JSON.parse(e.items_page('live', '', 0, 10)).total).toBe(1);
    e.organize_categories_batch('s1', 'live', JSON.stringify([categories[0].id]), 'show');
    expect(JSON.parse(e.items_page('live', '', 0, 10)).total).toBe(2);
  });
  it('favorita e move um lote entre pastas', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="G",A\nhttp://x/a.ts\n#EXTINF:-1 group-title="G",B\nhttp://x/b.ts\n'), null);
    const ids = (JSON.parse(e.items_page('live', '', 0, 10)).items as { id: string }[]).map(i => i.id);
    e.set_favorites_batch(JSON.stringify(ids), true);
    e.favorite_folder_create('a', 'Casa');
    e.favorite_folder_create('b', 'Viagem');
    e.favorite_folder_transfer('', 'a', JSON.stringify(ids), false);
    e.favorite_folder_transfer('a', 'b', JSON.stringify([ids[0]]), true);
    expect(JSON.parse(e.favorite_folder_items('a')).map((i: {id: string}) => i.id)).toEqual([ids[1]]);
    expect(JSON.parse(e.favorite_folder_items('b')).map((i: {id: string}) => i.id)).toEqual([ids[0]]);
  });
  it('restringe perfil infantil e exige PIN para sair', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.load_m3u('s1', new TextEncoder().encode('#EXTM3U\n#EXTINF:-1 group-title="Kids",Permitido\nhttp://x/1.ts\n#EXTINF:-1 group-title="Outro",Negado\nhttp://x/2.ts\n'), null);
    const items = JSON.parse(e.items_page('live', '', 0, 10)).items as { id: string; cat: string }[];
    e.set_pin('1234', 'salt');
    e.add_profile('kids', 'Kids');
    e.configure_child('kids', true, '1234');
    e.set_child_grant('kids', 's1', 'live', items[0].cat, true, '1234');
    e.select_profile('kids');
    expect(e.item(items[0].id)).toBeTruthy();
    expect(e.item(items[1].id)).toBeFalsy();
    expect(() => e.select_profile('default')).toThrow();
    e.select_profile_with_pin('default', '1234');
    expect(e.item(items[1].id)).toBeTruthy();
  });
  it('troca perfis preservando favoritos independentes', () => {
    const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.toggle_favorite('original');
    e.add_profile('ana', 'Ana');
    e.select_profile('ana');
    expect(JSON.parse(e.user_json()).favorites).toEqual([]);
    e.toggle_favorite('outro');
    e.select_profile('default');
    expect(JSON.parse(e.user_json()).favorites).toEqual(['original']);
    expect(JSON.parse(e.profiles()).active).toBe('default');
  });
  it('carrega 100k canais, pagina, busca e resolve por número', () => {
    const req = createRequire(import.meta.url);
    const { Engine } = req(glue) as { Engine: new () => Eng };
    const e = new Engine();
    const bytes = synthetic(100_000);
    const t0 = Date.now();
    const res = JSON.parse(e.load_m3u('syn', bytes, null)) as { live: number; epg_urls: string[] };
    const ms = Date.now() - t0;
    expect(res.live).toBe(100_000);
    expect(res.epg_urls).toEqual(['http://epg.example/g.xml.gz']);
    expect(JSON.parse(e.counts()).live).toBe(100_000);
    expect(JSON.parse(e.categories('live'))).toHaveLength(50);

    const page = JSON.parse(e.items_page('live', '', 99_990, 20)) as { total: number; items: { name: string }[] };
    expect(page.total).toBe(100_000);
    expect(page.items).toHaveLength(10);
    // a página que cruza a ponte é pequena (nunca a lista inteira)
    expect(e.items_page('live', '', 0, 50).length).toBeLessThan(30_000);

    const hits = JSON.parse(e.search('sintetico 77777', 5)) as { name: string }[];
    expect(hits[0].name).toBe('Canal Sintetico 77777');
    const ch = JSON.parse(e.channel_by_number(54_321)!) as { id: string; name: string };
    expect(ch.name).toBe('Canal Sintetico 54321');
    expect(JSON.parse(e.playback_request(ch.id)).url).toBe('http://srv.example/live/u/p/54321.ts');

    // estado reativo: primeira execução -> início -> tocar canal
    e.dispatch(JSON.stringify({ type: 'onboarding_skip' }));
    const fx = JSON.parse(e.dispatch(JSON.stringify({ type: 'play_item', id: ch.id }))) as { type: string }[];
    expect(fx.some((f) => f.type === 'play')).toBe(true);
    expect(JSON.parse(e.snapshot_json()).screen).toBe('player');
    console.log(`parse+indexação de 100k canais: ${ms} ms (${(bytes.length / 1048576).toFixed(1)} MB)`);
  }, 120_000);

  it('verify_current_profile_access valida PIN pessoal e parental sem trocar perfil nem alterar access_revision', () => {
    const req = createRequire(import.meta.url);
    const { Engine } = req(glue) as { Engine: new () => Eng };
    const e = new Engine();
    e.profiles();
    e.set_pin('9999', '');
    e.set_profile_pin('default', '9999', '1234', false);
    const revBefore = e.access_revision();
    expect(e.verify_current_profile_access('default', '0000')).toBe(false);
    expect(e.verify_current_profile_access('default', '1234')).toBe(true);
    expect(e.verify_current_profile_access('default', '9999')).toBe(true);
    expect(e.access_revision()).toBe(revBefore);
  });
});
