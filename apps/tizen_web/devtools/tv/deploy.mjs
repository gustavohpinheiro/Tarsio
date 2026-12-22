// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Build de teste + empacotamento `.wgt` + instalação + execução em modo depuração na TV Samsung.
 * Nunca imprime segredos (chave TMDb de `.tarsio-local/teste.env` é mascarada).
 */
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  APP_ROOT,
  isClosedDebugOutput,
  isMain,
  loadSecretsToMask,
  loadTvConfig,
  maskText,
  parseDebugPort,
} from './common.mjs';

export const APP_PKG_ID = 'TarsioIPTV';
export const APP_ID = 'TarsioIPTV.Tarsio';
export const WGT_NAME = 'Tarsio.wgt';
export const LEGACY_WASM_REL = path.join('src', 'wasm-legacy', 'iptv_wasm_bg.wasm');

/** Verifica se o núcleo wasm legado foi gerado (obrigatório na TV). */
export function checkLegacyWasm(appRoot = APP_ROOT, existsFn = fs.existsSync) {
  const p = path.join(appRoot, LEGACY_WASM_REL);
  if (!existsFn(p)) {
    throw new Error(
      `Núcleo wasm legado ausente (${p}). A TV precisa do build legado: rode \`npm run build:legacy\` antes de \`npm run tv:deploy\`.`,
    );
  }
}

/** Resolve caminhos de `tizen.bat` e `sdb` a partir de `TIZEN_HOME`. */
export function resolveTizenTools(tizenHome, platform = process.platform, existsFn = fs.existsSync) {
  const isWin = platform === 'win32';
  const tizenCandidate = tizenHome ? path.join(tizenHome, 'tools', 'ide', 'bin', isWin ? 'tizen.bat' : 'tizen') : '';
  const sdbCandidate = tizenHome ? path.join(tizenHome, 'tools', isWin ? 'sdb.exe' : 'sdb') : '';
  return {
    tizenBin: tizenCandidate && existsFn(tizenCandidate) ? tizenCandidate : isWin ? 'tizen.bat' : 'tizen',
    sdbBin: sdbCandidate && existsFn(sdbCandidate) ? sdbCandidate : isWin ? 'sdb.exe' : 'sdb',
  };
}

/** Localiza o arquivo `.wgt` gerado por `tizen package` em `build/` (o nome padrão vem com acento). */
export function findGeneratedWgt(files) {
  const candidates = files.filter((f) => f.toLowerCase().endsWith('.wgt'));
  if (candidates.length === 0) return null;
  const accented = candidates.find((f) => f !== WGT_NAME);
  return accented || candidates[0];
}

