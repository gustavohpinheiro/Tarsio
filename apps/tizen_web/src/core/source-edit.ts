// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Edição de uma lista já cadastrada: campos preenchidos e aplicação dos valores (sem DOM, testável). */
import type { SourceRecord } from '../types';
import { normalizeAltServer } from './altserver';
import { REFRESH_ON_OPEN } from './storage';

export const URL_MASK = '***';

/**
 * URL para mostrar no formulário: senha/token em `password=`/`pass=`..., `usuario:senha@` e o trecho
 * de senha do caminho Xtream (`/live/USUARIO/SENHA/`) viram `***`. Sem segredo, o texto não muda.
 */
export function maskUrl(url: string): string {
  let out = url.replace(/^([a-z][a-z0-9+.-]*:\/\/[^/?#@]*?):[^/?#@]*@/i, `$1:${URL_MASK}@`);
  out = out.replace(/([?&;](?:password|passwd|pass|pwd|token|secret|apikey|api_key|key)=)[^&#]*/gi, `$1${URL_MASK}`);
  out = out.replace(/(\/(?:live|movie|series|timeshift)\/[^/?#]+\/)[^/?#]+(?=\/)/i, `$1${URL_MASK}`);
  return out;
}

export interface EditField {
  key: string;
  labelKey: string;
  type?: 'text' | 'password' | 'number' | 'url';
  value?: string;
  required?: boolean;
}

/**
 * Campos do formulário com os dados atuais. A senha guardada NUNCA entra em `value`: o campo
 * fica vazio e só vale se a pessoa digitar outra (`hasPass` só muda o rótulo e a obrigatoriedade).
 */
export function editFields(rec: SourceRecord, hasPass: boolean, alt: string | undefined): EditField[] {
  const xtream = rec.kind === 'xtream';
  const file = rec.kind === 'm3u_file';
  const out: EditField[] = [{ key: 'name', labelKey: 'form.name', required: true, value: rec.name }];
  if (!file) out.push({ key: 'url', labelKey: xtream ? 'form.server' : 'form.url', type: 'url', required: true, value: maskUrl(rec.url) });
  if (xtream) {
    out.push({ key: 'user', labelKey: 'form.user', required: true, value: rec.username ?? '' });
    out.push({ key: 'pass', labelKey: hasPass ? 'form.pass_keep' : 'form.pass', type: 'password', required: !hasPass });
  }
  if (rec.kind === 'm3u_url') out.push({ key: 'ua', labelKey: 'form.ua', value: rec.user_agent ?? '' });
  out.push({ key: 'hours', labelKey: 'form.refresh', type: 'number', value: String(rec.refresh_hours ?? REFRESH_ON_OPEN) });
  if (!file) out.push({ key: 'alt', labelKey: 'form.alt', value: alt ?? '' });
  return out;
}

export type EditResult =
  | { error: 'form.required' | 'set.refresh_invalid' | 'set.alt_bad' | 'set.url_masked' | 'set.pass_needed' }
  | { next: SourceRecord; secrets: Record<string, string>; alt: string | null | undefined };

/** Aplica os valores digitados. `alt` indefinido = lista de arquivo (sem servidor alternativo). */
export function applyEdit(rec: SourceRecord, v: Record<string, string>, secrets: Record<string, string>): EditResult {
  const xtream = rec.kind === 'xtream';
  const file = rec.kind === 'm3u_file';
  const hours0 = rec.refresh_hours ?? REFRESH_ON_OPEN;
  if (!v.name) return { error: 'form.required' };
  if (!file && !/^https?:\/\//i.test(v.url ?? '')) return { error: 'form.required' };
  // texto igual ao mostrado: nada mudou, vale a URL guardada (com os segredos); parcial com *** não vale
  const urlUnchanged = !file && v.url === maskUrl(rec.url);
  if (!file && !urlUnchanged && v.url.includes(URL_MASK)) return { error: 'set.url_masked' };
  if (xtream && !v.user) return { error: 'form.required' };
  if (!v.hours) return { error: 'set.refresh_invalid' };
  if (Number(v.hours) !== hours0 && ![0, 1, 6, 12, 24, 48].includes(Number(v.hours))) return { error: 'set.refresh_invalid' };
  const alt = file ? undefined : normalizeAltServer(v.alt);
  if (!file && v.alt && !alt) return { error: 'set.alt_bad' };
  const next: SourceRecord = { ...rec, name: v.name, refresh_hours: Number(v.hours) };
  const nextSecrets = { ...secrets };
  if (!file) next.url = urlUnchanged ? rec.url : xtream ? v.url.replace(/\/+$/, '') : v.url;
  if (xtream) {
    next.username = v.user;
    // outra conta: a senha guardada era da anterior e nunca pode ir a outro usuário
    if (v.user !== (rec.username ?? '') && !v.pass) return { error: 'set.pass_needed' };
    if (v.pass) {
      const ref = rec.secret_ref ?? 'src:' + rec.id;
      nextSecrets[ref] = v.pass;
      next.secret_ref = ref;
    } else if (!rec.secret_ref || !secrets[rec.secret_ref]) return { error: 'form.required' };
  }
  if (rec.kind === 'm3u_url') next.user_agent = v.ua || null;
  return { next, secrets: nextSecrets, alt };
}

/**
 * No casco fino o endereço mostrado vem sem a senha ou o token, que ficam no núcleo. Salvar um endereço diferente,
 * sem eles, apaga o que estava escondido: a pessoa tem de saber antes.
 */
export function losesHiddenSecret(shown: string, hidden: boolean, typed: string): boolean {
  if (!hidden || typed === maskUrl(shown)) return false;
  return !/\/\/[^/?#@]*:[^/?#@]*@|[?&;](?:password|passwd|pass|pwd|token|secret|apikey|api_key|key)=/i.test(typed);
}
