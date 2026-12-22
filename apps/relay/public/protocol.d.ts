// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export function randomBytes(size: number): Uint8Array;
export function base64url(bytes: Uint8Array): string;
export function unbase64url(value: string): Uint8Array;
export function derivePairSecret(seed: Uint8Array): Promise<Uint8Array>;
export function deriveEntryToken(secret: Uint8Array): Promise<string>;
export class SecureChannel {
  lastSession: string;
  constructor(secret: Uint8Array, role: 'tv' | 'phone', options?: { received?: Record<string, number>; onReceive?: (received: Record<string, number>) => void });
  encrypt(value: unknown): Promise<ArrayBuffer[]>;
  decrypt(frame: ArrayBuffer): Promise<unknown | null>;
}
