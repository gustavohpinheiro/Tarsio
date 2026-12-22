// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import './styles.css';
import QRCode from 'qrcode';
import {
  buildOwnDataExport,
  changePanelPassword,
  configuredRelayUrl,
  createAccountFromPanel,
  deleteAccountFromPanel,
  fetchDrawerHistory,
  recoverPanelAccount,
  removeTvDevice,
  restoreDrawerHistoryVersion,
  rotateRecoveryCodePanel,
  saveDrawerPayload,
  signInPanel,
  transferBetweenTvs,
  broadcastSourceToTvs,
  type AccountDevice,
  type DrawerHistoryEntry,
  type DrawerPayload,
  type ExportedSource,
  type PanelSession,
  type PasswordStrength,
  type WasmCore,
} from './api';
import { detectLang, getLang, setLang, t, type Lang } from './i18n';

if (typeof document !== 'undefined') setLang(detectLang());

let wasmPromise: Promise<WasmCore> | null = null;
export function setWasmForTest(w: WasmCore | null): void {
  wasmPromise = w ? Promise.resolve(w) : null;
}
async function getWasm(): Promise<WasmCore> {
  if (!wasmPromise) {
    wasmPromise = (async () => {
      const mod = await import('./wasm/iptv_wasm.js');
      await mod.default();
      return new mod.Engine() as unknown as WasmCore;
    })();
  }
  return wasmPromise;
}

type AuthTab = 'signin' | 'create' | 'recover';
type PanelTab = 'tvs' | 'edit' | 'history' | 'transfer' | 'broadcast' | 'security' | 'lgpd';

export const state: {
  authTab: AuthTab;
  tab: PanelTab;
  session: PanelSession | null;
  pendingRecovery: { code: string; session: PanelSession } | null;
  selectedTvId: string;
  historyItems: DrawerHistoryEntry[];
  banner: { kind: 'ok' | 'err'; text: string } | null;
  showLgpdWhileOut: boolean;
  busy: boolean;
} = {
  authTab: 'signin',
  tab: 'tvs',
  session: null,
  pendingRecovery: null,
  selectedTvId: '',
  historyItems: [],
  banner: null,
  showLgpdWhileOut: false,
  busy: false,
};

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs?: Record<string, string | boolean | number> | null,
  ...children: (Node | string | null | undefined | false)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === false || v === null || v === undefined) continue;
      if (k === 'class') el.className = String(v);
      else if (k === 'text') el.textContent = String(v);
      else if (v === true) el.setAttribute(k, '');
      else el.setAttribute(k, String(v));
    }
  }
  for (const ch of children) {
    if (!ch) continue;
    el.appendChild(typeof ch === 'string' ? document.createTextNode(ch) : ch);
  }
  return el;
}

export function setBanner(kind: 'ok' | 'err', err: unknown): void {
  const raw = err instanceof Error ? err.message : String(err);
  const text = raw.includes('.') ? t(raw) : raw;
  state.banner = { kind, text };
}

function formatTs(ts: number): string {
  if (!ts) return t('tv.never');
  return new Date(ts * 1000).toLocaleString();
}

function ensureSelectedTv(): AccountDevice | null {
  if (!state.session || state.session.index.devices.length === 0) return null;
  const found = state.session.index.devices.find((d) => d.id === state.selectedTvId);
  if (found) return found;
  state.selectedTvId = state.session.index.devices[0].id;
  return state.session.index.devices[0];
}

function buildStrengthMeter(pwInput: HTMLInputElement, userInput: HTMLInputElement | null, wasm: WasmCore): HTMLElement {
  const fill = h('div', { class: 'meter-fill' });
  const label = h('div', { class: 'muted', text: t('auth.rule_hint') });
  const update = (): void => {
    const pw = pwInput.value;
    if (!pw) {
      fill.style.width = '0%';
      fill.className = 'meter-fill';
      label.textContent = t('auth.rule_hint');
      return;
    }
    const st = JSON.parse(wasm.account_password_strength(pw, userInput ? userInput.value : '')) as PasswordStrength;
    const pct = Math.min(100, Math.max(12, Math.round((st.score / Math.max(1, st.max_score)) * 100)));
    fill.style.width = `${pct}%`;
    fill.className = `meter-fill s${st.score}`;
    label.textContent = t('auth.strength', t('auth.level_' + st.level), st.score) + (st.accepted ? '' : ' — ' + t('auth.rule_hint'));
  };
  pwInput.addEventListener('input', update);
  if (userInput) userInput.addEventListener('input', update);
  return h('div', null, h('div', { class: 'meter' }, fill), label);
}

