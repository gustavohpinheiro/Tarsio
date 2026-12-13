/** Configurações: fontes, EPG, player, controle parental, idioma/aparência, backup e sobre. */

import type { LogicalKey } from '../../input/keys';
import type { SourceRecord } from '../../types';
import { customDnsKind, DNS_MODES, type DnsMode } from '../../core/dns';
import { normalizeAltServer } from '../../core/altserver';
import { isTizen } from '../../core/platform';
import { randomSalt, type Secrets } from '../../core/storage';
import type { Ctx } from '../ctx';
import type { ModalBase } from '../modal';
import { clear, h } from '../dom';
import { MainScreen } from '../shell';
import { estimateMb } from '../../core/imdb';
import { TMDB_SITE } from '../../core/tmdb';
import { setLang, tr, type Lang } from '../strings';
import { VirtualView } from '../virtual';

export const APP_VERSION = '0.1.0';

interface Row {
  label: string;
  value?: string;
  hint?: string;
  run?: () => void;
  /** Tecla de cor (yellow = remover etc.). */
  color?: Partial<Record<LogicalKey, () => void>>;
  /** Texto corrido (instruções): quebra linha e não recebe foco. */
  note?: boolean;
}

type SectionId = 'sources' | 'epg' | 'imdb' | 'tmdb' | 'player' | 'network' | 'parental' | 'look' | 'backup' | 'about';

const SECTIONS: { id: SectionId; key: string }[] = [
  { id: 'sources', key: 'set.sources' },
  { id: 'epg', key: 'set.epg' },
  { id: 'imdb', key: 'imdb.title' },
  { id: 'tmdb', key: 'tmdb.title' },
  { id: 'player', key: 'set.player' },
  { id: 'network', key: 'set.network' },
  { id: 'parental', key: 'set.parental' },
  { id: 'look', key: 'set.language' },
  { id: 'backup', key: 'set.backup' },
  { id: 'about', key: 'set.about' },
];

const BUFFERS = [1000, 2500, 5000, 10000, 20000, 30000, 50000];

function newId(): string {
  return 's' + Date.now().toString(36) + Math.floor(Math.random() * 1296).toString(36);
}

function isHttp(url: string): boolean {
  return /^http:\/\//i.test(url.trim());
}

/**
 * Índice de foco da lista de linhas depois que ela é reconstruída (fonte adicionada/removida,
 * troca de seção...). Mantém a mesma linha (pelo rótulo) quando ela ainda existe; senão cai na
 * primeira linha acionável. `actionable[i]` diz se a linha i tem ação.
 */
export function realignRowFocus(prevLabels: string[], prevIdx: number, labels: string[], actionable: boolean[], sectionChanged: boolean): number {
  const first = Math.max(0, actionable.findIndex(Boolean));
  if (labels.length === 0) return 0;
  if (sectionChanged) return first;
  const prev = prevLabels[prevIdx];
  const same = prev === undefined ? -1 : labels.indexOf(prev);
  if (same >= 0) return same;
  const clamped = Math.min(Math.max(0, prevIdx), labels.length - 1);
  return actionable[clamped] ? clamped : first;
}

export class SettingsScreen extends MainScreen {
  private lastSec = -1;
  private secIdx = 0;
  private rowIdx = 0;
  private area: 'sections' | 'rows' = 'sections';
  private secEls: HTMLElement[] = [];
  private panel = h('div', { style: { flex: '1', minWidth: '0' } });
  private rows: Row[] = [];
  /** Resultado da última "Testar chave" (texto pronto; nunca contém a chave). */
  private tmdbTest: string | null = null;

  constructor(ctx: Ctx, section?: SectionId) {
    super(ctx, 'settings');
    if (section) this.secIdx = Math.max(0, SECTIONS.findIndex((s) => s.id === section));
    const list = h('div', { class: 'col', style: { width: '420px' } });
    SECTIONS.forEach((s, i) => {
      const el = h('div', { class: 'setting focusable', text: tr(s.key) });
      // mouse: passar por cima troca a seção; clicar entra nas linhas
      el.addEventListener('mouseenter', () => {
        this.enterContent();
        if (this.area === 'sections' && this.secIdx === i) return;
        this.area = 'sections';
        this.secIdx = i;
        this.buildRows();
        this.paint();
      });
      el.addEventListener('click', () => {
        this.secIdx = i;
        this.buildRows();
        if (this.rows.some((r) => r.run)) {
          this.area = 'rows';
          this.rowIdx = Math.max(0, this.rows.findIndex((r) => r.run));
        }
        this.paint();
      });
      this.secEls.push(el);
      list.appendChild(el);
    });
    this.content.appendChild(h('h1', { text: tr('nav.settings') }));
    this.content.appendChild(h('div', { class: 'cols', style: { height: '860px' } }, list, this.panel));
    this.buildRows();
    this.paint();
  }

