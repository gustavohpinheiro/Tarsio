// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
const root = new URL('../public/', import.meta.url);
const sri = name => 'sha384-' + createHash('sha384').update(readFileSync(new URL(name, root))).digest('base64');
const path = new URL('index.html', root);
let html = readFileSync(path, 'utf8');
html = html.replace(/<link rel="modulepreload" href="\/protocol.js"[^>]*>/g, '').replace(/<script type="module" src="\/phone.js"[^>]*><\/script>/, `<link rel="modulepreload" href="/protocol.js" integrity="${sri('protocol.js')}" crossorigin="anonymous"><script type="module" src="/phone.js" integrity="${sri('phone.js')}" crossorigin="anonymous"></script>`);
writeFileSync(path, html);
console.log('SHA-256 index.html:', createHash('sha256').update(html).digest('hex'));
