// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Gera o núcleo wasm "legado" (WebAssembly MVP) para TVs Tizen sem reference-types/bulk-memory/
// sign-ext/multivalue (Chromium < 96). Saída: src/wasm-legacy/. O app escolhe o build em tempo de
// execução (src/core/wasmfeatures.ts).
//
// Como funciona: o Rust estável já emite essas instruções porque a biblioteca padrão pré-compilada
// foi construída com elas. Para MVP é preciso recompilar a std (`-Zbuild-std`) com
// `-C target-cpu=mvp`. `RUSTC_BOOTSTRAP=1` libera o `-Z` no compilador estável (requer o
// componente `rust-src`: `rustup component add rust-src`).
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const crate = path.resolve(root, '../../codigo/crates/iptv_wasm');
const outDir = path.join(root, 'src', 'wasm-legacy');
// alvo separado: não mistura artefatos com o build normal (flags diferentes recompilariam tudo)
const targetDir = path.resolve(root, '../../codigo/target-legacy');

const env = {
  ...process.env,
  RUSTC_BOOTSTRAP: '1',
  CARGO_TARGET_DIR: targetDir,
  // LTO e strip reduzem o módulo; o nível 3 foi o mais rápido até o catálogo navegável.
  CARGO_PROFILE_RELEASE_OPT_LEVEL: process.env.TN_WASM_OPT_LEVEL || '3',
  CARGO_PROFILE_RELEASE_LTO: 'true',
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '1',
  CARGO_PROFILE_RELEASE_STRIP: 'symbols',
  RUSTFLAGS: `${process.env.RUSTFLAGS ?? ''} -C target-cpu=mvp`.trim(),
};
const args = ['build', crate, '--target', 'web', '--release', '--out-dir', outDir, '--out-name', 'iptv_wasm', '--', '-Zbuild-std=std,panic_abort'];
const r = spawnSync('wasm-pack', args, { stdio: 'inherit', env, shell: process.platform === 'win32' });
if (r.status !== 0) {
  console.error('\nFalha ao gerar o núcleo legado. Requisitos: wasm-pack, `rustup component add rust-src`, alvo wasm32-unknown-unknown.');
  process.exit(r.status ?? 1);
}

// Verificação: nenhuma instrução pós-MVP no binário (usa o binaryen das devDependencies).
const wasm = path.join(outDir, 'iptv_wasm_bg.wasm');
const bin = path.join(root, 'node_modules', '.bin', process.platform === 'win32' ? 'wasm-dis.cmd' : 'wasm-dis');
const wat = path.join(targetDir, 'legacy.wat');
const d = spawnSync(`"${bin}"`, [`"${wasm}"`, '-o', `"${wat}"`], { stdio: 'inherit', shell: true });
if (d.status === 0) {
  const text = fs.readFileSync(wat, 'utf8');
  const bad = ['memory.copy', 'memory.fill', 'memory.init', 'extend8_s', 'extend16_s', 'extend32_s', 'trunc_sat', 'externref', 'table.get', 'table.set', 'ref.null', 'ref.func']
    .filter((p) => text.includes(p));
  const multi = /\(result [a-z0-9]+ [a-z0-9]+/.test(text);
  if (bad.length || multi) {
    console.error(`O wasm legado ainda usa recursos pós-MVP: ${[...bad, ...(multi ? ['multivalue'] : [])].join(', ')}`);
    process.exit(1);
  }
  console.log('OK: wasm legado é MVP puro (sem bulk-memory, sign-ext, reference-types, multivalue, sat-trunc).');
} else {
  console.warn('Aviso: wasm-dis indisponível; verificação de MVP não executada.');
}
