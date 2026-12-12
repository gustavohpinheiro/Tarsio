/**
 * Integração: carrega o wasm real (alvo nodejs) e processa uma playlist sintética de 100 mil
 * entradas gerada no próprio teste. Requer `npm run wasm:node` (o teste é pulado se faltar).
 */
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const here = path.dirname(fileURLToPath(import.meta.url));
const glue = path.join(here, 'wasm-node', 'iptv_wasm.js');
const available = fs.existsSync(glue);

interface Eng {
  load_m3u(id: string, bytes: Uint8Array, base?: string | null): string;
  counts(): string;
  categories(kind: string): string;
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
});
