/** Executor de efeitos: realiza no mundo real o que o núcleo Rust pediu e devolve o resultado como ação. */

import type { Core } from './engine';
import type { SourceLoader } from './sources';
import type { Store } from './storage';
import type { Effect, SourceRecord } from '../types';

export interface PlayerPort {
  /** Inicia a reprodução em tela cheia do item da sessão. */
  play(session: number, url: string, headers: Record<string, string>): void;
  stop(session: number): void;
}

export interface ExecutorDeps {
  core: Core;
  store: Store;
  loader: Pick<SourceLoader, 'refresh' | 'forget'>;
  player: PlayerPort;
  /** Chamado após qualquer mudança que a UI deva redesenhar. */
  onChange: () => void;
  toast: (text: string) => void;
  /** Texto de aviso de falha de fonte (i18n da UI). */
  failText: (sourceName: string, err: string) => string;
}

export class EffectExecutor {
  /** Fontes em atualização (evita duplicar pedidos). */
  private inflight = new Set<string>();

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
        this.d.store.save('sources', e.sources);
        break;
      case 'persist_profile':
        this.d.store.save('profile', e.profile_id);
        break;
      case 'play':
        this.d.player.play(e.session, e.url, e.headers);
        break;
      case 'stop':
        this.d.player.stop(e.session);
        break;
      case 'fetch_source':
        void this.fetchSource(e.source);
        break;
      case 'config_imported': {
        const snap = this.d.core.snapshot();
        for (const s of e.sources) {
          const rec = this.recordFor(s.id, snap.sources);
          if (rec && !s.secret_required) void this.fetchSource(rec);
        }
        if (e.sources.some((s) => s.secret_required)) this.d.toast('!secret');
        break;
      }
      default:
        break;
    }
  }

  private recordFor(id: string, sources: { id: string }[]): SourceRecord | null {
    const saved = this.d.store.load<SourceRecord[]>('sources', []);
    const rec = saved.find((s) => s.id === id);
    if (rec) return rec;
    const s = sources.find((x) => x.id === id);
    return s ? ({ ...(s as object), secret_ref: null } as SourceRecord) : null;
  }

  /** Atualiza uma fonte; falhas viram aviso do núcleo (`source_fetch_failed`). */
  async fetchSource(source: SourceRecord): Promise<void> {
    if (this.inflight.has(source.id)) return;
    this.inflight.add(source.id);
    try {
      await this.d.loader.refresh(source);
    } catch (err) {
      const fx = this.d.core.dispatch({ type: 'source_fetch_failed', source_id: source.id });
      this.execute(fx);
      this.d.toast(this.d.failText(source.name, err instanceof Error ? err.message : String(err)));
    } finally {
      this.inflight.delete(source.id);
      this.d.onChange();
    }
  }

  isLoading(): boolean {
    return this.inflight.size > 0;
  }
}
