// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Listas, perfis/favoritos e transferência entre TVs. */

import {
  broadcastSourceToTvs,
  canUndo,
  emptyDrawer,
  isMarked,
  isUnreadable,
  pendingDeletions,
  removeFromDrawer,
  saveDrawerPayload,
  transferBetweenTvs,
  undoDeletion,
  type AccountDevice,
  type DrawerDeletion,
  type DrawerPayload,
  type DrawerProfile,
  type ExportedSource,
  type PanelSession,
  type WasmCore,
} from '../api';
import { t } from '../i18n';
import { confirmFor, errorText, go, invalid, offerUndo, reloadAfterConflict, rerender, run, state } from '../state';
import { button, emptyState, field, h, icon, segmented, selectField } from '../ui';
import { mascotUrl, noTv, pageHead, selectedTv, tvPicker } from './common';
import { canEdit, editedSource, editForm, leaveEdit, openEdit } from './edit-list';

function draftFor(session: PanelSession, dev: AccountDevice): DrawerPayload {
  const current = session.drawers[dev.id]?.payload;
  if (current) return JSON.parse(JSON.stringify(current)) as DrawerPayload;
  return emptyDrawer(dev.id, dev.name, Math.floor(Date.now() / 1000));
}

const randomId = (prefix: string): string => prefix + Array.from(crypto.getRandomValues(new Uint8Array(6)), (b) => b.toString(36).padStart(2, '0')).join('').slice(0, 10);

const unreadable = (session: PanelSession, dev: AccountDevice): boolean => isUnreadable(session, dev.id);

function commit(wasm: WasmCore, session: PanelSession, draft: DrawerPayload, done: string, after?: () => void): void {
  void run(t('common.saving'), async () => {
    await saveDrawerPayload(wasm, session, draft.device_id, draft);
    after?.();
    return done;
  });
}

const hasSynced = (dev: AccountDevice): boolean => dev.last_sync_at > 0;

const serverNow = (session: PanelSession, dev: AccountDevice): number => session.drawers[dev.id]?.updated_at || 0;

/** Itens que a TV ainda não apagou, com "Desfazer". */
function pendingList(wasm: WasmCore, session: PanelSession, dev: AccountDevice, marks: DrawerDeletion[]): HTMLElement | null {
  if (!marks.length) return null;
  return h(
    'ul',
    { class: 'rows pending-rows' },
    ...marks.map((mark) =>
      h(
        'li',
        { class: 'row-item' },
        h('div', { class: 'row-main' }, h('strong', { text: mark.name }), h('span', { class: 'status wait', text: t('del.waiting') })),
        canUndo(session.drawers[dev.id]!.payload!, mark)
          ? button(t('del.undo'), () => {
              const draft = draftFor(session, dev);
              undoDeletion(draft, mark);
              commit(wasm, session, draft, t('del.undone'));
            }, { kind: 'ghost', ariaLabel: `${t('del.undo')}: ${mark.name}`, id: `undo-${mark.id}` })
          : null
      )
    )
  );
}

const addTvAction = (): HTMLElement =>
  button(t('tv.add'), () => {
    go('tvs');
    state.addingTv = true;
    rerender();
    document.getElementById('f-tv-name')?.focus?.();
  }, { kind: 'primary', icon: 'plus' });

function hostOf(url: string): string {
  try {
    return new URL(url).host || url;
  } catch {
    return url;
  }
}

function sourceRow(wasm: WasmCore, session: PanelSession, dev: AccountDevice, source: ExportedSource): HTMLElement {
  const badge = source.kind === 'xtream' ? 'Xtream' : source.kind === 'm3u_file' ? t('list.kind_file') : 'M3U';
  const remove = button('', () => {
    void (async () => {
      // um rascunho aberto é perguntado antes; o da própria lista fecha com ela
      if (!(await leaveEdit(session))) return;
      const ok = await confirmFor(session, {
        title: t('list.delete_title', source.name),
        body: t(hasSynced(dev) ? 'list.delete_body' : 'list.delete_body_new'),
        confirm: t('common.delete'),
        danger: true,
      });
      if (!ok) return;
      const draft = draftFor(session, dev);
      removeFromDrawer(draft, 'source', source.id, hasSynced(dev), serverNow(session, dev));
      commit(wasm, session, draft, t('list.deleted'));
    })();
  }, { kind: 'ghost', icon: 'trash', ariaLabel: t('list.delete_label', source.name), id: `del-${source.id}` });
  return h(
    'li',
    { class: 'row-item' },
    h(
      'div',
      { class: 'row-main' },
      h('strong', { text: source.name }),
      h('span', { class: 'row-sub' }, h('span', { class: 'ell', text: `${badge} · ${hostOf(source.url)}` })),
      canEdit(source) ? null : h('span', { class: 'muted small', text: t('list.file_note') })
    ),
    canEdit(source)
      ? button(t('common.edit'), () => void openEdit(session, dev, source), { kind: 'ghost', ariaLabel: t('list.edit_title', source.name), id: `edit-${source.id}` })
      : null,
    remove
  );
}

