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
  ['playerOpen', 'playerPlay', 'playerPause', 'playerStop', 'playerSuspend', 'playerSeek', 'playerRect', 'playerRectClipped',
    'playerSelectTrack', 'playerAudio', 'playerFilter', 'playerKeepAwake', 'exitApp'].forEach(function (method) {
    bridge[method] = function () { native(method, Array.prototype.slice.call(arguments)); };
  });
  window.TarsioNative = bridge;
  // what only a computer has: the window, the volume, the file dialog
  window.TarsioShell = { call: native };

  // every load of the page starts without video: a reload would otherwise leave it playing behind
  native('pageStarted', []);
  window.addEventListener('contextmenu', function (event) {
    // the web view's menu offers "reload"; text fields keep it for copy and paste
    if (!typing(event.target)) event.preventDefault();
  });

  var badgeTimer = 0;
  function badge(text, icon) {
    var element = document.getElementById('desktop-badge');
    if (!element) {
      element = document.createElement('div');
      element.id = 'desktop-badge';
      element.style.cssText = 'position:fixed;top:48px;right:24px;z-index:9999;padding:8px 12px;border-radius:8px;' +
        'display:flex;align-items:center;background:rgba(10,21,38,.9);color:#fff;pointer-events:none;' +
        "font:500 14px 'Tarsio Rounded',sans-serif;font-variant-numeric:tabular-nums";
      document.body.appendChild(element);
    }
    element.textContent = '';
    if (icon) {
      var picture = document.createElement('span');
      picture.style.cssText = 'display:flex;margin-right:8px';
      picture.innerHTML = '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" ' +
        'stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">' + icon + '</svg>';
      element.appendChild(picture);
    }
    element.appendChild(document.createTextNode(text));
    element.style.display = 'flex';
    clearTimeout(badgeTimer);
    badgeTimer = setTimeout(function () { element.style.display = 'none'; }, 1500);
  }
  function sound(state) {
    if (!state) return;
    var speaker = '<path d="M4 9h4l5-4v14l-5-4H4z"/>';
    badge(Math.round(state.volume) + '%', speaker + (state.muted ? '<path d="M16 9l5 6M21 9l-5 6"/>' : '<path d="M16 9a5 5 0 0 1 0 6"/>'));
  }
  // a text field has the focus, or the page takes typed letters (search, catalog, dialogs)
  function typing(target) {
    // a slider (the volume) is not a text field: the shortcuts keep working after using it
    var field = !!target && (target.tagName === 'INPUT' ? target.type !== 'range' : target.tagName === 'TEXTAREA' || target.isContentEditable);
    if (field) return true;
    return !!window.__tnTextExpected && window.__tnTextExpected() === true;
  }

  // capture phase: these keys reach the shell before the page maps them as a remote control
  window.addEventListener('keydown', function (event) {
    var used = false;
    var key = event.key;
    if (event.ctrlKey && (key === 'o' || key === 'O')) {
      // a key held down must not open the dialog, or switch the screen, again and again
      if (!event.repeat) native('openPlaylist', []);
      used = true;
    } else if (event.ctrlKey && (key === 'q' || key === 'Q')) {
      native('exitApp', []);
      used = true;
    } else if (event.ctrlKey || event.altKey || event.metaKey) {
      return;
    } else if (key === 'F11' || (!typing(event.target) && (key === 'f' || key === 'F'))) {
      if (!event.repeat) native('toggleFullscreen', []);
      used = true;
    } else if (key === 'Escape') {
      // an open dialog closes first; the page does that
      if (window.__tnDialogOpen && window.__tnDialogOpen() === true) return;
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
