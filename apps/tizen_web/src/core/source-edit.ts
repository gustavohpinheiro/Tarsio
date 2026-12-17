/** Edição de uma lista já cadastrada: campos preenchidos e aplicação dos valores (sem DOM, testável). */
import type { SourceRecord } from '../types';
import { normalizeAltServer } from './altserver';
import { REFRESH_ON_OPEN } from './storage';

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
  if (!file) out.push({ key: 'url', labelKey: xtream ? 'form.server' : 'form.url', type: 'url', required: true, value: rec.url });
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
  | { error: 'form.required' | 'set.refresh_invalid' | 'set.alt_bad' }
  | { next: SourceRecord; secrets: Record<string, string>; alt: string | null | undefined };

/** Aplica os valores digitados. `alt` indefinido = lista de arquivo (sem servidor alternativo). */
export function applyEdit(rec: SourceRecord, v: Record<string, string>, secrets: Record<string, string>): EditResult {
  const xtream = rec.kind === 'xtream';
  const file = rec.kind === 'm3u_file';
  const hours0 = rec.refresh_hours ?? REFRESH_ON_OPEN;
  if (!v.name) return { error: 'form.required' };
  if (!file && !/^https?:\/\//i.test(v.url ?? '')) return { error: 'form.required' };
  if (xtream && !v.user) return { error: 'form.required' };
  if (Number(v.hours) !== hours0 && ![0, 1, 6, 12, 24, 48].includes(Number(v.hours))) return { error: 'set.refresh_invalid' };
  const alt = file ? undefined : normalizeAltServer(v.alt);
  if (!file && v.alt && !alt) return { error: 'set.alt_bad' };
  const next: SourceRecord = { ...rec, name: v.name, refresh_hours: Number(v.hours) };
  const nextSecrets = { ...secrets };
  if (!file) next.url = xtream ? v.url.replace(/\/+$/, '') : v.url;
  if (xtream) {
    next.username = v.user;
    if (v.pass) {
      const ref = rec.secret_ref ?? 'src:' + rec.id;
      nextSecrets[ref] = v.pass;
      next.secret_ref = ref;
    } else if (!rec.secret_ref || !secrets[rec.secret_ref]) return { error: 'form.required' };
  }
  if (rec.kind === 'm3u_url') next.user_agent = v.ua || null;
  return { next, secrets: nextSecrets, alt };
}
