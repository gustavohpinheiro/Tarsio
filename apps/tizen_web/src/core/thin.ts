// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { Core } from './engine';
import { isNativeShell } from './net';
import type { EngineApi } from '../types';
import { parseDeviceClass, type DeviceClass } from './perf';

/**
 * "WebView fino": nos cascos Android e de computador o núcleo roda nativo (Rust + SQLite) e a página
 * não carrega o wasm, os Workers nem o catálogo. `window.TarsioCore.call(método, argsJson)` é uma ponte
 * síncrona (`@JavascriptInterface`) que implementa a superfície string/JSON do `EngineApi`.
 *
 * Protocolo da resposta (ver `iptv_ffi/src/web.rs`): um caractere de tipo seguido do valor —
 * `s` texto, `n` número, `b` booleano (`0`/`1`), `u` indefinido (método não implementado = neutro).
 */
export interface ThinBridge {
  call(method: string, argsJson: string): string;
}

export function thinBridge(): ThinBridge | null {
  if (!isNativeShell()) return null;
  const bridge = (window as unknown as { TarsioCore?: ThinBridge }).TarsioCore;
  return bridge && typeof bridge.call === 'function' ? bridge : null;
}

export function isThinShell(): boolean {
  return thinBridge() !== null;
}

function decode(reply: string): unknown {
  switch (reply.charAt(0)) {
    case 's': return reply.slice(1);
    case 'n': return Number(reply.slice(1));
    case 'b': return reply.charAt(1) === '1';
    // `x`: erro de perfil/PIN/parental. Lança como o wasm: a página não pode tratar a falha como sucesso
    case 'x': throw new Error(reply.slice(1));
    default: return undefined;
  }
}

const missing = new Set<string>();
/** Tempo gasto na ponte por método (medição; leia em window.__thinStats). */
const stats: Record<string, { n: number; ms: number; max: number }> = {};

/** Fila de legendas na própria página (é um objeto, não cabe na ponte de strings). */
class SubtitleQueue {
  private cues: { text: string; start: number; end: number }[] = [];
  add(text: string, start: number, end: number): void { this.cues.push({ text, start, end }); }
  text_at(position: number, delay: number): string {
    const t = position - delay;
    return this.cues.filter((c) => c.start <= t && t < c.end).map((c) => c.text).join(String.fromCharCode(10));
  }
  clear(): void { this.cues = []; }
  free(): void { this.cues = []; }
}

/**
 * No casco fino as listas e as senhas moram no núcleo nativo: a senha digitada vai na própria ação e sai do
 * armazenamento da página.
 */
export function thinSourceAction(
  source: { id: string; secret_ref?: string | null },
  secrets: Record<string, string>,
  content?: string
): { action: Record<string, unknown>; secretsChanged: boolean } {
  const action: Record<string, unknown> = { type: 'add_source', source };
  const ref = source.secret_ref || '';
  const secretsChanged = !!ref && Object.prototype.hasOwnProperty.call(secrets, ref);
  if (secretsChanged) {
    action.password = secrets[ref];
    delete secrets[ref];
  }
  if (content !== undefined) action.content = content;
  return { action, secretsChanged };
}

/** `EngineApi` cujo método qualquer vira uma chamada à ponte nativa (método ausente no nativo = `undefined`). */
export function createThinRaw(bridge: ThinBridge): EngineApi {
  (globalThis as unknown as { __thinStats?: typeof stats }).__thinStats = stats;
  return new Proxy({}, {
    get(_target, prop) {
      if (typeof prop !== 'string' || prop === 'then' || prop === 'free') return undefined;
      if (prop === 'subtitle_queue') return () => new SubtitleQueue();
      return (...args: unknown[]) => {
        const t0 = performance.now();
        const reply = bridge.call(prop, JSON.stringify(args));
        // ação recusada pelo nativo: a página mostra o motivo em vez de seguir como se tivesse dado certo
        if (prop === 'dispatch' && reply.charAt(0) === 'e') throw new Error(reply.slice(1).replace(/^dispatch: /, ''));
        const value = decode(reply);
        const st = (stats[prop] ??= { n: 0, ms: 0, max: 0 });
        const dt = performance.now() - t0;
        st.n += 1; st.ms += dt; if (dt > st.max) st.max = dt;
        if (value === undefined && !missing.has(prop)) { missing.add(prop); console.info('[thin] método neutro (não implementado no nativo): ' + prop); }
        return value;
      };
    },
  }) as unknown as EngineApi;
}

/** Núcleo da página fina: sem wasm, sem codec de blobs (o IndexedDB do catálogo não é usado). */
export function loadThinCore(bridge: ThinBridge): Core {
  return new Core(createThinRaw(bridge), () => '');
}

/** Perfil de memória do aparelho informado pelo casco nativo (`economy` em TV de pouca RAM) e sinalizadores de medição. */
export function thinDevice(bridge: ThinBridge): { cls: DeviceClass; flags: string[] } {
  try {
    const [cls, ...flags] = String(decode(bridge.call('device_profile', '[]')) ?? '').split(';');
    return { cls: parseDeviceClass(cls), flags };
  } catch {
    return { cls: 'normal', flags: [] };
  }
}

export function thinDeviceClass(bridge: ThinBridge): DeviceClass {
  return thinDevice(bridge).cls;
}

/**
 * URL da capa no casco fino: busca e redução pelo proxy nativo (a página nunca decodifica o original).
 * `w` em px CSS; o nativo recebe px de tela (x densidade, x escala do modo economia) e só reduz, nunca amplia.
 */
export function thinImageUrl(url: string, w: number, dpr: number, scale: number): string {
  if (!/^https?:\/\//i.test(url)) return url;
  const px = Math.max(16, Math.round(w * Math.max(1, dpr) * scale));
  return '/__proxy?url=' + encodeURIComponent(url) + '&w=' + px;
}

/** Marco de tempo para o logcat nativo (medição de abertura; o console da página não sai no build release). */
export function thinMark(name: string): void {
  try { thinBridge()?.call('mark', JSON.stringify([name])); } catch { /* sem ponte: nada a marcar */ }
}
