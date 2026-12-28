// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AltOfferGate } from '../src/core/source-gate';
import type { Ctx } from '../src/ui/ctx';
import { App } from '../src/ui/app';
import { OnboardingScreen } from '../src/ui/screens/onboarding';
import { SettingsScreen } from '../src/ui/screens/settings';
import * as strings from '../src/ui/strings';

vi.mock('qrcode', () => ({ default: { toDataURL: async () => 'data:qr' } }));

const ALL_CODES = [
  'removed',
  'auth',
  'forbidden',
  'rate_limited',
  'provider_down',
  'connection_limit',
  'server_closed',
  'playlist_invalid',
] as const;

class Node_ {
  children: Node_[] = [];
  className = '';
  textContent = '';
  innerHTML = '';
  style: Record<string, string> = {};
  attributes: Record<string, string> = {};
  classList = { toggle() {}, add() {}, remove() {} };
  get firstChild(): Node_ | null { return this.children[0] ?? null; }
  appendChild(c: Node_) { this.children.push(c); return c; }
  removeChild(c: Node_) { this.children = this.children.filter(x => x !== c); return c; }
  addEventListener() {}
  setAttribute(k: string, v: string) { this.attributes[k] = v; }
  all(): Node_[] { return [this as Node_].concat(...this.children.map(c => c.all())); }
}

