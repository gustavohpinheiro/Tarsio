// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

// Resume as pilhas amostradas pelo CDP durante cada tarefa longa do benchmark.
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

for (const run of process.argv.slice(2).map(Number)) {
  const profile = JSON.parse(readFileSync(join(tmpdir(), `tarsio-boot-${run}.cpuprofile`)));
  const { tasks, offset } = JSON.parse(readFileSync(join(tmpdir(), `tarsio-boot-${run}.tasks.json`)));
  const nodes = new Map(profile.nodes.map(node => [node.id, node]));
  const parents = new Map();
  for (const node of profile.nodes) for (const child of node.children || []) parents.set(child, node.id);
  let time = profile.startTime;
  const samples = profile.samples.map((id, i) => ({ id, time: time += profile.timeDeltas[i] }));
  for (const task of tasks) {
    const start = (offset + task.start / 1000) * 1e6;
    const end = start + task.duration * 1000;
    const hits = new Map();
    for (const sample of samples) {
      if (sample.time < start || sample.time >= end) continue;
      const stack = [];
      for (let id = sample.id; id; id = parents.get(id)) {
        const frame = nodes.get(id)?.callFrame;
        if (frame && frame.functionName !== '(root)') stack.push(frame.functionName || '(anonymous)');
      }
      const key = stack.slice(0, 8).join(' ← ');
      hits.set(key, (hits.get(key) || 0) + 1);
    }
    console.log(JSON.stringify({ run, ...task, stacks: [...hits].sort((a, b) => b[1] - a[1]).slice(0, 4) }));
  }
}