  /** Texto do download estimado do que o botão faria agora. */
  private imdbEstimate(redo: boolean): string {
    const mb = estimateMb(this.ctx.imdb.userPlan(redo));
    return mb >= 700 ? tr('imdb.estimate_full') : mb > 0 ? tr('imdb.estimate_ratings') : tr('imdb.estimate_none');
  }

  /** Confirma (mostrando o tamanho do download) e inicia o trabalho. */
  private runImdb(redo: boolean): void {
    const plan = this.ctx.imdb.userPlan(redo);
    const go = () => {
      void this.ctx.imdb.run(plan).then(() => {
        const s = this.ctx.imdb.state;
        if (s.error) this.ctx.toast(s.error);
        else this.ctx.toast(tr(s.upToDate ? 'imdb.up_to_date' : 'imdb.done'));
        this.ctx.refresh();
      });
      this.refresh();
    };
    if (estimateMb(plan) >= 100) this.ctx.modal.confirm(this.imdbEstimate(redo) + '. ' + tr('imdb.attribution'), go, tr('common.ok'), true);
    else go();
  }

  /** Progresso do trabalho em curso (chamado pelo App a cada passo). */
  onImdb(): void {
    if (SECTIONS[this.secIdx].id === 'imdb') this.refresh();
  }

  /** Progresso da conferência pelas capas (chamado pelo App a cada passo). */
  onTmdb(): void {
    if (SECTIONS[this.secIdx].id === 'tmdb') this.refresh();
  }

  /** Pede a chave (campo mascarado, sem valor inicial) e a guarda no cofre de segredos. */
  private askTmdbKey(): void {
    const tm = this.ctx.tmdb;
    this.ctx.modal.form(tr(tm.hasKey() ? 'tmdb.key_replace' : 'tmdb.key_set'), [{ key: 'key', label: tr('tmdb.key_field'), type: 'password', required: true }], tr('common.save'), (v) => {
      if (!v.key.trim()) return tr('tmdb.key_empty');
      tm.setKey(v.key);
      this.tmdbTest = null;
      this.ctx.toast(tr('tmdb.key_saved'));
      this.refresh();
    });
  }

  private removeTmdbKey(): void {
    this.ctx.modal.confirm(tr('tmdb.key_remove') + '?', () => {
      this.ctx.tmdb.clearKey();
      this.tmdbTest = null;
      this.ctx.toast(tr('tmdb.key_removed'));
      this.refresh();
    });
  }

  private testTmdbKey(): void {
    this.tmdbTest = tr('tmdb.testing');
    this.refresh();
    void this.ctx.tmdb.testKey().then((r) => {
      this.tmdbTest = r.ok ? tr('tmdb.test_ok') : tr('tmdb.test_fail', r.error ?? '');
      this.refresh();
    });
  }

  private runTmdb(force: boolean): void {
    void this.ctx.tmdb.run(force).then(() => {
      const s = this.ctx.tmdb.state;
      this.ctx.toast(s.error ? s.error : tr('tmdb.done'));
      this.ctx.refresh();
    });
    this.refresh();
  }

  refresh(): void {
    this.buildRows();
    this.paint();
  }

  protected zoneChanged(): void {
    this.paint();
  }

  // ------------------------------------------------------------------ linhas

