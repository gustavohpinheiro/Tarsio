import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
vi.mock('../public/index.html', () => ({ default: '<html></html>' }));
vi.mock('../public/phone.js', () => ({ default: '' }));
vi.mock('../public/protocol.js', () => ({ default: '' }));
import worker from '../src/index.js';
import { backup, cleanupBackup } from '../src/backup.js';
import {
  BACKUP_TOUCH_WINDOW,
  BACKUP_TTL,
  MAX_BACKUP_BYTES,
  MAX_BACKUP_IP_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_IDS,
  MAX_BACKUP_TOTAL_BYTES,
  MIN_BACKUP_BYTES,
} from '../src/limits.js';

function createDb(initialUsage = { rows: 0, bytes: 0 }, opts = {}) {
  const rows = new Map();
  const daily = new Map();
  const usage = { ...initialUsage };
  return {
    rows,
    daily,
    usage,
    prepare(sql) {
      const exec = (...args) => ({
            async first() {
              if (sql.startsWith('SELECT blob, expires_at FROM backups')) {
                const row = rows.get(args[0]);
                return row && row.expires_at > args[1] ? { blob: row.blob, expires_at: row.expires_at } : null;
              }
              if (sql.startsWith('SELECT token_hash, bytes, expires_at FROM backups')) {
                const row = rows.get(args[0]);
                return row ? { token_hash: row.token_hash, bytes: row.bytes, expires_at: row.expires_at } : null;
              }
              if (sql.startsWith('SELECT token_hash, expires_at FROM backups')) {
                const row = rows.get(args[0]);
                return row ? { token_hash: row.token_hash, expires_at: row.expires_at } : null;
              }
              if (sql.startsWith('SELECT new_ids, new_bytes FROM backup_ip_daily')) {
                const entry = daily.get(`${args[0]}:${args[1]}`);
                return entry ? { new_ids: entry.new_ids, new_bytes: entry.new_bytes } : null;
              }
              if (sql.startsWith('SELECT rows, bytes FROM backup_usage')) {
                return { ...usage };
              }
              return null;
            },
            async run() {
              if (sql.startsWith('DELETE FROM backups WHERE id = ? AND expires_at <= ?')) {
                const row = rows.get(args[0]);
                if (row && row.expires_at <= args[1]) {
                  rows.delete(args[0]);
                  usage.rows--;
                  usage.bytes -= row.bytes;
                }
                return { meta: { changes: row ? 1 : 0 } };
              }
              if (sql.startsWith('DELETE FROM backups WHERE expires_at <= ?')) {
                let changes = 0;
                for (const [k, v] of rows.entries()) {
                  if (v.expires_at <= args[0]) {
                    rows.delete(k);
                    usage.rows--;
                    usage.bytes -= v.bytes;
                    changes++;
                  }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('DELETE FROM backup_ip_daily WHERE day < ?')) {
                let changes = 0;
                for (const [k, v] of daily.entries()) {
                  if (v.day < args[0]) {
                    daily.delete(k);
                    changes++;
                  }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('DELETE FROM backups WHERE id = ? AND token_hash = ?')) {
                const row = rows.get(args[0]);
                if (row && row.token_hash === args[1]) {
                  rows.delete(args[0]);
                  usage.rows--;
                  usage.bytes -= row.bytes;
                  return { meta: { changes: 1 } };
                }
                return { meta: { changes: 0 } };
              }
              if (sql.startsWith('UPDATE backups SET expires_at = ?')) {
                const row = rows.get(args[1]);
                if (row && row.expires_at > args[2]) {
                  row.expires_at = args[0];
                  return { meta: { changes: 1 } };
                }
                return { meta: { changes: 0 } };
              }
              if (sql.startsWith('INSERT INTO backups')) {
                if (opts.throwOnInsert) throw opts.throwOnInsert;
                const [id, token_hash, blob, bytes, updated_at, expires_at] = args;
                const existing = rows.get(id);
                if (!existing) {
                  rows.set(id, { token_hash, blob: new Uint8Array(blob), bytes, updated_at, expires_at });
                  usage.rows++;
                  usage.bytes += bytes;
                  return { meta: { changes: 1 } };
                }
                if (existing.token_hash === token_hash || existing.expires_at <= updated_at) {
                  usage.bytes = usage.bytes - existing.bytes + bytes;
                  rows.set(id, { token_hash, blob: new Uint8Array(blob), bytes, updated_at, expires_at });
                  return { meta: { changes: 1 } };
                }
                return { meta: { changes: 0 } };
              }
              if (sql.startsWith('INSERT INTO backup_ip_daily')) {
                const [day, ip_hash, deltaIds, deltaBytes] = args;
                const key = `${day}:${ip_hash}`;
                const cur = daily.get(key) || { day, ip_hash, new_ids: 0, new_bytes: 0 };
                cur.new_ids += deltaIds;
                cur.new_bytes += deltaBytes;
                daily.set(key, cur);
                return { meta: { changes: 1 } };
              }
              return { meta: { changes: 0 } };
            },
      });
      return {
        bind: (...args) => exec(...args),
        first: () => exec().first(),
        run: () => exec().run(),
      };
    },
  };
}

function setup(initialUsage, opts) {
  const db = createDb(initialUsage, opts);
  const env = {
    BACKUP_DB: db,
    BACKUP_READ_LIMIT: { limit: vi.fn(async () => ({ success: true })) },
    BACKUP_WRITE_LIMIT: { limit: vi.fn(async () => ({ success: true })) },
    BACKUP_UNKNOWN_LIMIT: { limit: vi.fn(async () => ({ success: true })) },
  };
  return { env, db };
}

const VALID_ID = '23456789AB';
const VALID_TOKEN = 'tbk.' + 'A'.repeat(43);
const OTHER_TOKEN = 'tbk.' + 'B'.repeat(43);
const BLOB = new Uint8Array(80).fill(7);

function req(method, id = VALID_ID, { origin = 'null', token = VALID_TOKEN, body = undefined, ip = '192.0.2.10', headers = {} } = {}) {
  const h = { ...headers };
  if (origin !== undefined) h.Origin = origin;
  if (token) h.Authorization = `Bearer ${token}`;
  if (ip) h['CF-Connecting-IP'] = ip;
  return new Request(`https://relay.invalid/backup/${id}`, { method, headers: h, body });
}

beforeEach(() => {
  if (!globalThis.crypto?.subtle) globalThis.crypto = webcrypto;
});
afterEach(() => vi.restoreAllMocks());

describe('Cloud backup Worker', () => {
  it('routes /backup/ through the main worker fetch handler and handles CORS preflight', async () => {
    const { env } = setup();
    const optTizen = await worker.fetch(req('OPTIONS', VALID_ID, { origin: 'null', token: null }), env);
    expect(optTizen.status).toBe(204);
    expect(optTizen.headers.get('Access-Control-Allow-Origin')).toBe('null');
    expect(optTizen.headers.get('Access-Control-Allow-Methods')).toContain('PUT');

    const optAndroid = await worker.fetch(req('OPTIONS', VALID_ID, { origin: 'https://appassets.androidplatform.net', token: null }), env);
    expect(optAndroid.status).toBe(204);
    expect(optAndroid.headers.get('Access-Control-Allow-Origin')).toBe('https://appassets.androidplatform.net');

    const badOrigin = await worker.fetch(req('OPTIONS', VALID_ID, { origin: 'https://evil.invalid', token: null }), env);
    expect(badOrigin.status).toBe(403);
  });

  it('stores, reads, updates with write token, and deletes encrypted blobs without logging content', async () => {
    const { env, db } = setup();
    const log = vi.spyOn(console, 'log');
    const error = vi.spyOn(console, 'error');
    const payload = new TextEncoder().encode('TSBK\x01' + 'secret-ciphertext-data'.repeat(5));

    const putRes = await backup(req('PUT', VALID_ID, { body: payload }), env);
    expect(putRes.status).toBe(200);
    expect(db.rows.get(VALID_ID).token_hash).not.toContain(VALID_TOKEN);
    expect(db.rows.get(VALID_ID).token_hash).toMatch(/^[0-9a-f]{64}$/);

    const getRes = await backup(req('GET', VALID_ID, { token: null }), env);
    expect(getRes.status).toBe(200);
    expect(getRes.headers.get('Content-Type')).toBe('application/octet-stream');
    expect(new Uint8Array(await getRes.arrayBuffer())).toEqual(payload);

    // Update with same token renews expiration and replaces blob
    const payload2 = new Uint8Array(100).fill(9);
    db.rows.get(VALID_ID).expires_at = Math.floor(Date.now() / 1000) + 100;
    const updateRes = await backup(req('PUT', VALID_ID, { body: payload2 }), env);
    expect(updateRes.status).toBe(200);
    expect(db.rows.get(VALID_ID).expires_at).toBeGreaterThan(Math.floor(Date.now() / 1000) + BACKUP_TTL - 10);

    const getRes2 = await backup(req('GET', VALID_ID, { token: null }), env);
    expect(new Uint8Array(await getRes2.arrayBuffer())).toEqual(payload2);

    // Delete with valid token
    const delRes = await backup(req('DELETE', VALID_ID), env);
    expect(delRes.status).toBe(200);
    expect((await backup(req('GET', VALID_ID, { token: null }), env)).status).toBe(404);
    expect(log).not.toHaveBeenCalled();
    expect(error).not.toHaveBeenCalled();
  });

  it('rejects overwrite and delete with wrong or missing write token', async () => {
    const { env } = setup();
    expect((await backup(req('PUT', VALID_ID, { token: null, body: BLOB }), env)).status).toBe(401);
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), env)).status).toBe(200);
    expect((await backup(req('PUT', VALID_ID, { token: OTHER_TOKEN, body: BLOB }), env)).status).toBe(403);
    expect((await backup(req('DELETE', VALID_ID, { token: OTHER_TOKEN }), env)).status).toBe(403);
    expect((await backup(req('DELETE', VALID_ID, { token: 'bad' }), env)).status).toBe(401);
    expect((await backup(req('GET', VALID_ID, { token: null }), env)).status).toBe(200);
  });

  it('enforces size limits, valid backup IDs, and methods', async () => {
    const { env } = setup();
    expect((await backup(req('GET', 'bad-id!', { token: null }), env)).status).toBe(400);
    expect((await backup(req('POST', VALID_ID, { body: BLOB }), env)).status).toBe(405);
    expect((await backup(req('PUT', VALID_ID, { body: new Uint8Array(MIN_BACKUP_BYTES - 1) }), env)).status).toBe(400);
    expect((await backup(req('PUT', VALID_ID, { body: new Uint8Array(MAX_BACKUP_BYTES + 1) }), env)).status).toBe(413);
    expect((await backup(req('PUT', VALID_ID, { headers: { 'Content-Length': String(MAX_BACKUP_BYTES + 1) }, body: BLOB }), env)).status).toBe(413);
  });

  it('enforces per-IP read/write/unknown rate limits', async () => {
    const { env } = setup();
    env.BACKUP_WRITE_LIMIT.limit.mockResolvedValueOnce({ success: false });
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), env)).status).toBe(429);

    env.BACKUP_READ_LIMIT.limit.mockResolvedValueOnce({ success: false });
    expect((await backup(req('GET', VALID_ID, { token: null }), env)).status).toBe(429);

    env.BACKUP_UNKNOWN_LIMIT.limit.mockResolvedValueOnce({ success: false });
    expect((await backup(req('GET', VALID_ID, { token: null, ip: null }), env)).status).toBe(429);
  });

  it('handles 180-day inactivity expiration, expired-row token takeover, and scheduled cleanup of blobs and IP daily rows', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-01-01T00:00:00Z'));
      const { env, db } = setup();
      expect((await backup(req('PUT', VALID_ID, { body: BLOB }), env)).status).toBe(200);
      const initialExpiry = db.rows.get(VALID_ID).expires_at;
      expect(db.daily.size).toBe(1);
      const [dailyRow] = [...db.daily.values()];
      expect(dailyRow.ip_hash).toMatch(/^[0-9a-f]{64}$/);
      expect(dailyRow.ip_hash).not.toContain('192.0.2.10');

      // Reading after the touch window extends expiration
      vi.advanceTimersByTime((BACKUP_TOUCH_WINDOW + 10) * 1000);
      expect((await backup(req('GET', VALID_ID, { token: null }), env)).status).toBe(200);
      expect(db.rows.get(VALID_ID).expires_at).toBeGreaterThan(initialExpiry);

      // Reading past full TTL returns 404; overwriting in-place with a DIFFERENT token replaces token_hash
      vi.advanceTimersByTime((BACKUP_TTL + 10) * 1000);
      expect((await backup(req('GET', VALID_ID, { token: null }), env)).status).toBe(404);
      expect(db.rows.has(VALID_ID)).toBe(true);
      expect((await backup(req('PUT', VALID_ID, { token: OTHER_TOKEN, body: BLOB }), env)).status).toBe(200);
      expect((await backup(req('PUT', VALID_ID, { token: VALID_TOKEN, body: BLOB }), env)).status).toBe(403);

      // Scheduled worker cleanup purges both expired backups and past-day IP counters
      vi.advanceTimersByTime((BACKUP_TTL + 86400 + 10) * 1000);
      expect(db.daily.size).toBeGreaterThan(0);
      const pending = [];
      await worker.scheduled({}, env, { waitUntil: (p) => pending.push(p) });
      await Promise.all(pending);
      expect(db.rows.has(VALID_ID)).toBe(false);
      expect(db.daily.size).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it('enforces per-IP daily quota for new IDs and new bytes, storing only IP hash', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-02-01T12:00:00Z'));
      const { env } = setup();
      // Daily new ID cap (5 per IP/day)
      for (let i = 0; i < MAX_BACKUP_IP_DAILY_IDS; i++) {
        const id = `23456789A${BACKUP_IDS[i]}`;
        expect((await backup(req('PUT', id, { body: BLOB }), env)).status).toBe(200);
      }
      expect((await backup(req('PUT', '23456789AZ', { body: BLOB }), env)).status).toBe(429);

      // Daily new bytes cap (2 MiB per IP/day) from another IP
      const bigChunk = new Uint8Array(MAX_BACKUP_BYTES).fill(5); // 600 KiB
      for (let i = 0; i < 3; i++) {
        const id = `33456789A${BACKUP_IDS[i]}`;
        expect((await backup(req('PUT', id, { ip: '198.51.100.7', body: bigChunk }), env)).status).toBe(200);
      }
      // 3 * 600 KiB = 1800 KiB; 4th * 600 KiB = 2400 KiB > MAX_BACKUP_IP_DAILY_BYTES (2048 KiB)
      expect(3 * MAX_BACKUP_BYTES).toBeLessThanOrEqual(MAX_BACKUP_IP_DAILY_BYTES);
      expect(4 * MAX_BACKUP_BYTES).toBeGreaterThan(MAX_BACKUP_IP_DAILY_BYTES);
      expect((await backup(req('PUT', '33456789AZ', { ip: '198.51.100.7', body: bigChunk }), env)).status).toBe(429);
    } finally {
      vi.useRealTimers();
    }
  });

  it('enforces global storage bounds (400 MiB) and returns 507 on D1 storage full error', async () => {
    const { env: envRows } = setup({ rows: 200000, bytes: 1024 });
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), envRows)).status).toBe(507);

    const { env: envBytes } = setup({ rows: 100, bytes: MAX_BACKUP_TOTAL_BYTES });
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), envBytes)).status).toBe(507);

    const { env: envD1Full } = setup(undefined, { throwOnInsert: new Error('D1_ERROR: database or disk is full') });
    const fullRes = await backup(req('PUT', VALID_ID, { body: BLOB }), envD1Full);
    expect(fullRes.status).toBe(507);
    expect(await fullRes.json()).toEqual({ error: 'storage full' });
  });
});

const BACKUP_IDS = '23456789ABCDEFGH';
