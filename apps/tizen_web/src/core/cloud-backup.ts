// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { EngineApi } from '../types';
import { isRelayConfigured } from './relay';

export const MAX_CLOUD_BACKUP_BYTES = 600 * 1024;
export const CLOUD_BACKUP_SECRET_KEY = 'cloud_backup:code';
const DEFAULT_TIMEOUT_MS = 25_000;

export interface CloudBackupMeta {
  updatedAt: number;
}

export interface CloudBackupParseResult {
  id: string;
  code: string;
}

export interface CloudBackupTokenResult {
  id: string;
  token: string;
  code: string;
}

export interface CloudBackupSealResult {
  id: string;
  token: string;
  code: string;
  blob: string;
}

export interface CloudBackupOpenResult {
  effects?: unknown[];
  secrets?: Record<string, string>;
  player_prefs?: unknown;
}

export type CloudBackupFetch = (
  input: string,
  init?: { method?: string; headers?: Record<string, string>; body?: ArrayBuffer; signal?: AbortSignal },
) => Promise<{
  ok: boolean;
  status: number;
  arrayBuffer(): Promise<ArrayBuffer>;
}>;

export type CloudBackupErrorKey =
  | 'cloud_backup.invalid_code'
  | 'cloud_backup.not_found'
  | 'cloud_backup.forbidden'
  | 'cloud_backup.too_large'
  | 'cloud_backup.rate_limit'
  | 'cloud_backup.storage_full'
  | 'cloud_backup.bad_blob';

export class CloudBackupClientError extends Error {
  constructor(readonly key: CloudBackupErrorKey | null, message: string) {
    super(message);
    this.name = 'CloudBackupClientError';
  }
}

export function cloudBackupRelayUrl(base?: string): string {
  const raw = (base !== undefined ? base : ((import.meta.env.VITE_RELAY_URL as string | undefined) || '')).trim();
  return isRelayConfigured(raw) ? raw.replace(/\/$/, '') : '';
}

export function base64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i += 8192) {
    const slice = bytes.subarray(i, Math.min(bytes.length, i + 8192));
    bin += String.fromCharCode.apply(null, Array.prototype.slice.call(slice) as number[]);
  }
  return btoa(bin);
}

/** Perfil principal (`default` no wasm, `1` no SQLite nativo, ou o primeiro existente). */
export function mainProfileOf(raw: Pick<EngineApi, 'profiles'>): { id: string; hasPin: boolean } | null {
  try {
    const state = JSON.parse(raw.profiles()) as {
      profiles?: { id: string; has_pin?: boolean }[];
    };
    const list = Array.isArray(state?.profiles) ? state.profiles : [];
    const main = list.find((p) => p.id === 'default' || p.id === '1') ?? list[0];
    return main ? { id: main.id, hasPin: !!main.has_pin } : null;
  } catch {
    return null;
  }
}

function defaultFetch(): CloudBackupFetch {
  return (input, init) => fetch(input, init as RequestInit) as Promise<{
    ok: boolean;
    status: number;
    arrayBuffer(): Promise<ArrayBuffer>;
  }>;
}

async function runWithTimeout<T>(
  work: (signal?: AbortSignal) => Promise<T>,
  timeoutMs = DEFAULT_TIMEOUT_MS,
): Promise<T> {
  const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      work(ctl?.signal),
      new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => {
          ctl?.abort();
          reject(new Error(`tempo esgotado (${Math.round(timeoutMs / 1000)} s)`));
        }, timeoutMs);
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

function httpFailure(status: number, allowNotFound = false): CloudBackupClientError {
  if (status === 404 && allowNotFound) return new CloudBackupClientError('cloud_backup.not_found', 'HTTP 404');
  if (status === 401 || status === 403) return new CloudBackupClientError('cloud_backup.forbidden', `HTTP ${status}`);
  if (status === 413) return new CloudBackupClientError('cloud_backup.too_large', 'HTTP 413');
  if (status === 429) return new CloudBackupClientError('cloud_backup.rate_limit', 'HTTP 429');
  if (status === 507) return new CloudBackupClientError('cloud_backup.storage_full', 'HTTP 507');
  return new CloudBackupClientError(null, `HTTP ${status}`);
}

export async function uploadCloudBackup(
  baseUrl: string,
  id: string,
  token: string,
  blob: Uint8Array,
  fetchImpl: CloudBackupFetch = defaultFetch(),
): Promise<void> {
  if (blob.byteLength > MAX_CLOUD_BACKUP_BYTES) {
    throw new CloudBackupClientError('cloud_backup.too_large', 'too large');
  }
  const body = blob.buffer.slice(blob.byteOffset, blob.byteOffset + blob.byteLength) as ArrayBuffer;
  const res = await runWithTimeout((signal) =>
    fetchImpl(`${baseUrl}/backup/${encodeURIComponent(id)}`, {
      method: 'PUT',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/octet-stream',
      },
      body,
      signal,
    }),
  );
  if (!res.ok) throw httpFailure(res.status);
}

export async function downloadCloudBackup(
  baseUrl: string,
  id: string,
  fetchImpl: CloudBackupFetch = defaultFetch(),
): Promise<Uint8Array> {
  const res = await runWithTimeout((signal) =>
    fetchImpl(`${baseUrl}/backup/${encodeURIComponent(id)}`, {
      method: 'GET',
      signal,
    }),
  );
  if (!res.ok) throw httpFailure(res.status, true);
  const buf = await runWithTimeout(() => res.arrayBuffer());
  if (buf.byteLength > MAX_CLOUD_BACKUP_BYTES) {
    throw new CloudBackupClientError('cloud_backup.too_large', 'too large');
  }
  return new Uint8Array(buf);
}

export async function deleteCloudBackupRemote(
  baseUrl: string,
  id: string,
  token: string,
  fetchImpl: CloudBackupFetch = defaultFetch(),
): Promise<'deleted' | 'not_found'> {
  const res = await runWithTimeout((signal) =>
    fetchImpl(`${baseUrl}/backup/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      headers: {
        Authorization: `Bearer ${token}`,
      },
      signal,
    }),
  );
  if (res.status === 404) return 'not_found';
  if (!res.ok) throw httpFailure(res.status, true);
  return 'deleted';
}
