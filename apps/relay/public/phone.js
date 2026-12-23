// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { SecureChannel, derivePairSecret, deriveEntryToken, base64url, unbase64url } from './protocol.js';
const words = {
  pt: {
    subtitle: 'Controle pelo celular', viewsLabel: 'Telas', viewRemote: 'Controle', viewList: 'Lista', langLabel: 'Idioma',
    fileLabel: 'Arquivo da lista (.m3u)', fileHint: 'O conteúdo vai cifrado direto para a TV (até 3 MB).', tabFile: 'Arquivo', pickFile: 'Escolher arquivo', noFile: 'Nenhum arquivo escolhido', sendFile: 'Enviar arquivo',
    needFile: 'Escolha um arquivo .m3u', readError: 'Não consegui ler o arquivo. Escolha de novo.', badFile: 'Este arquivo não é uma lista M3U.', bigFile: 'Arquivo grande demais (máximo 3 MB).',
    needXtream: 'Informe endereço, usuário e senha.',
    expired: 'Este pareamento venceu ou foi encerrado.', expiredHelp: 'Na TV, abra o QR de novo e leia com a câmera.',
    lostHelp: 'Confira a internet do celular e se a TV está ligada.', unknown: 'Não sei se a TV recebeu; confira na TV.', waiting: 'Enviado. Aguardando a TV confirmar…',
    noAnswer: 'A TV ainda não respondeu. Confira se ela está ligada, com o Tarsio aberto.',
    scanHelp: 'O pareamento começa pelo QR que a TV mostra.',
    nopairTitle: 'Como parear', 'nopair1': 'Na TV, abra Configurações > Aparelhos pareados > Parear celular.', nopair2: 'Aponte a câmera deste celular para o QR.', nopair3: 'Abra o link que aparecer. Pronto.',
    connecting: 'Conectando…', 'connected': 'Conectado à TV', disconnected: 'Desconectado; tentando novamente…', scan: 'Leia o QR na TV para parear.',
    notConnected: 'Não conectado', needUrl: 'Informe uma URL M3U', tooFast: 'Muitos comandos; aguarde um instante.',
    typeTitle: 'Digitar na TV', textLabel: 'Texto para o campo selecionado na TV', sendText: 'Enviar texto',
    textHint: 'Na TV, abra a busca ou selecione um campo de texto antes de enviar.',
    sourceTitle: 'Cadastrar lista', m3uLabel: 'URL ou conteúdo M3U', m3uUrlLabel: 'URL M3U', sending: 'Enviando…', goRemote: 'Ir para o controle', sendM3u: 'Enviar lista',
    urlLabel: 'Endereço do servidor', userLabel: 'Usuário', passwordLabel: 'Senha', sendXtream: 'Enviar lista', forgetAsk: 'Esquecer esta TV? Você vai precisar ler o QR de novo.', forgetNo: 'Cancelar', forgetYes: 'Esquecer', forget: 'Esquecer aparelho',
    up: 'Cima', down: 'Baixo', left: 'Esquerda', right: 'Direita', ok: 'OK', back: 'Voltar', play_pause: 'Reproduzir ou pausar',
    rw: 'Retroceder', ff: 'Avançar', ch_up: 'Canal +', ch_down: 'Canal −',
    'text.ok': 'Texto enviado', 'text.nofield': 'A TV não tem campo de texto ativo. Abra a busca ou selecione um campo.',
    'text.blocked': 'A TV recusou: perfil infantil ou tela de configuração.', 'text.invalid': 'A TV não aceitou o texto.',
    'source.ok': 'A TV recebeu: lista adicionada', 'source.blocked': 'A TV recusou: perfil infantil. Na TV, troque para um perfil adulto e envie de novo.', 'source.invalid': 'A TV não aceita esses dados de fonte.',
    'source.rejected': 'A TV recusou a fonte. Confira os dados.',
    accountTitle: 'Conta Tarsio', accModeLabel: 'Ação', accOptLogin: 'Entrar na conta', accOptCreate: 'Criar conta nova',
    accUserLabel: 'Usuário', accPassLabel: 'Senha', accDeviceLabel: 'Nome desta TV (ex.: Sala)', sendAccount: 'Enviar para a TV',
    needAccountFields: 'Informe usuário e senha (e nome da TV ao criar).',
    'account.ok': 'Credenciais enviadas. Confirme na TV.', 'account.blocked': 'A TV recusou: perfil infantil. Na TV, troque para um perfil adulto e envie de novo.',
    'account.weak': 'Senha fraca. Use 12 caracteres ou mais, ou uma frase com 4 palavras.', 'account.invalid_cred': 'Usuário ou senha inválidos.',
    'account.rejected': 'Não foi possível concluir na TV.', 'account.invalid': 'Dados da conta inválidos.'
  },
  en: {
    subtitle: 'Phone control', viewsLabel: 'Views', viewRemote: 'Remote', viewList: 'Playlist', langLabel: 'Language',
    fileLabel: 'Playlist file (.m3u)', fileHint: 'The content goes encrypted straight to the TV (up to 3 MB).', tabFile: 'File', pickFile: 'Choose file', noFile: 'No file chosen', sendFile: 'Send file',
    needFile: 'Choose an .m3u file', readError: 'Could not read the file. Choose it again.', badFile: 'This file is not an M3U playlist.', bigFile: 'File too large (3 MB maximum).',
    needXtream: 'Enter address, username and password.',
    expired: 'This pairing expired or was ended.', expiredHelp: 'On the TV, open the QR again and scan it with the camera.',
    lostHelp: 'Check the phone\'s internet and that the TV is on.', unknown: 'I don\'t know whether the TV got it; check on the TV.', waiting: 'Sent. Waiting for the TV to confirm…',
    noAnswer: 'The TV has not answered yet. Check that it is on, with Tarsio open.',
    scanHelp: 'Pairing starts with the QR shown by the TV.',
    nopairTitle: 'How to pair', 'nopair1': 'On the TV, open Settings > Paired devices > Pair phone.', nopair2: 'Point this phone\'s camera at the QR.', nopair3: 'Open the link that appears. Done.',
    connecting: 'Connecting…', 'connected': 'Connected to the TV', disconnected: 'Disconnected; retrying…', scan: 'Scan the QR on the TV to pair.',
    notConnected: 'Not connected', needUrl: 'Enter an M3U URL', tooFast: 'Too many commands; wait a moment.',
    typeTitle: 'Type on the TV', textLabel: 'Text for the field selected on the TV', sendText: 'Send text',
    textHint: 'On the TV, open search or select a text field before sending.',
    sourceTitle: 'Add playlist', m3uLabel: 'M3U URL or content', m3uUrlLabel: 'M3U URL', sending: 'Sending…', goRemote: 'Go to the remote', sendM3u: 'Send playlist',
    urlLabel: 'Server address', userLabel: 'Username', passwordLabel: 'Password', sendXtream: 'Send playlist', forgetAsk: 'Forget this TV? You will need to scan the QR again.', forgetNo: 'Cancel', forgetYes: 'Forget', forget: 'Forget device',
    up: 'Up', down: 'Down', left: 'Left', right: 'Right', ok: 'OK', back: 'Back', play_pause: 'Play or pause',
    rw: 'Rewind', ff: 'Fast forward', ch_up: 'Channel +', ch_down: 'Channel −',
    'text.ok': 'Text sent', 'text.nofield': 'The TV has no active text field. Open search or select a field.',
    'text.blocked': 'The TV refused: kids profile or settings screen.', 'text.invalid': 'The TV did not accept the text.',
    'source.ok': 'The TV got it: playlist added', 'source.blocked': 'The TV refused: kids profile. On the TV, switch to an adult profile and send again.', 'source.invalid': 'The TV does not accept this source data.',
    'source.rejected': 'The TV refused the source. Check the details.',
    accountTitle: 'Tarsio Account', accModeLabel: 'Action', accOptLogin: 'Sign in', accOptCreate: 'Create new account',
    accUserLabel: 'Username', accPassLabel: 'Password', accDeviceLabel: 'This TV name (e.g. Living Room)', sendAccount: 'Send to TV',
    needAccountFields: 'Enter username and password (and TV name when creating).',
    'account.ok': 'Credentials sent. Finish on the TV.', 'account.blocked': 'The TV refused: kids profile. On the TV, switch to an adult profile and send again.',
    'account.weak': 'Weak password. Use 12 characters or more, or a phrase of 4 words.', 'account.invalid_cred': 'Invalid username or password.',
    'account.rejected': 'Could not complete on the TV.', 'account.invalid': 'Invalid account details.'
  },
  es: {
    subtitle: 'Control desde el móvil', viewsLabel: 'Vistas', viewRemote: 'Control', viewList: 'Lista', langLabel: 'Idioma',
    fileLabel: 'Archivo de la lista (.m3u)', fileHint: 'El contenido va cifrado directo a la TV (hasta 3 MB).', tabFile: 'Archivo', pickFile: 'Elegir archivo', noFile: 'Ningún archivo elegido', sendFile: 'Enviar archivo',
    needFile: 'Elige un archivo .m3u', readError: 'No pude leer el archivo. Elígelo de nuevo.', badFile: 'Este archivo no es una lista M3U.', bigFile: 'Archivo demasiado grande (máximo 3 MB).',
    needXtream: 'Introduce dirección, usuario y contraseña.',
    expired: 'Esta vinculación venció o se cerró.', expiredHelp: 'En la TV, abre el QR otra vez y escanéalo con la cámara.',
    lostHelp: 'Revisa la conexión del móvil y que la TV esté encendida.', unknown: 'No sé si la TV lo recibió; compruébalo en la TV.', waiting: 'Enviado. Esperando que la TV confirme…',
    noAnswer: 'La TV aún no respondió. Revisa que esté encendida, con Tarsio abierto.',
    scanHelp: 'La vinculación empieza con el QR que muestra la TV.',
    nopairTitle: 'Cómo vincular', 'nopair1': 'En la TV, abre Ajustes > Dispositivos vinculados > Vincular teléfono.', nopair2: 'Apunta la cámara de este móvil al QR.', nopair3: 'Abre el enlace que aparezca. Listo.',
    connecting: 'Conectando…', 'connected': 'Conectado a la TV', disconnected: 'Desconectado; reconectando…', scan: 'Escanea el QR en la TV para vincular.',
    notConnected: 'Sin conexión', needUrl: 'Introduce una URL M3U', tooFast: 'Demasiados comandos; espera un momento.',
    typeTitle: 'Escribir en la TV', textLabel: 'Texto para el campo seleccionado en la TV', sendText: 'Enviar texto',
    textHint: 'En la TV, abre la búsqueda o selecciona un campo de texto antes de enviar.',
    sourceTitle: 'Añadir lista', m3uLabel: 'URL o contenido M3U', m3uUrlLabel: 'URL M3U', sending: 'Enviando…', goRemote: 'Ir al control', sendM3u: 'Enviar lista',
    urlLabel: 'Dirección del servidor', userLabel: 'Usuario', passwordLabel: 'Contraseña', sendXtream: 'Enviar lista', forgetAsk: '¿Olvidar esta TV? Tendrás que escanear el QR otra vez.', forgetNo: 'Cancelar', forgetYes: 'Olvidar', forget: 'Olvidar dispositivo',
    up: 'Arriba', down: 'Abajo', left: 'Izquierda', right: 'Derecha', ok: 'OK', back: 'Volver', play_pause: 'Reproducir o pausar',
    rw: 'Retroceder', ff: 'Avanzar', ch_up: 'Canal +', ch_down: 'Canal −',
    'text.ok': 'Texto enviado', 'text.nofield': 'La TV no tiene un campo de texto activo. Abre la búsqueda o selecciona un campo.',
    'text.blocked': 'La TV lo rechazó: perfil infantil o pantalla de ajustes.', 'text.invalid': 'La TV no aceptó el texto.',
    'source.ok': 'La TV lo recibió: lista añadida', 'source.blocked': 'La TV lo rechazó: perfil infantil. En la TV, cambia a un perfil adulto y envía de nuevo.', 'source.invalid': 'La TV no acepta estos datos de fuente.',
    'source.rejected': 'La TV rechazó la fuente. Revisa los datos.',
    accountTitle: 'Cuenta Tarsio', accModeLabel: 'Acción', accOptLogin: 'Iniciar sesión', accOptCreate: 'Crear cuenta nueva',
    accUserLabel: 'Usuario', accPassLabel: 'Contraseña', accDeviceLabel: 'Nombre de esta TV (ej.: Salón)', sendAccount: 'Enviar a la TV',
    needAccountFields: 'Introduce usuario y contraseña (y nombre de TV al crear).',
    'account.ok': 'Credenciales enviadas. Termina en la TV.', 'account.blocked': 'La TV lo rechazó: perfil infantil. En la TV, cambia a un perfil adulto y envía de nuevo.',
    'account.weak': 'Contraseña débil. Usa 12 caracteres o más, o una frase de 4 palabras.', 'account.invalid_cred': 'Usuario o contraseña incorrectos.',
    'account.rejected': 'No se pudo completar en la TV.', 'account.invalid': 'Datos de cuenta no válidos.'
  }
};
const $ = id => document.getElementById(id);
const LANG_STORE = 'tarsio.lang.choice';
const HTML_LANG = { pt: 'pt-BR', en: 'en', es: 'es' };
// The saved choice wins, then the first known browser language, then English.
function detectLang() {
  let saved = null;
  try { saved = localStorage.getItem(LANG_STORE); } catch { /* private mode */ }
  if (words[saved]) return saved;
  const list = navigator.languages?.length ? navigator.languages : [navigator.language || ''];
  for (const tag of list) { const primary = String(tag).toLowerCase().split('-')[0]; if (words[primary]) return primary; }
  return 'en';
}
let lang = detectLang(), t = words[lang];
const TEXT_IDS = ['subtitle', 'viewRemote', 'viewList', 'typeTitle', 'textLabel', 'sendText', 'textHint', 'sourceTitle', 'urlLabel', 'userLabel', 'passwordLabel', 'sendXtream',
  'sendM3u', 'tabFile', 'fileLabel', 'fileHint', 'sendFile', 'nopairTitle', 'nopair1', 'nopair2', 'nopair3',
  'accountTitle', 'accModeLabel', 'accOptLogin', 'accOptCreate', 'accUserLabel', 'accPassLabel', 'accDeviceLabel', 'sendAccount', 'forget', 'forgetAsk', 'forgetNo', 'forgetYes', 'goRemote', 'pickFile'];
