// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import {
  ACCOUNT_AUTH_FLOOR_MS,
  ACCOUNT_FAIL_MAX_DELAY_MS,
  ACCOUNT_FAIL_STEP_MS,
  ACCOUNT_FAIL_THRESHOLD,
  ACCOUNT_FAIL_WINDOW_SECS,
  BACKUP_TOUCH_WINDOW,
  BACKUP_TTL,
  DRAWER_HISTORY_TTL,
  MAX_ACCOUNT_DRAWERS,
  MAX_ACCOUNT_ENVELOPE_BYTES,
  MAX_ACCOUNT_IP_DAILY_ACCOUNTS,
  MAX_ACCOUNT_IP_DAILY_BYTES,
  MAX_ACCOUNT_IP_DAILY_FAILS,
  MAX_ACCOUNT_IP_DAILY_READS,
  MAX_ACCOUNT_TOTAL_BYTES,
  MAX_BACKUP_BYTES,
  MAX_BACKUP_GLOBAL_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_IDS,
  MAX_BACKUP_ROWS,
  MAX_BACKUP_TOTAL_BYTES,
  MAX_DRAWER_BYTES,
  MAX_DRAWER_HISTORY_PER_DRAWER,
  MIN_BACKUP_BYTES,
} from './limits.js';

const TV_ORIGINS = [
  'null',
  'file://',
  'https://appassets.androidplatform.net',
  // computer app (Windows; Linux and macOS)
  'http://tarsio.localhost',
  'tarsio://localhost',
];
const BACKUP_ID = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{10})$/;
const ACCOUNT_ID = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32})$/;
const ACCOUNT_ROTATE = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32})\/rotate$/;
const ACCOUNT_DRAWER = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32})\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16})$/;
const ACCOUNT_DRAWER_HISTORY = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32})\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16})\/history$/;
const ACCOUNT_DRAWER_HISTORY_ITEM = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32})\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16})\/history\/(\d+)$/;
const ID_32_RE = /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{32}$/;
const WRITE_TOKEN = /^Bearer (tbk\.[A-Za-z0-9_-]{43})$/;
const RAW_TOKEN_RE = /^tbk\.[A-Za-z0-9_-]{43}$/;
const STORAGE_FULL_ERR = /full|quota|space|storage|exceeded|too large/i;
const UNIQUE_ERR = /unique|constraint failed/i;
const UTF8 = new TextEncoder();
const DUMMY_HASH = '0'.repeat(64);

