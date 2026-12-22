// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** D1 sobre o SQLite do Node, com as migrações reais: os testes executam o mesmo SQL (e os mesmos gatilhos). */

import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const { DatabaseSync } = createRequire(import.meta.url)('node:sqlite');
const MIGRATIONS = new URL('../migrations_backup/', import.meta.url);

export function createDb(initialUsage = { rows: 0, bytes: 0 }, opts = {}) {
  const sqlite = new DatabaseSync(':memory:');
  for (const file of readdirSync(MIGRATIONS).sort()) sqlite.exec(readFileSync(new URL(file, MIGRATIONS), 'utf8'));
  const all = (sql, ...args) => sqlite.prepare(sql).all(...args).map((row) => ({ ...row }));
  const get = (sql, ...args) => all(sql, ...args)[0];
  sqlite.prepare('UPDATE backup_usage SET rows = ?, bytes = ? WHERE id = 1').run(initialUsage.rows, initialUsage.bytes);

  const execute = (sql, args) => {
    if (opts.throwOnInsert && sql.startsWith('INSERT INTO backups')) throw opts.throwOnInsert;
    return { meta: { changes: Number(sqlite.prepare(sql).run(...args).changes) } };
  };
  const prepare = (sql) => {
    const bound = (args) => ({
      sql,
      args,
      bind: (...next) => bound(next),
      first: async () => get(sql, ...args) || null,
      all: async () => ({ results: all(sql, ...args) }),
      run: async () => {
        await opts.beforeRun?.(sql);
        return execute(sql, args);
      },
    });
    return bound([]);
  };

  /** Visão de uma tabela como o `Map` que os testes consultam; escrever num campo grava na linha. */
  const table = (name, keyOf) => {
    const wrap = (row) =>
      new Proxy(row, {
        set(target, column, value) {
          sqlite.prepare(`UPDATE ${name} SET ${String(column)} = ? WHERE rowid = ?`).run(value, target.rowid);
          target[column] = value;
          return true;
        },
      });
    const rows = () => all(`SELECT rowid, * FROM ${name}`).map(wrap);
    const find = (key) => rows().find((row) => keyOf(row) === key);
    return {
      get size() {
        return rows().length;
      },
      get length() {
        return rows().length;
      },
      get: find,
      has: (key) => Boolean(find(key)),
      values: () => rows(),
    };
  };

  return {
    prepare,
    /** Como no D1: o lote é uma transação. */
    async batch(statements) {
      await opts.beforeBatch?.(statements);
      sqlite.exec('BEGIN');
      try {
        const results = statements.map((statement, i) => {
          if (opts.failBatchAt === i) throw new Error('D1_ERROR: batch failed');
          return execute(statement.sql, statement.args);
        });
        sqlite.exec('COMMIT');
        return results;
      } catch (err) {
        sqlite.exec('ROLLBACK');
        throw err;
      }
    },
    query: all,
    rows: table('backups', (row) => row.id),
    daily: table('backup_ip_daily', (row) => `${row.day}:${row.ip_hash}`),
    acctDaily: table('account_ip_daily', (row) => `${row.day}:${row.ip_hash}`),
    failWin: {
      get: (win) => get('SELECT failures FROM account_fail_window WHERE window = ?', win)?.failures,
    },
    accounts: table('accounts', (row) => row.id),
    drawers: table('account_drawers', (row) => `${row.account_id}:${row.drawer_id}`),
    drawerHistory: table('account_drawer_history', (row) => row.id),
  };
}
