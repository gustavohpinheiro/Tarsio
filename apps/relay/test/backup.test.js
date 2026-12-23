// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { webcrypto } from 'node:crypto';
vi.mock('../public/index.html', () => ({ default: '<html></html>' }));
vi.mock('../public/phone.js', () => ({ default: '' }));
vi.mock('../public/protocol.js', () => ({ default: '' }));
import worker from '../src/index.js';
import { ipKey } from '../src/tmdb.js';
import { backup, backupIpKey, cleanupBackup } from '../src/backup.js';
import {
  ACCOUNT_AUTH_FLOOR_MS,
  ACCOUNT_FAIL_MAX_DELAY_MS,
  ACCOUNT_FAIL_STEP_MS,
  ACCOUNT_FAIL_THRESHOLD,
  BACKUP_TOUCH_WINDOW,
  BACKUP_TTL,
  DRAWER_HISTORY_TTL,
  MAX_ACCOUNT_DRAWERS,
  MAX_ACCOUNT_ENVELOPE_BYTES,
  MAX_ACCOUNT_IP_DAILY_FAILS,
  MAX_ACCOUNT_IP_DAILY_READS,
  MAX_BACKUP_BYTES,
  MAX_BACKUP_GLOBAL_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_IDS,
  MAX_BACKUP_TOTAL_BYTES,
  MIN_BACKUP_BYTES,
} from '../src/limits.js';
import { createDb } from './sqlite-d1.js';