/** Agrupa IPv6 por /48 na cota do backup (separado do `/64` do TMDb) e normaliza IPv4 mapeado. */
export function backupIpKey(ip) {
  const mapped = /^::ffff:(\d{1,3}(?:\.\d{1,3}){3})$/i.exec(ip);
  if (mapped && mapped[1].split('.').every((n) => Number(n) <= 255)) return mapped[1];
  const hexMapped = /^(?:::ffff:|0:0:0:0:0:ffff:)([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i.exec(ip);
  if (hexMapped) {
    const a = parseInt(hexMapped[1], 16);
    const b = parseInt(hexMapped[2], 16);
    return [a >> 8, a & 255, b >> 8, b & 255].join('.');
  }
  if (!ip.includes(':')) return ip;
  const dotted = /^(.*:)(\d{1,3}(?:\.\d{1,3}){3})$/.exec(ip);
  if (dotted) {
    const n = dotted[2].split('.').map(Number);
    if (n.some((v) => v > 255)) return 'invalid';
    ip = dotted[1] + ((n[0] << 8) | n[1]).toString(16) + ':' + ((n[2] << 8) | n[3]).toString(16);
  }
  const parts = ip.toLowerCase().split('::');
  if (parts.length > 2) return 'invalid';
  const left = parts[0] ? parts[0].split(':') : [];
  const right = parts[1] ? parts[1].split(':') : [];
  if ([...left, ...right].some((p) => !/^[0-9a-f]{1,4}$/.test(p))) return 'invalid';
  const missing = 8 - left.length - right.length;
  if (missing < 0 || (parts.length === 1 && missing !== 0) || (parts.length === 2 && missing < 1)) return 'invalid';
  const words = [...left, ...Array(missing).fill('0'), ...right].map((p) => parseInt(p, 16));
  if (words.slice(0, 5).every((n) => n === 0) && words[5] === 0xffff) {
    return [words[6] >> 8, words[6] & 255, words[7] >> 8, words[7] & 255].join('.');
  }
  return words.slice(0, 3).map((n) => n.toString(16)).join(':') + '::/48';
}

function allowedOrigin(origin, url, env) {
  if (!origin || origin === url.origin || TV_ORIGINS.includes(origin)) return true;
  const extra = (env?.PAINEL_ORIGINS || '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  return extra.includes(origin);
}

function reply(body, status, origin, url, env, extraHeaders = {}) {
  const headers = {
    'X-Content-Type-Options': 'nosniff',
    'Referrer-Policy': 'no-referrer',
    'Strict-Transport-Security': 'max-age=31536000',
    'Cache-Control': 'no-store',
    'Vary': 'Origin',
    ...extraHeaders,
  };
  if (origin && allowedOrigin(origin, url, env)) {
    headers['Access-Control-Allow-Origin'] = origin;
  }
  return new Response(body, { status, headers });
}

function jsonReply(obj, status, origin, url, env) {
  return reply(JSON.stringify(obj), status, origin, url, env, {
    'Content-Type': 'application/json; charset=utf-8',
  });
}

function bytesToHex(digest) {
  let hex = '';
  for (let i = 0; i < digest.length; i++) hex += digest[i].toString(16).padStart(2, '0');
  return hex;
}

async function sha256Hex(text) {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', UTF8.encode(text)));
  return bytesToHex(digest);
}

async function hmacSha256Hex(secret, text) {
  const key = await crypto.subtle.importKey(
    'raw',
    UTF8.encode(secret),
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign'],
  );
  const sig = new Uint8Array(await crypto.subtle.sign('HMAC', key, UTF8.encode(text)));
  return bytesToHex(sig);
}

function equalHex(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string' || a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

function toBytes(raw) {
  if (raw instanceof Uint8Array) return raw;
  if (raw instanceof ArrayBuffer) return new Uint8Array(raw);
  if (Array.isArray(raw)) return new Uint8Array(raw);
  return null;
}

async function sleepMs(ms) {
  if (ms > 0) await new Promise((resolve) => setTimeout(resolve, ms));
}

async function readLimitedBody(request, maxBytes) {
  const clHeader = request.headers.get('Content-Length');
  if (clHeader !== null && Number(clHeader) > maxBytes) return { tooLarge: true };
  const reader = request.body?.getReader?.();
  if (!reader) {
    const buf = new Uint8Array(await request.arrayBuffer());
    if (buf.byteLength > maxBytes) return { tooLarge: true };
    return { bytes: buf };
  }
  const parts = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (!value) continue;
    size += value.byteLength;
    if (size > maxBytes) {
      await reader.cancel?.().catch(() => {});
      return { tooLarge: true };
    }
    parts.push(value);
  }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const part of parts) {
    bytes.set(part, offset);
    offset += part.byteLength;
  }
  return { bytes };
}

function fitsBackupBudget(usage, existingBytes, newBytes, isNewRow = true) {
  if (!usage) return true;
  const nextRows = usage.rows + (isNewRow ? 1 : 0);
  const nextBytes = usage.bytes - Number(existingBytes || 0) + newBytes;
  return nextRows <= MAX_BACKUP_ROWS && nextBytes <= MAX_BACKUP_TOTAL_BYTES;
}

async function releaseDailyQuota(db, day, ipHash, deltaIds, deltaBytes) {
  if (ipHash && (deltaIds > 0 || deltaBytes > 0)) {
    await db
      .prepare(
        'UPDATE backup_ip_daily SET new_ids = MAX(0, new_ids - ?), new_bytes = MAX(0, new_bytes - ?) WHERE day = ? AND ip_hash = ?'
      )
      .bind(deltaIds, deltaBytes, day, ipHash)
      .run()
      .catch(() => {});
  }
}

async function releaseGlobalDailyQuota(db, day, deltaBytes) {
  if (deltaBytes > 0) {
    await db
      .prepare('UPDATE backup_ip_daily SET new_bytes = MAX(0, new_bytes - ?) WHERE day = ? AND ip_hash = ?')
      .bind(deltaBytes, day, '*')
      .run()
      .catch(() => {});
  }
}

async function releaseAccountDailyWrite(db, day, ipHash, deltaAccounts, deltaBytes) {
  if (ipHash && (deltaAccounts > 0 || deltaBytes > 0)) {
    await db
      .prepare(
        'UPDATE account_ip_daily SET new_accounts = MAX(0, new_accounts - ?), new_bytes = MAX(0, new_bytes - ?) WHERE day = ? AND ip_hash = ?'
      )
      .bind(deltaAccounts, deltaBytes, day, ipHash)
      .run()
      .catch(() => {});
  }
}

export async function cleanupBackup(env, now = Math.floor(Date.now() / 1000)) {
  if (!env?.BACKUP_DB) return;
  const today = Math.floor(now / 86400);
  const failWindow = Math.floor(now / ACCOUNT_FAIL_WINDOW_SECS);
  await env.BACKUP_DB.prepare('DELETE FROM backups WHERE expires_at <= ?').bind(now).run();
  await env.BACKUP_DB.prepare('DELETE FROM backup_ip_daily WHERE day < ?').bind(today).run();

  // Contas e gavetas inativas (180 dias), versões vencidas (30 dias) e eventuais órfãs sem conta pai
  await env.BACKUP_DB.prepare('DELETE FROM account_drawer_history WHERE account_id NOT IN (SELECT id FROM accounts)').run().catch(() => {});
  await env.BACKUP_DB.prepare('DELETE FROM account_drawers WHERE account_id NOT IN (SELECT id FROM accounts)').run().catch(() => {});
  await env.BACKUP_DB.prepare('DELETE FROM account_drawer_history WHERE expires_at <= ?').bind(now).run().catch(() => {});
  await env.BACKUP_DB.prepare(
    'DELETE FROM account_drawer_history WHERE account_id IN (SELECT id FROM accounts WHERE expires_at <= ?)'
  ).bind(now).run().catch(() => {});
  await env.BACKUP_DB.prepare(
    'DELETE FROM account_drawers WHERE account_id IN (SELECT id FROM accounts WHERE expires_at <= ?)'
  ).bind(now).run().catch(() => {});
  await env.BACKUP_DB.prepare('DELETE FROM accounts WHERE expires_at <= ?').bind(now).run().catch(() => {});
  await env.BACKUP_DB.prepare('DELETE FROM account_ip_daily WHERE day < ?').bind(today).run().catch(() => {});
  await env.BACKUP_DB.prepare('DELETE FROM account_fail_window WHERE window < ?').bind(failWindow - 2).run().catch(() => {});
}

function globalFailureDelayMs(failures) {
  if (!failures || failures <= ACCOUNT_FAIL_THRESHOLD) return 0;
  return Math.min(ACCOUNT_FAIL_MAX_DELAY_MS, (failures - ACCOUNT_FAIL_THRESHOLD) * ACCOUNT_FAIL_STEP_MS);
}

async function readGlobalFailureDelay(db, now) {
  const win = Math.floor(now / ACCOUNT_FAIL_WINDOW_SECS);
  await db.prepare('DELETE FROM account_fail_window WHERE window < ?').bind(win - 2).run().catch(() => {});
  const row = await db.prepare('SELECT failures FROM account_fail_window WHERE window = ?').bind(win).first().catch(() => null);
  return globalFailureDelayMs(Number(row?.failures || 0));
}

async function recordGlobalFailure(db, now, day, ipHash) {
  await db.prepare(
    'INSERT INTO account_ip_daily (day, ip_hash, fail_count) VALUES (?, ?, 1) ON CONFLICT(day, ip_hash) DO UPDATE SET fail_count = account_ip_daily.fail_count + 1'
  ).bind(day, ipHash).run().catch(() => {});
  const win = Math.floor(now / ACCOUNT_FAIL_WINDOW_SECS);
  await db.prepare(
    'INSERT INTO account_fail_window (window, failures) VALUES (?, 1) ON CONFLICT(window) DO UPDATE SET failures = account_fail_window.failures + 1'
  ).bind(win).run().catch(() => {});
  const row = await db.prepare('SELECT failures FROM account_fail_window WHERE window = ?').bind(win).first().catch(() => null);
  return globalFailureDelayMs(Number(row?.failures || 0));
}

async function accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, extraDelayMs, origin, url, env) {
  const afterFailDelay = await recordGlobalFailure(db, now, day, ipHash);
  const targetDelay = Math.max(ACCOUNT_AUTH_FLOOR_MS, Math.max(extraDelayMs, afterFailDelay));
  const elapsed = Date.now() - startMs;
  if (elapsed < targetDelay) await sleepMs(targetDelay - elapsed);
  return jsonReply({ error: 'not found' }, 404, origin, url, env);
}

async function authenticateAccount(db, targetId, tokenHash, now) {
  const row = await db
    .prepare('SELECT id, recovery_id, token_hash, recovery_token_hash, envelope, version, bytes, updated_at, expires_at FROM accounts WHERE (id = ? OR recovery_id = ?) AND expires_at > ?')
    .bind(targetId, targetId, now)
    .first();
  if (!row) {
    equalHex(DUMMY_HASH, tokenHash);
    return { ok: false };
  }
  const byPrimary = equalHex(row.id, targetId);
  const expectedHash = byPrimary ? row.token_hash : row.recovery_token_hash;
  if (!equalHex(expectedHash, tokenHash)) {
    return { ok: false };
  }
  return { ok: true, row, byPrimary };
}

async function touchAccountIfNeeded(db, row, now) {
  if (row.expires_at < now + BACKUP_TTL - BACKUP_TOUCH_WINDOW) {
    await db.prepare('UPDATE accounts SET expires_at = ? WHERE id = ? AND expires_at > ?')
      .bind(now + BACKUP_TTL, row.id, now)
      .run()
      .catch(() => {});
  }
}

async function handleAccountRoutes(request, env, url, origin, ip, now) {
  const startMs = Date.now();
  const db = env.BACKUP_DB;
  const pepper = (env.BACKUP_IP_PEPPER || '').trim();
  if (!pepper) {
    console.error('BACKUP_IP_PEPPER_MISSING');
    return jsonReply({ error: 'backup misconfigured: BACKUP_IP_PEPPER missing' }, 503, origin, url, env);
  }

  const day = Math.floor(now / 86400);
  await db.prepare('DELETE FROM account_ip_daily WHERE day < ?').bind(day).run();
  const ipHash = await hmacSha256Hex(pepper, `${day}|${ip}`);

  const ipFailRow = await db
    .prepare('SELECT fail_count FROM account_ip_daily WHERE day = ? AND ip_hash = ?')
    .bind(day, ipHash)
    .first()
    .catch(() => null);
  if (Number(ipFailRow?.fail_count || 0) >= MAX_ACCOUNT_IP_DAILY_FAILS) {
    return jsonReply({ error: 'daily fail limit exceeded' }, 429, origin, url, env);
  }

  const authMatch = WRITE_TOKEN.exec((request.headers.get('Authorization') || '').trim());
  if (!authMatch) return jsonReply({ error: 'unauthorized' }, 401, origin, url, env);
  const tokenHash = await sha256Hex(authMatch[1]);

  if (request.method === 'GET') {
    const readQuota = await db.prepare(
      'INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 1, 0, 0) ON CONFLICT(day, ip_hash) DO UPDATE SET read_count = account_ip_daily.read_count + 1 WHERE account_ip_daily.read_count + 1 <= ?'
    ).bind(day, ipHash, MAX_ACCOUNT_IP_DAILY_READS).run();
    if (readQuota?.meta?.changes === 0) {
      return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url, env);
    }
  }

  const globalDelay = await readGlobalFailureDelay(db, now);

  // 1. Conta principal: GET / PUT / DELETE /backup/:accountId
  const acctMatch = ACCOUNT_ID.exec(url.pathname);
  if (acctMatch) {
    const targetId = acctMatch[1];

    if (request.method === 'GET') {
      const auth = await authenticateAccount(db, targetId, tokenHash, now);
      if (!auth.ok) {
        return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
      }
      await touchAccountIfNeeded(db, auth.row, now);
      const drawersRes = await db
        .prepare('SELECT drawer_id, version, logical_clock, updated_at, bytes FROM account_drawers WHERE account_id = ? ORDER BY updated_at DESC')
        .bind(auth.row.id)
        .all();
      const drawers = (drawersRes?.results || []).map((d) => ({
        drawer_id: d.drawer_id,
        version: Number(d.version),
        logical_clock: Number(d.logical_clock),
        updated_at: Number(d.updated_at),
        bytes: Number(d.bytes),
      }));
      return jsonReply({
        envelope: auth.row.envelope,
        version: Number(auth.row.version),
        updated_at: Number(auth.row.updated_at),
        expires_at: Number(auth.row.expires_at),
        drawers,
      }, 200, origin, url, env);
    }

    if (request.method === 'DELETE') {
      const auth = await authenticateAccount(db, targetId, tokenHash, now);
      if (!auth.ok || !auth.byPrimary) {
        return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
      }
      await db.batch([
        db.prepare('DELETE FROM account_drawer_history WHERE account_id = ?').bind(auth.row.id),
        db.prepare('DELETE FROM account_drawers WHERE account_id = ?').bind(auth.row.id),
        db.prepare('DELETE FROM accounts WHERE id = ?').bind(auth.row.id),
      ]);
      return jsonReply({ ok: true }, 200, origin, url, env);
    }

    if (request.method === 'PUT') {
      const body = await readLimitedBody(request, MAX_ACCOUNT_ENVELOPE_BYTES + 1024);
      if (body.tooLarge) return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
      let data;
      try {
        data = JSON.parse(new TextDecoder().decode(body.bytes));
      } catch {
        return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
      }
      const envelopeStr = typeof data?.envelope === 'string'
        ? data.envelope
        : (data?.envelope && typeof data.envelope === 'object' ? JSON.stringify(data.envelope) : '');
      const envBytes = UTF8.encode(envelopeStr).byteLength;
      if (!envelopeStr || envBytes < MIN_BACKUP_BYTES) {
        return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
      }
      if (envBytes > MAX_ACCOUNT_ENVELOPE_BYTES) {
        return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
      }

      const existing = await db
        .prepare('SELECT id, token_hash, version, bytes, expires_at FROM accounts WHERE id = ?')
        .bind(targetId)
        .first();
      const activeExisting = existing && existing.expires_at > now ? existing : null;

      if (activeExisting) {
        if (!equalHex(activeExisting.token_hash, tokenHash)) {
          return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
        }
        const expectedVersion = data?.expected_version;
        if (typeof expectedVersion === 'number' && expectedVersion !== Number(activeExisting.version)) {
          return jsonReply({
            error: 'conflict',
            server_version: Number(activeExisting.version),
          }, 409, origin, url, env);
        }
        const deltaBytes = Math.max(0, envBytes - Number(activeExisting.bytes || 0));
        let usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
        if (!fitsBackupBudget(usage, activeExisting.bytes, envBytes, false)) {
          await cleanupBackup(env, now);
          usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
          if (!fitsBackupBudget(usage, activeExisting.bytes, envBytes, false)) {
            return jsonReply({ error: 'storage full' }, 507, origin, url, env);
          }
        }
        if (deltaBytes > 0) {
          const globalRes = await db.prepare(
            'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, 0, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
          ).bind(day, '*', deltaBytes, MAX_BACKUP_GLOBAL_DAILY_BYTES).run();
          if (globalRes?.meta?.changes === 0) {
            return jsonReply({ error: 'daily global quota exceeded' }, 429, origin, url, env);
          }
        }
        const nextVersion = Number(activeExisting.version) + 1;
        const expiresAt = now + BACKUP_TTL;
        let written;
        try {
          written = await db.prepare(
            'UPDATE accounts SET envelope = ?, bytes = ?, version = ?, updated_at = ?, expires_at = ? WHERE id = ? AND version = ?'
          ).bind(envelopeStr, envBytes, nextVersion, now, expiresAt, targetId, Number(activeExisting.version)).run();
        } catch (err) {
          if (deltaBytes > 0) await releaseGlobalDailyQuota(db, day, deltaBytes);
          if (STORAGE_FULL_ERR.test(String(err?.message || err || ''))) {
            return jsonReply({ error: 'storage full' }, 507, origin, url, env);
          }
          throw err;
        }
        // Outra gravação passou entre a leitura e esta instrução: nada foi escrito, nem a cota fica cobrada.
        if (written?.meta?.changes === 0) {
          if (deltaBytes > 0) await releaseGlobalDailyQuota(db, day, deltaBytes);
          return jsonReply({ error: 'conflict' }, 409, origin, url, env);
        }
        return jsonReply({ ok: true, version: nextVersion, updated_at: now, expires_at: expiresAt }, 200, origin, url, env);
      }

      // Criar conta nova
      const recoveryId = data?.recovery_id;
      const recoveryToken = data?.recovery_token;
      if (!ID_32_RE.test(String(recoveryId || '')) || !RAW_TOKEN_RE.test(String(recoveryToken || '')) || recoveryId === targetId) {
        return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
      }
      const recCollision = await db.prepare('SELECT 1 FROM accounts WHERE (id = ? OR recovery_id = ?) AND expires_at > ?')
        .bind(recoveryId, recoveryId, now).first();
      if (recCollision) {
        return jsonReply({ error: 'not found' }, 404, origin, url, env);
      }

      const ipRes = await db.prepare(
        'INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 0, 1, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_accounts = account_ip_daily.new_accounts + 1, new_bytes = account_ip_daily.new_bytes + excluded.new_bytes WHERE account_ip_daily.new_accounts + 1 <= ? AND account_ip_daily.new_bytes + excluded.new_bytes <= ?'
      ).bind(day, ipHash, envBytes, MAX_ACCOUNT_IP_DAILY_ACCOUNTS, MAX_ACCOUNT_IP_DAILY_BYTES).run();
      if (ipRes?.meta?.changes === 0) {
        return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url, env);
      }
      const globalRes = await db.prepare(
        'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, 0, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
      ).bind(day, '*', envBytes, MAX_BACKUP_GLOBAL_DAILY_BYTES).run();
      if (globalRes?.meta?.changes === 0) {
        await releaseAccountDailyWrite(db, day, ipHash, 1, envBytes);
        return jsonReply({ error: 'daily global quota exceeded' }, 429, origin, url, env);
      }

      let usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
      if (!fitsBackupBudget(usage, 0, envBytes, true)) {
        await cleanupBackup(env, now);
        usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
        if (!fitsBackupBudget(usage, 0, envBytes, true)) {
          await releaseGlobalDailyQuota(db, day, envBytes);
          await releaseAccountDailyWrite(db, day, ipHash, 1, envBytes);
          return jsonReply({ error: 'storage full' }, 507, origin, url, env);
        }
      }

      if (existing && existing.expires_at <= now) {
        const expired = 'EXISTS (SELECT 1 FROM accounts WHERE id = ? AND expires_at <= ?)';
        await db.batch([
          db.prepare(`DELETE FROM account_drawer_history WHERE account_id = ? AND ${expired}`).bind(targetId, targetId, now),
          db.prepare(`DELETE FROM account_drawers WHERE account_id = ? AND ${expired}`).bind(targetId, targetId, now),
          db.prepare('DELETE FROM accounts WHERE id = ? AND expires_at <= ?').bind(targetId, now),
        ]);
      }
      const recoveryTokenHash = await sha256Hex(recoveryToken);
      const expiresAt = now + BACKUP_TTL;
      try {
        await db.prepare(
          'INSERT INTO accounts (id, recovery_id, token_hash, recovery_token_hash, envelope, version, bytes, updated_at, expires_at) VALUES (?, ?, ?, ?, ?, 1, ?, ?, ?)'
        ).bind(targetId, recoveryId, tokenHash, recoveryTokenHash, envelopeStr, envBytes, now, expiresAt).run();
      } catch (err) {
        await releaseGlobalDailyQuota(db, day, envBytes);
        await releaseAccountDailyWrite(db, day, ipHash, 1, envBytes);
        if (UNIQUE_ERR.test(String(err?.message || err || ''))) {
          return jsonReply({ error: 'conflict' }, 409, origin, url, env);
        }
        if (STORAGE_FULL_ERR.test(String(err?.message || err || ''))) {
          return jsonReply({ error: 'storage full' }, 507, origin, url, env);
        }
        throw err;
      }
      return jsonReply({ ok: true, version: 1, updated_at: now, expires_at: expiresAt }, 200, origin, url, env);
    }

    return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
  }

  // 2. Rotação (troca de senha ou recuperação): POST /backup/:accountOrRecoveryId/rotate
  const rotMatch = ACCOUNT_ROTATE.exec(url.pathname);
  if (rotMatch) {
    if (request.method !== 'POST') return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
    const targetId = rotMatch[1];
    const body = await readLimitedBody(request, MAX_ACCOUNT_ENVELOPE_BYTES + 1024);
    if (body.tooLarge) return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
    let data;
    try {
      data = JSON.parse(new TextDecoder().decode(body.bytes));
    } catch {
      return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
    }
    const newId = String(data?.new_id || '');
    const newToken = String(data?.new_token || '');
    const hasNewRecovery = data?.new_recovery_id !== undefined || data?.new_recovery_token !== undefined;
    const newRecId = hasNewRecovery ? String(data?.new_recovery_id || '') : '';
    const newRecToken = hasNewRecovery ? String(data?.new_recovery_token || '') : '';
    const envelopeStr = typeof data?.envelope === 'string'
      ? data.envelope
      : (data?.envelope && typeof data.envelope === 'object' ? JSON.stringify(data.envelope) : '');
    const envBytes = UTF8.encode(envelopeStr).byteLength;
    if (
      !ID_32_RE.test(newId) ||
      !RAW_TOKEN_RE.test(newToken) ||
      (hasNewRecovery && (!ID_32_RE.test(newRecId) || !RAW_TOKEN_RE.test(newRecToken) || newRecId === newId)) ||
      !envelopeStr ||
      envBytes < MIN_BACKUP_BYTES
    ) {
      return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
    }
    if (envBytes > MAX_ACCOUNT_ENVELOPE_BYTES) {
      return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
    }

    const auth = await authenticateAccount(db, targetId, tokenHash, now);
    if (!auth.ok) {
      return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
    }

    const oldId = auth.row.id;
    const readVersion = Number(auth.row.version);
    if (typeof data?.expected_version === 'number' && data.expected_version !== readVersion) {
      return jsonReply({ error: 'conflict', server_version: readVersion }, 409, origin, url, env);
    }
    // Cada instrução do lote só vale enquanto a conta continua na versão lida; a troca da conta vem por último.
    const unchanged = 'EXISTS (SELECT 1 FROM accounts WHERE id = ? AND version = ?)';
    const batch = [];
    if (newId !== oldId) {
      const conflict = await db.prepare('SELECT 1 FROM accounts WHERE (id = ? OR recovery_id = ?) AND id != ? AND expires_at > ?')
        .bind(newId, newId, oldId, now).first();
      if (conflict) {
        return jsonReply({ error: 'conflict' }, 409, origin, url, env);
      }
      batch.push(
        db.prepare(`DELETE FROM account_drawer_history WHERE account_id = ? AND ${unchanged}`).bind(newId, oldId, readVersion),
        db.prepare(`DELETE FROM account_drawers WHERE account_id = ? AND ${unchanged}`).bind(newId, oldId, readVersion),
        db.prepare(`DELETE FROM accounts WHERE id = ? AND expires_at <= ? AND ${unchanged}`).bind(newId, now, oldId, readVersion),
        db.prepare(`UPDATE account_drawers SET account_id = ? WHERE account_id = ? AND ${unchanged}`).bind(newId, oldId, oldId, readVersion),
        db.prepare(`UPDATE account_drawer_history SET account_id = ? WHERE account_id = ? AND ${unchanged}`).bind(newId, oldId, oldId, readVersion),
      );
    }
    if (hasNewRecovery && newRecId !== auth.row.recovery_id) {
      const recConflict = await db.prepare('SELECT 1 FROM accounts WHERE (id = ? OR recovery_id = ?) AND id != ? AND expires_at > ?')
        .bind(newRecId, newRecId, oldId, now).first();
      if (recConflict) {
        return jsonReply({ error: 'conflict' }, 409, origin, url, env);
      }
    }

    const newTokenHash = await sha256Hex(newToken);
    const nextRecId = hasNewRecovery ? newRecId : auth.row.recovery_id;
    const nextRecHash = hasNewRecovery ? await sha256Hex(newRecToken) : auth.row.recovery_token_hash;
    const nextVersion = readVersion + 1;
    const expiresAt = now + BACKUP_TTL;
    batch.push(
      db.prepare(
        'UPDATE accounts SET id = ?, recovery_id = ?, token_hash = ?, recovery_token_hash = ?, envelope = ?, bytes = ?, version = ?, updated_at = ?, expires_at = ? WHERE id = ? AND version = ?'
      ).bind(newId, nextRecId, newTokenHash, nextRecHash, envelopeStr, envBytes, nextVersion, now, expiresAt, oldId, readVersion)
    );
    let results;
    try {
      results = await db.batch(batch);
    } catch (err) {
      if (UNIQUE_ERR.test(String(err?.message || err || ''))) return jsonReply({ error: 'conflict' }, 409, origin, url, env);
      throw err;
    }
    if (results.at(-1)?.meta?.changes === 0) return jsonReply({ error: 'conflict' }, 409, origin, url, env);
    return jsonReply({ ok: true, id: newId, version: nextVersion, updated_at: now, expires_at: expiresAt }, 200, origin, url, env);
  }

  // 3. Histórico da gaveta (30 dias): GET /backup/:accountId/:drawerId/history e /history/:historyId
  const histItemMatch = ACCOUNT_DRAWER_HISTORY_ITEM.exec(url.pathname);
  if (histItemMatch) {
    if (request.method !== 'GET') return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
    const [, accountId, drawerId, historyIdStr] = histItemMatch;
    const auth = await authenticateAccount(db, accountId, tokenHash, now);
    if (!auth.ok || !auth.byPrimary) {
      return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
    }
    const historyId = Number(historyIdStr);
    const row = await db.prepare(
      'SELECT blob, version, logical_clock, replaced_at, expires_at FROM account_drawer_history WHERE account_id = ? AND drawer_id = ? AND id = ? AND expires_at > ?'
    ).bind(accountId, drawerId, historyId, now).first();
    const bytes = row ? toBytes(row.blob) : null;
    if (!row || !bytes) return jsonReply({ error: 'not found' }, 404, origin, url, env);
    return reply(bytes, 200, origin, url, env, {
      'Content-Type': 'application/octet-stream',
      'X-Drawer-Version': String(row.version),
      'X-Drawer-Clock': String(row.logical_clock),
      'X-Drawer-Updated': String(row.replaced_at),
    });
  }

  const histListMatch = ACCOUNT_DRAWER_HISTORY.exec(url.pathname);
  if (histListMatch) {
    if (request.method !== 'GET') return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
    const [, accountId, drawerId] = histListMatch;
    const auth = await authenticateAccount(db, accountId, tokenHash, now);
    if (!auth.ok || !auth.byPrimary) {
      return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
    }
    const res = await db.prepare(
      'SELECT id, version, logical_clock, replaced_at, expires_at, bytes FROM account_drawer_history WHERE account_id = ? AND drawer_id = ? AND expires_at > ? ORDER BY id DESC'
    ).bind(accountId, drawerId, now).all();
    const items = (res?.results || []).map((r) => ({
      id: Number(r.id),
      version: Number(r.version),
      logical_clock: Number(r.logical_clock),
      replaced_at: Number(r.replaced_at),
      expires_at: Number(r.expires_at),
      bytes: Number(r.bytes),
    }));
    return jsonReply({ items }, 200, origin, url, env);
  }

  // 4. Gaveta de um aparelho: GET / PUT / DELETE /backup/:accountId/:drawerId
  const drawerMatch = ACCOUNT_DRAWER.exec(url.pathname);
  if (drawerMatch) {
    const [, accountId, drawerId] = drawerMatch;
    const auth = await authenticateAccount(db, accountId, tokenHash, now);
    if (!auth.ok || !auth.byPrimary) {
      return accountNotFoundOrWrongCred(db, now, day, ipHash, startMs, globalDelay, origin, url, env);
    }

    if (request.method === 'GET') {
      const row = await db.prepare(
        'SELECT blob, version, logical_clock, updated_at FROM account_drawers WHERE account_id = ? AND drawer_id = ?'
      ).bind(accountId, drawerId).first();
      const bytes = row ? toBytes(row.blob) : null;
      if (!row || !bytes) return jsonReply({ error: 'not found' }, 404, origin, url, env);
      await touchAccountIfNeeded(db, auth.row, now);
      return reply(bytes, 200, origin, url, env, {
        'Content-Type': 'application/octet-stream',
        'X-Drawer-Version': String(row.version),
        'X-Drawer-Clock': String(row.logical_clock),
        'X-Drawer-Updated': String(row.updated_at),
      });
    }

    if (request.method === 'DELETE') {
      const results = await db.batch([
        db.prepare('DELETE FROM account_drawer_history WHERE account_id = ? AND drawer_id = ?').bind(accountId, drawerId),
        db.prepare('DELETE FROM account_drawers WHERE account_id = ? AND drawer_id = ?').bind(accountId, drawerId),
      ]);
      const delRes = results?.[1];
      if (delRes?.meta?.changes === 0) return jsonReply({ error: 'not found' }, 404, origin, url, env);
      return jsonReply({ ok: true }, 200, origin, url, env);
    }

    if (request.method === 'PUT') {
      const body = await readLimitedBody(request, MAX_DRAWER_BYTES);
      if (body.tooLarge) return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
      if (!body.bytes || body.bytes.byteLength < MIN_BACKUP_BYTES) {
        return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
      }
      const size = body.bytes.byteLength;
      const baseVersionRaw = request.headers.get('X-Base-Version');
      const clockRaw = request.headers.get('X-Logical-Clock');
      const baseVersion = baseVersionRaw !== null && baseVersionRaw !== '' ? Number(baseVersionRaw) : null;
      const clientClock = clockRaw !== null && clockRaw !== '' ? Number(clockRaw) : now;
      if ((baseVersion !== null && (!Number.isInteger(baseVersion) || baseVersion < 0)) || !Number.isFinite(clientClock) || clientClock < 0) {
        return jsonReply({ error: 'invalid version or clock' }, 400, origin, url, env);
      }

      const existing = await db.prepare(
        'SELECT blob, bytes, version, logical_clock, updated_at FROM account_drawers WHERE account_id = ? AND drawer_id = ?'
      ).bind(accountId, drawerId).first();

      // Concorrência estrita: só grava quem partiu da versão atual (0 = ainda não existe), qualquer que seja o relógio.
      const currentVersion = existing ? Number(existing.version) : 0;
      if (baseVersion !== null && baseVersion !== currentVersion) {
        return jsonReply({
          error: 'conflict',
          server_version: currentVersion,
          server_clock: existing ? Number(existing.logical_clock) : 0,
          updated_at: existing ? Number(existing.updated_at) : 0,
        }, 409, origin, url, env);
      }

      if (!existing) {
        const cntRow = await db.prepare('SELECT COUNT(*) AS cnt FROM account_drawers WHERE account_id = ?').bind(accountId).first();
        if (Number(cntRow?.cnt || 0) >= MAX_ACCOUNT_DRAWERS) {
          return jsonReply({ error: 'drawer limit exceeded' }, 403, origin, url, env);
        }
      }

      // Verifica teto total da conta (envelope + gavetas + histórico)
      const acctSum = await db.prepare(
        'SELECT COALESCE((SELECT SUM(bytes) FROM account_drawers WHERE account_id = ?), 0) + COALESCE((SELECT SUM(bytes) FROM account_drawer_history WHERE account_id = ?), 0) AS total'
      ).bind(accountId, accountId).first();
      const currentAccountBytes = Number(auth.row.bytes || 0) + Number(acctSum?.total || 0);
      // Ao arquivar a versão anterior na tabela de histórico, ela ocupa espaço lá (então `nextBytes` soma o novo blob)
      if (currentAccountBytes + size > MAX_ACCOUNT_TOTAL_BYTES) {
        return jsonReply({ error: 'account quota exceeded' }, 413, origin, url, env);
      }

      let usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
      if (!fitsBackupBudget(usage, 0, size, true)) {
        await cleanupBackup(env, now);
        usage = await db.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
        if (!fitsBackupBudget(usage, 0, size, true)) {
          return jsonReply({ error: 'storage full' }, 507, origin, url, env);
        }
      }

      const deltaBytes = existing ? Math.max(0, size - Number(existing.bytes || 0)) : size;
      if (deltaBytes > 0) {
        const ipWrite = await db.prepare(
          'INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 0, 0, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_bytes = account_ip_daily.new_bytes + excluded.new_bytes WHERE account_ip_daily.new_bytes + excluded.new_bytes <= ?'
        ).bind(day, ipHash, deltaBytes, MAX_ACCOUNT_IP_DAILY_BYTES).run();
        if (ipWrite?.meta?.changes === 0) {
          return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url, env);
        }
        const globalWrite = await db.prepare(
          'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, 0, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
        ).bind(day, '*', deltaBytes, MAX_BACKUP_GLOBAL_DAILY_BYTES).run();
        if (globalWrite?.meta?.changes === 0) {
          await releaseAccountDailyWrite(db, day, ipHash, 0, deltaBytes);
          return jsonReply({ error: 'daily global quota exceeded' }, 429, origin, url, env);
        }
      }

      const nextVer = existing ? Number(existing.version) + 1 : 1;
      const nextClock = existing ? Math.max(Number(existing.logical_clock) + 1, Math.floor(clientClock)) : Math.max(1, Math.floor(clientClock));

      // A condição de versão vai dentro de cada instrução do lote (transação do D1): se outra gravação passou
      // depois da leitura, nada é escrito. A gravação da gaveta vem por último e decide a resposta.
      let written;
      try {
        const batch = [];
        const touchAccount = 'UPDATE accounts SET updated_at = ?, expires_at = ? WHERE id = ?';
        if (existing) {
          const readVersion = Number(existing.version);
          const same = 'account_id = ? AND drawer_id = ? AND version = ?';
          const unchanged = `EXISTS (SELECT 1 FROM account_drawers WHERE ${same})`;
          const key = [accountId, drawerId, readVersion];
          batch.push(
            db.prepare(
              `INSERT INTO account_drawer_history (account_id, drawer_id, blob, bytes, version, logical_clock, replaced_at, expires_at) SELECT account_id, drawer_id, blob, bytes, version, logical_clock, ?, ? FROM account_drawers WHERE ${same}`
            ).bind(now, now + DRAWER_HISTORY_TTL, ...key),
            db.prepare(
              `DELETE FROM account_drawer_history WHERE account_id = ? AND drawer_id = ? AND id NOT IN (SELECT id FROM account_drawer_history WHERE account_id = ? AND drawer_id = ? ORDER BY id DESC LIMIT ?) AND ${unchanged}`
            ).bind(accountId, drawerId, accountId, drawerId, MAX_DRAWER_HISTORY_PER_DRAWER, ...key),
            db.prepare(`${touchAccount} AND ${unchanged}`).bind(now, now + BACKUP_TTL, accountId, ...key),
            db.prepare(
              `UPDATE account_drawers SET blob = ?, bytes = ?, version = ?, logical_clock = ?, updated_at = ? WHERE ${same}`
            ).bind(body.bytes, size, nextVer, nextClock, now, ...key),
          );
        } else {
          // Criação: só se a conta ainda existe com este token, há vaga e ninguém criou a gaveta antes.
          const allowed = 'EXISTS (SELECT 1 FROM accounts WHERE id = ? AND token_hash = ?) AND (SELECT COUNT(*) FROM account_drawers WHERE account_id = ?) < ? AND NOT EXISTS (SELECT 1 FROM account_drawers WHERE account_id = ? AND drawer_id = ?)';
          const key = [accountId, tokenHash, accountId, MAX_ACCOUNT_DRAWERS, accountId, drawerId];
          batch.push(
            db.prepare(`${touchAccount} AND ${allowed}`).bind(now, now + BACKUP_TTL, accountId, ...key),
            db.prepare(
              `INSERT INTO account_drawers (account_id, drawer_id, blob, bytes, version, logical_clock, updated_at) SELECT ?, ?, ?, ?, ?, ?, ? WHERE ${allowed}`
            ).bind(accountId, drawerId, body.bytes, size, nextVer, nextClock, now, ...key),
          );
        }
        written = (await db.batch(batch)).at(-1)?.meta?.changes;
      } catch (err) {
        if (deltaBytes > 0) {
          await releaseGlobalDailyQuota(db, day, deltaBytes);
          await releaseAccountDailyWrite(db, day, ipHash, 0, deltaBytes);
        }
        if (STORAGE_FULL_ERR.test(String(err?.message || err || ''))) {
          return jsonReply({ error: 'storage full' }, 507, origin, url, env);
        }
        throw err;
      }

      if (written === 0) {
        if (deltaBytes > 0) {
          await releaseGlobalDailyQuota(db, day, deltaBytes);
          await releaseAccountDailyWrite(db, day, ipHash, 0, deltaBytes);
        }
        const latest = await db.prepare(
          'SELECT blob, version, logical_clock, updated_at FROM account_drawers WHERE account_id = ? AND drawer_id = ?'
        ).bind(accountId, drawerId).first();
        return jsonReply({
          error: 'conflict',
          server_version: Number(latest?.version || 0),
          server_clock: Number(latest?.logical_clock || 0),
          updated_at: Number(latest?.updated_at || 0),
        }, 409, origin, url, env);
      }

      return jsonReply({
        ok: true,
        version: nextVer,
        logical_clock: nextClock,
        updated_at: now,
        bytes: size,
      }, 200, origin, url, env);
    }

    return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
  }

  return jsonReply({ error: 'invalid backup id' }, 400, origin, url, env);
}