  private buildRows(): void {
    const snap = this.ctx.snap();
    const id = SECTIONS[this.secIdx].id;
    const rows: Row[] = [];
    const set = (patch: Record<string, unknown>) => this.ctx.dispatch({ type: 'set_settings', patch });
    switch (id) {
      case 'sources': {
        if (snap.sources.length === 0) rows.push({ label: tr('set.no_sources') });
        for (const s of snap.sources) {
          rows.push({
            label: s.name,
            value: s.kind === 'xtream' ? 'Xtream' : s.kind === 'm3u_file' ? 'M3U (arquivo)' : 'M3U',
            hint: tr('set.source_actions', s.name),
            run: () => this.sourceMenu(s.id, s.name),
            color: { yellow: () => this.removeSource(s.id, s.name) },
          });
        }
        rows.push({ label: '+ ' + tr('set.add_m3u_url'), run: () => this.addM3u() });
        if (!isTizen()) rows.push({ label: '+ ' + tr('set.add_m3u_file'), run: () => this.addM3uFile() });
        rows.push({ label: '+ ' + tr('set.add_xtream'), run: () => this.addXtream() });
        break;
      }
      case 'epg': {
        const p = this.ctx.prefs();
        rows.push({
          label: tr('set.epg_url'),
          value: p.epgUrl || p.epgAutoUrl || '—',
          run: () =>
            this.ctx.modal.form(tr('set.epg_url'), [{ key: 'url', label: 'URL', value: p.epgUrl, type: 'url' }], tr('common.save'), (v) => {
              this.ctx.savePrefs({ epgUrl: v.url });
              this.refresh();
            }),
        });
        rows.push({
          label: tr('set.epg_load'),
          run: () => {
            const u = this.ctx.prefs().epgUrl || this.ctx.prefs().epgAutoUrl;
            if (!u) return this.ctx.toast(tr('set.epg_url'));
            this.ctx.loader.refreshEpg(u).then(
              () => this.ctx.refresh(),
              (e) => this.ctx.toast('EPG: ' + (e instanceof Error ? e.message : String(e))),
            );
          },
        });
        rows.push({
          label: tr('set.epg_shift'),
          value: String(snap.settings.epg_shift_hours),
          run: () =>
            this.ctx.modal.form(tr('set.epg_shift'), [{ key: 'h', label: tr('set.epg_shift'), value: String(snap.settings.epg_shift_hours), type: 'number' }], tr('common.save'), (v) => {
              const n = Number(v.h.replace(',', '.'));
              if (!Number.isFinite(n) || n < -24 || n > 24) return tr('form.required');
              set({ epg_shift_hours: n });
              this.ctx.refresh();
            }),
        });
        rows.push({ label: tr('set.epg_status', snap.counts.epg_matched) });
        break;
      }
      case 'imdb': {
        const im = this.ctx.imdb;
        const st = im.state;
        const known = im.known();
        if (st.running) {
          const pct = Math.round(st.fraction * 100);
          rows.push({ label: tr(st.mode === 'ratings' ? 'imdb.running_ratings' : 'imdb.running_full', pct), note: true });
          rows.push({ label: tr('imdb.cancel'), run: () => im.cancel() });
        } else {
          rows.push({ label: tr('imdb.status', known, im.queue()), note: true });
          rows.push({
            label: tr(im.meta.updatedAt > 0 ? 'imdb.update' : 'imdb.fetch'),
            value: this.imdbEstimate(false),
            hint: tr('imdb.attribution'),
            run: () => this.runImdb(false),
          });
          rows.push({
            label: tr('imdb.redo'),
            hint: tr('imdb.redo_hint'),
            run: () => this.ctx.modal.confirm(tr('imdb.redo_hint'), () => this.runImdb(true), tr('imdb.redo')),
          });
          rows.push({
            label: tr('imdb.auto'),
            value: im.meta.auto ? tr('common.on') : tr('common.off'),
            run: () => {
              im.setAuto(!im.meta.auto);
              this.refresh();
            },
          });
          if (this.ctx.net.dev) {
            rows.push({
              label: tr('imdb.dev_dir'),
              value: this.ctx.prefs().imdbDir || '—',
              run: () =>
                this.ctx.modal.form(tr('imdb.dev_dir'), [{ key: 'dir', label: tr('imdb.dev_dir'), value: this.ctx.prefs().imdbDir ?? '', type: 'text' }], tr('common.save'), (v) => {
                  this.ctx.savePrefs({ imdbDir: v.dir.trim() });
                  this.refresh();
                }),
            });
          }
          if (st.error) rows.push({ label: tr('status.error', tr('imdb.title'), st.error), note: true });
          else if (st.upToDate) rows.push({ label: tr('imdb.up_to_date'), note: true });
          else if (im.meta.updatedAt > 0) rows.push({ label: tr('imdb.updated', new Date(im.meta.updatedAt * 1000).toLocaleDateString()), note: true });
        }
        if (isTizen()) rows.push({ label: tr('imdb.tizen_note'), note: true });
        rows.push({ label: tr('imdb.attribution'), note: true });
        rows.push({ label: tr('imdb.noncommercial'), note: true });
        break;
      }
      case 'tmdb': {
        const tm = this.ctx.tmdb;
        const st = tm.state;
        rows.push({ label: tr('tmdb.about'), note: true });
        if (!tm.supported) {
          rows.push({ label: tr('tmdb.unsupported'), note: true });
        } else if (st.running) {
          rows.push({
            label: st.phase === 'ratings' ? tr('tmdb.running_ratings') : tr('tmdb.running_checking', st.done, st.total),
            note: true,
          });
          rows.push({ label: tr('tmdb.cancel'), run: () => tm.cancel() });
        } else {
          const has = tm.hasKey();
          // a chave nunca é mostrada: só bolinhas
          rows.push({
            label: tr('tmdb.key'),
            value: has ? '••••••••' : '—',
            run: () => this.askTmdbKey(),
          });
          if (has) {
            rows.push({ label: tr('tmdb.key_remove'), run: () => this.removeTmdbKey(), color: { yellow: () => this.removeTmdbKey() } });
            rows.push({ label: tr('tmdb.test'), run: () => this.testTmdbKey() });
            if (this.tmdbTest) rows.push({ label: this.tmdbTest, note: true });
            const c = tm.counts;
            rows.push({ label: tr('tmdb.confirmed', c.confirmed), note: true });
            const q = tm.queueCount(tm.meta.all);
            if (q > 0) {
              const mins = Math.max(1, Math.ceil(tm.estimateSecs(q) / 60));
              rows.push({ label: tr('tmdb.estimate', q, mins), note: true });
            } else rows.push({ label: tr('tmdb.estimate_none'), note: true });
            rows.push({ label: tr('tmdb.run'), run: () => this.runTmdb(false) });
            rows.push({
              label: tr('tmdb.redo'),
              hint: tr('tmdb.redo_hint'),
              run: () => this.ctx.modal.confirm(tr('tmdb.redo_hint'), () => this.runTmdb(true), tr('tmdb.redo')),
            });
            rows.push({
              label: tr('tmdb.auto'),
              value: tm.meta.auto ? tr('common.on') : tr('common.off'),
              run: () => {
                tm.setAuto(!tm.meta.auto);
                this.refresh();
              },
            });
            rows.push({
              label: tr('tmdb.all'),
              value: tm.meta.all ? tr('common.on') : tr('common.off'),
              hint: tr('tmdb.all_hint'),
              run: () => {
                tm.setAll(!tm.meta.all);
                this.refresh();
              },
            });
          }
          if (st.error) rows.push({ label: tr('status.error', tr('tmdb.title'), st.error), note: true });
        }
        rows.push({ label: tr('tmdb.attribution'), note: true });
        rows.push({
          label: tr('tmdb.link'),
          value: tr('tmdb.link_hint'),
          run: () => {
            try {
              window.open(TMDB_SITE, '_blank', 'noopener');
            } catch {
              /* sem navegador (TV): o endereço fica visível ao lado */
            }
          },
        });
        break;
      }
      case 'player': {
        rows.push({
          label: tr('set.buffer'),
          value: `${snap.settings.buffer_ms / 1000} s`,
          run: () =>
            this.ctx.modal.choose(
              tr('set.buffer'),
              BUFFERS.map((b) => ({ label: `${b / 1000} s`, value: b, selected: b === snap.settings.buffer_ms })),
              (b) => {
                set({ playback: { buffer_ms: b } });
                this.ctx.refresh();
              },
            ),
        });
        rows.push({
          label: tr('set.passthrough'),
          value: snap.settings.audio_passthrough ? tr('common.on') : tr('common.off'),
          run: () => {
            set({ playback: { audio_passthrough: !snap.settings.audio_passthrough } });
            this.ctx.refresh();
          },
        });
        const ua = this.ctx.prefs().userAgent;
        rows.push({
          label: tr('set.user_agent'),
          value: ua || '—',
          run: () =>
            this.ctx.modal.form(tr('set.user_agent'), [{ key: 'ua', label: 'User-Agent', value: ua }], tr('common.save'), (v) => {
              this.ctx.savePrefs({ userAgent: v.ua });
              this.refresh();
            }),
        });
        break;
      }
      case 'network': {
        const p = this.ctx.prefs();
        const names: Record<DnsMode, string> = { system: tr('set.dns_system'), google: tr('set.dns_google'), cloudflare: tr('set.dns_cloudflare'), custom: tr('set.dns_custom') };
        rows.push({
          label: tr('set.dns'),
          value: names[p.dnsMode] + (p.dnsMode === 'custom' && p.dnsCustom ? ` (${p.dnsCustom})` : ''),
          run: () =>
            this.ctx.modal.choose(
              tr('set.dns'),
              DNS_MODES.map((m) => ({ label: names[m], value: m, selected: m === p.dnsMode })),
              (m) => {
                if (m === 'custom') this.askCustomDns();
                else {
                  this.ctx.savePrefs({ dnsMode: m });
                  this.refresh();
                }
              },
            ),
        });
        if (p.dnsMode === 'custom') rows.push({ label: tr('set.dns_custom_value'), value: p.dnsCustom || '—', run: () => this.askCustomDns() });
        if (this.ctx.net.dev) rows.push({ label: tr('set.dns_dev_help'), note: true });
        else {
          rows.push({ label: tr('set.dns_tv_help1'), note: true });
          rows.push({ label: tr('set.dns_tv_help2'), note: true });
          rows.push({ label: tr('set.dns_tv_help3'), note: true });
        }
        break;
      }
      case 'parental': {
        if (!snap.has_pin) {
          rows.push({ label: tr('set.pin_set'), run: () => this.setPin() });
        } else {
          rows.push({ label: snap.unlocked ? tr('set.pin_lock') : tr('set.pin_unlock'), run: () => this.toggleLock() });
          rows.push({ label: tr('set.pin_change'), run: () => this.withPin(() => this.setPin()) });
          rows.push({ label: tr('set.pin_cats'), run: () => this.withPin(() => this.lockCategories()) });
          rows.push({ label: tr('set.pin_remove'), run: () => this.withPin(() => this.removePin()) });
        }
        break;
      }
      case 'look': {
        rows.push({
          label: tr('set.language'),
          value: snap.settings.language,
          run: () =>
            this.ctx.modal.choose(
              tr('set.language'),
              (['pt-BR', 'en', 'es'] as Lang[]).map((l) => ({ label: l === 'pt-BR' ? 'Português (Brasil)' : l === 'en' ? 'English' : 'Español', value: l, selected: l === snap.settings.language })),
              (l) => {
                this.ctx.dispatch({ type: 'set_language', lang: l });
                setLang(l);
                this.ctx.go('settings');
              },
            ),
        });
        rows.push({
          label: tr('set.light'),
          value: snap.settings.light_mode ? tr('common.on') : tr('common.off'),
          hint: tr('set.light_hint2'),
          run: () => {
            this.ctx.dispatch({ type: 'set_light_mode', on: !snap.settings.light_mode });
            this.ctx.refresh();
          },
        });
        rows.push({
          label: tr('set.reopen_live'),
          value: this.ctx.prefs().reopenLastLive ? tr('common.on') : tr('common.off'),
          run: () => {
            this.ctx.savePrefs({ reopenLastLive: !this.ctx.prefs().reopenLastLive });
            this.refresh();
          },
        });
        break;
      }
      case 'backup': {
        rows.push({ label: tr('set.export'), run: () => this.exportConfig() });
        rows.push({
          label: tr('set.import_url'),
          run: () =>
            this.ctx.modal.form(tr('set.import_url'), [{ key: 'url', label: 'URL', type: 'url', required: true }], tr('common.ok'), (v) => {
              this.ctx.net.fetchText(v.url, { timeoutMs: 20_000 }).then(
                (txt) => this.importConfig(txt),
                (e) => this.ctx.toast(String(e instanceof Error ? e.message : e)),
              );
            }),
        });
        rows.push({
          label: tr('set.import_last'),
          run: () => {
            const j = this.ctx.store.load<string>('backup', '');
            if (!j) this.ctx.toast(tr('common.none'));
            else this.importConfig(j);
          },
        });
        rows.push({ label: tr('set.backup_note') });
        break;
      }
      case 'about': {
        rows.push({ label: tr('set.version', APP_VERSION) });
        rows.push({
          label: tr('home.counts', { live: snap.counts.live, vod: snap.counts.vod, series: snap.counts.series }),
        });
        rows.push({ label: tr('set.clear_cache'), run: () => this.clearCache() });
        rows.push({ label: tr('imdb.attribution'), note: true });
        rows.push({ label: tr('imdb.noncommercial'), note: true });
        break;
      }
    }
    this.rowIdx = realignRowFocus(
      this.rows.map((r) => r.label),
      this.rowIdx,
      rows.map((r) => r.label),
      rows.map((r) => !!r.run),
      this.lastSec !== this.secIdx,
    );
    this.lastSec = this.secIdx;
    this.rows = rows;
  }