function addSourceForm(wasm: WasmCore, session: PanelSession, dev: AccountDevice): HTMLElement {
  const xtream = state.form['list.kind'] === 'xtream';
  const name = field(state.form, 'list.name', t('list.name'), { placeholder: t('list.name_placeholder'), autocomplete: 'off' });
  const url = field(state.form, 'list.url', xtream ? t('list.server') : t('list.url'), {
    type: 'url',
    inputmode: 'url',
    placeholder: 'http://',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
  });
  const user = xtream ? field(state.form, 'list.user', t('list.user'), { autocomplete: 'off', autocapitalize: 'off' }) : null;
  const pass = xtream ? field(state.form, 'list.pass', t('list.pass'), { type: 'password', autocomplete: 'new-password' }, t('list.pass_hint')) : null;
  const others = session.index.devices.filter((d) => d.id !== dev.id && !unreadable(session, d));

  const form = h(
    'form',
    { class: 'card add-list', novalidate: true },
    h('h2', { text: t('list.add') }),
    segmented(
      t('list.kind'),
      xtream ? 'xtream' : 'm3u_url',
      [
        { value: 'm3u_url', label: t('list.kind_m3u') },
        { value: 'xtream', label: t('list.kind_xtream') },
      ],
      (kind) => {
        state.form['list.kind'] = kind;
        rerender();
      },
      'kind'
    ),
    name.el,
    url.el,
    user?.el,
    pass?.el,
    others.length
      ? h(
          'fieldset',
          { class: 'also' },
          h('legend', { text: t('list.also') }),
          ...others.map((d) => {
            const box = h('input', { type: 'checkbox', id: `also-${d.id}` });
            box.checked = state.form[`also.${d.id}`] === '1';
            box.addEventListener('change', () => {
              state.form[`also.${d.id}`] = box.checked ? '1' : '';
            });
            return h('label', { class: 'check', for: `also-${d.id}` }, box, h('span', { text: d.name }));
          })
        )
      : null,
    h('button', { type: 'submit', class: 'btn primary wide', id: 'add-list', text: t('list.add') })
  );

  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const listName = (state.form['list.name'] || '').trim();
    const listUrl = (state.form['list.url'] || '').trim();
    if (!listName) return invalid('list.name', 'list.need_name');
    if (!listUrl) return invalid('list.url', 'list.need_url');
    if (!/^https?:\/\/\S+$/i.test(listUrl)) return invalid('list.url', 'list.bad_url');
    const password = state.form['list.pass'] || '';
    const username = xtream ? (state.form['list.user'] || '').trim() || null : null;
    // O id acompanha a mesma lista entre tentativas: repetir depois de uma falha atualiza, não duplica.
    const signature = JSON.stringify([xtream, listUrl, username]);
    if (state.form['list.signature'] !== signature) {
      state.form['list.signature'] = signature;
      state.form['list.id'] = randomId('p_');
    }
    const source: ExportedSource = {
      id: state.form['list.id'],
      name: listName,
      kind: xtream ? 'xtream' : 'm3u_url',
      url: listUrl,
      username,
      secret_required: xtream && !password,
      secret: xtream && password ? password : null,
      refresh_hours: 24,
    };
    const targets = [dev.id, ...others.filter((d) => state.form[`also.${d.id}`] === '1').map((d) => d.id)];
    const names = (ids: string[]): string => ids.map((id) => session.index.devices.find((d) => d.id === id)?.name || id).join(', ');
    void run(t('common.saving'), async (alive) => {
      const { sent, failed } = await broadcastSourceToTvs(wasm, session, source, targets, alive);
      if (!alive()) return;
      if (failed.length) {
        const reason = errorText(failed[0].error);
        const where = names(failed.map((f) => f.id));
        const message = sent.length ? t('list.partial', names(sent), where, reason) : t('list.failed', where, reason);
        if (failed.some((f) => f.error.message === 'account.conflict')) await reloadAfterConflict();
        if (alive()) state.banner = { kind: 'err', text: message };
        return;
      }
      for (const key of Object.keys(state.form)) if (/^(list\.(name|url|user|pass|id|signature)|also\.)/.test(key)) delete state.form[key];
      return sent.length > 1 ? t('list.sent', sent.length) : t('list.saved');
    });
  });
  return form;
}

