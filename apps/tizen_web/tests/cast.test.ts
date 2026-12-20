import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { CastClient, castButtonMode, nativeCast, parseCastState, NO_CAST, CAST_PENDING_MS, type CastHost, type CastNotice, type NativeCast } from '../src/core/cast';
import { hasKey, setLang, tr } from '../src/ui/strings';

const state = (over: Record<string, unknown> = {}) => JSON.stringify({ available: true, devices: true, session: 'none', name: '', castingId: '', notice: '', ...over });

interface Fake extends NativeCast { calls: string[]; sent: { id: string; opts: Record<string, unknown> }[]; reply: string; stateJson: string }

function fakeBridge(over: Partial<NativeCast> = {}): Fake {
  const f: Fake = {
    calls: [],
    sent: [],
    reply: 'ok',
    stateJson: state(),
    available: () => true,
    state() { f.calls.push('state'); return f.stateJson; },
    startSession() { f.calls.push('startSession'); return true; },
    cast(id, opts) { f.calls.push('cast'); f.sent.push({ id, opts: JSON.parse(opts) }); return f.reply; },
    stop() { f.calls.push('stop'); },
    revalidate() { f.calls.push('revalidate'); },
    ...over,
  };
  return f;
}

function make(bridge?: Fake) {
  const win: CastHost = bridge ? { TarsioCast: bridge } : {};
  const notices: CastNotice[] = [];
  const client = new CastClient(win, (n) => notices.push(n));
  const push = (s: unknown) => win.__tnCast?.onState?.(s);
  return { win, client, notices, push };
}

