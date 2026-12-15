// Only the TMDb queries used by the clients are exposed here.
const MAX_BODY = 1024 * 1024;
const pendingRequests = new Map();
const GLOBAL_PER_MINUTE = { detail: 600, scan: 200 };
const MAX_ROWS = 100000, MAX_BYTES = 100 * 1024 * 1024;
const languages = new Set(['pt-BR', 'pt-PT', 'en-US', 'en-GB', 'es-ES', 'es-MX', 'fr-FR', 'de-DE', 'it-IT']);
const paths = /^\/(?:configuration|search\/(?:movie|tv|multi)|(?:movie|tv)\/[1-9]\d{0,9}(?:\/(?:credits|external_ids))?|tv\/[1-9]\d{0,9}\/season\/(?:0|[1-9]\d{0,3})(?:\/episode\/[1-9]\d{0,3})?|person\/[1-9]\d{0,9}(?:\/combined_credits)?)$/;

export function canonical(url) {
  const path = url.pathname.slice('/tmdb'.length);
  if (!paths.test(path)) return null;
  const search = path.startsWith('/search/');
  const allowed = new Set(search ? ['query', 'language', 'include_adult', 'page', 'year', 'first_air_date_year'] : ['language', 'append_to_response', 'include_image_language', 'include_video_language']);
  const entries = [...url.searchParams.entries()].filter(([k]) => k !== 'tarsio_class' && k !== 'tarsio_probe');
  if (new Set(entries.map(([k]) => k)).size !== entries.length) return null;
  for (const [k, v] of entries) {
    if (!allowed.has(k)) return null;
    if (k === 'query' && (!v.trim() || v.length > 200 || /[\x00-\x1f]/.test(v))) return null;
    if (k === 'language' && !languages.has(v) && !['pt', 'en', 'es'].includes(v)) return null;
    if (k === 'include_adult' && v !== 'false') return null;
    if (k === 'page' && v !== '1') return null;
    if ((k === 'year' || k === 'first_air_date_year') && !/^(?:18|19|20|21)\d{2}$/.test(v)) return null;
    if (k === 'append_to_response' && !['external_ids', 'images,external_ids', 'credits,videos,external_ids'].includes(v)) return null;
    if ((k === 'include_image_language' || k === 'include_video_language') && v !== 'pt,en,null') return null;
  }
  if (search && !url.searchParams.has('query')) return null;
  for (const entry of entries) {
    if (entry[0] === 'language') entry[1] = ({ pt: 'pt-BR', en: 'en-US', es: 'es-ES' })[entry[1]] || entry[1];
    if (entry[0] === 'query') entry[1] = entry[1].trim().replace(/\s+/g, ' ').toLowerCase();
  }
  if (search && !entries.some(([k]) => k === 'include_adult')) entries.push(['include_adult', 'false']);
  entries.sort(([a], [b]) => a.localeCompare(b));
  const params = new URLSearchParams(entries);
  return path + (entries.length ? '?' + params.toString() : '');
}

function reply(body, status, origin, age = 0) {
  const headers = { 'Content-Type': 'application/json; charset=utf-8', 'X-Content-Type-Options': 'nosniff', 'Cache-Control': age ? `public, max-age=${age}` : 'no-store', 'Vary': 'Origin' };
  if (origin === 'null') headers['Access-Control-Allow-Origin'] = 'null';
  return new Response(body, { status, headers });
}

