// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Joins the libraries of both architectures into universal ones and writes the Tauri configuration
// that ships them in Contents/Frameworks.  usage: node merge-libmpv-macos.mjs <arm64> <x86_64>
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const [arm, intel] = process.argv.slice(2).map((p) => resolve(p));
const out = join(app, 'vendor', 'macos');
mkdirSync(out, { recursive: true });

const names = new Set([...readdirSync(arm), ...readdirSync(intel)].filter((n) => n.endsWith('.dylib')));
for (const name of names) {
  const sides = [join(arm, name), join(intel, name)].filter((p) => existsSync(p));
  if (sides.length === 2) execFileSync('lipo', ['-create', ...sides, '-output', join(out, name)]);
  else copyFileSync(sides[0], join(out, name));
  // changing a library drops its signature; arm64 refuses to load unsigned code
  execFileSync('codesign', ['--force', '--sign', '-', join(out, name)]);
}
const frameworks = [...names].sort().map((n) => `vendor/macos/${n}`);
writeFileSync(join(app, 'vendor', 'tauri.frameworks.json'), JSON.stringify({ bundle: { macOS: { frameworks } } }));
console.log(`${frameworks.length} libraries`);
