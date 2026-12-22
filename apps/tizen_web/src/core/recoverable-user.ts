// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Recuperação transacional de mutações de usuário, independente da interface. */
import { WorkerRpc, WorkerUnavailableError } from './worker-rpc';
import type { Store } from './storage';

export interface UserMutation { method: string; args: unknown[] }
export interface UserCheckpoint { user: string; pending: UserMutation | null }
export interface UserBackend {
  mutate(command: UserMutation): Promise<{ value: unknown; user: string }>;
  close(): void;
}
export interface UserJournal {
  /** Um único registro atômico contém estado e intenção pendente. */
  load(): UserCheckpoint;
  save(checkpoint: UserCheckpoint): boolean;
}

/** `Store.save` troca o envelope inteiro com um único `localStorage.setItem`. */
export class StoredUserJournal implements UserJournal {
  constructor(private readonly store: Store, private readonly initialUser: string) {}
  load(): UserCheckpoint {
    const saved = this.store.load<UserCheckpoint | null>('worker_user_journal', null);
    if (!saved) return { user: this.initialUser, pending: null };
    if (typeof saved.user !== 'string' || (saved.pending !== null && (typeof saved.pending?.method !== 'string' || !Array.isArray(saved.pending.args)))) throw new Error('Diário de usuário inválido');
    return saved;
  }
  save(checkpoint: UserCheckpoint): boolean { return this.store.save('worker_user_journal', checkpoint); }
}

export class RpcUserBackend implements UserBackend {
  constructor(private readonly rpc: WorkerRpc) {}
  mutate(command: UserMutation): Promise<{ value: unknown; user: string }> {
    return this.rpc.call('mutateUser', [command.method, ...command.args]);
  }
  close(): void { this.rpc.close(); }
}

/**
 * Grava a intenção antes do envio e a substitui pelo estado confirmado em uma única gravação.
 * Depois de falha, cria outro núcleo com o último estado confirmado e reaplica apenas a intenção.
 * Os chamadores devem serializar TODAS as mutações de usuário por esta instância.
 */
export class RecoverableUser {
  private serial: Promise<unknown> = Promise.resolve();
  private current: UserBackend | null;
  constructor(private readonly journal: UserJournal, remote: UserBackend, private readonly makeLocal: (user: string) => Promise<UserBackend>) {
    this.current = remote;
  }

  mutate(command: UserMutation): Promise<unknown> {
    const work = this.serial.then(() => this.run(command));
    this.serial = work.then(() => undefined, () => undefined);
    return work;
  }

  private async recover(checkpoint: UserCheckpoint): Promise<{ value: unknown; user: string }> {
    this.current?.close(); this.current = null;
    const local = await this.makeLocal(checkpoint.user);
    this.current = local;
    if (!checkpoint.pending) return { value: undefined, user: checkpoint.user };
    return local.mutate(checkpoint.pending);
  }

  private async run(command: UserMutation): Promise<unknown> {
    let checkpoint = this.journal.load();
    if (checkpoint.pending || !this.current) {
      const restored = await this.recover(checkpoint);
      checkpoint = { user: restored.user, pending: null };
      if (!this.journal.save(checkpoint)) { this.current?.close(); this.current = null; throw new Error('Falha ao gravar estado recuperado'); }
    }
    const intent: UserCheckpoint = { user: checkpoint.user, pending: command };
    if (!this.journal.save(intent)) throw new Error('Falha ao gravar intenção');
    let result: { value: unknown; user: string };
    try { result = await this.current!.mutate(command); }
    catch (error) {
      if (error instanceof WorkerUnavailableError) result = await this.recover(intent);
      else {
        // Uma falha da operação pode ter alterado a memória; descarte-a antes de continuar.
        this.current?.close(); this.current = null;
        if (!this.journal.save(checkpoint)) throw new Error('Falha ao gravar estado anterior');
        throw error;
      }
    }
    if (!this.journal.save({ user: result.user, pending: null })) {
      this.current?.close(); this.current = null;
      throw new Error('Falha ao gravar estado confirmado');
    }
    return result.value;
  }
}
