export function randomBytes(size: number): Uint8Array;
export function base64url(bytes: Uint8Array): string;
export function unbase64url(value: string): Uint8Array;
export function derivePairSecret(seed: Uint8Array): Promise<Uint8Array>;
export class SecureChannel {
  constructor(secret: Uint8Array, role: 'tv' | 'phone');
  encrypt(value: unknown): Promise<ArrayBuffer[]>;
  decrypt(frame: ArrayBuffer): Promise<unknown | null>;
}