function renderHeader(): HTMLElement {
  const langs: { id: Lang; label: string }[] = [
    { id: 'pt', label: 'PT' },
    { id: 'en', label: 'EN' },
    { id: 'es', label: 'ES' },
  ];
  const langBtns = langs.map((l) => {
    const b = h('button', { class: getLang() === l.id ? 'active' : '', text: l.label });
    b.addEventListener('click', () => {
      setLang(l.id);
      if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
    });
    return b;
  });
  const rightBtns: HTMLElement[] = [...langBtns];
  if (state.session) {
    const out = h('button', { text: t('nav.signout') });
    out.addEventListener('click', () => {
      state.session = null;
      state.pendingRecovery = null;
      state.banner = null;
      if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
    });
    rightBtns.push(out);
  }
  return h(
    'header',
    { class: 'top' },
    h('div', null, h('h1', { text: t('app.title') }), h('div', { class: 'muted', text: t('app.subtitle') })),
    h('div', { class: 'row' }, ...rightBtns)
  );
}

async function renderPendingRecoveryView(root: HTMLElement): Promise<void> {
  if (!state.pendingRecovery) return;
  const { code, session } = state.pendingRecovery;
  const qrUrl = await QRCode.toDataURL(code, { width: 220, margin: 2 }).catch(() => '');
  const chk = h('input', { type: 'checkbox', style: 'width:auto;margin-right:8px' }) as HTMLInputElement;
  const contBtn = h('button', { class: 'primary', disabled: true, text: t('auth.enter_panel') }) as HTMLButtonElement;
  chk.addEventListener('change', () => {
    contBtn.disabled = !chk.checked;
  });
  contBtn.addEventListener('click', () => {
    state.session = session;
    state.pendingRecovery = null;
    if (state.tab !== 'security') state.tab = 'tvs';
    if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
  });
  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('auth.recovery_title') }),
      h('div', { class: 'code-box', text: code }),
      qrUrl ? h('img', { class: 'qr-img', src: qrUrl, alt: t('auth.recovery_title') }) : null,
      h('p', { class: 'muted', text: t('auth.recovery_warn') }),
      h('label', { class: 'row', style: 'margin:12px 0' }, chk, h('span', { text: t('auth.recovery_ack') })),
      contBtn
    )
  );
}

