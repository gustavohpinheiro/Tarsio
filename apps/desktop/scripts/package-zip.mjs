// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Portable Windows package: the executable, libmpv and the licenses in one .zip.
// Run after `npm run build`; honours CARGO_TARGET_DIR.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { serverWarning } from './server-warning.mjs';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(app, '..', '..');
const target = resolve(app, process.env.CARGO_TARGET_DIR ?? 'target');
const { version } = JSON.parse(readFileSync(join(app, 'tauri.conf.json'), 'utf8'));
const out = join(target, 'release', 'bundle', 'zip');
const folder = join(out, 'Tarsio');
const zip = join(out, `Tarsio_${version}_x64-portable.zip`);

rmSync(out, { recursive: true, force: true });
mkdirSync(folder, { recursive: true });
copyFileSync(join(target, 'release', 'tarsio.exe'), join(folder, 'tarsio.exe'));
copyFileSync(join(app, 'vendor', 'libmpv-2.dll'), join(folder, 'libmpv-2.dll'));
for (const name of ['LICENSE', 'LICENSE-EXCEPTION', 'THIRD_PARTY_NOTICES.md']) {
  copyFileSync(join(root, name), join(folder, name));
}
// the tar shipped with Windows writes zip when the extension says so
execFileSync(join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe'), ['-a', '-cf', zip, '-C', out, 'Tarsio']);
rmSync(folder, { recursive: true, force: true });
console.log(zip);
// printed last, so that it is not lost above the rest
const warning = serverWarning(process.env.VITE_RELAY_URL);
if (warning) console.warn(warning);
