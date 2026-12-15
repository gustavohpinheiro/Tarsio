import { afterEach, describe, expect, it, vi } from 'vitest';
import { tmdb, canonical, ipKey, cleanup } from '../src/tmdb.js';

function setup() {
  const cache = new Map(); let count = 0;
  const env = { TMDB_API_KEY: 'fake-secret', TMDB_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_SCAN_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_UNKNOWN_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_CACHE_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_UNKNOWN_CACHE_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_DB: { prepare(sql) { return { bind(...args) { return { async first() { if (sql.startsWith('SELECT')) return cache.get(args[0]); return { count: ++count }; }, async run() { if (sql.startsWith('INSERT OR IGNORE')) cache.set(args[0], { body: args[1], status: args[2], expires: args[3] }); } }; } }; } } };
  const fetch = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{"id":42}', { status: 200 }));
  return { env, fetch, cache };
}
const request = path => new Request('https://relay.invalid/tmdb' + path, { headers: { Origin: 'null', 'CF-Connecting-IP': '127.0.0.1' } });
afterEach(() => vi.restoreAllMocks());
describe('TMDb proxy', () => {
  it('normalizes client languages and rejects arbitrary parameters', () => {
    expect(canonical(new URL('https://relay.invalid/tmdb/movie/42?language=en&append_to_response=credits,videos,external_ids&include_video_language=pt,en,null'))).toContain('language=en-US');
    expect(canonical(new URL('https://relay.invalid/tmdb/tv/42/season/1?language=es'))).toContain('language=es-ES');
    expect(canonical(new URL('https://relay.invalid/tmdb/person/2/combined_credits?language=pt'))).toContain('language=pt-BR');
    expect(canonical(new URL('https://relay.invalid/tmdb/movie/2?append_to_response=account_states'))).toBeNull();
    expect(canonical(new URL('https://relay.invalid/tmdb/movie/2?include_video_language=evil'))).toBeNull();
    expect(ipKey('::ffff:192.0.2.1')).toBe('192.0.2.1');
    expect(ipKey('::ffff:c000:0201')).toBe('192.0.2.1');
    expect(ipKey('0000:0000:0000:0000:0000:ffff:192.0.2.1')).toBe('192.0.2.1');
    expect(ipKey('2001:db8::1')).toBe(ipKey('2001:db8::ffff'));
    expect(ipKey('2001:db8:0:1::1')).not.toBe(ipKey('2001:db8::1'));
  });
  it('does not consume per-IP quota for a cache hit', async () => {
    const { env } = setup();
    expect((await tmdb(request('/movie/1'), env)).status).toBe(200);
    env.TMDB_LIMIT.limit.mockResolvedValue({ success: false });
    expect((await tmdb(request('/movie/1'), env)).status).toBe(200);
    expect(env.TMDB_LIMIT.limit).toHaveBeenCalledTimes(1);
    expect(env.TMDB_CACHE_LIMIT.limit).toHaveBeenCalledTimes(1);
    env.TMDB_CACHE_LIMIT.limit.mockResolvedValue({ success: false });
    expect((await tmdb(request('/movie/1'), env)).status).toBe(429);
  });
  it('probes upstream even when configuration is cached', async () => {
    const { env, fetch } = setup();
    expect((await tmdb(request('/configuration'), env)).status).toBe(200);
    fetch.mockResolvedValueOnce(new Response('{}', { status: 503 }));
    expect((await tmdb(request('/configuration?tarsio_probe=1'), env)).status).toBe(502);
    expect((await tmdb(request('/movie/1?tarsio_probe=1'), env)).status).toBe(400);
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it('allows a follower to retry if the leader fails', async () => {
    const { env, fetch } = setup(); let rejectLeader;
    fetch.mockImplementationOnce(() => new Promise((_, reject) => { rejectLeader = reject; }));
    const leader = tmdb(request('/movie/999'), env);
    await vi.waitFor(() => expect(rejectLeader).toBeTypeOf('function'));
    const follower = tmdb(request('/movie/999'), env);
    await vi.waitFor(() => expect(env.TMDB_LIMIT.limit).toHaveBeenCalledTimes(2));
    rejectLeader(new Error('cancelled'));
    expect((await leader).status).toBe(503);
    expect((await follower).status).toBe(200);
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it('allows a follower to retry after the leader times out', async () => {
    vi.useFakeTimers();
    try {
      const { env, fetch } = setup(); let rejectLeader;
      fetch.mockImplementationOnce(() => new Promise((_, reject) => { rejectLeader = reject; }));
      const leader = tmdb(request('/movie/998'), env);
      for (let i = 0; i < 20 && !rejectLeader; i++) await Promise.resolve();
      expect(rejectLeader).toBeTypeOf('function');
      const follower = tmdb(request('/movie/998'), env);
      for (let i = 0; i < 20 && env.TMDB_LIMIT.limit.mock.calls.length < 2; i++) await Promise.resolve();
      await vi.advanceTimersByTimeAsync(13000);
      expect((await follower).status).toBe(200);
      rejectLeader(new Error('cancelled'));
      expect((await leader).status).toBe(503);
      expect(fetch).toHaveBeenCalledTimes(2);
    } finally { vi.useRealTimers(); }
  });
  it('uses a conservative limiter when the connecting IP is missing', async () => {
    const { env } = setup(); env.TMDB_UNKNOWN_LIMIT.limit.mockResolvedValue({ success: false });
    expect((await tmdb(new Request('https://relay.invalid/tmdb/movie/1'), env)).status).toBe(429);
    expect(env.TMDB_UNKNOWN_LIMIT.limit).toHaveBeenCalledTimes(1);
  });
  it('routes scans to an independent budget', async () => {
    const { env } = setup(); env.TMDB_SCAN_LIMIT.limit.mockResolvedValue({ success: false });
    expect((await tmdb(request('/movie/1?tarsio_class=scan'), env)).status).toBe(429);
    expect((await tmdb(request('/movie/1'), env)).status).toBe(200);
  });
  it('does not share a saturated scan budget with simultaneous details', async () => {
    const { env } = setup(); const old = env.TMDB_DB.prepare;
    env.TMDB_DB.prepare = sql => sql.startsWith('INSERT INTO tmdb_rate')
      ? { bind: () => ({ first: async () => ({ count: 201 }) }) } : old(sql);
    const [scan, detail] = await Promise.all([tmdb(request('/movie/1?tarsio_class=scan'), env), tmdb(request('/movie/1'), env)]);
    expect(scan.status).toBe(429); expect(detail.status).toBe(200);
  });
  it('keeps the scan and interactive global budgets independent', async () => {
    const { env, fetch } = setup(); const old = env.TMDB_DB.prepare;
    env.TMDB_DB.prepare = sql => sql.startsWith('INSERT INTO tmdb_rate')
      ? { bind: () => ({ first: async () => ({ count: 201 }) }) } : old(sql);
    expect((await tmdb(request('/movie/1?tarsio_class=scan'), env)).status).toBe(429);
    expect((await tmdb(request('/movie/1'), env)).status).toBe(200);
    expect(fetch).toHaveBeenCalledTimes(1);
  });
  it('returns upstream data when cache insertion fails or reaches its quota', async () => {
    const { env } = setup(); const old = env.TMDB_DB.prepare;
    env.TMDB_DB.prepare = sql => sql.startsWith('INSERT OR IGNORE INTO tmdb_cache')
      ? { bind: () => ({ run: async () => { throw new Error('quota'); } }) } : old(sql);
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    const response = await tmdb(request('/movie/1'), env);
    expect(response.status).toBe(200);
    expect(await response.text()).toBe('{"id":42}');
    expect(log).toHaveBeenCalledWith('TMDB_CACHE_WRITE');
  });
  it('schedules expiration cleanup', async () => {
    const { env } = setup(); const prepare = vi.spyOn(env.TMDB_DB, 'prepare');
    await cleanup(env); expect(prepare.mock.calls[0][0]).toContain('expires < ?');
  });
  it('permits only known paths and parameters', async () => {
    const { env, fetch } = setup();
    for (const path of ['/account/1', '/movie/abc', '/movie/1?api_key=x', '/search/movie?query=', '/movie/1?language=xx', '/movie/1?language=pt-BR&language=en-US']) expect((await tmdb(request(path), env)).status).toBe(400);
    expect(fetch).not.toHaveBeenCalled();
  });
  it('rejects forbidden origins, methods, unsafe paths and malformed responses', async () => {
    const { env, fetch } = setup();
    expect((await tmdb(new Request('https://relay.invalid/tmdb/movie/1', { headers: { Origin: 'https://evil.invalid' } }), env)).status).toBe(403);
    expect((await tmdb(new Request('https://relay.invalid/tmdb/movie/1', { method: 'POST' }), env)).status).toBe(405);
    expect(canonical(new URL('https://relay.invalid/tmdb/movie/%2e%2e/account'))).toBeNull();
    fetch.mockResolvedValueOnce(new Response('not json', { status: 200 }));
    expect((await tmdb(request('/movie/1'), env)).status).toBe(502);
  });
  it('limits response sizes both by header and streamed bytes', async () => {
    const { env, fetch } = setup();
    fetch.mockResolvedValueOnce(new Response('{}', { headers: { 'Content-Length': '1048577' } }));
    expect((await tmdb(request('/movie/1'), env)).status).toBe(502);
    fetch.mockResolvedValueOnce(new Response(new Uint8Array(1048577)));
    expect((await tmdb(request('/movie/2'), env)).status).toBe(502);
  });
  it('uses a redirect mode accepted by Workers and refuses upstream redirects', async () => {
    const { env, fetch } = setup();
    await tmdb(request('/movie/1'), env);
    expect(fetch.mock.calls[0][1].redirect).toBe('manual');
    fetch.mockResolvedValueOnce(new Response(null, { status: 302, headers: { Location: 'https://example.invalid/' } }));
    const res = await tmdb(request('/movie/2'), env);
    expect(res.status).toBe(502);
  });
  it('sends v3 keys only to the fixed upstream host', async () => {
    const { env, fetch } = setup();
    await tmdb(request('/movie/1'), env);
    const target = new URL(fetch.mock.calls[0][0]);
    expect(target.host).toBe('api.themoviedb.org');
    expect(target.searchParams.get('api_key')).toBe('fake-secret');
  });
  it('caches canonical queries and does not expose the key', async () => {
    const { env, fetch } = setup();
    const a = await tmdb(request('/search/movie?query=Teste&language=pt-BR'), env);
    const b = await tmdb(request('/search/movie?language=pt-BR&query=Teste'), env);
    expect(a.status).toBe(200); expect(b.status).toBe(200); expect(await b.text()).not.toContain('fake-secret'); expect(fetch).toHaveBeenCalledTimes(1);
    expect(a.headers.get('Access-Control-Allow-Origin')).toBe('null');
  });
  it('caches 404 but not upstream errors', async () => {
    const { env, fetch } = setup();
    fetch.mockResolvedValueOnce(new Response('{}', { status: 404 })).mockResolvedValue(new Response('{}', { status: 429 }));
    expect((await tmdb(request('/movie/1'), env)).status).toBe(404);
    expect((await tmdb(request('/movie/1'), env)).status).toBe(404);
    expect((await tmdb(request('/movie/2'), env)).status).toBe(429);
    expect((await tmdb(request('/movie/2'), env)).status).toBe(429);
    expect(fetch).toHaveBeenCalledTimes(3);
  });
  it('does not expose the secret in upstream failures, bodies, or logs', async () => {
    const { env, fetch } = setup();
    const log = vi.spyOn(console, 'log'); const error = vi.spyOn(console, 'error');
    fetch.mockResolvedValueOnce(new Response('{"message":"fake-secret"}', { status: 401 }))
      .mockResolvedValueOnce(new Response('{"message":"fake-secret"}', { status: 200 }));
    for (const path of ['/movie/1', '/movie/2']) {
      const result = await tmdb(request(path), env);
      expect(await result.text()).not.toContain('fake-secret');
    }
    expect(JSON.stringify(log.mock.calls)).not.toContain('fake-secret');
    expect(JSON.stringify(error.mock.calls)).not.toContain('fake-secret');
  });
  it('enforces the global limit before requesting TMDb', async () => {
    const { env, fetch } = setup(); const original = env.TMDB_DB.prepare;
    env.TMDB_DB.prepare = sql => sql.startsWith('INSERT INTO tmdb_rate')
      ? { bind: () => ({ first: async () => ({ count: 601 }) }) } : original(sql);
    expect((await tmdb(request('/movie/1'), env)).status).toBe(429);
    expect(fetch).not.toHaveBeenCalled();
  });
  it('coalesces simultaneous requests for the same canonical query', async () => {
    const { env, fetch } = setup();
    const prepare = vi.spyOn(env.TMDB_DB, 'prepare');
    let finish; fetch.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
    const a = tmdb(request('/movie/1?language=en'), env);
    const b = tmdb(request('/movie/1?language=en-US'), env);
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    finish(new Response('{"id":1}', { status: 200 }));
    expect((await a).status).toBe(200); expect((await b).status).toBe(200);
    expect(prepare.mock.calls.filter(([sql]) => sql.startsWith('INSERT INTO tmdb_rate'))).toHaveLength(1);
  });
  it('uses bearer authorization for v4 without adding the token to the URL', async () => {
    const { env, fetch } = setup(); env.TMDB_API_KEY = 'eyJfake-token';
    expect((await tmdb(request('/movie/1'), env)).status).toBe(200);
    expect(fetch.mock.calls[0][0]).not.toContain(env.TMDB_API_KEY);
    expect(fetch.mock.calls[0][1].headers.Authorization).toBe('Bearer ' + env.TMDB_API_KEY);
  });
  it('fails closed without a secret or when limited', async () => {
    const { env, fetch } = setup(); env.TMDB_API_KEY = '';
    expect((await tmdb(request('/movie/1'), env)).status).toBe(503);
    env.TMDB_API_KEY = 'fake-secret'; env.TMDB_LIMIT.limit.mockResolvedValue({ success: false });
    expect((await tmdb(request('/movie/1'), env)).status).toBe(429); expect(fetch).not.toHaveBeenCalled();
  });
});
