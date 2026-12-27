// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Controlador de gravações:
 * - Gerencia preferências por perfil, aceite obrigatório do aviso, agendamento pelo EPG,
 *   verificação do limite `max_connections` e regra inviolável de conexão única.
 * - Android: reaproveita a conexão do player ativo via `TeeDataSource` (ou 1 conexão em segundo
 *   plano se o player estiver fechado).
 * - Tizen (AVPlay): como o AVPlay não expõe os bytes, só grava "sem assistir" (1 única conexão,
 *   parando o player antes e impedindo nova reprodução enquanto grava).
 */

import { isDesktopShell } from './net';
import { getLang } from '../ui/strings';
import { androidBridge, type NativeBridge, type NativeRecEvent } from '../player/android';
import type {
  Item,
  ProgramInfo,
  RecordingCanStart,
  RecordingEntry,
  RecordingPrefs,
  RecordingStatus,
  RecordingStorageRoot,
  RecordingStorageSummary,
} from '../types';
import type { Core } from './engine';
import { isTizen } from './platform';
import {
  deleteTizenRecordingFile,
  hasTizenFs,
  listTizenStorages,
  openTizenRecordingWriter,
} from './tizen-fs';

export const MIN_FREE_RESERVE_BYTES = 100 * 1024 * 1024;
export const RECORDING_LIMIT_OPTIONS_MB = [512, 1024, 2048, 4096, 8192, 16384, 0] as const;

export interface ActiveRecordingState {
  id: string;
  sourceId: string;
  channelId: string;
  channelName: string;
  programTitle: string | null;
  startedAt: number;
  scheduledEndAt: number | null;
  filePath: string;
  sizeBytes: number;
  durationSecs: number;
  reusingPlayerConn: boolean;
}

export interface RecordingBackend {
  readonly kind: 'android' | 'tizen' | 'unavailable';
  readonly supportsLiveTap: boolean;
  readonly supportsBackground: boolean;
  listStorages(): Promise<RecordingStorageRoot[]>;
  startActive(args: {
    id: string;
    storageId: string | null;
    titleHint: string;
    maxWriteBytes: number;
    reserveBytes: number;
  }): Promise<{ ok: boolean; path?: string; format?: string; error?: string }>;
  startBackground(args: {
    id: string;
    url: string;
    userAgent: string;
    storageId: string | null;
    titleHint: string;
    maxWriteBytes: number;
    reserveBytes: number;
    onProgress: (ev: { status: RecordingStatus; sizeBytes: number; durationSecs: number; path: string; format?: string; reason?: string }) => void;
    hasDrm?: (text: string) => boolean;
    isPlayerBusy?: () => boolean;
    shouldAbort?: () => string | null;
  }): Promise<{ ok: boolean; path?: string; format?: string; error?: string }>;
  stop(status: 'stopped' | 'completed', reason?: string): Promise<{ sizeBytes?: number; durationSecs?: number; path?: string; format?: string } | null>;
  deleteFile(path: string): Promise<boolean>;
}

export function sanitizeSlug(raw: string): string {
  let out = '';
  let lastDash = false;
  for (let i = 0; i < raw.length && out.length < 48; i++) {
    const c = raw[i];
    if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')) {
      out += c.toLowerCase();
      lastDash = false;
    } else if (!lastDash && out.length > 0) {
      out += '_';
      lastDash = true;
    }
  }
  while (out.endsWith('_')) out = out.slice(0, -1);
  return out || 'gravacao';
}