async function renderAuthView(root: HTMLElement, relayUrl: string, wasm: WasmCore): Promise<void> {
  if (state.pendingRecovery) {
    await renderPendingRecoveryView(root);
    return;
  }

  const tabs: { id: AuthTab; label: string }[] = [
    { id: 'signin', label: t('auth.signin') },
    { id: 'create', label: t('auth.create') },
    { id: 'recover', label: t('auth.recover') },
  ];
  const tabBar = h(
    'div',
    { class: 'tabs' },
    ...tabs.map((tb) => {
      const b = h('button', { class: state.authTab === tb.id && !state.showLgpdWhileOut ? 'active' : '', text: tb.label });
      b.addEventListener('click', () => {
        state.authTab = tb.id;
        state.showLgpdWhileOut = false;
        state.banner = null;
        if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
      });
      return b;
    }),
    (() => {
      const b = h('button', { class: state.showLgpdWhileOut ? 'active' : '', text: t('nav.lgpd') });
      b.addEventListener('click', () => {
        state.showLgpdWhileOut = !state.showLgpdWhileOut;
        if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
      });
      return b;
    })()
  );
  root.appendChild(tabBar);

  if (state.showLgpdWhileOut) {
    root.appendChild(h('div', { class: 'card' }, h('h2', { text: t('lgpd.title') }), h('div', { class: 'lgpd', text: t('lgpd.body') })));
    return;
  }

  const codeIn = state.authTab === 'recover' ? (h('input', { type: 'text', placeholder: 'XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX' }) as HTMLInputElement) : null;
  const userIn = h('input', { type: 'text', autocomplete: 'username' }) as HTMLInputElement;
  const pwIn = h('input', { type: 'password', autocomplete: state.authTab === 'signin' ? 'current-password' : 'new-password' }) as HTMLInputElement;
  const pw2In = state.authTab !== 'signin' ? (h('input', { type: 'password', autocomplete: 'new-password' }) as HTMLInputElement) : null;
  const submit = h('button', {
    class: 'primary',
    disabled: !relayUrl || state.busy,
    text: t(state.authTab === 'signin' ? 'auth.signin' : state.authTab === 'create' ? 'auth.create' : 'auth.recover'),
  });

  submit.addEventListener('click', () => {
    void (async () => {
      const u = userIn.value.trim();
      const p = pwIn.value;
      const c = codeIn ? codeIn.value.trim() : '';
      if (!u || !p || (codeIn && !c)) return;
      if (pw2In && pw2In.value !== p) {
        setBanner('err', 'auth.mismatch');
        await render();
        return;
      }
      state.busy = true;
      state.banner = null;
      await render();
      try {
        if (state.authTab === 'create') {
          const created = await createAccountFromPanel(wasm, relayUrl, u, p);
          state.pendingRecovery = { code: created.recoveryCode, session: created.session };
        } else if (state.authTab === 'signin') {
          state.session = await signInPanel(wasm, relayUrl, u, p);
          state.tab = 'tvs';
        } else {
          state.session = await recoverPanelAccount(wasm, relayUrl, c, u, p);
          state.tab = 'tvs';
        }
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  root.appendChild(
    h(
      'div',
      { class: 'card' },
      codeIn ? h('label', { class: 'field' }, h('span', { text: t('auth.recovery_code') }), codeIn) : null,
      h('label', { class: 'field' }, h('span', { text: t('auth.username') }), userIn),
      h('label', { class: 'field' }, h('span', { text: t('auth.password') }), pwIn),
      state.authTab !== 'signin' ? buildStrengthMeter(pwIn, userIn, wasm) : null,
      pw2In ? h('label', { class: 'field' }, h('span', { text: t('auth.password_confirm') }), pw2In) : null,
      h('div', { style: 'margin-top:12px' }, submit)
    )
  );
}

function renderTvsSection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  if (session.index.devices.length === 0) {
    root.appendChild(h('div', { class: 'card' }, h('p', { class: 'muted', text: t('tv.empty') })));
    return;
  }
  const cards = session.index.devices.map((dev) => {
    const loaded = session.drawers[dev.id];
    const editBtn = h('button', { class: 'primary', text: t('tv.edit') });
    editBtn.addEventListener('click', () => {
      state.selectedTvId = dev.id;
      state.tab = 'edit';
      if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
    });
    const histBtn = h('button', { text: t('tv.history') });
    histBtn.addEventListener('click', () => {
      state.selectedTvId = dev.id;
      state.tab = 'history';
      void (async () => {
        try {
          state.historyItems = await fetchDrawerHistory(session, dev.id);
        } catch (e) {
          setBanner('err', e);
          state.historyItems = [];
        }
        await render();
      })();
    });
    const rmBtn = h('button', { class: 'danger', text: t('tv.remove') });
    rmBtn.addEventListener('click', () => {
      if (!window.confirm(t('tv.remove_confirm', dev.name))) return;
      void (async () => {
        state.busy = true;
        await render();
        try {
          await removeTvDevice(wasm, session, dev.id);
          state.banner = null;
        } catch (e) {
          setBanner('err', e);
        } finally {
          state.busy = false;
          await render();
        }
      })();
    });
    return h(
      'div',
      { class: 'card' },
      h('h3', { text: dev.name }),
      h('div', { class: 'muted', text: `${t('tv.last_sync')}: ${formatTs(loaded?.updated_at || dev.last_sync_at)}` }),
      h('div', { class: 'muted', text: `${t('tv.version')}: ${loaded?.version || 0} | ${t('tv.clock')}: ${loaded?.logical_clock || 0}` }),
      loaded?.payload
        ? h(
            'div',
            { class: 'muted', text: `${t('edit.sources')}: ${loaded.payload.config.sources.length} | ${t('edit.profiles')}: ${loaded.payload.profiles.length}` }
          )
        : h('div', { class: 'muted', text: t('tv.create_drawer_first') }),
      h('div', { class: 'row', style: 'margin-top:12px' }, editBtn, histBtn, rmBtn)
    );
  });
  root.appendChild(h('div', { class: 'grid' }, ...cards));
}

function renderEditSection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  const dev = ensureSelectedTv();
  if (!dev) {
    root.appendChild(h('div', { class: 'card' }, h('p', { class: 'muted', text: t('tv.empty') })));
    return;
  }
  const select = h(
    'select',
    { style: 'max-width:320px;margin-bottom:14px' },
    ...session.index.devices.map((d) => h('option', { value: d.id, selected: d.id === dev.id, text: d.name }))
  ) as HTMLSelectElement;
  select.addEventListener('change', () => {
    state.selectedTvId = select.value;
    if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
  });
  root.appendChild(select);

  const cur = session.drawers[dev.id]?.payload;
  const draft: DrawerPayload = cur
    ? JSON.parse(JSON.stringify(cur))
    : {
        v: 1,
        device_id: dev.id,
        device_name: dev.name,
        logical_clock: 1,
        updated_at: Math.floor(Date.now() / 1000),
        config: { version: 1, sources: [], preferences: {} },
        profiles: [{ id: 'default', name: 'Padrão', child: false, favorites: [] }],
      };

  const commitDraft = async (): Promise<void> => {
    state.busy = true;
    await render();
    try {
      await saveDrawerPayload(wasm, session, dev.id, draft);
      state.banner = { kind: 'ok', text: t('edit.saved') };
    } catch (e) {
      setBanner('err', e);
    } finally {
      state.busy = false;
      await render();
    }
  };

  // Fontes IPTV
  const srcList = h('div');
  draft.config.sources.forEach((s, idx) => {
    const del = h('button', { class: 'danger', text: t('edit.delete') });
    del.addEventListener('click', () => {
      draft.config.sources.splice(idx, 1);
      void commitDraft();
    });
    srcList.appendChild(
      h('div', { class: 'list-item' }, h('span', { text: `${s.name} (${s.kind}) — ${s.url}` }), del)
    );
  });

  const sName = h('input', { type: 'text', placeholder: t('edit.source_name') }) as HTMLInputElement;
  const sKind = h(
    'select',
    null,
    h('option', { value: 'm3u_url', text: 'M3U URL' }),
    h('option', { value: 'xtream', text: 'Xtream' })
  ) as HTMLSelectElement;
  const sUrl = h('input', { type: 'url', placeholder: 'https://...' }) as HTMLInputElement;
  const sUser = h('input', { type: 'text', placeholder: t('edit.source_user') }) as HTMLInputElement;
  const sPass = h('input', { type: 'password', placeholder: t('edit.source_pass') }) as HTMLInputElement;
  const addSrcBtn = h('button', { class: 'primary', text: t('edit.add_source') });
  addSrcBtn.addEventListener('click', () => {
    if (!sName.value.trim() || !sUrl.value.trim()) return;
    const id = 'p_' + Math.random().toString(36).slice(2, 10);
    const kind = sKind.value === 'xtream' ? 'xtream' : 'm3u_url';
    const next: ExportedSource = {
      id,
      name: sName.value.trim(),
      kind,
      url: sUrl.value.trim(),
      username: kind === 'xtream' ? sUser.value.trim() || null : null,
      secret_required: kind === 'xtream' && !sPass.value,
      secret: kind === 'xtream' && sPass.value ? sPass.value : null,
      refresh_hours: 24,
    };
    draft.config.sources.push(next);
    void commitDraft();
  });

  // Perfis e favoritos
  const profList = h('div');
  draft.profiles.forEach((p, idx) => {
    const childBtn = h('button', { text: `${t('edit.child')}: ${p.child ? 'ON' : 'OFF'}` });
    childBtn.addEventListener('click', () => {
      p.child = !p.child;
      void commitDraft();
    });
    const rmProf = h('button', { class: 'danger', text: t('edit.delete') });
    rmProf.addEventListener('click', () => {
      if (draft.profiles.length <= 1) return;
      draft.profiles.splice(idx, 1);
      void commitDraft();
    });
    const favRows = p.favorites.map((fav, fIdx) => {
      const rmFav = h('button', { text: t('edit.fav_remove') });
      rmFav.addEventListener('click', () => {
        p.favorites.splice(fIdx, 1);
        void commitDraft();
      });
      return h('div', { class: 'list-item' }, h('span', { text: `${fav.name || fav.id} (${fav.kind || 'item'})` }), rmFav);
    });
    profList.appendChild(
      h(
        'div',
        { class: 'card' },
        h('div', { class: 'row' }, h('strong', { text: `${p.name} — ${t('edit.fav_count', p.favorites.length)}` }), childBtn, rmProf),
        ...favRows
      )
    );
  });

  const pName = h('input', { type: 'text', placeholder: t('edit.add_profile') }) as HTMLInputElement;
  const addProfBtn = h('button', { text: t('edit.add_profile') });
  addProfBtn.addEventListener('click', () => {
    const nm = pName.value.trim();
    if (!nm) return;
    draft.profiles.push({
      id: 'p_' + Math.random().toString(36).slice(2, 8),
      name: nm,
      child: false,
      favorites: [],
    });
    void commitDraft();
  });

  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: `${dev.name} — ${t('edit.sources')}` }),
      srcList,
      h('div', { class: 'grid', style: 'margin-top:12px' }, sName, sKind, sUrl, sUser, sPass),
      h('div', { style: 'margin-top:10px' }, addSrcBtn)
    )
  );
  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('edit.profiles') }),
      profList,
      h('div', { class: 'row', style: 'margin-top:10px' }, pName, addProfBtn)
    )
  );
}

