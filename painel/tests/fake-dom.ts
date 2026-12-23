// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** DOM mínimo para desenhar o painel em Node. */

export class MockEl {
  focus() {}
  remove() {}
  tagName: string;
  className = '';
  textContent = '';
  private _inner = '';
  style: Record<string, string> = {};
  attrs: Record<string, string> = {};
  children: (MockEl | { textContent: string })[] = [];
  listeners: Record<string, Array<() => void>> = {};
  checked = false;
  disabled = false;
  value = '';
  constructor(tag: string) {
    this.tagName = tag.toUpperCase();
  }
  get innerHTML() {
    return this._inner;
  }
  set innerHTML(v: string) {
    this._inner = v;
    if (v === '') this.children = [];
  }
  setAttribute(k: string, v: string) {
    this.attrs[k] = v;
    if (k === 'disabled') this.disabled = true;
  }
  removeAttribute(k: string) {
    delete this.attrs[k];
  }
  appendChild(c: MockEl | { textContent: string }) {
    this.children.push(c);
    return c;
  }
  addEventListener(ev: string, fn: () => void) {
    if (!this.listeners[ev]) this.listeners[ev] = [];
    this.listeners[ev].push(fn);
  }
  click() {
    for (const fn of this.listeners.click || []) fn();
  }
  findAll(pred: (e: MockEl) => boolean): MockEl[] {
    const out: MockEl[] = [];
    if (pred(this)) out.push(this);
    for (const c of this.children) {
      if (c instanceof MockEl) out.push(...c.findAll(pred));
    }
    return out;
  }
}
