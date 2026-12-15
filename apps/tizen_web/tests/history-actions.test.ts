import { expect, it, vi } from 'vitest';
import { ResumeStore } from '../src/core/resume';
import { MemoryKV, Store } from '../src/core/storage';
import type { Ctx } from '../src/ui/ctx';
import { removeContinue, removeRecentLive } from '../src/ui/history';

it('confirma remoção e desfaz a posição original no perfil ativo', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  const entry = resume.save({ id: 'f', kind: 'vod', name: 'Filme' }, 40, 100)!;
  let undo: (() => void) | undefined;
  const raw = {
    anonymous: () => false,
    profiles: () => JSON.stringify({ auth_pending: false }),
    user_json: () => JSON.stringify({ progress: { f: [40, 100, 99] } }),
    remove_progress: vi.fn(), restore_progress: vi.fn(),
  };
  const ctx = {
    resume, core: { raw }, modal: { confirm: (_: string, yes: () => void) => yes() },
    persistUser: vi.fn(), offerUndo: (fn: () => void) => { undo = fn; },
  } as unknown as Ctx;
  removeContinue(ctx, entry, () => {});
  expect(resume.get('f')).toBeUndefined();
  expect(raw.remove_progress).toHaveBeenCalledWith('f');
  undo?.();
  expect(resume.get('f')?.pos).toBe(40);
  expect(raw.restore_progress).toHaveBeenCalledWith('f', 40, 100, 99);
});

it('não restaura canal após trocar de perfil', () => {
  const resume = new ResumeStore(new Store(new MemoryKV()), () => 100);
  resume.setLastLive('a', 'Canal');
  let undo: (() => void) | undefined;
  const ctx = {
    resume, core: { raw: { anonymous: () => false, profiles: () => JSON.stringify({ auth_pending: false }) } },
    modal: { confirm: (_: string, yes: () => void) => yes() },
    offerUndo: (fn: () => void) => { undo = fn; },
  } as unknown as Ctx;
  removeRecentLive(ctx, 'a', () => {});
  resume.setProfile('outro');
  undo?.();
  expect(resume.recentLive()).toEqual([]);
  resume.setProfile('default');
  expect(resume.recentLive()).toEqual([]);
});
