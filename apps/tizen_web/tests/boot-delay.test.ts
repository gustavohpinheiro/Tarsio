import { expect, it } from 'vitest';
import { autoRefreshDelay } from '../src/core/boot-delay';

it('aguarda 60 segundos monotônicos e reagenda boot incompleto ou trabalho ativo', () => {
  expect(autoRefreshDelay(1000, 1001, true, false)).toBe(59999);
  expect(autoRefreshDelay(1000, 61000, false, false)).toBe(5000);
  expect(autoRefreshDelay(1000, 61000, true, true)).toBe(5000);
  expect(autoRefreshDelay(1000, 61000, true, false)).toBe(0);
});
