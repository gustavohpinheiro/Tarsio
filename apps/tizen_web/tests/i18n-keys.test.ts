// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Nenhuma tela pode mostrar uma chave no lugar do texto: confere as chaves literais e as montadas em tempo de execução. */
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { hasKey } from '../src/ui/strings';

const src = fileURLToPath(new URL('../src/', import.meta.url));
const rust = (file: string) => readFileSync(new URL('../../../codigo/crates/iptv_core/src/' + file, import.meta.url), 'utf8');

function sources(dir = src): { file: string; text: string }[] {
  return readdirSync(dir).flatMap(name => {
    const path = dir + name;
    if (statSync(path).isDirectory()) return name === 'wasm' ? [] : sources(path + '/');
    return name.endsWith('.ts') ? [{ file: path.slice(src.length), text: readFileSync(path, 'utf8') }] : [];
  });
}

/** Variantes de um enum do núcleo, como o serde as grava (snake_case). */
function variants(file: string, name: string): string[] {
  const body = new RegExp(`enum ${name} \\{([^}]*)\\}`).exec(rust(file))![1];
  return body.split('\n').map(line => /^\s*([A-Z]\w*)\s*,/.exec(line)?.[1]).filter((v): v is string => !!v)
    .map(v => v.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase());
}

const diagnosis = () => {
  const text = rust('diagnostics.rs');
  const body = text.slice(text.indexOf('pub fn diagnostic_key'), text.indexOf('#[cfg(test)]'));
  return Array.from(body.matchAll(/(?:=> |return )(?:Some\()?"([a-z_]+)"/g), m => m[1]);
};

/** Chaves montadas com `tr('prefixo' + valor)`: todos os valores possíveis de cada prefixo. */
const families: Record<string, string[]> = {
  'audio.eq_': ['flat', 'voice', 'bass', 'treble', 'cinema'],
  'audio.norm_': ['off', 'light', 'night'],
  'account.level_': ['weak', 'fair', 'good', 'strong'],
  'categories.': ['hide', 'show', 'up', 'down', 'top'],
  'diagnosis.': [...diagnosis(), 'unknown'],
  'epg.rule_': [...variants('epg.rs', 'MatchKind'), ...variants('epg.rs', 'MatchRule')],
  'filter.': ['normal', 'bw', 'sepia', 'warm', 'dim', 'all', 'unwatched', 'watched'],
  'guide.mod_': ['all', ...variants('epg_topics.rs', 'SportModality')],
  'imdb.sort.': ['default', 'rating', 'rating7'],
  'key.': ['up', 'down', 'left', 'right', 'ok', 'back', 'play_pause', 'play', 'pause', 'stop', 'ff', 'rw', 'ch_up', 'ch_down', 'red', 'green', 'yellow', 'blue', 'info', 'guide', 'menu', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'],
  'loading.': ['movies', 'series', 'route'],
  'nav.': ['home', 'live', 'movies', 'series', 'continue', 'watched', 'guide', 'favorites', 'recordings', 'search', 'settings'],
  'player.state_': ['idle', 'loading', 'buffering', 'playing', 'paused', 'ended', 'error'],
  'rec.status_': ['scheduled', 'recording', 'completed', 'stopped', 'failed'],
  'set.player_clock_': ['always', 'live', 'never'],
  'set.profile_': ['tizen', 'webos', 'android', 'pc'],
  'set.video_position_': ['auto', 'normal', 'compat'],
  'source.health.': ['working', 'stale', 'error', 'disabled'],
  'subtitle.': ['white', 'yellow', 'cyan', 'none', 'shadow', 'box'],
  'subtitle.size_': ['s', 'm', 'l', 'xl'],
};

describe('textos das telas', () => {
  const files = sources();

  it('toda chave literal existe', () => {
    const missing = files.flatMap(({ file, text }) => Array.from(text.matchAll(/\btr\('([\w.]+)'\s*[,)]/g), m => m[1])
      .filter(key => !hasKey(key)).map(key => `${file}: ${key}`));
    expect(missing).toEqual([]);
  });

  it('a regra de casamento do guia tem texto para todas as variantes e um genérico para as desconhecidas', () => {
    const rules = [...variants('epg.rs', 'MatchKind'), ...variants('epg.rs', 'MatchRule')];
    expect(rules).toEqual(expect.arrayContaining(['tvg_id', 'tvg_id_exact', 'tvg_id_normalized', 'xtream_stream_id', 'name_exact', 'name_stripped']));
    expect(hasKey('epg.rule_other')).toBe(true);
    const live = files.find(f => f.file.endsWith('screens/live.ts'))!.text;
    expect(live).toContain("'epg.rule_other'");
  });

  it('toda família montada em tempo de execução está declarada e completa', () => {
    const used = new Set(files.flatMap(({ text }) => Array.from(text.matchAll(/\btr\('([\w.]*[._])'\s*\+/g), m => m[1])));
    expect([...used].filter(prefix => !families[prefix])).toEqual([]);
    const missing = Object.keys(families).flatMap(prefix => families[prefix].map(value => prefix + value)).filter(key => !hasKey(key));
    expect(missing).toEqual([]);
  });
});
