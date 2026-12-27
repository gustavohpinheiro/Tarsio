// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Estado do painel, mensagens e o ciclo comum das ações (ocupado, erro, sucesso). */

import { refreshPanelSession, type DrawerHistoryEntry, type PanelSession, type WasmCore } from './api';
import type { Announcement } from './announcements';
import { hasText, t } from './i18n';
import { confirmDialog, fieldErrors, type ConfirmOptions } from './ui';

export type AuthTab = 'signin' | 'create' | 'recover';
export type Page = 'tvs' | 'lists' | 'profiles' | 'transfer' | 'account' | 'history' | 'privacy';

export interface Banner {
  kind: 'ok' | 'err';
  text: string;
  action?: { label: string; run: (event?: MouseEvent) => void };
  /** O foco vai para a ação no próximo desenho (quem usou o teclado não a perde). */
  focusAction?: boolean;
  /** Para o relógio do aviso enquanto ele tiver foco ou ponteiro em cima. */
  hold?: (source: 'focus' | 'pointer', on: boolean) => void;
  /** Aviso passageiro, visível onde a pessoa estiver. */
  toast?: boolean;
}

/** Lista aberta para edição; `base` é o que os campos mostravam. */
export interface EditedList {
  tvId: string;
  sourceId: string;
  base: { name: string; url: string; user: string };
  /** Endereço e usuário guardados: a senha digitada vale para eles. */
  account: string;
}

export const state: {
  authTab: AuthTab;
  page: Page;
  session: PanelSession | null;
  pendingRecovery: { code: string; session: PanelSession; remember: boolean } | null;
  selectedTvId: string;
  history: { items: DrawerHistoryEntry[]; loading: boolean };
  banner: Banner | null;
  busy: string | null;
  /** Muda a cada saída: o que uma ação iniciada antes devolver é descartado. */
  epoch: number;
  addingTv: boolean;
  /** Campo a focar no próximo desenho, depois de um erro nele. */
  focusField: string | null;
  /** Botão a focar no próximo desenho (volta de um formulário). */
  focusId: string | null;
  editing: EditedList | null;
  /** Valores dos formulários, para não se perderem quando a tela é redesenhada. */
  form: Record<string, string>;
  remember: boolean;
  rememberSupported: boolean;
  announcements: Announcement[];
} = {
  authTab: 'signin',
  page: 'tvs',
  session: null,
  pendingRecovery: null,
  selectedTvId: '',
  history: { items: [], loading: false },
  banner: null,
  busy: null,
  epoch: 0,
  addingTv: false,
  focusField: null,
  focusId: null,
  editing: null,
  form: {},
  remember: false,
  rememberSupported: false,
  announcements: [],
};

let renderer: () => void = () => undefined;
export function setRenderer(fn: () => void): void {
  renderer = fn;
}
export function rerender(): void {
  renderer();
}

/** Traduz um erro para linguagem comum; o que não for conhecido vira uma mensagem genérica. */
export function errorText(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err);
  if (hasText(raw)) return t(raw);
  if (err instanceof TypeError && /fetch|network|load failed/i.test(raw)) return t('err.offline');
  return t('err.generic');
}

export function setBanner(kind: 'ok' | 'err', err: unknown): void {
  state.banner = { kind, text: kind === 'ok' ? String(err) : errorText(err) };
}

/** Fecha a edição e apaga o que foi digitado nela (inclusive a senha). */
export function discardEdit(): void {
  state.editing = null;
  for (const key of ['name', 'url', 'user', 'pass']) delete state.form[`edit.${key}`];
}

export function clearFieldErrors(): void {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
  state.focusField = null;
}

/** Erro de preenchimento: aparece sob o campo, que recebe o foco. */
export function invalid(key: string, message: string): void {
  clearFieldErrors();
  fieldErrors[key] = t(message);
  state.focusField = key;
  state.banner = null;
  rerender();
}

export const UNDO_MS = 8000;

/** Aviso com "Desfazer", que some sozinho. */
export function offerUndo(text: string, label: string, undo: (event?: MouseEvent) => void, focusAction = false): void {
  const held = new Set<string>();
  let timer: ReturnType<typeof setTimeout>;
  const expire = (): void => {
    if (state.banner !== banner) return;
    state.banner = null;
    // só tira o aviso: redesenhar a tela moveria o cursor de quem está digitando
    document.querySelector?.('.banner.toast')?.remove?.();
  };
  const hold = (source: 'focus' | 'pointer', on: boolean): void => {
    if (on === held.has(source)) return;
    if (on) held.add(source);
    else held.delete(source);
    clearTimeout(timer);
    if (!held.size) timer = setTimeout(expire, UNDO_MS);
  };
  const banner: Banner = { kind: 'ok', text, action: { label, run: undo }, toast: true, focusAction, hold };
  state.banner = banner;
  timer = setTimeout(expire, UNDO_MS);
}

/** Pergunta antes de agir; a resposta só vale se a mesma sessão continuar aberta. */
export async function confirmFor(session: PanelSession, opts: ConfirmOptions): Promise<boolean> {
  return (await confirmDialog(opts)) && state.session === session;
}

/** Executa uma ação que fala com o servidor, mostrando o andamento e o resultado. */
export async function run(label: string, action: (alive: () => boolean) => Promise<string | void>): Promise<void> {
  if (state.busy) return;
  const epoch = state.epoch;
  const alive = (): boolean => state.epoch === epoch;
  state.busy = label;
  state.banner = null;
  clearFieldErrors();
  rerender();
  try {
    const done = await action(alive);
    if (done && alive()) setBanner('ok', done);
  } catch (e) {
    if (!alive()) return;
    setBanner('err', e);
    if (e instanceof Error && e.message === 'account.conflict') await reloadAfterConflict();
  } finally {
    if (alive()) {
      state.busy = null;
      rerender();
    }
  }
}

/** Depois de um conflito a tela é recarregada; se isso falhar, a mensagem não pode dizer que foi. */
export async function reloadAfterConflict(): Promise<void> {
  if (!state.session || !wasmForRefresh) return;
  try {
    await refreshPanelSession(wasmForRefresh, state.session);
  } catch {
    setBanner('err', new Error('account.conflict_stale'));
  }
}

let wasmForRefresh: WasmCore | null = null;
export function setRefreshWasm(wasm: WasmCore): void {
  wasmForRefresh = wasm;
}

/** Volta ao estado de quem não entrou. Os formulários são apagados (guardam senhas). */
export function resetSession(): void {
  state.epoch += 1;
  state.busy = null;
  state.session = null;
  state.pendingRecovery = null;
  state.form = {};
  state.editing = null;
  state.focusId = null;
  state.page = 'tvs';
  state.authTab = 'signin';
  state.selectedTvId = '';
  state.addingTv = false;
  state.history = { items: [], loading: false };
  state.remember = false;
  clearFieldErrors();
}

export function go(page: Page): void {
  state.page = page;
  state.banner = null;
  state.addingTv = false;
  discardEdit();
  clearFieldErrors();
  rerender();
  if (typeof document !== 'undefined') document.getElementById('page-title')?.focus?.();
}

export function formatDate(ts: number): string {
  if (!ts) return '—';
  return new Date(ts * 1000).toLocaleString(undefined, { dateStyle: 'short', timeStyle: 'short' });
}