beforeEach(() => {
  vi.stubGlobal('document', {
    createElement: () => new Node_(),
    createTextNode: (s: string) => Object.assign(new Node_(), { textContent: s }),
    getElementById: () => null,
    querySelectorAll: () => [],
  });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  strings.setLang('en');
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('stored source diagnosis keys', () => {
  it('shared helper resolves every stored diagnosis code directly without re-diagnosing', () => {
    const raw = { diagnostic_key: () => 'unknown', sanitize_source_error: (s: string) => s };
    const helper = (strings as unknown as Record<string, (...a: unknown[]) => string>);
    expect(typeof helper.resolveSourceDiagnosis).toBe('function');
    expect(typeof helper.resolveSourceErrorMessage).toBe('function');
    for (const code of ALL_CODES) {
      expect(helper.resolveSourceDiagnosis(raw, code)).toBe(code);
      const msg = helper.resolveSourceErrorMessage(raw, code, 'first.import_failed_hint');
      expect(msg).toBe(strings.tr('diagnosis.' + code));
      expect(msg).not.toBe(strings.tr('diagnosis.unknown'));
      expect(msg).not.toBe(strings.tr('first.import_failed_hint'));
    }
  });

  it('keeps the diagnosis reason on OnboardingScreen for all codes', () => {
    for (const code of ALL_CODES) {
      const storeData = new Map<string, unknown>([['fetched', {}], ['source_errors', { s1: code }]]);
      const state = { sources: [] as { id: string; name: string }[] };
      const ctx = {
        relay: undefined,
        store: {
          load: <T,>(k: string, fb: T) => (storeData.has(k) ? (storeData.get(k) as T) : fb),
          save: (k: string, v: unknown) => { storeData.set(k, v); return true; },
        },
        core: {
          raw: {
            t: (k: string) => k,
            diagnostic_key: () => 'unknown',
            sanitize_source_error: (s: string) => s,
            profiles: () => JSON.stringify({ active: 'p', profiles: [{ id: 'p', child: false }] }),
          },
        },
        snap: () => ({ onboarding: { step: 'welcome', title: '', body: '', last: false }, sources: state.sources }),
        dispatch: vi.fn(),
        toast: vi.fn(),
        savePrefs: vi.fn(),
      } as unknown as Ctx;
      const screen = new OnboardingScreen(ctx, vi.fn(), undefined, vi.fn());
      state.sources = [{ id: 's1', name: 'Bad' }];
      screen.refresh();
      const texts = (screen.el as unknown as Node_).all().map(n => n.textContent);
      expect(texts).toContain(strings.tr('diagnosis.' + code));
    }
  });

  it('keeps the diagnosis reason in Settings playlist hint for all codes', () => {
    for (const code of ALL_CODES) {
      const storeData = new Map<string, unknown>([
        ['fetched', {}],
        ['source_errors', { s1: code }],
        ['source_results', {}],
      ]);
      const s = Object.create(SettingsScreen.prototype) as any;
      s.ctx = {
        store: { load: <T,>(k: string, fb: T) => (storeData.has(k) ? (storeData.get(k) as T) : fb) },
        core: {
          raw: {
            diagnostic_key: () => 'unknown',
            sanitize_source_error: (v: string) => v,
            source_counts: () => JSON.stringify({ live: 0, vod: 0, series: 0 }),
            source_enabled: () => true,
            source_health: () => 'error',
          },
        },
        snap: () => ({
          sources: [{ id: 's1', name: 'Bad', kind: 'm3u_url', url: 'http://example.com/a.m3u', refresh_hours: 12 }],
        }),
      };
      s.secIdx = 1;
      s.rows = [];
      s.sections = () => [{ id: 'sources', key: 'set.sources' }];
      s.buildRows();
      const rows = s.rows as { label: string; hint?: string }[];
      const row = rows.find(r => r.label === 'Bad');
      expect(row?.hint).toContain(strings.tr('diagnosis.' + code));
    }
  });

  it('keeps the diagnosis reason and gate eligibility in App alternative-server offer for all codes', () => {
    for (const code of ALL_CODES) {
      const app = Object.create(App.prototype) as any;
      const confirm = vi.fn();
      app.core = {
        snapshot: () => ({
          screen: 'home',
          sources: [{ id: 's1', name: 'Bad', kind: 'm3u_url', url: 'http://example.com/a.m3u' }],
        }),
        raw: {
          diagnostic_key: () => 'unknown',
          source_enabled: () => true,
        },
      };
      app.altOffers = new AltOfferGate();
      app.modal = { open: false, confirm };
      app.prefs = () => ({ altServers: {} });
      app.offerAltServer('s1', code, code);
      if (['forbidden', 'provider_down', 'server_closed'].includes(code)) {
        expect(confirm).toHaveBeenCalledTimes(1);
        expect(confirm.mock.calls[0][0]).toContain(strings.tr('diagnosis.' + code));
      } else {
        expect(confirm).not.toHaveBeenCalled();
      }
    }
  });

  it('onStatus done in Android thin shell toasts only first or user-started loads and skips epg.rematch', () => {
    vi.stubGlobal('location', { origin: 'https://appassets.androidplatform.net', protocol: 'https:', hostname: 'appassets.androidplatform.net' });
    vi.stubGlobal('window', { TarsioCore: { call: () => 'u' } });
    const storeData = new Map<string, unknown>([
      ['fetched', {}],
      ['source_errors', {}],
    ]);
    const toast = vi.fn();
    const rematch = vi.fn(async () => {});
    const app = Object.create(App.prototype) as any;
    app.core = {
      snapshot: () => ({ screen: 'home', sources: [{ id: 's1', name: 'Lista', kind: 'm3u_url', url: 'http://a/m3u' }] }),
      dispatch: () => [],
      raw: {},
    };
    app.store = {
      load: <T,>(k: string, fb: T) => (storeData.has(k) ? (storeData.get(k) as T) : fb),
      save: (k: string, v: unknown) => { storeData.set(k, v); return true; },
    };
    app.backgroundStages = { begin: vi.fn(), end: vi.fn() };
    app.stagePercent = { next: vi.fn(() => undefined), end: vi.fn() };
    app.altOffers = new AltOfferGate();
    app.persistUser = vi.fn();
    app.refresh = vi.fn();
    app.nowSec = () => 1000;
    app.epg = { rematch };
    app.toast = toast;
    app.recorder = null;
    app.exec = { execute: vi.fn() };
    app.manualRefreshes = new Set<string>();

    // First load: toasts, skips epg.rematch
    app.onStatus({ phase: 'done', sourceId: 's1', message: '' });
    expect(toast).toHaveBeenCalledTimes(1);
    expect(rematch).not.toHaveBeenCalled();

    // Automatic subsequent refresh: silent, skips epg.rematch
    toast.mockClear();
    app.onStatus({ phase: 'done', sourceId: 's1', message: '' });
    expect(toast).not.toHaveBeenCalled();
    expect(rematch).not.toHaveBeenCalled();

    // User-started refresh: toasts, skips epg.rematch
    app.dispatch({ type: 'refresh_source', id: 's1' });
    app.onStatus({ phase: 'done', sourceId: 's1', message: '' });
    expect(toast).toHaveBeenCalledTimes(1);
    expect(rematch).not.toHaveBeenCalled();
  });
});
