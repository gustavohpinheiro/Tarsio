// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Modais navegáveis por D-pad: formulário (campos de texto), confirmação, menu de opções e PIN. */

import type { LogicalKey } from '../input/keys';
import { isDigit } from '../input/keys';
import { focusForTyping } from '../input/dictation';
import { h } from './dom';
import { isDesktopUi } from './desktopmode';
import { BASE_H, stageMetrics } from './layout';
import { isTouchUi } from './touch';
import { tr } from './strings';
import { avatarImage, moveAvatarFocus, type Avatar } from './avatar';

export interface FormField {
  key: string;
  label: string;
  value?: string;
  type?: 'text' | 'password' | 'number' | 'url' | 'select';
  options?: { value: string; label: string }[];
  required?: boolean;
  /** Fica atrás de "Opções avançadas" (aberto de saída quando já preenchido). */
  advanced?: boolean;
  /** Aviso sob o campo, conforme o que está digitado. */
  warn?: (value: string) => string | undefined;
}

export interface ModalBase {
  /** Devolve `true` se a tecla foi consumida. */
  onKey(k: LogicalKey): boolean;
  el: HTMLElement;
  onRawKey?(e: KeyboardEvent): boolean;
  close?: () => void;
  cancel?: () => void;
  keepFocusVisible?: () => void;
}

/** Rola o modal o mínimo para manter o campo ativo e (quando cabe) o botão de confirmar fora do teclado. */
export function keepFieldVisible(modalEl: HTMLElement, fieldEl: HTMLElement, submitEl?: HTMLElement | null): void {
  const mr = modalEl.getBoundingClientRect?.();
  const fr = fieldEl.getBoundingClientRect?.();
  if (!mr || !fr || mr.height <= 0 || fr.height <= 0) return;
  const pad = 8;
  let delta = 0;
  if (fr.top < mr.top + pad) {
    delta = fr.top - (mr.top + pad);
  } else if (fr.bottom > mr.bottom - pad) {
    delta = fr.bottom - (mr.bottom - pad);
  }
  const sr = submitEl?.getBoundingClientRect?.();
  if (sr && sr.height > 0 && sr.bottom - delta > mr.bottom - pad) {
    const need = sr.bottom - delta - (mr.bottom - pad);
    const headroom = Math.max(0, (fr.top - delta) - (mr.top + pad));
    delta += Math.min(headroom, need);
  }
  if (delta !== 0) modalEl.scrollTop += Math.round(delta);
}

export class ModalHost {
  private stack: ModalBase[] = [];
  private bg: HTMLElement | null = null;

  constructor(private readonly root: HTMLElement) {}

  get open(): boolean {
    return this.stack.length > 0;
  }

  show(m: ModalBase): void {
    this.stack.push(m);
    this.draw();
  }

  closeTop(): void {
    const m = this.stack.pop();
    m?.close?.();
    this.draw();
  }

  closeAll(): void {
    while (this.stack.length) this.stack.pop()?.close?.();
    this.draw();
  }

  keepFocusVisible(): void {
    const top = this.stack[this.stack.length - 1];
    if (!top) return;
    if (top.keepFocusVisible) {
      top.keepFocusVisible();
      return;
    }
    const active = typeof document !== 'undefined' ? (document.activeElement as HTMLElement | null) : null;
    if (active && top.el.contains(active)) {
      keepFieldVisible(top.el, active, top.el.querySelector?.('.btn.primary') as HTMLElement | null);
    }
  }

  /** No palco escalado em toque (tablet deitado), sobe o modal acima do teclado virtual. */
  repositionForViewport(viewportH: number): void {
    if (!this.bg) return;
    const top = this.stack[this.stack.length - 1];
    const reset = () => {
      this.bg!.style.alignItems = '';
      this.bg!.style.paddingTop = '';
      this.bg!.style.paddingBottom = '';
      if (top) {
        top.el.style.maxHeight = '';
        top.el.style.overflow = '';
      }
    };
    if (!top || !isTouchUi() || viewportH <= 0) {
      reset();
      return;
    }
    const scale = stageMetrics().scale || 1;
    const visibleStageH = Math.min(BASE_H, viewportH / scale);
    if (visibleStageH >= BASE_H - 16) {
      reset();
      return;
    }
    this.bg.style.alignItems = 'flex-start';
    this.bg.style.paddingTop = '24px';
    this.bg.style.paddingBottom = `${Math.max(0, Math.round(BASE_H - visibleStageH + 16))}px`;
    top.el.style.maxHeight = `${Math.max(220, Math.round(visibleStageH - 48))}px`;
    top.el.style.overflow = 'auto';
    this.keepFocusVisible();
  }

