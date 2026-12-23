// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it } from 'vitest';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Core } from '../src/core/engine';
import { EffectExecutor } from '../src/core/effects';
import { Net } from '../src/core/net';
import { RecordingController, TizenBackend, type RecordingBackend } from '../src/core/recorder';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import { PlaybackController } from '../src/ui/playback';
import { setLang, tr } from '../src/ui/strings';
import type { PlayerAdapter } from '../src/player/adapter';
import type { EngineApi, Item, ProgramInfo, RecordingEntry, RecordingStorageRoot } from '../src/types';

function loadCore(): Core {
  const dir = path.dirname(fileURLToPath(import.meta.url));
  const glue = path.join(dir, 'wasm-node', 'iptv_wasm.js');
  const { Engine } = createRequire(import.meta.url)(glue) as { Engine: new () => EngineApi };
  const raw = new Engine();
  const core = new Core(raw, () => '');
  core.dispatch({
    type: 'add_source',
    source: {
      id: 's1',
      name: 'S1',
      kind: 'm3u_url',
      url: 'http://x.invalid/l.m3u',
      username: null,
      secret_ref: null,
      user_agent: null,
      refresh_hours: null,
    },
  });
  raw.load_m3u(
    's1',
    new TextEncoder().encode('#EXTM3U\n#EXTINF:-1,Canal 1\nhttp://x.invalid/1.ts\n#EXTINF:-1,Canal 2\nhttp://x.invalid/2.ts\n'),
    null,
  );
  return core;
}

function mockBackend(opts: {
  kind?: 'android' | 'tizen' | 'unavailable';
  supportsLiveTap?: boolean;
  supportsBackground?: boolean;
  freeBytes?: number;
} = {}): RecordingBackend & { deleted: string[]; stoppedCount: number } {
  const deleted: string[] = [];
  let stoppedCount = 0;
  let activeProgress: ((ev: any) => void) | null = null;
  return {
    kind: opts.kind ?? 'android',
    supportsLiveTap: opts.supportsLiveTap ?? true,
    supportsBackground: opts.supportsBackground ?? true,
    deleted,
    get stoppedCount() { return stoppedCount; },
    async listStorages(): Promise<RecordingStorageRoot[]> {
      return [{ id: 'internal', label: 'Interno', path: '/data/rec', freeBytes: opts.freeBytes ?? 5_000_000_000, totalBytes: 10_000_000_000, removable: false }];
    },
    async startActive(args) {
      return { ok: true, path: `/data/rec/${args.id}.ts`, format: 'ts' };
    },
    async startBackground(args) {
      activeProgress = args.onProgress;
      return { ok: true, path: `/data/rec/${args.id}.ts`, format: 'ts' };
    },
    async stop() {
      stoppedCount++;
      activeProgress = null;
      return { sizeBytes: 4096, durationSecs: 15, path: '/data/rec/rec.ts', format: 'ts' };
    },
    async deleteFile(p: string) {
      deleted.push(p);
      return true;
    },
    // @ts-ignore helper para simular progresso
    emitFull() {
      activeProgress?.({ status: 'stopped', sizeBytes: 2048, durationSecs: 10, path: '/data/rec/rec.ts', reason: 'storage_full' });
    },
  };
}

