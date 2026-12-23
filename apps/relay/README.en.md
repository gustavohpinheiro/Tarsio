# Host your own relay

[Versão em português](README.md) | [Español](README.es.md)

This Worker serves the phone page, relays end-to-end encrypted frames between phone and TV over WebSockets using Durable Objects (`ROOMS` and `ADMISSION`), and also acts as an uncached proxy for TMDb API queries. It does not fetch sources or store playlists; with the official clients it cannot see their contents. The QR carries a secret seed in the URL fragment, which is not sent in requests; clients derive keys and encrypt the data. The server cannot enforce encryption by unofficial clients.

## Security

The TV registers the room before displaying the QR. The admission token, derived separately from the encryption key, travels in the WebSocket subprotocol; the room stores its SHA-256 hash. The TV can revoke the room using a separate secret: the server closes the connections and prevents reopening. If the TV is offline, the old key immediately stops working on the TV, but remote closure may wait for disconnection or expiry. Rooms expire after 90 days; renewal requires another QR.

The server sees metadata, admission token and sizes, but not the seed; its operator can interrupt the room or occupy a role. Whoever controls deployment can also change the phone page and steal the secret: trust the publisher and verify integrity before opening the QR. The page pins SRI hashes for scripts, but that does not protect against changes to the HTML itself or replay risks. Protect the QR and paired devices too.

Code limits include 60 connections and 10 creation requests per minute per IP and location, 100 new rooms per minute globally, frames up to 64 KiB and 120 messages per minute per connection. Each room accepts one connection per role. Responses include a restrictive CSP, HSTS, `no-store` and other protections; the phone page requires a compatible origin; the TV role also accepts the opaque `null` origin of the packaged Tizen app and `https://appassets.androidplatform.net` of the thin Android WebView shell, plus `http://tarsio.localhost` and `tarsio://localhost` of the computer app. The phone page offers a remote control (arrows, OK, back, play/pause, rewind/forward, channel +/−), typing into the field focused on the TV and source upload, in Portuguese, English and Spanish; the TV answers text and sources with encrypted acknowledgements. System volume is not controllable from the web app.

## Requirements

- A Cloudflare account, including the free plan, and dashboard access to enable Workers.
- Node.js and npm compatible with the project's Wrangler; `npx` comes with npm. A global Wrangler installation is unnecessary.
- Git and a copy of this repository.