/** Monta os comandos do fluxo de deploy (função pura para validação e dry-run). */
export function buildDeployPlan(cfg, opts = {}) {
  const appRoot = opts.appRoot ?? APP_ROOT;
  const buildDir = path.join(appRoot, 'build');
  const tools = resolveTizenTools(cfg.tizenHome, opts.platform, opts.existsFn);
  const target = cfg.target;
  const certProfile = cfg.certProfile;
  const playlistUrl = cfg.pcIp ? `http://${cfg.pcIp}:${cfg.playlistPort}/playlist.m3u` : '';
  const cdpPort = cfg.cdpPort ?? 9222;
  const debugPortPlaceholder = opts.debugPort ? String(opts.debugPort) : '<PORTA>';

  return {
    appRoot,
    buildDir,
    playlistUrl,
    tools,
    steps: [
      ...(opts.skipBuild
        ? []
        : [
            {
              name: 'vite-build-teste',
              cmd: 'npx',
              args: ['vite', 'build', '--mode', 'teste'],
              cwd: appRoot,
              env: playlistUrl ? { TN_TEST_PLAYLIST_URL: playlistUrl } : {},
            },
            {
              name: 'package-tizen',
              cmd: 'node',
              args: ['scripts/package-tizen.mjs'],
              cwd: appRoot,
              env: {},
            },
          ]),
      {
        name: 'tizen-package',
        cmd: tools.tizenBin,
        args: ['package', '-t', 'wgt', '-s', certProfile || '<TV_CERT_PROFILE>', '-o', '.', '--', 'wgt'],
        cwd: buildDir,
        env: cfg.javaHome ? { JAVA_HOME: cfg.javaHome } : {},
      },
      {
        name: 'rename-wgt',
        fromPattern: '*.wgt',
        to: path.join(buildDir, WGT_NAME),
      },
      {
        name: 'sdb-connect',
        cmd: tools.sdbBin,
        args: ['connect', target || '<TV_TARGET>'],
        cwd: buildDir,
        env: {},
      },
      {
        name: 'tizen-install',
        cmd: tools.tizenBin,
        args: ['install', '-n', WGT_NAME, '-s', target || '<TV_TARGET>'],
        cwd: buildDir,
        env: cfg.javaHome ? { JAVA_HOME: cfg.javaHome } : {},
      },
      {
        name: 'sdb-kill',
        cmd: tools.sdbBin,
        args: ['-s', target || '<TV_TARGET>', 'shell', '0', 'kill', APP_PKG_ID],
        cwd: buildDir,
        env: {},
      },
      {
        name: 'sdb-debug',
        cmd: tools.sdbBin,
        args: ['-s', target || '<TV_TARGET>', 'shell', '0', 'debug', APP_ID],
        cwd: buildDir,
        env: {},
      },
      {
        name: 'sdb-forward',
        cmd: tools.sdbBin,
        args: ['-s', target || '<TV_TARGET>', 'forward', `tcp:${cdpPort}`, `tcp:${debugPortPlaceholder}`],
        cwd: buildDir,
        env: {},
      },
    ],
  };
}

