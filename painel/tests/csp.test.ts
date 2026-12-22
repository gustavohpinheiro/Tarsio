// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { contentSecurityPolicy } from '../csp';

it('allows only the page itself, WebAssembly and the configured server', () => {
  const policy = contentSecurityPolicy('https://relay.example/base/');
  expect(policy).toContain("default-src 'none'");
  expect(policy).toContain("script-src 'self' 'wasm-unsafe-eval';");
  expect(policy).toContain("connect-src 'self' https://relay.example;");
  expect(policy).not.toMatch(/unsafe-inline|'unsafe-eval'|\*/);
  expect(contentSecurityPolicy('')).toContain("connect-src 'self';");
});
