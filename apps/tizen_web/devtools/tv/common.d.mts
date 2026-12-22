// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export const APP_ROOT: string;
export const REPO_ROOT: string;
export const TV_ENV_PATH: string;
export const TEST_ENV_PATH: string;

export interface TvConfig {
  target: string;
  certProfile: string;
  tizenHome: string;
  javaHome: string;
  pcIp: string;
  playlistPort: number;
  cdpPort: number;
}

export function parseEnvText(text: string): Record<string, string>;
export function readEnvFile(filePath: string): Record<string, string>;
export function detectLanIp(interfaces?: unknown): string;
export function loadTvConfig(opts?: {
  tvEnvPath?: string;
  env?: Record<string, string | undefined>;
  platform?: string;
  interfaces?: unknown;
}): TvConfig;
export function loadSecretsToMask(opts?: { testEnvPath?: string; env?: Record<string, string | undefined> }): string[];
export function maskSecretValue(secret: string): string;
export function maskText(text: string, secrets?: string[]): string;
export function parseDebugPort(output: string): number | null;
export function isClosedDebugOutput(output: string): boolean;
export function isMain(metaUrl: string): boolean;
export function getCdpTarget(cdpPort?: number, fetchImpl?: typeof fetch): Promise<{ webSocketDebuggerUrl: string }>;
export function cdpEvaluate(
  expression: string,
  opts?: { cdpPort?: number; timeoutMs?: number; secrets?: string[]; fetchImpl?: typeof fetch },
): Promise<unknown>;