let current = { key: '', kind: 'wait', help: '' }, refusalTimer;
function showFileName() { $('fileName').textContent = $('file').files?.[0]?.name || t.noFile; }
// One playlist or account send at a time: the TV answers only with the kind, so a second one could not be
// told apart from the first. All four buttons stay off until that kind is answered, the link drops, or this
// long passes after the last frame left.
const SENDING_MS = 15000, SEND_BUTTONS = ['sendM3u', 'sendXtream', 'sendFile', 'sendAccount'];
let sending = null, sendingTimer;
function lockSend(type, id) {
  clearTimeout(sendingTimer); $('sent').hidden = true;
  sending = { type, id };
  for (const button of SEND_BUTTONS) $(button).disabled = true;
  $(id).textContent = t.sending;
  return sending;
}
function stopSending() {
  clearTimeout(sendingTimer);
  if (!sending) return;
  $(sending.id).textContent = t[sending.id];
  for (const button of SEND_BUTTONS) $(button).disabled = !(ws && ws.readyState === WebSocket.OPEN);
  sending = null;
}
function submit(message, job) { if (!send(message, false, job)) stopSending(); }
function paint() {
  for (const id of TEXT_IDS) { const el = $(id); if (el) el.textContent = t[id]; }
  if (sending) $(sending.id).textContent = t.sending;
  showFileName();
  if (!$('sent').hidden) $('sentText').textContent = t['source.ok'];
  const m3uLabel = $('m3uLabel'); if (m3uLabel) m3uLabel.textContent = pair && !pair.upload ? t.m3uUrlLabel : t.m3uLabel;
  document.querySelectorAll('[data-i18n]').forEach(el => { el.textContent = t[el.dataset.i18n]; });
  document.querySelectorAll('[data-i18n-label]').forEach(el => el.setAttribute('aria-label', t[el.dataset.i18nLabel]));
  $('lang').value = lang; $('lang').setAttribute?.('aria-label', t.langLabel);
  document.documentElement.lang = HTML_LANG[lang];
  render();
}
function render() {
  if (current.key) $('status').textContent = t[current.key];
  $('help').textContent = current.help ? t[current.help] : '';
  const card = $('state'); if (card) card.dataset.kind = current.kind;
}
// `key` names a translated string so a language change can repaint what is on screen.
function status(key, kind = 'wait', help = '') { clearTimeout(refusalTimer); current = { key, kind, help }; render(); }
function help(key) { current.help = key; render(); }
// Without a usable pairing there is nothing to control: show how to pair instead.
function paired(on) { $('nopair').hidden = on; $('controls').hidden = !on; $('views').hidden = !on; }
// Two views so the remote stays within thumb reach: it comes first once this pairing has sent a playlist.
function showView(remote) {
  $('remotePane').hidden = !remote; $('listPane').hidden = remote;
  $('viewRemote').setAttribute('aria-pressed', String(remote)); $('viewList').setAttribute('aria-pressed', String(!remote));
}
function unpaired(key, helpKey) { status(key, key === 'scan' ? 'wait' : 'err', helpKey); paired(false); }
// The CSP blocks fonts and images by URL, so both are embedded as data and drawn from bytes.
function decorate() {
  const bytes = id => { const text = ($(id)?.textContent || '').trim(); return text ? Uint8Array.from(atob(text), c => c.charCodeAt(0)) : null; };
  const font = bytes('asset-font');
  if (font && typeof FontFace === 'function') new FontFace('Tarsio Rounded', font.buffer, { weight: '400 800' }).load().then(face => document.fonts.add(face)).catch(() => {});
  const mascot = bytes('asset-mascot');
  if (mascot && typeof createImageBitmap === 'function') createImageBitmap(new Blob([mascot], { type: 'image/png' })).then(image => {
    for (const id of ['mascot', 'mascotLarge']) {
      const canvas = $(id), scale = Math.min(canvas.width / image.width, canvas.height / image.height);
      canvas.getContext('2d').drawImage(image, (canvas.width - image.width * scale) / 2, (canvas.height - image.height * scale) / 2, image.width * scale, image.height * scale);
    }
  }).catch(() => {});
}
const STORE = 'tarsio.relay.pair.v1', TTL = 90 * 86400000, LIMIT = 100, STALE_KEY_MS = 3000;
let pair, channel, token, ws, timer, retry, delay = 1000, sendQueue = Promise.resolve(), receiveQueue = Promise.resolve(), stopped = false;
let connectedAt = 0, keySeq = 0, pendingText = null, awaiting;
// True from the moment a message that the TV acknowledges is sent until the answer arrives.
let unanswered = false;
function settle() { clearTimeout(awaiting); unanswered = false; }
const sent = [];
let queued = 0;
function save() { localStorage.setItem(STORE, JSON.stringify(pair)); }
function makeChannel() {
  return new SecureChannel(unbase64url(pair.secret), 'phone', { received: pair.received, onReceive: received => { if (pair) { pair.received = received; save(); } } });
}
// Controls only work while the room socket is open (the TV ignores anything else anyway).
function link(on) { if (!on) stopHold(); document.querySelectorAll('[data-needs-link]').forEach(el => { el.disabled = !on; }); }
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
    if (!pair || !pair.created || Date.now() - pair.created >= TTL) {
      const had = Boolean(pair);
      pair = null; localStorage.removeItem(STORE);
      unpaired(had ? 'expired' : 'scan', had ? 'expiredHelp' : 'scanHelp'); return;
    }
  }
  // Replay counters of TV frames (acknowledgements) survive reloads like the TV's own.
  channel = makeChannel();
  if (pair.upload) $('tabFile').hidden = false;
  else { $('m3uLabel').textContent = t.m3uUrlLabel; $('m3u').rows = 1; $('m3u').inputMode = 'url'; }
  paired(true);
  // The last view picked for this pairing wins; before any pick, a sent playlist puts the remote first.
  showView(pair.view ? pair.view === 'remote' : Boolean(pair.listSent));
  token = await deriveEntryToken(unbase64url(pair.secret));
  connect();
}
function connect() {
  if (stopped || document.hidden) return;
  clearTimeout(retry);
  if (ws && ws.readyState < 2) return;
  status('connecting');
  const url = new URL('/room/' + encodeURIComponent(pair.room), location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'; url.searchParams.set('role', 'phone');
  if (Date.now() - pair.created >= TTL) { stopped = true; localStorage.removeItem(STORE); unpaired('expired', 'expiredHelp'); return; }
  const socket = ws = new WebSocket(url, token); socket.binaryType = 'arraybuffer';
  let lastPong = Date.now();
  let activeChannel = channel;
  socket.onopen = () => {
    if (ws !== socket) return;
    delay = 1000; connectedAt = performance.now(); keySeq = 0;
    activeChannel = channel = makeChannel();
    status('connected', 'on', unanswered ? 'unknown' : ''); link(true);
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
    clearInterval(timer); clearTimeout(awaiting); stopSending(); link(false); pendingText = null;
    if (e.code === 1008 && (e.reason === 'Revoked' || e.reason === 'Expired')) { stopped = true; pair = null; localStorage.removeItem(STORE); unpaired('expired', 'expiredHelp'); return; }
    if (!stopped && !document.hidden) { status('disconnected', 'err', unanswered ? 'unknown' : 'lostHelp'); retry = setTimeout(connect, delay); delay = Math.min(delay * 2, 30000); }
  };
}
const REFUSAL_MS = 6000;
// The TV answers text and source messages with { type: 'ack', of, ok, reason? }; anything else is ignored.
function acknowledged(message) {
  if (!message || message.type !== 'ack' || (message.of !== 'text' && message.of !== 'source' && message.of !== 'account')) return;
  settle();
  if (sending?.type === message.of) stopSending();
  if (message.of === 'source') { $('sent').hidden = message.ok !== true; $('sentText').textContent = message.ok === true ? t['source.ok'] : ''; }
  const key = message.of + '.' + (message.ok === true ? 'ok' : String(message.reason || ''));
  const shown = t[key] ? key : message.of + '.invalid';
  status(shown, message.ok === true ? 'ok' : 'err');
  // After a refusal the card goes back to the connection state, keeping the reason on the second line.
  if (message.ok !== true) refusalTimer = setTimeout(() => { if (current.key === shown && ws?.readyState === WebSocket.OPEN) status('connected', 'on', shown); }, REFUSAL_MS);
  // The TV has the list: do not keep provider credentials on the screen.
  if (message.ok === true && message.of === 'source' && pair) { pair.listSent = true; save(); }
  if (message.ok === true && message.of === 'source') for (const id of ['m3u', 'url', 'username', 'password']) $(id).value = '';
  if (message.ok === true && message.of === 'text') $('text').value = '';
  if (message.ok === true && message.of === 'account') $('accPass').value = '';
}
// Keys are dropped (not queued) when the per-minute budget is spent or they waited too long: a stale
// "up" arriving seconds later would move the TV focus unexpectedly. Pending text uses latest-wins.
function send(message, key = false, job = null) {
  if (!ws || ws.readyState !== WebSocket.OPEN || !channel) { status('notConnected', 'err', 'lostHelp'); return; }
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
  if (key && budget() + queued >= LIMIT) { status('tooFast', 'err'); return; }
  const payload = key ? { ...message, seq: ++keySeq, at: Math.max(0, at - connectedAt) } : message;
  if (!key) {
    // Every non-key message is acknowledged by the TV; say what is going on until it is.
    settle();
    // An earlier result must not sit above the new "waiting" line.
    status('connected', 'on', 'waiting');
  }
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
      if (!key) unanswered = true;
    }
    // The answer is only due once the last frame left; a big playlist may take longer than the deadline to send.
    if (job && sending === job) sendingTimer = setTimeout(stopSending, SENDING_MS);
    if (!key && unanswered) { clearTimeout(awaiting); awaiting = setTimeout(() => help('noAnswer'), 15000); }
  }).catch(() => { stopSending(); if (!stopped && ws === activeWs) status('disconnected', 'err', unanswered ? 'unknown' : 'lostHelp'); }).then(() => { queued--; });
  return true;
}
// Holding an arrow repeats it, slowly enough to stay within the per-minute budget.
// Repetition stops short of the limit so OK, text and playlists still go through in the same minute.
const ARROWS = new Set(['up', 'down', 'left', 'right']), REPEAT_DELAY_MS = 400, REPEAT_EVERY_MS = 600, REPEAT_LIMIT = 80;
let hold;
function stopHold() { clearTimeout(hold); }
function pressKey(key) { navigator.vibrate?.(10); send({ type: 'key', key }, true); }
document.querySelectorAll('[data-key]').forEach(el => {
  const key = el.dataset.key;
  // Per button: a long press that ends without a click must not swallow another key's tap.
  let repeated = false;
  // The click that ends a long press was already sent by the repetition; keyboard clicks have no detail.
  el.addEventListener('click', event => { if (repeated && event?.detail !== 0) { repeated = false; return; } pressKey(key); });
  if (!ARROWS.has(key)) return;
  const again = () => {
    if (!ws || ws.readyState !== WebSocket.OPEN || budget() + queued >= REPEAT_LIMIT) return;
    repeated = true; pressKey(key); hold = setTimeout(again, REPEAT_EVERY_MS);
  };
  el.addEventListener('pointerdown', () => { stopHold(); repeated = false; hold = setTimeout(again, REPEAT_DELAY_MS); });
  for (const end of ['pointerup', 'pointerleave', 'pointercancel', 'blur']) el.addEventListener(end, stopHold);
  el.addEventListener('contextmenu', event => event.preventDefault());
});
globalThis.addEventListener?.('blur', stopHold);
const sendText = () => send({ type: 'text', text: $('text').value });
$('sendText').onclick = sendText;
$('text').addEventListener('keydown', event => { if (event.key === 'Enter' && !event.isComposing) { event.preventDefault(); sendText(); } });
$('sendM3u').onclick = () => {
  if (sending) return;
  const value = $('m3u').value.trim();
  if (!value || (!pair?.upload && !/^https?:\/\//i.test(value))) { status('needUrl', 'err'); return; }
  submit({ type: 'source', kind: 'm3u', value }, lockSend('source', 'sendM3u'));
};
// The native file control cuts its text short on a phone, so the page shows its own button and name.
$('pickFile').onclick = () => $('file').click();
$('file').onchange = showFileName;
const MAX_FILE = 3 * 1024 * 1024;
$('sendFile').onclick = async () => {
  if (sending) return;
  const file = $('file').files?.[0];
  if (!file) { status('needFile', 'err'); return; }
  if (file.size > MAX_FILE) { status('bigFile', 'err'); return; }
  const job = lockSend('source', 'sendFile');
  let value;
  try { value = (await file.text()).replace(/^\uFEFF/, ''); } catch { if (sending === job) { stopSending(); status('readError', 'err'); } return; }
  // The link may have dropped, or the pairing been forgotten, while the file was being read.
  if (sending !== job) return;
  if (!value.trimStart().startsWith('#EXTM3U')) { stopSending(); status('badFile', 'err'); return; }
  submit({ type: 'source', kind: 'm3u', value }, job);
};
function pickView(view) { showView(view === 'remote'); if (pair) { pair.view = view; save(); } }
$('viewRemote').onclick = () => pickView('remote');
$('viewList').onclick = () => pickView('list');
$('goRemote').onclick = () => pickView('remote');
const PANES = { tabM3u: 'paneM3u', tabXtream: 'paneXtream', tabFile: 'paneFile' };
for (const tab of Object.keys(PANES)) $(tab).onclick = () => {
  $('sent').hidden = true;
  for (const [id, pane] of Object.entries(PANES)) { $(id).setAttribute('aria-pressed', String(id === tab)); $(pane).hidden = id !== tab; }
};
$('sendXtream').onclick = () => {
  if (sending) return;
  const url = $('url').value.trim(), username = $('username').value, password = $('password').value;
  if (!url || !username || !password) { status('needXtream', 'err'); return; }
  submit({ type: 'source', kind: 'xtream', url, username, password }, lockSend('source', 'sendXtream'));
};
if ($('sendAccount')) $('sendAccount').onclick = () => {
  if (sending) return;
  const op = ($('accOp')?.value === 'create') ? 'create' : 'login';
  const username = ($('accUser')?.value || '').trim();
  const password = $('accPass')?.value || '';
  const deviceName = ($('accDevice')?.value || '').trim();
  if (!username || !password || (op === 'create' && !deviceName)) { status('needAccountFields', 'err'); return; }
  submit({ type: 'account', op, username, password, ...(deviceName ? { deviceName } : {}) }, lockSend('account', 'sendAccount'));
};
// Forgetting means scanning the QR on the TV again, so it takes a second tap.
function askForget(asking) { $('forgetBox').hidden = !asking; $('forget').hidden = asking; }
$('forget').onclick = () => { askForget(true); $('forgetNo').focus?.(); };
$('forgetNo').onclick = () => { askForget(false); $('forget').focus?.(); };
// Anything typed for the forgotten TV may be a secret (provider and account passwords included).
const TYPED = ['m3u', 'url', 'username', 'password', 'accUser', 'accPass', 'accDevice', 'text', 'file'];
$('forgetYes').onclick = () => {
  askForget(false);
  stopped = true; clearTimeout(retry); clearInterval(timer); pendingText = null; channel = null; localStorage.removeItem(STORE); pair = null; link(false); settle(); if (ws) ws.close(); stopSending();
  for (const id of TYPED) $(id).value = '';
  showFileName(); $('sent').hidden = true; unpaired('scan', 'scanHelp');
};
document.addEventListener('visibilitychange', () => { if (document.hidden) { stopHold(); if (ws) ws.close(); } else if (pair && !stopped && (!ws || ws.readyState > 1)) connect(); });
$('lang').onchange = () => {
  if (!words[$('lang').value]) return;
  lang = $('lang').value; t = words[lang];
  try { localStorage.setItem(LANG_STORE, lang); } catch { /* private mode */ }
  paint();
};
paint();
decorate();
initialize().catch(() => unpaired('scan', 'scanHelp'));