function renderHistorySection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  const dev = ensureSelectedTv();
  if (!dev) {
    root.appendChild(h('div', { class: 'card' }, h('p', { class: 'muted', text: t('tv.empty') })));
    return;
  }
  const items = state.historyItems;
  const rows = items.length
    ? items.map((item) => {
        const btn = h('button', { class: 'primary', text: t('history.restore') });
        btn.addEventListener('click', () => {
          void (async () => {
            state.busy = true;
            await render();
            try {
              await restoreDrawerHistoryVersion(wasm, session, dev.id, item.id);
              state.banner = { kind: 'ok', text: t('history.restored') };
              state.historyItems = await fetchDrawerHistory(session, dev.id);
            } catch (e) {
              setBanner('err', e);
            } finally {
              state.busy = false;
              await render();
            }
          })();
        });
        return h(
          'div',
          { class: 'list-item' },
          h('span', { text: `v${item.version} (clock ${item.logical_clock}) — ${formatTs(item.replaced_at)} — ${item.bytes} B` }),
          btn
        );
      })
    : [h('p', { class: 'muted', text: t('history.empty') })];

  root.appendChild(h('div', { class: 'card' }, h('h2', { text: `${dev.name} — ${t('history.title')}` }), ...rows));
}

function renderTransferSection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  const devs = session.index.devices;
  if (devs.length < 2) {
    root.appendChild(h('div', { class: 'card' }, h('p', { class: 'muted', text: t('tv.empty') })));
    return;
  }
  const fromSel = h('select', null, ...devs.map((d) => h('option', { value: d.id, text: d.name }))) as HTMLSelectElement;
  const toSel = h('select', null, ...devs.map((d, i) => h('option', { value: d.id, selected: i === 1, text: d.name }))) as HTMLSelectElement;
  const scopeSel = h(
    'select',
    null,
    h('option', { value: 'full', text: t('transfer.full') }),
    h('option', { value: 'sources', text: t('transfer.sources') }),
    h('option', { value: 'profiles', text: t('transfer.profiles') }),
    h('option', { value: 'profile_favorites', text: t('transfer.profile_favs') })
  ) as HTMLSelectElement;
  const profInput = h('input', { type: 'text', placeholder: t('transfer.profile_name') }) as HTMLInputElement;
  const runBtn = h('button', { class: 'primary', text: t('transfer.run') });
  runBtn.addEventListener('click', () => {
    void (async () => {
      state.busy = true;
      await render();
      try {
        const mode = scopeSel.value;
        const scope =
          mode === 'full'
            ? ({ mode: 'full' } as const)
            : mode === 'sources'
              ? ({ mode: 'sources' } as const)
              : mode === 'profiles'
                ? ({ mode: 'profiles' } as const)
                : ({ mode: 'profile_favorites', profile_name: profInput.value.trim() } as const);
        await transferBetweenTvs(wasm, session, toSel.value, fromSel.value, scope);
        state.banner = { kind: 'ok', text: t('transfer.done') };
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('transfer.title') }),
      h('label', { class: 'field' }, h('span', { text: t('transfer.from') }), fromSel),
      h('label', { class: 'field' }, h('span', { text: t('transfer.to') }), toSel),
      h('label', { class: 'field' }, h('span', { text: t('transfer.scope') }), scopeSel),
      h('label', { class: 'field' }, h('span', { text: t('transfer.profile_name') }), profInput),
      runBtn
    )
  );
}