/** Gaveta com uma versão no histórico, gravada direto no banco. */
function seedDrawer(db, account, drawer) {
  db.query('INSERT INTO account_drawers (account_id, drawer_id, blob, bytes, version, logical_clock, updated_at) VALUES (?, ?, ?, 80, 1, 1, 100)', account, drawer, new Uint8Array(80).fill(5));
  db.query('INSERT INTO account_drawer_history (account_id, drawer_id, blob, bytes, version, logical_clock, replaced_at, expires_at) VALUES (?, ?, ?, 80, 1, 1, 99, 9999999999)', account, drawer, new Uint8Array(80).fill(4));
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

    for (const shell of ['http://tarsio.localhost', 'tarsio://localhost']) {
      const computer = await worker.fetch(req('OPTIONS', VALID_ID, { origin: shell, token: null }), env);
      expect(computer.status).toBe(204);
      expect(computer.headers.get('Access-Control-Allow-Origin')).toBe(shell);
    }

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

const ACCT_1 = '23456789ABCDEFGHJKLMNPQRSTUVWXYZ'; // 32 chars
const ACCT_2 = '33456789ABCDEFGHJKLMNPQRSTUVWXYZ';
const REC_1 = '43456789ABCDEFGHJKLMNPQRSTUVWXYZ';
const REC_TOKEN = 'tbk.' + 'C'.repeat(43);
const DRAWER_1 = '23456789ABCDEFGH'; // 16 chars
const DRAWER_2 = '33456789ABCDEFGH';

describe('Zero-knowledge accounts and multi-TV drawers', () => {
  it('allows only configured PAINEL_ORIGINS and rejects unconfigured origins', async () => {
    const { env } = setup();
    const defaultPages = await worker.fetch(req('OPTIONS', ACCT_1, { origin: 'https://gustavohpinheiro.github.io', token: null }), env);
    expect(defaultPages.status).toBe(403);

    env.PAINEL_ORIGINS = 'https://gustavohpinheiro.github.io, https://custom-panel.example';
    const ok = await worker.fetch(req('OPTIONS', ACCT_1, { origin: 'https://gustavohpinheiro.github.io', token: null }), env);
    expect(ok.status).toBe(204);
    expect(ok.headers.get('Access-Control-Allow-Origin')).toBe('https://gustavohpinheiro.github.io');
    expect(ok.headers.get('Access-Control-Allow-Methods')).toContain('POST');

    const customOk = await worker.fetch(req('OPTIONS', ACCT_1, { origin: 'https://custom-panel.example', token: null }), env);
    expect(customOk.status).toBe(204);
    expect(customOk.headers.get('Access-Control-Allow-Origin')).toBe('https://custom-panel.example');

    const bad = await worker.fetch(req('OPTIONS', ACCT_1, { origin: 'https://evil.invalid', token: null }), env);
    expect(bad.status).toBe(403);
  });

  it('returns identical status, body, and padded timing for nonexistent account and wrong token', async () => {
    const { env } = setup();
    const envelope = JSON.stringify({ v: 1, wrapped_pw: 'x'.repeat(80), wrapped_rec: 'y'.repeat(80), index: 'z'.repeat(80) });
    expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope }) }), env)).status).toBe(200);

    const t0 = Date.now();
    const resMiss = await backup(req('GET', ACCT_2, { token: VALID_TOKEN }), env);
    const missMs = Date.now() - t0;
    const bodyMiss = await resMiss.json();

    const t1 = Date.now();
    const resWrongTok = await backup(req('GET', ACCT_1, { token: OTHER_TOKEN }), env);
    const wrongMs = Date.now() - t1;
    const bodyWrong = await resWrongTok.json();

    expect(resMiss.status).toBe(404);
    expect(resWrongTok.status).toBe(404);
    expect(bodyMiss).toEqual(bodyWrong);
    expect(missMs).toBeGreaterThanOrEqual(ACCOUNT_AUTH_FLOOR_MS - 5);
    expect(wrongMs).toBeGreaterThanOrEqual(ACCOUNT_AUTH_FLOOR_MS - 5);
  });

  it('enforces per-IP daily fail and read limits, applies global delay only to failures, and cleans IP hashes on day rollover', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-04-01T12:00:00Z'));
      const { env, db } = setup();
      const envelope = JSON.stringify({ v: 1, wrapped_pw: 'x'.repeat(80), wrapped_rec: 'y'.repeat(80), index: 'z'.repeat(80) });
      expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope }), ip: '198.51.100.250' }), env)).status).toBe(200);

      // Single IP hitting PUT/POST/GET auth failures gets capped at MAX_ACCOUNT_IP_DAILY_FAILS before hitting global threshold
      const attackerIp = '198.51.100.249';
      for (let i = 0; i < MAX_ACCOUNT_IP_DAILY_FAILS; i++) {
        const method = i % 2 === 0 ? 'POST' : 'GET';
        const path = i % 2 === 0 ? `${ACCT_1}/rotate` : ACCT_2;
        const body = i % 2 === 0 ? JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope }) : undefined;
        const p = backup(req(method, path, { token: OTHER_TOKEN, ip: attackerIp, body }), env);
        await vi.advanceTimersByTimeAsync(ACCOUNT_FAIL_MAX_DELAY_MS);
        expect((await p).status).toBe(404);
      }
      const blockedIp = await backup(req('POST', `${ACCT_1}/rotate`, {
        token: OTHER_TOKEN,
        ip: attackerIp,
        body: JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope }),
      }), env);
      expect(blockedIp.status).toBe(429);

      // Distributed failures beyond threshold trigger global delay on failures, NEVER on successful responses
      for (let i = 0; i < ACCOUNT_FAIL_THRESHOLD + 5; i++) {
        const p = backup(req('GET', ACCT_2, { token: VALID_TOKEN, ip: `198.51.100.${(i % 200) + 1}` }), env);
        await vi.advanceTimersByTimeAsync(ACCOUNT_FAIL_MAX_DELAY_MS);
        const r = await p;
        expect(r.status).toBe(404);
      }

      const win = Math.floor(Date.now() / 1000 / 300);
      expect(db.failWin.get(win)).toBe(ACCOUNT_FAIL_THRESHOLD + 5 + MAX_ACCOUNT_IP_DAILY_FAILS);

      // Valid GET succeeds immediately WITHOUT sleeping for globalDelay
      const validRes = await backup(req('GET', ACCT_1, { token: VALID_TOKEN, ip: '203.0.113.10' }), env);
      expect(validRes.status).toBe(200);

      // Daily read limit per IP and day-rollover IP hash cleanup
      const readerIp = '203.0.113.55';
      for (let i = 0; i < MAX_ACCOUNT_IP_DAILY_READS; i++) {
        const p = backup(req('GET', ACCT_2, { token: VALID_TOKEN, ip: readerIp }), env);
        await vi.advanceTimersByTimeAsync(ACCOUNT_FAIL_MAX_DELAY_MS);
        await p;
      }
      const blocked = await backup(req('GET', ACCT_2, { token: VALID_TOKEN, ip: readerIp }), env);
      expect(blocked.status).toBe(429);

      // Next day: previous day's IP hashes are deleted on read/write
      vi.advanceTimersByTime(86400 * 1000);
      const nextDayPromise = backup(req('GET', ACCT_2, { token: VALID_TOKEN, ip: readerIp }), env);
      await vi.advanceTimersByTimeAsync(ACCOUNT_FAIL_MAX_DELAY_MS);
      const nextDay = await nextDayPromise;
      expect(nextDay.status).toBe(404);
      const today = Math.floor(Date.now() / 1000 / 86400);
      expect([...db.acctDaily.values()].every((r) => r.day === today)).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it('rolls back failed atomic rotation without leaving orphan drawers and cleans up orphaned rows', async () => {
    const { env: envFail, db: dbFail } = setup(undefined, { failBatchAt: 1 });
    const envJson = JSON.stringify({ v: 1, wrapped_pw: 'p'.repeat(80), wrapped_rec: 'r'.repeat(80), index: 'i'.repeat(80) });
    expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope: envJson }) }), envFail)).status).toBe(200);

    // Manually seed an existing drawer + history to simulate atomic failure during rotation
    seedDrawer(dbFail, ACCT_1, DRAWER_1);
    const rotFail = await backup(req('POST', `${ACCT_1}/rotate`, {
      token: VALID_TOKEN,
      body: JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope: envJson }),
    }), envFail);
    expect(rotFail.status).toBe(503);
    // Rollback kept ACCT_1 intact and left zero drawers orphaned at ACCT_2
    expect(dbFail.accounts.has(ACCT_1)).toBe(true);
    expect(dbFail.accounts.has(ACCT_2)).toBe(false);
    expect(dbFail.drawers.has(`${ACCT_1}:${DRAWER_1}`)).toBe(true);
    expect(dbFail.drawers.has(`${ACCT_2}:${DRAWER_1}`)).toBe(false);

    // Orphan cleanup deletes drawers & history whose account_id is absent from accounts
    const { env: envClean, db: dbClean } = setup();
    seedDrawer(dbClean, ACCT_1, DRAWER_1);
    await cleanupBackup(envClean, 1_780_000_000);
    expect(dbClean.drawers.size).toBe(0);
    expect(dbClean.drawerHistory.length).toBe(0);
  });

  it('manages drawers, conflict resolution, 30-day history, rotation, deletion, and 180-day cleanup without logging content', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-05-01T00:00:00Z'));
      const { env, db } = setup();
      const log = vi.spyOn(console, 'log');
      const error = vi.spyOn(console, 'error');

      const envelope1 = JSON.stringify({ v: 1, wrapped_pw: 'p'.repeat(80), wrapped_rec: 'r'.repeat(80), index: 'i'.repeat(80) });
      expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope: envelope1 }) }), env)).status).toBe(200);

      // Upload drawer 1 (v1, clock 10)
      const blobV1 = new Uint8Array(90).fill(1);
      const p1 = await backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: blobV1, headers: { 'X-Base-Version': '0', 'X-Logical-Clock': '10' } }), env);
      expect(p1.status).toBe(200);
      expect(await p1.json()).toMatchObject({ ok: true, version: 1, logical_clock: 10 });

      // Upload drawer 1 update from Painel (v2, clock 20) -> archives v1 in 30-day history
      const blobV2 = new Uint8Array(95).fill(2);
      const p2 = await backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: blobV2, headers: { 'X-Base-Version': '1', 'X-Logical-Clock': '20' } }), env);
      expect(p2.status).toBe(200);
      expect(await p2.json()).toMatchObject({ ok: true, version: 2, logical_clock: 20 });
      expect(db.drawerHistory.length).toBe(1);

      // Stale TV tries to push with base_version=1, logical_clock=15 -> 409 conflict
      const blobStale = new Uint8Array(95).fill(9);
      const conflict = await backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: blobStale, headers: { 'X-Base-Version': '1', 'X-Logical-Clock': '15' } }), env);
      expect(conflict.status).toBe(409);
      expect(await conflict.json()).toMatchObject({ error: 'conflict', server_version: 2, server_clock: 20 });

      // Um relógio maior não dispensa a versão: base velha (ou 0 para gaveta existente, ou versão de gaveta
      // inexistente) é sempre conflito, e nada é gravado.
      for (const base of ['0', '1', '3']) {
        const high = await backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: blobStale, headers: { 'X-Base-Version': base, 'X-Logical-Clock': '9999999999' } }), env);
        expect(high.status, base).toBe(409);
      }
      const missing = await backup(req('PUT', `${ACCT_1}/3456789ABCDEFGHJ`, { body: blobStale, headers: { 'X-Base-Version': '4', 'X-Logical-Clock': '1' } }), env);
      expect(missing.status).toBe(409);
      expect(await missing.json()).toMatchObject({ server_version: 0 });

      // History list + download of v1
      const hList = await (await backup(req('GET', `${ACCT_1}/${DRAWER_1}/history`), env)).json();
      expect(hList.items.length).toBe(1);
      const hBlob = await backup(req('GET', `${ACCT_1}/${DRAWER_1}/history/${hList.items[0].id}`), env);
      expect(hBlob.status).toBe(200);
      expect(new Uint8Array(await hBlob.arrayBuffer())).toEqual(blobV1);

      // Rotate account (recovery or password change) moves account + drawers + history atomically
      const envelope2 = JSON.stringify({ v: 1, wrapped_pw: 'q'.repeat(80), wrapped_rec: 'r'.repeat(80), index: 'i'.repeat(80) });
      const rot = await backup(req('POST', `${REC_1}/rotate`, {
        token: REC_TOKEN,
        body: JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope: envelope2 }),
      }), env);
      expect(rot.status).toBe(200);
      // Old address now returns 404; new address returns account + drawer
      const oldGetPromise = backup(req('GET', ACCT_1, { token: VALID_TOKEN }), env);
      await vi.advanceTimersByTimeAsync(ACCOUNT_FAIL_MAX_DELAY_MS + 100);
      expect((await oldGetPromise).status).toBe(404);
      const newGet = await backup(req('GET', ACCT_2, { token: OTHER_TOKEN }), env);
      expect(newGet.status).toBe(200);
      const newJson = await newGet.json();
      expect(newJson.drawers.length).toBe(1);
      expect(newJson.drawers[0].drawer_id).toBe(DRAWER_1);

      // Deleting a drawer wipes it and its history
      expect((await backup(req('DELETE', `${ACCT_2}/${DRAWER_1}`, { token: OTHER_TOKEN }), env)).status).toBe(200);
      expect((await backup(req('GET', `${ACCT_2}/${DRAWER_1}`, { token: OTHER_TOKEN }), env)).status).toBe(404);
      expect(db.drawerHistory.length).toBe(0);

      // Upload drawer 2 and check 30-day history expiry + 180-day account/drawer expiry via cron
      expect((await backup(req('PUT', `${ACCT_2}/${DRAWER_2}`, { token: OTHER_TOKEN, body: blobV1, headers: { 'X-Base-Version': '0', 'X-Logical-Clock': '1' } }), env)).status).toBe(200);
      expect((await backup(req('PUT', `${ACCT_2}/${DRAWER_2}`, { token: OTHER_TOKEN, body: blobV2, headers: { 'X-Base-Version': '1', 'X-Logical-Clock': '2' } }), env)).status).toBe(200);
      expect(db.drawerHistory.length).toBe(1);

      vi.advanceTimersByTime((DRAWER_HISTORY_TTL + 10) * 1000);
      await cleanupBackup(env, Math.floor(Date.now() / 1000));
      expect(db.drawerHistory.length).toBe(0);
      expect(db.accounts.size).toBe(1);

      vi.advanceTimersByTime((BACKUP_TTL + 10) * 1000);
      await cleanupBackup(env, Math.floor(Date.now() / 1000));
      expect(db.accounts.size).toBe(0);
      expect(db.drawers.size).toBe(0);

      // Create & explicitly delete account (Painel "apagar os próprios dados")
      expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope: envelope1 }) }), env)).status).toBe(200);
      expect((await backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: blobV1 }), env)).status).toBe(200);
      expect((await backup(req('DELETE', ACCT_1, { token: VALID_TOKEN }), env)).status).toBe(200);
      expect(db.accounts.size).toBe(0);
      expect(db.drawers.size).toBe(0);
      expect(MAX_ACCOUNT_DRAWERS).toBeGreaterThan(1);
      expect(MAX_ACCOUNT_ENVELOPE_BYTES).toBeGreaterThan(1024);
      expect(log).not.toHaveBeenCalled();
      expect(error).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('Concorrência: a condição vale dentro da própria gravação', () => {
  const envelope = (mark) => JSON.stringify({ v: 1, wrapped_pw: mark.repeat(80), wrapped_rec: 'r'.repeat(80), index: 'i'.repeat(80) });

  /** Segura as duas requisições até ambas já terem lido, para as gravações disputarem de fato. */
  function barrier() {
    let waiting = [];
    return () =>
      new Promise((resolve) => {
        waiting.push(resolve);
        if (waiting.length === 2) {
          waiting.forEach((go) => go());
          waiting = [];
        }
      });
  }

  async function account() {
    const opts = {};
    const { env, db } = setup(undefined, opts);
    const created = await backup(req('PUT', ACCT_1, { body: JSON.stringify({ recovery_id: REC_1, recovery_token: REC_TOKEN, envelope: envelope('a') }) }), env);
    expect(created.status).toBe(200);
    const put = (base, size, fill = 1) =>
      backup(req('PUT', `${ACCT_1}/${DRAWER_1}`, { body: new Uint8Array(size).fill(fill), headers: { 'X-Base-Version': String(base), 'X-Logical-Clock': '5' } }), env);
    const counters = () => ({
      account: db.query('SELECT COALESCE(SUM(new_bytes), 0) AS n FROM account_ip_daily')[0].n,
      global: db.query("SELECT new_bytes AS n FROM backup_ip_daily WHERE ip_hash = '*'")[0].n,
      usage: db.query('SELECT rows, bytes FROM backup_usage')[0],
    });
    return { env, db, opts, put, counters };
  }

  const statuses = (responses) => responses.map((r) => r.status).sort();

  it('lets exactly one of two PUTs on the same drawer version win, and charges only the winner', async () => {
    const { db, opts, put, counters } = await account();
    expect((await put(0, 80)).status).toBe(200);
    const before = counters();
    opts.beforeBatch = barrier();
    const responses = await Promise.all([put(1, 90, 2), put(1, 100, 3)]);
    expect(statuses(responses)).toEqual([200, 409]);
    const winner = responses[0].status === 200 ? 90 : 100;
    const loser = await responses.find((r) => r.status === 409).json();
    expect(loser).toMatchObject({ error: 'conflict', server_version: 2 });

    const [row] = db.query('SELECT version, bytes FROM account_drawers');
    expect(row).toEqual({ version: 2, bytes: winner });
    expect(db.drawerHistory.length).toBe(1);
    const after = counters();
    expect(after.account - before.account).toBe(winner - 80);
    expect(after.global - before.global).toBe(winner - 80);
    // Uma linha de histórico (a versão 1) e a gaveta maior: nada do lote recusado ficou.
    expect(after.usage).toEqual({ rows: before.usage.rows + 1, bytes: before.usage.bytes + winner });
  });

  it('lets exactly one of two PUTs creating the same drawer win', async () => {
    const { db, opts, put, counters } = await account();
    const before = counters();
    opts.beforeBatch = barrier();
    const responses = await Promise.all([put(0, 90, 2), put(0, 100, 3)]);
    expect(statuses(responses)).toEqual([200, 409]);
    const winner = responses[0].status === 200 ? 90 : 100;
    expect(db.query('SELECT version, bytes FROM account_drawers')).toEqual([{ version: 1, bytes: winner }]);
    expect(db.drawerHistory.length).toBe(0);
    expect(counters().account - before.account).toBe(winner);
    expect(counters().global - before.global).toBe(winner);
  });

  it('lets exactly one of two index writes on the same account version win', async () => {
    const { env, db, opts, counters } = await account();
    const before = counters();
    const wait = barrier();
    opts.beforeRun = (sql) => (sql.startsWith('UPDATE accounts SET envelope') ? wait() : undefined);
    const write = (mark, size) =>
      backup(req('PUT', ACCT_1, { body: JSON.stringify({ envelope: envelope(mark) + ' '.repeat(size), expected_version: 1 }) }), env);
    const responses = await Promise.all([write('b', 10), write('c', 20)]);
    expect(statuses(responses)).toEqual([200, 409]);
    const winner = responses[0].status === 200 ? 10 : 20;
    expect(db.query('SELECT version FROM accounts')).toEqual([{ version: 2 }]);
    expect(counters().global - before.global).toBe(winner);
  });

  it('lets exactly one of two password changes win, without losing the drawers', async () => {
    const { env, db, opts, put } = await account();
    expect((await put(0, 80)).status).toBe(200);
    opts.beforeBatch = barrier();
    // As duas pedem o mesmo endereço novo: a perdedora não pode apagar as gavetas que a vencedora levou para lá.
    const rotate = () =>
      backup(req('POST', `${ACCT_1}/rotate`, { token: VALID_TOKEN, body: JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope: envelope('n') }) }), env);
    const responses = await Promise.all([rotate(), rotate()]);
    expect(statuses(responses)).toEqual([200, 409]);
    expect(db.query('SELECT id, version FROM accounts')).toEqual([{ id: ACCT_2, version: 2 }]);
    expect(db.query('SELECT account_id FROM account_drawers')).toEqual([{ account_id: ACCT_2 }]);
  });

  it('refuses a password change built on an older index', async () => {
    const { env, db } = await account();
    const rotate = (expected) =>
      backup(req('POST', `${ACCT_1}/rotate`, { token: VALID_TOKEN, body: JSON.stringify({ new_id: ACCT_2, new_token: OTHER_TOKEN, envelope: envelope('n'), expected_version: expected }) }), env);
    expect((await backup(req('PUT', ACCT_1, { body: JSON.stringify({ envelope: envelope('b') }) }), env)).status).toBe(200);
    expect((await rotate(1)).status).toBe(409);
    expect(db.query('SELECT id FROM accounts')).toEqual([{ id: ACCT_1 }]);
    expect((await rotate(2)).status).toBe(200);
  });
});