export function listsView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const dev = selectedTv();
  if (!dev) return h('div', null, pageHead(t('list.heading'), t('list.sub')), noTv(addTvAction()));
  const payload = session.drawers[dev.id]?.payload;
  const pending = pendingDeletions(payload, 'source');
  const sources = (payload?.config.sources || []).filter((s) => !pending.some((m) => isMarked(m, 'source', s)));
  const editing = editedSource(dev, sources);
  return h(
    'div',
    null,
    pageHead(t('list.heading'), t('list.sub')),
    tvPicker(),
    unreadable(session, dev)
      ? h('p', { class: 'card warn-text', text: t('tv.unreadable') })
      : h(
          'div',
          { class: 'split' },
          h(
            'div',
            { class: 'stack' },
            sources.length
              ? h('ul', { class: 'rows' }, ...sources.map((s) => sourceRow(wasm, session, dev, s)))
              : emptyState(mascotUrl, t('list.empty_title'), t('list.empty')),
            pendingList(wasm, session, dev, pending)
          ),
          editing ? editForm(wasm, session, dev, editing) : addSourceForm(wasm, session, dev)
        )
  );
}

const favoriteKind = (kind: string): string => {
  if (kind === 'live') return t('profile.fav_live');
  if (kind === 'movie' || kind === 'vod') return t('profile.fav_movie');
  if (kind === 'series') return t('profile.fav_series');
  return t('profile.fav_item');
};

type Favorite = DrawerProfile['favorites'][number];

const sameFavorite = (a: Favorite, b: Favorite): boolean => a.id === b.id && a.source_id === b.source_id && a.kind === b.kind;

/** Remove na hora e oferece "Desfazer", que devolve o favorito ao mesmo lugar. */
function removeFavorite(wasm: WasmCore, session: PanelSession, dev: AccountDevice, profileId: string, favorite: Favorite, byKeyboard: boolean): void {
  const draft = draftFor(session, dev);
  const target = draft.profiles.find((p) => p.id === profileId);
  const index = target ? target.favorites.findIndex((f) => sameFavorite(f, favorite)) : -1;
  if (!target || index < 0) return;
  target.favorites.splice(index, 1);
  target.favorites_cleared = !target.favorites.length;

  // Ainda a mesma conta, tela, TV e perfil, e o favorito continua faltando.
  const canRestore = (): boolean =>
    state.session === session &&
    state.page === 'profiles' &&
    selectedTv()?.id === dev.id &&
    Boolean(session.drawers[dev.id]?.payload?.profiles.some((p) => p.id === profileId && !p.favorites.some((f) => sameFavorite(f, favorite))));
  const undo = (event?: MouseEvent): void => {
    if (!canRestore()) return;
    const current = draftFor(session, dev);
    const profile = current.profiles.find((p) => p.id === profileId)!;
    profile.favorites.splice(index, 0, favorite);
    profile.favorites_cleared = false;
    let failed = false;
    void run(t('common.saving'), async () => {
      try {
        await saveDrawerPayload(wasm, session, current.device_id, current);
      } catch (e) {
        failed = true;
        throw e;
      }
      return t('del.undone');
    }).then(() => {
      // O erro já está no aviso; a oferta volta nele, sobre o conteúdo atual.
      if (!failed || !state.banner || !canRestore()) return;
      state.banner = { ...state.banner, toast: true, action: { label: t('del.undo'), run: undo }, focusAction: event?.detail === 0 };
      rerender();
    });
  };
  void run(t('common.saving'), async (alive) => {
    await saveDrawerPayload(wasm, session, draft.device_id, draft);
    if (alive()) offerUndo(t('profile.fav_removed', favorite.name || favorite.id), t('del.undo'), undo, byKeyboard);
  });
}

