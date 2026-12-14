import { expect, it } from 'vitest';
import { Net } from '../src/core/net';

it('propaga o cancelamento até a requisição de playlist', async () => {
  let observed = false;
  const net = new Net({ fetchImpl: async (_url, init) => new Promise((_resolve, reject) => {
    init?.signal?.addEventListener('abort', () => { observed = true; reject(new DOMException('Cancelado', 'AbortError')); }, { once: true });
  }) });
  const ctl = new AbortController();
  const pending = net.fetchStream('https://example.invalid/list', { signal: ctl.signal }, () => {});
  ctl.abort();
  await expect(pending).rejects.toMatchObject({ name:'AbortError' });
  expect(observed).toBe(true);
});