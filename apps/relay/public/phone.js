// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { SecureChannel, derivePairSecret, deriveEntryToken, base64url, unbase64url } from './protocol.js';
const lang = (navigator.language || 'pt').slice(0, 2);
const words = {
  pt: {
    connecting: 'Conectando…', connected: 'Conectado', disconnected: 'Desconectado; tentando novamente…', scan: 'Leia o QR na TV para parear.',
    notConnected: 'Não conectado', needUrl: 'Informe uma URL M3U', tooFast: 'Muitos comandos; aguarde um instante.',
    remoteTitle: 'Controle remoto', typeTitle: 'Digitar na TV', textLabel: 'Texto para o campo selecionado na TV', sendText: 'Enviar texto',
    textHint: 'Na TV, abra a busca ou selecione um campo de texto antes de enviar.',
    sourceTitle: 'Adicionar fonte', m3uLabel: 'URL ou conteúdo M3U', m3uUrlLabel: 'URL M3U', sendM3u: 'Enviar M3U',
    urlLabel: 'Endereço do servidor', userLabel: 'Usuário', passwordLabel: 'Senha', sendXtream: 'Enviar Xtream', forget: 'Esquecer aparelho',
    up: 'Cima', down: 'Baixo', left: 'Esquerda', right: 'Direita', ok: 'OK', back: 'Voltar', play_pause: 'Reproduzir ou pausar',
    rw: 'Retroceder', ff: 'Avançar', ch_up: 'Canal +', ch_down: 'Canal −',
    'text.ok': 'Texto enviado', 'text.nofield': 'A TV não tem campo de texto ativo. Abra a busca ou selecione um campo.',
    'text.blocked': 'A TV recusou: perfil infantil ou tela de configuração.', 'text.invalid': 'A TV não aceitou o texto.',
    'source.ok': 'Fonte adicionada na TV', 'source.blocked': 'A TV recusou: perfil infantil.', 'source.invalid': 'A TV não aceita esses dados de fonte.',
    'source.rejected': 'A TV recusou a fonte. Confira os dados.',
    accountTitle: 'Conta Tarsio', accModeLabel: 'Ação', accOptLogin: 'Entrar na conta', accOptCreate: 'Criar conta nova',
    accUserLabel: 'Usuário', accPassLabel: 'Senha', accDeviceLabel: 'Nome desta TV (ex.: Sala)', sendAccount: 'Enviar para a TV',
    needAccountFields: 'Informe usuário e senha (e nome da TV ao criar).',
    'account.ok': 'Credenciais enviadas. Confirme na TV.', 'account.blocked': 'A TV recusou: perfil infantil.',
    'account.weak': 'Senha fraca (use >= 12 caracteres ou >= 4 palavras).', 'account.invalid_cred': 'Usuário ou senha inválidos.',
    'account.rejected': 'Não foi possível concluir na TV.', 'account.invalid': 'Dados da conta inválidos.'
  },
  en: {
    connecting: 'Connecting…', connected: 'Connected', disconnected: 'Disconnected; retrying…', scan: 'Scan the QR on the TV to pair.',
    notConnected: 'Not connected', needUrl: 'Enter an M3U URL', tooFast: 'Too many commands; wait a moment.',
    remoteTitle: 'Remote control', typeTitle: 'Type on the TV', textLabel: 'Text for the field selected on the TV', sendText: 'Send text',
    textHint: 'On the TV, open search or select a text field before sending.',
    sourceTitle: 'Add source', m3uLabel: 'M3U URL or content', m3uUrlLabel: 'M3U URL', sendM3u: 'Send M3U',
    urlLabel: 'Server address', userLabel: 'Username', passwordLabel: 'Password', sendXtream: 'Send Xtream', forget: 'Forget device',
    up: 'Up', down: 'Down', left: 'Left', right: 'Right', ok: 'OK', back: 'Back', play_pause: 'Play or pause',
    rw: 'Rewind', ff: 'Fast forward', ch_up: 'Channel +', ch_down: 'Channel −',
    'text.ok': 'Text sent', 'text.nofield': 'The TV has no active text field. Open search or select a field.',
    'text.blocked': 'The TV refused: kids profile or settings screen.', 'text.invalid': 'The TV did not accept the text.',
    'source.ok': 'Source added on the TV', 'source.blocked': 'The TV refused: kids profile.', 'source.invalid': 'The TV does not accept this source data.',
    'source.rejected': 'The TV refused the source. Check the details.',
    accountTitle: 'Tarsio Account', accModeLabel: 'Action', accOptLogin: 'Sign in', accOptCreate: 'Create new account',
    accUserLabel: 'Username', accPassLabel: 'Password', accDeviceLabel: 'This TV name (e.g. Living Room)', sendAccount: 'Send to TV',
    needAccountFields: 'Enter username and password (and TV name when creating).',
    'account.ok': 'Credentials sent. Finish on the TV.', 'account.blocked': 'The TV refused: kids profile.',
    'account.weak': 'Weak password (use >= 12 chars or >= 4 words).', 'account.invalid_cred': 'Invalid username or password.',
    'account.rejected': 'Could not complete on the TV.', 'account.invalid': 'Invalid account details.'
  },
  es: {
    connecting: 'Conectando…', connected: 'Conectado', disconnected: 'Desconectado; reconectando…', scan: 'Escanea el QR en la TV para vincular.',
    notConnected: 'Sin conexión', needUrl: 'Introduce una URL M3U', tooFast: 'Demasiados comandos; espera un momento.',
    remoteTitle: 'Control remoto', typeTitle: 'Escribir en la TV', textLabel: 'Texto para el campo seleccionado en la TV', sendText: 'Enviar texto',
    textHint: 'En la TV, abre la búsqueda o selecciona un campo de texto antes de enviar.',
    sourceTitle: 'Añadir fuente', m3uLabel: 'URL o contenido M3U', m3uUrlLabel: 'URL M3U', sendM3u: 'Enviar M3U',
    urlLabel: 'Dirección del servidor', userLabel: 'Usuario', passwordLabel: 'Contraseña', sendXtream: 'Enviar Xtream', forget: 'Olvidar dispositivo',
    up: 'Arriba', down: 'Abajo', left: 'Izquierda', right: 'Derecha', ok: 'OK', back: 'Volver', play_pause: 'Reproducir o pausar',
    rw: 'Retroceder', ff: 'Avanzar', ch_up: 'Canal +', ch_down: 'Canal −',
    'text.ok': 'Texto enviado', 'text.nofield': 'La TV no tiene un campo de texto activo. Abre la búsqueda o selecciona un campo.',
    'text.blocked': 'La TV lo rechazó: perfil infantil o pantalla de ajustes.', 'text.invalid': 'La TV no aceptó el texto.',
    'source.ok': 'Fuente añadida en la TV', 'source.blocked': 'La TV lo rechazó: perfil infantil.', 'source.invalid': 'La TV no acepta estos datos de fuente.',
    'source.rejected': 'La TV rechazó la fuente. Revisa los datos.',
    accountTitle: 'Cuenta Tarsio', accModeLabel: 'Acción', accOptLogin: 'Iniciar sesión', accOptCreate: 'Crear cuenta nueva',
    accUserLabel: 'Usuario', accPassLabel: 'Contraseña', accDeviceLabel: 'Nombre de esta TV (ej.: Salón)', sendAccount: 'Enviar a la TV',
    needAccountFields: 'Introduce usuario y contraseña (y nombre de TV al crear).',
    'account.ok': 'Credenciales enviadas. Termina en la TV.', 'account.blocked': 'La TV lo rechazó: perfil infantil.',
    'account.weak': 'Contraseña débil (usa >= 12 caracteres o >= 4 palabras).', 'account.invalid_cred': 'Usuario o contraseña incorrectos.',
    'account.rejected': 'No se pudo completar en la TV.', 'account.invalid': 'Datos de cuenta no válidos.'
  }
};
const t = words[lang] || words.pt, $ = id => document.getElementById(id);
const ids = {
  remoteTitle: 'remoteTitle', typeTitle: 'typeTitle', textLabel: 'textLabel', sendText: 'sendText', textHint: 'textHint',
  sourceTitle: 'sourceTitle', m3uLabel: 'm3uLabel', sendM3u: 'sendM3u', urlLabel: 'urlLabel', userLabel: 'userLabel', passwordLabel: 'passwordLabel', sendXtream: 'sendXtream',
  accountTitle: 'accountTitle', accModeLabel: 'accModeLabel', accOptLogin: 'accOptLogin', accOptCreate: 'accOptCreate', accUserLabel: 'accUserLabel', accPassLabel: 'accPassLabel', accDeviceLabel: 'accDeviceLabel', sendAccount: 'sendAccount',
  forget: 'forget'
};
for (const [key, id] of Object.entries(ids)) { const el = $(id); if (el) el.textContent = t[key]; }
document.querySelectorAll('[data-i18n]').forEach(el => { el.textContent = t[el.dataset.i18n]; });
document.querySelectorAll('[data-i18n-label]').forEach(el => el.setAttribute('aria-label', t[el.dataset.i18nLabel]));
document.documentElement.lang = words[lang] ? lang : 'pt';
const STORE = 'tarsio.relay.pair.v1', TTL = 90 * 86400000, LIMIT = 100, STALE_KEY_MS = 3000;
let pair, channel, token, ws, timer, retry, delay = 1000, sendQueue = Promise.resolve(), receiveQueue = Promise.resolve(), stopped = false;
let connectedAt = 0, keySeq = 0, pendingText = null;
const sent = [];
let queued = 0;
function status(text) { $('status').textContent = text; }
function save() { localStorage.setItem(STORE, JSON.stringify(pair)); }
function makeChannel() {
  return new SecureChannel(unbase64url(pair.secret), 'phone', { received: pair.received, onReceive: received => { if (pair) { pair.received = received; save(); } } });
}
// Controls only work while the room socket is open (the TV ignores anything else anyway).
function link(on) { document.querySelectorAll('[data-needs-link]').forEach(el => { el.disabled = !on; }); }
function budget() { while (sent.length && Date.now() - sent[0] >= 61000) sent.shift(); return sent.length; }
async function initialize() {
  link(false);
  const hash = new URLSearchParams(location.hash.slice(1));
  history.replaceState(null, '', location.pathname + location.search);
  if (hash.has('room') && hash.has('key')) {
    const room = hash.get('room'), seed = unbase64url(hash.get('key'));
    if (!/^[A-Za-z0-9_-]{22,128}$/.test(room)) throw Error('Invalid room');
    pair = { room, secret: base64url(await derivePairSecret(seed)), created: Date.now(), upload: hash.get('file') === '1' }; save();
  } else {
    try { pair = JSON.parse(localStorage.getItem(STORE)); } catch { pair = null; }
    if (!pair || !pair.created || Date.now() - pair.created >= TTL) { localStorage.removeItem(STORE); status(t.scan); return; }
  }
  // Replay counters of TV frames (acknowledgements) survive reloads like the TV's own.
  channel = makeChannel();
  if (!pair.upload) { $('m3uLabel').textContent = t.m3uUrlLabel; $('m3u').rows = 1; $('m3u').inputMode = 'url'; }
  token = await deriveEntryToken(unbase64url(pair.secret));
  connect();
}
function connect() {
  if (stopped || document.hidden) return;
  clearTimeout(retry);
  if (ws && ws.readyState < 2) return;
  status(t.connecting);
  const url = new URL('/room/' + encodeURIComponent(pair.room), location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'; url.searchParams.set('role', 'phone');
  if (Date.now() - pair.created >= TTL) { stopped = true; localStorage.removeItem(STORE); status(t.scan); return; }
  const socket = ws = new WebSocket(url, token); socket.binaryType = 'arraybuffer';
  let lastPong = Date.now();
  let activeChannel = channel;
  socket.onopen = () => {
    if (ws !== socket) return;
    delay = 1000; connectedAt = performance.now(); keySeq = 0;
    activeChannel = channel = makeChannel();
    status(t.connected); link(true);
    timer = setInterval(() => { if (socket.readyState === WebSocket.OPEN) { if (Date.now() - lastPong > 70000) socket.close(); else socket.send('ping'); } }, 30000);
  };
  socket.onmessage = event => {
    if (event.data === 'pong') { lastPong = Date.now(); return; }
    if (typeof event.data === 'string' || !activeChannel) return;
    const ch = activeChannel;
    receiveQueue = receiveQueue.then(async () => { const message = await ch.decrypt(event.data); if (message) acknowledged(message); }).catch(() => {});
  };
  socket.onclose = e => {
    if (ws !== socket) return;
    clearInterval(timer); link(false); pendingText = null;
    if (e.code === 1008 && (e.reason === 'Revoked' || e.reason === 'Expired')) { stopped = true; pair = null; localStorage.removeItem(STORE); status(t.scan); return; }
    if (!stopped && !document.hidden) { status(t.disconnected); retry = setTimeout(connect, delay); delay = Math.min(delay * 2, 30000); }
  };
}
// The TV answers text and source messages with { type: 'ack', of, ok, reason? }; anything else is ignored.
function acknowledged(message) {
  if (!message || message.type !== 'ack' || (message.of !== 'text' && message.of !== 'source' && message.of !== 'account')) return;
  const text = t[message.of + '.' + (message.ok === true ? 'ok' : String(message.reason || ''))];
  status(text || t[message.of + '.invalid']);
}
// Keys are dropped (not queued) when the per-minute budget is spent or they waited too long: a stale
// "up" arriving seconds later would move the TV focus unexpectedly. Pending text uses latest-wins.
function send(message, key = false) {
  if (!ws || ws.readyState !== WebSocket.OPEN || !channel) { status(t.notConnected); return; }
  const activeWs = ws, activeChannel = channel;
  const isText = message && message.type === 'text';
  if (isText) {
    if (pendingText && pendingText.ws === activeWs && pendingText.channel === activeChannel) {
      pendingText.message = message;
      return;
    }
    pendingText = { message, ws: activeWs, channel: activeChannel };
  }
  const at = performance.now();
  if (key && budget() + queued >= LIMIT) { status(t.tooFast); return; }
  const payload = key ? { ...message, seq: ++keySeq, at: Math.max(0, at - connectedAt) } : message;
  queued++;
  sendQueue = sendQueue.then(async () => {
    if (key && performance.now() - at > STALE_KEY_MS) return;
    if (ws !== activeWs || channel !== activeChannel || ws.readyState !== WebSocket.OPEN || !pair) {
      if (pendingText && pendingText.ws === activeWs && pendingText.channel === activeChannel) pendingText = null;
      if (isText || key) return;
      throw Error('closed');
    }
    const body = isText ? (() => {
      if (!pendingText || pendingText.ws !== activeWs || pendingText.channel !== activeChannel) return null;
      const next = pendingText.message; pendingText = null; return next;
    })() : payload;
    if (!body) return;
    for (const frame of await activeChannel.encrypt(body)) {
      if (budget() >= LIMIT) await new Promise(resolve => setTimeout(resolve, Math.max(0, 61000 - (Date.now() - sent[0]))));
      budget();
      if (key && performance.now() - at > STALE_KEY_MS) return;
      if (ws !== activeWs || channel !== activeChannel || ws.readyState !== WebSocket.OPEN || !pair) throw Error('closed');
      activeWs.send(frame); sent.push(Date.now());
    }
  }).catch(() => { if (!stopped && ws === activeWs) status(t.disconnected); }).then(() => { queued--; });
}
document.querySelectorAll('[data-key]').forEach(el => el.addEventListener('click', () => send({ type: 'key', key: el.dataset.key }, true)));
const sendText = () => send({ type: 'text', text: $('text').value });
$('sendText').onclick = sendText;
$('text').addEventListener('keydown', event => { if (event.key === 'Enter' && !event.isComposing) { event.preventDefault(); sendText(); } });
$('sendM3u').onclick = () => { const value = $('m3u').value; if (!pair?.upload && !/^https?:\/\//i.test(value)) { status(t.needUrl); return; } send({ type: 'source', kind: 'm3u', value }); };
$('sendXtream').onclick = () => send({ type: 'source', kind: 'xtream', url: $('url').value, username: $('username').value, password: $('password').value });
if ($('sendAccount')) $('sendAccount').onclick = () => {
  const op = ($('accOp')?.value === 'create') ? 'create' : 'login';
  const username = ($('accUser')?.value || '').trim();
  const password = $('accPass')?.value || '';
  const deviceName = ($('accDevice')?.value || '').trim();
  if (!username || !password || (op === 'create' && !deviceName)) { status(t.needAccountFields); return; }
  send({ type: 'account', op, username, password, ...(deviceName ? { deviceName } : {}) });
};
$('forget').onclick = () => { stopped = true; clearTimeout(retry); clearInterval(timer); pendingText = null; channel = null; localStorage.removeItem(STORE); pair = null; link(false); if (ws) ws.close(); status(t.scan); };
document.addEventListener('visibilitychange', () => { if (document.hidden) { if (ws) ws.close(); } else if (pair && !stopped && (!ws || ws.readyState > 1)) connect(); });
initialize().catch(() => status(t.scan));
