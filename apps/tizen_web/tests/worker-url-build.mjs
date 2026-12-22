// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Verifica o bundle real: a URL do Worker deve ser fixada enquanto o script é carregado.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const dist = join(root, 'dist');
const html = readFileSync(join(dist, 'index.html'), 'utf8');
const entry = html.match(/<script[^>]+src="([^"]*\/index-[^"]+\.js)"/)?.[1];
assert.ok(entry, 'bundle principal não encontrado');
const code = readFileSync(resolve(dist, entry), 'utf8');
for (const workerName of ['core-worker', 'ratings-import-worker', 'parsed-read-worker', 'wasm-compile-worker']) {
const initializer = new RegExp('(?:\\b(?:const|let|var)\\s+|,)([\\w$]+)=([^;,]*?new URL\\("(' + workerName + '-[^"]+\\.js)"[^;]*?\\)\\.href)(?:,|;)').exec(code);
assert.ok(initializer, 'URL do Worker não foi resolvida ao carregar o bundle');
const [, binding, expression, filename] = initializer;
assert.ok(readFileSync(join(dist, 'assets', filename)).length > 0, 'arquivo do Worker ausente');
const aliases = new Set([binding]);
for (const match of code.matchAll(/\b(?:const|let|var)\s+([\w$]+)=([\w$]+);/g)) if (aliases.has(match[2])) aliases.add(match[1]);
const call = [...code.matchAll(/new Worker\(([^)]*)\)/g)].find(match => aliases.has(match[1].trim()));
assert.ok(call && call.index > initializer.index, 'Worker não usa a URL calculada antecipadamente');
assert.ok(!/currentScript|baseURI|new URL/.test(call[1]), 'Worker depende do documento no momento da chamada');
const context = { URL, document: { currentScript: { tagName: 'SCRIPT', src: 'file:///assets/index.js' }, baseURI: 'file:///index.html' } };
const early = vm.runInNewContext(expression, context);
context.document.currentScript = null;
assert.equal(early, `file:///assets/${filename}`);
}
console.log('OK: URLs dos Workers resolvidas durante o carregamento do bundle.');
