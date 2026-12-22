// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Servidor de contas em memória usado pelos testes. */

import { vi } from 'vitest';

export function makeRelayBackend() {
  const accounts = new Map<string, { id: string; recovery_id: string; token: string; recovery_token: string; envelope: string; version: number }>();
  const drawers = new Map<string, { bytes: Uint8Array; version: number; logical_clock: number; updated_at: number }>();
  const history: { id: number; account_id: string; drawer_id: string; blob: Uint8Array; version: number; logical_clock: number; replaced_at: number; expires_at: number; bytes: number }[] = [];
  let histId = 1;
  /** `lenient` imita o servidor ainda não republicado (relógio maior passava com base velha). */
  const faults = { lenient: false, drawerGet: new Set<string>(), drawerPut: new Set<string>(), drawerDelete: new Set<string>() };
  const down = () => new Response(JSON.stringify({ error: 'x' }), { status: 500 });

  const authOf = (h: HeadersInit | undefined): string => {
    const rec = h as Record<string, string> | undefined;
    return (rec?.Authorization || rec?.authorization || '').replace(/^Bearer\s+/i, '').trim();
  };

  const fetchMock = vi.fn(async (urlStr: string, init?: RequestInit): Promise<Response> => {
    const u = new URL(urlStr);
    const method = (init?.method || 'GET').toUpperCase();
    const tok = authOf(init?.headers);
    const m = /^\/backup\/([^/]+)(?:\/([^/]+)(?:\/(history)(?:\/(\d+))?)?)?$/.exec(u.pathname);
    if (!m) return new Response('not found', { status: 404 });
    const [, id1, id2, isHist, histItem] = m;

    if (id2 === 'rotate' && method === 'POST') {
      const body = JSON.parse(String(init?.body || '{}')) as {
        new_id: string;
        new_token: string;
        new_recovery_id?: string;
        new_recovery_token?: string;
        envelope: string;
        expected_version?: number;
      };
      const found = [...accounts.values()].find((a) => (a.id === id1 && a.token === tok) || (a.recovery_id === id1 && a.recovery_token === tok));
      if (!found) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
      if (body.expected_version && body.expected_version !== found.version) return new Response(JSON.stringify({ error: 'conflict' }), { status: 409 });
      const oldId = found.id;
      accounts.delete(oldId);
      found.id = body.new_id;
      found.token = body.new_token;
      if (body.new_recovery_id && body.new_recovery_token) {
        found.recovery_id = body.new_recovery_id;
        found.recovery_token = body.new_recovery_token;
      }
      found.envelope = body.envelope;
      found.version += 1;
      accounts.set(found.id, found);
      for (const [k, v] of [...drawers.entries()]) {
        if (k.startsWith(`${oldId}:`)) {
          drawers.delete(k);
          drawers.set(`${found.id}:${k.split(':')[1]}`, v);
        }
      }
      for (const h of history) if (h.account_id === oldId) h.account_id = found.id;
      return new Response(JSON.stringify({ ok: true, id: found.id, version: found.version }), { status: 200 });
    }

    if (!id2) {
      const a = accounts.get(id1) || [...accounts.values()].find((x) => x.recovery_id === id1 && x.recovery_token === tok);
      if (method === 'GET') {
        if (!a || (a.token !== tok && a.recovery_token !== tok)) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        const ds = [...drawers.entries()]
          .filter(([k]) => k.startsWith(`${a.id}:`))
          .map(([k, v]) => ({ drawer_id: k.split(':')[1], version: v.version, logical_clock: v.logical_clock, updated_at: v.updated_at }));
        return new Response(JSON.stringify({ envelope: a.envelope, version: a.version, updated_at: 1000, expires_at: 9999999, drawers: ds }), { status: 200 });
      }
      if (method === 'PUT') {
        const body = JSON.parse(String(init?.body || '{}')) as { envelope: string; recovery_id?: string; recovery_token?: string };
        const existing = accounts.get(id1);
        if (!existing) {
          accounts.set(id1, { id: id1, recovery_id: body.recovery_id || '', token: tok, recovery_token: body.recovery_token || '', envelope: body.envelope, version: 1 });
          return new Response(JSON.stringify({ ok: true, version: 1, updated_at: 1000 }), { status: 200 });
        }
        if (existing.token !== tok) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        const expected = (body as { expected_version?: number }).expected_version;
        if (expected && expected !== existing.version) return new Response(JSON.stringify({ error: 'conflict' }), { status: 409 });
        existing.envelope = body.envelope;
        existing.version += 1;
        return new Response(JSON.stringify({ ok: true, version: existing.version, updated_at: 1001 }), { status: 200 });
      }
      if (method === 'DELETE') {
        if (!a || a.token !== tok) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        accounts.delete(a.id);
        for (const k of [...drawers.keys()]) if (k.startsWith(`${a.id}:`)) drawers.delete(k);
        return new Response(JSON.stringify({ ok: true }), { status: 200 });
      }
    }

    const acct = accounts.get(id1);
    if (!acct || acct.token !== tok) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });

    if (isHist) {
      if (histItem) {
        const item = history.find((h) => h.account_id === id1 && h.drawer_id === id2 && h.id === Number(histItem));
        if (!item) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
        return new Response(item.blob as unknown as BodyInit, { status: 200 });
      }
      const items = history.filter((h) => h.account_id === id1 && h.drawer_id === id2);
      return new Response(JSON.stringify({ items }), { status: 200 });
    }

    const dk = `${id1}:${id2}`;
    if (method === 'GET') {
      if (faults.drawerGet.has(id2)) return down();
      const d = drawers.get(dk);
      if (!d) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
      return new Response(d.bytes as unknown as BodyInit, {
        status: 200,
        headers: { 'X-Drawer-Version': String(d.version), 'X-Drawer-Clock': String(d.logical_clock), 'X-Drawer-Updated': String(d.updated_at) },
      });
    }
    if (method === 'PUT') {
      if (faults.drawerPut.has(id2)) return down();
      const cur = drawers.get(dk);
      const h = init?.headers as Record<string, string>;
      const clock = Number(h['X-Logical-Clock'] || 1);
      const base = Number(h['X-Base-Version'] || 0);
      // Mesma regra do servidor: a base tem de ser a versão atual (0 = não existe), qualquer que seja o relógio.
      const stale = base !== (cur ? cur.version : 0);
      if (stale && (!faults.lenient || (cur && clock <= cur.logical_clock))) {
        return new Response(JSON.stringify({ error: 'conflict', server_version: cur?.version || 0, server_clock: cur?.logical_clock || 0 }), { status: 409 });
      }
      if (cur) {
        history.push({ id: histId++, account_id: id1, drawer_id: id2, blob: cur.bytes, version: cur.version, logical_clock: cur.logical_clock, replaced_at: 1004, expires_at: 9999999, bytes: cur.bytes.byteLength });
      }
      const nextVer = cur ? cur.version + 1 : 1;
      const nextClock = cur ? Math.max(cur.logical_clock + 1, clock) : Math.max(1, clock);
      drawers.set(dk, { bytes: new Uint8Array(init?.body as Uint8Array), version: nextVer, logical_clock: nextClock, updated_at: 1005 });
      return new Response(JSON.stringify({ ok: true, version: nextVer, logical_clock: nextClock, updated_at: 1005 }), { status: 200 });
    }
    if (method === 'DELETE') {
      if (faults.drawerDelete.has(id2)) return down();
      drawers.delete(dk);
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    }
    return new Response(JSON.stringify({ error: 'bad' }), { status: 400 });
  });

  return { fetchMock, accounts, drawers, history, faults };
}