export async function backup(request, env) {
  const url = new URL(request.url);
  const origin = request.headers.get('Origin');
  if (!allowedOrigin(origin, url, env)) return jsonReply({ error: 'forbidden' }, 403, origin, url, env);

  if (request.method === 'OPTIONS') {
    return reply(null, 204, origin, url, env, {
      'Access-Control-Allow-Methods': 'GET, PUT, POST, DELETE, OPTIONS',
      'Access-Control-Allow-Headers': 'Authorization, Content-Type, X-Base-Version, X-Logical-Clock',
      'Access-Control-Expose-Headers': 'X-Drawer-Version, X-Drawer-Clock, X-Drawer-Updated',
      'Access-Control-Max-Age': '86400',
    });
  }

  if (!['GET', 'PUT', 'POST', 'DELETE'].includes(request.method)) {
    return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
  }

  if (!env?.BACKUP_DB) return jsonReply({ error: 'backup unavailable' }, 503, origin, url, env);

  const rawIp = request.headers.get('CF-Connecting-IP');
  const ip = backupIpKey(rawIp || 'unknown');
  const limiter = !rawIp
    ? env.BACKUP_UNKNOWN_LIMIT
    : request.method === 'GET'
      ? env.BACKUP_READ_LIMIT
      : env.BACKUP_WRITE_LIMIT;
  if (!limiter || !(await limiter.limit({ key: ip })).success) {
    return jsonReply({ error: 'rate limit' }, 429, origin, url, env);
  }

  const now = Math.floor(Date.now() / 1000);

  const isAccountPath =
    ACCOUNT_ID.test(url.pathname) ||
    ACCOUNT_ROTATE.test(url.pathname) ||
    ACCOUNT_DRAWER.test(url.pathname) ||
    ACCOUNT_DRAWER_HISTORY.test(url.pathname) ||
    ACCOUNT_DRAWER_HISTORY_ITEM.test(url.pathname);
  if (isAccountPath) {
    try {
      return await handleAccountRoutes(request, env, url, origin, ip, now);
    } catch {
      console.error('ACCOUNT_OP_FAILED');
      return jsonReply({ error: 'backup unavailable' }, 503, origin, url, env);
    }
  }

  if (request.method === 'POST') {
    return jsonReply({ error: 'method not allowed' }, 405, origin, url, env);
  }

  const match = BACKUP_ID.exec(url.pathname);
  if (!match) return jsonReply({ error: 'invalid backup id' }, 400, origin, url, env);
  const id = match[1];

  if (request.method === 'GET') {
    try {
      const row = await env.BACKUP_DB.prepare('SELECT blob, expires_at FROM backups WHERE id = ? AND expires_at > ?')
        .bind(id, now)
        .first();
      const bytes = row ? toBytes(row.blob) : null;
      if (!row || !bytes) return jsonReply({ error: 'not found' }, 404, origin, url, env);
      if (row.expires_at < now + BACKUP_TTL - BACKUP_TOUCH_WINDOW) {
        try {
          await env.BACKUP_DB.prepare('UPDATE backups SET expires_at = ? WHERE id = ? AND expires_at > ?')
            .bind(now + BACKUP_TTL, id, now)
            .run();
        } catch { /* sliding touch failure must not fail the read */ }
      }
      return reply(bytes, 200, origin, url, env, { 'Content-Type': 'application/octet-stream' });
    } catch {
      console.error('BACKUP_READ_FAILED');
      return jsonReply({ error: 'backup unavailable' }, 503, origin, url, env);
    }
  }

  const authMatch = WRITE_TOKEN.exec((request.headers.get('Authorization') || '').trim());
  if (!authMatch) return jsonReply({ error: 'unauthorized' }, 401, origin, url, env);
  const tokenHash = await sha256Hex(authMatch[1]);

  if (request.method === 'DELETE') {
    try {
      const existing = await env.BACKUP_DB.prepare('SELECT token_hash, expires_at FROM backups WHERE id = ?')
        .bind(id)
        .first();
      if (!existing || existing.expires_at <= now) {
        if (existing) {
          await env.BACKUP_DB.prepare('DELETE FROM backups WHERE id = ? AND expires_at <= ?').bind(id, now).run();
        }
        return jsonReply({ error: 'not found' }, 404, origin, url, env);
      }
      if (!equalHex(existing.token_hash, tokenHash)) {
        return jsonReply({ error: 'forbidden' }, 403, origin, url, env);
      }
      await env.BACKUP_DB.prepare('DELETE FROM backups WHERE id = ? AND token_hash = ?').bind(id, tokenHash).run();
      return jsonReply({ ok: true }, 200, origin, url, env);
    } catch {
      console.error('BACKUP_DELETE_FAILED');
      return jsonReply({ error: 'backup unavailable' }, 503, origin, url, env);
    }
  }

  // PUT
  const pepper = (env.BACKUP_IP_PEPPER || '').trim();
  if (!pepper) {
    console.error('BACKUP_IP_PEPPER_MISSING');
    return jsonReply({ error: 'backup misconfigured: BACKUP_IP_PEPPER missing' }, 503, origin, url, env);
  }

  const body = await readLimitedBody(request, MAX_BACKUP_BYTES);
  if (body.tooLarge) return jsonReply({ error: 'payload too large' }, 413, origin, url, env);
  if (!body.bytes || body.bytes.byteLength < MIN_BACKUP_BYTES) {
    return jsonReply({ error: 'invalid payload' }, 400, origin, url, env);
  }
  const size = body.bytes.byteLength;
  const expiresAt = now + BACKUP_TTL;

  const day = Math.floor(now / 86400);
  const ipHash = await hmacSha256Hex(pepper, `${day}|${ip}`);
  let reservedIp = false;
  let reservedGlobal = false;
  let deltaIds = 0;
  let deltaBytes = 0;

  try {
    await env.BACKUP_DB.prepare('DELETE FROM backup_ip_daily WHERE day < ?').bind(day).run();

    const existing = await env.BACKUP_DB.prepare('SELECT token_hash, bytes, expires_at FROM backups WHERE id = ?')
      .bind(id)
      .first();
    const activeExisting = existing && existing.expires_at > now ? existing : null;
    if (activeExisting && !equalHex(activeExisting.token_hash, tokenHash)) {
      return jsonReply({ error: 'forbidden' }, 403, origin, url, env);
    }

    deltaIds = activeExisting ? 0 : 1;
    deltaBytes = activeExisting ? Math.max(0, size - Number(activeExisting.bytes || 0)) : size;
    if (deltaIds > 0 || deltaBytes > 0) {
      if (
        deltaIds > MAX_BACKUP_IP_DAILY_IDS ||
        deltaBytes > MAX_BACKUP_IP_DAILY_BYTES ||
        deltaBytes > MAX_BACKUP_GLOBAL_DAILY_BYTES
      ) {
        return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url, env);
      }

      const ipDailyRes = await env.BACKUP_DB.prepare(
        'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, ?, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_ids = backup_ip_daily.new_ids + excluded.new_ids, new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_ids + excluded.new_ids <= ? AND backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
      )
        .bind(day, ipHash, deltaIds, deltaBytes, MAX_BACKUP_IP_DAILY_IDS, MAX_BACKUP_IP_DAILY_BYTES)
        .run();
      if (ipDailyRes?.meta?.changes === 0) {
        return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url, env);
      }
      reservedIp = true;

      if (deltaBytes > 0) {
        const globalDailyRes = await env.BACKUP_DB.prepare(
          'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, 0, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
        )
          .bind(day, '*', deltaBytes, MAX_BACKUP_GLOBAL_DAILY_BYTES)
          .run();
        if (globalDailyRes?.meta?.changes === 0) {
          await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
          reservedIp = false;
          return jsonReply({ error: 'daily global quota exceeded' }, 429, origin, url, env);
        }
        reservedGlobal = true;
      }
    }

    let usage = await env.BACKUP_DB.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
    if (!fitsBackupBudget(usage, activeExisting ? Number(activeExisting.bytes || 0) : 0, size, !activeExisting)) {
      await cleanupBackup(env, now);
      usage = await env.BACKUP_DB.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
      if (!fitsBackupBudget(usage, activeExisting ? Number(activeExisting.bytes || 0) : 0, size, !activeExisting)) {
        if (reservedGlobal) await releaseGlobalDailyQuota(env.BACKUP_DB, day, deltaBytes);
        if (reservedIp) await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
        reservedGlobal = false;
        reservedIp = false;
        return jsonReply({ error: 'storage full' }, 507, origin, url, env);
      }
    }

    const result = await env.BACKUP_DB.prepare(
      'INSERT INTO backups (id, token_hash, blob, bytes, updated_at, expires_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET token_hash = excluded.token_hash, blob = excluded.blob, bytes = excluded.bytes, updated_at = excluded.updated_at, expires_at = excluded.expires_at WHERE backups.token_hash = excluded.token_hash OR backups.expires_at <= excluded.updated_at'
    )
      .bind(id, tokenHash, body.bytes, size, now, expiresAt)
      .run();
    if (result?.meta?.changes === 0) {
      if (reservedGlobal) await releaseGlobalDailyQuota(env.BACKUP_DB, day, deltaBytes);
      if (reservedIp) await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
      reservedGlobal = false;
      reservedIp = false;
      return jsonReply({ error: 'forbidden' }, 403, origin, url, env);
    }

    reservedGlobal = false;
    reservedIp = false;
    return jsonReply({ ok: true, bytes: size, expires_at: expiresAt }, 200, origin, url, env);
  } catch (err) {
    if (reservedGlobal) await releaseGlobalDailyQuota(env.BACKUP_DB, day, deltaBytes);
    if (reservedIp) await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
    console.error('BACKUP_WRITE_FAILED');
    if (STORAGE_FULL_ERR.test(String(err?.message || err || ''))) {
      return jsonReply({ error: 'storage full' }, 507, origin, url, env);
    }
    return jsonReply({ error: 'backup unavailable' }, 503, origin, url, env);
  }
}
