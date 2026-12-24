// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  cancelDictation, dictate, dictationPending, focusForTyping, langTag, normalizeDictation, nativeVoice,
  resetDictationForTests, voiceSupported, type NativeVoice, type VoiceHost,
} from '../src/input/dictation';

function fakeHost(over: Partial<NativeVoice> = {}): { win: VoiceHost; voice: NativeVoice & { start: ReturnType<typeof vi.fn> } } {
  const voice = { available: () => true, start: vi.fn(), ...over } as NativeVoice & { start: ReturnType<typeof vi.fn> };
  return { win: { TarsioVoice: voice }, voice };
}

afterEach(() => { resetDictationForTests(); vi.useRealTimers(); });

describe('detecção de suporte ao ditado', () => {
  it('sem ponte nativa (Samsung, navegador) o microfone fica escondido', () => {
    expect(voiceSupported({})).toBe(false);
    expect(voiceSupported(undefined)).toBe(false);
    expect(nativeVoice({ TarsioVoice: {} as unknown as NativeVoice })).toBeNull();
  });
  it('a ponte presente mas sem reconhecedor, ou que lança, não mostra o botão', () => {
    expect(voiceSupported(fakeHost({ available: () => false }).win)).toBe(false);
    expect(voiceSupported(fakeHost({ available: () => { throw new Error('x'); } }).win)).toBe(false);
  });
  it('com reconhecedor, o botão aparece', () => {
    expect(voiceSupported(fakeHost().win)).toBe(true);
  });
});

describe('texto ditado', () => {
  it('normaliza espaços, ponto final e tamanho', () => {
    expect(normalizeDictation('  filme   do  batman. ')).toBe('filme do batman');
    expect(normalizeDictation('')).toBe('');
    expect(normalizeDictation('a'.repeat(500)).length).toBe(120);
  });
  it('mapeia o idioma da interface para a etiqueta do reconhecedor', () => {
    expect(langTag('pt-BR')).toBe('pt-BR');
    expect(langTag('en')).toBe('en-US');
    expect(langTag('es')).toBe('es-ES');
  });
});

describe('ponte do ditado', () => {
  it('sem ponte devolve unavailable sem lançar', async () => {
    expect(await dictate('en', {})).toEqual({ status: 'unavailable', text: '' });
  });
  it('entrega o texto reconhecido pelo callback do casco', async () => {
    const { win, voice } = fakeHost();
    const p = dictate('pt-BR', win);
    expect(dictationPending()).toBe(true);
    const [id, lang] = voice.start.mock.calls[0];
    expect(lang).toBe('pt-BR');
    win.__tnVoice!.onResult!(id as number, 'ok', '  Matrix  reloaded. ');
    expect(await p).toEqual({ status: 'ok', text: 'Matrix reloaded' });
    expect(dictationPending()).toBe(false);
  });
  it('repassa cancelamento, permissão negada e indisponibilidade; status desconhecido vira erro', async () => {
    for (const [native, expected] of [['cancel', 'cancel'], ['denied', 'denied'], ['unavailable', 'unavailable'], ['error', 'error'], ['???', 'error']]) {
      const { win, voice } = fakeHost();
      const p = dictate('en', win);
      win.__tnVoice!.onResult!(voice.start.mock.calls[0][0] as number, native, 'ignorado');
      expect(await p).toEqual({ status: expected, text: '' });
    }
  });
  it('texto vazio com status ok vira cancelamento (nada de busca vazia)', async () => {
    const { win, voice } = fakeHost();
    const p = dictate('en', win);
    win.__tnVoice!.onResult!(voice.start.mock.calls[0][0] as number, 'ok', '   ');
    expect(await p).toEqual({ status: 'cancel', text: '' });
  });
  it('um pedido novo cancela o anterior e ignora resposta atrasada', async () => {
    const { win, voice } = fakeHost();
    const first = dictate('en', win);
    const second = dictate('en', win);
    expect(await first).toEqual({ status: 'cancel', text: '' });
    const [id1] = voice.start.mock.calls[0];
    const [id2] = voice.start.mock.calls[1];
    win.__tnVoice!.onResult!(id1 as number, 'ok', 'velho');
    expect(dictationPending()).toBe(true);
    win.__tnVoice!.onResult!(id2 as number, 'ok', 'novo');
    expect(await second).toEqual({ status: 'ok', text: 'novo' });
  });
  it('start que lança vira erro', async () => {
    const { win } = fakeHost({ start: () => { throw new Error('x'); } });
    expect(await dictate('en', win)).toEqual({ status: 'error', text: '' });
    expect(dictationPending()).toBe(false);
  });
  it('sem resposta do casco, o pedido expira e o casco é avisado', async () => {
    vi.useFakeTimers();
    const cancel = vi.fn();
    const { win } = fakeHost({ cancel });
    const p = dictate('en', win, 1000);
    vi.advanceTimersByTime(1000);
    expect(await p).toEqual({ status: 'error', text: '' });
    expect(cancel).toHaveBeenCalledOnce();
  });
});

describe('cancelamento do ditado', () => {
  it('cancelDictation avisa o casco e encerra o pedido como cancel', async () => {
    const cancel = vi.fn();
    const { win } = fakeHost({ cancel });
    const p = dictate('en', win);
    cancelDictation(win);
    expect(await p).toEqual({ status: 'cancel', text: '' });
    expect(cancel).toHaveBeenCalledOnce();
    expect(dictationPending()).toBe(false);
  });
  it('sem ditado em andamento não faz nada', () => {
    const cancel = vi.fn();
    cancelDictation(fakeHost({ cancel }).win);
    expect(cancel).not.toHaveBeenCalled();
  });
});

describe('teclado do sistema', () => {
  it('foca o campo e avisa o casco para mostrar o teclado', () => {
    const showKeyboard = vi.fn();
    const focus = vi.fn();
    focusForTyping({ focus } as unknown as HTMLElement, fakeHost({ showKeyboard }).win);
    expect(focus).toHaveBeenCalledOnce();
    expect(showKeyboard).toHaveBeenCalledOnce();
  });
  it('no casco Android foca de novo depois da tecla OK, que devolve o foco ao botão', () => {
    vi.useFakeTimers();
    const focus = vi.fn();
    focusForTyping({ focus } as unknown as HTMLElement, fakeHost().win);
    vi.runAllTimers();
    expect(focus).toHaveBeenCalledTimes(2);
  });
  it('sem casco (Tizen), só o foco abre o IME', () => {
    vi.useFakeTimers();
    const focus = vi.fn();
    expect(() => focusForTyping({ focus } as unknown as HTMLElement, {})).not.toThrow();
    vi.runAllTimers();
    expect(focus).toHaveBeenCalledOnce();
  });
});
