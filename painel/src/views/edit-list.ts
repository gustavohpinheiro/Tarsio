// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Edição de uma lista já cadastrada. O id não muda, e com ele o que a TV guarda da lista. */

import { saveDrawerPayload, type AccountDevice, type DrawerPayload, type ExportedSource, type PanelSession, type WasmCore } from '../api';
import { t } from '../i18n';
import { clearFieldErrors, confirmFor, discardEdit, invalid, rerender, run, state, type EditedList } from '../state';
import { button, field, fieldErrors, h } from '../ui';

const URL_MASK = '***';

/** Mesma regra do app: senha e token escritos no endereço aparecem como `***`. */
export function maskUrl(url: string): string {
  return url
    .replace(/^([a-z][a-z0-9+.-]*:\/\/[^/?#@]*?):[^/?#@]*@/i, `$1:${URL_MASK}@`)
    .replace(/([?&;](?:password|passwd|pass|pwd|token|secret|apikey|api_key|key)=)[^&#]*/gi, `$1${URL_MASK}`)
    .replace(/(\/(?:live|movie|series|timeshift)\/[^/?#]+\/)[^/?#]+(?=\/)/i, `$1${URL_MASK}`);
}

/** Uma lista de arquivo vive na TV: o que o painel mudasse nela seria ignorado. */
export const canEdit = (source: ExportedSource): boolean => source.kind !== 'm3u_file';

const shown = (source: ExportedSource): EditedList['base'] => ({ name: source.name, url: maskUrl(source.url), user: source.username || '' });

const server = (url: string): string => {
  try {
    return new URL(url).origin;
  } catch {
    return url;
  }
};

const account = (source: ExportedSource): string => `${source.url}\n${source.username || ''}`;

/** Há algo digitado que ainda não foi salvo. */
function unsaved(): boolean {
  if (!state.editing) return false;
  const { base } = state.editing;
  return Boolean(state.form['edit.pass']) || (['name', 'url', 'user'] as const).some((key) => (state.form[`edit.${key}`] ?? '') !== base[key]);
}

/**
 * Fecha a edição para se fazer outra coisa; com mudanças não salvas, pergunta antes.
 * `false` quando a pessoa prefere continuar editando.
 */
export async function leaveEdit(session: PanelSession): Promise<boolean> {
  if (!state.editing) return true;
  if (unsaved()) {
    const name = session.drawers[state.editing.tvId]?.payload?.config.sources.find((s) => s.id === state.editing!.sourceId)?.name;
    const ok = await confirmFor(session, {
      title: t('list.discard_title'),
      body: t('list.discard_body', name || state.editing.base.name),
      confirm: t('list.discard'),
      danger: true,
    });
    if (!ok) return false;
  }
  discardEdit();
  clearFieldErrors();
  rerender();
  return true;
}

export async function openEdit(session: PanelSession, dev: AccountDevice, source: ExportedSource): Promise<void> {
  if (state.editing?.sourceId === source.id && state.editing.tvId === dev.id) {
    state.focusField = 'edit.name';
    return rerender();
  }
  if (!(await leaveEdit(session))) return;
  clearFieldErrors();
  const base = shown(source);
  state.editing = { tvId: dev.id, sourceId: source.id, base, account: account(source) };
  state.form['edit.name'] = base.name;
  state.form['edit.url'] = base.url;
  state.form['edit.user'] = base.user;
  state.banner = null;
  state.focusField = 'edit.name';
  rerender();
}

function closeEdit(): void {
  if (!state.editing) return;
  state.focusId = `edit-${state.editing.sourceId}`;
  discardEdit();
  clearFieldErrors();
}

/** A lista em edição nesta TV; o rascunho some se a TV mudou ou a lista não existe mais. */
export function editedSource(dev: AccountDevice, sources: ExportedSource[]): ExportedSource | null {
  if (!state.editing) return null;
  const sameTv = state.editing.tvId === dev.id;
  const found = sameTv ? sources.find((s) => s.id === state.editing!.sourceId) : undefined;
  if (!found) {
    // nesta TV, só outro lugar tira a lista de baixo da edição: excluir por aqui fecha a edição antes
    if (sameTv) state.banner = { kind: 'err', text: t('list.gone', state.editing.base.name) };
    discardEdit();
    clearFieldErrors();
  }
  return found || null;
}

/** Campo que a pessoa não mexeu acompanha o que está salvo agora (a tela pode ter sido recarregada). */
function follow(source: ExportedSource): void {
  const editing = state.editing!;
  const { base } = editing;
  const current = shown(source);
  for (const key of ['name', 'url', 'user'] as const) {
    if (state.form[`edit.${key}`] === base[key]) state.form[`edit.${key}`] = current[key];
    base[key] = current[key];
  }
  if (editing.account === account(source)) return;
  editing.account = account(source);
  // a senha digitada era da conta anterior
  if (!state.form['edit.pass']) return;
  delete state.form['edit.pass'];
  fieldErrors['edit.pass'] = t('list.pass_cleared');
}

/** Outra conta ou outro servidor: a senha guardada nunca vai para lá. */
function needsNewPassword(source: ExportedSource): boolean {
  const typed = (state.form['edit.url'] || '').trim();
  if ((state.form['edit.user'] || '').trim() !== (source.username || '')) return true;
  return typed !== maskUrl(source.url) && server(typed.replace(/\/+$/, '')) !== server(source.url);
}

export function editForm(wasm: WasmCore, session: PanelSession, dev: AccountDevice, source: ExportedSource): HTMLElement {
  follow(source);
  const xtream = source.kind === 'xtream';
  const name = field(state.form, 'edit.name', t('list.name'), { autocomplete: 'off' });
  const url = field(state.form, 'edit.url', xtream ? t('list.server') : t('list.url'), {
    type: 'url',
    inputmode: 'url',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
  }, xtream ? t('list.other_provider') : undefined);
  const user = xtream ? field(state.form, 'edit.user', t('list.user'), { autocomplete: 'off', autocapitalize: 'off' }) : null;
  const passHint = (): string => t(needsNewPassword(source) ? 'list.need_new_pass' : source.secret ? 'list.pass_keep' : 'list.pass_hint');
  const pass = xtream
    ? field(state.form, 'edit.pass', t('list.pass'), { type: 'password', autocomplete: 'new-password' }, passHint(), true)
    : null;
  for (const input of pass ? [url.input, user!.input] : []) input.addEventListener('input', () => (pass!.hint!.textContent = passHint()));
  const elsewhere = session.index.devices.filter((d) => d.id !== dev.id && session.drawers[d.id]?.payload?.config.sources.some((s) => s.id === source.id));
  const cancel = (): void => {
    closeEdit();
    rerender();
  };

  const form = h(
    'form',
    { class: 'card', novalidate: true, 'aria-labelledby': 'edit-title' },
    h('h2', { id: 'edit-title', text: t('list.edit_title', source.name) }),
    h('p', { class: 'hint', text: `${t(xtream ? 'list.kind_xtream' : 'list.kind_m3u')}. ${t('list.kind_fixed')}` }),
    elsewhere.length ? h('p', { class: 'warn-text', text: t('list.edit_only_here', elsewhere.map((d) => d.name).join(', '), dev.name) }) : null,
    name.el,
    url.el,
    user?.el,
    pass?.el,
    h('div', { class: 'actions' }, h('button', { type: 'submit', class: 'btn primary', id: 'edit-save', text: t('list.save') }), button(t('common.cancel'), cancel, { id: 'edit-cancel' }))
  );
  form.addEventListener('keydown', (event) => {
    if ((event as KeyboardEvent).key === 'Escape' && !state.busy) cancel();
  });
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    if (state.session !== session) return;
    const listName = (state.form['edit.name'] || '').trim();
    const typed = (state.form['edit.url'] || '').trim();
    const username = (state.form['edit.user'] || '').trim();
    const password = state.form['edit.pass'] || '';
    if (!listName) return invalid('edit.name', 'list.need_name');
    if (!typed) return invalid('edit.url', 'list.need_url');
    if (!/^https?:\/\/\S+$/i.test(typed)) return invalid('edit.url', 'list.bad_url');
    // o endereço mostrado sem mudança vale o guardado; mexido em parte, não pode levar os `***`
    const keptUrl = typed === maskUrl(source.url);
    if (!keptUrl && typed.includes(URL_MASK)) return invalid('edit.url', 'list.url_masked');
    const listUrl = keptUrl ? source.url : xtream ? typed.replace(/\/+$/, '') : typed;
    if (xtream) {
      if (!username) return invalid('edit.user', 'list.need_user');
      if (needsNewPassword(source) && !password) return invalid('edit.pass', 'list.need_new_pass');
    }
    const next: ExportedSource = { ...source, name: listName, url: listUrl };
    if (xtream) next.username = username;
    if (xtream && password) {
      next.secret = password;
      next.secret_required = false;
    }
    if (JSON.stringify(next) === JSON.stringify(source)) return cancel();
    const draft = JSON.parse(JSON.stringify(session.drawers[dev.id]!.payload)) as DrawerPayload;
    draft.config.sources = draft.config.sources.map((s) => (s.id === source.id ? next : s));
    void run(t('common.saving'), async (alive) => {
      await saveDrawerPayload(wasm, session, dev.id, draft);
      if (!alive()) return;
      if (state.editing?.sourceId === source.id) closeEdit();
      return t('list.updated', listName);
    });
  });
  return form;
}
