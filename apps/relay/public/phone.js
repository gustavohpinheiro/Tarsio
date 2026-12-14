import { SecureChannel, derivePairSecret, base64url, unbase64url } from './protocol.js';
const lang = (navigator.language || 'pt').slice(0, 2);
const words = {
  pt: ['Conectando…','Conectado','Desconectado; tentando novamente…','Leia o QR na TV para parear.','Voltar','Texto para o campo selecionado','Enviar texto','Enviar fonte','URL ou conteúdo M3U','Enviar M3U','Endereço do servidor','Usuário','Senha','Enviar Xtream','Esquecer aparelho','Não conectado'],
  en: ['Connecting…','Connected','Disconnected; retrying…','Scan the QR on the TV to pair.','Back','Text for the focused field','Send text','Send source','M3U URL or content','Send M3U','Server address','Username','Password','Send Xtream','Forget device','Not connected'],
  es: ['Conectando…','Conectado','Desconectado; reconectando…','Escanea el QR en la TV para vincular.','Volver','Texto para el campo seleccionado','Enviar texto','Enviar fuente','URL o contenido M3U','Enviar M3U','Dirección del servidor','Usuario','Contraseña','Enviar Xtream','Olvidar dispositivo','Sin conexión']
};
const t = words[lang] || words.pt, $ = id => document.getElementById(id);
['back','textLabel','sendText','sourceTitle','m3uLabel','sendM3u','urlLabel','userLabel','passwordLabel','sendXtream','forget'].forEach((id, i) => $(id).textContent = t[i + 4]);
document.documentElement.lang = words[lang] ? lang : 'pt';
const directions = lang === 'en' ? ['Up', 'Down', 'Left', 'Right'] : lang === 'es' ? ['Arriba', 'Abajo', 'Izquierda', 'Derecha'] : ['Cima', 'Baixo', 'Esquerda', 'Direita'];
['up', 'down', 'left', 'right'].forEach((key, i) => document.querySelector('[data-key="' + key + '"]').setAttribute('aria-label', directions[i]));
const STORE = 'tarsio.relay.pair.v1', TTL = 90 * 86400000;
let pair, channel, ws, timer, retry, delay = 1000, sendQueue = Promise.resolve(), receiveQueue = Promise.resolve(), stopped = false;
const sent = [];
function status(text) { $('status').textContent = text; }
function save() { localStorage.setItem(STORE, JSON.stringify(pair)); }
async function initialize() {
  const hash = new URLSearchParams(location.hash.slice(1));
  history.replaceState(null, '', location.pathname + location.search);
  if (hash.has('room') && hash.has('key')) {
    const room = hash.get('room'), seed = unbase64url(hash.get('key'));
    if (!/^[A-Za-z0-9_-]{22,128}$/.test(room)) throw Error('Invalid room');
    pair = { room, secret: base64url(await derivePairSecret(seed)), last: Date.now() }; save();
  } else {
    try { pair = JSON.parse(localStorage.getItem(STORE)); } catch { pair = null; }
    if (!pair || Date.now() - pair.last >= TTL) { localStorage.removeItem(STORE); status(t[3]); return; }
  }
  channel = new SecureChannel(unbase64url(pair.secret), 'phone');
  connect();
}
function connect() {
  if (stopped || document.hidden) return;
  clearTimeout(retry);
  if (ws && ws.readyState < 2) return;
  status(t[0]);
  const url = new URL('/room/' + encodeURIComponent(pair.room), location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'; url.searchParams.set('role', 'phone');
  ws = new WebSocket(url); ws.binaryType = 'arraybuffer';
  ws.onopen = () => { delay = 1000; status(t[1]); timer = setInterval(() => { if (ws.readyState === WebSocket.OPEN) ws.send('ping'); }, 30000); };
  ws.onmessage = event => {
    if (typeof event.data === 'string') return;
    receiveQueue = receiveQueue.then(async () => { const msg = await channel.decrypt(event.data); if (msg) { pair.last = Date.now(); save(); } }).catch(() => {});
  };
  ws.onclose = e => { clearInterval(timer); if (e.code === 1008 && (e.reason === 'Revoked' || e.reason === 'Expired')) { stopped = true; pair = null; localStorage.removeItem(STORE); status(t[3]); return; } if (!stopped && !document.hidden) { status(t[2]); retry = setTimeout(connect, delay); delay = Math.min(delay * 2, 30000); } };
}
function send(message) {
  if (!ws || ws.readyState !== WebSocket.OPEN) { status(t[15]); return; }
  sendQueue = sendQueue.then(async () => {
    for (const frame of await channel.encrypt(message)) {
      while (sent.length && Date.now() - sent[0] >= 61000) sent.shift();
      if (sent.length >= 100) await new Promise(resolve => setTimeout(resolve, Math.max(0, 61000 - (Date.now() - sent[0]))));
      while (sent.length && Date.now() - sent[0] >= 61000) sent.shift();
      if (!ws || ws.readyState !== WebSocket.OPEN || !pair) throw Error('closed');
      ws.send(frame); sent.push(Date.now());
    }
    pair.last = Date.now(); save();
  }).catch(() => status(t[2]));
}
document.querySelectorAll('[data-key]').forEach(el => el.addEventListener('click', () => send({ type: 'key', key: el.dataset.key })));
$('sendText').onclick = () => send({ type: 'text', text: $('text').value });
$('sendM3u').onclick = () => send({ type: 'source', kind: 'm3u', value: $('m3u').value });
$('sendXtream').onclick = () => send({ type: 'source', kind: 'xtream', url: $('url').value, username: $('username').value, password: $('password').value });
$('forget').onclick = () => { stopped = true; clearTimeout(retry); clearInterval(timer); localStorage.removeItem(STORE); if (ws) ws.close(); status(t[3]); };
document.addEventListener('visibilitychange', () => { if (document.hidden) { if (ws) ws.close(); } else if (pair && !stopped && (!ws || ws.readyState > 1)) connect(); });
initialize().catch(() => status(t[3]));
