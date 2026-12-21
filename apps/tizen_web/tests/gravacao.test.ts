import { describe, expect, it } from 'vitest';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Core } from '../src/core/engine';
import { RecordingController, type RecordingBackend } from '../src/core/recorder';
import { setLang, tr } from '../src/ui/strings';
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
  it('exibe o texto obrigatório com Tarsio em pt/en/es', () => {
    for (const [lang, word] of [['pt-BR', 'conta e risco'], ['en', 'your own risk'], ['es', 'cuenta y riesgo']] as const) {
      setLang(lang);
      const body = tr('rec.notice_body');
      expect(body).toContain('Tarsio');
      expect(body.toLowerCase()).toContain(word);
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
});
