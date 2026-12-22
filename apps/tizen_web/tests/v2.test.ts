// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import { altUrlForItem, applyAltServer, hostOfUrl, normalizeAltServer, playlistHosts, sourceIdOfItem } from '../src/core/altserver';
import { GroupFilter, foldText, restrictResults, ScopedSearch } from '../src/core/catsearch';
import { customDnsKind, dnsParam, parseDnsParam } from '../src/core/dns';
import { classifyPlayerError, DNS_MARK, errorTextKey, isRetryable } from '../src/core/errors';
import { Net } from '../src/core/net';
import { shouldAutoLight, tizenVersion } from '../src/core/perf';
import {
  episodeTag,
  FINISH_RATIO,
  isFinished,
  MIN_RESUME_SEC,
  nextEpisode,
  ResumeStore,
  selectContinue,
  seriesIdOfEpisode,
  type ResumeEntry,
  type ResumeMeta,
} from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import { sniffBytes, streamType } from '../src/player/adapter';
import { allKeys, rowOf } from '../src/ui/strings';
import { ImageScheduler, type ImgLike } from '../src/ui/img';
import { CachingResolver, parseDohAnswer, proxyErrorKind, type DohFetch } from '../devtools/dev-dns';
import type { Item } from '../src/types';

// ------------------------------------------------------------------ servidor alternativo
const { Engine: ErrorEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const errorCore = new ErrorEngine();

describe('servidor alternativo: substituição de host', () => {
  it('normaliza host, host:porta e URL base', () => {
    expect(normalizeAltServer('')).toBeNull();
    expect(normalizeAltServer('  ')).toBeNull();
    expect(normalizeAltServer('espelho.example')).toBe('espelho.example');
    expect(normalizeAltServer('10.0.0.5:8080')).toBe('10.0.0.5:8080');
    expect(normalizeAltServer('http://10.0.0.5:8080/')).toBe('http://10.0.0.5:8080');
    expect(normalizeAltServer('https://m.example/qualquer/coisa?x=1')).toBe('https://m.example');
    expect(normalizeAltServer('com espaço')).toBeNull();
    expect(normalizeAltServer('host:abc')).toBeNull();
  });

  it('troca esquema+host+porta e preserva caminho e consulta', () => {
    const u = 'http://prov.example:8000/live/user/pass/123.ts?token=a';
    expect(applyAltServer(u, 'espelho.example')).toBe('http://espelho.example/live/user/pass/123.ts?token=a');
    expect(applyAltServer(u, '1.2.3.4:80')).toBe('http://1.2.3.4:80/live/user/pass/123.ts?token=a');
    expect(applyAltServer(u, 'https://cdn.example:443')).toBe('https://cdn.example:443/live/user/pass/123.ts?token=a');
    expect(applyAltServer('https://prov.example/movie/u/p/9.mp4', 'espelho.example:81')).toBe('https://espelho.example:81/movie/u/p/9.mp4');
  });

  it('sem servidor alternativo (ou URL não http) devolve a URL original', () => {
    expect(applyAltServer('http://a/b', null)).toBe('http://a/b');
    expect(applyAltServer('http://a/b', '')).toBe('http://a/b');
    expect(applyAltServer('file:///x.m3u', 'h')).toBe('file:///x.m3u');
    expect(applyAltServer('/relativo', 'h')).toBe('/relativo');
  });

  it('escolhe o servidor pela fonte dona do item', () => {
    expect(sourceIdOfItem('s1abc:123')).toBe('s1abc');
    expect(sourceIdOfItem('ep:s1abc:55:3')).toBe('s1abc');
    expect(altUrlForItem('http://p/x', 's1:9', { s1: 'alt.example' })).toBe('http://alt.example/x');
    expect(altUrlForItem('http://p/x', 's2:9', { s1: 'alt.example' })).toBe('http://p/x');
    expect(altUrlForItem('http://p/x', 's1:9', undefined)).toBe('http://p/x');
  });

  it('listas M3U (ids em hash): acha a fonte pelo host do stream guardado na carga', () => {
    const txt = '#EXTM3U\n#EXTINF:-1,A\nhttp://Prov.Example:8000/live/u/p/1.ts\n#EXTINF:-1,B\nhttp://prov.example:8000/live/u/p/2.ts\n#EXTINF:-1,C\nhttps://cdn.example/x.m3u8\n';
    expect(playlistHosts(txt)).toEqual(['prov.example:8000', 'cdn.example']);
    expect(hostOfUrl('HTTPS://A.b/c')).toBe('a.b');
    expect(hostOfUrl('/rel')).toBe('');
    const cfg = { servers: { s1: 'alt.example:81' }, hosts: { s1: ['prov.example:8000'], s2: ['outro.example'] } };
    expect(altUrlForItem('http://prov.example:8000/live/u/p/9.ts', '125576656660201f', cfg)).toBe('http://alt.example:81/live/u/p/9.ts');
    expect(altUrlForItem('http://outro.example/x', '125576656660201f', cfg)).toBe('http://outro.example/x');
    expect(altUrlForItem('http://prov.example:8000/x', 's9:1', { servers: {}, hosts: cfg.hosts })).toBe('http://prov.example:8000/x');
  });
});

// ------------------------------------------------------------------ DNS
describe('DNS: parâmetro e propagação no Net', () => {
  it('monta o parâmetro dns do proxy', () => {
    expect(dnsParam('system')).toBe('');
    expect(dnsParam(undefined)).toBe('');
    expect(dnsParam('google')).toBe('google');
    expect(dnsParam('cloudflare')).toBe('cloudflare');
    expect(dnsParam('custom', '8.8.4.4')).toBe('ip:8.8.4.4');
    expect(dnsParam('custom', 'https://dns.example/dns-query')).toBe('doh:https://dns.example/dns-query');
    expect(dnsParam('custom', 'lixo')).toBe('');
    expect(dnsParam('custom', '999.1.1.1')).toBe('');
    expect(customDnsKind('1.1.1.1')).toBe('ip');
    expect(customDnsKind('http://inseguro/doh')).toBeNull();
  });

  it('interpreta o parâmetro no servidor', () => {
    expect(parseDnsParam(null)).toEqual({ kind: 'system' });
    expect(parseDnsParam('ip:8.8.8.8')).toEqual({ kind: 'ip', ip: '8.8.8.8' });
    expect(parseDnsParam('google').kind).toBe('doh');
    expect(parseDnsParam('cloudflare')).toMatchObject({ kind: 'doh', url: 'https://cloudflare-dns.com/dns-query' });
    expect(parseDnsParam('doh:https://x.example/q')).toMatchObject({ kind: 'doh', url: 'https://x.example/q' });
    expect(parseDnsParam('doh:http://x.example/q')).toEqual({ kind: 'system' });
    expect(parseDnsParam('ip:abc')).toEqual({ kind: 'system' });
  });

  it('resolve/playbackUrl acrescentam dns só em DEV e só quando configurado', () => {
    let dns = 'google';
    const dev = new Net({ dev: true, dns: () => dns });
    expect(dev.resolve('http://a/b.m3u', 'UA x')).toBe('/__proxy?url=http%3A%2F%2Fa%2Fb.m3u&ua=UA%20x&dns=google');
    expect(dev.playbackUrl('http://a/b.mp4')).toBe('/__proxy?url=http%3A%2F%2Fa%2Fb.mp4&dns=google');
    dns = 'doh:https://x.example/q?a=1';
    expect(dev.resolve('http://a/b')).toContain('&dns=doh%3Ahttps%3A%2F%2Fx.example%2Fq%3Fa%3D1');
    dns = '';
    expect(dev.resolve('http://a/b')).toBe('/__proxy?url=http%3A%2F%2Fa%2Fb');
    const prod = new Net({ dev: false, dns: () => 'google' });
    expect(prod.resolve('http://a/b')).toBe('http://a/b');
    expect(prod.playbackUrl('http://a/b')).toBe('http://a/b');
  });

  it('fetchBytes (playlist/EPG) em DEV vai pelo proxy com o DNS escolhido', async () => {
    const seen: string[] = [];
    const net = new Net({
      dev: true,
      dns: () => 'ip:8.8.8.8',
      fetchImpl: async (u) => {
        seen.push(u);
        return { ok: true, status: 200, headers: { get: () => null }, arrayBuffer: async () => new ArrayBuffer(0) };
      },
    });
    await net.fetchBytes('http://epg.example/x.xml.gz');
    expect(seen[0]).toContain('&dns=ip%3A8.8.8.8');
  });
});

describe('proxy de DEV: resolvedor DoH/UDP com cache por TTL', () => {
  const body = (ttl: number) => JSON.stringify({ Status: 0, Answer: [{ type: 5, TTL: 9, data: 'x.' }, { type: 1, TTL: ttl, data: '1.2.3.4' }, { type: 1, TTL: ttl, data: '5.6.7.8' }] });

  it('interpreta a resposta JSON e descarta o que não é A', () => {
    expect(parseDohAnswer(body(300), 'h')).toEqual([
      { address: '1.2.3.4', ttl: 300 },
      { address: '5.6.7.8', ttl: 300 },
    ]);
    expect(() => parseDohAnswer(JSON.stringify({ Status: 3 }), 'nada.example')).toThrow(/não encontrado/);
    expect(() => parseDohAnswer('<html>', 'h')).toThrow();
    expect(() => parseDohAnswer(JSON.stringify({ Status: 0, Answer: [] }), 'h')).toThrow(/sem registro/);
  });

  it('guarda em cache até o TTL vencer e consulta o ponto DoH por IP de bootstrap', async () => {
    let t = 0;
    const calls: { url: string; ip: string | null }[] = [];
    const doh: DohFetch = async (url, ip) => {
      calls.push({ url: url.toString(), ip });
      return body(60);
    };
    const r = new CachingResolver(parseDnsParam('google'), { now: () => t, doh });
    await r.resolve('Host.Example');
    await r.resolve('host.example');
    expect(r.lookups).toBe(1);
    expect(calls[0].url).toContain('https://dns.google/resolve?name=host.example&type=A');
    expect(calls[0].ip).toBe('8.8.8.8');
    t = 61_000;
    await r.resolve('host.example');
    expect(r.lookups).toBe(2);
  });

  it('tenta o próximo IP de bootstrap quando o primeiro falha', async () => {
    const ips: (string | null)[] = [];
    const doh: DohFetch = async (_u, ip) => {
      ips.push(ip);
      if (ip === '1.1.1.1') throw new Error('timeout');
      return body(60);
    };
    const r = new CachingResolver(parseDnsParam('cloudflare'), { doh });
    const a = await r.resolve('h.example');
    expect(a).toHaveLength(2);
    expect(ips).toEqual(['1.1.1.1', '1.0.0.1']);
  });

  it('DNS por IP usa o resolvedor informado; NXDOMAIN não tenta de novo', async () => {
    const servers: string[] = [];
    const r = new CachingResolver(parseDnsParam('ip:9.9.9.9'), {
      udp: async (s) => {
        servers.push(s);
        return [{ address: '9.9.9.1', ttl: 30 }];
      },
    });
    expect((await r.resolve('a.example'))[0].address).toBe('9.9.9.1');
    expect(servers).toEqual(['9.9.9.9']);
    let n = 0;
    const nx = new CachingResolver(parseDnsParam('google'), { doh: async () => (n++, JSON.stringify({ Status: 3 })) });
    await expect(nx.resolve('nao.example')).rejects.toMatchObject({ code: 'ENOTFOUND' });
    expect(n).toBe(1);
  });

  it('classifica erros do proxy para o cabeçalho x-tn-error', () => {
    expect(proxyErrorKind({ code: 'ENOTFOUND' })).toBe('dns');
    expect(proxyErrorKind(new Error('getaddrinfo ENOTFOUND x'))).toBe('dns');
    expect(proxyErrorKind({ code: 'ETIMEDOUT' })).toBe('timeout');
    expect(proxyErrorKind({ code: 'ECONNRESET' })).toBe('network');
  });
});

// ------------------------------------------------------------------ erros amigáveis
describe('mensagens de erro do player', () => {
  it('código 4 sem pista de DNS = formato/servidor; marca de DNS = DNS', () => {
    expect(classifyPlayerError(errorCore, 'erro de mídia 4')).toBe('unsupported');
    expect(classifyPlayerError(errorCore, DNS_MARK)).toBe('dns');
    expect(classifyPlayerError(errorCore, 'getaddrinfo ENOTFOUND prov.example')).toBe('dns');
    expect(classifyPlayerError(errorCore, 'erro de mídia 2')).toBe('network');
    expect(classifyPlayerError(errorCore, 'erro de mídia 3')).toBe('decode');
    expect(classifyPlayerError(errorCore, 'erro de mídia 1')).toBe('aborted');
    expect(classifyPlayerError(errorCore, 'manifestLoadError')).toBe('network');
    expect(classifyPlayerError(errorCore, 'PLAYER_ERROR_CONNECTION_FAILED')).toBe('network');
    expect(classifyPlayerError(errorCore, 'PLAYER_ERROR_NOT_SUPPORTED_FILE')).toBe('unsupported');
    expect(classifyPlayerError(errorCore, 'tempo esgotado (travado)')).toBe('timeout');
    expect(classifyPlayerError(errorCore, '')).toBe('unknown');
  });

  it('textos em português: DNS cita Configurações; na TV orienta o DNS manual', () => {
    const pt = (k: string) => (rowOf(k) as string[])[0];
    expect(pt(errorTextKey('dns', false))).toBe('Não foi possível acessar o servidor (DNS). Tente outro DNS em Configurações.');
    expect(pt(errorTextKey('dns', true))).toContain('DNS manual da TV');
    expect(pt(errorTextKey('unsupported', false))).toContain('DNS');
    for (const kind of ['dns', 'aborted', 'network', 'decode', 'unsupported', 'timeout', 'unknown'] as const) {
      expect(rowOf(errorTextKey(kind, false))).toBeDefined();
      expect(rowOf(errorTextKey(kind, true))).toBeDefined();
    }
  });

  it('só rede/queda vale nova tentativa automática', () => {
    expect(isRetryable(errorCore, 'network')).toBe(true);
    expect(isRetryable(errorCore, 'timeout')).toBe(true);
    expect(isRetryable(errorCore, 'dns')).toBe(false);
    expect(isRetryable(errorCore, 'decode')).toBe(false);
  });

  it('todos os textos novos têm as 3 línguas preenchidas', () => {
    for (const k of allKeys()) {
      const r = rowOf(k) as string[];
      expect(r.length).toBe(3);
      for (const t of r) expect(t.length).toBeGreaterThan(0);
    }
  });
});

describe('player HTML5: tipo do fluxo', () => {
  it('Xtream /live/u/p/id sem extensão = MPEG-TS; sem extensão conhecida = unknown; arquivos = file', () => {
    expect(streamType('http://x/live/u/p/12')).toBe('ts');
    expect(streamType('http://x/live/u/p/abc')).toBe('ts');
    expect(streamType('http://x/live/u/p/12.m3u8')).toBe('hls');
    expect(streamType('http://x/stream/xyz')).toBe('unknown');
    expect(streamType('http://x/get.php?id=1')).toBe('file'); // .php: tenta nativo
    expect(streamType('http://x/watch?output=m3u8&id=1')).toBe('hls');
    expect(streamType('http://x/movie/u/p/1.mkv')).toBe('file');
    expect(streamType(`/__proxy?url=${encodeURIComponent('http://x/stream/xyz')}`)).toBe('unknown');
  });

  it('identifica o conteúdo pelos primeiros bytes (HLS, MPEG-TS, arquivo)', () => {
    const enc = (s: string) => new TextEncoder().encode(s);
    expect(sniffBytes(enc('#EXTM3U\n#EXT-X-VERSION:3'))).toBe('hls');
    expect(sniffBytes(enc('\n  #EXTM3U'))).toBe('hls');
    const ts = new Uint8Array(376);
    ts[0] = 0x47;
    ts[188] = 0x47;
    expect(sniffBytes(ts)).toBe('ts');
    ts[188] = 0;
    expect(sniffBytes(ts)).toBe('file');
    expect(sniffBytes(new Uint8Array([0, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70]))).toBe('file');
  });
});

// ------------------------------------------------------------------ retomada
function meta(id: string, extra: Partial<ResumeMeta> = {}): ResumeMeta {
  return { id, kind: 'vod', name: 'Filme ' + id, ...extra };
}

describe('retomada: gravação, limiares e "Continuar assistindo"', () => {
  it('salva e relê a posição; só >= 30 s e < 95 % entra na lista', () => {
    let now = 1000;
    const rs = new ResumeStore(new Store(new MemoryKV()), () => now);
    expect(rs.save(meta('a'), 0, 600)).toBeNull(); // nada para gravar
    rs.save(meta('a'), 10, 600);
    expect(rs.get('a')?.pos).toBe(10);
    expect(rs.continueList()).toHaveLength(0); // < 30 s
    now = 1001;
    rs.save(meta('a'), 30, 600);
    expect(rs.continueList().map((e) => e.id)).toEqual(['a']);
    rs.save(meta('a'), 569, 600); // 94,8 %
    expect(rs.continueList()).toHaveLength(1);
    rs.save(meta('a'), 570, 600); // 95 % => concluído, zera a posição
    expect(rs.get('a')).toMatchObject({ done: true, pos: 0 });
    expect(rs.continueList()).toHaveLength(0);
    rs.save(meta('a'), 100, 600); // reassistindo: volta a ficar em andamento
    expect(rs.get('a')?.done).toBe(false);
    expect(rs.continueList()).toHaveLength(1);
  });

  it('limiares exportados', () => {
    expect(MIN_RESUME_SEC).toBe(30);
    expect(FINISH_RATIO).toBe(0.95);
    expect(isFinished(95, 100)).toBe(true);
    expect(isFinished(94.9, 100)).toBe(false);
    expect(isFinished(5, 0)).toBe(false);
  });

  it('sobrevive a reinício (mesmo armazenamento) e remove itens da lista', () => {
    const kv = new MemoryKV();
    new ResumeStore(new Store(kv), () => 5).save(meta('x'), 120, 3600);
    const again = new ResumeStore(new Store(kv), () => 9);
    expect(again.continueList().map((e) => e.id)).toEqual(['x']);
    again.remove('x');
    expect(new ResumeStore(new Store(kv), () => 9).continueList()).toHaveLength(0);
  });

  it('ordena por mais recente, respeita o limite e mostra S1E3 nos episódios', () => {
    const base: ResumeEntry = { id: '', kind: 'vod', name: '', pos: 100, dur: 1000, at: 0 };
    const list: ResumeEntry[] = [
      { ...base, id: 'velho', at: 10 },
      { ...base, id: 'novo', at: 30 },
      { ...base, id: 'meio', at: 20 },
      { ...base, id: 'curto', at: 99, pos: 29 },
      { ...base, id: 'fim', at: 98, pos: 960 },
      { ...base, id: 'feito', at: 97, done: true },
      { ...base, id: 'semdur', at: 96, dur: 0 },
    ];
    expect(selectContinue(list).map((e) => e.id)).toEqual(['novo', 'meio', 'velho']);
    expect(selectContinue(list, 2).map((e) => e.id)).toEqual(['novo', 'meio']);
    expect(episodeTag({ season: 1, number: 3 })).toBe('S1E3');
    expect(episodeTag({})).toBe('');
  });

  it('limita o tamanho guardado (200 itens, descarta os mais antigos)', () => {
    let now = 0;
    const rs = new ResumeStore(new Store(new MemoryKV()), () => now);
    for (let i = 0; i < 230; i++) {
      now = i + 1;
      rs.save(meta('m' + i), 60, 600);
    }
    expect(rs.all()).toHaveLength(200);
    expect(rs.get('m0')).toBeUndefined();
    expect(rs.get('m229')).toBeDefined();
  });

  it('último canal e canais recentes (sem repetição, mais novo primeiro)', () => {
    let now = 1;
    const rs = new ResumeStore(new Store(new MemoryKV()), () => now++);
    expect(rs.lastLive()).toBeNull();
    rs.setLastLive('c1', 'Um');
    rs.setLastLive('c2', 'Dois');
    rs.setLastLive('c1', 'Um');
    expect(rs.lastLive()?.id).toBe('c1');
    expect(rs.recentLive().map((r) => r.id)).toEqual(['c1', 'c2']);
  });

  it('próximo episódio cruza temporadas; id da série a partir do id do episódio', () => {
    const seasons = [
      { season: 2, episodes: [{ id: 'e21' }, { id: 'e22' }] },
      { season: 1, episodes: [{ id: 'e11' }, { id: 'e12' }] },
    ];
    expect(nextEpisode(seasons, 'e11')?.id).toBe('e12');
    expect(nextEpisode(seasons, 'e12')?.id).toBe('e21');
    expect(nextEpisode(seasons, 'e22')).toBeNull();
    expect(nextEpisode(seasons, 'zzz')).toBeNull();
    const known = new Set(['src:55']);
    expect(seriesIdOfEpisode('ep:src:55:3', (s) => known.has(s))).toBe('src:55');
    expect(seriesIdOfEpisode('ep:src:77:3', (s) => known.has(s))).toBeNull();
    expect(seriesIdOfEpisode('src:55', () => true)).toBeNull();
  });

  it('reconexão: 3 tentativas com espera crescente', () => {
    expect([0, 1, 2].map(n => errorCore.playback_retry_delay(n))).toEqual([1000, 3000, 6000]);
    expect(errorCore.playback_retry_delay(3)).toBeUndefined();
  });
});

// ------------------------------------------------------------------ busca na categoria
function items(n: number, cat: (i: number) => string, kind: Item['kind'] = 'vod'): Item[] {
  return Array.from({ length: n }, (_, i) => ({ id: `s:${i}`, kind, name: `Título ${i} Ação`, cat: cat(i) }));
}

describe('busca dentro da categoria', () => {
  it('normaliza acentos e exige todos os termos', () => {
    expect(foldText('AÇÃO Órfão')).toBe('acao orfao');
    const g = new GroupFilter([
      { id: '1', kind: 'vod', name: 'A Fuga das Galinhas' },
      { id: '2', kind: 'vod', name: 'Galinhas em Ação' },
      { id: '3', kind: 'vod', name: 'Fuga' },
    ]);
    expect(g.filter('galinha fuga').map((i) => i.id)).toEqual(['1']);
    expect(g.filter('ACAO').map((i) => i.id)).toEqual(['2']);
    expect(g.filter('   ')).toHaveLength(3);
    expect(g.filter('nada')).toHaveLength(0);
    expect(g.filter('fuga', 1)).toHaveLength(1);
  });

  it('restringe resultados do índice global por tipo e categoria', () => {
    const mixed: Item[] = [
      { id: 'a', kind: 'live', name: 'x', cat: 'c1' },
      { id: 'b', kind: 'vod', name: 'x', cat: 'c1' },
      { id: 'c', kind: 'vod', name: 'x', cat: 'c2' },
      { id: 'd', kind: 'episode', name: 'x', cat: 'c1' },
    ];
    expect(restrictResults(mixed, 'vod').map((i) => i.id)).toEqual(['b', 'c']);
    expect(restrictResults(mixed, 'vod', 'c1').map((i) => i.id)).toEqual(['b']);
    expect(restrictResults(mixed, 'series', 'c1').map((i) => i.id)).toEqual(['d']);
  });

  it('ScopedSearch: categoria usa a varredura do grupo; "todas" usa o índice global; vazio = null', () => {
    const all = items(5000, (i) => (i % 2 ? 'par' : 'impar'));
    let pageCalls = 0;
    let searchCalls = 0;
    const s = new ScopedSearch(
      {
        page: (_k, cat, o, l) => {
          pageCalls++;
          const rows = all.filter((x) => x.cat === cat);
          return { total: rows.length, items: rows.slice(o, o + l) };
        },
        search: (q, limit) => {
          searchCalls++;
          return all.filter((x) => foldText(x.name).includes(foldText(q))).slice(0, limit);
        },
      },
      'vod',
    );
    expect(s.run('', 'par', false)).toBeNull();
    const r1 = s.run('titulo 7', 'par', false) as Item[];
    expect(r1.length).toBeGreaterThan(0);
    expect(r1.every((x) => x.cat === 'par' && /7/.test(x.name))).toBe(true);
    const calls = pageCalls;
    s.run('titulo 9', 'par', false); // segunda consulta na mesma categoria: sem nova varredura
    expect(pageCalls).toBe(calls);
    expect(searchCalls).toBe(0);
    const r2 = s.run('titulo 77', 'par', true) as Item[]; // todas as categorias
    expect(searchCalls).toBe(1);
    expect(r2.some((x) => x.cat === 'impar')).toBe(true);
    s.invalidate();
    s.run('titulo 7', 'par', false);
    expect(pageCalls).toBeGreaterThan(calls);
  });
});

// ------------------------------------------------------------------ imagens
function fakeImg(): ImgLike & { loaded: () => void; failed: () => void; removed: number } {
  const img = {
    src: '',
    onload: null as ((ev?: unknown) => void) | null,
    onerror: null as ((ev?: unknown) => void) | null,
    removed: 0,
    removeAttribute(n: string) {
      if (n === 'src') {
        img.src = '';
        img.removed++;
      }
    },
    loaded: () => img.onload?.(),
    failed: () => img.onerror?.(),
  };
  return img;
}

describe('agendador de imagens (TVs fracas)', () => {
  it('no máximo 4 ao mesmo tempo, o mais recente primeiro', () => {
    const s = new ImageScheduler(4, 50);
    const imgs = Array.from({ length: 10 }, () => fakeImg());
    imgs.forEach((im, i) => s.request(im, `http://i/${i}.jpg`));
    expect(s.active()).toBe(4);
    expect(s.pending()).toBe(6);
    expect(s.peak).toBe(4);
    expect(imgs[3].src).toBe('http://i/3.jpg');
    expect(imgs[9].src).toBe(''); // ainda na fila
    imgs[0].loaded();
    // ao abrir vaga, começa o pedido MAIS RECENTE (o que está na tela agora), não o mais antigo
    expect(imgs[9].src).toBe('http://i/9.jpg');
    expect(imgs[4].src).toBe('');
    expect(s.active()).toBe(4);
    expect(s.peak).toBe(4);
  });

  it('reaproveita pedido idêntico em andamento e na fila', () => {
    const s = new ImageScheduler(1, 8);
    const a = fakeImg(), b = fakeImg(), c = fakeImg();
    s.request(a, 'u/a'); s.request(b, 'u/b'); s.request(c, 'u/c');
    s.request(a, 'u/a'); s.request(b, 'u/b');
    expect(s.started).toBe(1);
    expect(s.cancelled).toBe(0);
    expect(s.pending()).toBe(2);
    a.loaded();
    expect(b.src).toBe('u/b');
    expect(s.started).toBe(2);
  });

  it('cancelar tira da fila e aborta o que está carregando', () => {
    const s = new ImageScheduler(2, 50);
    const [a, b, c] = [fakeImg(), fakeImg(), fakeImg()];
    s.request(a, 'u/a');
    s.request(b, 'u/b');
    s.request(c, 'u/c'); // na fila
    s.cancel(c);
    expect(s.pending()).toBe(0);
    s.cancel(a); // em andamento: remove o src e libera a vaga
    expect(a.removed).toBe(1);
    expect(s.active()).toBe(1);
    expect(s.cancelled).toBe(2);
  });

  it('cache LRU: URL já carregada não ocupa vaga; falha não repete', () => {
    const s = new ImageScheduler(1, 8);
    const a = fakeImg();
    s.request(a, 'u/1');
    a.loaded();
    const b = fakeImg();
    s.request(b, 'u/1');
    expect(b.src).toBe('u/1');
    expect(s.active()).toBe(0);
    const bad = fakeImg();
    let fails = 0;
    s.request(bad, 'u/ruim', () => fails++);
    bad.failed();
    expect(fails).toBe(1);
    const again = fakeImg();
    s.request(again, 'u/ruim', () => fails++);
    expect(fails).toBe(2);
    expect(again.src).toBe('');
    // estoura a capacidade: a mais antiga sai do cache e volta a usar vaga
    for (let i = 0; i < 9; i++) {
      const im = fakeImg();
      s.request(im, `u/n${i}`);
      im.loaded();
    }
    const old = fakeImg();
    s.request(old, 'u/1');
    expect(s.active()).toBe(1);
  });
});

// ------------------------------------------------------------------ desempenho / Modo leve
describe('Modo leve automático', () => {
  it('liga em build legado, <= 1 GB de RAM ou Tizen <= 4.x', () => {
    // build legado sozinho não liga (Tizen 6.5 com 2 GB caía aqui e ficava sem capas)
    expect(shouldAutoLight({ legacyWasm: true })).toBe(false);
    expect(shouldAutoLight({ legacyWasm: true, deviceMemory: 2, userAgent: 'Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.5) AppleWebKit' })).toBe(false);
    expect(shouldAutoLight({ legacyWasm: true, userAgent: 'Mozilla/5.0 (SMART-TV; Linux; Tizen 4.0) AppleWebKit' })).toBe(false);
    expect(shouldAutoLight({ deviceMemory: 1 })).toBe(false);
    expect(shouldAutoLight({ deviceMemory: 0.5 })).toBe(false);
    expect(shouldAutoLight({ deviceMemory: 4 })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 (SMART-TV; Linux; Tizen 4.0) AppleWebKit/537.36' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 (SMART-TV; Linux; Tizen 2.4.0) AppleWebKit' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 (SMART-TV; Linux; Tizen 6.5) AppleWebKit' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 (Tizen 5.5) Chrome/69.0' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 Chrome/79.0' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 Chrome/80.0' })).toBe(false);
    expect(shouldAutoLight({ userAgent: 'Mozilla/5.0 Chrome/120' })).toBe(false);
    expect(shouldAutoLight({})).toBe(false);
    expect(tizenVersion('Tizen 5.5')).toBe(5.5);
    expect(tizenVersion('nada')).toBeNull();
  });
});

