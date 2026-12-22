// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Envia teclas lógicas para o app na TV via `KeyboardEvent` com `keyCode`/`which` definidos. */
import { cdpEvaluate, isMain, loadSecretsToMask, loadTvConfig, maskText } from './common.mjs';
import { buildKeyDispatchScript, resolveKeyCode, TV_KEY_CODES } from './keys-map.mjs';

export function parseKeyArgs(argv) {
  let delayMs = 150;
  const keys = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--delay' && argv[i + 1]) {
      delayMs = Math.max(0, Number(argv[++i]) || 0);
    } else {
      const code = resolveKeyCode(a);
      if (code === null) {
        const valid = Object.keys(TV_KEY_CODES).join(', ');
        throw new Error(`Tecla desconhecida: "${a}". Teclas aceitas: ${valid}`);
      }
      keys.push({ name: a.toLowerCase(), code });
    }
  }
  if (keys.length === 0) {
    throw new Error('Uso: npm run tv:key -- ok right right back [--delay ms]');
  }
  return { keys, delayMs };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  const cfg = loadTvConfig();
  const secrets = loadSecretsToMask();
  const { keys, delayMs } = parseKeyArgs(process.argv.slice(2));
  for (let i = 0; i < keys.length; i++) {
    const k = keys[i];
    await cdpEvaluate(buildKeyDispatchScript(k.code), { cdpPort: cfg.cdpPort, secrets });
    console.log(`[tv:key] ${k.name} (${k.code})`);
    if (delayMs > 0 && i < keys.length - 1) await sleep(delayMs);
  }
}

if (isMain(import.meta.url)) {
  main().catch((e) => {
    const secrets = loadSecretsToMask();
    console.error(maskText(e instanceof Error ? e.message : String(e), secrets));
    process.exit(1);
  });
}