function renderBroadcastSection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  const sName = h('input', { type: 'text', placeholder: t('edit.source_name') }) as HTMLInputElement;
  const sKind = h(
    'select',
    null,
    h('option', { value: 'm3u_url', text: 'M3U URL' }),
    h('option', { value: 'xtream', text: 'Xtream' })
  ) as HTMLSelectElement;
  const sUrl = h('input', { type: 'url', placeholder: 'https://...' }) as HTMLInputElement;
  const sUser = h('input', { type: 'text', placeholder: t('edit.source_user') }) as HTMLInputElement;
  const sPass = h('input', { type: 'password', placeholder: t('edit.source_pass') }) as HTMLInputElement;

  const boxes: { id: string; el: HTMLInputElement }[] = session.index.devices.map((d) => ({
    id: d.id,
    el: h('input', { type: 'checkbox', checked: true, style: 'width:auto;margin-right:8px' }) as HTMLInputElement,
  }));
  const runBtn = h('button', { class: 'primary', text: t('broadcast.run') });
  runBtn.addEventListener('click', () => {
    void (async () => {
      const targets = boxes.filter((b) => b.el.checked).map((b) => b.id);
      if (!sName.value.trim() || !sUrl.value.trim() || targets.length === 0) return;
      const kind = sKind.value === 'xtream' ? 'xtream' : 'm3u_url';
      const src: ExportedSource = {
        id: 'b_' + Math.random().toString(36).slice(2, 10),
        name: sName.value.trim(),
        kind,
        url: sUrl.value.trim(),
        username: kind === 'xtream' ? sUser.value.trim() || null : null,
        secret_required: kind === 'xtream' && !sPass.value,
        secret: kind === 'xtream' && sPass.value ? sPass.value : null,
        refresh_hours: 24,
      };
      state.busy = true;
      await render();
      try {
        const count = await broadcastSourceToTvs(wasm, session, src, targets);
        state.banner = { kind: 'ok', text: t('broadcast.done', count) };
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('broadcast.title') }),
      h('label', { class: 'field' }, h('span', { text: t('edit.source_name') }), sName),
      h('label', { class: 'field' }, h('span', { text: t('edit.source_kind') }), sKind),
      h('label', { class: 'field' }, h('span', { text: t('edit.source_url') }), sUrl),
      h('label', { class: 'field' }, h('span', { text: t('edit.source_user') }), sUser),
      h('label', { class: 'field' }, h('span', { text: t('edit.source_pass') }), sPass),
      h('h3', { text: t('broadcast.targets') }),
      ...boxes.map((b, i) => h('label', { class: 'row', style: 'margin-bottom:6px' }, b.el, h('span', { text: session.index.devices[i].name }))),
      h('div', { style: 'margin-top:12px' }, runBtn)
    )
  );
}

