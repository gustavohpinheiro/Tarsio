import { afterEach, describe, expect, it, vi } from 'vitest';
import { tmdb } from '../src/tmdb.js';

function setup() {
  const cache = new Map(); let count = 0;
  const env = { TMDB_API_KEY: 'fake-secret', TMDB_LIMIT: { limit: vi.fn(async () => ({ success: true })) }, TMDB_DB: { prepare(sql) { return { bind(...args) { return { async first() { if (sql.startsWith('SELECT')) return cache.get(args[0]); return { count: ++count }; }, async run() { cache.set(args[0], { body: args[1], status: args[2], expires: args[3] }); } }; } }; } } };
  const fetch = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('{"id":42}', { status: 200 }));
  return { env, fetch, cache };
}
const request = path => new Request('https://relay.invalid/tmdb' + path, { headers: { Origin: 'null', 'CF-Connecting-IP': '127.0.0.1' } });
afterEach(() => vi.restoreAllMocks());
describe('TMDb proxy', () => {
  it('permits only known paths and parameters', async () => {
    const { env, fetch } = setup();
    for (const path of ['/account/1', '/movie/abc', '/movie/1?api_key=x', '/search/movie?query=', '/movie/1?language=xx', '/movie/1?language=pt-BR&language=en-US']) expect((await tmdb(request(path), env)).status).toBe(400);
    expect(fetch).not.toHaveBeenCalled();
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
