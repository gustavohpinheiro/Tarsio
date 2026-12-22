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

function createDb(initialUsage = { rows: 0, bytes: 0 }, opts = {}) {
  const rows = new Map();
  const daily = new Map();
  const accounts = new Map();
  const drawers = new Map();
  const drawerHistory = [];
  let nextHistoryId = 1;
  const acctDaily = new Map();
  const failWin = new Map();
  const usage = { ...initialUsage };
  const makePrepared = (sql) => {
    const exec = (...args) => ({
            sql,
            args,
            async all() {
              if (sql.startsWith('SELECT drawer_id, version, logical_clock, updated_at, bytes FROM account_drawers')) {
                const results = [...drawers.values()]
                  .filter((d) => d.account_id === args[0])
                  .sort((a, b) => b.updated_at - a.updated_at);
                return { results };
              }
              if (sql.startsWith('SELECT id, version, logical_clock, replaced_at, expires_at, bytes FROM account_drawer_history')) {
                const results = drawerHistory
                  .filter((h) => h.account_id === args[0] && h.drawer_id === args[1] && h.expires_at > args[2])
                  .sort((a, b) => b.id - a.id);
                return { results };
              }
              return { results: [] };
            },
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
              if (sql.startsWith('SELECT fail_count FROM account_ip_daily')) {
                const c = acctDaily.get(`${args[0]}:${args[1]}`);
                return c ? { fail_count: c.fail_count || 0 } : null;
              }
              if (sql.startsWith('SELECT failures FROM account_fail_window')) {
                const f = failWin.get(args[0]);
                return f !== undefined ? { failures: f } : null;
              }
              if (sql.startsWith('SELECT id, recovery_id, token_hash, recovery_token_hash, envelope, version, bytes, updated_at, expires_at FROM accounts')) {
                for (const a of accounts.values()) {
                  if ((a.id === args[0] || a.recovery_id === args[1]) && a.expires_at > args[2]) return { ...a };
                }
                return null;
              }
              if (sql.startsWith('SELECT id, token_hash, version, bytes, expires_at FROM accounts')) {
                const a = accounts.get(args[0]);
                return a ? { ...a } : null;
              }
              if (sql.startsWith('SELECT 1 FROM accounts WHERE (id = ? OR recovery_id = ?) AND id != ?')) {
                for (const a of accounts.values()) {
                  if ((a.id === args[0] || a.recovery_id === args[1]) && a.id !== args[2] && a.expires_at > args[3]) return { 1: 1 };
                }
                return null;
              }
              if (sql.startsWith('SELECT 1 FROM accounts WHERE (id = ? OR recovery_id = ?) AND expires_at > ?')) {
                for (const a of accounts.values()) {
                  if ((a.id === args[0] || a.recovery_id === args[1]) && a.expires_at > args[2]) return { 1: 1 };
                }
                return null;
              }
              if (sql.startsWith('SELECT blob, version, logical_clock, replaced_at, expires_at FROM account_drawer_history')) {
                const h = drawerHistory.find((x) => x.account_id === args[0] && x.drawer_id === args[1] && x.id === args[2] && x.expires_at > args[3]);
                return h ? { ...h } : null;
              }
              if (sql.startsWith('SELECT blob, version, logical_clock, updated_at FROM account_drawers')) {
                const d = drawers.get(`${args[0]}:${args[1]}`);
                return d ? { ...d } : null;
              }
              if (sql.startsWith('SELECT blob, bytes, version, logical_clock, updated_at FROM account_drawers')) {
                const d = drawers.get(`${args[0]}:${args[1]}`);
                return d ? { ...d } : null;
              }
              if (sql.startsWith('SELECT COUNT(*) AS cnt FROM account_drawers')) {
                let cnt = 0;
                for (const d of drawers.values()) if (d.account_id === args[0]) cnt++;
                return { cnt };
              }
              if (sql.startsWith('SELECT COALESCE((SELECT SUM(bytes) FROM account_drawers')) {
                let total = 0;
                for (const d of drawers.values()) if (d.account_id === args[0]) total += d.bytes;
                for (const h of drawerHistory) if (h.account_id === args[1]) total += h.bytes;
                return { total };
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
              // Contas e gavetas
              if (sql.startsWith('DELETE FROM account_ip_daily WHERE day < ?')) {
                let changes = 0;
                for (const [k, v] of acctDaily.entries()) {
                  if (v.day < args[0]) { acctDaily.delete(k); changes++; }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('DELETE FROM account_fail_window WHERE window < ?')) {
                for (const k of failWin.keys()) if (k < args[0]) failWin.delete(k);
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_fail_window')) {
                failWin.set(args[0], (failWin.get(args[0]) || 0) + 1);
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_ip_daily (day, ip_hash, fail_count)')) {
                const [day, ip_hash] = args;
                const k = `${day}:${ip_hash}`;
                const cur = acctDaily.get(k);
                if (!cur) acctDaily.set(k, { day, ip_hash, read_count: 0, new_accounts: 0, new_bytes: 0, fail_count: 1 });
                else cur.fail_count = (cur.fail_count || 0) + 1;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 1, 0, 0)')) {
                const [day, ip_hash, maxReads] = args;
                const k = `${day}:${ip_hash}`;
                const cur = acctDaily.get(k);
                if (!cur) {
                  acctDaily.set(k, { day, ip_hash, read_count: 1, new_accounts: 0, new_bytes: 0, fail_count: 0 });
                  return { meta: { changes: 1 } };
                }
                if (cur.read_count + 1 > maxReads) return { meta: { changes: 0 } };
                cur.read_count += 1;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 0, 1, ?)')) {
                const [day, ip_hash, b, maxAcc, maxBytes] = args;
                const k = `${day}:${ip_hash}`;
                const cur = acctDaily.get(k);
                if (!cur) {
                  if (1 > maxAcc || b > maxBytes) return { meta: { changes: 0 } };
                  acctDaily.set(k, { day, ip_hash, read_count: 0, new_accounts: 1, new_bytes: b });
                  return { meta: { changes: 1 } };
                }
                if (cur.new_accounts + 1 > maxAcc || cur.new_bytes + b > maxBytes) return { meta: { changes: 0 } };
                cur.new_accounts += 1;
                cur.new_bytes += b;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_ip_daily (day, ip_hash, read_count, new_accounts, new_bytes) VALUES (?, ?, 0, 0, ?)')) {
                const [day, ip_hash, b, maxBytes] = args;
                const k = `${day}:${ip_hash}`;
                const cur = acctDaily.get(k);
                if (!cur) {
                  if (b > maxBytes) return { meta: { changes: 0 } };
                  acctDaily.set(k, { day, ip_hash, read_count: 0, new_accounts: 0, new_bytes: b });
                  return { meta: { changes: 1 } };
                }
                if (cur.new_bytes + b > maxBytes) return { meta: { changes: 0 } };
                cur.new_bytes += b;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE account_ip_daily SET new_accounts = MAX')) {
                const [da, db, day, ip_hash] = args;
                const cur = acctDaily.get(`${day}:${ip_hash}`);
                if (!cur) return { meta: { changes: 0 } };
                cur.new_accounts = Math.max(0, cur.new_accounts - da);
                cur.new_bytes = Math.max(0, cur.new_bytes - db);
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE accounts SET expires_at = ? WHERE id = ? AND expires_at > ?')) {
                const a = accounts.get(args[1]);
                if (a && a.expires_at > args[2]) { a.expires_at = args[0]; return { meta: { changes: 1 } }; }
                return { meta: { changes: 0 } };
              }
              if (sql.startsWith('UPDATE accounts SET envelope = ?')) {
                const [envelope, bytes, version, updated_at, expires_at, id, expected] = args;
                const a = accounts.get(id);
                if (!a || a.version !== expected) return { meta: { changes: 0 } };
                usage.bytes = usage.bytes - a.bytes + bytes;
                Object.assign(a, { envelope, bytes, version, updated_at, expires_at });
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE accounts SET id = ?')) {
                const [newId, nextRecId, token_hash, recTokenHash, envelope, bytes, version, updated_at, expires_at, oldId] = args;
                const a = accounts.get(oldId);
                if (!a) return { meta: { changes: 0 } };
                accounts.delete(oldId);
                usage.bytes = usage.bytes - a.bytes + bytes;
                accounts.set(newId, { ...a, id: newId, recovery_id: nextRecId, token_hash, recovery_token_hash: recTokenHash, envelope, bytes, version, updated_at, expires_at });
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE account_id NOT IN')) {
                let changes = 0;
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (!accounts.has(drawerHistory[i].account_id)) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                    changes++;
                  }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('DELETE FROM account_drawers WHERE account_id NOT IN')) {
                let changes = 0;
                for (const [k, d] of drawers.entries()) {
                  if (!accounts.has(d.account_id)) {
                    usage.rows--; usage.bytes -= d.bytes;
                    drawers.delete(k);
                    changes++;
                  }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('UPDATE accounts SET updated_at = ?, expires_at = ? WHERE id = ?')) {
                const a = accounts.get(args[2]);
                if (a) { a.updated_at = args[0]; a.expires_at = args[1]; }
                return { meta: { changes: a ? 1 : 0 } };
              }
              if (sql.startsWith('INSERT INTO accounts')) {
                const [id, recovery_id, token_hash, recovery_token_hash, envelope, bytes, updated_at, expires_at] = args;
                accounts.set(id, { id, recovery_id, token_hash, recovery_token_hash, envelope, version: 1, bytes, updated_at, expires_at });
                usage.rows++;
                usage.bytes += bytes;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE expires_at <= ?')) {
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (drawerHistory[i].expires_at <= args[0]) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                  }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE account_id IN')) {
                const expired = new Set([...accounts.values()].filter((a) => a.expires_at <= args[0]).map((a) => a.id));
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (expired.has(drawerHistory[i].account_id)) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                  }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM account_drawers WHERE account_id IN')) {
                const expired = new Set([...accounts.values()].filter((a) => a.expires_at <= args[0]).map((a) => a.id));
                for (const [k, d] of drawers.entries()) {
                  if (expired.has(d.account_id)) { usage.rows--; usage.bytes -= d.bytes; drawers.delete(k); }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM accounts WHERE expires_at <= ?')) {
                for (const [k, a] of accounts.entries()) {
                  if (a.expires_at <= args[0]) { usage.rows--; usage.bytes -= a.bytes; accounts.delete(k); }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM accounts WHERE id = ? AND expires_at <= ?')) {
                const a = accounts.get(args[0]);
                if (a && a.expires_at <= args[1]) { usage.rows--; usage.bytes -= a.bytes; accounts.delete(args[0]); }
                return { meta: { changes: a ? 1 : 0 } };
              }
              if (sql.startsWith('DELETE FROM accounts WHERE id = ?')) {
                const a = accounts.get(args[0]);
                if (a) { usage.rows--; usage.bytes -= a.bytes; accounts.delete(args[0]); }
                return { meta: { changes: a ? 1 : 0 } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE account_id = ? AND drawer_id = ? AND id NOT IN')) {
                const [acc, drw, , , lim] = args;
                const matches = drawerHistory.filter((h) => h.account_id === acc && h.drawer_id === drw).sort((a, b) => b.id - a.id);
                const drop = new Set(matches.slice(lim).map((h) => h.id));
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (drop.has(drawerHistory[i].id)) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                  }
                }
                return { meta: { changes: drop.size } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE account_id = ? AND drawer_id = ?')) {
                let changes = 0;
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (drawerHistory[i].account_id === args[0] && drawerHistory[i].drawer_id === args[1]) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                    changes++;
                  }
                }
                return { meta: { changes } };
              }
              if (sql.startsWith('DELETE FROM account_drawer_history WHERE account_id = ?')) {
                for (let i = drawerHistory.length - 1; i >= 0; i--) {
                  if (drawerHistory[i].account_id === args[0]) {
                    usage.rows--; usage.bytes -= drawerHistory[i].bytes;
                    drawerHistory.splice(i, 1);
                  }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('DELETE FROM account_drawers WHERE account_id = ? AND drawer_id = ?')) {
                const k = `${args[0]}:${args[1]}`;
                const d = drawers.get(k);
                if (d) { usage.rows--; usage.bytes -= d.bytes; drawers.delete(k); return { meta: { changes: 1 } }; }
                return { meta: { changes: 0 } };
              }
              if (sql.startsWith('DELETE FROM account_drawers WHERE account_id = ?')) {
                for (const [k, d] of drawers.entries()) {
                  if (d.account_id === args[0]) { usage.rows--; usage.bytes -= d.bytes; drawers.delete(k); }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE account_drawers SET account_id = ? WHERE account_id = ?')) {
                const [newId, oldId] = args;
                for (const [k, d] of [...drawers.entries()]) {
                  if (d.account_id === oldId) {
                    drawers.delete(k);
                    drawers.set(`${newId}:${d.drawer_id}`, { ...d, account_id: newId });
                  }
                }
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('UPDATE account_drawer_history SET account_id = ? WHERE account_id = ?')) {
                const [newId, oldId] = args;
                for (const h of drawerHistory) if (h.account_id === oldId) h.account_id = newId;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_drawer_history')) {
                const [account_id, drawer_id, blob, bytes, version, logical_clock, replaced_at, expires_at] = args;
                drawerHistory.push({ id: nextHistoryId++, account_id, drawer_id, blob: new Uint8Array(blob), bytes, version, logical_clock, replaced_at, expires_at });
                usage.rows++;
                usage.bytes += bytes;
                return { meta: { changes: 1 } };
              }
              if (sql.startsWith('INSERT INTO account_drawers')) {
                const [account_id, drawer_id, blob, bytes, version, logical_clock, updated_at] = args;
                const k = `${account_id}:${drawer_id}`;
                const prev = drawers.get(k);
                if (!prev) { usage.rows++; usage.bytes += bytes; }
                else { usage.bytes = usage.bytes - prev.bytes + bytes; }
                drawers.set(k, { account_id, drawer_id, blob: new Uint8Array(blob), bytes, version, logical_clock, updated_at });
                return { meta: { changes: 1 } };
              }
              return { meta: { changes: 0 } };
            },
      });
      return {
        sql,
        args: [],
        bind: (...args) => exec(...args),
        first: () => exec().first(),
        run: () => exec().run(),
        all: () => exec().all(),
      };
  };
  return {
    rows,
    daily,
    accounts,
    drawers,
    drawerHistory,
    acctDaily,
    failWin,
    usage,
    prepare: makePrepared,
    async batch(stmts) {
      const snapAccounts = new Map([...accounts.entries()].map(([k, v]) => [k, { ...v }]));
      const snapDrawers = new Map([...drawers.entries()].map(([k, v]) => [k, { ...v, blob: new Uint8Array(v.blob) }]));
      const snapHistory = drawerHistory.map((h) => ({ ...h, blob: new Uint8Array(h.blob) }));
      const snapUsage = { ...usage };
      const snapNextHist = nextHistoryId;
      try {
        const out = [];
        for (let i = 0; i < stmts.length; i++) {
          if (opts.failBatchAt !== undefined && i === opts.failBatchAt) {
            throw new Error('simulated mid-batch D1 failure');
          }
          out.push(await stmts[i].run());
        }
        return out;
      } catch (err) {
        accounts.clear();
        for (const [k, v] of snapAccounts.entries()) accounts.set(k, v);
        drawers.clear();
        for (const [k, v] of snapDrawers.entries()) drawers.set(k, v);
        drawerHistory.splice(0, drawerHistory.length, ...snapHistory);
        usage.rows = snapUsage.rows;
        usage.bytes = snapUsage.bytes;
        nextHistoryId = snapNextHist;
        throw err;
      }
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
    dbFail.drawers.set(`${ACCT_1}:${DRAWER_1}`, { account_id: ACCT_1, drawer_id: DRAWER_1, blob: new Uint8Array(80).fill(5), bytes: 80, version: 1, logical_clock: 1, updated_at: 100 });
    dbFail.drawerHistory.push({ id: 99, account_id: ACCT_1, drawer_id: DRAWER_1, blob: new Uint8Array(80).fill(4), bytes: 80, version: 1, logical_clock: 1, replaced_at: 99, expires_at: 9999999999 });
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
    dbClean.drawers.set(`${ACCT_1}:${DRAWER_1}`, { account_id: ACCT_1, drawer_id: DRAWER_1, blob: new Uint8Array(80).fill(1), bytes: 80, version: 1, logical_clock: 1, updated_at: 100 });
    dbClean.drawerHistory.push({ id: 1, account_id: ACCT_1, drawer_id: DRAWER_1, blob: new Uint8Array(80).fill(2), bytes: 80, version: 1, logical_clock: 1, replaced_at: 100, expires_at: 9999999999 });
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