export function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${decimal(bytes / 1024, 1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${decimal(bytes / (1024 * 1024), 1)} MB`;
  return `${decimal(bytes / (1024 * 1024 * 1024), 2)} GB`;
}

/** Separador decimal do idioma da interface. */
function decimal(value: number, digits: number): string {
  const text = value.toFixed(digits);
  return getLang() === 'en' ? text : text.replace('.', ',');
}

export function fmtRecDuration(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`
    : `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
}

class AndroidBackend implements RecordingBackend {
  readonly kind = 'android' as const;
  readonly supportsLiveTap = true;
  readonly supportsBackground = true;

  constructor(private readonly bridge: NativeBridge) {}

  async listStorages(): Promise<RecordingStorageRoot[]> {
    try {
      const raw = this.bridge.recStorages?.();
      if (!raw) return [];
      const parsed = JSON.parse(raw) as RecordingStorageRoot[];
      return Array.isArray(parsed) ? parsed : [];
    } catch {
      return [];
    }
  }

  async startActive(args: {
    id: string;
    storageId: string | null;
    titleHint: string;
    maxWriteBytes: number;
    reserveBytes: number;
  }): Promise<{ ok: boolean; path?: string; format?: string; error?: string }> {
    try {
      const raw = this.bridge.recStartActive?.(
        args.id,
        args.storageId ?? '',
        args.titleHint,
        args.maxWriteBytes,
        args.reserveBytes,
      );
      return raw ? (JSON.parse(raw) as { ok: boolean; path?: string; format?: string; error?: string }) : { ok: false, error: 'unavailable' };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : 'error' };
    }
  }

  async startBackground(args: {
    id: string;
    url: string;
    userAgent: string;
    storageId: string | null;
    titleHint: string;
    maxWriteBytes: number;
    reserveBytes: number;
  }): Promise<{ ok: boolean; path?: string; format?: string; error?: string }> {
    try {
      const raw = this.bridge.recStartBackground?.(
        args.id,
        args.url,
        JSON.stringify({ userAgent: args.userAgent }),
        args.storageId ?? '',
        args.titleHint,
        args.maxWriteBytes,
        args.reserveBytes,
      );
      return raw ? (JSON.parse(raw) as { ok: boolean; path?: string; format?: string; error?: string }) : { ok: false, error: 'unavailable' };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : 'error' };
    }
  }

  async stop(status: 'stopped' | 'completed', reason?: string): Promise<{ sizeBytes?: number; durationSecs?: number; path?: string; format?: string } | null> {
    try {
      const raw = this.bridge.recStop?.(status, reason ?? '');
      if (!raw || raw === 'null') return null;
      return JSON.parse(raw) as { sizeBytes?: number; durationSecs?: number; path?: string; format?: string };
    } catch {
      return null;
    }
  }

  async deleteFile(path: string): Promise<boolean> {
    try {
      return !!this.bridge.recDeleteFile?.(path);
    } catch {
      return false;
    }
  }
}

function findTsSyncOffset(chunk: Uint8Array): number {
  for (let i = 0; i < chunk.length; i++) {
    if (chunk[i] !== 0x47) continue;
    if (i + 188 >= chunk.length || chunk[i + 188] === 0x47) return i;
  }
  return -1;
}

function isSeparateAudioHls(text: string): boolean {
  return /^#EXT-X-MEDIA:[^\r\n]*TYPE=AUDIO[^\r\n]*URI=/im.test(text);
}

function isFmp4Hls(text: string, segments: string[]): boolean {
  if (/^#EXT-X-MAP:/im.test(text)) return true;
  return segments.some((u) => /\.m4s(?:$|\?|#)/i.test(u));
}

export class TizenBackend implements RecordingBackend {
  readonly kind = 'tizen' as const;
  /** AVPlay não expõe os bytes do fluxo; gravar enquanto assiste exigiria 2ª conexão. */
  readonly supportsLiveTap = false;
  readonly supportsBackground = true;
  private abortCtl: AbortController | null = null;
  private activeReader: ReadableStreamDefaultReader<Uint8Array> | null = null;
  private activeWriter: Awaited<ReturnType<typeof openTizenRecordingWriter>> | null = null;
  private activeTask: Promise<void> | null = null;
  private wakeSleep: (() => void) | null = null;
  private stopped = false;
  private finalized = false;
  private stopInitiated = false;
  private activeSize = 0;
  private activePath = '';
  private activeStartMs = 0;

  constructor(private readonly defaultHasDrm?: (text: string) => boolean) {}

  async listStorages(): Promise<RecordingStorageRoot[]> {
    return listTizenStorages();
  }

  async startActive(): Promise<{ ok: boolean; error?: string }> {
    return { ok: false, error: 'tizen_no_live_tap' };
  }

  async startBackground(args: {
    id: string;
    url: string;
    userAgent: string;
    storageId: string | null;
    titleHint: string;
    maxWriteBytes: number;
    reserveBytes: number;
    onProgress: (ev: { status: RecordingStatus; sizeBytes: number; durationSecs: number; path: string; format?: string; reason?: string }) => void;
    hasDrm?: (text: string) => boolean;
    isPlayerBusy?: () => boolean;
    shouldAbort?: () => string | null;
  }): Promise<{ ok: boolean; path?: string; format?: string; error?: string }> {
    const initialAbort = args.shouldAbort?.() ?? (args.isPlayerBusy?.() ? 'parallel_connection_forbidden' : null);
    if (initialAbort) {
      return { ok: false, error: initialAbort };
    }
    this.stopped = false;
    this.finalized = false;
    this.stopInitiated = false;
    this.activeSize = 0;
    this.activeStartMs = Date.now();
    this.abortCtl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const fileName = `${sanitizeSlug(args.titleHint)}_${args.id}.ts`;
    let writer: Awaited<ReturnType<typeof openTizenRecordingWriter>>;
    try {
      writer = await openTizenRecordingWriter(args.storageId, fileName);
    } catch {
      return { ok: false, error: 'storage_unavailable' };
    }
    const afterWriterAbort = args.shouldAbort?.() ?? (args.isPlayerBusy?.() ? 'parallel_connection_forbidden' : null);
    if (afterWriterAbort) {
      writer.close();
      void deleteTizenRecordingFile(writer.uri);
      this.abortCtl = null;
      return { ok: false, error: afterWriterAbort };
    }
    this.activeWriter = writer;
    this.activePath = writer.uri;
    const signal = this.abortCtl?.signal;
    // Falha fechado: sem verificador explícito de DRM, recusa a gravação em vez de liberar.
    const hasDrm = args.hasDrm ?? this.defaultHasDrm ?? (() => true);
    // Chromium 69 (Tizen 5.5) descarta o cabeçalho `User-Agent` em silêncio no fetch por ser cabeçalho proibido;
    // no modo dev, `net.playbackUrl` já encaminha `ua` via proxy local sem abrir conexão extra.
    void args.userAgent;
    const fetchOpts = (): RequestInit | undefined => (signal ? { signal } : undefined);
    const cancelBody = (r: Response) => {
      try { void r.body?.cancel(); } catch { /* ignorado */ }
    };

    const finish = (status: RecordingStatus, reason?: string) => {
      if (this.finalized) return;
      this.finalized = true;
      this.stopped = true;
      this.wakeSleep?.();
      this.wakeSleep = null;
      try { this.abortCtl?.abort(); } catch { /* ignorado */ }
      try { void this.activeReader?.cancel(); } catch { /* ignorado */ }
      this.activeReader = null;
      this.abortCtl = null;
      writer.close();
      if (this.activeWriter === writer) this.activeWriter = null;
      if ((reason === 'drm_protected' || reason === 'fmp4_unsupported' || reason === 'hls_separate_audio' || reason === 'access_changed') && this.activeSize === 0) {
        void deleteTizenRecordingFile(writer.uri);
      }
      if (!this.stopInitiated) {
        args.onProgress({
          status: this.activeSize <= 0 && status !== 'failed' ? 'failed' : status,
          sizeBytes: this.activeSize,
          durationSecs: Math.max(0, Math.floor((Date.now() - this.activeStartMs) / 1000)),
          path: writer.uri,
          format: 'ts',
          reason: this.activeSize <= 0 && status !== 'failed' ? (reason ?? 'empty_recording') : reason,
        });
      }
    };

    const waitMs = (ms: number) =>
      new Promise<void>((resolve) => {
        if (this.stopped) { resolve(); return; }
        const t = setTimeout(() => {
          this.wakeSleep = null;
          resolve();
        }, ms);
        this.wakeSleep = () => {
          clearTimeout(t);
          this.wakeSleep = null;
          resolve();
        };
      });

    this.activeTask = (async () => {
      let lastCheckBytes = 0;
      let lastEmitMs = Date.now();
      let synced = false;
      const writeChecked = async (chunk: Uint8Array): Promise<boolean> => {
        if (this.stopped) return false;
        let data = chunk;
        if (!synced && this.activeSize === 0) {
          const off = findTsSyncOffset(chunk);
          if (off > 0) data = chunk.subarray(off);
          synced = true;
        }
        if (data.length === 0) return true;
        try {
          writer.write(data);
        } catch (err) {
          let free: number | null = null;
          try { free = await writer.freeBytes(); } catch { /* ignorado */ }
          const msg = err instanceof Error ? `${err.name} ${err.message}` : String(err);
          const looksFull =
            (free !== null && free <= args.reserveBytes) ||
            /quota|full|space|storage|enospc|edquot/i.test(msg);
          this.stopped = true;
          finish(
            this.activeSize > 0 ? 'stopped' : 'failed',
            looksFull ? 'storage_full' : 'io_error',
          );
          return false;
        }
        this.activeSize += data.length;
        if (args.maxWriteBytes > 0 && this.activeSize >= args.maxWriteBytes) {
          this.stopped = true;
          finish('stopped', 'storage_limit_reached');
          return false;
        }
        if (this.activeSize - lastCheckBytes >= 256 * 1024) {
          lastCheckBytes = this.activeSize;
          const free = await writer.freeBytes();
          if (free !== null && free <= args.reserveBytes) {
            this.stopped = true;
            finish('stopped', 'storage_full');
            return false;
          }
          if (free === null && args.maxWriteBytes <= 0) {
            this.stopped = true;
            finish('stopped', 'insufficient_storage');
            return false;
          }
        }
        const now = Date.now();
        if (now - lastEmitMs >= 1000) {
          lastEmitMs = now;
          args.onProgress({
            status: 'recording',
            sizeBytes: this.activeSize,
            durationSecs: Math.max(0, Math.floor((now - this.activeStartMs) / 1000)),
            path: writer.uri,
            format: 'ts',
          });
        }
        return true;
      };

      try {
        const preFetchAbort = args.shouldAbort?.() ?? (args.isPlayerBusy?.() ? 'parallel_connection_forbidden' : null);
        if (preFetchAbort) {
          finish('failed', preFetchAbort);
          return;
        }
        const res = await fetch(args.url, fetchOpts());
        if (!res.ok) {
          cancelBody(res);
          finish('failed', `HTTP ${res.status}`);
          return;
        }
        const ct = (res.headers.get('content-type') ?? '').toLowerCase();
        const isManifest =
          /\.(?:m3u8|mpd)(?:$|\?|#)/i.test(args.url) ||
          ct.includes('mpegurl') ||
          ct.includes('dash+xml');
        if (isManifest) {
          const initial = await res.text();
          if (hasDrm(initial)) {
            finish('failed', 'drm_protected');
            return;
          }
          if (isSeparateAudioHls(initial)) {
            finish('failed', 'hls_separate_audio');
            return;
          }
          let mediaUrl = args.url;
          let text = initial;
          if (/#EXT-X-STREAM-INF/i.test(text)) {
            const firstVariant = pickHlsVariant(args.url, text);
            if (!firstVariant) { finish('failed', 'empty_playlist'); return; }
            mediaUrl = firstVariant;
            const vrAbort = args.shouldAbort?.();
            if (vrAbort) { finish('failed', vrAbort); return; }
            const vr = await fetch(mediaUrl, fetchOpts());
            if (!vr.ok) { cancelBody(vr); finish('failed', `HTTP ${vr.status}`); return; }
            text = await vr.text();
            if (hasDrm(text)) {
              finish('failed', 'drm_protected');
              return;
            }
          }
          const seen = new Set<string>();
          while (!this.stopped) {
            const loopAbort = args.shouldAbort?.();
            if (loopAbort) { finish(this.activeSize > 0 ? 'stopped' : 'failed', loopAbort); return; }
            if (hasDrm(text)) {
              finish('failed', 'drm_protected');
              return;
            }
            if (isSeparateAudioHls(text)) {
              finish('failed', 'hls_separate_audio');
              return;
            }
            const parsed = parseHlsMedia(mediaUrl, text);
            if (isFmp4Hls(text, parsed.segments)) {
              finish('failed', 'fmp4_unsupported');
              return;
            }
            for (const segUrl of parsed.segments) {
              if (this.stopped) break;
              const segAbort = args.shouldAbort?.();
              if (segAbort) { finish(this.activeSize > 0 ? 'stopped' : 'failed', segAbort); return; }
              if (seen.has(segUrl)) continue;
              seen.add(segUrl);
              const sr = await fetch(segUrl, fetchOpts());
              if (!sr.ok) {
                cancelBody(sr);
                continue;
              }
              const reader = sr.body?.getReader();
              if (reader) {
                this.activeReader = reader;
                while (!this.stopped) {
                  const { done, value } = await reader.read();
                  if (done) break;
                  if (value && !(await writeChecked(value))) return;
                }
                if (this.activeReader === reader) this.activeReader = null;
              } else {
                const buf = new Uint8Array(await sr.arrayBuffer());
                if (!(await writeChecked(buf))) return;
              }
            }
            if (parsed.ended || this.stopped) break;
            await waitMs(Math.min(4000, Math.max(1000, parsed.targetSec * 500)));
            if (this.stopped) break;
            const mrAbort = args.shouldAbort?.();
            if (mrAbort) { finish(this.activeSize > 0 ? 'stopped' : 'failed', mrAbort); return; }
            const mr = await fetch(mediaUrl, fetchOpts());
            if (!mr.ok) {
              cancelBody(mr);
              break;
            }
            text = await mr.text();
          }
          if (!this.stopped) finish('completed');
          return;
        }

        const reader = res.body?.getReader();
        if (!reader) {
          finish('failed', 'stream_unsupported');
          return;
        }
        this.activeReader = reader;
        while (!this.stopped) {
          const { done, value } = await reader.read();
          if (done) break;
          if (value && !(await writeChecked(value))) return;
        }
        if (this.activeReader === reader) this.activeReader = null;
        if (!this.stopped) finish(this.activeSize > 0 ? 'completed' : 'failed', this.activeSize > 0 ? undefined : 'empty_body');
      } catch {
        if (!this.stopped) finish(this.activeSize > 0 ? 'stopped' : 'failed', this.activeSize > 0 ? 'network_interrupted' : 'network_error');
        else finish(this.activeSize > 0 ? 'stopped' : 'failed');
      }
    })();

    return { ok: true, path: writer.uri, format: 'ts' };
  }

  async stop(status: 'stopped' | 'completed', reason?: string): Promise<{ sizeBytes?: number; durationSecs?: number; path?: string; format?: string } | null> {
    if (this.stopped && this.finalized) return null;
    this.stopped = true;
    this.stopInitiated = true;
    this.wakeSleep?.();
    this.wakeSleep = null;
    try { this.abortCtl?.abort(); } catch { /* ignorado */ }
    try { void this.activeReader?.cancel(); } catch { /* ignorado */ }
    if (this.activeTask) {
      await Promise.race([this.activeTask, new Promise<void>((r) => setTimeout(r, 1500))]);
    }
    this.activeWriter?.close();
    this.activeWriter = null;
    this.activeReader = null;
    this.abortCtl = null;
    this.finalized = true;
    void status;
    void reason;
    return {
      sizeBytes: this.activeSize,
      durationSecs: Math.max(0, Math.floor((Date.now() - this.activeStartMs) / 1000)),
      path: this.activePath,
      format: 'ts',
    };
  }

  async deleteFile(path: string): Promise<boolean> {
    return deleteTizenRecordingFile(path);
  }
}

class UnavailableBackend implements RecordingBackend {
  readonly kind = 'unavailable' as const;
  readonly supportsLiveTap = false;
  readonly supportsBackground = false;
  async listStorages(): Promise<RecordingStorageRoot[]> { return []; }
  async startActive(): Promise<{ ok: boolean; error?: string }> { return { ok: false, error: 'storage_unavailable' }; }
  async startBackground(): Promise<{ ok: boolean; error?: string }> { return { ok: false, error: 'storage_unavailable' }; }
  async stop(): Promise<null> { return null; }
  async deleteFile(): Promise<boolean> { return false; }
}

function pickHlsVariant(baseUrl: string, text: string): string | null {
  let takeNext = false;
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    if (/^#EXT-X-STREAM-INF/i.test(line)) takeNext = true;
    else if (takeNext && !line.startsWith('#')) {
      try { return new URL(line, baseUrl).toString(); } catch { return line; }
    }
  }
  return null;
}

function parseHlsMedia(baseUrl: string, text: string): { segments: string[]; ended: boolean; targetSec: number } {
  const segments: string[] = [];
  let ended = false;
  let targetSec = 6;
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    if (/^#EXT-X-ENDLIST/i.test(line)) ended = true;
    else if (/^#EXT-X-TARGETDURATION:/i.test(line)) {
      const n = Number(line.split(':')[1]);
      if (Number.isFinite(n) && n > 0) targetSec = n;
    } else if (!line.startsWith('#')) {
      try { segments.push(new URL(line, baseUrl).toString()); } catch { segments.push(line); }
    }
  }
  return { segments, ended, targetSec };
}

export function createDefaultRecordingBackend(hasDrm?: (text: string) => boolean): RecordingBackend {
  const bridge = androidBridge();
  if (bridge && typeof bridge.recStartActive === 'function') return new AndroidBackend(bridge);
  if (isTizen() && hasTizenFs()) return new TizenBackend(hasDrm);
  return new UnavailableBackend();
}

export const MAX_RECORDING_ENTRIES = 500;

export interface RecordingControllerDeps {
  core: Core;
  nowSec: () => number;
  persistUser: () => void;
  connectionInfoFor: (sourceId: string) => { max: number; active: number; checkedAt: number } | undefined;
  isPlayerBusy: () => boolean;
  isAppHidden?: () => boolean;
  playingChannelId: () => string | null;
  stopPlayer: () => void | Promise<void>;
  /** Antes de a gravação abrir a própria conexão com o provedor. */
  beforeConnect?: () => void | Promise<void>;
  backend?: RecordingBackend;
  onChange?: () => void;
  onFinished?: (entry: RecordingEntry, reason?: string) => void;
}

export class RecordingController {
  readonly backend: RecordingBackend;
  private active: ActiveRecordingState | null = null;
  private startingBlocking = false;
  private accessEpoch = 0;
  private lastSyncAt = 0;
  private notifiedFinished = new Set<string>();

  constructor(private readonly d: RecordingControllerDeps) {
    // Falha fechado: se `recording_has_drm` não existir no núcleo, sempre recusa por precaução.
    this.backend = d.backend ?? createDefaultRecordingBackend((t) =>
      typeof this.d.core.raw.recording_has_drm === 'function' ? this.d.core.raw.recording_has_drm(t) : true,
    );
    if (typeof window !== 'undefined') {
      const host = ((window as unknown as { __tnNative?: { onRec?: (e: NativeRecEvent) => void } }).__tnNative ??= {});
      host.onRec = (e) => this.onNativeEvent(e);
    }
  }

  activeProfile(): { id: string; child: boolean; authPending: boolean } | null {
    try {
      const raw = this.d.core.raw.profiles?.();
      if (!raw) return null;
      const st = JSON.parse(raw) as { active: string; auth_pending?: boolean; profiles: { id: string; child: boolean }[] };
      const p = st.profiles.find((x) => x.id === st.active);
      return { id: st.active, child: p ? p.child : true, authPending: !!st.auth_pending };
    } catch {
      return null;
    }
  }

  isChildProfile(): boolean {
    const p = this.activeProfile();
    return !p || p.child;
  }

  prefs(profileId?: string): RecordingPrefs {
    const id = profileId ?? this.activeProfile()?.id;
    if (!id || !this.d.core.raw.recording_prefs) {
      return { enabled: false, notice_accepted: false, limit_mb: 2048 };
    }
    try {
      return JSON.parse(this.d.core.raw.recording_prefs(id)) as RecordingPrefs;
    } catch {
      return { enabled: false, notice_accepted: false, limit_mb: 2048 };
    }
  }

  isFeatureVisible(): boolean {
    // the computer shell cannot record yet: no menu, button or settings section
    if (isDesktopShell()) return false;
    const p = this.activeProfile();
    return !!p && !p.child && !p.authPending;
  }

  isRecordingEnabled(): boolean {
    if (!this.isFeatureVisible()) return false;
    const p = this.prefs();
    return p.enabled && p.notice_accepted;
  }

  acceptNotice(profileId?: string): RecordingPrefs {
    const active = this.activeProfile()?.id;
    const id = profileId ?? active;
    if (!id || id !== active || !this.d.core.raw.accept_recording_notice) throw new Error('PIN necessário');
    const updated = JSON.parse(this.d.core.raw.accept_recording_notice(id)) as RecordingPrefs;
    this.d.persistUser();
    this.d.onChange?.();
    return updated;
  }

  savePrefs(patch: Partial<RecordingPrefs>, profileId?: string): void {
    const active = this.activeProfile()?.id;
    const id = profileId ?? active;
    if (!id || id !== active || !this.d.core.raw.set_recording_prefs) throw new Error('PIN necessário');
    const next = { ...this.prefs(id), ...patch };
    this.d.core.raw.set_recording_prefs(id, JSON.stringify(next));
    this.d.persistUser();
    this.d.onChange?.();
  }

  list(): RecordingEntry[] {
    if (!this.isFeatureVisible() || !this.d.core.raw.recordings) return [];
    try {
      return JSON.parse(this.d.core.raw.recordings()) as RecordingEntry[];
    } catch {
      return [];
    }
  }

  activeState(): ActiveRecordingState | null {
    return this.active;
  }

  isRecording(): boolean {
    return this.active !== null;
  }

  isRecordingChannel(channelId: string): boolean {
    return this.active !== null && this.active.channelId === channelId;
  }

  /** Gravação em segundo plano (ou em preparação de partida no modo sem assistir) bloqueia qualquer abertura no player. */
  isBlockingPlayback(): boolean {
    return this.startingBlocking || (this.active !== null && !this.active.reusingPlayerConn);
  }

  reconcileOnBoot(): void {
    try {
      const changed = this.d.core.raw.recording_reconcile_interrupted?.(this.d.nowSec()) ?? 0;
      if (changed > 0) this.d.persistUser();
    } catch { /* perfil pendente */ }
  }

  async storages(): Promise<RecordingStorageRoot[]> {
    return this.backend.listStorages();
  }

  async selectedStorage(): Promise<RecordingStorageRoot | null> {
    const roots = await this.storages();
    if (!roots.length) return null;
    const wanted = this.prefs().storage_id;
    return (wanted ? roots.find((r) => r.id === wanted) : undefined) ?? roots[0];
  }

  async storageSummary(): Promise<RecordingStorageSummary> {
    const root = await this.selectedStorage();
    const free = root?.freeBytes ?? 0;
    if (!this.d.core.raw.recording_storage_summary) {
      return { used_bytes: 0, limit_mb: 2048, free_bytes: free, can_start: false, max_write_bytes: 0, reason: 'unavailable' };
    }
    try {
      return JSON.parse(this.d.core.raw.recording_storage_summary(free)) as RecordingStorageSummary;
    } catch {
      return { used_bytes: 0, limit_mb: 2048, free_bytes: free, can_start: false, max_write_bytes: 0, reason: 'unavailable' };
    }
  }

  canStart(
    sourceId: string,
    reusingPlayerConn: boolean,
    freeBytes: number,
    freedPlayerConn = false,
    freeKnown = true,
  ): RecordingCanStart {
    if (!this.d.core.raw.recording_can_start) return { ok: false, reason: 'unavailable' };
    const prefs = this.prefs();
    if (!freeKnown && prefs.limit_mb === 0) {
      return { ok: false, reason: 'insufficient_storage' };
    }
    const effectiveFree = !freeKnown && prefs.limit_mb > 0
      ? Math.max(freeBytes, prefs.limit_mb * 1024 * 1024 + MIN_FREE_RESERVE_BYTES)
      : freeBytes;
    const conn = this.d.connectionInfoFor(sourceId);
    const playerBusyOther = !reusingPlayerConn && this.d.isPlayerBusy();
    const raw = this.d.core.raw.recording_can_start(
      sourceId,
      reusingPlayerConn,
      conn ? JSON.stringify(conn) : '',
      playerBusyOther,
      effectiveFree,
      this.d.nowSec(),
      freedPlayerConn,
    );
    return JSON.parse(raw) as RecordingCanStart;
  }

  async startRecording(opts: {
    item: Item;
    programTitle?: string | null;
    scheduledEndAt?: number | null;
    reusingPlayerConn: boolean;
    playUrl?: string;
    userAgent?: string;
    existingId?: string;
  }): Promise<{ ok: boolean; reason?: string }> {
    if (this.active || this.startingBlocking) return { ok: false, reason: 'recording_already_active' };
    if (opts.reusingPlayerConn && !this.backend.supportsLiveTap) {
      return { ok: false, reason: 'tizen_no_live_tap' };
    }
    if (!opts.reusingPlayerConn && !this.backend.supportsBackground) {
      return { ok: false, reason: 'storage_unavailable' };
    }
    if (!opts.reusingPlayerConn && typeof this.d.core.raw.recording_has_drm !== 'function') {
      return { ok: false, reason: 'drm_protected' };
    }
    const startEpoch = this.accessEpoch;
    const startProfile = this.activeProfile();
    const startRev = this.d.core.raw.access_revision?.();
    const accessOrVisibilityChanged = (): boolean => {
      if (this.accessEpoch !== startEpoch) return true;
      const hidden = this.d.isAppHidden
        ? this.d.isAppHidden()
        : typeof document !== 'undefined' && !!document.hidden;
      if (hidden) return true;
      const cur = this.activeProfile();
      if (!cur || !startProfile || cur.id !== startProfile.id || cur.child || cur.authPending) return true;
      if (startRev !== undefined && this.d.core.raw.access_revision?.() !== startRev) return true;
      return false;
    };
    if (accessOrVisibilityChanged()) {
      return { ok: false, reason: 'access_changed' };
    }
    if (!opts.reusingPlayerConn) {
      this.startingBlocking = true;
    }
    try {
      const root = await this.selectedStorage();
      if (!root) return { ok: false, reason: 'storage_unavailable' };
      if (accessOrVisibilityChanged()) return { ok: false, reason: 'access_changed' };

      const sources = this.d.core.snapshot().sources;
      const srcId = sourceIdForRecording(sources, opts.item.id);
      const freeKnown = root.freeKnown !== false;

      // Pré-checagem (aviso/perfil/espaço) antes de eventualmente parar o player no modo 1-conexão.
      const pre = this.canStart(srcId, true, root.freeBytes, false, freeKnown);
      if (!pre.ok) return { ok: false, reason: pre.reason ?? 'blocked' };

      let freedConn = false;
      if (!opts.reusingPlayerConn && this.d.isPlayerBusy()) {
        const playingId = this.d.playingChannelId();
        const prevSrc = playingId ? sourceIdForRecording(sources, playingId) : '';
        await this.d.stopPlayer();
        freedConn = prevSrc === srcId && !this.d.isPlayerBusy();
      }
      if (accessOrVisibilityChanged()) return { ok: false, reason: 'access_changed' };

      const check = this.canStart(srcId, opts.reusingPlayerConn, root.freeBytes, freedConn, freeKnown);
      if (!check.ok) return { ok: false, reason: check.reason ?? 'blocked' };

      if (!opts.reusingPlayerConn && this.d.isPlayerBusy()) {
        return { ok: false, reason: 'parallel_connection_forbidden' };
      }

      const now = this.d.nowSec();
      const id = opts.existingId ?? ('rec_' + now.toString(36) + '_' + Math.floor(Math.random() * 1e6).toString(36));
      const prefs = this.prefs();
      const titleHint = opts.programTitle?.trim() ? `${opts.item.name}_${opts.programTitle}` : opts.item.name;
      const maxWrite = check.max_write_bytes ?? 0;

      if (!opts.existingId) {
        const entry: RecordingEntry = {
          id,
          source_id: srcId,
          channel_id: opts.item.id,
          channel_name: opts.item.name,
          program_title: opts.programTitle ?? null,
          started_at: now,
          scheduled_end_at: opts.scheduledEndAt ?? null,
          duration_secs: 0,
          file_path: '',
          size_bytes: 0,
          status: 'recording',
          format: 'ts',
          error: null,
          created_at: now,
          updated_at: now,
        };
        this.d.core.raw.recording_create?.(JSON.stringify(entry));
      } else {
        this.d.core.raw.recording_update?.(id, JSON.stringify({ status: 'recording', updated_at: now }));
      }
      this.d.persistUser();

      if (accessOrVisibilityChanged()) {
        this.d.core.raw.recording_update?.(
          id,
          JSON.stringify({ status: 'failed', error: 'access_changed', updated_at: this.d.nowSec() }),
        );
        this.d.persistUser();
        this.d.onChange?.();
        return { ok: false, reason: 'access_changed' };
      }

      if (!opts.reusingPlayerConn && this.d.isPlayerBusy()) {
        this.d.core.raw.recording_update?.(
          id,
          JSON.stringify({ status: 'failed', error: 'parallel_connection_forbidden', updated_at: this.d.nowSec() }),
        );
        this.d.persistUser();
        this.d.onChange?.();
        return { ok: false, reason: 'parallel_connection_forbidden' };
      }

      if (!opts.reusingPlayerConn) await this.d.beforeConnect?.();
      const res = opts.reusingPlayerConn
        ? await this.backend.startActive({
            id,
            storageId: prefs.storage_id ?? root.id,
            titleHint,
            maxWriteBytes: maxWrite,
            reserveBytes: MIN_FREE_RESERVE_BYTES,
          })
        : await this.backend.startBackground({
            id,
            url: opts.playUrl ?? '',
            userAgent: opts.userAgent ?? '',
            storageId: prefs.storage_id ?? root.id,
            titleHint,
            maxWriteBytes: maxWrite,
            reserveBytes: MIN_FREE_RESERVE_BYTES,
            onProgress: (ev) => this.handleProgress(id, ev),
            hasDrm: (text) =>
              typeof this.d.core.raw.recording_has_drm === 'function' ? this.d.core.raw.recording_has_drm(text) : true,
            isPlayerBusy: () => this.d.isPlayerBusy(),
            shouldAbort: () => (accessOrVisibilityChanged() ? 'access_changed' : null),
          });

      if (accessOrVisibilityChanged()) {
        if (res.ok) {
          await this.backend.stop('stopped', 'access_changed');
        }
        this.d.core.raw.recording_update?.(
          id,
          JSON.stringify({ status: 'failed', error: 'access_changed', updated_at: this.d.nowSec() }),
        );
        this.d.persistUser();
        this.d.onChange?.();
        return { ok: false, reason: 'access_changed' };
      }

      if (!res.ok) {
        this.d.core.raw.recording_update?.(
          id,
          JSON.stringify({ status: 'failed', error: res.error ?? 'start_failed', updated_at: this.d.nowSec() }),
        );
        this.d.persistUser();
        this.d.onChange?.();
        return { ok: false, reason: res.error ?? 'start_failed' };
      }

      this.active = {
        id,
        sourceId: srcId,
        channelId: opts.item.id,
        channelName: opts.item.name,
        programTitle: opts.programTitle ?? null,
        startedAt: now,
        scheduledEndAt: opts.scheduledEndAt ?? null,
        filePath: res.path ?? '',
        sizeBytes: 0,
        durationSecs: 0,
        reusingPlayerConn: opts.reusingPlayerConn,
      };
      this.d.core.raw.recording_update?.(
        id,
        JSON.stringify({ file_path: res.path ?? '', format: res.format ?? 'ts', updated_at: now }),
      );
      this.d.persistUser();
      this.d.onChange?.();
      return { ok: true };
    } finally {
      this.startingBlocking = false;
    }
  }

  private emitFinishedOnce(entry: RecordingEntry, reason?: string): void {
    if (this.notifiedFinished.has(entry.id)) return;
    this.notifiedFinished.add(entry.id);
    if (this.notifiedFinished.size > 128) {
      const first = this.notifiedFinished.values().next().value;
      if (first) this.notifiedFinished.delete(first);
    }
    this.d.onFinished?.(entry, reason);
  }

  async stopRecording(status: 'stopped' | 'completed' = 'stopped', reason?: string): Promise<void> {
    const cur = this.active;
    if (!cur) return;
    this.active = null;
    const res = await this.backend.stop(status, reason);
    const sizeBytes = res?.sizeBytes ?? cur.sizeBytes;
    const finalStatus: RecordingStatus = sizeBytes <= 0 ? 'failed' : status;
    try {
      const raw = this.d.core.raw.recording_update?.(
        cur.id,
        JSON.stringify({
          status: finalStatus,
          size_bytes: sizeBytes,
          duration_secs: res?.durationSecs ?? cur.durationSecs,
          file_path: res?.path ?? cur.filePath,
          format: res?.format ?? 'ts',
          error: finalStatus === 'failed' ? (reason ?? 'empty_recording') : reason ?? null,
          updated_at: this.d.nowSec(),
        }),
      );
      this.d.persistUser();
      if (raw) this.emitFinishedOnce(JSON.parse(raw) as RecordingEntry, reason);
    } catch { /* ignorado */ }
    this.d.onChange?.();
  }

  async stopForAccessChange(): Promise<void> {
    this.accessEpoch++;
    if (this.active) await this.stopRecording('stopped', 'access_changed');
  }

  /** Antes de apagar um perfil (aqui ou pela conta): encerra a gravação em andamento. */
  async stopForProfileRemoval(): Promise<void> {
    this.accessEpoch++;
    if (this.active) await this.stopRecording('stopped', 'profile_removed');
  }

  async cleanupProfileFiles(profileId: string, onRemoveCore: () => void): Promise<boolean> {
    await this.stopForProfileRemoval();
    const rawPaths = this.d.core.raw.recording_paths_for_profile?.(profileId);
    const paths = rawPaths ? (JSON.parse(rawPaths) as string[]) : [];
    for (const p of paths) {
      if (!p) continue;
      const deleted = await this.backend.deleteFile(p);
      if (!deleted) return false;
    }
    onRemoveCore();
    return true;
  }

  scheduleProgram(item: Item, prog: ProgramInfo): RecordingEntry {
    const srcId = sourceIdForRecording(this.d.core.snapshot().sources, item.id);
    const now = this.d.nowSec();
    const id = 'sched_' + now.toString(36) + '_' + Math.floor(Math.random() * 1e6).toString(36);
    const entry: RecordingEntry = {
      id,
      source_id: srcId,
      channel_id: item.id,
      channel_name: item.name,
      program_title: prog.t,
      started_at: prog.s,
      scheduled_end_at: prog.e,
      duration_secs: Math.max(0, prog.e - prog.s),
      file_path: '',
      size_bytes: 0,
      status: 'scheduled',
      format: 'ts',
      error: null,
      created_at: now,
      updated_at: now,
    };
    const created = this.d.core.raw.recording_create?.(JSON.stringify(entry));
    this.d.persistUser();
    this.d.onChange?.();
    return created ? (JSON.parse(created) as RecordingEntry) : entry;
  }

  async deleteRecording(id: string): Promise<boolean> {
    if (this.active?.id === id) {
      await this.stopRecording('stopped', 'deleted');
    }
    const existing = this.list().find((r) => r.id === id);
    if (existing?.file_path) {
      const removed = await this.backend.deleteFile(existing.file_path);
      if (!removed) return false;
    }
    const ok = this.d.core.raw.recording_delete?.(id) ?? false;
    this.d.persistUser();
    this.d.onChange?.();
    return ok;
  }

  /** Verifica gravações agendadas vencidas/prontas e fim automático de gravação programada. */
  async pollScheduled(onDue: (entry: RecordingEntry) => Promise<void>): Promise<void> {
    if (!this.isFeatureVisible()) return;
    const now = this.d.nowSec();
    if (this.active?.scheduledEndAt && now >= this.active.scheduledEndAt) {
      await this.stopRecording('completed', 'scheduled_end');
    }
    if (this.active || !this.isRecordingEnabled()) return;
    const list = this.list();
    for (const r of list) {
      if (r.status !== 'scheduled') continue;
      if (r.scheduled_end_at && now >= r.scheduled_end_at) {
        try {
          this.d.core.raw.recording_update?.(r.id, JSON.stringify({ status: 'failed', error: 'missed', updated_at: now }));
          this.d.persistUser();
        } catch { /* ignorado */ }
        continue;
      }
      if (now >= r.started_at) {
        await onDue(r);
        break;
      }
    }
  }

  private onNativeEvent(e: NativeRecEvent): void {
    const st = RecordingController.parseStatus(e.status);
    this.handleProgress(e.id, {
      status: st,
      sizeBytes: e.sizeBytes,
      durationSecs: e.durationSecs,
      path: e.path,
      format: e.format,
      reason: e.reason,
    });
  }

  private static parseStatus(s: string): RecordingStatus {
    if (s === 'recording' || s === 'completed' || s === 'stopped' || s === 'failed' || s === 'scheduled') return s;
    return 'stopped';
  }

  private handleProgress(
    id: string,
    ev: { status: RecordingStatus; sizeBytes: number; durationSecs: number; path: string; format?: string; reason?: string },
  ): void {
    if (this.active && this.active.id === id) {
      this.active.sizeBytes = ev.sizeBytes;
      this.active.durationSecs = ev.durationSecs;
      if (ev.path) this.active.filePath = ev.path;
    }
    const now = this.d.nowSec();
    const ended = ev.status !== 'recording';
    if (ended && this.active?.id === id) {
      this.active = null;
    }
    if (ended || now - this.lastSyncAt >= 5) {
      this.lastSyncAt = now;
      try {
        const raw = this.d.core.raw.recording_update?.(
          id,
          JSON.stringify({
            status: ev.status,
            size_bytes: ev.sizeBytes,
            duration_secs: ev.durationSecs,
            file_path: ev.path,
            format: ev.format ?? 'ts',
            error: ev.reason ?? null,
            updated_at: now,
          }),
        );
        if (ended) {
          this.d.persistUser();
          if (raw) this.emitFinishedOnce(JSON.parse(raw) as RecordingEntry, ev.reason);
        }
      } catch { /* ignorado */ }
    }
    this.d.onChange?.();
  }
}

/** Chave do aviso de fim de gravação. */
export function recordingEndKey(entry: { status: string }, reason?: string): string {
  if (reason === 'storage_full' || reason === 'storage_limit_reached') return 'rec.stopped_space';
  if (reason === 'drm_protected') return 'rec.err_drm';
  if (reason === 'hls_separate_audio') return 'rec.err_hls_separate_audio';
  if (reason === 'hls_variant_changed') return 'rec.err_hls_variant_changed';
  if (reason === 'fmp4_unsupported') return 'rec.err_fmp4';
  if (entry.status !== 'failed' && (reason === 'interrupted' || reason === 'network_interrupted')) return 'rec.interrupted';
  if (reason === 'scheduled_end' || entry.status === 'completed') return 'rec.completed';
  if (entry.status === 'failed') return 'rec.failed';
  return 'rec.stopped';
}

export function sourceIdForRecording(sources: { id: string }[], itemId: string): string {
  const ordered = [...sources].sort((a, b) => b.id.length - a.id.length);
  for (const s of ordered) {
    if (itemId.startsWith(s.id + ':') || itemId.startsWith('v' + s.id + ':')) return s.id;
  }
  return sources.length === 1 ? sources[0].id : '';
}
