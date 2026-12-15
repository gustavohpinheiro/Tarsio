// Only the TMDb queries used by the clients are exposed here.
const MAX_BODY = 1024 * 1024;
const GLOBAL_PER_MINUTE = 600;
const languages = new Set(['pt-BR', 'pt-PT', 'en-US', 'en-GB', 'es-ES', 'es-MX', 'fr-FR', 'de-DE', 'it-IT']);
const paths = /^\/(?:configuration|search\/(?:movie|tv|multi)|(?:movie|tv)\/[1-9]\d{0,9}(?:\/(?:credits|external_ids))?|tv\/[1-9]\d{0,9}\/season\/(?:0|[1-9]\d{0,3})(?:\/episode\/[1-9]\d{0,3})?|person\/[1-9]\d{0,9}(?:\/combined_credits)?)$/;

function canonical(url) {
  const path = url.pathname.slice('/tmdb'.length);
  if (!paths.test(path)) return null;
  const search = path.startsWith('/search/');
  const allowed = new Set(search ? ['query', 'language', 'include_adult', 'page', 'year', 'first_air_date_year'] : ['language', 'append_to_response', 'include_image_language', 'include_video_language']);
  const entries = [...url.searchParams.entries()];
  if (new Set(entries.map(([k]) => k)).size !== entries.length) return null;
  for (const [k, v] of entries) {
    if (!allowed.has(k)) return null;
    if (k === 'query' && (!v.trim() || v.length > 200 || /[\x00-\x1f]/.test(v))) return null;
    if (k === 'language' && !languages.has(v)) return null;
    if (k === 'include_adult' && v !== 'false') return null;
    if (k === 'page' && v !== '1') return null;
    if ((k === 'year' || k === 'first_air_date_year') && !/^(?:18|19|20|21)\d{2}$/.test(v)) return null;
    if (k === 'append_to_response' && !['external_ids', 'images,external_ids', 'credits,videos,external_ids'].includes(v)) return null;
    if ((k === 'include_image_language' || k === 'include_video_language') && v !== 'pt,en,null') return null;
  }
  if (search && !url.searchParams.has('query')) return null;
  entries.sort(([a], [b]) => a.localeCompare(b));
  const params = new URLSearchParams(entries);
  return path + (entries.length ? '?' + params.toString() : '');
}

function reply(body, status, origin, age = 0) {
  const headers = { 'Content-Type': 'application/json; charset=utf-8', 'X-Content-Type-Options': 'nosniff', 'Cache-Control': age ? `public, max-age=${age}` : 'no-store', 'Vary': 'Origin' };
  if (origin === 'null') headers['Access-Control-Allow-Origin'] = 'null';
  return new Response(body, { status, headers });
}

export async function tmdb(request, env) {
  const url = new URL(request.url), origin = request.headers.get('Origin');
  if (origin && origin !== 'null' && origin !== url.origin) return reply('{"error":"forbidden"}', 403, origin);
  if (request.method !== 'GET') return reply('{"error":"method not allowed"}', 405, origin);
  const query = canonical(url);
  if (!query) return reply('{"error":"invalid query"}', 400, origin);
  const key = (env.TMDB_API_KEY || '').trim();
  if (!key) return reply('{"error":"TMDb unavailable"}', 503, origin);
  try {
    const ip = request.headers.get('CF-Connecting-IP') || 'unknown';
    if (!(await env.TMDB_LIMIT.limit({ key: ip })).success) return reply('{"error":"rate limit"}', 429, origin);
    const now = Math.floor(Date.now() / 1000);
    const cached = await env.TMDB_DB.prepare('SELECT body, status, expires FROM tmdb_cache WHERE cache_key = ? AND expires > ?').bind(query, now).first();
    if (cached) return reply(cached.body, cached.status, origin, Math.max(0, cached.expires - now));
    const minute = Math.floor(now / 60);
    const rate = await env.TMDB_DB.prepare('INSERT INTO tmdb_rate (id, minute, count) VALUES (1, ?, 1) ON CONFLICT(id) DO UPDATE SET count = CASE WHEN minute = excluded.minute THEN count + 1 ELSE 1 END, minute = excluded.minute RETURNING count').bind(minute).first();
    if (!rate || rate.count > GLOBAL_PER_MINUTE) return reply('{"error":"rate limit"}', 429, origin);
    const target = new URL('https://api.themoviedb.org/3' + query);
    const headers = { Accept: 'application/json' };
    if (key.startsWith('eyJ')) headers.Authorization = 'Bearer ' + key;
    else target.searchParams.set('api_key', key);
    const upstream = await fetch(target.toString(), { headers, redirect: 'error' });
    if (Number(upstream.headers.get('Content-Length')) > MAX_BODY) return reply('{"error":"response too large"}', 502, origin);
    if (upstream.status !== 200 && upstream.status !== 404) return reply('{"error":"TMDb unavailable"}', upstream.status === 429 ? 429 : 502, origin);
    const reader = upstream.body?.getReader();
    let size = 0, parts = [];
    if (reader) for (;;) { const { done, value } = await reader.read(); if (done) break; size += value.byteLength; if (size > MAX_BODY) { await reader.cancel(); return reply('{"error":"response too large"}', 502, origin); } parts.push(value); }
    const bytes = new Uint8Array(size); let offset = 0;
    for (const part of parts) { bytes.set(part, offset); offset += part.length; }
    const body = new TextDecoder().decode(bytes);
    if (body.includes(key)) return reply('{"error":"invalid response"}', 502, origin);
    try { JSON.parse(body); } catch { return reply('{"error":"invalid response"}', 502, origin); }
    const ttl = upstream.status === 404 ? 86400 : query.startsWith('/search/') ? 604800 : 2592000;
    await env.TMDB_DB.prepare('INSERT OR REPLACE INTO tmdb_cache (cache_key, body, status, expires) VALUES (?, ?, ?, ?)').bind(query, body, upstream.status, now + ttl).run();
    return reply(body, upstream.status, origin, ttl);
  } catch { return reply('{"error":"TMDb unavailable"}', 503, origin); }
}