// ------------------------------------------------------------------ assistidos
import { applyWatchFilter } from '../src/ui/watched';
import { seriesOfEpisodeId } from '../src/core/resume';

describe('assistidos: marcação, séries e filtro', () => {
  const mk = () => {
    const kv = new MemoryKV();
    let now = 1;
    return { kv, rs: new ResumeStore(new Store(kv), () => now++) };
  };

  it('>= 95 % conta como assistido; reassistir desfaz; persiste entre reinícios', () => {
    const { kv, rs } = mk();
    rs.save(meta('f'), 60, 600);
    expect(rs.isWatched('f')).toBe(false);
    rs.save(meta('f'), 580, 600);
    expect(rs.isWatched('f')).toBe(true);
    expect(new ResumeStore(new Store(kv), () => 9).isWatched('f')).toBe(true);
    rs.save(meta('f'), 100, 600);
    expect(rs.isWatched('f')).toBe(false);
  });

  it('marcar à mão tira de Continuar assistindo; desmarcar limpa o concluído', () => {
    const { kv, rs } = mk();
    rs.save(meta('a'), 100, 600);
    expect(rs.continueList()).toHaveLength(1);
    rs.setWatched('a', true);
    expect(rs.isWatched('a')).toBe(true);
    expect(rs.continueList()).toHaveLength(0);
    expect(new ResumeStore(new Store(kv), () => 9).isWatched('a')).toBe(true);
    rs.setWatched('a', false);
    expect(rs.isWatched('a')).toBe(false);
    rs.setWatched('b', true); // sem progresso prévio
    rs.save(meta('b'), 570, 600);
    rs.setWatched('b', false);
    expect(rs.isWatched('b')).toBe(false);
    expect(rs.get('b')).toBeUndefined();
  });

  it('série: contagem X/Y, concluída quando todos os episódios foram vistos', () => {
    const { rs } = mk();
    rs.setSeriesTotal('s:1', 3);
    rs.setWatchedMany(['ep:s:1:1', 'ep:s:1:2'], true);
    expect(rs.watchedCount('s:1')).toBe(2);
    expect(rs.seriesTotal('s:1')).toBe(3);
    expect(rs.isWatched('s:1')).toBe(false);
    rs.save(meta('ep:s:1:3', { kind: 'episode' }), 590, 600); // concluído por reprodução
    expect(rs.watchedCount('s:1')).toBe(3);
    expect(rs.isWatched('s:1')).toBe(true);
    rs.setWatchedMany(['ep:s:1:1', 'ep:s:1:2', 'ep:s:1:3'], false);
    expect(rs.watchedCount('s:1')).toBe(0);
    expect(seriesOfEpisodeId('ep:s:1:3')).toBe('s:1');
  });

  it('próximo episódio pula os assistidos', () => {
    const seasons = [{ season: 1, episodes: [{ id: 'e1' }, { id: 'e2' }, { id: 'e3' }] }];
    const seen = new Set(['e2']);
    expect(nextEpisode(seasons, 'e1', (id) => seen.has(id))?.id).toBe('e3');
    seen.add('e3');
    expect(nextEpisode(seasons, 'e1', (id) => seen.has(id))).toBeNull();
  });

  it('filtro Todos / Não assistidos / Assistidos', () => {
    const { rs } = mk();
    rs.setWatched('b', true);
    const list: Item[] = ['a', 'b', 'c'].map((id) => ({ id, kind: 'vod', name: id }));
    expect(applyWatchFilter(list, 'all', rs)).toHaveLength(3);
    expect(applyWatchFilter(list, 'watched', rs).map((i) => i.id)).toEqual(['b']);
    expect(applyWatchFilter(list, 'unwatched', rs).map((i) => i.id)).toEqual(['a', 'c']);
  });
});
