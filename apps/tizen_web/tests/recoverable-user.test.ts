// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { RecoverableUser, type UserBackend, type UserCheckpoint, type UserJournal, type UserMutation } from '../src/core/recoverable-user';
import { WorkerUnavailableError } from '../src/core/worker-rpc';

function journal(initial: UserCheckpoint) {
  let data = initial;
  const impl: UserJournal = { load: () => structuredClone(data), save: c => { data = structuredClone(c); return true; } };
  return impl;
}
function backend(initial: string): UserBackend {
  let value = Number(initial);
  return { mutate: async (command: UserMutation) => { if (command.method !== 'increment') throw new Error('inválido'); value += Number(command.args[0]); return { value, user: String(value) }; }, close: vi.fn() };
}
describe('recuperação do estado de usuário', () => {
  it('reconstrói do checkpoint e reaplica intenção uma vez se o Worker morrer depois de alterar memória', async () => {
    const store = journal({ user: '2', pending: null }); const remote = backend('2');
    const mutate = remote.mutate.bind(remote);
    remote.mutate = async command => { await mutate(command); throw new WorkerUnavailableError(); };
    const open = vi.fn(async (user: string) => backend(user)); const session = new RecoverableUser(store, remote, open);
    await expect(session.mutate({ method: 'increment', args: [1] })).resolves.toBe(3);
    expect(open).toHaveBeenCalledWith('2'); expect(store.load()).toEqual({ user: '3', pending: null });
  });
  it('recupera intenção deixada por encerramento antes de aceitar nova mutação', async () => {
    const store = journal({ user: '7', pending: { method: 'increment', args: [2] } });
    const session = new RecoverableUser(store, backend('7'), async user => backend(user));
    await expect(session.mutate({ method: 'increment', args: [3] })).resolves.toBe(12);
    expect(store.load()).toEqual({ user: '12', pending: null });
  });
  it('não executa mutação se não conseguir gravar intenção', async () => {
    const remote = backend('0'); const invoke = vi.spyOn(remote, 'mutate');
    const store: UserJournal = { load: () => ({ user: '0', pending: null }), save: () => false };
    const session = new RecoverableUser(store, remote, async user => backend(user));
    await expect(session.mutate({ method: 'increment', args: [1] })).rejects.toThrow('intenção');
    expect(invoke).not.toHaveBeenCalled();
  });
});
