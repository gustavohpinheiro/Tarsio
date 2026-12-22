// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export function parseEvalArgs(
  argv: string[],
  existsFn?: (p: string) => boolean,
  readFn?: (p: string) => string,
): { expression: string; timeoutMs: number };
