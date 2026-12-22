// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { loadCore } from '../src/core/wasm';
import { EpgManager } from '../src/core/epg';
import { Net } from '../src/core/net';
import { IdbBlobStore, MemoryKV, Store } from '../src/core/storage';
import { PackedBlobStore } from '../src/core/blobs';

type BenchWindow = Window & { __epgBench?: unknown; __tnTimings?: Array<{ stage: string; ms: number; count?: number; maxMs?: number }> };
const win = window as BenchWindow;
const fail = (error: unknown) => { win.__epgBench = { error: error instanceof Error ? error.message : String(error) }; document.body.textContent = 'FAIL ' + JSON.stringify(win.__epgBench); };

void (async () => {
  const core = await loadCore();
  const playlist = '#EXTM3U\n' + Array.from({ length: 1000 }, (_, i) => `#EXTINF:-1,Canal Teste\nhttp://example.invalid/live/u/p/${i}.ts\n`).join('');
  core.raw.load_m3u('bench', new TextEncoder().encode(playlist), null);
  const blobs = new PackedBlobStore(new IdbBlobStore()); blobs.setCodec(core.codec ?? null);
  const store = new Store(new MemoryKV()); const now = Math.floor(Date.now() / 1000);
  let maxGap = 0; let previous = performance.now(); const gaps: string[] = [];
  const timer = setInterval(() => { const current = performance.now(); const gap = current - previous; if (gap > 100) gaps.push(`${Math.round(previous)}+${Math.round(gap)}`); maxGap = Math.max(maxGap, gap); previous = current; }, 10);
  const start = performance.now();
  let playing = false;
  const manager = new EpgManager({ core, net: new Net(), store, blobs, nowSec: () => now, isPlaying: () => playing, onUserDataChanged: () => {} });
  const [source] = await manager.addSource('Sintético', location.origin + '/__synthetic_epg');
  const first = core.page('live', '', 0, 1).items[0];
  const title = core.nowNext([first.id], now)[first.id]?.now?.t;
  if (title !== 'Programa atual') throw new Error('programação não publicada');
  const saved = core.raw.user_json();
  const restored = await loadCore();
  restored.raw.load_m3u('bench', new TextEncoder().encode(playlist), null);
  restored.raw.load_user_json(saved);
  const next = new EpgManager({ core: restored, net: new Net(), store, blobs, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {} });
  await next.loadCachedAll();
  const restoredId = restored.page('live', '', 0, 1).items[0].id;
  if (restored.nowNext([restoredId], now)[restoredId]?.now?.t !== title) throw new Error('restauração não preservou guia');
  await next.refreshSource(source.id);
  const withNew = await loadCore();
  withNew.raw.load_m3u('bench', new TextEncoder().encode(playlist + '#EXTINF:-1,Canal Teste\nhttp://example.invalid/live/u/p/1001.ts\n'), null);
  withNew.raw.load_user_json(saved);
  const third = new EpgManager({ core: withNew, net: new Net(), store, blobs, nowSec: () => now, isPlaying: () => false, onUserDataChanged: () => {} });
  await third.loadCachedAll();
  const newId = withNew.page('live', '', 1000, 1).items[0].id;
  if (withNew.nowNext([newId], now)[newId]?.now?.t !== title) throw new Error('canal novo sem guia');
  const slow = (await manager.addSource('Lento', location.origin + '/__synthetic_epg?slow=1', false)).find(s => s.name === 'Lento')!;
  const slowRefresh = manager.refreshSource(slow.id, true);
  await new Promise(resolve => setTimeout(resolve, 100));
  playing = true;
  await new Promise(resolve => setTimeout(resolve, 900));
  playing = false;
  await slowRefresh;
  const realStart = performance.now();
  const real = (await manager.addSource('Grande', location.origin + '/__synthetic_epg?real=1', false)).find(s => s.name === 'Grande')!;
  await manager.refreshSource(real.id, true);
  const realMs = performance.now() - realStart;
  const realSource = manager.sources().find(s => s.id === real.id)!;
  if (realSource.channel_count !== 2000 || realSource.programme_count < 80_000) throw new Error(`guia grande incompleto: ${realSource.channel_count}/${realSource.programme_count}`);
  clearInterval(timer);
  const timings = win.__tnTimings ?? [];
  const peak = timings.filter(t => t.stage === 'worker.epg.wasm_peak_bytes').reduce((a, t) => Math.max(a, t.ms), 0);
  const downloads = timings.filter(t => t.stage === 'worker.epg.download');
  const download = downloads[0];
  const matching = timings.filter(t => t.stage === 'background.epg.match');
  const heap = (performance as unknown as { memory?: { usedJSHeapSize?: number } }).memory?.usedJSHeapSize ?? null;
  if (!download || !peak) throw new Error('métricas do worker ausentes');
  if (matching.length < 3 || matching[0].count !== 1000 || matching[1].count !== 0 || matching[2].count !== 1) throw new Error('vínculos não foram reutilizados após reiniciar');
  if ((download.count ?? 0) < 50 * 1024 * 1024 || downloads.length < 2 || downloads[1].count !== 0) throw new Error('download ou revalidação inesperados');
  if (!timings.some(t => t.stage === 'worker.epg.pause' && t.ms >= 100)) throw new Error('pausa de reprodução não observada: ' + JSON.stringify(timings.filter(t => /download|pause/.test(t.stage)).map(t => `${t.stage}:${Math.round(t.ms)}:${t.count}`)));
  if (peak > 64 * 1024 * 1024 || maxGap > 250) throw new Error(`orçamento excedido: wasm=${peak}, pausa=${maxGap} [${gaps}]`);
  win.__epgBench = { ok: true, title, maxGapMs: maxGap, gaps, elapsedMs: performance.now() - start, downloadBytes: download.count, realGuideMs: realMs, realChannels: realSource.channel_count, realProgrammes: realSource.programme_count,
    wasmPeakBytes: peak, jsHeapBytes: heap, timings: timings.filter(t => t.stage.indexOf('epg.') >= 0 && t.stage !== 'worker.epg.match' && t.stage.indexOf('topic') < 0) };
  manager.dispose(); next.dispose(); third.dispose();
  document.body.textContent = 'DONE ' + JSON.stringify(win.__epgBench);
})().catch(fail);