describe('gravação (aviso, regras de rede, perfil infantil e EPG)', () => {
  it('exibe o texto obrigatório com lei, termos, DRM, Tarsio e conta e risco em pt/en/es', () => {
    for (const [lang, law, risk] of [
      ['pt-BR', 'lei', 'conta e risco'],
      ['en', 'laws', 'your own risk'],
      ['es', 'leyes', 'cuenta y riesgo'],
    ] as const) {
      setLang(lang);
      const body = tr('rec.notice_body');
      expect(body).toContain('Tarsio');
      expect(body).toContain('DRM');
      expect(body.toLowerCase()).toContain(law);
      expect(body.toLowerCase()).toContain(risk);
    }
    setLang('pt-BR');
  });

  it('fica desligada por padrão, exige aceite explícito antes de gravar e respeita perfil infantil', async () => {
    const core = loadCore();
    core.raw.profiles();
    const backend = mockBackend();
    let now = 1000;
    const rec = new RecordingController({
      core,
      nowSec: () => now,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
    });

    expect(rec.prefs().enabled).toBe(false);
    expect(rec.prefs().notice_accepted).toBe(false);
    expect(rec.isRecordingEnabled()).toBe(false);

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    const refused = await rec.startRecording({ item: ch, reusingPlayerConn: true });
    expect(refused.ok).toBe(false);
    expect(refused.reason).toBe('notice_required');

    // Não aceita ativar sem aceite.
    expect(() => rec.savePrefs({ enabled: true })).toThrow();

    rec.acceptNotice();
    rec.savePrefs({ enabled: true, limit_mb: 2048 });
    expect(rec.isRecordingEnabled()).toBe(true);

    const started = await rec.startRecording({ item: ch, programTitle: 'Telejornal', reusingPlayerConn: true });
    expect(started.ok).toBe(true);
    expect(rec.isRecording()).toBe(true);
    await rec.stopRecording('stopped');
    expect(rec.isRecording()).toBe(false);
    expect(rec.list().length).toBe(1);
    expect(rec.list()[0].program_title).toBe('Telejornal');

    // Apagar remove arquivo físico e metadados.
    const id = rec.list()[0].id;
    await rec.deleteRecording(id);
    expect(backend.deleted.length).toBe(1);
    expect(rec.list().length).toBe(0);

    // Perfil infantil não acessa nem aparece como habilitado.
    core.raw.add_profile('kid', 'Criança');
    core.raw.configure_child('kid', true, '');
    core.raw.select_profile('kid');
    expect(rec.isChildProfile()).toBe(true);
    expect(rec.isFeatureVisible()).toBe(false);
    expect(rec.isRecordingEnabled()).toBe(false);
    expect(rec.list()).toEqual([]);
  });

  it('nunca abre duas conexões simultâneas no Tizen e respeita max_connections', async () => {
    const core = loadCore();
    core.raw.profiles();
    let playerBusy = true;
    let playerStopped = false;
    const tizenBackend = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    let connInfo = { max: 1, active: 0, checkedAt: 990 };
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => connInfo,
      isPlayerBusy: () => playerBusy,
      playingChannelId: () => 's1:1',
      stopPlayer: () => { playerStopped = true; playerBusy = false; },
      backend: tizenBackend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    // Tizen não permite reusingPlayerConn=true.
    const liveTapAttempt = await rec.startRecording({ item: ch, reusingPlayerConn: true });
    expect(liveTapAttempt.ok).toBe(false);
    expect(liveTapAttempt.reason).toBe('tizen_no_live_tap');

    // Sem assistir (reusingPlayerConn=false) com playerBusy=true é recusado pelo check.
    expect(rec.canStart('s1', false, 5_000_000_000).reason).toBe('parallel_connection_forbidden');

    // Ao parar o player ("sem assistir"), funciona com 1 conexão e bloqueia nova reprodução enquanto grava.
    playerBusy = false;
    const okBg = await rec.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
    expect(okBg.ok).toBe(true);
    expect(rec.isBlockingPlayback()).toBe(true);
    await rec.stopRecording('stopped');
    expect(rec.isBlockingPlayback()).toBe(false);

    // Se esbarrar em max_connections=1, active=1, recusa iniciar.
    connInfo = { max: 1, active: 1, checkedAt: 995 };
    const limitCheck = rec.canStart('s1', false, 5_000_000_000);
    expect(limitCheck.ok).toBe(false);
    expect(limitCheck.reason).toBe('connection_limit_reached');
    void playerStopped;
  });

  it('agenda pelo EPG, inicia na janela e encerra ao chegar no fim do programa', async () => {
    const core = loadCore();
    core.raw.profiles();
    let now = 1000;
    const backend = mockBackend({ kind: 'android', supportsLiveTap: true, supportsBackground: true });
    const rec = new RecordingController({
      core,
      nowSec: () => now,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });

    const ch: Item = { id: 's1:2', kind: 'live', name: 'Canal 2' };
    const prog: ProgramInfo = { t: 'Documentário', s: 1200, e: 1500 };
    const sched = rec.scheduleProgram(ch, prog);
    expect(sched.status).toBe('scheduled');

    const dueCalls: RecordingEntry[] = [];
    await rec.pollScheduled(async (e) => { dueCalls.push(e); });
    expect(dueCalls.length).toBe(0);

    // Avança para o início do programa.
    now = 1205;
    await rec.pollScheduled(async (e) => {
      dueCalls.push(e);
      await rec.startRecording({
        item: ch,
        programTitle: e.program_title,
        scheduledEndAt: e.scheduled_end_at,
        reusingPlayerConn: false,
        playUrl: 'http://x.invalid/2.ts',
        existingId: e.id,
      });
    });
    expect(dueCalls.length).toBe(1);
    expect(rec.isRecording()).toBe(true);

    // Avança para o fim do programa: deve parar automaticamente como completed.
    now = 1505;
    await rec.pollScheduled(async () => {});
    expect(rec.isRecording()).toBe(false);
    expect(rec.list()[0].status).toBe('completed');
  });

  it('recusa iniciar quando espaço livre cai abaixo da reserva', async () => {
    const core = loadCore();
    core.raw.profiles();
    const backend = mockBackend({ freeBytes: 50 * 1024 * 1024 });
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });
    const r = await rec.startRecording({ item: { id: 's1:1', kind: 'live', name: 'Canal' }, reusingPlayerConn: true });
    expect(r.ok).toBe(false);
    expect(r.reason).toBe('insufficient_storage');
  });

  it('bloqueia toda reprodução (efeito play, CH+/CH-, número, prévia, local) durante gravação sem assistir', async () => {
    const core = loadCore();
    core.raw.profiles();
    const backend = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const order: string[] = [];
    const connect = backend.startBackground.bind(backend);
    backend.startBackground = (args) => { order.push('connect'); return connect(args); };
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
      beforeConnect: () => { order.push('hold'); },
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });
    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    expect((await rec.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' })).ok).toBe(true);
    // os downloads de fundo param antes de a gravação conectar
    expect(order).toEqual(['hold', 'connect']);
    expect(rec.isBlockingPlayback()).toBe(true);

    let openCalls = 0;
    let blockedEvents = 0;
    const fakeAdapter: PlayerAdapter = {
      name: 'avplay',
      init() {},
      on() {},
      async open() { openCalls++; },
      play() {},
      pause() {},
      stop() {},
      seekTo() {},
      position() { return 0; },
      duration() { return 0; },
      setRect() {},
      setAspect() {},
      tracks() { return []; },
      selectTrack() {},
      videoQuality() { return null; },
      setAudio() {},
      destroy() {},
      audioSupport: 'none',
    };
    const pb = new PlaybackController({
      core,
      net: new Net(),
      adapter: fakeAdapter,
      toScreen: (r) => r,
      nowSec: () => 1000,
      onProgressSaved: () => {},
      resume: new ResumeStore(new Store(new MemoryKV()), () => 1000),
      altServers: () => ({ servers: {}, hosts: {} }),
      playbackBlocked: () => rec.isBlockingPlayback(),
      onPlaybackBlocked: () => { blockedEvents++; },
    });
    const ex = new EffectExecutor({
      core,
      store: new Store(new MemoryKV()),
      loader: { refresh: async () => {}, forget: () => {} } as any,
      player: pb,
      onChange: () => {},
      toast: () => {},
      failText: () => '',
    });

    ex.execute(core.dispatch({ type: 'play_item', id: core.page('live', '', 0, 5).items[0].id }));
    ex.execute(core.dispatch({ type: 'key', key: 'ch_up' }));
    pb.preview(core.page('live', '', 0, 5).items[1].id, { x: 0, y: 0, w: 100, h: 100 });
    await pb.playLocalFile('Grav', 'file:///rec/a.ts');

    expect(openCalls).toBe(0);
    expect(blockedEvents).toBeGreaterThanOrEqual(4);
    await rec.stopRecording('stopped');
  });

  it('para o player antes de validar conexão, evita notificação duplicada e não apaga linha se arquivo falhar', async () => {
    const core = loadCore();
    core.raw.profiles();
    let playerBusy = true;
    const order: string[] = [];
    let finishedCount = 0;
    let allowDelete = false;
    const base = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const backend: RecordingBackend = {
      ...base,
      async stop(status, reason) {
        order.push('backend_stop');
        return base.stop(status, reason);
      },
      async deleteFile(p) {
        if (!allowDelete) return false;
        return base.deleteFile(p);
      },
    };
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => ({ max: 1, active: 1, checkedAt: 995 }),
      isPlayerBusy: () => playerBusy,
      playingChannelId: () => 's1:1',
      stopPlayer: () => {
        order.push('stop_player');
        playerBusy = false;
      },
      onFinished: () => {
        finishedCount++;
      },
      backend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    const started = await rec.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
    expect(started.ok).toBe(true);
    expect(order[0]).toBe('stop_player');

    await rec.stopRecording('stopped');
    const id = rec.list()[0].id;
    (rec as any).onNativeEvent({ t: 'rec', id, status: 'stopped', sizeBytes: 4096, durationSecs: 15, path: '/data/rec/rec.ts' });
    expect(finishedCount).toBe(1);

    expect(await rec.deleteRecording(id)).toBe(false);
    expect(rec.list().length).toBe(1);
    allowDelete = true;
    expect(await rec.deleteRecording(id)).toBe(true);
    expect(rec.list().length).toBe(0);
  });

  it('TizenBackend aborta fetch/reader ao atingir limite, fecha arquivo na parada manual, trata disco cheio e recusa DRM', async () => {
    const origFetch = globalThis.fetch;
    const origWindow = (globalThis as any).window;
    let closedCount = 0;
    let readerCancelled = 0;
    let throwDiskFull = false;
    let fakeFree: number | null = 2_000_000_000;

    try {
      const fakeStream = {
        writeBytes() {
          if (throwDiskFull) {
            const err = new Error('QuotaExceededError: disk full');
            err.name = 'QuotaExceededError';
            throw err;
          }
        },
        close() {
          closedCount++;
        },
      };
      const fakeDir: any = {
        resolve() { return fakeDir; },
        createDirectory() { return fakeDir; },
        createFile(name: string) {
          return {
            fullPath: 'wgt-private/recordings/' + name,
            toURI: () => 'file:///opt/usr/recordings/' + name,
            openStream(_m: string, ok: (s: any) => void) { ok(fakeStream); },
          };
        },
        deleteFile(_p: string, ok: () => void) { ok(); },
      };
      (globalThis as any).window = {
        tizen: {
          filesystem: {
            listStorages(ok: (l: any[]) => void) {
              ok([{ label: 'wgt-private', type: 'INTERNAL', state: 'MOUNTED', availableCapacity: fakeFree, capacity: 4_000_000_000 }]);
            },
            getStorage(_l: string, ok: (s: any) => void) {
              ok(fakeFree === null ? {} : { label: 'wgt-private', availableCapacity: fakeFree, capacity: 4_000_000_000 });
            },
            resolve(_loc: string, ok: (h: any) => void) { ok(fakeDir); },
          },
        },
      };

      let signalAborted = false;
      const chunk = new Uint8Array(188);
      chunk[0] = 0x47;
      (globalThis as any).fetch = (_url: string, init?: RequestInit) => {
        init?.signal?.addEventListener('abort', () => { signalAborted = true; });
        let sent = false;
        const body = {
          getReader() {
            return {
              async read() {
                if (!sent) { sent = true; return { done: false, value: chunk }; }
                await new Promise((r) => setTimeout(r, 50));
                return signalAborted ? { done: true, value: undefined } : { done: false, value: chunk };
              },
              async cancel() { readerCancelled++; },
            };
          },
        };
        return Promise.resolve({ ok: true, status: 200, headers: new Headers(), body });
      };

      const tb = new TizenBackend();
      const started = await tb.startBackground({
        id: 'tz1',
        url: 'http://x.invalid/live.ts',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'CanalTZ',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: () => {},
      });
      expect(started.ok).toBe(true);
      await new Promise((r) => setTimeout(r, 30));
      await tb.stop('stopped', 'user');
      expect(signalAborted).toBe(true);
      expect(readerCancelled).toBeGreaterThanOrEqual(1);
      expect(closedCount).toBe(1);

      signalAborted = false;
      readerCancelled = 0;
      const tbLimit = new TizenBackend();
      let limitEv: any = null;
      let abortedBeforeCallback = false;
      await tbLimit.startBackground({
        id: 'tz2',
        url: 'http://x.invalid/live.ts',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'Limit',
        maxWriteBytes: 100,
        reserveBytes: 10,
        onProgress: (ev) => {
          if (ev.status === 'stopped') {
            abortedBeforeCallback = signalAborted && readerCancelled > 0;
            limitEv = ev;
          }
        },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(limitEv?.reason).toBe('storage_limit_reached');
      expect(abortedBeforeCallback).toBe(true);

      throwDiskFull = true;
      fakeFree = 0;
      let diskEv: any = null;
      const tbFull = new TizenBackend();
      await tbFull.startBackground({
        id: 'tz3',
        url: 'http://x.invalid/live.ts',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'Full',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: (ev) => { if (ev.status !== 'recording') diskEv = ev; },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(diskEv?.reason).toBe('storage_full');
      throwDiskFull = false;
      fakeFree = 2_000_000_000;

      (globalThis as any).fetch = () => Promise.resolve({
        ok: true,
        status: 200,
        headers: new Headers({ 'content-type': 'application/vnd.apple.mpegurl' }),
        text: async () => '#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI="https://k.invalid/k"\n#EXTINF:4,\nseg.ts\n',
      });
      const core = loadCore();
      const tbDrm = new TizenBackend((t) => !!core.raw.recording_has_drm?.(t));
      let drmEv: any = null;
      await tbDrm.startBackground({
        id: 'tz_drm',
        url: 'http://x.invalid/live.m3u8',
        userAgent: 'PlayerUA/2.0',
        storageId: 'wgt-private',
        titleHint: 'Drm',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: (ev) => { if (ev.status === 'failed') drmEv = ev; },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(drmEv?.reason).toBe('drm_protected');

      // 5. No Chromium 69, fetch() descarta User-Agent em silêncio; cancela body quando !sr.ok; recusa fMP4 (#EXT-X-MAP) e áudio separado.
      let sawUaHeader = false;
      let cancelledErrBodies = 0;
      (globalThis as any).fetch = (url: string, init?: RequestInit) => {
        if (init?.headers && new Headers(init.headers).has('User-Agent')) sawUaHeader = true;
        if (url.endsWith('bad.m3u8')) {
          return Promise.resolve({
            ok: true,
            status: 200,
            headers: new Headers({ 'content-type': 'application/vnd.apple.mpegurl' }),
            text: async () => '#EXTM3U\n#EXTINF:4,\nhttp://x.invalid/fail.ts\n',
          });
        }
        if (url.endsWith('fail.ts')) {
          return Promise.resolve({
            ok: false,
            status: 404,
            headers: new Headers(),
            body: { cancel: async () => { cancelledErrBodies++; } },
          });
        }
        if (url.endsWith('fmp4.m3u8')) {
          return Promise.resolve({
            ok: true,
            status: 200,
            headers: new Headers({ 'content-type': 'application/vnd.apple.mpegurl' }),
            text: async () => '#EXTM3U\n#EXT-X-MAP:URI="init.mp4"\n#EXTINF:4,\nseg.m4s\n',
          });
        }
        return Promise.resolve({
          ok: true,
          status: 200,
          headers: new Headers({ 'content-type': 'application/vnd.apple.mpegurl' }),
          text: async () => '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="g",NAME="Audio",URI="a.m3u8"\n#EXT-X-STREAM-INF:BANDWIDTH=500000,AUDIO="g"\nv.m3u8\n',
        });
      };

      const tbUa = new TizenBackend((t) => !!core.raw.recording_has_drm?.(t));
      await tbUa.startBackground({
        id: 'tz_ua',
        url: 'http://x.invalid/bad.m3u8',
        userAgent: 'CustomPlayerUA/9',
        storageId: 'wgt-private',
        titleHint: 'UA',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: () => {},
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(sawUaHeader).toBe(false);
      expect(cancelledErrBodies).toBeGreaterThanOrEqual(1);

      let fmp4Ev: any = null;
      const tbFmp4 = new TizenBackend((t) => !!core.raw.recording_has_drm?.(t));
      await tbFmp4.startBackground({
        id: 'tz_fmp4',
        url: 'http://x.invalid/fmp4.m3u8',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'Fmp4',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: (ev) => { if (ev.status === 'failed') fmp4Ev = ev; },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(fmp4Ev?.reason).toBe('fmp4_unsupported');

      let sepEv: any = null;
      const tbSep = new TizenBackend((t) => !!core.raw.recording_has_drm?.(t));
      await tbSep.startBackground({
        id: 'tz_sep',
        url: 'http://x.invalid/master.m3u8',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'Sep',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: (ev) => { if (ev.status === 'failed') sepEv = ev; },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(sepEv?.reason).toBe('hls_separate_audio');
    } finally {
      globalThis.fetch = origFetch;
      (globalThis as any).window = origWindow;
    }
  });

  it('marca isBlockingPlayback antes dos awaits de partida e reconfere isPlayerBusy antes do fetch', async () => {
    const core = loadCore();
    core.raw.profiles();
    let releaseStorage!: () => void;
    let playerBusy = false;
    let startBgCalls = 0;
    const base = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const backend: RecordingBackend = {
      ...base,
      listStorages() {
        return new Promise((resolve) => {
          releaseStorage = async () => resolve(await base.listStorages());
        });
      },
      async startBackground(args) {
        startBgCalls++;
        return base.startBackground(args);
      },
    };
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => playerBusy,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    const startPromise = rec.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
    // Antes mesmo de listStorages resolver, a trava já bloqueia prévia/reprodução!
    expect(rec.isBlockingPlayback()).toBe(true);

    // Simula player ocupado antes de completar abertura: startRecording aborta e limpa a trava em erro.
    await new Promise((r) => setTimeout(r, 10));
    playerBusy = true;
    releaseStorage();
    const res = await startPromise;
    expect(res.ok).toBe(false);
    expect(res.reason).toBe('parallel_connection_forbidden');
    expect(startBgCalls).toBe(0);
    expect(rec.isBlockingPlayback()).toBe(false);
  });

  it('nunca apaga gravações ou arquivos existentes quando a lista ultrapassa 500 entradas', async () => {
    const core = loadCore();
    core.raw.profiles();
    const backend = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const rec = new RecordingController({
      core,
      nowSec: () => 2000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend,
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true, limit_mb: 0 });

    for (let i = 0; i < 505; i++) {
      const entry: RecordingEntry = {
        id: `old_${i}`,
        source_id: 's1',
        channel_id: 's1:1',
        channel_name: 'Canal 1',
        program_title: null,
        started_at: 1000 + i,
        scheduled_end_at: null,
        duration_secs: 60,
        file_path: `/data/rec/old_${i}.ts`,
        size_bytes: 1024,
        status: 'completed',
        format: 'ts',
        error: null,
        created_at: 1000 + i,
        updated_at: 1060 + i,
      };
      core.raw.recording_create?.(JSON.stringify(entry));
    }

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    const started = await rec.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
    expect(started.ok).toBe(true);
    await rec.stopRecording('completed');

    expect(backend.deleted).toEqual([]);
    expect(rec.list().length).toBe(506);
  });

  it('falha fechado se recording_has_drm ou verificador de DRM não existir', async () => {
    const origFetch = globalThis.fetch;
    const origWindow = (globalThis as any).window;
    let deletedTemp = false;
    try {
      const fakeDir: any = {
        resolve() { return fakeDir; },
        createDirectory() { return fakeDir; },
        createFile(name: string) {
          return {
            fullPath: 'wgt-private/recordings/' + name,
            toURI: () => 'file:///opt/usr/recordings/' + name,
            openStream(_m: string, ok: (s: any) => void) { ok({ writeBytes() {}, close() {} }); },
          };
        },
        deleteFile(_p: string, ok: () => void) { deletedTemp = true; ok(); },
      };
      (globalThis as any).window = {
        tizen: {
          filesystem: {
            listStorages(ok: (l: any[]) => void) {
              ok([{ label: 'wgt-private', type: 'INTERNAL', state: 'MOUNTED', availableCapacity: 2_000_000_000, capacity: 4_000_000_000 }]);
            },
            getStorage(_l: string, ok: (s: any) => void) {
              ok({ label: 'wgt-private', availableCapacity: 2_000_000_000, capacity: 4_000_000_000 });
            },
            resolve(_loc: string, ok: (h: any) => void) { ok(fakeDir); },
          },
        },
      };
      (globalThis as any).fetch = () => Promise.resolve({
        ok: true,
        status: 200,
        headers: new Headers({ 'content-type': 'application/vnd.apple.mpegurl' }),
        text: async () => '#EXTM3U\n#EXTINF:4,\nseg.ts\n',
      });

      // TizenBackend sem hasDrm falha fechado ao abrir playlist.
      const tbNoDrm = new TizenBackend();
      let evReason: string | undefined;
      await tbNoDrm.startBackground({
        id: 'tz_nodrm',
        url: 'http://x.invalid/clear.m3u8',
        userAgent: 'UA',
        storageId: 'wgt-private',
        titleHint: 'Clear',
        maxWriteBytes: 10_000_000,
        reserveBytes: 100_000,
        onProgress: (ev) => { if (ev.status === 'failed') evReason = ev.reason; },
      });
      await new Promise((r) => setTimeout(r, 40));
      expect(evReason).toBe('drm_protected');
      expect(deletedTemp).toBe(true);
    } finally {
      globalThis.fetch = origFetch;
      (globalThis as any).window = origWindow;
    }

    // RecordingController sem core.raw.recording_has_drm também recusa iniciar.
    const core = loadCore();
    core.raw.profiles();
    (core.raw as unknown as Record<string, unknown>).recording_has_drm = undefined;
    let bgCalls = 0;
    const base = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const rec = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend: {
        ...base,
        async startBackground(args) { bgCalls++; return base.startBackground(args); },
      },
    });
    rec.acceptNotice();
    rec.savePrefs({ enabled: true });

    const refused = await rec.startRecording({
      item: { id: 's1:1', kind: 'live', name: 'Canal 1' },
      reusingPlayerConn: false,
      playUrl: 'http://x.invalid/1.ts',
    });
    expect(refused.ok).toBe(false);
    expect(refused.reason).toBe('drm_protected');
    expect(bgCalls).toBe(0);
  });

  it('aborta startRecording e não chama fetch se perfil mudar ou app ficar oculto durante startingBlocking', async () => {
    const core = loadCore();
    core.raw.profiles();
    core.raw.add_profile('adult2', 'Outro');

    // Caso 1: app fica oculto durante await de selectedStorage.
    let hidden = false;
    let releaseStorage!: () => void;
    let bgCalls = 0;
    const base = mockBackend({ kind: 'tizen', supportsLiveTap: false, supportsBackground: true });
    const recHidden = new RecordingController({
      core,
      nowSec: () => 1000,
      persistUser: () => {},
      connectionInfoFor: () => undefined,
      isPlayerBusy: () => false,
      isAppHidden: () => hidden,
      playingChannelId: () => null,
      stopPlayer: () => {},
      backend: {
        ...base,
        listStorages() {
          return new Promise((resolve) => {
            releaseStorage = async () => resolve(await base.listStorages());
          });
        },
        async startBackground(args) { bgCalls++; return base.startBackground(args); },
      },
    });
    recHidden.acceptNotice();
    recHidden.savePrefs({ enabled: true });

    const ch: Item = { id: 's1:1', kind: 'live', name: 'Canal 1' };
    const hiddenPromise = recHidden.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
    expect(recHidden.isBlockingPlayback()).toBe(true);
    await new Promise((r) => setTimeout(r, 10));
    hidden = true;
    void recHidden.stopForAccessChange();
    releaseStorage();
    const resHidden = await hiddenPromise;
    expect(resHidden.ok).toBe(false);
    expect(resHidden.reason).toBe('access_changed');
    expect(bgCalls).toBe(0);
    expect(recHidden.isBlockingPlayback()).toBe(false);

    // Caso 2: perfil troca durante abertura do writer no TizenBackend, abortando antes do fetch().
    const origFetch = globalThis.fetch;
    const origWindow = (globalThis as any).window;
    let fetchCalls = 0;
    let releaseResolve!: () => void;
    try {
      const fakeDir: any = {
        resolve() { return fakeDir; },
        createDirectory() { return fakeDir; },
        createFile(name: string) {
          return {
            fullPath: 'wgt-private/recordings/' + name,
            toURI: () => 'file:///opt/usr/recordings/' + name,
            openStream(_m: string, ok: (s: any) => void) { ok({ writeBytes() {}, close() {} }); },
          };
        },
        deleteFile(_p: string, ok: () => void) { ok(); },
      };
      (globalThis as any).window = {
        tizen: {
          filesystem: {
            listStorages(ok: (l: any[]) => void) {
              ok([{ label: 'wgt-private', type: 'INTERNAL', state: 'MOUNTED', availableCapacity: 2_000_000_000, capacity: 4_000_000_000 }]);
            },
            getStorage(_l: string, ok: (s: any) => void) {
              ok({ label: 'wgt-private', availableCapacity: 2_000_000_000, capacity: 4_000_000_000 });
            },
            resolve(_loc: string, ok: (h: any) => void) {
              releaseResolve = () => ok(fakeDir);
            },
          },
        },
      };
      (globalThis as any).fetch = () => {
        fetchCalls++;
        return Promise.resolve({ ok: true, status: 200, headers: new Headers(), body: null });
      };

      const tb = new TizenBackend((t) => !!core.raw.recording_has_drm?.(t));
      const recSwitch = new RecordingController({
        core,
        nowSec: () => 1000,
        persistUser: () => {},
        connectionInfoFor: () => undefined,
        isPlayerBusy: () => false,
        isAppHidden: () => false,
        playingChannelId: () => null,
        stopPlayer: () => {},
        backend: tb,
      });
      const switchPromise = recSwitch.startRecording({ item: ch, reusingPlayerConn: false, playUrl: 'http://x.invalid/1.ts' });
      expect(recSwitch.isBlockingPlayback()).toBe(true);
      await new Promise((r) => setTimeout(r, 15));
      core.raw.select_profile('adult2');
      releaseResolve();
      const resSwitch = await switchPromise;
      expect(resSwitch.ok).toBe(false);
      expect(resSwitch.reason).toBe('access_changed');
      expect(fetchCalls).toBe(0);
      expect(recSwitch.isBlockingPlayback()).toBe(false);
    } finally {
      globalThis.fetch = origFetch;
      (globalThis as any).window = origWindow;
    }
  });
});