describe('Chromecast: botão só com a ponte', () => {
  it('sem ponte (Tizen, navegador) nada aparece e nada quebra', () => {
    const { client, win } = make();
    expect(client.supported()).toBe(false);
    expect(client.canCast()).toBe(false);
    expect(client.isCasting()).toBe(false);
    expect(client.start({ id: 'a', startMs: 0, title: '', image: '', url: '' })).toBe('unavailable');
    expect(() => { client.stop(); client.revalidate(); }).not.toThrow();
    expect(win.__tnCast).toBeUndefined();
    expect(castButtonMode(client, 'a')).toBe('hidden');
  });

  it('sem cliente ou sem item o botão também some', () => {
    expect(castButtonMode(undefined, 'a')).toBe('hidden');
    const { client } = make(fakeBridge());
    expect(castButtonMode(client, null)).toBe('hidden');
  });

  it('ponte sem Play Services ou sem aparelho: botão escondido', () => {
    const none = fakeBridge({ state: () => state({ available: false, devices: false }) });
    expect(make(none).client.canCast()).toBe(false);
    const noDevices = fakeBridge({ state: () => state({ devices: false }) });
    expect(make(noDevices).client.canCast()).toBe(false);
  });

  it('com ponte, framework pronto e aparelho na rede o botão aparece', () => {
    const { client } = make(fakeBridge());
    expect(client.canCast()).toBe(true);
    expect(castButtonMode(client, 'a')).toBe('cast');
    expect(castButtonMode(client, 'a', false)).toBe('hidden'); // ex.: catch-up
  });

  it('o framework é perguntado uma vez só, na primeira necessidade (preguiçoso)', () => {
    const bridge = fakeBridge();
    const { client } = make(bridge);
    expect(bridge.calls).toEqual([]);
    client.canCast(); client.canCast(); client.getState();
    expect(bridge.calls).toEqual(['state']);
  });

  it('o estado pode chegar depois (casco inicia sem bloquear) e a tela é avisada', () => {
    const bridge = fakeBridge({ state: () => state({ available: false, devices: false }) });
    const { client, push } = make(bridge);
    const seen = vi.fn();
    client.onChange(seen);
    expect(client.canCast()).toBe(false);

    push({ available: true, devices: true, session: 'none', name: '', castingId: '', notice: '' });

    expect(client.canCast()).toBe(true);
    expect(seen).toHaveBeenCalledTimes(1);
    push(state()); // JSON de texto também vale; sem mudança não avisa de novo
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it('em transmissão o botão vira Parar, mesmo sem aparelho listado', () => {
    const { client, push } = make(fakeBridge());
    client.canCast();
    push({ available: true, devices: false, session: 'connected', name: 'Sala', castingId: 'x:1' });
    expect(client.isCasting('x:1')).toBe(true);
    expect(client.isCasting('x:2')).toBe(false);
    expect(castButtonMode(client, 'x:1')).toBe('stop');
    expect(castButtonMode(client, 'x:2')).toBe('cast'); // conectado: dá para trocar
  });

  it('textos de estado lixo viram "sem transmissão"', () => {
    for (const bad of [null, undefined, 3, 'não é json', '[]', '{"available":"sim"}']) {
      const { state: s } = parseCastState(bad);
      expect(s.available).toBe(false);
    }
    expect(parseCastState('{"session":"x","name":5,"castingId":{}}').state).toEqual(NO_CAST);
  });

  it('nativeCast ignora objeto incompleto ou que lança', () => {
    expect(nativeCast({ TarsioCast: {} as NativeCast })).toBeNull();
    const win = {} as CastHost;
    Object.defineProperty(win, 'TarsioCast', { get() { throw new Error('x'); } });
    expect(nativeCast(win)).toBeNull();
  });
});

describe('Chromecast: transmitir', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  const target = { id: 'src:9', startMs: 90_500.7, title: 'Filme', image: 'https://img/c.jpg', url: 'http://alt/movie/u/p/9.mp4' };

  it('item aceito: o casco recebe só id, posição, título, imagem e a variante do URL', () => {
    const bridge = fakeBridge();
    const { client } = make(bridge);
    client.canCast();
    const started = vi.fn();

    expect(client.start(target, started)).toBe('ok');

    expect(started).toHaveBeenCalledTimes(1);
    expect(bridge.sent).toEqual([{ id: 'src:9', opts: { startMs: 90_500, title: 'Filme', image: 'https://img/c.jpg', url: 'http://alt/movie/u/p/9.mp4' } }]);
  });

  it('autorização negada pelo núcleo: não anuncia início', () => {
    const bridge = fakeBridge();
    bridge.reply = 'denied';
    const { client } = make(bridge);
    const started = vi.fn();

    expect(client.start(target, started)).toBe('denied');

    expect(started).not.toHaveBeenCalled();
  });

  it('resposta estranha ou ponte que lança viram erro', () => {
    const odd = fakeBridge(); odd.reply = 'talvez';
    expect(make(odd).client.start(target)).toBe('error');
    const boom = fakeBridge({ cast: () => { throw new Error('x'); } });
    expect(make(boom).client.start(target)).toBe('error');
  });

  it('sem sessão: abre a escolha de aparelho e transmite ao conectar', () => {
    const bridge = fakeBridge();
    bridge.reply = 'nosession';
    const { client, push } = make(bridge);
    client.canCast();
    const started = vi.fn();

    expect(client.start(target, started)).toBe('pending');
    expect(bridge.calls).toEqual(['state', 'cast', 'startSession']);
    expect(started).not.toHaveBeenCalled();

    bridge.reply = 'ok';
    push({ available: true, devices: true, session: 'connected', name: 'Sala', castingId: '' });

    expect(started).toHaveBeenCalledTimes(1);
    expect(bridge.sent).toHaveLength(2);
    expect(bridge.calls.filter(c => c === 'startSession')).toHaveLength(1);
  });

  it('conectando (usuário já escolheu): não reabre a escolha de aparelho', () => {
    const bridge = fakeBridge();
    bridge.reply = 'nosession';
    const { client, push } = make(bridge);
    client.canCast();
    push({ available: true, devices: true, session: 'connecting' });

    expect(client.start(target)).toBe('pending');
    expect(bridge.calls).not.toContain('startSession');
  });

  it('pedido pendente expira e não transmite sozinho depois', () => {
    const bridge = fakeBridge();
    bridge.reply = 'nosession';
    const { client, push } = make(bridge);
    client.canCast();
    const started = vi.fn();
    client.start(target, started);

    vi.advanceTimersByTime(CAST_PENDING_MS + 1);
    bridge.reply = 'ok';
    push({ available: true, devices: true, session: 'connected' });

    expect(started).not.toHaveBeenCalled();
    expect(bridge.sent).toHaveLength(1);
  });

  it('negado depois de conectar avisa e não inicia', () => {
    const bridge = fakeBridge();
    bridge.reply = 'nosession';
    const { client, push, notices } = make(bridge);
    client.canCast();
    const started = vi.fn();
    client.start(target, started);

    bridge.reply = 'denied';
    push({ available: true, devices: true, session: 'connected' });

    expect(started).not.toHaveBeenCalled();
    expect(notices).toEqual(['denied']);
  });

  it('não consegue abrir a escolha de aparelho: indisponível', () => {
    const bridge = fakeBridge({ startSession: () => false });
    bridge.reply = 'nosession';
    expect(make(bridge).client.start(target)).toBe('unavailable');
  });

  it('avisos do casco (acesso mudou, erro) chegam uma vez e cancelam pendência', () => {
    const bridge = fakeBridge();
    const { client, push, notices } = make(bridge);
    client.canCast();
    push({ available: true, devices: true, session: 'none', castingId: '', notice: 'access' });
    push({ available: true, devices: true, session: 'none', castingId: '', notice: 'nada' });
    expect(notices).toEqual(['access']);
  });

  it('parar e revalidar só falam com o casco quando faz sentido', () => {
    const bridge = fakeBridge();
    const { client, push } = make(bridge);
    client.canCast();
    client.revalidate(); // sem transmissão: nada a reconferir
    expect(bridge.calls).not.toContain('revalidate');

    push({ available: true, devices: true, session: 'connected', castingId: 'src:9' });
    client.revalidate();
    client.stop();

    expect(bridge.calls.slice(-2)).toEqual(['revalidate', 'stop']);
  });

  it('o URL nunca vai ao console', () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((m) => vi.spyOn(console, m).mockImplementation(() => {}));
    const bridge = fakeBridge();
    const { client } = make(bridge);
    client.start({ ...target, url: 'http://prov/movie/usuario/senha-secreta/9.mp4' });
    bridge.reply = 'error';
    client.start({ ...target, url: 'http://prov/movie/usuario/senha-secreta/9.mp4' });
    for (const s of spies) expect(s).not.toHaveBeenCalled();
    spies.forEach((s) => s.mockRestore());
  });
});

describe('Chromecast: textos pt/en/es', () => {
  it('toda chave existe nos três idiomas', () => {
    const keys = ['cast.button', 'cast.stop', 'cast.to', 'cast.access', 'cast.denied', 'cast.error', 'cast.unavailable'];
    for (const lang of ['pt-BR', 'en', 'es'] as const) {
      setLang(lang);
      for (const k of keys) {
        expect(hasKey(k)).toBe(true);
        expect(tr(k, 'Sala')).not.toBe(k);
        expect(tr(k, 'Sala').length).toBeGreaterThan(3);
      }
      expect(tr('cast.to', 'Sala')).toContain('Sala');
    }
    setLang('pt-BR');
  });
});
