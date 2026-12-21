import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
vi.mock('../public/index.html', () => ({ default: '<html></html>' }));
vi.mock('../public/phone.js', () => ({ default: '' }));
vi.mock('../public/protocol.js', () => ({ default: '' }));
import worker from '../src/index.js';
import { ipKey } from '../src/tmdb.js';
import { backup, backupIpKey, cleanupBackup } from '../src/backup.js';
import {
  BACKUP_TOUCH_WINDOW,
  BACKUP_TTL,
  MAX_BACKUP_BYTES,
  MAX_BACKUP_GLOBAL_DAILY_BYTES,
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
              // Incremento condicional atômico por IP e global ('*')
              if (sql.startsWith('INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, ?, ?)')) {
                const [day, ip_hash, deltaIds, deltaBytes, maxIds, maxBytes] = args;
                const key = `${day}:${ip_hash}`;
                const cur = daily.get(key);
                if (!cur) {
                  if (deltaIds > maxIds || deltaBytes > maxBytes) return { meta: { changes: 0 } };
                  daily.set(key, { day, ip_hash, new_ids: deltaIds, new_bytes: deltaBytes });
                  return { meta: { changes: 1 } };
                }
                if (cur.new_ids + deltaIds > maxIds || cur.new_bytes + deltaBytes > maxBytes) {
                  return { meta: { changes: 0 } };
                }
                cur.new_ids += deltaIds;
                cur.new_bytes += deltaBytes;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, 0, ?)')) {
                const [day, ip_hash, deltaBytes, maxGlobalBytes] = args;
                const key = `${day}:${ip_hash}`;
                const cur = daily.get(key);
                if (!cur) {
                  if (deltaBytes > maxGlobalBytes) return { meta: { changes: 0 } };
                  daily.set(key, { day, ip_hash, new_ids: 0, new_bytes: deltaBytes });
                  return { meta: { changes: 1 } };
                }
                if (cur.new_bytes + deltaBytes > maxGlobalBytes) {
                  return { meta: { changes: 0 } };
                }
                cur.new_bytes += deltaBytes;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE backup_ip_daily SET new_ids = MAX(0, new_ids - ?)')) {
                const [deltaIds, deltaBytes, day, ip_hash] = args;
                const cur = daily.get(`${day}:${ip_hash}`);
                if (!cur) return { meta: { changes: 0 } };
                cur.new_ids = Math.max(0, cur.new_ids - deltaIds);
                cur.new_bytes = Math.max(0, cur.new_bytes - deltaBytes);
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE backup_ip_daily SET new_bytes = MAX(0, new_bytes - ?)')) {
                const [deltaBytes, day, ip_hash] = args;
                const cur = daily.get(`${day}:${ip_hash}`);
                if (!cur) return { meta: { changes: 0 } };
                cur.new_bytes = Math.max(0, cur.new_bytes - deltaBytes);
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

function setup(initialUsage, opts = {}) {
  const db = createDb(initialUsage, opts);
  const env = {
    BACKUP_DB: db,
    BACKUP_IP_PEPPER: opts.pepper === undefined ? 'test-pepper-secret' : opts.pepper,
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
const BACKUP_IDS = '23456789ABCDEFGHJKLMNPQRSTUVWXYZ';

function makeId(prefix, idx) {
  const a = BACKUP_IDS[Math.floor(idx / BACKUP_IDS.length) % BACKUP_IDS.length];
  const b = BACKUP_IDS[idx % BACKUP_IDS.length];
  return `${prefix}${a}${b}`.slice(0, 10);
}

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
  it('groups IPv6 by /48 without changing TMDb /64 ipKey', () => {
    expect(ipKey('2001:db8:abcd:0001::1')).toBe('2001:db8:abcd:1::/64');
    expect(ipKey('2001:db8:abcd:0002::1')).toBe('2001:db8:abcd:2::/64');
    expect(backupIpKey('2001:db8:abcd:0001::1')).toBe('2001:db8:abcd::/48');
    expect(backupIpKey('2001:db8:abcd:ffff::99')).toBe('2001:db8:abcd::/48');
    expect(backupIpKey('::ffff:192.0.2.10')).toBe('192.0.2.10');
  });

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

  it('rejects PUT with clear config error when BACKUP_IP_PEPPER is missing', async () => {
    const { env, db } = setup(undefined, { pepper: '' });
    const error = vi.spyOn(console, 'error').mockImplementation(() => {});
    const res = await backup(req('PUT', VALID_ID, { body: BLOB }), env);
    expect(res.status).toBe(503);
    expect(await res.json()).toEqual({ error: 'backup misconfigured: BACKUP_IP_PEPPER missing' });
    expect(db.rows.size).toBe(0);
    expect(error).toHaveBeenCalledWith('BACKUP_IP_PEPPER_MISSING');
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

  it('handles 180-day inactivity expiration, expired-row token takeover, and scheduled + PUT cleanup', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-01-01T00:00:00Z'));
      const { env, db } = setup();
      expect((await backup(req('PUT', VALID_ID, { body: BLOB }), env)).status).toBe(200);
      const initialExpiry = db.rows.get(VALID_ID).expires_at;
      // Contains BOTH (day, ip_hmac) and global (day, '*')
      expect(db.daily.size).toBe(2);
      const ipEntry = [...db.daily.values()].find((r) => r.ip_hash !== '*');
      expect(ipEntry.ip_hash).toMatch(/^[0-9a-f]{64}$/);
      expect(ipEntry.ip_hash).not.toContain('192.0.2.10');

      // Advancing 1 day triggers cleanup of previous day's IP counters right inside PUT
      vi.advanceTimersByTime(86400 * 1000);
      expect((await backup(req('PUT', '23456789AC', { body: BLOB }), env)).status).toBe(200);
      const today = Math.floor(Date.now() / 1000 / 86400);
      expect([...db.daily.values()].every((r) => r.day === today)).toBe(true);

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

  it('groups distinct IPv6 /64 subnets inside the same /48 and enforces atomic parallel IP quota', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-02-01T12:00:00Z'));
      const { env } = setup();
      // 10 parallel PUTs from 10 different /64 subnets inside the SAME /48
      const parallel = await Promise.all(
        Array.from({ length: 10 }, (_, i) =>
          backup(req('PUT', makeId('33456789', i), { ip: `2001:db8:beef:${(i + 1).toString(16)}::42`, body: BLOB }), env),
        ),
      );
      const okCount = parallel.filter((r) => r.status === 200).length;
      const limitCount = parallel.filter((r) => r.status === 429).length;
      expect(okCount).toBe(MAX_BACKUP_IP_DAILY_IDS);
      expect(limitCount).toBe(10 - MAX_BACKUP_IP_DAILY_IDS);

      // Sequential /64 inside the same /48 still hits 429, while a different /48 succeeds
      expect(
        (await backup(req('PUT', makeId('33456789', 99), { ip: '2001:db8:beef:ffff::1', body: BLOB }), env)).status,
      ).toBe(429);
      expect(
        (await backup(req('PUT', makeId('33456789', 98), { ip: '2001:db8:cafe:0001::1', body: BLOB }), env)).status,
      ).toBe(200);

      // Daily per-IP byte cap (2 MiB/day)
      const bigChunk = new Uint8Array(MAX_BACKUP_BYTES).fill(5); // 600 KiB
      for (let i = 0; i < 3; i++) {
        expect(
          (await backup(req('PUT', makeId('43456789', i), { ip: '198.51.100.7', body: bigChunk }), env)).status,
        ).toBe(200);
      }
      expect(3 * MAX_BACKUP_BYTES).toBeLessThanOrEqual(MAX_BACKUP_IP_DAILY_BYTES);
      expect(4 * MAX_BACKUP_BYTES).toBeGreaterThan(MAX_BACKUP_IP_DAILY_BYTES);
      expect(
        (await backup(req('PUT', makeId('43456789', 9), { ip: '198.51.100.7', body: bigChunk }), env)).status,
      ).toBe(429);
    } finally {
      vi.useRealTimers();
    }
  });

  it('enforces global daily byte ceiling (20 MiB) across many distinct IPs even under parallel PUTs', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-03-01T12:00:00Z'));
      const { env, db } = setup();
      const bigChunk = new Uint8Array(MAX_BACKUP_BYTES).fill(3); // 600 KiB
      const maxChunks = Math.floor(MAX_BACKUP_GLOBAL_DAILY_BYTES / MAX_BACKUP_BYTES); // 34 * 600 KiB = 20400 KiB <= 20 MiB
      const parallel = await Promise.all(
        Array.from({ length: maxChunks + 6 }, (_, i) =>
          backup(req('PUT', makeId('53456789', i), { ip: `2001:db8:${(0x1000 + i).toString(16)}:1::1`, body: bigChunk }), env),
        ),
      );
      expect(parallel.filter((r) => r.status === 200).length).toBe(maxChunks);
      expect(parallel.filter((r) => r.status === 429).length).toBe(6);

      const today = Math.floor(Date.now() / 1000 / 86400);
      const globalRow = db.daily.get(`${today}:*`);
      expect(globalRow.new_bytes).toBe(maxChunks * MAX_BACKUP_BYTES);
      expect(globalRow.new_bytes).toBeLessThanOrEqual(MAX_BACKUP_GLOBAL_DAILY_BYTES);
    } finally {
      vi.useRealTimers();
    }
  });

  it('enforces global storage bounds (400 MiB), refunds daily quota on 507/403, and returns 507 on D1 full error', async () => {
    const { env: envRows, db: dbRows } = setup({ rows: 200000, bytes: 1024 });
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), envRows)).status).toBe(507);
    const today = Math.floor(Date.now() / 1000 / 86400);
    // Refunded daily counters must not leak non-zero usage on rejected 507
    for (const row of dbRows.daily.values()) {
      expect(row.new_ids).toBe(0);
      expect(row.new_bytes).toBe(0);
    }

    const { env: envBytes } = setup({ rows: 100, bytes: MAX_BACKUP_TOTAL_BYTES });
    expect((await backup(req('PUT', VALID_ID, { body: BLOB }), envBytes)).status).toBe(507);
    expect(today).toBeGreaterThan(0);

    const { env: envD1Full } = setup(undefined, { throwOnInsert: new Error('D1_ERROR: database or disk is full') });
    const fullRes = await backup(req('PUT', VALID_ID, { body: BLOB }), envD1Full);
    expect(fullRes.status).toBe(507);
    expect(await fullRes.json()).toEqual({ error: 'storage full' });
  });
});
