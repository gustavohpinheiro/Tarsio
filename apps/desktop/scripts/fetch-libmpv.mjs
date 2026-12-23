// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Downloads the pinned libmpv build listed on https://mpv.io/installation/ into vendor/ (not versioned).
// Windows only: Linux uses the distribution package and macOS has its own step in the release workflow.
// If the download disappears, point TARSIO_LIBMPV_ARCHIVE at an archived copy of the same file (the
// one in the source bundle of a release, or its address); it is checked against the same SHA-256.
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync, copyFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const builds = {
  x64: {
    file: 'mpv-dev-x86_64-20261210-git-afd386480c.7z',
    tag: '20261210',
    sha256: '9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5',
  },
};

const vendor = process.env.TARSIO_LIBMPV_DIR ?? join(dirname(fileURLToPath(import.meta.url)), '..', 'vendor');
const build = builds[process.arch];
if (process.platform !== 'win32' || !build) {
  console.log('fetch-libmpv: nothing to download on this platform');
  process.exit(0);
}
const dll = join(vendor, 'libmpv-2.dll');
const stamp = join(vendor, 'libmpv.sha256');
if (existsSync(dll) && existsSync(stamp) && readFileSync(stamp, 'utf8').trim() === build.sha256) {
  console.log('fetch-libmpv: already present');
  process.exit(0);
}

const url = `https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/${build.tag}/${build.file}`;
const copy = process.env.TARSIO_LIBMPV_ARCHIVE;
let data;
if (copy && !/^https?:\/\//i.test(copy)) {
  data = readFileSync(copy);
} else {
  const response = await fetch(copy || url);
  if (!response.ok) throw new Error(`download failed: HTTP ${response.status}; see TARSIO_LIBMPV_ARCHIVE`);
  data = Buffer.from(await response.arrayBuffer());
}
const digest = createHash('sha256').update(data).digest('hex');
if (digest !== build.sha256) throw new Error(`SHA-256 mismatch: ${digest}`);

const work = join(vendor, 'unpack');
rmSync(work, { recursive: true, force: true });
mkdirSync(work, { recursive: true });
const archive = join(vendor, build.file);
writeFileSync(archive, data);
// the tar shipped with Windows (libarchive) reads 7z
const tar = join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe');
try {
  execFileSync(tar, ['-xf', archive, '-C', work]);
  copyFileSync(join(work, 'libmpv-2.dll'), dll);
} finally {
  // never leave a half unpacked copy or the archive behind
  rmSync(work, { recursive: true, force: true });
  rmSync(archive, { force: true });
}
writeFileSync(stamp, build.sha256 + '\n');
console.log('fetch-libmpv: vendor/libmpv-2.dll ready');