function renderSecuritySection(root: HTMLElement, session: PanelSession, wasm: WasmCore): void {
  const pw1 = h('input', { type: 'password', autocomplete: 'new-password' }) as HTMLInputElement;
  const pw2 = h('input', { type: 'password', autocomplete: 'new-password' }) as HTMLInputElement;
  const changeBtn = h('button', { class: 'primary', text: t('sec.change_pw_btn') });
  changeBtn.addEventListener('click', () => {
    if (!pw1.value || pw1.value !== pw2.value) {
      setBanner('err', 'auth.mismatch');
      if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
      return;
    }
    void (async () => {
      state.busy = true;
      await render();
      try {
        await changePanelPassword(wasm, session, pw1.value);
        state.banner = { kind: 'ok', text: t('sec.pw_changed') };
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  const rotBtn = h('button', { text: t('sec.rotate_rec_btn') });
  rotBtn.addEventListener('click', () => {
    void (async () => {
      state.busy = true;
      await render();
      try {
        const res = await rotateRecoveryCodePanel(wasm, session);
        state.pendingRecovery = { code: res.recoveryCode, session };
        state.banner = { kind: 'ok', text: t('sec.rec_rotated') };
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  const exportBtn = h('button', { text: t('sec.export') });
  exportBtn.addEventListener('click', () => {
    const json = buildOwnDataExport(session);
    const blob = new Blob([json], { type: 'application/json' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `tarsio-conta-${session.username}.json`;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(a.href), 1500);
  });

  const deleteBtn = h('button', { class: 'danger', text: t('sec.delete_all') });
  deleteBtn.addEventListener('click', () => {
    if (!window.confirm(t('sec.delete_confirm'))) return;
    void (async () => {
      state.busy = true;
      await render();
      try {
        await deleteAccountFromPanel(session);
        state.session = null;
        state.banner = { kind: 'ok', text: t('sec.deleted') };
      } catch (e) {
        setBanner('err', e);
      } finally {
        state.busy = false;
        await render();
      }
    })();
  });

  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('sec.change_pw') }),
      h('label', { class: 'field' }, h('span', { text: t('sec.new_pw') }), pw1),
      buildStrengthMeter(pw1, null, wasm),
      h('label', { class: 'field' }, h('span', { text: t('auth.password_confirm') }), pw2),
      changeBtn
    )
  );
  root.appendChild(
    h(
      'div',
      { class: 'card' },
      h('h2', { text: t('sec.rotate_rec') }),
      h('p', { class: 'muted', text: t('sec.rotate_rec_hint') }),
      rotBtn
    )
  );
  root.appendChild(h('div', { class: 'card row' }, exportBtn, deleteBtn));
}

export async function render(): Promise<void> {
  const root = document.getElementById('app');
  if (!root) return;
  root.innerHTML = '';
  const shell = h('div', { class: 'shell' });
  shell.appendChild(renderHeader());

  const relayUrl = configuredRelayUrl();
  if (!relayUrl) {
    shell.appendChild(h('div', { class: 'banner err', text: t('app.no_relay') }));
  }
  if (state.banner) {
    shell.appendChild(h('div', { class: `banner ${state.banner.kind}`, text: state.banner.text }));
  }

  const wasm = await getWasm();
  if (state.pendingRecovery) {
    await renderPendingRecoveryView(shell);
    root.appendChild(shell);
    return;
  }
  if (!state.session) {
    await renderAuthView(shell, relayUrl, wasm);
    root.appendChild(shell);
    return;
  }

  const session = state.session;
  const navTabs: { id: PanelTab; label: string }[] = [
    { id: 'tvs', label: t('nav.tvs') },
    { id: 'edit', label: t('tv.edit') },
    { id: 'history', label: t('tv.history') },
    { id: 'transfer', label: t('nav.transfer') },
    { id: 'broadcast', label: t('nav.broadcast') },
    { id: 'security', label: t('nav.account') },
    { id: 'lgpd', label: t('nav.lgpd') },
  ];
  shell.appendChild(
    h(
      'div',
      { class: 'tabs' },
      ...navTabs.map((nt) => {
        const b = h('button', { class: state.tab === nt.id ? 'active' : '', text: nt.label });
        b.addEventListener('click', () => {
          state.tab = nt.id;
          state.banner = null;
          if (nt.id === 'history') {
            const dev = ensureSelectedTv();
            if (dev) {
              void fetchDrawerHistory(session, dev.id).then(
                (items) => {
                  state.historyItems = items;
                  if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
                },
                (e) => {
                  setBanner('err', e);
                  if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
                }
              );
              return;
            }
          }
          if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
        });
        return b;
      })
    )
  );

  if (state.tab === 'tvs') renderTvsSection(shell, session, wasm);
  else if (state.tab === 'edit') renderEditSection(shell, session, wasm);
  else if (state.tab === 'history') renderHistorySection(shell, session, wasm);
  else if (state.tab === 'transfer') renderTransferSection(shell, session, wasm);
  else if (state.tab === 'broadcast') renderBroadcastSection(shell, session, wasm);
  else if (state.tab === 'security') renderSecuritySection(shell, session, wasm);
  else shell.appendChild(h('div', { class: 'card' }, h('h2', { text: t('lgpd.title') }), h('div', { class: 'lgpd', text: t('lgpd.body') })));

  root.appendChild(shell);
}

if (typeof document !== 'undefined' && document.getElementById('app')) {
  void render();
}
