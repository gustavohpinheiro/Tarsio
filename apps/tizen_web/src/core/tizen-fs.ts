// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Envoltório sobre `tizen.filesystem` (TV Samsung) para listar armazenamento interno/USB,
 * checar espaço livre, gravar fluxos em blocos e apagar arquivos locais (Chromium 69 compatível).
 */

import type { RecordingStorageRoot } from '../types';

interface TizenStorage {
  label: string;
  type: 'INTERNAL' | 'EXTERNAL' | string;
  state: 'MOUNTED' | 'REMOVED' | 'UNMOUNTABLE' | string;
  capacity?: number;
  availableCapacity?: number;
}

interface TizenFileStream {
  writeBytes(bytes: number[]): void;
  close(): void;
}

interface TizenFileHandle {
  name: string;
  fullPath: string;
  isDirectory: boolean;
  toURI(): string;
  resolve(path: string): TizenFileHandle;
  createDirectory(path: string): TizenFileHandle;
  createFile(path: string): TizenFileHandle;
  deleteFile(fullPath: string, ok: () => void, err: (e: unknown) => void): void;
  openStream(mode: 'r' | 'w' | 'a', ok: (s: TizenFileStream) => void, err: (e: unknown) => void, encoding?: string): void;
}

interface TizenFilesystem {
  listStorages(ok: (list: TizenStorage[]) => void, err: (e: unknown) => void): void;
  getStorage(label: string, ok: (s: TizenStorage) => void, err: (e: unknown) => void): void;
  resolve(location: string, ok: (f: TizenFileHandle) => void, err: (e: unknown) => void, mode?: 'r' | 'rw' | 'w' | 'a'): void;
}

function tizenFs(): TizenFilesystem | null {
  const w = (typeof window !== 'undefined' ? window : undefined) as unknown as {
    tizen?: { filesystem?: TizenFilesystem };
  } | undefined;
  const fs = w?.tizen?.filesystem;
  return fs && typeof fs.resolve === 'function' ? fs : null;
}

export function hasTizenFs(): boolean {
  return tizenFs() !== null;
}

function resolveLoc(loc: string, mode: 'r' | 'rw'): Promise<TizenFileHandle> {
  const fs = tizenFs();
  if (!fs) return Promise.reject(new Error('tizen.filesystem indisponível'));
  return new Promise((resolve, reject) => {
    fs.resolve(loc, resolve, reject, mode);
  });
}

function getStorageInfo(label: string): Promise<TizenStorage | null> {
  const fs = tizenFs();
  if (!fs || typeof fs.getStorage !== 'function') return Promise.resolve(null);
  return new Promise((resolve) => {
    try {
      fs.getStorage(label, resolve, () => resolve(null));
    } catch {
      resolve(null);
    }
  });
}

export async function listTizenStorages(): Promise<RecordingStorageRoot[]> {
  const fs = tizenFs();
  if (!fs) return [];
  const storages = await new Promise<TizenStorage[]>((resolve) => {
    try {
      fs.listStorages(resolve, () => resolve([]));
    } catch {
      resolve([]);
    }
  });
  const out: RecordingStorageRoot[] = [];
  // Armazenamento interno garantido do widget (`wgt-private`) ou `downloads`.
  const internalEntry = storages.find((s) => s.type === 'INTERNAL' && s.state === 'MOUNTED');
  const internalLabel = internalEntry?.label ?? 'wgt-private';
  const internalInfo = await getStorageInfo(internalLabel);
  const internalAvail =
    typeof internalInfo?.availableCapacity === 'number'
      ? internalInfo.availableCapacity
      : typeof internalEntry?.availableCapacity === 'number'
        ? internalEntry.availableCapacity
        : null;
  const internalTotal =
    typeof internalInfo?.capacity === 'number'
      ? internalInfo.capacity
      : typeof internalEntry?.capacity === 'number'
        ? internalEntry.capacity
        : 0;
  out.push({
    id: 'wgt-private',
    label: 'Armazenamento interno',
    path: 'wgt-private/recordings',
    freeBytes: internalAvail ?? 0,
    totalBytes: Number(internalTotal),
    removable: false,
    freeKnown: internalAvail !== null,
  });

  for (const s of storages) {
    if (s.type === 'EXTERNAL' && s.state === 'MOUNTED' && s.label) {
      const info = await getStorageInfo(s.label);
      const avail =
        typeof info?.availableCapacity === 'number'
          ? info.availableCapacity
          : typeof s.availableCapacity === 'number'
            ? s.availableCapacity
            : null;
      out.push({
        id: 'usb:' + s.label,
        label: `USB (${s.label})`,
        path: s.label + '/recordings',
        freeBytes: avail ?? 0,
        totalBytes: Number(info?.capacity ?? s.capacity ?? 0),
        removable: true,
        freeKnown: avail !== null,
      });
    }
  }
  return out;
}