function profileCard(wasm: WasmCore, session: PanelSession, dev: AccountDevice, profile: DrawerProfile, position: number): HTMLElement {
  const change = (mutate: (p: DrawerProfile, draft: DrawerPayload) => void, done: string): void => {
    const draft = draftFor(session, dev);
    const target = draft.profiles.find((p) => p.id === profile.id);
    if (!target) return;
    mutate(target, draft);
    commit(wasm, session, draft, done);
  };
  const kids = h('input', { type: 'checkbox', role: 'switch', class: 'switch', id: `kids-${profile.id}` });
  kids.checked = profile.child;
  kids.addEventListener('change', () => change((p) => (p.child = kids.checked), t('profile.saved')));
  const n = profile.favorites.length;

  return h(
    'article',
    { class: 'section profile', 'aria-label': profile.name },
    h(
      'div',
      { class: 'profile-head' },
      h('span', { class: `avatar a${position % 4}`, 'aria-hidden': 'true', text: (profile.name.trim()[0] || '?').toUpperCase() }),
      h('div', { class: 'row-main' }, h('h2', { text: profile.name }), h('span', { class: 'muted small', text: n === 1 ? t('profile.favorites_one') : t('profile.favorites', n) })),
      button('', () => {
        void confirmFor(session, {
          title: t('profile.delete_title', profile.name),
          body: t(hasSynced(dev) ? 'profile.delete_body' : 'profile.delete_body_new'),
          confirm: t('common.delete'),
          danger: true,
        }).then((ok) => {
          if (ok) change((_p, draft) => removeFromDrawer(draft, 'profile', profile.id, hasSynced(dev), serverNow(session, dev)), t('profile.deleted'));
        });
      }, { kind: 'ghost', icon: 'trash', ariaLabel: `${t('common.delete')}: ${profile.name}`, id: `delprof-${profile.id}` })
    ),
    h('label', { class: 'check switch-line', for: `kids-${profile.id}` }, h('span', { text: t('profile.kids') }), kids),
    n
      ? h(
          'ul',
          { class: 'favs' },
          ...profile.favorites.map((fav) =>
            h(
              'li',
              null,
              h('span', { class: 'fav-star' }, icon('star')),
              h('span', { class: 'ell', text: fav.name || fav.id }),
              h('span', { class: 'muted small', text: favoriteKind(fav.kind) }),
              button('', (event) => removeFavorite(wasm, session, dev, profile.id, fav, event?.detail === 0), {
                kind: 'ghost',
                icon: 'close',
                ariaLabel: t('profile.fav_remove', fav.name || fav.id),
                id: `unfav-${profile.id}-${fav.id}`,
              })
            )
          )
        )
      : h('p', { class: 'muted small', text: t('profile.no_favorites') })
  );
}

export function profilesView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const dev = selectedTv();
  if (!dev) return h('div', null, pageHead(t('profile.heading'), t('profile.sub')), noTv(addTvAction()));
  const payload = session.drawers[dev.id]?.payload;
  const pending = pendingDeletions(payload, 'profile');
  const profiles = (payload?.profiles || []).filter((p) => !pending.some((m) => isMarked(m, 'profile', p)));
  const name = field(state.form, 'profile.name', t('profile.name'), { maxlength: '24', autocomplete: 'off' });
  const form = h('form', { class: 'card add-profile', novalidate: true }, h('h2', { text: t('profile.add') }), name.el, h('p', { class: 'hint', text: t('profile.favorites_warn') }), h('button', { type: 'submit', class: 'btn primary wide', text: t('profile.add') }));
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const value = (state.form['profile.name'] || '').trim();
    if (!value) return invalid('profile.name', 'profile.need_name');
    if (profiles.some((p) => p.name.trim().toLowerCase() === value.toLowerCase())) return invalid('profile.name', 'profile.exists');
    const draft = draftFor(session, dev);
    // recriar o perfil desiste de apagar o antigo de mesmo nome
    const old = pending.find((m) => m.name.trim().toLowerCase() === value.toLowerCase());
    if (old && canUndo(draft, old)) {
      undoDeletion(draft, old);
      commit(wasm, session, draft, t('del.undone'), () => delete state.form['profile.name']);
      return;
    }
    draft.profiles.push({ id: randomId('p_'), gid: randomId('g_') + randomId(''), name: value, child: false, favorites: [] });
    commit(wasm, session, draft, t('profile.added'), () => delete state.form['profile.name']);
  });
  return h(
    'div',
    null,
    pageHead(t('profile.heading'), t('profile.sub')),
    tvPicker(),
    unreadable(session, dev)
      ? h('p', { class: 'card warn-text', text: t('tv.unreadable') })
      : h(
          'div',
          { class: 'split' },
          h(
            'div',
            { class: 'stack' },
            ...(profiles.length
              ? profiles.map((p, i) => profileCard(wasm, session, dev, p, i))
              : [emptyState(mascotUrl, t('profile.empty_title'), t('profile.empty'))]),
            pendingList(wasm, session, dev, pending)
          ),
          form
        )
  );
}

