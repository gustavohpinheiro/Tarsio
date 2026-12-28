// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, expect, it, vi } from 'vitest';
import { App } from '../src/ui/app';
import { canPickLocalFile, SettingsScreen } from '../src/ui/screens/settings';

afterEach(() => vi.unstubAllGlobals());

it('a lista M3U de arquivo só é oferecida onde há seletor de arquivo', () => {
  vi.stubGlobal('location', { origin: 'http://localhost:5173' });
  expect(canPickLocalFile()).toBe(true);
  vi.stubGlobal('location', { origin: 'https://appassets.androidplatform.net' });
  expect(canPickLocalFile()).toBe(false);
  const open = vi.fn();
  vi.stubGlobal('window', { TarsioPlaylist: { open } });
  expect(canPickLocalFile()).toBe(true);
  const settings = Object.create(SettingsScreen.prototype) as any;
  settings.addM3uFile();
  expect(open).toHaveBeenCalledOnce();
  vi.stubGlobal('location', { origin: 'null' });
  vi.stubGlobal('window', { tizen: {} });
  expect(canPickLocalFile()).toBe(false);
});

it('seletor rápido de fonte mantém apenas M3U URL e Xtream como em d67394db (mesmo no desktop)', () => {
  vi.stubGlobal('location', { origin: 'http://tarsio.localhost', protocol: 'http:', hostname: 'tarsio.localhost' });
  vi.stubGlobal('document', {
    createElement: () => ({ className: '', style: {}, children: [], appendChild() {}, addEventListener() {}, setAttribute() {}, querySelectorAll: () => [], classList: { toggle() {}, add() {}, remove() {} } }),
    createTextNode: (t: string) => ({ textContent: t }),
    querySelectorAll: () => [],
  });
  const choose = vi.fn();
  const app = Object.create(App.prototype) as any;
  app.core = {
    snapshot: () => ({ sources: [] }),
    raw: { profiles: () => JSON.stringify({ active: 'p1', profiles: [{ id: 'p1', name: 'P', child: false }] }), recording_prefs: () => undefined, favorite_folders: () => '[]' },
  };
  app.store = { load: <T,>(_k: string, fb: T) => fb };
  app.prefs = () => ({});
  app.recorder = { isChildProfile: () => false, isRecordingEnabled: () => false };
  app.epg = { sources: () => [] };
  app.imdb = { state: { running: false } };
  app.tmdb = { state: { running: false } };
  app.modal = { choose };
  app.chooseSourceType();
  expect(choose).toHaveBeenCalledTimes(1);
  const values = (choose.mock.calls[0][1] as { value: string }[]).map(o => o.value);
  expect(values).toEqual(['m3u', 'xt']);
});
