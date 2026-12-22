// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
it('pins both served scripts in the reviewed HTML', () => {
  const root = new URL('../public/', import.meta.url);
  const html = readFileSync(new URL('index.html', root), 'utf8');
  for (const file of ['phone.js', 'protocol.js']) {
    const digest = 'sha384-' + createHash('sha384').update(readFileSync(new URL(file, root))).digest('base64');
    expect(html).toContain(`${file === 'phone.js' ? 'src' : 'href'}="/${file}" integrity="${digest}"`);
  }
});

it('embeds the font and mascot, since the page policy blocks loading them', () => {
  const html = readFileSync(new URL('../public/index.html', import.meta.url), 'utf8');
  expect(html).toMatch(/<script type="text\/plain" id="asset-font">d09GMg[A-Za-z0-9+/=]{10000,}<\/script>/);
  expect(html).toMatch(/<script type="text\/plain" id="asset-mascot">iVBORw0KGgo[A-Za-z0-9+/=]{1000,}<\/script>/);
});
