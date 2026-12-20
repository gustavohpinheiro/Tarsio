import { afterEach, describe, expect, it, vi } from 'vitest';
import { deliverVoiceText, focusedVoiceField, isEditableVoiceField, routeVoiceCommand, VOICE_SEEK_MS, type EditableVoiceField, type VoiceRouteDeps } from '../src/input/voice';
import { installSamsungVoice, samsungVoiceApi } from '../src/input/samsung-voice';
import { VOICE_NOTICE_KEY, withVoiceNotice } from '../src/ui/voice-notice';
import { tr } from '../src/ui/strings';

function deps(state: string): VoiceRouteDeps & { calls: string[] } {
  const calls: string[] = [];
  return {
    calls,
    openSearch: () => calls.push('search'),
    playerState: () => state,
    togglePause: () => calls.push('toggle'),
    seekBy: (ms) => calls.push(`seek:${ms}`),
  };
}

describe('roteamento dos comandos de voz', () => {
  it('procurar abre a busca em qualquer estado', () => {
    const d = deps('idle');
    expect(routeVoiceCommand('search', d)).toBe(true);
    expect(d.calls).toEqual(['search']);
  });
  it('tocar só age com o vídeo pausado e pausar só com ele tocando', () => {
    expect(routeVoiceCommand('play', deps('playing'))).toBe(false);
    const paused = deps('paused');
    expect(routeVoiceCommand('play', paused)).toBe(true);
    expect(paused.calls).toEqual(['toggle']);
    expect(routeVoiceCommand('pause', deps('paused'))).toBe(false);
    const playing = deps('playing');
    expect(routeVoiceCommand('pause', playing)).toBe(true);
    expect(playing.calls).toEqual(['toggle']);
    expect(routeVoiceCommand('pause', deps('loading'))).toBe(false);
  });
  it('avançar e voltar buscam ±30 s', () => {
    const d = deps('playing');
    routeVoiceCommand('forward', d);
    routeVoiceCommand('rewind', d);
    expect(d.calls).toEqual([`seek:${VOICE_SEEK_MS}`, `seek:${-VOICE_SEEK_MS}`]);
    expect(routeVoiceCommand('desconhecido' as never, d)).toBe(false);
  });
});

