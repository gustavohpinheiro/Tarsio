// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { PreparedCatalog } from './sources';

/** Falha de transferência não impede a gravação e adoção pelo manifesto. */
export function postPrepared(port: { postMessage(message: unknown, transfer: Transferable[]): void }, prepared: PreparedCatalog): boolean {
  try { port.postMessage({ type: 'catalog_prepared', prepared }, Object.values(prepared.buffers ?? {})); return true; }
  catch { return false; }
}
