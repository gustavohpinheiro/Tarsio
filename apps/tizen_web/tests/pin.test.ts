// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { describe, expect, it, vi } from 'vitest';

vi.mock('../src/ui/dom', () => ({
  h: (_tag: string, props: { class?: string; text?: string } = {}, ...children: unknown[]) => {
    const classes = new Set((props.class ?? '').split(' '));
    const listeners: Record<string, () => void> = {};
    return {
      textContent: props.text ?? '', children, classes, listeners,
      classList: { toggle: (name: string, on: boolean) => { if (on) classes.add(name); else classes.delete(name); } },
      addEventListener: (type: string, run: () => void) => { listeners[type] = run; },
      appendChild() {}, remove() {},
    };
  },
  ICONS: {}, LOGO_SVG: '',
}));

import type { LogicalKey } from '../src/input/keys';
import { ModalHost } from '../src/ui/modal';

function open(onDone: (pin: string) => string | void = () => {}, onCancel?: () => void) {
  let modal: any;
  const host = new ModalHost({ appendChild: (bg: any) => { modal = bg.children[0]; } } as unknown as HTMLElement);
  host.pin('PIN', onDone, 4, 8, onCancel);
  const [, box, message, pad] = modal.children;
  const keys = (...list: LogicalKey[]) => list.forEach((key) => host.onKey(key));
  const focused = () => pad.children.find((button: any) => button.classes.has('focus'))?.textContent;
  return { host, box, message, pad, keys, focused };
}

describe('PIN pelas setas', () => {
  it('começa no 1 e digita com setas e OK, sem teclas numéricas', () => {
    const done = vi.fn();
    const pin = open(done);
    expect(pin.focused()).toBe('1');
    expect(pin.box.textContent).toBe('○ ○ ○ ○');
    pin.keys('ok', 'right', 'ok', 'right', 'ok', 'left', 'left', 'down', 'ok');
    expect(pin.box.textContent).toBe('● ● ● ●');
    pin.keys('down', 'down', 'right', 'right');
    expect(pin.focused()).toBe('OK');
    pin.keys('ok');
    expect(done).toHaveBeenCalledWith('1234');
    expect(pin.host.open).toBe(false);
  });

  it('não sai da grade nas bordas e a seta para a esquerda não apaga', () => {
    const pin = open();
    pin.keys('left', 'up');
    expect(pin.focused()).toBe('1');
    pin.keys('ok', 'left');
    expect(pin.box.textContent).toBe('● ○ ○ ○');
  });

  it('aceita os números e diz quantos faltam', () => {
    const done = vi.fn();
    const pin = open(done);
    pin.keys('1', '2', 'down', 'down', 'down', 'right', 'right', 'ok');
    expect(pin.message.textContent).toBe('Faltam 2 dígitos');
    pin.keys('3');
    pin.keys('ok');
    expect(pin.message.textContent).toBe('Falta 1 dígito');
    expect(done).not.toHaveBeenCalled();
  });

  it('confirma direto com OK quem digitou nos números', () => {
    const done = vi.fn();
    const pin = open(done);
    pin.keys('4', '3', '2', '1', 'ok');
    expect(done).toHaveBeenCalledWith('4321');
  });

  it('apaga com ⌫ e com Voltar, e Voltar vazio fecha', () => {
    const cancel = vi.fn();
    const pin = open(() => {}, cancel);
    pin.keys('1', '2', 'back');
    expect(pin.box.textContent).toBe('● ○ ○ ○');
    pin.keys('left', 'left', 'ok');
    expect(pin.box.textContent).toBe('○ ○ ○ ○');
    pin.keys('back');
    expect(cancel).toHaveBeenCalled();
    expect(pin.host.open).toBe(false);
  });

  it('mantém o teclado aberto com a mensagem de PIN errado ou bloqueado', () => {
    const pin = open(() => 'PIN incorreto');
    pin.keys('1', '1', '1', '1', 'down', 'down', 'down', 'right', 'right', 'ok');
    expect(pin.message.textContent).toBe('PIN incorreto');
    expect(pin.box.textContent).toBe('○ ○ ○ ○');
    expect(pin.host.open).toBe(true);
  });
});

describe('PIN depois dos números e com OK segurado', () => {
  it('o foco fica em OK enquanto se digita pelos números e volta ao começo no PIN errado', () => {
    const done = vi.fn(() => 'PIN incorreto');
    const pin = open(done);
    pin.keys('1', '2', '3', '4');
    expect(pin.focused()).toBe('OK');
    pin.keys('ok');
    expect(pin.focused()).toBe('1');
    pin.keys('ok');
    expect(pin.box.textContent).toBe('● ○ ○ ○');
    expect(done).toHaveBeenCalledTimes(1);
  });

  it('ignora a repetição do OK segurado, mas não a das setas', () => {
    const pin = open();
    expect(pin.host.onRawKey({ repeat: true, keyCode: 13 } as KeyboardEvent)).toBe(true);
    expect(pin.host.onRawKey({ repeat: false, keyCode: 13 } as KeyboardEvent)).toBe(false);
    expect(pin.host.onRawKey({ repeat: true, keyCode: 39 } as KeyboardEvent)).toBe(false);
  });
});