describe('detecção da voz Samsung', () => {
  it('sem webapis, sem voiceinteraction ou com API incompleta: indefinida, sem erro', () => {
    expect(samsungVoiceApi({})).toBeUndefined();
    expect(samsungVoiceApi({ webapis: {} })).toBeUndefined();
    expect(samsungVoiceApi({ webapis: { voiceinteraction: { listen() {} } } })).toBeUndefined();
    expect(samsungVoiceApi(undefined)).toBeUndefined();
  });
  it('acesso que lança (privilégio ausente) é tratado como ausência', () => {
    const win = { get webapis(): never { throw new Error('privilégio'); } };
    expect(samsungVoiceApi(win)).toBeUndefined();
  });
  it('API completa é devolvida e os comandos chegam ao roteador depois do aviso', () => {
    let callbacks: Record<string, (...a: never[]) => string | boolean> = {};
    const api = { setCallback: (c: typeof callbacks) => { callbacks = c; }, listen: vi.fn() };
    expect(samsungVoiceApi({ webapis: { voiceinteraction: api } })).toBe(api);
    const d = deps('playing');
    let inPlayer = true;
    const authorize = vi.fn((a: () => void) => a());
    expect(installSamsungVoice(api, {
      isPlayer: () => inPlayer,
      authorize,
      run: (cmd) => { routeVoiceCommand(cmd, d); },
    })).toBe(true);
    expect(callbacks.onpause()).toBe(true);
    expect(callbacks.onrewind()).toBe(true);
    // no player "procurar" não tira do vídeo (nem mostra o aviso)
    authorize.mockClear();
    expect((callbacks.onchangeappstate as (s: string) => boolean)('Search')).toBe(false);
    expect(authorize).not.toHaveBeenCalled();
    inPlayer = false;
    expect((callbacks.onchangeappstate as (s: string) => boolean)('Search')).toBe(true);
    expect((callbacks.onchangeappstate as (s: string) => boolean)('Home')).toBe(false);
    expect(d.calls).toEqual(['toggle', `seek:${-VOICE_SEEK_MS}`, 'search']);
  });

  it('onsearch da Samsung abre busca com termo fora do player, ignora no player e bloqueia quando canSearch recusa', () => {
    let callbacks: Record<string, (...a: never[]) => string | boolean> = {};
    const api = { setCallback: (c: typeof callbacks) => { callbacks = c; }, listen: vi.fn() };
    const opened: (string | undefined)[] = [];
    let inPlayer = false;
    let canSearch = true;
    const authorize = vi.fn((a: () => void) => a());
    expect(installSamsungVoice(api, {
      isPlayer: () => inPlayer,
      canSearch: () => canSearch,
      authorize,
      run: (cmd, text) => {
        routeVoiceCommand(cmd, {
          openSearch: (q) => opened.push(q),
          playerState: () => 'playing',
          togglePause: vi.fn(),
          seekBy: vi.fn(),
        }, text);
      },
    })).toBe(true);
    const onsearch = callbacks.onsearch as (term: string) => boolean;
    expect(onsearch('  Matrix   reloaded. ')).toBe(true);
    expect(opened).toEqual(['Matrix reloaded']);
    // termo vazio não abre nem autoriza
    authorize.mockClear();
    expect(onsearch('   ')).toBe(false);
    expect(authorize).not.toHaveBeenCalled();
    // no player é ignorado sem sair do vídeo
    inPlayer = true;
    expect(onsearch('batman')).toBe(false);
    expect(authorize).not.toHaveBeenCalled();
    // infantil / bloqueio quando canSearch recusa
    inPlayer = false;
    canSearch = false;
    expect(onsearch('batman')).toBe(false);
    expect(authorize).not.toHaveBeenCalled();
  });
});