  private paint(): void {
    this.secEls.forEach((el, i) => {
      el.classList.toggle('focus', this.zone === 'content' && this.area === 'sections' && i === this.secIdx);
      el.style.color = i === this.secIdx ? 'var(--accent)' : '';
    });
    clear(this.panel);
    const box = h('div', { class: 'col', style: { height: '100%' } });
    this.rows.forEach((r, i) => box.appendChild(this.rowEl(r, i)));
    const cur = this.rows[this.rowIdx];
    if (this.area === 'rows' && cur?.hint) box.appendChild(h('div', { class: 'muted', style: { margin: '12px 8px', fontSize: '22px' }, text: cur.hint }));
    this.panel.appendChild(box);
  }

  /** Linha de configuração com ponteiro: passar por cima foca, clicar executa. */
  private rowEl(r: Row, i: number): HTMLElement {
    if (r.note) return h('div', { class: 'note', text: r.label });
    const focused = this.zone === 'content' && this.area === 'rows' && i === this.rowIdx;
    const line = h(
      'div',
      { class: 'setting focusable' + (focused ? ' focus' : '') },
      h('span', { class: 'ell', text: r.label }),
      h('span', { class: 'val ell', style: { maxWidth: '560px' }, text: r.value ?? '' }),
    );
    if (r.run) {
      line.addEventListener('mouseenter', () => {
        this.enterContent();
        if (this.area === 'rows' && this.rowIdx === i) return;
        this.area = 'rows';
        this.rowIdx = i;
        this.paint();
      });
      line.addEventListener('click', () => {
        this.area = 'rows';
        this.rowIdx = i;
        r.run?.();
        this.paint();
      });
    }
    return line;
  }