export interface TizenFileWriter {
  uri: string;
  fullPath: string;
  write(chunk: Uint8Array): void;
  close(): void;
  freeBytes(): Promise<number | null>;
}

export async function openTizenRecordingWriter(storageId: string | null | undefined, fileName: string): Promise<TizenFileWriter> {
  const loc = storageId && storageId.startsWith('usb:') ? storageId.slice(4) : 'wgt-private';
  const root = await resolveLoc(loc, 'rw');
  let recDir: TizenFileHandle;
  try {
    recDir = root.resolve('recordings');
  } catch {
    recDir = root.createDirectory('recordings');
  }
  const file = recDir.createFile(fileName);
  const stream = await new Promise<TizenFileStream>((resolve, reject) => {
    file.openStream('w', resolve, reject);
  });
  const uri = file.toURI();
  const fullPath = file.fullPath;
  const labelForStat = storageId && storageId.startsWith('usb:') ? storageId.slice(4) : '';
  let closed = false;

  return {
    uri,
    fullPath,
    write(chunk: Uint8Array): void {
      if (closed) throw new Error('stream closed');
      // Chromium 69 / Tizen FileStream.writeBytes espera array numérico em blocos moderados.
      const step = 32 * 1024;
      for (let off = 0; off < chunk.length; off += step) {
        const slice = chunk.subarray(off, Math.min(chunk.length, off + step));
        stream.writeBytes(Array.prototype.slice.call(slice) as number[]);
      }
    },
    close(): void {
      if (closed) return;
      closed = true;
      try { stream.close(); } catch { /* já fechado */ }
    },
    async freeBytes(): Promise<number | null> {
      if (labelForStat) {
        const info = await getStorageInfo(labelForStat);
        if (info && typeof info.availableCapacity === 'number' && Number.isFinite(info.availableCapacity)) {
          return info.availableCapacity;
        }
      }
      const roots = await listTizenStorages();
      const hit = roots.find((r) => r.id === (storageId || 'wgt-private'));
      if (!hit || hit.freeKnown === false) return null;
      return hit.freeBytes;
    },
  };
}

export async function deleteTizenRecordingFile(pathOrUri: string): Promise<boolean> {
  const fs = tizenFs();
  if (!fs || !pathOrUri) return false;
  try {
    const clean = pathOrUri.replace(/^file:\/\//i, '');
    const slash = clean.lastIndexOf('/');
    if (slash <= 0) return false;
    const parentPath = clean.slice(0, slash);
    const baseName = clean.slice(slash + 1);
    const parent = await resolveLoc(parentPath, 'rw');
    try {
      parent.resolve(baseName);
    } catch (e) {
      const name = (e as { name?: string } | null)?.name ?? '';
      if (name === 'NotFoundError') return true;
    }
    await new Promise<void>((resolve, reject) => {
      parent.deleteFile(clean, resolve, reject);
    });
    return true;
  } catch (e) {
    const name = (e as { name?: string } | null)?.name ?? '';
    return name === 'NotFoundError';
  }
}
