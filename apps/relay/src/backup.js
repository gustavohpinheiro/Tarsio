import {
  BACKUP_TOUCH_WINDOW,
  BACKUP_TTL,
  MAX_BACKUP_BYTES,
  MAX_BACKUP_GLOBAL_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_BYTES,
  MAX_BACKUP_IP_DAILY_IDS,
  MAX_BACKUP_ROWS,
  MAX_BACKUP_TOTAL_BYTES,
  MIN_BACKUP_BYTES,
} from './limits.js';

const TV_ORIGINS = ['null', 'https://appassets.androidplatform.net'];
const BACKUP_ID = /^\/backup\/([23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{10})$/;
const WRITE_TOKEN = /^Bearer (tbk\.[A-Za-z0-9_-]{43})$/;
const STORAGE_FULL_ERR = /full|quota|space|storage|exceeded|too large/i;
const UTF8 = new TextEncoder();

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

function allowedOrigin(origin, url) {
  return !origin || origin === url.origin || TV_ORIGINS.includes(origin);
}

function reply(body, status, origin, url, extraHeaders = {}) {
  const headers = {
    'X-Content-Type-Options': 'nosniff',
    'Referrer-Policy': 'no-referrer',
    'Strict-Transport-Security': 'max-age=31536000',
    'Cache-Control': 'no-store',
    'Vary': 'Origin',
    ...extraHeaders,
  };
  if (origin && allowedOrigin(origin, url)) {
    headers['Access-Control-Allow-Origin'] = origin;
  }
  return new Response(body, { status, headers });
}

function jsonReply(obj, status, origin, url) {
  return reply(JSON.stringify(obj), status, origin, url, {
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

function fitsBackupBudget(usage, existing, size) {
  if (!usage) return true;
  const nextRows = usage.rows + (existing ? 0 : 1);
  const nextBytes = usage.bytes - (existing ? Number(existing.bytes || 0) : 0) + size;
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

export async function cleanupBackup(env, now = Math.floor(Date.now() / 1000)) {
  if (!env?.BACKUP_DB) return;
  const today = Math.floor(now / 86400);
  await env.BACKUP_DB.prepare('DELETE FROM backups WHERE expires_at <= ?')
    .bind(now)
    .run();
  await env.BACKUP_DB.prepare('DELETE FROM backup_ip_daily WHERE day < ?')
    .bind(today)
    .run();
}

export async function backup(request, env) {
  const url = new URL(request.url);
  const origin = request.headers.get('Origin');
  if (!allowedOrigin(origin, url)) return jsonReply({ error: 'forbidden' }, 403, origin, url);

  if (request.method === 'OPTIONS') {
    return reply(null, 204, origin, url, {
      'Access-Control-Allow-Methods': 'GET, PUT, DELETE, OPTIONS',
      'Access-Control-Allow-Headers': 'Authorization, Content-Type',
      'Access-Control-Max-Age': '86400',
    });
  }

  if (!['GET', 'PUT', 'DELETE'].includes(request.method)) {
    return jsonReply({ error: 'method not allowed' }, 405, origin, url);
  }

  const match = BACKUP_ID.exec(url.pathname);
  if (!match) return jsonReply({ error: 'invalid backup id' }, 400, origin, url);
  const id = match[1];

  if (!env?.BACKUP_DB) return jsonReply({ error: 'backup unavailable' }, 503, origin, url);

  const rawIp = request.headers.get('CF-Connecting-IP');
  const ip = backupIpKey(rawIp || 'unknown');
  const limiter = !rawIp
    ? env.BACKUP_UNKNOWN_LIMIT
    : request.method === 'GET'
      ? env.BACKUP_READ_LIMIT
      : env.BACKUP_WRITE_LIMIT;
  if (!limiter || !(await limiter.limit({ key: ip })).success) {
    return jsonReply({ error: 'rate limit' }, 429, origin, url);
  }

  const now = Math.floor(Date.now() / 1000);

  if (request.method === 'GET') {
    try {
      const row = await env.BACKUP_DB.prepare('SELECT blob, expires_at FROM backups WHERE id = ? AND expires_at > ?')
        .bind(id, now)
        .first();
      const bytes = row ? toBytes(row.blob) : null;
      if (!row || !bytes) return jsonReply({ error: 'not found' }, 404, origin, url);
      if (row.expires_at < now + BACKUP_TTL - BACKUP_TOUCH_WINDOW) {
        try {
          await env.BACKUP_DB.prepare('UPDATE backups SET expires_at = ? WHERE id = ? AND expires_at > ?')
            .bind(now + BACKUP_TTL, id, now)
            .run();
        } catch { /* sliding touch failure must not fail the read */ }
      }
      return reply(bytes, 200, origin, url, { 'Content-Type': 'application/octet-stream' });
    } catch {
      console.error('BACKUP_READ_FAILED');
      return jsonReply({ error: 'backup unavailable' }, 503, origin, url);
    }
  }

  const authMatch = WRITE_TOKEN.exec((request.headers.get('Authorization') || '').trim());
  if (!authMatch) return jsonReply({ error: 'unauthorized' }, 401, origin, url);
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
        return jsonReply({ error: 'not found' }, 404, origin, url);
      }
      if (!equalHex(existing.token_hash, tokenHash)) {
        return jsonReply({ error: 'forbidden' }, 403, origin, url);
      }
      await env.BACKUP_DB.prepare('DELETE FROM backups WHERE id = ? AND token_hash = ?').bind(id, tokenHash).run();
      return jsonReply({ ok: true }, 200, origin, url);
    } catch {
      console.error('BACKUP_DELETE_FAILED');
      return jsonReply({ error: 'backup unavailable' }, 503, origin, url);
    }
  }

  // PUT
  const pepper = (env.BACKUP_IP_PEPPER || '').trim();
  if (!pepper) {
    console.error('BACKUP_IP_PEPPER_MISSING');
    return jsonReply({ error: 'backup misconfigured: BACKUP_IP_PEPPER missing' }, 503, origin, url);
  }

  const body = await readLimitedBody(request, MAX_BACKUP_BYTES);
  if (body.tooLarge) return jsonReply({ error: 'payload too large' }, 413, origin, url);
  if (!body.bytes || body.bytes.byteLength < MIN_BACKUP_BYTES) {
    return jsonReply({ error: 'invalid payload' }, 400, origin, url);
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
      return jsonReply({ error: 'forbidden' }, 403, origin, url);
    }

    deltaIds = activeExisting ? 0 : 1;
    deltaBytes = activeExisting ? Math.max(0, size - Number(activeExisting.bytes || 0)) : size;
    if (deltaIds > 0 || deltaBytes > 0) {
      if (
        deltaIds > MAX_BACKUP_IP_DAILY_IDS ||
        deltaBytes > MAX_BACKUP_IP_DAILY_BYTES ||
        deltaBytes > MAX_BACKUP_GLOBAL_DAILY_BYTES
      ) {
        return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url);
      }

      const ipDailyRes = await env.BACKUP_DB.prepare(
        'INSERT INTO backup_ip_daily (day, ip_hash, new_ids, new_bytes) VALUES (?, ?, ?, ?) ON CONFLICT(day, ip_hash) DO UPDATE SET new_ids = backup_ip_daily.new_ids + excluded.new_ids, new_bytes = backup_ip_daily.new_bytes + excluded.new_bytes WHERE backup_ip_daily.new_ids + excluded.new_ids <= ? AND backup_ip_daily.new_bytes + excluded.new_bytes <= ?'
      )
        .bind(day, ipHash, deltaIds, deltaBytes, MAX_BACKUP_IP_DAILY_IDS, MAX_BACKUP_IP_DAILY_BYTES)
        .run();
      if (ipDailyRes?.meta?.changes === 0) {
        return jsonReply({ error: 'daily quota exceeded' }, 429, origin, url);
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
          return jsonReply({ error: 'daily global quota exceeded' }, 429, origin, url);
        }
        reservedGlobal = true;
      }
    }

    let usage = await env.BACKUP_DB.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
    if (!fitsBackupBudget(usage, activeExisting, size)) {
      await cleanupBackup(env, now);
      usage = await env.BACKUP_DB.prepare('SELECT rows, bytes FROM backup_usage WHERE id = 1').first();
      if (!fitsBackupBudget(usage, activeExisting, size)) {
        if (reservedGlobal) await releaseGlobalDailyQuota(env.BACKUP_DB, day, deltaBytes);
        if (reservedIp) await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
        reservedGlobal = false;
        reservedIp = false;
        return jsonReply({ error: 'storage full' }, 507, origin, url);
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
      return jsonReply({ error: 'forbidden' }, 403, origin, url);
    }

    reservedGlobal = false;
    reservedIp = false;
    return jsonReply({ ok: true, bytes: size, expires_at: expiresAt }, 200, origin, url);
  } catch (err) {
    if (reservedGlobal) await releaseGlobalDailyQuota(env.BACKUP_DB, day, deltaBytes);
    if (reservedIp) await releaseDailyQuota(env.BACKUP_DB, day, ipHash, deltaIds, deltaBytes);
    console.error('BACKUP_WRITE_FAILED');
    if (STORAGE_FULL_ERR.test(String(err?.message || err || ''))) {
      return jsonReply({ error: 'storage full' }, 507, origin, url);
    }
    return jsonReply({ error: 'backup unavailable' }, 503, origin, url);
  }
}
