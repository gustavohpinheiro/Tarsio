// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import type { TvConfig } from './common.mjs';

export interface DeployStep {
  name: string;
  cmd?: string;
  args?: string[];
  cwd?: string;
  env?: Record<string, string>;
  fromPattern?: string;
  to?: string;
}

export function resolveTizenTools(
  tizenHome: string,
  platform?: string,
  existsFn?: (p: string) => boolean,
): { tizenBin: string; sdbBin: string };
export function findGeneratedWgt(files: string[]): string | null;
export function buildDeployPlan(
  cfg: TvConfig,
  opts?: { appRoot?: string; platform?: string; existsFn?: (p: string) => boolean; debugPort?: number; skipBuild?: boolean },
): { appRoot: string; buildDir: string; playlistUrl: string; tools: { tizenBin: string; sdbBin: string }; steps: DeployStep[] };
export function checkLegacyWasm(appRoot?: string, existsFn?: (p: string) => boolean): void;
export function buildCmdInvocation(
  cmd: string,
  args: string[],
  platform?: string,
  comspec?: string,
): { file: string; args: string[]; windowsVerbatimArguments: boolean };
export function runDeploy(argv?: string[]): void;