  // ------------------------------------------------------------------ ações

  /** OK na fonte: atualizar, servidor alternativo ou remover. */
  private sourceMenu(id: string, name: string): void {
    const alt = (this.ctx.prefs().altServers ?? {})[id];
    this.ctx.modal.choose<'refresh' | 'alt' | 'remove'>(
      `${tr('set.source_menu')}: ${name}`,
      [
        { label: tr('set.refresh_now'), value: 'refresh' },
        { label: tr('set.alt_edit') + (alt ? `  (${tr('set.alt_value', alt)})` : ''), value: 'alt' },
        { label: tr('common.remove'), value: 'remove' },
      ],
      (v) => {
        if (v === 'refresh') this.ctx.dispatch({ type: 'refresh_source', id });
        else if (v === 'alt') this.editAlt(id, name);
        else this.removeSource(id, name);
      },
    );
  }

  private setAlt(id: string, alt: string | null): void {
    const map = { ...(this.ctx.prefs().altServers ?? {}) };
    if (alt) map[id] = alt;
    else delete map[id];
    this.ctx.savePrefs({ altServers: map });
  }

  private editAlt(id: string, name: string): void {
    const cur = (this.ctx.prefs().altServers ?? {})[id] ?? '';
    this.ctx.modal.form(`${tr('set.alt_edit')} — ${name}`, [{ key: 'alt', label: tr('form.alt'), value: cur }], tr('common.save'), (v) => {
      const alt = normalizeAltServer(v.alt);
      if (v.alt && !alt) return tr('set.alt_bad');
      this.setAlt(id, alt);
      this.ctx.toast(tr('set.alt_saved'));
      this.refresh();
    });
  }