  private draw() {
    this.bg?.remove();
    this.bg = null;
    const top = this.stack[this.stack.length - 1];
    if (!top) return;
    if (isDesktopUi()) {
      top.el.setAttribute('role', 'dialog');
      top.el.setAttribute('aria-modal', 'true');
    }
    this.bg = h('div', { class: 'modal-bg' }, top.el);
    // Só diálogos de escolha fecham ao clicar fora; formulário não, para não perder o que foi digitado.
    if (isDesktopUi() && top.cancel) {
      let pressed = false;
      this.bg.addEventListener('mousedown', (e) => { pressed = e.target === this.bg; });
      this.bg.addEventListener('click', (e) => { if (pressed && e.target === this.bg) top.cancel?.(); });
    }
    this.root.appendChild(this.bg);
  }

  private desktopHead(title: string, onClose: () => void): HTMLElement {
    if (!isDesktopUi()) return h('h2', { text: title });
    const close = h('button', {
      class: 'modal-close',
      text: '×',
      attrs: { type: 'button', 'aria-label': tr('common.cancel'), title: tr('common.cancel') },
    });
    close.addEventListener('click', () => onClose());
    return h('div', { class: 'modal-head' }, h('h2', { text: title }), close);
  }

  /** Encaminha a tecla ao modal do topo. Sempre consome quando há modal aberto. */
  onKey(k: LogicalKey): boolean {
    const top = this.stack[this.stack.length - 1];
    if (!top) return false;
    top.onKey(k);
    return true;
  }

  /** Captura antes do mapeamento lógico, inclusive teclas ainda desconhecidas. */
  onRawKey(e: KeyboardEvent): boolean {
    const top = this.stack[this.stack.length - 1];
    return top?.onRawKey ? top.onRawKey(e) : false;
  }

  // ---------------------------------------------------------------- atalhos

  confirm(text: string, onYes: () => void, yesLabel = tr('common.ok'), defaultYes = false, noLabel = tr('common.cancel'), detail?: string, destructive = !defaultYes): void {
    const items = [yesLabel, noLabel];
    let idx = defaultYes ? 0 : 1; // padrão: cancelar (ação destrutiva exige escolher)
    const btns = items.map((t, i) => h('span', { class: 'btn focusable' + (i === 0 ? (destructive ? ' danger' : ' primary') : ''), text: t }));
    const paint = () => btns.forEach((b, i) => b.classList.toggle('focus', i === idx));
    const act = () => {
      this.closeTop();
      if (idx === 0) onYes();
    };
    btns.forEach((b, i) => {
      b.addEventListener('mouseenter', () => {
        if (idx !== i) {
          idx = i;
          paint();
        }
      });
      b.addEventListener('click', () => {
        idx = i;
        act();
      });
    });
    const el = h('div', { class: 'modal' }, h('h2', { text: text }), detail ? h('p', { class: 'modal-body', text: detail }) : null, h('div', { class: 'btns' }, ...btns));
    paint();
    this.show({
      el,
      onKey: (k) => {
        if (k === 'left' || k === 'right') {
          idx = idx === 0 ? 1 : 0;
          paint();
        } else if (k === 'ok') act();
        else if (k === 'back') this.closeTop();
        return true;
      },
    });
  }

