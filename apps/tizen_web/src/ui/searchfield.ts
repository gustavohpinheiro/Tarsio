// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Campo de busca com <input> real: o teclado físico digita direto e, na TV Samsung, OK abre o IME
 * do sistema. A busca é "debounced" (não roda a cada letra).
 */

import { h, ICONS } from './dom';
import { focusForTyping } from '../input/dictation';

export class SearchField {
  readonly el: HTMLElement;
  readonly input: HTMLInputElement;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private last = '';

  constructor(
    placeholder: string,
    private readonly onChange: (q: string) => void,
    private readonly debounceMs = 180,
    onActivate?: () => void,
    private readonly onPending?: () => void,
  ) {
    this.input = document.createElement('input');
    this.input.type = 'text';
    this.input.className = 'sf-input';
    this.input.placeholder = placeholder;
    this.input.autocomplete = 'off';
    this.input.setAttribute('spellcheck', 'false');
    this.input.setAttribute('enterkeyhint', 'search');
    const clearBtn = h('span', { class: 'sf-clear', text: '✕' });
    clearBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      this.setValue('');
      this.input.focus();
    });
    this.el = h('div', { class: 'search-field focusable' }, h('span', { class: 'sf-icon', html: ICONS.search, attrs: { 'aria-hidden': 'true' } }), this.input, clearBtn);
    this.input.addEventListener('input', () => this.schedule());
    this.el.addEventListener('click', () => {
      onActivate?.();
      this.edit();
    });
  }

  private schedule(): void {
    if (this.timer) clearTimeout(this.timer);
    this.onPending?.();
    this.timer = setTimeout(() => this.flush(), this.debounceMs);
  }

  /** Dispara a busca agora, se o texto mudou. */
  flush(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = undefined;
    const v = this.input.value;
    if (v === this.last) { if (this.onPending) this.onChange(v); return; }
    this.last = v;
    this.onChange(v);
  }

  value(): string {
    return this.input.value;
  }

  /** Troca o texto; `silent` não dispara a busca. */
  setValue(v: string, silent = false): void {
    this.input.value = v;
    if (silent) this.last = v;
    else this.flush();
  }

  /** Coloca o cursor no campo (na TV, abre o teclado do sistema, com o microfone dele onde houver). */
  edit(): void {
    focusForTyping(this.input);
  }

  stopEdit(): void {
    if (document.activeElement === this.input) this.input.blur();
  }

  get editing(): boolean {
    return document.activeElement === this.input;
  }

  setFocused(on: boolean): void {
    this.el.classList.toggle('focus', on);
  }
}
