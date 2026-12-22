// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Mostra eventos do rastreamento que se sobrepõem às tarefas longas, sem imprimir dados da playlist.
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
for (const run of process.argv.slice(2).map(Number)) {
  const trace = JSON.parse(readFileSync(join(tmpdir(), `tarsio-boot-${run}.trace.json`)));
  const { tasks, offset } = JSON.parse(readFileSync(join(tmpdir(), `tarsio-boot-${run}.tasks.json`)));
  for (const task of tasks) {
    const start = (offset + task.start / 1000) * 1e6;
    const end = start + task.duration * 1000;
    const events = trace.traceEvents.filter(e => e.ph === 'X' && e.dur >= 2000 && e.ts < end && e.ts + e.dur > start)
      .map(e => ({ name: e.name, ms: Math.round(Math.min(end, e.ts + e.dur) - Math.max(start, e.ts)) / 1000, pid: e.pid, tid: e.tid }))
      .sort((a, b) => b.ms - a.ms).slice(0, 12);
    console.log(JSON.stringify({ run, ...task, events }));
  }
}
