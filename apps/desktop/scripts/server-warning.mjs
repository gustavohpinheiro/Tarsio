// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * A package built without `VITE_RELAY_URL` has no pairing and no account, and nothing else says so.
 * Returns the warning to print, or `null`; the address itself is never part of it. Same rule as the
 * page (`isRelayConfigured`): an `https` origin, without credentials, path or query.
 */
export function serverWarning(value) {
  let configured = false;
  try {
    const url = new URL(value);
    configured = url.protocol === 'https:' && !url.username && !url.password && url.pathname === '/' && !url.search && !url.hash;
  } catch {
    // unset or not an address
  }
  return configured
    ? null
    : [
        '',
        '*** WARNING: VITE_RELAY_URL is not set to an https server address. ***',
        '*** This package has NO phone pairing and NO account.              ***',
        '*** Set it before `npm run build` of the page and of this app.     ***',
        '',
      ].join('\n');
}