  /** Lista de opções (OK escolhe; clique também). */
  choose<T>(title: string, options: { label: string; value: T; selected?: boolean; avatar?: Avatar | null; disabled?: boolean; danger?: boolean; divider?: boolean }[], onPick: (v: T) => void, onCancel?: () => void): void {
    let idx = Math.max(0, options.findIndex((o) => o.selected));
    const list = h('div', { class: 'choose-list' });
    const rows = options.map((o, i) => {
      if (o.divider && isDesktopUi()) list.appendChild(h('div', { class: 'choose-divider' }));
      const r = h('div', { class: 'setting focusable' + (o.danger ? ' choose-danger' : ''), text: (o.selected ? '● ' : '') + o.label });
      if (o.disabled) { r.setAttribute('aria-disabled', 'true'); r.style.opacity = '0.5'; }
      if (o.avatar) r.insertBefore(avatarImage(o.avatar), r.firstChild);
      r.addEventListener('mouseenter', () => {
        if (idx !== i) {
          idx = i;
          paint();
        }
      });
      r.addEventListener('click', () => {
        idx = i;
        pick();
      });
      list.appendChild(r);
      return r;
    });
    const paint = () => {
      rows.forEach((r, i) => r.classList.toggle('focus', i === idx));
      const cur = rows[idx];
      if (cur) list.scrollTop = Math.max(0, cur.offsetTop - 160);
    };
    const pick = () => {
      if (options[idx].disabled) return;
      this.closeTop();
      onPick(options[idx].value);
    };
    const cancel = () => {
      this.closeTop();
      onCancel?.();
    };
    list.addEventListener('wheel', (e) => {
      e.preventDefault();
      list.scrollTop += (e as WheelEvent).deltaY;
    });
    paint();
    this.show({
      el: h('div', { class: 'modal' }, this.desktopHead(title, cancel), list),
      cancel,
      onKey: (k) => {
        if (k === 'up') idx = Math.max(0, idx - 1);
        else if (k === 'down') idx = Math.min(options.length - 1, idx + 1);
        else if (k === 'ok') {
          pick();
          return true;
        } else if (k === 'back') {
          cancel();
          return true;
        }
        paint();
        return true;
      },
    });
  }

  avatarGrid(selected: number, onPick: (gallery: number) => void): void {
    let idx = Math.max(0, Math.min(23, selected));
    const grid = h('div', { class: 'avatar-grid' });
    const cells: HTMLElement[] = [];
    const paint = () => cells.forEach((cell, i) => cell.classList.toggle('focus', idx === i));
    const pick = () => { this.closeTop(); onPick(idx); };
    for (let i = 0; i < 24; i++) {
      const cell = h('div', { class: 'avatar-choice' }, avatarImage({ gallery: i }));
      cell.addEventListener('mouseenter', () => { idx = i; paint(); });
      cell.addEventListener('click', () => { idx = i; pick(); });
      cells.push(cell); grid.appendChild(cell);
    }
    paint();
    this.show({ el: h('div', { class: 'modal' }, this.desktopHead(tr('avatar.choose'), () => this.closeTop()), grid), onKey: k => {
      if (k === 'ok') { pick(); return true; }
      else if (k === 'back') { this.closeTop(); return true; }
      idx = moveAvatarFocus(idx, k);
      paint(); return true;
    } });
  }

