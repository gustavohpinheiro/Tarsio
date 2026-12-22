// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Avalia uma expressão JS ou arquivo na página da TV via CDP (`Runtime.evaluate`). */
import fs from 'node:fs';
import { cdpEvaluate, isMain, loadSecretsToMask, loadTvConfig, maskText } from './common.mjs';

export function parseEvalArgs(argv, existsFn = fs.existsSync, readFn = (p) => fs.readFileSync(p, 'utf8')) {
  let timeoutMs = 10_000;
  let filePath = '';
  const rest = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--timeout' && argv[i + 1]) {
      timeoutMs = Number(argv[++i]) || timeoutMs;
    } else if (a === '--file' && argv[i + 1]) {
      filePath = argv[++i];
    } else {
      rest.push(a);
    }
  }
  if (filePath) {
    return { expression: readFn(filePath), timeoutMs };
  }
  const joined = rest.join(' ').trim();
  if (!joined) {
    throw new Error('Uso: npm run tv:eval -- "<expressão JS>" (ou --file caminho.js [--timeout ms])');
  }
  if (rest.length === 1 && existsFn(joined) && fs.statSync(joined).isFile()) {
    return { expression: readFn(joined), timeoutMs };
  }
  return { expression: joined, timeoutMs };
}

async function main() {
  const cfg = loadTvConfig();
  const secrets = loadSecretsToMask();
  const { expression, timeoutMs } = parseEvalArgs(process.argv.slice(2));
  const value = await cdpEvaluate(expression, { cdpPort: cfg.cdpPort, timeoutMs, secrets });
  if (value === undefined) return;
  const formatted = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
  console.log(maskText(formatted, secrets));
}

if (isMain(import.meta.url)) {
  main().catch((e) => {
    const secrets = loadSecretsToMask();
    console.error(maskText(e instanceof Error ? e.message : String(e), secrets));
    process.exit(1);
  });
}
