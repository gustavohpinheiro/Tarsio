// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Utilitários compartilhados do kit de TV (Node 24+, sem dependências externas). */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const THIS_DIR = path.dirname(fileURLToPath(import.meta.url));
export const APP_ROOT = path.resolve(THIS_DIR, '../..');
export const REPO_ROOT = path.resolve(APP_ROOT, '../../..');
export const TV_ENV_PATH = path.join(REPO_ROOT, '.tarsio-local', 'tv.env');
export const TEST_ENV_PATH = path.join(REPO_ROOT, '.tarsio-local', 'teste.env');

/** Analisa texto `CHAVE=valor` (comentários `#` e aspas simples/duplas opcionais). */
export function parseEnvText(text) {
  const out = {};
  for (const raw of String(text).split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const k = line.slice(0, eq).trim();
    let v = line.slice(eq + 1).trim();
    if ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'"))) {
      v = v.slice(1, -1);
    }
    out[k] = v;
  }
  return out;
}

export function readEnvFile(filePath) {
  try {
    return parseEnvText(fs.readFileSync(filePath, 'utf8'));
  } catch {
    return {};
  }
}

/** Detecta o IPv4 da rede local do PC (prioriza 192.168.x.x). */
export function detectLanIp(interfaces = os.networkInterfaces()) {
  const addrs = Object.values(interfaces)
    .flat()
    .filter((a) => a && a.family === 'IPv4' && !a.internal);
  const prefer = addrs.find((a) => a.address.startsWith('192.168.')) || addrs[0];
  return prefer ? prefer.address : '';
}

/** Carrega configuração da TV a partir de `.tarsio-local/tv.env` + variáveis de ambiente. */
export function loadTvConfig(opts = {}) {
  const fileEnv = readEnvFile(opts.tvEnvPath ?? TV_ENV_PATH);
  const procEnv = opts.env ?? process.env;
  const pick = (k, fallback = '') => {
    const pv = procEnv[k];
    if (pv !== undefined && String(pv).trim() !== '') return String(pv).trim();
    const fv = fileEnv[k];
    if (fv !== undefined && String(fv).trim() !== '') return String(fv).trim();
    return fallback;
  };
  const win = (opts.platform ?? process.platform) === 'win32';
  const tizenHome = pick('TIZEN_HOME', win ? 'C:\\tizen-studio' : '');
  const javaHome = pick('JAVA_HOME', tizenHome ? path.join(tizenHome, 'jdk') : '');
  return {
    target: pick('TV_TARGET'),
    certProfile: pick('TV_CERT_PROFILE'),
    tizenHome,
    javaHome,
    pcIp: pick('PC_IP') || detectLanIp(opts.interfaces),
    playlistPort: Number(pick('TV_PLAYLIST_PORT', '8765')) || 8765,
    cdpPort: Number(pick('TV_CDP_PORT', '9222')) || 9222,
  };
}

/** Lê a chave TMDb apenas para mascará-la nas saídas dos scripts. */
export function loadSecretsToMask(opts = {}) {
  const secrets = [];
  const fileEnv = readEnvFile(opts.testEnvPath ?? TEST_ENV_PATH);
  const procEnv = opts.env ?? process.env;
  for (const val of [fileEnv.TMDB_API_KEY, procEnv.TMDB_API_KEY]) {
    if (typeof val === 'string' && val.trim().length >= 4) {
      const clean = val.trim();
      if (!secrets.includes(clean)) secrets.push(clean);
    }
  }
  return secrets;
}

export function maskSecretValue(secret) {
  return secret ? '***' : '';
}

/** Substitui ocorrências de segredos (e sua versão URL-encoded) na saída textual. */
export function maskText(text, secrets = []) {
  let out = String(text ?? '');
  for (const secret of secrets) {
    if (!secret) continue;
    const masked = maskSecretValue(secret);
    out = out.split(secret).join(masked);
    const encoded = encodeURIComponent(secret);
    if (encoded && encoded !== secret) {
      out = out.split(encoded).join(masked);
    }
  }
  return out;
}