  /** Formulário com campos de texto reais (o teclado do sistema/IME cuida da digitação). */
  form(
    title: string,
    fields: FormField[],
    submitLabel: string,
    onSubmit: (values: Record<string, string>) => string | void,
    note?: string,
    initialKey?: string,
  ): void {
    const inputs: (HTMLInputElement | HTMLSelectElement)[] = [];
    const wraps: HTMLElement[] = [];
    for (const f of fields) {
      let input: HTMLInputElement | HTMLSelectElement;
      if (f.type === 'select') {
        const sel = document.createElement('select');
        for (const o of f.options ?? []) {
          const op = document.createElement('option');
          op.value = o.value;
          op.textContent = o.label;
          sel.appendChild(op);
        }
        sel.value = f.value ?? '';
        input = sel;
      } else {
        const inp = document.createElement('input');
        inp.type = f.type === 'password' ? 'password' : f.type === 'number' ? 'number' : 'text';
        inp.value = f.value ?? '';
        inp.autocomplete = 'off';
        inp.setAttribute('spellcheck', 'false');
        if (f.type === 'url') inp.inputMode = 'url';
        input = inp;
      }
      inputs.push(input);
      const wrap = h('div', { class: 'field' }, h('label', { text: f.label + (f.required ? ' *' : '') }), input);
      const warn = f.warn;
      if (warn) {
        const line = h('div', { class: 'field-warn', text: warn(f.value ?? '') ?? '' });
        input.addEventListener('input', () => { line.textContent = warn(input.value) ?? ''; });
        wrap.appendChild(line);
      }
      wraps.push(wrap);
    }
    const submitBtn = h('span', { class: 'btn primary focusable', text: submitLabel });
    const cancelBtn = h('span', { class: 'btn focusable', text: tr('common.cancel') });
    const msg = h('div', { class: 'warn' });
    let idx = Math.max(0, fields.findIndex((f) => f.key === initialKey));
    // posições do foco: os campos, enviar (n), cancelar (n + 1) e o botão das opções avançadas (n + 2)
    const toggleAt = fields.length + 2;
    const hasAdvanced = fields.some((f) => f.advanced);
    let expanded = fields.some((f) => f.advanced && (!!f.value || f.key === initialKey));
    const toggleBtn = h('span', { class: 'btn focusable form-advanced' });
    const paintAdvanced = () => {
      toggleBtn.textContent = tr(expanded ? 'form.advanced_hide' : 'form.advanced');
      wraps.forEach((w, i) => { if (fields[i].advanced) w.style.display = expanded ? '' : 'none'; });
    };
    const basic = fields.map((_, i) => i).filter((i) => !fields[i].advanced);
    const extra = fields.map((_, i) => i).filter((i) => fields[i].advanced);
    const order = () => basic.concat(hasAdvanced ? [toggleAt] : [], expanded ? extra : [], [fields.length, fields.length + 1]);
    const step = (by: number) => {
      const list = order();
      idx = list[Math.max(0, Math.min(list.length - 1, list.indexOf(idx) + by))];
    };
    const toggle = () => { expanded = !expanded; paintAdvanced(); };
    let editing = false;
    const paint = () => {
      wraps.forEach((w, i) => w.classList.toggle('focus', i === idx));
      submitBtn.classList.toggle('focus', idx === fields.length);
      cancelBtn.classList.toggle('focus', idx === fields.length + 1);
      toggleBtn.classList.toggle('focus', idx === toggleAt);
    };
    toggleBtn.addEventListener('mouseenter', () => { if (!editing) { idx = toggleAt; paint(); } });
    toggleBtn.addEventListener('click', () => { idx = toggleAt; toggle(); paint(); });
    const stopEditing = () => {
      if (editing) {
        (inputs[idx] as HTMLElement).blur();
        editing = false;
      }
    };
    // mouse: o foco do campo vira o foco do formulário; botões respondem a passar/clicar
    inputs.forEach((inp, i) => {
      inp.addEventListener('focus', () => {
        idx = i;
        editing = !(inp instanceof HTMLSelectElement);
        paint();
        if (isTouchUi()) {
          keepFieldVisible(el, inp, submitBtn);
          window.setTimeout(() => keepFieldVisible(el, inp, submitBtn), 250);
        }
      });
      inp.addEventListener('blur', () => {
        if (idx === i) editing = false;
      });
    });
    wraps.forEach((w, i) =>
      w.addEventListener('mouseenter', () => {
        if (!editing && idx !== i) {
          idx = i;
          paint();
        }
      }),
    );
    submitBtn.addEventListener('mouseenter', () => {
      if (!editing) {
        idx = fields.length;
        paint();
      }
    });
    cancelBtn.addEventListener('mouseenter', () => {
      if (!editing) {
        idx = fields.length + 1;
        paint();
      }
    });
    submitBtn.addEventListener('click', () => submit());
    cancelBtn.addEventListener('click', () => this.closeTop());
    const submit = () => {
      const vals: Record<string, string> = {};
      fields.forEach((f, i) => (vals[f.key] = inputs[i].value.trim()));
      if (fields.some((f, i) => f.required && !vals[f.key] && inputs[i])) {
        msg.textContent = tr('form.required');
        return;
      }
      const err = onSubmit(vals);
      if (typeof err === 'string' && err) {
        msg.textContent = err;
        return;
      }
      this.closeTop();
    };
    const el = h(
      'div',
      { class: 'modal' },
      h('h2', { text: title }),
      note ? h('div', { class: 'muted', text: note }) : null,
      ...basic.map((i) => wraps[i]),
      hasAdvanced ? toggleBtn : null,
      ...extra.map((i) => wraps[i]),
      msg,
      h('div', { class: 'btns', style: { marginTop: '18px' } }, submitBtn, cancelBtn),
      h('div', { class: 'hint', text: tr('form.hint') }),
    );
    paintAdvanced();
    paint();
    const modal: ModalBase = {
      el,
      keepFocusVisible: () => {
        const cur = inputs[idx];
        if (cur) keepFieldVisible(el, cur, submitBtn);
      },
      onKey: (k) => {
        const typing = editing;
        if (typing) {
          // dentro do campo: Enter confirma, Voltar fecha o teclado, Cima/Baixo saem do campo
          if (k === 'ok' || k === 'back') {
            stopEditing();
            return true;
          }
          if (k === 'up' || k === 'down') {
            stopEditing();
          } else return false; // demais teclas vão ao <input>
        }
        if (k === 'up') step(-1);
        else if (k === 'down') step(1);
        else if (k === 'left' && idx === fields.length + 1) idx -= 1;
        else if (k === 'right' && idx === fields.length) idx += 1;
        else if (k === 'ok') {
          if (idx === toggleAt) {
            toggle();
            paint();
          } else if (idx < fields.length) {
            const input = inputs[idx];
            if (input instanceof HTMLSelectElement) {
              const opts = Array.prototype.slice.call(input.options) as HTMLOptionElement[];
              input.selectedIndex = (input.selectedIndex + 1) % Math.max(1, opts.length);
            } else {
              editing = true;
              focusForTyping(input);
            }
          } else if (idx === fields.length) submit();
          else this.closeTop();
          return true;
        } else if (k === 'back') {
          this.closeTop();
          return true;
        }
        paint();
        return true;
      },
    };
    this.show(modal);
  }

