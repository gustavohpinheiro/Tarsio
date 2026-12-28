// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Executor de efeitos: realiza no mundo real o que o núcleo Rust pediu e devolve o resultado como ação. */

import { reconcileAlt, type AltPrefs } from './altserver';
import type { Core } from './engine';
import type { SourceLoader } from './sources';
import type { Store } from './storage';
import type { Effect, SourceRecord } from '../types';
import { isListEnabled } from './source-gate';
import { isThinShell } from './thin';

export interface PlayerPort {
  /** Inicia a reprodução em tela cheia do item da sessão. */
  play(session: number, url: string, headers: Record<string, string>, itemId?: string, ticket?: number): void;
  stop(session: number): void;
}

export interface ExecutorDeps {
  core: Core;
  store: Store;
  loader: Pick<SourceLoader, 'refresh' | 'forget'> & Partial<Pick<SourceLoader, 'supersede'>>;
  player: PlayerPort;
  /** Chamado após qualquer mudança que a UI deva redesenhar. */
  onChange: () => void;
  toast: (text: string) => void;
  /** Texto de aviso de falha de fonte (i18n da UI). */
  failText: (sourceName: string, err: string) => string;
  onSourceTask?: (source: SourceRecord, state: 'queued' | 'running' | 'done') => void;
  /** An update stopped for a video: ask for it again, with the same `manual`, once nothing is playing. */
  /** `announce`: the person asked for this list and has not been told yet that it was put off. */
  onDeferred?: (source: SourceRecord, manual: boolean, announce: boolean) => void;
}

export class EffectExecutor {
  /** Fontes em atualização (evita duplicar pedidos). `signature` só existe depois que o pedido começa. */
  private inflight = new Map<string, { source: SourceRecord; manual: boolean; signature?: string; again?: boolean }>();
  private readonly announced = new Set<string>();
  private serial: Promise<void> = Promise.resolve();

  constructor(private readonly d: ExecutorDeps) {}

  execute(effects: Effect[]): void {
    for (const e of effects) this.one(e);
    if (effects.length) this.d.onChange();
  }

  private one(e: Effect): void {
    switch (e.type) {
      case 'persist_settings':
        this.d.store.save('settings', e.settings);
        break;
      case 'persist_sources':
        this.forgetStaleAlt(e.sources);
        this.d.store.save('sources', e.sources);
        break;
      case 'persist_profile':
        this.d.store.save('profile', e.profile_id);
        break;
      case 'play':
        this.d.player.play(e.session, e.url, e.headers, e.item_id, e.access_ticket);
        break;
      case 'stop':
        this.d.player.stop(e.session);
        break;
      case 'fetch_source':
        void this.fetchSource(e.source);
        break;
      case 'config_imported': {
        // casco fino: o núcleo nativo já baixa a fonte após AddSource; a página não duplica o download
        if (!isThinShell()) {
          const snap = this.d.core.snapshot();
          for (const s of e.sources) {
            const rec = this.recordFor(s.id, snap.sources);
            if (rec && !s.secret_required) void this.fetchSource(rec);
          }
        }
        if (e.sources.some((s) => s.secret_required)) this.d.toast('!secret');
        break;
      }
      default:
        break;
    }
  }

  /** Antes de a lista nova ser usada: o alternativo do servidor ou usuário anterior sai das preferências. */
  private forgetStaleAlt(sources: SourceRecord[]): void {
    const prefs = this.d.store.load<Record<string, unknown> & AltPrefs>('prefs', {});
    const kept = reconcileAlt(prefs, sources, this.d.store.load<SourceRecord[]>('sources', []));
    if (kept) this.d.store.save('prefs', { ...prefs, ...kept });
  }

  /** O que, se mudar, invalida um pedido em curso. */
  private signature(s: SourceRecord): string {
    const pass = s.secret_ref ? (this.d.store.load<Record<string, string>>('secrets', {})[s.secret_ref] ?? '') : '';
    return JSON.stringify([s.kind, s.url, s.username, s.secret_ref, s.user_agent, pass]);
  }

  private recordFor(id: string, sources: { id: string }[]): SourceRecord | null {
    const saved = this.d.store.load<SourceRecord[]>('sources', []);
    const rec = saved.find((s) => s.id === id);
    if (rec) return rec;
    const s = sources.find((x) => x.id === id);
    return s ? ({ ...(s as object), secret_ref: null } as SourceRecord) : null;
  }

  /** Atualiza uma fonte; falhas viram aviso do núcleo (`source_fetch_failed`). */
  fetchSource(source: SourceRecord, manual = true): Promise<void> {
    const running = this.inflight.get(source.id);
    if (running) {
      if (running.signature !== undefined && running.signature !== this.signature(source)) {
        // a lista mudou com o pedido em curso: ele para e a nova é buscada em seguida, uma vez
        running.again = true;
        this.d.loader.supersede?.(source.id);
      }
      // o pedido ainda na fila já sai com o registro mais novo
      running.source = source;
      running.manual = manual;
      return Promise.resolve();
    }
    // lista desligada não atualiza nem fala com o provedor (o catálogo guardado fica intacto)
    if (!isListEnabled(this.d.core.raw, source.id)) return Promise.resolve();
    const job: { source: SourceRecord; manual: boolean; signature?: string; again?: boolean } = { source, manual };
    this.inflight.set(source.id, job);
    this.d.onSourceTask?.(source, 'queued');
    const run = async () => {
      try {
        while (this.d.core.snapshot().screen === 'player') {
          await new Promise<void>((resolve) => setTimeout(resolve, 1000));
        }
        source = job.source;
        manual = job.manual;
        job.signature = this.signature(source);
        this.d.onSourceTask?.(source, 'running');
        const attempts = this.d.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
        attempts[source.id] = { last: Date.now(), failures: (attempts[source.id]?.failures ?? 0) + 1 };
        this.d.store.save('source_attempts', attempts);
        await this.d.loader.refresh(source, manual);
        this.announced.delete(source.id);
        const success = this.d.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
        success[source.id] = { last: success[source.id]?.last ?? Date.now(), failures: 0 };
        this.d.store.save('source_attempts', success);
      } catch (err) {
        if (job.again) {
          const attempts = this.d.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
          delete attempts[source.id]; this.d.store.save('source_attempts', attempts);
          return;
        }
        if (err instanceof Error && err.message === 'maintenance_deferred') {
          const attempts = this.d.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
          delete attempts[source.id]; this.d.store.save('source_attempts', attempts);
          this.d.onDeferred?.(source, manual, manual && !this.announced.has(source.id));
          if (manual) this.announced.add(source.id);
          return;
        }
        this.announced.delete(source.id);
        if (err instanceof Error && err.message === 'source_removed') return;
        const attempts = this.d.store.load<Record<string, { last: number; failures: number }>>('source_attempts', {});
        if (attempts[source.id]) {
          attempts[source.id].last = Date.now();
          this.d.store.save('source_attempts', attempts);
        }
        const fx = this.d.core.dispatch({ type: 'source_fetch_failed', source_id: source.id });
        this.execute(fx);
        this.d.toast(this.d.failText(source.name, err instanceof Error ? err.message : String(err)));
      } finally {
        this.inflight.delete(source.id);
        this.d.onSourceTask?.(source, 'done');
        this.d.onChange();
        if (job.again) void this.fetchSource(job.source, job.manual);
      }
    };
    this.serial = this.serial.then(run, run);
    return this.serial;
  }

  isLoading(sourceId?: string): boolean {
    return sourceId === undefined ? this.inflight.size > 0 : this.inflight.has(sourceId);
  }
}