/** Extrai a porta do comando `sdb shell 0 debug TarsioIPTV.Tarsio` (ex.: `... port: 12345`). */
export function parseDebugPort(output) {
  const m = /(?:^|\s)port:\s*(\d{2,5})\b/i.exec(String(output ?? ''));
  if (!m) return null;
  const port = Number(m[1]);
  return Number.isInteger(port) && port >= 1 && port <= 65535 ? port : null;
}

/** Verdadeiro quando o comando `debug` respondeu apenas `closed` (comum na 1ª tentativa). */
export function isClosedDebugOutput(output) {
  return /\bclosed\b/i.test(String(output ?? '')) && parseDebugPort(output) === null;
}

export function isMain(metaUrl) {
  if (!process.argv[1]) return false;
  try {
    return pathToFileURL(path.resolve(process.argv[1])).href === metaUrl;
  } catch {
    return false;
  }
}

/** Lista alvos CDP em `http://127.0.0.1:<port>/json`. */
export async function getCdpTarget(cdpPort = 9222, fetchImpl = fetch) {
  const url = `http://127.0.0.1:${cdpPort}/json`;
  let res;
  try {
    res = await fetchImpl(url);
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    throw new Error(
      `Não foi possível conectar ao CDP em ${url} (${msg}). Rode \`npm run tv:deploy\` ou confira \`sdb forward tcp:${cdpPort} tcp:<porta>\`.`,
    );
  }
  if (!res.ok) {
    throw new Error(`CDP em ${url} respondeu HTTP ${res.status}.`);
  }
  const list = await res.json();
  if (!Array.isArray(list) || list.length === 0) {
    throw new Error(`Nenhuma página aberta encontrada no CDP (${url}).`);
  }
  const page = list.find((t) => t && t.type === 'page' && t.webSocketDebuggerUrl) || list.find((t) => t && t.webSocketDebuggerUrl);
  if (!page || !page.webSocketDebuggerUrl) {
    throw new Error(`Alvo CDP sem webSocketDebuggerUrl em ${url}.`);
  }
  return page;
}

/** Executa `Runtime.evaluate` via WebSocket do CDP com tempo limite. */
export async function cdpEvaluate(expression, opts = {}) {
  const cdpPort = opts.cdpPort ?? 9222;
  const timeoutMs = opts.timeoutMs ?? 10_000;
  const secrets = opts.secrets ?? loadSecretsToMask();
  const target = await getCdpTarget(cdpPort, opts.fetchImpl);

  return new Promise((resolve, reject) => {
    const ws = new WebSocket(target.webSocketDebuggerUrl);
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      try {
        ws.close();
      } catch {
        /* ignora */
      }
      reject(new Error(`Tempo esgotado (${timeoutMs} ms) aguardando resposta do CDP.`));
    }, timeoutMs);

    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      try {
        ws.close();
      } catch {
        /* ignora */
      }
      if (err) reject(new Error(maskText(err instanceof Error ? err.message : String(err), secrets)));
      else resolve(val);
    };

    ws.addEventListener('open', () => {
      ws.send(
        JSON.stringify({
          id: 1,
          method: 'Runtime.evaluate',
          params: { expression, returnByValue: true, awaitPromise: true },
        }),
      );
    });

    ws.addEventListener('message', (ev) => {
      let msg;
      try {
        msg = JSON.parse(String(ev.data));
      } catch {
        return;
      }
      if (msg.id !== 1) return;
      if (msg.error) {
        finish(new Error(msg.error.message || JSON.stringify(msg.error)));
        return;
      }
      const ex = msg.result && msg.result.exceptionDetails;
      if (ex) {
        const desc = (ex.exception && (ex.exception.description || ex.exception.value)) || ex.text || 'Exceção no JS da TV';
        finish(new Error(String(desc)));
        return;
      }
      const r = msg.result && msg.result.result;
      if (!r) {
        finish(null, undefined);
        return;
      }
      if ('value' in r) {
        finish(null, typeof r.value === 'string' ? maskText(r.value, secrets) : r.value);
      } else {
        finish(null, maskText(r.description || r.type || '', secrets));
      }
    });

    ws.addEventListener('error', (ev) => {
      finish(new Error(`Erro no WebSocket CDP: ${ev.message || 'falha de conexão'}`));
    });
    ws.addEventListener('close', () => {
      if (!settled) finish(new Error('Conexão CDP encerrada antes da resposta.'));
    });
  });
}