  /**
   * PIN numérico: teclado 3×4 percorrido pelas setas (OK aperta a tecla), e os números do controle quando ele tem.
   * Só ⌫ e Voltar apagam; Voltar sem nada digitado fecha.
   */
  pin(title: string, onDone: (pin: string) => string | void, minLen = 4, maxLen = 8, onCancel?: () => void): void {
    const keys = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '⌫', '0', 'OK'];
    let value = '';
    let idx = 0;
    const box = h('div', { class: 'search-box pin-slots' });
    const msg = h('div', { class: 'warn' });
    const buttons = keys.map((label) => h('span', { class: 'key focusable', text: label }));
    const paint = () => {
      const slots = Math.max(minLen, value.length);
      box.textContent = Array.from({ length: slots }, (_, i) => (i < value.length ? '●' : '○')).join(' ');
      buttons.forEach((button, i) => button.classList.toggle('focus', i === idx));
    };
    const type = (digit: string) => {
      if (value.length < maxLen) value += digit;
      msg.textContent = '';
    };
    const erase = () => {
      value = value.slice(0, -1);
      msg.textContent = '';
    };
    const submit = () => {
      if (value.length < minLen) {
        msg.textContent = tr('pin.missing', minLen - value.length);
        return;
      }
      const err = onDone(value);
      if (typeof err === 'string' && err) {
        msg.textContent = err;
        value = '';
        idx = 0;
      } else this.closeTop();
    };
    const press = (label: string) => (label === 'OK' ? submit() : label === '⌫' ? erase() : type(label));
    buttons.forEach((button, i) => {
      button.addEventListener('mouseenter', () => { idx = i; paint(); });
      button.addEventListener('click', () => { idx = i; press(keys[i]); paint(); });
    });
    const cancel = () => {
      this.closeTop();
      onCancel?.();
    };
    const el = h('div', { class: 'modal pin-modal' }, this.desktopHead(title, cancel), box, msg, h('div', { class: 'numpad' }, ...buttons), h('div', { class: 'hint', text: tr('pin.hint') }));
    paint();
    this.show({
      el,
      cancel,
      // o OK que abriu o diálogo, ainda segurado, não pode digitar
      onRawKey: (e) => e.repeat && e.keyCode === 13,
      onKey: (k) => {
        if (isDigit(k)) {
          type(k);
          idx = keys.length - 1; // quem digita nos números do controle confirma com o OK já em foco
          paint();
          return true;
        }
        if (k === 'ok') {
          press(keys[idx]);
          paint();
          return true;
        }
        if (k === 'left') idx = idx % 3 ? idx - 1 : idx;
        else if (k === 'right') idx = idx % 3 < 2 ? idx + 1 : idx;
        else if (k === 'up') idx = idx >= 3 ? idx - 3 : idx;
        else if (k === 'down') idx = idx + 3 < keys.length ? idx + 3 : idx;
        else if (k === 'back') {
          if (value.length === 0) {
            this.closeTop();
            onCancel?.();
            return true;
          }
          erase();
        }
        paint();
        return true;
      },
    });
  }
}
