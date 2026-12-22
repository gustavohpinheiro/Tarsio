// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Liga `Runtime.enable` no CDP e imprime console e exceções da TV por N segundos. */
import { getCdpTarget, isMain, loadSecretsToMask, loadTvConfig, maskText } from './common.mjs';

export function parseLogsArgs(argv) {
  let seconds = 10;
  let connectTimeoutMs = 10_000;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if ((a === '--seconds' || a === '-s') && argv[i + 1]) {
      seconds = Number(argv[++i]);
    } else if (a === '--connect-timeout' && argv[i + 1]) {
      connectTimeoutMs = Math.max(500, Number(argv[++i]) || connectTimeoutMs);
    } else if (/^\d+(?:\.\d+)?$/.test(a)) {
      seconds = Number(a);
    }
  }
  if (!Number.isFinite(seconds) || seconds < 0) seconds = 10;
  return { seconds, connectTimeoutMs };
}

function formatRemoteObj(arg) {
  if (!arg) return '';
  if ('value' in arg) return typeof arg.value === 'string' ? arg.value : JSON.stringify(arg.value);
  return arg.description || arg.type || '';
}

async function main() {
  const cfg = loadTvConfig();
  const secrets = loadSecretsToMask();
  const { seconds, connectTimeoutMs } = parseLogsArgs(process.argv.slice(2));
  const target = await getCdpTarget(cfg.cdpPort);
  const ws = new WebSocket(target.webSocketDebuggerUrl);

  await new Promise((resolve, reject) => {
    let timer = null;
    let opened = false;
    let settled = false;
    const stop = (err) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      clearTimeout(connectTimer);
      try {
        ws.close();
      } catch {
        /* ignora */
      }
      if (err) reject(err);
      else resolve();
    };
    const connectTimer = setTimeout(() => {
      if (!opened) stop(new Error(`Tempo esgotado (${connectTimeoutMs} ms) ao abrir WebSocket CDP.`));
    }, connectTimeoutMs);

    ws.addEventListener('open', () => {
      opened = true;
      clearTimeout(connectTimer);
      ws.send(JSON.stringify({ id: 1, method: 'Runtime.enable' }));
      console.log(
        seconds > 0
          ? `[tv:logs] Ouvindo console/exceções por ${seconds}s…`
          : '[tv:logs] Ouvindo console/exceções (Ctrl+C para sair)…',
      );
      if (seconds > 0) timer = setTimeout(() => stop(), seconds * 1000);
    });

    ws.addEventListener('message', (ev) => {
      let msg;
      try {
        msg = JSON.parse(String(ev.data));
      } catch {
        return;
      }
      if (msg.method === 'Runtime.consoleAPICalled' && msg.params) {
        const lvl = msg.params.type || 'log';
        const args = (msg.params.args || []).map(formatRemoteObj).join(' ');
        console.log(maskText(`[console.${lvl}] ${args}`, secrets));
      } else if (msg.method === 'Runtime.exceptionThrown' && msg.params) {
        const ex = msg.params.exceptionDetails || {};
        const desc = (ex.exception && (ex.exception.description || ex.exception.value)) || ex.text || 'Exceção';
        console.error(maskText(`[exception] ${desc}`, secrets));
      }
    });

    ws.addEventListener('error', (ev) => stop(new Error(`Erro no WebSocket CDP: ${ev.message || 'falha'}`)));
    ws.addEventListener('close', () => stop());
    process.on('SIGINT', () => stop());
  });
}

if (isMain(import.meta.url)) {
  main().catch((e) => {
    const secrets = loadSecretsToMask();
    console.error(maskText(e instanceof Error ? e.message : String(e), secrets));
    process.exit(1);
  });
}
