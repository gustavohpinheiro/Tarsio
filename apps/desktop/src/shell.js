// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro
//
// Injected before the page: the two bridges of the thin shell (`window.TarsioCore` and
// `window.TarsioNative`, synchronous as on Android) and the keyboard and mouse habits of a computer.
(function () {
  'use strict';
  if (window.top !== window || (location.hostname !== 'tarsio.localhost' && location.protocol !== 'tarsio:')) return;

  function post(path, body) {
    var request = new XMLHttpRequest();
    request.open('POST', path, false);
    request.send(JSON.stringify(body));
    return request.status === 200 ? request.responseText : '';
  }
  function native(method, args) {
    var reply = post('/__native', [method].concat(args));
    return reply ? JSON.parse(reply) : null;
  }

  window.TarsioCore = { call: function (method, args) { return post('/__core', [method, args]) || 'u'; } };

  var bridge = {};
  ['playerOpen', 'playerPlay', 'playerPause', 'playerStop', 'playerSuspend', 'playerSeek', 'playerRect',
    'playerSelectTrack', 'playerAudio', 'playerFilter', 'exitApp'].forEach(function (method) {
    bridge[method] = function () { native(method, Array.prototype.slice.call(arguments)); };
  });
  window.TarsioNative = bridge;

  // every load of the page starts without video: a reload would otherwise leave it playing behind
  native('pageStarted', []);
  window.addEventListener('contextmenu', function (event) {
    // the web view's menu offers "reload"; text fields keep it for copy and paste
    if (!typing(event.target)) event.preventDefault();
  });

  var badgeTimer = 0;
  function badge(text) {
    var element = document.getElementById('desktop-badge');
    if (!element) {
      element = document.createElement('div');
      element.id = 'desktop-badge';
      element.style.cssText = 'position:fixed;top:24px;right:24px;z-index:9999;padding:8px 16px;border-radius:8px;' +
        'background:rgba(10,21,38,.85);color:#fff;font:700 20px sans-serif;pointer-events:none';
      document.body.appendChild(element);
    }
    element.textContent = text;
    element.style.display = 'block';
    clearTimeout(badgeTimer);
    badgeTimer = setTimeout(function () { element.style.display = 'none'; }, 1500);
  }
  function sound(state) {
    if (state) badge(state.muted ? '\uD83D\uDD07' : '\uD83D\uDD0A ' + Math.round(state.volume) + '%');
  }
  // a text field has the focus, or the page takes typed letters (search, catalog, dialogs)
  function typing(target) {
    if (!!target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) return true;
    return !!window.__tnTextExpected && window.__tnTextExpected() === true;
  }

  // capture phase: these keys reach the shell before the page maps them as a remote control
  window.addEventListener('keydown', function (event) {
    var used = false;
    var key = event.key;
    if (event.ctrlKey && (key === 'o' || key === 'O')) {
      native('openPlaylist', []);
      used = true;
    } else if (event.ctrlKey || event.altKey || event.metaKey) {
      return;
    } else if (key === 'F11' || (!typing(event.target) && (key === 'f' || key === 'F'))) {
      native('toggleFullscreen', []);
      used = true;
    } else if (key === 'Escape') {
      used = native('leaveFullscreen', []) === true;
    } else if (!typing(event.target) && native('isPlaying', []) === true) {
      if (key === 'm' || key === 'M') { sound(native('toggleMute', [])); used = true; }
      else if (key === '+' || key === '=') { sound(native('changeVolume', [5])); used = true; }
      else if (key === '-') { sound(native('changeVolume', [-5])); used = true; }
      else if (key === '[' || key === ']') {
        var state = native('changeSpeed', [key === ']' ? 0.25 : -0.25]);
        if (state) badge(state.speed + '\u00D7');
        used = true;
      }
    }
    if (used) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }, true);

  window.addEventListener('dblclick', function (event) {
    var target = event.target;
    if (typing(target) || (target.closest && target.closest('button, a, select, .focusable'))) return;
    if (native('isPlaying', []) === true) native('toggleFullscreen', []);
  });
})();
