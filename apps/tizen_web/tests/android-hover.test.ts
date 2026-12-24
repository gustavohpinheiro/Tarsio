// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';
import { ignoreHoverWithoutMouse } from '../src/input/android-keys';

function install(): (type: string) => boolean {
  const listeners: Record<string, (e: Event) => void> = {};
  ignoreHoverWithoutMouse({ addEventListener: (type: string, fn: unknown) => { listeners[type] = fn as (e: Event) => void; } });
  return (type) => {
    const stopPropagation = vi.fn();
    listeners[type]?.({ stopPropagation } as unknown as Event);
    return stopPropagation.mock.calls.length > 0;
  };
}

describe('hover no casco Android', () => {
  it('sem mouse, o item que aparece sob o ponteiro falso não rouba o foco', () => {
    const blocked = install();
    expect(blocked('mouseenter')).toBe(true);
    expect(blocked('mouseover')).toBe(true);
  });
  it('depois que um mouse de verdade se mexe, o hover volta a valer', () => {
    const blocked = install();
    blocked('mousemove');
    expect(blocked('mouseenter')).toBe(false);
    expect(blocked('mouseover')).toBe(false);
  });
});
