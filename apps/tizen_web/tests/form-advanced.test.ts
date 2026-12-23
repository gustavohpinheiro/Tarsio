// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { beforeAll, describe, expect, it, vi } from 'vitest';

const fake = vi.hoisted(() => (tag: string, props: { class?: string; text?: string } = {}, ...children: unknown[]) => {
  const classes = new Set((props.class ?? '').split(' '));
  const listeners: Record<string, () => void> = {};
  return {
    tag, textContent: props.text ?? '', value: '', children: children.filter(Boolean) as any[], classes, listeners,
    style: {} as Record<string, string>,
    classList: { toggle: (name: string, on: boolean) => { if (on) classes.add(name); else classes.delete(name); } },
    addEventListener: (type: string, run: () => void) => { listeners[type] = run; },
    appendChild(child: unknown) { this.children.push(child); },
    setAttribute() {}, blur() {}, remove() {},
  };
});

vi.mock('../src/ui/dom', async (load) => ({ ...(await load<object>()), h: fake }));

import type { LogicalKey } from '../src/input/keys';
import { ModalHost, type FormField } from '../src/ui/modal';
import { SettingsScreen } from '../src/ui/screens/settings';
import { tr } from '../src/ui/strings';

beforeAll(() => {
  vi.stubGlobal('document', { createElement: (tag: string) => fake(tag) });
  vi.stubGlobal('HTMLSelectElement', class {});
});

function open(fields: FormField[]) {
  let modal: any;
  const host = new ModalHost({ appendChild: (bg: any) => { modal = bg.children[0]; } } as unknown as HTMLElement);
  host.form('Título', fields, 'Salvar', () => {});
  const toggle = modal.children.find((el: any) => el.classes.has('form-advanced'));
  const wrap = (label: string) => modal.children.find((el: any) => el.children[0]?.textContent === label);
  const keys = (...list: LogicalKey[]) => list.forEach((key) => host.onKey(key));
  return { toggle, wrap, keys };
}

const fields = (ua = ''): FormField[] => [
  { key: 'name', label: 'Nome' },
  { key: 'ua', label: 'Agente', advanced: true, value: ua },
];

describe('opções avançadas do formulário', () => {
  it('começam fechadas e o OK no botão abre e fecha', () => {
    const form = open(fields());
    expect(form.wrap('Agente').style.display).toBe('none');
    expect(form.toggle.textContent).toBe(tr('form.advanced'));
    form.keys('down', 'ok');
    expect(form.toggle.classes.has('focus')).toBe(true);
    expect(form.wrap('Agente').style.display).toBe('');
    expect(form.toggle.textContent).toBe(tr('form.advanced_hide'));
    form.keys('down');
    expect(form.wrap('Agente').classes.has('focus')).toBe(true);
    form.keys('up', 'ok');
    expect(form.wrap('Agente').style.display).toBe('none');
  });

  it('fechadas, o foco passa do botão direto para salvar', () => {
    const form = open(fields());
    form.keys('down', 'down');
    expect(form.wrap('Agente').classes.has('focus')).toBe(false);
    expect(form.toggle.classes.has('focus')).toBe(false);
  });

  it('abrem de saída quando já preenchidas', () => {
    expect(open(fields('VLC')).wrap('Agente').style.display).toBe('');
  });
});

describe('aviso de endereço sem criptografia', () => {
  it('aparece na lista M3U em http e some em https', () => {
    const modalForm = vi.fn();
    const screen = Object.create(SettingsScreen.prototype) as any;
    screen.ctx = { modal: { form: modalForm } };
    screen.addM3u();
    const sent: FormField[] = modalForm.mock.calls[0][1];
    const url = sent.find((f) => f.key === 'url') as FormField;
    expect(sent.filter((f) => f.advanced).map((f) => f.key)).toEqual(['ua', 'alt']);

    const shown = open([url]);
    const line = shown.wrap(`${url.label} *`).children.find((el: any) => el.classes.has('field-warn'));
    const input = shown.wrap(`${url.label} *`).children[1];
    expect(line.textContent).toBe('');
    input.value = ' HTTP://lista.example.invalid/a.m3u';
    input.listeners.input();
    expect(line.textContent).toBe(tr('form.cleartext'));
    input.value = 'https://lista.example.invalid/a.m3u';
    input.listeners.input();
    expect(line.textContent).toBe('');
  });
});
