import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRequire } from 'node:module';
import {
  broadcastSourceToTvs,
  buildOwnDataExport,
  changePanelPassword,
  createAccountFromPanel,
  deleteAccountFromPanel,
  fetchDrawerHistory,
  recoverPanelAccount,
  refreshAllDrawers,
  removeTvDevice,
  restoreDrawerHistoryVersion,
  rotateRecoveryCodePanel,
  saveDrawerPayload,
  signInPanel,
  transferBetweenTvs,
  type WasmCore,
} from '../src/api';
import { setLang, t } from '../src/i18n';

const { Engine: WasmEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');

function makeWasm(): WasmCore {
  return new WasmEngine() as unknown as WasmCore;
}

function makeRelayBackend() {
  const accounts = new Map<string, { id: string; recovery_id: string; token: string; recovery_token: string; envelope: string; version: number }>();
  const drawers = new Map<string, { bytes: Uint8Array; version: number; logical_clock: number; updated_at: number }>();
  const history: { id: number; account_id: string; drawer_id: string; blob: Uint8Array; version: number; logical_clock: number; replaced_at: number; expires_at: number; bytes: number }[] = [];
  let histId = 1;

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
      };
      const found = [...accounts.values()].find((a) => (a.id === id1 && a.token === tok) || (a.recovery_id === id1 && a.recovery_token === tok));
      if (!found) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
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
      const d = drawers.get(dk);
      if (!d) return new Response(JSON.stringify({ error: 'not found' }), { status: 404 });
      return new Response(d.bytes as unknown as BodyInit, {
        status: 200,
        headers: { 'X-Drawer-Version': String(d.version), 'X-Drawer-Clock': String(d.logical_clock), 'X-Drawer-Updated': String(d.updated_at) },
      });
    }
    if (method === 'PUT') {
      const cur = drawers.get(dk);
      if (cur) {
        history.push({ id: histId++, account_id: id1, drawer_id: id2, blob: cur.bytes, version: cur.version, logical_clock: cur.logical_clock, replaced_at: 1004, expires_at: 9999999, bytes: cur.bytes.byteLength });
      }
      const h = init?.headers as Record<string, string>;
      const clock = Number(h['X-Logical-Clock'] || 1);
      const nextVer = cur ? cur.version + 1 : 1;
      drawers.set(dk, { bytes: new Uint8Array(init?.body as Uint8Array), version: nextVer, logical_clock: clock, updated_at: 1005 });
      return new Response(JSON.stringify({ ok: true, version: nextVer, logical_clock: clock, updated_at: 1005 }), { status: 200 });
    }
    if (method === 'DELETE') {
      drawers.delete(dk);
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    }
    return new Response(JSON.stringify({ error: 'bad' }), { status: 400 });
  });

  return { fetchMock, accounts, drawers, history };
}

afterEach(() => vi.unstubAllGlobals());