export function ipKey(ip) {
  const mapped = /^::ffff:(\d{1,3}(?:\.\d{1,3}){3})$/i.exec(ip);
  if (mapped && mapped[1].split('.').every(n => Number(n) <= 255)) return mapped[1];
  const hexMapped = /^(?:::ffff:|0:0:0:0:0:ffff:)([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i.exec(ip);
  if (hexMapped) { const a = parseInt(hexMapped[1], 16), b = parseInt(hexMapped[2], 16); return [a >> 8, a & 255, b >> 8, b & 255].join('.'); }
  if (!ip.includes(':')) return ip;
  const dotted = /^(.*:)(\d{1,3}(?:\.\d{1,3}){3})$/.exec(ip);
  if (dotted) {
    const n = dotted[2].split('.').map(Number);
    if (n.some(v => v > 255)) return 'invalid';
    ip = dotted[1] + ((n[0] << 8) | n[1]).toString(16) + ':' + ((n[2] << 8) | n[3]).toString(16);
  }
  const parts = ip.toLowerCase().split('::');
  if (parts.length > 2) return 'invalid';
  const left = parts[0] ? parts[0].split(':') : [];
  const right = parts[1] ? parts[1].split(':') : [];
  if ([...left, ...right].some(p => !/^[0-9a-f]{1,4}$/.test(p))) return 'invalid';
  const missing = 8 - left.length - right.length;
  if (missing < 0 || (parts.length === 1 && missing !== 0) || (parts.length === 2 && missing < 1)) return 'invalid';
  const words = [...left, ...Array(missing).fill('0'), ...right].map(p => parseInt(p, 16));
  if (words.slice(0, 5).every(n => n === 0) && words[5] === 0xffff) return [words[6] >> 8, words[6] & 255, words[7] >> 8, words[7] & 255].join('.');
  return words.slice(0, 4).map(n => n.toString(16)).join(':') + '::/64';
}

export async function cleanup(env) {
  await env.TMDB_DB.prepare('DELETE FROM tmdb_cache WHERE expires < ?').bind(Math.floor(Date.now() / 1000)).run();
}

export async function tmdb(request, env) {
  const url = new URL(request.url), origin = request.headers.get('Origin');
  if (origin && origin !== 'null' && origin !== url.origin) return reply('{"error":"forbidden"}', 403, origin);
  if (request.method !== 'GET') return reply('{"error":"method not allowed"}', 405, origin);
  const classes = url.searchParams.getAll('tarsio_class');
  if (classes.length > 1 || (classes.length && classes[0] !== 'scan')) return reply('{"error":"invalid query"}', 400, origin);
  const kind = classes.length ? 'scan' : 'detail';
  const probes = url.searchParams.getAll('tarsio_probe');
  if (probes.length > 1 || (probes.length && (probes[0] !== '1' || url.pathname !== '/tmdb/configuration'))) return reply('{"error":"invalid query"}', 400, origin);
  const probe = probes.length === 1;
  const query = canonical(url);
  if (!query) return reply('{"error":"invalid query"}', 400, origin);
  const key = (env.TMDB_API_KEY || '').trim();
  if (!key) return reply('{"error":"TMDb unavailable"}', 503, origin);
  try {
    const now = Math.floor(Date.now() / 1000);
    const cached = probe ? null : await env.TMDB_DB.prepare('SELECT body, status, expires FROM tmdb_cache WHERE cache_key = ? AND expires > ?').bind(query, now).first();
    const rawIp = request.headers.get('CF-Connecting-IP');
    const ip = ipKey(rawIp || 'unknown');
    if (cached) {
      const cacheLimiter = rawIp ? env.TMDB_CACHE_LIMIT : env.TMDB_UNKNOWN_CACHE_LIMIT;
      if (!(await cacheLimiter.limit({ key: ip })).success) return reply('{"error":"rate limit"}', 429, origin);
      return reply(cached.body, cached.status, origin, Math.max(0, cached.expires - now));
    }
    const limiter = rawIp ? (kind === 'scan' ? env.TMDB_SCAN_LIMIT : env.TMDB_LIMIT) : env.TMDB_UNKNOWN_LIMIT;
    if (!(await limiter.limit({ key: ip })).success) return reply('{"error":"rate limit"}', 429, origin);
    const pendingKey = kind + ':' + query + (probe ? ':probe' : '');
    const execute = async () => {
        const minute = Math.floor(now / 60);
        const rate = await env.TMDB_DB.prepare('INSERT INTO tmdb_rate (id, minute, count) VALUES (?, ?, 1) ON CONFLICT(id) DO UPDATE SET count = CASE WHEN minute = excluded.minute THEN count + 1 ELSE 1 END, minute = excluded.minute RETURNING count').bind(kind === 'scan' ? 2 : 1, minute).first();
        if (!rate || rate.count > GLOBAL_PER_MINUTE[kind]) return { body: '{"error":"rate limit"}', status: 429, ttl: 0 };
        const target = new URL('https://api.themoviedb.org/3' + query);
        const headers = { Accept: 'application/json' };
        if (key.startsWith('eyJ')) headers.Authorization = 'Bearer ' + key;
        else target.searchParams.set('api_key', key);
        const upstream = await fetch(target.toString(), { headers, redirect: 'manual', signal: AbortSignal.timeout(12000) });
        if (upstream.status >= 300 && upstream.status < 400) return { body: '{"error":"TMDb unavailable"}', status: 502, ttl: 0 };
        if (Number(upstream.headers.get('Content-Length')) > MAX_BODY) return { body: '{"error":"response too large"}', status: 502, ttl: 0 };
        if (upstream.status !== 200 && upstream.status !== 404) return { body: '{"error":"TMDb unavailable"}', status: upstream.status === 429 ? 429 : 502, ttl: 0 };
        const reader = upstream.body?.getReader();
        let size = 0, parts = [];
        if (reader) for (;;) { const { done, value } = await reader.read(); if (done) break; size += value.byteLength; if (size > MAX_BODY) { await reader.cancel(); return { body: '{"error":"response too large"}', status: 502, ttl: 0 }; } parts.push(value); }
        const bytes = new Uint8Array(size); let offset = 0;
        for (const part of parts) { bytes.set(part, offset); offset += part.length; }
        const body = new TextDecoder().decode(bytes);
        if (body.includes(key)) return { body: '{"error":"invalid response"}', status: 502, ttl: 0 };
        try { JSON.parse(body); } catch { return { body: '{"error":"invalid response"}', status: 502, ttl: 0 }; }
        const ttl = upstream.status === 404 ? 86400 : query.startsWith('/search/') ? 604800 : 2592000;
        try {
          if (!probe) await env.TMDB_DB.prepare('DELETE FROM tmdb_cache WHERE cache_key = ? AND expires <= ?').bind(query, now).run();
          if (!probe) await env.TMDB_DB.prepare('INSERT OR IGNORE INTO tmdb_cache (cache_key, body, status, expires) SELECT ?, ?, ?, ? WHERE (SELECT rows FROM tmdb_cache_usage WHERE id = 1) < ? AND (SELECT bytes FROM tmdb_cache_usage WHERE id = 1) + ? <= ?').bind(query, body, upstream.status, now + ttl, MAX_ROWS, size + new TextEncoder().encode(query).byteLength, MAX_BYTES).run();
        } catch { console.error('TMDB_CACHE_WRITE'); }
        return { body, status: upstream.status, ttl: probe ? 0 : ttl };
      };
    let pending = pendingRequests.get(pendingKey);
    const follower = !!pending;
    if (!pending) {
      pending = execute();
      pendingRequests.set(pendingKey, pending);
      pending.finally(() => { if (pendingRequests.get(pendingKey) === pending) pendingRequests.delete(pendingKey); }).catch(() => {});
    }
    let result;
    if (follower) {
      let timer;
      try {
        result = await Promise.race([pending, new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('leader timeout')), 13000); })]);
      } catch { result = await execute(); }
      finally { clearTimeout(timer); }
    } else result = await pending;
    return reply(result.body, result.status, origin, result.ttl);
  } catch { console.error('TMDB_REQUEST_FAILED'); return reply('{"error":"TMDb unavailable"}', 503, origin); }
}