function quoteCmdArg(arg) {
  const s = String(arg);
  if (s === '' || /[\s"&|<>^()]/.test(s)) {
    return `"${s.replace(/"/g, '\\"')}"`;
  }
  return s;
}

/**
 * No Windows, evita `shell: true` (quebra caminhos com espaço e dispara DEP0190 no Node 24)
 * invocando `.bat`/`.cmd`/`npx` explicitamente via `cmd.exe /d /s /c`.
 */
export function buildCmdInvocation(cmd, args, platform = process.platform, comspec = process.env.ComSpec || 'cmd.exe') {
  if (platform === 'win32' && (/\.(bat|cmd)$/i.test(cmd) || cmd === 'npx')) {
    const realCmd = cmd === 'npx' ? 'npx.cmd' : cmd;
    const line = [quoteCmdArg(realCmd), ...args.map(quoteCmdArg)].join(' ');
    return {
      file: comspec,
      args: ['/d', '/s', '/c', `"${line}"`],
      windowsVerbatimArguments: true,
    };
  }
  return { file: cmd, args, windowsVerbatimArguments: false };
}

function runStep(step, secrets, allowFailure = false) {
  const inv = buildCmdInvocation(step.cmd, step.args);
  const r = spawnSync(inv.file, inv.args, {
    cwd: step.cwd,
    env: { ...process.env, ...(step.env || {}) },
    encoding: 'utf8',
    shell: false,
    windowsVerbatimArguments: inv.windowsVerbatimArguments,
    timeout: 120_000,
  });
  const out = maskText([r.stdout, r.stderr].filter(Boolean).join('\n'), secrets);
  if (r.error) {
    if (allowFailure) return { status: 1, out: maskText(r.error.message, secrets) };
    throw new Error(`Falha ao executar ${step.cmd}: ${maskText(r.error.message, secrets)}`);
  }
  if (r.status !== 0 && !allowFailure) {
    throw new Error(
      `Comando \`${step.cmd} ${step.args.join(' ')}\` falhou (código ${r.status}).\n${out}`.trim(),
    );
  }
  return { status: r.status ?? 0, out };
}

function parseArgs(argv) {
  return {
    dryRun: argv.includes('--dry-run'),
    skipBuild: argv.includes('--skip-build'),
  };
}

export function runDeploy(argv = process.argv.slice(2)) {
  const opts = parseArgs(argv);
  const cfg = loadTvConfig();
  const secrets = loadSecretsToMask();
  const plan = buildDeployPlan(cfg, opts);

  if (opts.dryRun) {
    console.log('[tv:deploy] Modo dry-run (nenhum comando executado contra a TV).');
    if (plan.playlistUrl) console.log(`Playlist de teste: ${plan.playlistUrl}`);
    for (const s of plan.steps) {
      if (s.name === 'rename-wgt') console.log(`- rename ${s.fromPattern} -> ${s.to}`);
      else console.log(`- (${s.cwd}) ${s.cmd} ${s.args.join(' ')}`);
    }
    return;
  }

  if (!cfg.target) {
    throw new Error('TV_TARGET não configurado. Defina em `.tarsio-local/tv.env` (ex.: TV_TARGET=192.168.1.100:26101) ou no ambiente.');
  }
  if (!cfg.certProfile) {
    throw new Error('TV_CERT_PROFILE não configurado. Defina em `.tarsio-local/tv.env` (ex.: TV_CERT_PROFILE=TV_1).');
  }
  if (!opts.skipBuild && !cfg.pcIp) {
    throw new Error('PC_IP não detectado. Defina PC_IP em `.tarsio-local/tv.env` para montar TN_TEST_PLAYLIST_URL.');
  }
  checkLegacyWasm(plan.appRoot);

  for (const step of plan.steps) {
    if (step.name === 'rename-wgt') {
      const found = findGeneratedWgt(fs.readdirSync(plan.buildDir));
      if (!found) throw new Error(`Nenhum arquivo .wgt gerado em ${plan.buildDir}`);
      const srcPath = path.join(plan.buildDir, found);
      const dstPath = path.join(plan.buildDir, WGT_NAME);
      if (srcPath !== dstPath) {
        if (fs.existsSync(dstPath)) fs.rmSync(dstPath, { force: true });
        fs.renameSync(srcPath, dstPath);
      }
      console.log(`[tv:deploy] Pacote pronto: ${dstPath}`);
      continue;
    }

    if (step.name === 'sdb-connect') {
      const res = runStep(step, secrets, true);
      if (res.status !== 0 || /failed to connect|unable to connect|cannot connect/i.test(res.out)) {
        throw new Error(
          `Não foi possível conectar à TV em ${cfg.target}. Verifique se a TV está ligada, na mesma rede e com Developer Mode ativo.\n${res.out}`.trim(),
        );
      }
      console.log(res.out.trim() || `[tv:deploy] Conectado a ${cfg.target}`);
      continue;
    }

    if (step.name === 'sdb-kill') {
      runStep(step, secrets, true);
      continue;
    }

    if (step.name === 'sdb-debug') {
      let res = runStep(step, secrets, true);
      let port = parseDebugPort(res.out);
      if (port === null && isClosedDebugOutput(res.out)) {
        console.log('[tv:deploy] debug respondeu "closed" na 1ª tentativa; tentando novamente…');
        res = runStep(step, secrets, true);
        port = parseDebugPort(res.out);
      }
      if (port === null) {
        throw new Error(
          `A TV não abriu a porta de depuração para ${APP_ID}. Confira se o Developer Mode da TV aponta para o IP deste PC (${cfg.pcIp}).\nSaída: ${res.out}`.trim(),
        );
      }
      console.log(`[tv:deploy] App em depuração na porta ${port}.`);
      const fwd = plan.steps.find((s) => s.name === 'sdb-forward');
      fwd.args = ['-s', cfg.target, 'forward', `tcp:${cfg.cdpPort}`, `tcp:${port}`];
      continue;
    }

    console.log(`[tv:deploy] ${step.name}…`);
    const res = runStep(step, secrets, false);
    if (res.out.trim()) console.log(res.out.trim());
  }

  console.log(`[tv:deploy] Concluído. CDP disponível em http://127.0.0.1:${cfg.cdpPort}/json`);
  console.log(`[tv:deploy] Se usar playlist de teste, mantenha \`TN_SKIP_BUILD=1 npm run teste:tv\` ativo no PC.`);
}

if (isMain(import.meta.url)) {
  try {
    runDeploy();
  } catch (e) {
    const secrets = loadSecretsToMask();
    console.error(maskText(e instanceof Error ? e.message : String(e), secrets));
    process.exit(1);
  }
}