type Scope = 'full' | 'sources' | 'profiles' | 'profile_favorites';

export function transferView(wasm: WasmCore, session: PanelSession): HTMLElement {
  const head = pageHead(t('transfer.heading'), t('transfer.sub'));
  const devices = session.index.devices;
  if (devices.length < 2) return h('div', null, head, emptyState(mascotUrl, t('transfer.need_two_title'), t('transfer.need_two'), addTvAction()));
  const sources = devices.filter((d) => session.drawers[d.id]?.payload);
  if (sources.length === 0) {
    return h('div', null, head, emptyState(mascotUrl, t('transfer.heading'), t('transfer.no_source'), button(t('nav.lists'), () => go('lists'), { kind: 'primary' })));
  }
  const from = selectField(state.form, 'tr.from', t('transfer.from'), sources.map((d) => ({ value: d.id, label: d.name })), rerender);
  const targets = devices.filter((d) => d.id !== state.form['tr.from'] && !unreadable(session, d));
  const to = selectField(state.form, 'tr.to', t('transfer.to'), targets.map((d) => ({ value: d.id, label: d.name })));
  const scope = (state.form['tr.scope'] || 'sources') as Scope;
  const names = (session.drawers[state.form['tr.from']]?.payload?.profiles || []).map((p) => p.name);
  const scopes: [Scope, string, string][] = [
    ['sources', 'transfer.sources', 'transfer.sources_hint'],
    ['profiles', 'transfer.profiles', 'transfer.profiles_hint'],
    ['profile_favorites', 'transfer.profile_favs', 'transfer.profile_favs_hint'],
    ['full', 'transfer.full', 'transfer.full_hint'],
  ];
  const form = h(
    'form',
    { class: 'transfer', novalidate: true },
    h('div', { class: 'from-to' }, from, h('span', { class: 'arrow' }, icon('transfer')), to),
    h(
      'fieldset',
      { class: 'choices' },
      h('legend', { text: t('transfer.scope') }),
      ...scopes.map(([value, label, hint]) => {
        const radio = h('input', { type: 'radio', name: 'scope', id: `scope-${value}`, value });
        radio.checked = scope === value;
        radio.addEventListener('change', () => {
          state.form['tr.scope'] = value;
          rerender();
        });
        return h('label', { class: 'choice', for: `scope-${value}` }, radio, h('span', null, h('strong', { text: t(label) }), h('span', { class: 'muted small', text: t(hint) })));
      })
    ),
    scope === 'profile_favorites'
      ? names.length
        ? selectField(state.form, 'tr.profile', t('transfer.profile_name'), names.map((n) => ({ value: n, label: n })))
        : h('p', { class: 'warn-text', text: t('transfer.no_profile') })
      : null,
    h('button', { type: 'submit', class: 'btn primary wide', id: 'transfer-run', disabled: scope === 'profile_favorites' && !names.length, text: t('transfer.run') })
  );
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const source = devices.find((d) => d.id === state.form['tr.from']);
    const target = devices.find((d) => d.id === state.form['tr.to']);
    if (!source || !target) return;
    void confirmFor(session, {
      title: t('transfer.confirm_title', source.name, target.name),
      body: t(scopes.find((s) => s[0] === scope)![2]),
      confirm: t('transfer.run'),
    }).then((ok) => {
      if (!ok) return;
      return run(t('common.saving'), async () => {
        const { skipped } = await transferBetweenTvs(wasm, session, target.id, source.id,
          scope === 'profile_favorites' ? { mode: scope, profile_name: state.form['tr.profile'] } : { mode: scope });
        return skipped.length ? `${t('transfer.done')} ${t('transfer.skipped', skipped.join(', '))}` : t('transfer.done');
      });
    });
  });
  return h('div', null, head, form);
}
