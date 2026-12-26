// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { FULLSCREEN } from '../src/player/adapter';
import { DESKTOP_STRINGS, isTabStop, releaseAfterUse } from '../src/ui/desktop';
import { ignoreCarriedClicks, isDesktopUi, shellCall } from '../src/ui/desktopmode';
import { GuideScreen } from '../src/ui/screens/guide';
import { LiveScreen } from '../src/ui/screens/live';
import { applyStage } from '../src/ui/layout';
import { ModalHost } from '../src/ui/modal';
import { overrideStrings, setLang, tr } from '../src/ui/strings';
import { fitGrid } from '../src/ui/virtual';

const computer = () => vi.stubGlobal('document', { documentElement: { classList: { contains: (name: string) => name === 'desktop' } } });
const stage = () => ({ style: {} as Record<string, string> }) as unknown as HTMLElement;

describe('interface de computador', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    overrideStrings({});
    setLang('pt-BR');
    FULLSCREEN.w = 1920;
    FULLSCREEN.h = 1080;
  });

  it('o controle de volume solta o foco depois do mouse', () => {
    const control = Object.assign(new EventTarget(), { blur: vi.fn() });
    releaseAfterUse(control as unknown as HTMLElement);
    control.dispatchEvent(new Event('pointerup'));
    control.dispatchEvent(new Event('change'));
    expect(control.blur).toHaveBeenCalledTimes(2);
  });

  it('o segundo clique de um duplo clique iniciado em outra tela não pausa o que abriu', () => {
    const el = new EventTarget();
    const reset = ignoreCarriedClicks(el as unknown as HTMLElement);
    const seen: string[] = [];
    for (const type of ['click', 'dblclick']) el.addEventListener(type, () => seen.push(type));
    const fire = (type: string, detail: number) => el.dispatchEvent(Object.assign(new Event(type), { detail }));
    fire('click', 2);
    fire('dblclick', 2);
    expect(seen).toEqual([]);
    // duplo clique inteiro no player continua valendo
    fire('click', 1);
    fire('click', 2);
    fire('dblclick', 2);
    expect(seen).toEqual(['click', 'click', 'dblclick']);
    reset();
    fire('click', 2);
    expect(seen).toHaveLength(3);
  });

  it('sair da tela ao vivo esquece o canal pedido pelo clique', () => {
    const screen = { pickedId: 'c1', loading: { dispose: vi.fn() }, field: { stopEdit: vi.fn() }, ctx: { playback: { stopPreview: vi.fn() } } };
    LiveScreen.prototype.onHide.call(screen as unknown as LiveScreen);
    expect(screen.pickedId).toBe('');
  });

  it('só vale com a marca da casca', () => {
    expect(isDesktopUi()).toBe(false);
    computer();
    expect(isDesktopUi()).toBe(true);
  });

  it('o palco é a janela, sem escala nem faixas, e o vídeo em tela cheia a acompanha', () => {
    computer();
    const el = stage();
    expect(applyStage(el, 2560, 1080)).toEqual({ scale: 1, offsetX: 0, offsetY: 0 });
    expect([el.style.width, el.style.height, el.style.transform]).toEqual(['2560px', '1080px', '']);
    expect([FULLSCREEN.w, FULLSCREEN.h]).toEqual([2560, 1080]);
  });

  it('na TV o palco continua escalado', () => {
    const el = stage();
    expect(applyStage(el, 1280, 800).offsetY).toBe(40);
    expect(el.style.transform).toContain('scale(');
    expect(el.style.width).toBeUndefined();
  });

  it('a grade ganha colunas com a largura e a capa mantém 2:3', () => {
    // 1200 / 170 = 7 colunas de 171 px; capa de 155 x 233 mais legenda (52) e margem (16)
    expect(fitGrid(1200, 170)).toEqual({ cols: 7, cellW: 171, rowH: 301 });
    expect(fitGrid(2200, 170).cols).toBe(12);
    expect(fitGrid(100, 170).cols).toBe(1);
  });

  it('os textos de computador substituem chaves que existem e não falam em controle remoto', () => {
    for (const [key, row] of Object.entries(DESKTOP_STRINGS)) {
      expect(tr(key), key).not.toBe(key);
      for (const text of row) expect(text, key).not.toMatch(/\bTV\b|\bOK\b|[Vv]ermelh|[Aa]marel|\bRed key\b|[Tt]ecla [Vv]oltar/);
    }
    overrideStrings(DESKTOP_STRINGS);
    setLang('pt-BR');
    expect(tr('first.type')).toBe('Adicionar a lista');
    setLang('en');
    expect(tr('first.type')).toBe('Add the playlist');
  });

  it('um clique num canal pede a prévia; o segundo, mesmo antes de ela começar, vai para a tela cheia', () => {
    computer();
    let focused = { id: 'c1' };
    const screen = {
      pickedId: '', focused: () => focused, chView: { itemCount: 2 }, cats: [{}], catView: { focusIndex: 0 },
      ctx: { snap: () => ({ settings: { preview: true } }), playback: { currentId: '', state: 'idle' } },
      updateSide: vi.fn(), schedulePreview: vi.fn(),
    };
    const click = () => (LiveScreen.prototype as unknown as { previewPicked(this: unknown): boolean }).previewPicked.call(screen);
    expect(click()).toBe(true);
    expect(click()).toBe(false);
    focused = { id: 'c2' };
    expect(click()).toBe(true);
    // prévia que falhou: o clique tenta de novo em vez de abrir a tela cheia
    screen.ctx.playback = { currentId: 'c2', state: 'error' };
    expect(click()).toBe(true);
    expect(screen.schedulePreview).toHaveBeenCalledTimes(3);
  });

  it('a prévia no computador mantém fundo opaco quando o vídeo não está tocando', () => {
    computer();
    const classes = new Set(['preview']);
    const placeholder = { textContent: '' };
    const screen = {
      focused: () => ({ id: 'c1' }),
      previewBox: {
        classList: { toggle: (name: string, on?: boolean) => (on ? classes.add(name) : classes.delete(name)) },
        querySelector: () => placeholder,
      },
      ctx: { playback: { currentId: 'c1', state: 'error' } },
    };
    (LiveScreen.prototype as unknown as { paintPreview(this: unknown): void }).paintPreview.call(screen);
    expect(classes.has('preview-opaque')).toBe(true);
    screen.ctx.playback = { currentId: 'c1', state: 'playing' };
    (LiveScreen.prototype as unknown as { paintPreview(this: unknown): void }).paintPreview.call(screen);
    expect(classes.has('preview-opaque')).toBe(false);
  });

  it('fora do app do computador não há chamada à casca', () => {
    expect(shellCall('toggleMaximize')).toBeNull();
    const call = vi.fn(() => 'ok');
    vi.stubGlobal('window', { TarsioShell: { call } });
    expect(shellCall('minimizeWindow', 1)).toBe('ok');
    expect(call).toHaveBeenCalledWith('minimizeWindow', [1]);
  });

  it('a ordem do Tab ignora botões ocultos da barra, desabilitados e o contêiner duplicado da busca', () => {
    vi.stubGlobal('getComputedStyle', () => ({ visibility: 'visible' }));
    const make = (opts: { rects?: number; titlebar?: boolean; tabindex?: string; disabled?: boolean; ariaDisabled?: string; searchInput?: boolean } = {}) => ({
      getClientRects: () => Array.from({ length: opts.rects ?? 1 }),
      closest: (sel: string) => (sel === '.tn-titlebar' && opts.titlebar ? {} : null),
      getAttribute: (name: string) => (name === 'tabindex' ? opts.tabindex ?? null : name === 'aria-disabled' ? opts.ariaDisabled ?? null : null),
      tabIndex: opts.tabindex === '-1' ? -1 : 0,
      classList: { contains: (name: string) => (name === 'disabled' && !!opts.disabled) || (name === 'search-field' && !!opts.searchInput) },
      querySelector: (sel: string) => (sel === '.sf-input' && opts.searchInput ? {} : null),
    }) as unknown as HTMLElement;

    expect(isTabStop(make())).toBe(true);
    expect(isTabStop(make({ rects: 0 }))).toBe(false);
    expect(isTabStop(make({ titlebar: true }))).toBe(false);
    expect(isTabStop(make({ tabindex: '-1' }))).toBe(false);
    expect(isTabStop(make({ disabled: true }))).toBe(false);
    expect(isTabStop(make({ ariaDisabled: 'true' }))).toBe(false);
    expect(isTabStop(make({ searchInput: true }))).toBe(false);
  });

  it('diálogos no computador oferecem botão de fechar e saída pelo fundo', () => {
    computer();
    const listeners: Record<string, ((e?: any) => void)[]> = {};
    const makeEl = (tag: string, props: any = {}, ...children: any[]) => {
      const node: any = {
        tagName: tag.toUpperCase(),
        textContent: props.text ?? '',
        children: children.filter(Boolean),
        style: {},
        attrs: props.attrs ?? {},
        className: props.class ?? '',
        classList: { toggle() {} },
        setAttribute(k: string, v: string) { this.attrs[k] = v; },
        addEventListener(type: string, fn: (e?: any) => void) { (listeners[type] ??= []).push(fn); },
        insertBefore(child: any) { this.children.unshift(child); },
        appendChild(child: any) { this.children.push(child); },
        remove() {},
      };
      return node;
    };
    const root = makeEl('div');
    const host = new ModalHost(root as unknown as HTMLElement);
    const origCreate = globalThis.document;
    vi.stubGlobal('document', {
      ...origCreate,
      createElement: (tag: string) => makeEl(tag),
      createTextNode: (text: string) => ({ textContent: text }),
    });
    const cancel = vi.fn();
    host.choose('Opções', [{ label: 'A', value: 'a' }, { label: 'Remover', value: 'r', danger: true, divider: true }], () => {}, cancel);
    expect(host.open).toBe(true);
    const bg = root.children[0];
    expect(bg.children[0].attrs.role).toBe('dialog');
    const last = (type: string) => (listeners[type] ?? [])[(listeners[type] ?? []).length - 1];
    // seleção iniciada dentro e solta fora chega como clique no fundo: não fecha
    last('mousedown')({ target: bg.children[0] });
    last('click')({ target: bg });
    expect(host.open).toBe(true);
    // clique fora fecha
    last('mousedown')({ target: bg });
    last('click')({ target: bg });
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(host.open).toBe(false);
    // diálogo sem saída por escolha (formulário) não fecha pelo fundo
    const pressHandlers = listeners.mousedown.length;
    host.show({ el: makeEl('div') as unknown as HTMLElement, onKey: () => true });
    expect(listeners.mousedown.length).toBe(pressHandlers);
    expect(host.open).toBe(true);
  });

  it('o guia no computador permite avançar, voltar e centralizar a janela de horário', () => {
    const drawHead = vi.fn();
    const refreshVisible = vi.fn();
    const screen = {
      winStart: 3600,
      cursor: 4000,
      ctx: { nowSec: () => 5400 },
      drawHead,
      view: { refreshVisible },
    };
    const shift = (GuideScreen.prototype as unknown as { shiftWindow(d: number | null): void }).shiftWindow;
    shift.call(screen, 3600);
    expect(screen.winStart).toBe(7200);
    expect(screen.cursor).toBe(9000);
    shift.call(screen, null);
    expect(screen.winStart).toBe(3600);
    expect(screen.cursor).toBe(5400);
    expect(drawHead).toHaveBeenCalledTimes(2);
    expect(refreshVisible).toHaveBeenCalledTimes(2);
  });

  it('os textos de computador não expõem avisos de TV nem sufixo (dev)', () => {
    overrideStrings(DESKTOP_STRINGS);
    setLang('pt-BR');
    expect(tr('set.add_m3u_file')).not.toContain('(dev)');
    expect(tr('set.dns_tv_help1')).not.toContain('Samsung');
  });
});

it('a Início rola abaixo da barra de título, nunca por trás dos botões da janela', () => {
  const css = readFileSync(new URL('../src/ui/desktop.css', import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const rule = 'html.desktop body .screen-home .content { margin-top: var(--title-h); padding-top: 8px; }';
  expect(css).toContain(rule);
  // vale mesmo com um aviso de tarefa na tela, cuja regra tem o mesmo peso e precisa vir antes
  expect(css.indexOf(rule)).toBeGreaterThan(css.indexOf('body.background-task-active .content'));
});