The project uses SQLite-backed Durable Objects and Rate Limiting bindings. Check free-plan availability, daily request quotas, Durable Object, WebSocket and storage limits, and current prices in the official [Workers](https://developers.cloudflare.com/workers/platform/pricing/), [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/) and [Rate Limiting](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/) documentation. Platform quotas are separate from the abuse limits above and may change.

## Deploy from scratch

1. Clone the repository using its provided URL and enter the directory:

   ```sh
   git clone <REPOSITORY-URL>
   cd <CLONED-DIRECTORY>/apps/relay
   npm ci
   ```

2. Run `npx wrangler login` and authorize your account in the browser. Set `name` in `wrangler.toml` to a suitable deployment name. Check the `namespace_id` values as described below.
3. Run `npm test` and `npm run build` to test and check the bundle without publishing. Deploy with `npx wrangler deploy`.
4. In the Cloudflare dashboard, enable your account's `workers.dev` subdomain if needed, or configure a custom domain and appropriate route following the [routing documentation](https://developers.cloudflare.com/workers/configuration/routing/). Use HTTPS. A fictional example is `https://meu-servidor.exemplo.workers.dev`.
5. Open the HTTPS origin in a browser: `GET /` should show the phone page. There is no dedicated health endpoint. Loading the page confirms the files were deployed, not that pairing works: also test with a TV and phone.

## Wrangler configuration

| Item | Purpose |
| --- | --- |
| `name` | Worker name; choose it before deployment. Renaming later can create another Worker and origin: update the apps and check state and routes in the account. |
| `main` | Entry point, `src/index.js`. |
| `compatibility_date` | Pins runtime compatibility behavior; update deliberately and test. |
| `rules` | Imports HTML, `phone.js` and `protocol.js` as text; `fallthrough` allows subsequent rules to apply. |
| `durable_objects.bindings` | `ROOMS` points to `Room`, one room per identifier; `ADMISSION` points to `Admission`, the global new-room counter. These names are used by the code. |
| `migrations` | `v1` creates `Room` and `v2` creates `Admission` as SQLite classes. Preserve deployed tags and migration history; class changes require an appropriate migration. |
| `ratelimits` | `CONNECTION_LIMIT` and `CREATION_LIMIT` are bindings used by the code; limits and periods are in `simple`. Each `namespace_id` identifies counters: choose IDs distinct from other bindings in the account to avoid accidental sharing. |

Renaming bindings or classes requires corresponding code changes and, for deployed classes, an appropriate migration; editing TOML alone is insufficient. Changing rate-limit IDs changes which counters are used. `name` is not a secret, and this file contains no credentials.

## Connect the apps

Use the public HTTPS origin, without a path or trailing slash, for example `https://meu-servidor.exemplo.workers.dev`. This is public configuration; do not put secrets in it. Without a valid URL the feature is disabled; rebuild and reinstall after changing the origin.

In `apps/tizen_web`, after the prerequisites and preparation in the [Tizen README](../tizen_web/README.md), in a POSIX shell:

```sh
export VITE_RELAY_URL=https://meu-servidor.exemplo.workers.dev
npm run build
npm run package:tizen
```

In `apps/android_tv`, after preparing the environment as described in the [Android README](../android_tv/README.md):

```sh
export TARSIO_RELAY_URL=https://meu-servidor.exemplo.workers.dev
./gradlew assembleDebug
```

Android reads `TARSIO_RELAY_URL` from the build environment, not a Gradle property. In PowerShell set `$env:VITE_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'` or `$env:TARSIO_RELAY_URL = 'https://meu-servidor.exemplo.workers.dev'`; on Windows use `./gradlew.bat assembleDebug`.

## Operations and costs

To update, obtain the desired repository revision and run `npm ci`, `npm test` and `npx wrangler deploy` in `apps/relay`. To follow logs, run `npx wrangler tail` there; treat logs and metadata as sensitive. To remove the deployment, run `npx wrangler delete` and follow its confirmation prompts; also check routes, domain and Durable Object data in the dashboard and Cloudflare documentation. Removing the service interrupts pairing.

Monitor usage and billing in the dashboard. Requests, messages, alarms and storage may consume quotas; hibernation does not eliminate all costs. If a quota is exhausted, identify it, wait for its reset or consider the paid plan and its prices, and investigate abusive traffic. HTTP 429 responses may also indicate the application limits above; reduce attempts and wait in that case.

## Next services

The TMDb proxy forwards queries without caching responses and keeps the key as a Worker secret; see below.

## Phone page integrity

`public/index.html` pins the SRI hash (sha384) of `protocol.js` and `phone.js`. When you change either file, recompute the hash (for example `openssl dgst -sha384 -binary public/protocol.js | openssl base64 -A`) and update the `integrity` attribute; `npm test` (`test/integrity.test.js`) fails while they differ. Never deploy with that test failing: the browser would refuse the module and the phone page would stop working. `node scripts/integrity.mjs` writes the hashes. The font and mascot are embedded in the HTML because the CSP blocks loading them by URL; `python scripts/embed_assets.py` (fonttools and brotli) regenerates them from the app files.

## TMDb

The proxy forwards text queries directly to TMDb without caching responses in D1; images also stay on TMDb. Create the database with `npx wrangler d1 create tarsio-tmdb`, copy `wrangler.toml` to `wrangler.local.toml` (ignored by Git), set its `database_id` to the returned identifier, and apply the schema with `npx wrangler d1 migrations apply tarsio-tmdb --remote --config wrangler.local.toml` (used only for the global per-minute rate counter `tmdb_rate`; migration `0003_drop_tmdb_cache.sql` drops the old cache tables). Also pass `--config wrangler.local.toml` to deployment and secret commands. Configure the key only as a secret with `npx wrangler secret put TMDB_API_KEY`. Do not commit the identifier or key.

Per minute, interactive requests are limited to 30 per IP per location and 600 globally; scans have separate limits of 24 per IP per location and 200 globally; requests without an IP share a limit of 5 queries per minute per location. IPv6 addresses are grouped by /64; responses are limited to 1 MiB and returned with `Cache-Control: no-store`. Check current [D1 quotas and pricing](https://developers.cloudflare.com/d1/platform/pricing/) and Workers plan limits before enabling it. To disable the service, run `npx wrangler secret delete TMDB_API_KEY`; it will return 503.

Prefer a v4 Bearer token: a v3 key is sent to TMDb in the `api_key` URL parameter, which observability or tracing tools may record. This product uses the TMDB API but is not endorsed or certified by TMDB; check TMDb non-commercial use terms.

## Zero-knowledge accounts & multi-TV drawers

Over the same `BACKUP_DB` D1 database (`migrations_backup/0003_account_drawers.sql`), `/backup/:accountId`, `/backup/:id/rotate`, `/backup/:accountId/:drawerId`, and `/backup/:accountId/:drawerId/history` store opaque encrypted envelopes (up to 128 KiB), per-TV drawers (up to 600 KiB each, 8 MiB / 20 drawers per account), and 30-day undo history (up to 10 snapshots per drawer). Account deletion, `/rotate`, drawer writes+history, and drawer deletion+history use transactional `db.batch([...])`. Deployment note: `0003_account_drawers.sql` was edited during review (`fail_count`) because it has never been applied yet — **apply only on a fresh D1 database** (without a prior `0003`). Brute-force protections include a `25 ms` floor, identical `404` responses for missing/invalid credentials, daily per-IP read/failure caps (`120` reads, `25` auth failures per IP/day), and failure-only 5-minute window slowdown up to `2000 ms` (never applied to successful responses). Dashboard CORS origins come from the configurable `PAINEL_ORIGINS` env var.

### Why the server never stores passwords or readable data

- **Offline brute-force threat model:** the client derives the account address, KEK, and write token locally (`Argon2id` `32 MiB`, `t = 3`, `p = 1` over **NFC**-normalized passwords + `HKDF-SHA256`). Because address and token derive from `(username, password)`, an attacker holding the D1 database could test guesses offline; mandatory strong passwords plus Argon2id defend against that.
- **Encrypted blobs vs. technical metadata:** the server stores device-encrypted (`XChaCha20-Poly1305`) payloads plus unencrypted technical metadata in D1: timestamps (`updated_at`, `expires_at`, `replaced_at` in history), byte sizes (`bytes`), version/logical clocks (`version`, `logical_clock`), and registered drawers per account. Even the operator cannot read playlists or profiles.
- **Clear IP at edge, platform logs, and daily HMAC:** the Worker receives clear IP addresses at the edge; per-minute limiters use them transiently in memory; D1 daily counters store only a daily **HMAC-SHA256** (`/48` for IPv6), deleted **on the next UTC day**. Cloudflare may keep network/Worker platform logs under its own policy.
- **Active deletion vs. D1 Time Travel:** unused accounts expire after **180 days** (**30 days** for history), and user deletion is immediate in the active D1 database, while Cloudflare may retain **D1 Time Travel** recovery copies for a few days.
- **Permanent key loss & contact:** losing both password and 128-bit recovery code is permanent. Controller contact for privacy/LGPD requests: GitHub Issues or a private GitHub Security Advisory on the project repository.
