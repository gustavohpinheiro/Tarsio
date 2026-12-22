// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import path from 'node:path';
import { mapKey, type LogicalKey } from '../src/input/keys';
const { Engine: KeyEngine } = createRequire(import.meta.url)('./wasm-node/iptv_wasm.js');
const keyCore = new KeyEngine();
import {
  isClosedDebugOutput,
  loadTvConfig,
  maskSecretValue,
  maskText,
  parseDebugPort,
  parseEnvText,
} from '../devtools/tv/common.mjs';
import { buildCmdInvocation, buildDeployPlan, checkLegacyWasm, findGeneratedWgt, resolveTizenTools } from '../devtools/tv/deploy.mjs';
import { buildKeyDispatchScript, resolveKeyCode, TV_KEY_CODES } from '../devtools/tv/keys-map.mjs';
import { parseEvalArgs } from '../devtools/tv/eval.mjs';
import { parseKeyArgs } from '../devtools/tv/key.mjs';
import { parseLogsArgs } from '../devtools/tv/logs.mjs';
import { decodePngDataUrl, parseShotArgs } from '../devtools/tv/shot.mjs';

describe('kit de TV: parse da porta do debug', () => {
  it('extrai a porta da saída do `sdb shell 0 debug`', () => {
    expect(parseDebugPort('... successfully launched ... port: 44821\n')).toBe(44821);
    expect(parseDebugPort('port: 9222')).toBe(9222);
    expect(parseDebugPort('closed')).toBeNull();
    expect(parseDebugPort('port: 99999')).toBeNull();
    expect(isClosedDebugOutput('closed\n')).toBe(true);
    expect(isClosedDebugOutput('port: 44821')).toBe(false);
  });
});

describe('kit de TV: configuração e montagem dos comandos de deploy', () => {
  it('interpreta tv.env e prioriza variáveis de ambiente', () => {
    const parsed = parseEnvText('# comentário\nTV_TARGET="192.168.1.50:26101"\nTV_CERT_PROFILE=TV_TESTE\n');
    expect(parsed).toEqual({ TV_TARGET: '192.168.1.50:26101', TV_CERT_PROFILE: 'TV_TESTE' });

    const cfg = loadTvConfig({
      tvEnvPath: path.join(__dirname, 'inexistente.env'),
      env: { TV_TARGET: '10.0.0.5:26101', TV_CERT_PROFILE: 'PERFIL', TIZEN_HOME: 'D:\\tizen', PC_IP: '10.0.0.2' },
      platform: 'win32',
    });
    expect(cfg.target).toBe('10.0.0.5:26101');
    expect(cfg.certProfile).toBe('PERFIL');
    expect(cfg.javaHome).toBe(path.join('D:\\tizen', 'jdk'));
    expect(cfg.pcIp).toBe('10.0.0.2');
  });

  it('monta a sequência completa de comandos do tv:deploy e acha o .wgt com acento', () => {
    const tools = resolveTizenTools('C:\\tizen-studio', 'win32', (p) => p.includes('tizen-studio'));
    expect(tools.tizenBin).toBe(path.join('C:\\tizen-studio', 'tools', 'ide', 'bin', 'tizen.bat'));
    expect(tools.sdbBin).toBe(path.join('C:\\tizen-studio', 'tools', 'sdb.exe'));

    expect(findGeneratedWgt(['Tarsio_0.1.0.wgt', 'outro.txt'])).toBe('Tarsio_0.1.0.wgt');
    expect(findGeneratedWgt(['Tarsio.wgt'])).toBe('Tarsio.wgt');
    expect(findGeneratedWgt(['wgt'])).toBeNull();

    const plan = buildDeployPlan(
      {
        target: '192.168.1.50:26101',
        certProfile: 'TV_PERFIL',
        tizenHome: 'C:\\tizen-studio',
        javaHome: 'C:\\tizen-studio\\jdk',
        pcIp: '192.168.1.10',
        playlistPort: 8765,
        cdpPort: 9222,
      },
      { appRoot: 'C:\\app', platform: 'win32', existsFn: () => true, debugPort: 41234 },
    );
    expect(plan.playlistUrl).toBe('http://192.168.1.10:8765/playlist.m3u');
    expect(plan.steps.map((s) => s.name)).toEqual([
      'vite-build-teste',
      'package-tizen',
      'tizen-package',
      'rename-wgt',
      'sdb-connect',
      'tizen-install',
      'sdb-kill',
      'sdb-debug',
      'sdb-forward',
    ]);
    const pkg = plan.steps.find((s) => s.name === 'tizen-package')!;
    expect(pkg.cwd).toBe(path.join('C:\\app', 'build'));
    expect(pkg.args).toEqual(['package', '-t', 'wgt', '-s', 'TV_PERFIL', '-o', '.', '--', 'wgt']);
    expect(pkg.env).toEqual({ JAVA_HOME: 'C:\\tizen-studio\\jdk' });

    const fwd = plan.steps.find((s) => s.name === 'sdb-forward')!;
    expect(fwd.args).toEqual(['-s', '192.168.1.50:26101', 'forward', 'tcp:9222', 'tcp:41234']);

    expect(() => checkLegacyWasm('C:\\app', () => false)).toThrow(/npm run build:legacy/);
    expect(() => checkLegacyWasm('C:\\app', () => true)).not.toThrow();

    const invBat = buildCmdInvocation('C:\\Program Files\\tizen-studio\\tools\\ide\\bin\\tizen.bat', ['install', '-n', 'Tarsio.wgt'], 'win32', 'cmd.exe');
    expect(invBat.file).toBe('cmd.exe');
    expect(invBat.windowsVerbatimArguments).toBe(true);
    expect(invBat.args[0]).toBe('/d');
    expect(invBat.args[2]).toBe('/c');
    expect(invBat.args[3]).toContain('"C:\\Program Files\\tizen-studio\\tools\\ide\\bin\\tizen.bat"');

    const invExe = buildCmdInvocation('C:\\tizen-studio\\tools\\sdb.exe', ['devices'], 'win32', 'cmd.exe');
    expect(invExe.file).toBe('C:\\tizen-studio\\tools\\sdb.exe');
    expect(invExe.windowsVerbatimArguments).toBe(false);
  });
});