  private askCustomDns(): void {
    const p = this.ctx.prefs();
    this.ctx.modal.form(tr('set.dns_custom_value'), [{ key: 'v', label: tr('set.dns_custom_value'), value: p.dnsCustom, required: true }], tr('common.save'), (v) => {
      if (!customDnsKind(v.v)) return tr('set.dns_custom_bad');
      this.ctx.savePrefs({ dnsMode: 'custom', dnsCustom: v.v.trim() });
      this.refresh();
    });
  }

  private removeSource(id: string, name: string): void {
    this.ctx.modal.confirm(tr('confirm.remove', name), () => {
      this.setAlt(id, null);
      this.ctx.dispatch({ type: 'remove_source', id });
      this.ctx.loader.forget(id);
      const secrets = this.ctx.store.load<Secrets>('secrets', {});
      delete secrets['src:' + id];
      this.ctx.store.save('secrets', secrets);
      this.ctx.refresh();
    });
  }

  private commitSource(src: SourceRecord): void {
    this.ctx.dispatch({ type: 'add_source', source: src });
    this.ctx.refresh();
  }

  addM3u(): void {
    this.ctx.modal.form(
      tr('set.add_m3u_url'),
      [
        { key: 'name', label: tr('form.name'), required: true },
        { key: 'url', label: tr('form.url'), type: 'url', required: true },
        { key: 'ua', label: tr('form.ua') },
        { key: 'hours', label: tr('form.refresh'), type: 'number', value: '24' },
        { key: 'alt', label: tr('form.alt') },
      ],
      tr('form.submit'),
      (v) => {
        if (!/^https?:\/\//i.test(v.url)) return tr('form.required');
        const alt = normalizeAltServer(v.alt);
        if (v.alt && !alt) return tr('set.alt_bad');
        const id = newId();
        if (alt) this.setAlt(id, alt);
        this.commitSource({
          id,
          name: v.name,
          kind: 'm3u_url',
          url: v.url,
          username: null,
          secret_ref: null,
          user_agent: v.ua || null,
          refresh_hours: Number(v.hours) > 0 ? Number(v.hours) : null,
        });
      },
      isHttp('http://') ? tr('form.cleartext') : undefined,
    );
  }

  /** Arquivo local: em DEV por caminho do disco; fora da TV também por seletor de arquivo do navegador. */
  private addM3uFile(): void {
    const dev = this.ctx.net.dev;
    const fields = [{ key: 'name', label: tr('form.name'), required: true }];
    if (dev) fields.push({ key: 'path', label: tr('form.path'), required: false } as never);
    this.ctx.modal.form(tr('set.add_m3u_file'), fields, tr('form.submit'), (v) => {
      const id = newId();
      if (dev && v.path) {
        this.commitSource({ id, name: v.name, kind: 'm3u_file', url: v.path, username: null, secret_ref: null, user_agent: null, refresh_hours: null });
        return;
      }
      this.pickFile(id, v.name);
    });
  }

  private pickFile(id: string, name: string): void {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.m3u,.m3u8,.txt';
    input.style.display = 'none';
    input.onchange = () => {
      const f = input.files?.[0];
      if (!f) return;
      void f.arrayBuffer().then(async (buf) => {
        await this.ctx.loader.storeUpload(id, new Uint8Array(buf));
        this.commitSource({ id, name, kind: 'm3u_file', url: f.name, username: null, secret_ref: null, user_agent: null, refresh_hours: null });
      });
    };
    document.body.appendChild(input);
    input.click();
  }

  addXtream(): void {
    this.ctx.modal.form(
      tr('set.add_xtream'),
      [
        { key: 'name', label: tr('form.name'), required: true },
        { key: 'server', label: tr('form.server'), type: 'url', required: true },
        { key: 'user', label: tr('form.user'), required: true },
        { key: 'pass', label: tr('form.pass'), type: 'password', required: true },
        { key: 'hours', label: tr('form.refresh'), type: 'number', value: '24' },
        { key: 'alt', label: tr('form.alt') },
      ],
      tr('form.submit'),
      (v) => {
        if (!/^https?:\/\//i.test(v.server)) return tr('form.required');
        const alt = normalizeAltServer(v.alt);
        if (v.alt && !alt) return tr('set.alt_bad');
        const id = newId();
        if (alt) this.setAlt(id, alt);
        const ref = 'src:' + id;
        const secrets = this.ctx.store.load<Secrets>('secrets', {});
        secrets[ref] = v.pass;
        this.ctx.store.save('secrets', secrets);
        this.commitSource({
          id,
          name: v.name,
          kind: 'xtream',
          url: v.server.replace(/\/+$/, ''),
          username: v.user,
          secret_ref: ref,
          user_agent: null,
          refresh_hours: Number(v.hours) > 0 ? Number(v.hours) : null,
        });
      },
    );
  }

  // --------------------------------------------------------------- parental

  private withPin(then: () => void): void {
    this.ctx.modal.pin(tr('set.pin_unlock'), (pin) => {
      if (this.ctx.core.raw.unlock(pin)) {
        then();
        return;
      }
      return tr('set.pin_wrong');
    });
  }

  private setPin(): void {
    this.ctx.modal.pin(tr('set.pin_new'), (pin) => {
      try {
        this.ctx.core.raw.set_pin(pin, randomSalt());
        this.ctx.core.raw.unlock(pin);
        this.ctx.persistUser();
        this.ctx.refresh();
      } catch (e) {
        return String(e instanceof Error ? e.message : e);
      }
    });
  }

  private removePin(): void {
    this.ctx.core.raw.set_pin('', '');
    this.ctx.persistUser();
    this.ctx.refresh();
  }

  private toggleLock(): void {
    const snap = this.ctx.snap();
    if (snap.unlocked) {
      this.ctx.core.raw.lock_now();
      this.ctx.refresh();
    } else this.withPin(() => this.ctx.refresh());
  }

  private lockCategories(): void {
    const all: { label: string; id: string; locked: boolean }[] = [];
    for (const [k, key] of [['live', 'nav.live'], ['vod', 'nav.movies'], ['series', 'nav.series']] as const) {
      for (const c of this.ctx.core.categories(k)) all.push({ label: `${tr(key)} · ${c.name}`, id: c.id, locked: c.locked });
    }
    let idx = 0;
    const view = new VirtualView<(typeof all)[number]>({
      rowH: 60,
      viewportH: 700,
      render: (el, c) => {
        el.className = 'vcell row focusable';
        el.textContent = '';
        if (!c) return;
        el.appendChild(h('span', { class: 'name ell', text: (c.locked ? '🔒 ' : '☐ ') + c.label }));
      },
    });
    view.setData(all.length, (i) => all[i]);
    view.setFocus(0);
    view.setActive(true);
    const modal: ModalBase = {
      el: h('div', { class: 'modal' }, h('h2', { text: tr('set.pin_cats') }), view.el),
      onKey: (k) => {
        if (k === 'up') idx = Math.max(0, idx - 1);
        else if (k === 'down') idx = Math.min(all.length - 1, idx + 1);
        else if (k === 'ok' && all[idx]) {
          all[idx].locked = !all[idx].locked;
          this.ctx.core.raw.set_category_locked(all[idx].id, all[idx].locked);
          this.ctx.persistUser();
          view.refreshVisible();
        } else if (k === 'back') {
          this.ctx.modal.closeTop();
          return true;
        }
        view.setFocus(idx);
        return true;
      },
    };
    if (all.length === 0) {
      this.ctx.toast(tr('common.none'));
      return;
    }
    this.ctx.modal.show(modal);
  }

  // ----------------------------------------------------------------- backup

  private exportConfig(): void {
    const json = this.ctx.core.raw.export_config();
    this.ctx.store.save('backup', json);
    if (!isTizen() && typeof Blob !== 'undefined') {
      const a = document.createElement('a');
      a.href = URL.createObjectURL(new Blob([json], { type: 'application/json' }));
      a.download = 'tarsio-config.json';
      document.body.appendChild(a);
      a.click();
      a.remove();
    }
    this.ctx.toast(tr('set.exported'));
  }

  private importConfig(text: string): void {
    try {
      this.ctx.dispatch({ type: 'import_config', json: text });
      this.ctx.toast(tr('set.imported'));
    } catch (e) {
      this.ctx.toast(String(e instanceof Error ? e.message : e));
    }
  }

  private clearCache(): void {
    this.ctx.modal.confirm(tr('confirm.clear'), () => {
      for (const s of this.ctx.snap().sources) this.ctx.loader.forget(s.id);
      this.ctx.core.raw.clear_epg();
      this.ctx.toast(tr('set.exported').replace(/.*/, 'OK'));
      this.ctx.refresh();
    });
  }

  /** Próxima linha na direção `d`, pulando textos explicativos. */
  private stepRow(d: number): number {
    let i = this.rowIdx + d;
    while (i >= 0 && i < this.rows.length && this.rows[i].note) i += d;
    return i >= 0 && i < this.rows.length ? i : this.rowIdx;
  }

  // ------------------------------------------------------------------- teclas

  protected contentKey(k: LogicalKey): boolean {
    if (this.area === 'sections') {
      switch (k) {
        case 'up':
          this.secIdx = Math.max(0, this.secIdx - 1);
          this.buildRows();
          break;
        case 'down':
          this.secIdx = Math.min(SECTIONS.length - 1, this.secIdx + 1);
          this.buildRows();
          break;
        case 'right':
        case 'ok':
          if (this.rows.length > 0) {
            this.area = 'rows';
            this.buildRows();
            this.rowIdx = Math.max(0, this.rows.findIndex((r) => r.run)); // sempre começa na primeira linha acionável
          }
          break;
        default:
          return false;
      }
      this.paint();
      return true;
    }
    switch (k) {
      case 'up':
        this.rowIdx = this.stepRow(-1);
        break;
      case 'down':
        this.rowIdx = this.stepRow(1);
        break;
      case 'left':
      case 'back':
        this.area = 'sections';
        break;
      case 'ok':
        this.rows[this.rowIdx]?.run?.();
        break;
      default: {
        const fn = this.rows[this.rowIdx]?.color?.[k];
        if (!fn) return false;
        fn();
      }
    }
    this.paint();
    return true;
  }
}