describe('Painel estático (wasm + fluxos)', () => {
  it('supports pt, en, es translations and exact LGPD copy', () => {
    setLang('pt');
    expect(t('lgpd.title')).toBe('Por que o servidor não guarda senhas nem dados legíveis');
    expect(t('lgpd.body')).toContain('180 dias');
    setLang('en');
    expect(t('lgpd.title')).toBe('Why the server never stores passwords or readable data');
    setLang('es');
    expect(t('lgpd.title')).toBe('Por qué el servidor no guarda contraseñas ni datos legibles');
  });

  it('manages TVs, transfers configs & profile favorites, broadcasts sources, restores 30-day history, removes TV, and deletes account', async () => {
    const srv = makeRelayBackend();
    vi.stubGlobal('fetch', srv.fetchMock);
    const wasm = makeWasm();

    // Cria conta e registra duas TVs ("Sala" e "Quarto") no índice
    const { recoveryCode, session } = await createAccountFromPanel(wasm, 'https://relay.invalid', 'Ana.Paula', 'estrela verde ponte lago');
    expect(recoveryCode.length).toBeGreaterThan(20);

    session.index.devices.push(
      { id: '23456789ABCDEFGH', name: 'Sala', created_at: 100, last_sync_at: 100 },
      { id: '3456789ABCDEFGHJ', name: 'Quarto', created_at: 100, last_sync_at: 100 }
    );
    const nextEnv = wasm.account_seal_index(JSON.stringify(session.envelope), session.dekB64, JSON.stringify(session.index));
    await fetch('https://relay.invalid/backup/' + session.accountId, {
      method: 'PUT',
      headers: { Authorization: `Bearer ${session.writeToken}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ envelope: nextEnv }),
    });
    session.envelope = JSON.parse(nextEnv);

    // Salva gaveta da Sala com fonte e favoritos do perfil "Kids"
    await saveDrawerPayload(wasm, session, '23456789ABCDEFGH', {
      v: 1,
      device_id: '23456789ABCDEFGH',
      device_name: 'Sala',
      logical_clock: 1,
      updated_at: 100,
      config: {
        version: 1,
        sources: [{ id: 's1', name: 'Canais HD', kind: 'm3u_url', url: 'https://tv.invalid/list.m3u', secret_required: false }],
        preferences: {},
      },
      profiles: [{ id: 'k', name: 'Kids', child: true, favorites: [{ source_id: 's1', kind: 'live', id: 'c1', name: 'Desenhos' }] }],
    });

    // Entra de novo em sessão limpa para testar carregamento completo das gavetas
    const signed = await signInPanel(wasm, 'https://relay.invalid', 'ana.paula', 'estrela verde ponte lago');
    expect(Object.keys(signed.drawers)).toHaveLength(2);
    expect(signed.drawers['23456789ABCDEFGH'].payload?.config.sources[0].name).toBe('Canais HD');

    // Transfere apenas favoritos do perfil "Kids" da Sala para o Quarto
    const transferred = await transferBetweenTvs(wasm, signed, '3456789ABCDEFGHJ', '23456789ABCDEFGH', {
      mode: 'profile_favorites',
      profile_name: 'Kids',
    });
    expect(transferred.payload?.profiles[0].favorites).toHaveLength(1);
    expect(transferred.payload?.config.sources).toHaveLength(0);

    // Manda uma nova lista para as duas TVs ao mesmo tempo
    const sentCount = await broadcastSourceToTvs(
      wasm,
      signed,
      { id: 's2', name: 'Filmes', kind: 'xtream', url: 'http://vod.invalid', username: 'u', secret_required: false, secret: 'p' },
      ['23456789ABCDEFGH', '3456789ABCDEFGHJ']
    );
    expect(sentCount).toBe(2);
    expect(signed.drawers['23456789ABCDEFGH'].payload?.config.sources).toHaveLength(2);
    expect(signed.drawers['3456789ABCDEFGHJ'].payload?.config.sources).toHaveLength(1);

    // Histórico de 30 dias na Sala permite restaurar versão anterior (antes do broadcast)
    const hist = await fetchDrawerHistory(signed, '23456789ABCDEFGH');
    expect(hist.length).toBe(1);
    const restored = await restoreDrawerHistoryVersion(wasm, signed, '23456789ABCDEFGH', hist[0].id);
    expect(restored.payload?.config.sources).toHaveLength(1);

    // Exportar próprios dados em JSON
    const exported = JSON.parse(buildOwnDataExport(signed)) as { username: string; devices: unknown[]; drawers: Record<string, unknown> };
    expect(exported.username).toBe('ana.paula');
    expect(exported.devices).toHaveLength(2);

    // Troca senha sem perder dados
    await changePanelPassword(wasm, signed, 'montanha vento livro rio');
    await expect(signInPanel(wasm, 'https://relay.invalid', 'ana.paula', 'estrela verde ponte lago')).rejects.toThrow();

    // Remove Quarto
    await removeTvDevice(wasm, signed, '3456789ABCDEFGHJ');
    expect(signed.index.devices).toHaveLength(1);

    // Recuperação pelo código funciona mesmo após troca de senha
    const recovered = await recoverPanelAccount(wasm, 'https://relay.invalid', recoveryCode, 'ana.paula', 'nova frase quatro palavras');
    expect(recovered.index.devices).toHaveLength(1);

    // Apagar todos os dados da conta
    await deleteAccountFromPanel(recovered);
    expect(srv.accounts.size).toBe(0);
    expect(srv.drawers.size).toBe(0);
  });

  it('rejects weak passwords, wrong credentials/codes, 409, 429, 507, timeouts, rollbacks, and rotates recovery code', async () => {
    const srv = makeRelayBackend();
    vi.stubGlobal('fetch', srv.fetchMock);
    const wasm = makeWasm();

    // Senhas previsíveis ou fracas são recusadas no núcleo WASM
    expect(JSON.parse(wasm.account_password_strength('abcabcabcabc', 'ana')).accepted).toBe(false);
    expect(JSON.parse(wasm.account_password_strength('Flamengo2024', 'ana')).accepted).toBe(false);
    expect(JSON.parse(wasm.account_password_strength('qwertyuiopasdf', 'ana')).accepted).toBe(false);
    await expect(createAccountFromPanel(wasm, 'https://relay.invalid', 'ana', 'abcabcabcabc')).rejects.toThrow();

    const { recoveryCode, session } = await createAccountFromPanel(wasm, 'https://relay.invalid', 'Bruno.Dias', 'monte rio azul vento');

    // Senha errada e código de recuperação errado
    await expect(signInPanel(wasm, 'https://relay.invalid', 'bruno.dias', 'senha errada qualquer um')).rejects.toThrow('auth.invalid_cred');
    await expect(recoverPanelAccount(wasm, 'https://relay.invalid', 'AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-GGGG', 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow();

    // Rotação do código de recuperação invalida o antigo e valida o novo
    const rot = await rotateRecoveryCodePanel(wasm, session);
    expect(rot.recoveryCode).not.toBe(recoveryCode);
    await expect(recoverPanelAccount(wasm, 'https://relay.invalid', recoveryCode, 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow('auth.invalid_cred');
    const recOk = await recoverPanelAccount(wasm, 'https://relay.invalid', rot.recoveryCode, 'bruno.dias', 'nova frase forte quatro');

    // Proteção contra rollback de logical_clock no painel
    recOk.index.devices.push({ id: '23456789ABCDEFGH', name: 'Sala', created_at: 100, last_sync_at: 100 });
    const nextEnv = wasm.account_seal_index(JSON.stringify(recOk.envelope), recOk.dekB64, JSON.stringify(recOk.index));
    await fetch('https://relay.invalid/backup/' + recOk.accountId, {
      method: 'PUT',
      headers: { Authorization: `Bearer ${recOk.writeToken}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ envelope: nextEnv }),
    });
    recOk.envelope = JSON.parse(nextEnv);
    await saveDrawerPayload(wasm, recOk, '23456789ABCDEFGH', {
      v: 1,
      device_id: '23456789ABCDEFGH',
      device_name: 'Sala',
      logical_clock: 10,
      updated_at: 200,
      config: { version: 1, sources: [], preferences: {} },
      profiles: [],
    });
    const curDrawer = srv.drawers.get(`${recOk.accountId}:23456789ABCDEFGH`)!;
    curDrawer.logical_clock = 1;
    await expect(refreshAllDrawers(wasm, recOk)).rejects.toThrow('account.rollback');

    // Erros HTTP específicos: 409, 429, 507 e timeout
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: 'conflict' }), { status: 409 })));
    await expect(signInPanel(wasm, 'https://relay.invalid', 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow('account.conflict');

    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: 'rate' }), { status: 429 })));
    await expect(signInPanel(wasm, 'https://relay.invalid', 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow('auth.rate_limit');

    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: 'full' }), { status: 507 })));
    await expect(signInPanel(wasm, 'https://relay.invalid', 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow('account.too_large');

    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        const err = new Error('The operation was aborted');
        err.name = 'AbortError';
        throw err;
      })
    );
    await expect(signInPanel(wasm, 'https://relay.invalid', 'bruno.dias', 'nova frase forte quatro')).rejects.toThrow('account.timeout');
  });
});