describe('kit de TV: mapa de teclas e script de despacho', () => {
  it('cobre todas as teclas lógicas de src/input/keys.ts de forma consistente', () => {
    const logical: LogicalKey[] = [
      'up', 'down', 'left', 'right', 'ok', 'back', 'exit',
      'red', 'green', 'yellow', 'blue',
      'play_pause', 'play', 'pause', 'stop', 'ff', 'rw',
      'ch_up', 'ch_down', 'info', 'guide', 'menu',
      '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
    ];
    for (const k of logical) {
      const code = resolveKeyCode(k);
      expect(code, `tecla ${k}`).not.toBeNull();
      expect(mapKey(keyCore, { keyCode: code! }), `ida e volta ${k}`).toBe(k);
    }
    expect(TV_KEY_CODES.ok).toBe(13);
    expect(TV_KEY_CODES.back).toBe(10009);
    expect(resolveKeyCode('inexistente')).toBeNull();
  });

  it('gera script que redefine keyCode/which via Object.defineProperty', () => {
    const js = buildKeyDispatchScript(10009);
    expect(js).toContain("new KeyboardEvent('keydown'");
    expect(js).toContain("Object.defineProperty(e, 'keyCode'");
    expect(js).toContain("Object.defineProperty(e, 'which'");
    expect(js).toContain('10009');
    expect(js).toContain('window.dispatchEvent(e)');
  });

  it('interpreta argumentos de tv:key, tv:eval, tv:logs e tv:shot', () => {
    const keys = parseKeyArgs(['ok', 'right', 'back', '--delay', '50']);
    expect(keys.delayMs).toBe(50);
    expect(keys.keys.map((k) => k.code)).toEqual([13, 39, 10009]);
    expect(() => parseKeyArgs(['tecla_inventada'])).toThrow(/Tecla desconhecida/);

    expect(parseEvalArgs(['document.title', '--timeout', '3000'], () => false)).toEqual({
      expression: 'document.title',
      timeoutMs: 3000,
    });
    expect(parseLogsArgs(['15', '--connect-timeout', '4000'])).toEqual({ seconds: 15, connectTimeoutMs: 4000 });
    expect(parseShotArgs(['tela.png'])).toEqual({ outPath: 'tela.png', timeoutMs: 15000 });
    expect(decodePngDataUrl('data:image/png;base64,' + Buffer.from('0123456789012345678901234').toString('base64')).length).toBeGreaterThan(24);
    expect(() => decodePngDataUrl('invalido')).toThrow();
  });
});

describe('kit de TV: máscara da chave TMDb', () => {
  it('mascara ocorrências diretas e URL-encoded sem revelar prefixo', () => {
    const fakeKey = 'cafe0000-1111-2222-3333-44445555+abc';
    expect(maskSecretValue(fakeKey)).toBe('***');
    const out = maskText(`url=https://api.example?k=${fakeKey}&enc=${encodeURIComponent(fakeKey)}`, [fakeKey]);
    expect(out).not.toContain(fakeKey);
    expect(out).not.toContain(encodeURIComponent(fakeKey));
    expect(out).not.toContain('cafe');
    expect(out).toBe('url=https://api.example?k=***&enc=***');
  });
});
