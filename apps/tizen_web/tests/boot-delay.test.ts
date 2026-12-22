// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { expect, it } from 'vitest';
import { autoRefreshDelay, nextMaintenanceCheck } from '../src/core/boot-delay';

it('aguarda 60 segundos monotônicos e reagenda boot incompleto ou trabalho ativo', () => {
  expect(autoRefreshDelay(1000, 1001, true, false)).toBe(59999);
  expect(autoRefreshDelay(1000, 61000, false, false)).toBe(5000);
  expect(autoRefreshDelay(1000, 61000, true, true)).toBe(5000);
  expect(autoRefreshDelay(1000, 61000, true, false)).toBe(0);
});

it('acorda no vencimento e no limite de tolerância das fontes com Worker', () => {
  const hour = 3_600_000;
  expect(nextMaintenanceCheck(900_000, 24 * hour - 5000, 0, 24, true)).toBe(5000);
  expect(nextMaintenanceCheck(900_000, 48 * hour - 2000, 0, 24, true)).toBe(2000);
  expect(nextMaintenanceCheck(900_000, 48 * hour - 2000, 0, 24, false)).toBe(2000);
  expect(nextMaintenanceCheck(900_000, 24 * hour - 5000, 0, 0, true)).toBe(900_000);
});