describe('entrega de texto por voz (rota única web)', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  class FakeField {
    tagName = 'INPUT';
    type = 'text';
    value = '';
    disabled = false;
    readOnly = false;
    isConnected = true;
    innerHTML = 'imutavel';
    events: string[] = [];
    dispatchEvent(ev: { type: string }) { this.events.push(ev.type); return true; }
  }

  it('preenche campo de texto focado sem tocar em innerHTML e dispara input', () => {
    vi.stubGlobal('Event', class { constructor(public type: string) {} });
    const field = new FakeField();
    const openSearchWithQuery = vi.fn();
    const ok = deliverVoiceText('  <script>alert(1)</script>  ', {
      isPlayer: () => false,
      isAuthPending: () => false,
      isModalOpen: () => true,
      isSettings: () => false,
      sensitiveAllowed: () => true,
      focusedField: () => field as unknown as EditableVoiceField,
      onSearchScreen: () => false,
      setSearchScreenQuery: vi.fn(),
      openSearchWithQuery,
    });
    expect(ok).toBe(true);
    expect(field.value).toBe('<script>alert(1)</script>');
    expect(field.innerHTML).toBe('imutavel');
    expect(field.events).toEqual(['input']);
    expect(openSearchWithQuery).not.toHaveBeenCalled();
  });

  it('abre a Busca preenchida fora de campo focado e atualiza direto se já estiver na Busca', () => {
    const openSearchWithQuery = vi.fn();
    const setSearchScreenQuery = vi.fn();
    expect(deliverVoiceText('Interestelar.', {
      isPlayer: () => false,
      isAuthPending: () => false,
      isModalOpen: () => false,
      isSettings: () => false,
      sensitiveAllowed: () => true,
      focusedField: () => null,
      onSearchScreen: () => false,
      setSearchScreenQuery,
      openSearchWithQuery,
    })).toBe(true);
    expect(openSearchWithQuery).toHaveBeenCalledWith('Interestelar');

    expect(deliverVoiceText('Duna', {
      isPlayer: () => false,
      isAuthPending: () => false,
      isModalOpen: () => false,
      isSettings: () => false,
      sensitiveAllowed: () => true,
      focusedField: () => null,
      onSearchScreen: () => true,
      setSearchScreenQuery,
      openSearchWithQuery,
    })).toBe(true);
    expect(setSearchScreenQuery).toHaveBeenCalledWith('Duna');
  });

  it('ignora no player, bloqueia com autenticação pendente e bloqueia infantil em modal/configurações e campos de senha', () => {
    vi.stubGlobal('Event', class { constructor(public type: string) {} });
    const field = new FakeField();
    const base = {
      isPlayer: () => false,
      isAuthPending: () => false,
      isModalOpen: () => false,
      isSettings: () => false,
      sensitiveAllowed: () => true,
      focusedField: () => field as unknown as EditableVoiceField,
      onSearchScreen: () => false,
      setSearchScreenQuery: vi.fn(),
      openSearchWithQuery: vi.fn(),
    };
    expect(deliverVoiceText('teste', { ...base, isPlayer: () => true })).toBe(false);
    expect(deliverVoiceText('teste', { ...base, isAuthPending: () => true })).toBe(false);
    // infantil sem PIN em modal (ex.: formulário de fonte) e em Configurações
    expect(deliverVoiceText('http://x', { ...base, isModalOpen: () => true, sensitiveAllowed: () => false })).toBe(false);
    expect(deliverVoiceText('http://x', { ...base, isSettings: () => true, sensitiveAllowed: () => false })).toBe(false);
    // infantil na busca comum continua permitido
    expect(deliverVoiceText('desenho', { ...base, sensitiveAllowed: () => false })).toBe(true);
    expect(field.value).toBe('desenho');
    // campo password nunca é considerado editável por voz
    const pass = new FakeField(); pass.type = 'password';
    expect(isEditableVoiceField(pass)).toBe(false);
    expect(focusedVoiceField({ activeElement: pass })).toBeNull();
  });
});

describe('aviso de privacidade da voz', () => {
  function env(accepted: boolean) {
    const saved: Record<string, unknown> = accepted ? { [VOICE_NOTICE_KEY]: true } : {};
    let onYes: (() => void) | undefined;
    let text = '';
    return {
      saved,
      store: { load: <T,>(k: string, f: T): T => (k in saved ? (saved[k] as T) : f), save: (k: string, v: unknown) => { saved[k] = v; } },
      modal: { confirm: (t: string, y: () => void) => { text = t; onYes = y; } },
      accept: () => onYes?.(),
      shown: () => text,
    };
  }
  it('na primeira vez mostra o aviso e só executa depois de aceitar', () => {
    const e = env(false);
    const run = vi.fn();
    withVoiceNotice(e.store, e.modal, run);
    expect(run).not.toHaveBeenCalled();
    expect(e.shown()).toBe(tr('voice.notice'));
    expect(e.shown()).toMatch(/n[ãa]o grava|does not record|no graba/i);
    e.accept();
    expect(run).toHaveBeenCalledOnce();
    expect(e.saved[VOICE_NOTICE_KEY]).toBe(true);
  });
  it('depois de aceito não pergunta de novo; cancelar não executa nem grava', () => {
    const e = env(true);
    const run = vi.fn();
    withVoiceNotice(e.store, e.modal, run);
    expect(run).toHaveBeenCalledOnce();
    expect(e.shown()).toBe('');
    const c = env(false);
    const run2 = vi.fn();
    withVoiceNotice(c.store, c.modal, run2);
    expect(run2).not.toHaveBeenCalled();
    expect(c.saved[VOICE_NOTICE_KEY]).toBeUndefined();
  });
});
