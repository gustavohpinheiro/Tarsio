// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Captura uma "foto" da interface (#stage 1920x1080) via `window.__tnSnapshot()` e grava um PNG. */
import fs from 'node:fs';
import path from 'node:path';
import { cdpEvaluate, isMain, loadSecretsToMask, loadTvConfig, maskText } from './common.mjs';

export function parseShotArgs(argv) {
  let outPath = 'snapshot.png';
  let timeoutMs = 15_000;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--timeout' && argv[i + 1]) {
      timeoutMs = Number(argv[++i]) || timeoutMs;
    } else if (a === '--out' && argv[i + 1]) {
      outPath = argv[++i];
    } else if (!a.startsWith('-')) {
      outPath = a;
    }
  }
  return { outPath, timeoutMs };
}

export function decodePngDataUrl(dataUrl) {
  const prefix = 'data:image/png;base64,';
  if (typeof dataUrl !== 'string' || !dataUrl.startsWith(prefix)) {
    throw new Error('Snapshot não retornou um PNG (data:image/png;base64,...).');
  }
  const buf = Buffer.from(dataUrl.slice(prefix.length), 'base64');
  if (buf.length < 24) throw new Error('PNG gerado está vazio ou truncado.');
  return buf;
}

async function main() {
  const cfg = loadTvConfig();
  const secrets = loadSecretsToMask();
  const { outPath, timeoutMs } = parseShotArgs(process.argv.slice(2));
  const expr =
    '(() => {' +
    " if (typeof window.__tnSnapshot !== 'function') {" +
    "   throw new Error('window.__tnSnapshot() ausente (use build dev ou --mode teste).');" +
    ' }' +
    ' return window.__tnSnapshot();' +
    '})()';
  const dataUrl = await cdpEvaluate(expr, { cdpPort: cfg.cdpPort, timeoutMs, secrets });
  const png = decodePngDataUrl(dataUrl);
  const abs = path.resolve(outPath);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, png);
  console.log(`[tv:shot] Salvo em ${abs} (${png.length} bytes)`);
}

if (isMain(import.meta.url)) {
  main().catch((e) => {
    const secrets = loadSecretsToMask();
    console.error(maskText(e instanceof Error ? e.message : String(e), secrets));
    process.exit(1);
  });
}
