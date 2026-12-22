// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Generates a demo XMLTV guide for the fictional channels of lista-demo.m3u.
// The schedule is built around "now", so the guide always has a programme airing at the moment.
// Programme titles are invented and generic: no real broadcaster, show or person is referenced.

import { fileURLToPath } from 'node:url';

const CHANNELS = {
  'tarsio.news': { name: 'Tarsio News Demo', category: 'News', slots: [
    ['Morning Briefing', 'A quick look at the day ahead with fictional headlines.', 60],
    ['World Report', 'Made-up stories from around an imaginary world.', 30],
    ['Market Minute', 'Numbers, charts and a lot of pretend analysis.', 30],
    ['Weather Desk', 'Sunny with a chance of demo screenshots.', 30],
    ['Evening Edition', 'The main bulletin of the fictional day.', 60],
  ] },
  'tarsio.nature': { name: 'Nature 24/7 Demo', category: 'Documentary', slots: [
    ['Forest at Dawn', 'Calm images of an imaginary forest waking up.', 60],
    ['Ocean Currents', 'A relaxing look at invented tides and reefs.', 90],
    ['Mountain Winds', 'Peaks, clouds and the sound of silence.', 60],
    ['Night Creatures', 'Who lives in the dark? Nobody real.', 60],
  ] },
  'tarsio.music': { name: 'Tarsio Music Demo', category: 'Music', slots: [
    ['Open Source Beats', 'Royalty-free ideas for a placeholder playlist.', 60],
    ['Acoustic Afternoon', 'Soft guitars that do not exist.', 90],
    ['Synth Hour', 'Imaginary synthesizers, 100% original.', 60],
    ['Chill Mix', 'A made-up mix to close the day.', 60],
  ] },
  'tarsio.kids': { name: 'Tarsio Kids Demo', category: 'Kids', slots: [
    ['Little Explorers', 'Cartoon adventures starring nobody in particular.', 30],
    ['Shape Friends', 'Squares, circles and triangles learn to share.', 30],
    ['Story Time', 'A bedtime story from a fictional book.', 30],
    ['Color Lab', 'Mixing paint on an imaginary table.', 60],
  ] },
  'tarsio.cinema': { name: 'Open Cinema Demo', category: 'Movies', slots: [
    ['Open Movie Matinee', 'An open-licensed short film, fictional listing.', 90],
    ['Silent Classics', 'Black and white stories without sound.', 120],
    ['Animation Night', 'Shorts made with free software.', 90],
    ['Late Feature', 'A public-domain feature, fictional listing.', 120],
  ] },
  'tarsio.sports': { name: 'Tarsio Sports Demo', category: 'Sports', slots: [
    ['Morning Run', 'An imaginary city marathon.', 60],
    ['Demo League Live', 'Team Cyan versus Team Amber, a very polite match.', 120],
    ['Sports Roundup', 'Scores from leagues that do not exist.', 30],
    ['Highlights Reel', 'The best moments of nothing in particular.', 60],
  ] },
  'tarsio.tech': { name: 'Tech Today Demo', category: 'Technology', slots: [
    ['Rust in Practice', 'Safe, fast and fictional code walkthroughs.', 60],
    ['Open Hardware Hour', 'Soldering irons and good intentions.', 60],
    ['Web Worker Weekly', 'Threads, messages and an invented newsletter.', 30],
    ['Release Notes', 'What is new in software that is not real.', 60],
  ] },
  'tarsio.retro': { name: 'Retro Classics Demo', category: 'Classics', slots: [
    ['Silent Railways', 'A black-and-white journey along invented tracks.', 60],
    ['Moonlight Serenade', 'Vintage imagery, original narration.', 60],
    ['Grand Hotel Hour', 'A costume drama from a parallel universe.', 90],
    ['Newsreel Revisited', 'Fictional news from a fictional past.', 30],
  ] },
};

const pad = (n) => String(n).padStart(2, '0');
const stamp = (d) => `${d.getUTCFullYear()}${pad(d.getUTCMonth() + 1)}${pad(d.getUTCDate())}${pad(d.getUTCHours())}${pad(d.getUTCMinutes())}${pad(d.getUTCSeconds())} +0000`;
const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Returns a XMLTV document covering [now - 8 h, now + 40 h]. Times are rounded to the half hour. */
export function gerarEpg(now = new Date()) {
  const half = 30 * 60 * 1000;
  const start = Math.floor((now.getTime() - 8 * 3600 * 1000) / half) * half;
  const end = now.getTime() + 40 * 3600 * 1000;
  const out = ['<?xml version="1.0" encoding="UTF-8"?>', '<tv generator-info-name="Tarsio demo guide">'];
  for (const [id, ch] of Object.entries(CHANNELS)) out.push(`  <channel id="${id}"><display-name>${esc(ch.name)}</display-name></channel>`);
  let seed = 7;
  for (const [id, ch] of Object.entries(CHANNELS)) {
    let t = start;
    let i = Math.abs(Math.floor(start / half) + seed++) % ch.slots.length;
    while (t < end) {
      const [title, desc, minutes] = ch.slots[i % ch.slots.length];
      const stop = t + minutes * 60 * 1000;
      out.push(`  <programme start="${stamp(new Date(t))}" stop="${stamp(new Date(stop))}" channel="${id}">`
        + `<title lang="en">${esc(title)}</title><desc lang="en">${esc(desc)}</desc><category lang="en">${esc(ch.category)}</category></programme>`);
      t = stop;
      i++;
    }
  }
  out.push('</tv>', '');
  return out.join('\n');
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  process.stdout.write(gerarEpg());
}
