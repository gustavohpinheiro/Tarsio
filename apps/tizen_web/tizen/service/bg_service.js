// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/*
 * Serviço em segundo plano do Samsung Tizen Smart Hub Preview (Personal Preview).
 *
 * Documentação pública Samsung:
 *  - Requer `<tizen:metadata key="http://samsung.com/tv/metadata/use.preview" value="bg_service"/>`
 *    e `<tizen:service id="TarsioIPTV.bg_service" ...>` no `config.xml`.
 *  - Exige certificado de PARCEIRO Samsung para empacotar/instalar `<tizen:service>`.
 *  - Política obrigatória da Samsung: chamar `tizen.application.getCurrentApplication().exit()`
 *    após `webapis.preview.setPreviewData(...)` (o sistema mata o serviço após 5 min se ficar aberto).
 */
'use strict';

var EMPTY_PREVIEW = '{"sections":[]}';

function exitService() {
  try {
    tizen.application.getCurrentApplication().exit();
  } catch (e) {
    /* ignorado */
  }
}

function readPayloadFromRequest() {
  try {
    var appCtrl = tizen.application.getCurrentApplication().getRequestedAppControl();
    var data = appCtrl && appCtrl.appControl && appCtrl.appControl.data;
    if (!Array.isArray(data)) return null;
    for (var i = 0; i < data.length; i++) {
      if (data[i] && data[i].key === 'PAYLOAD' && Array.isArray(data[i].value) && data[i].value[0]) {
        return String(data[i].value[0]);
      }
    }
  } catch (e) {
    /* ignorado */
  }
  return null;
}

function readPayloadFromFile(done) {
  try {
    tizen.filesystem.resolve(
      'wgt-private',
      function (dir) {
        try {
          var file = dir.resolve('smart_hub_preview.json');
          file.readAsText(
            function (txt) { done(txt || EMPTY_PREVIEW); },
            function () { done(EMPTY_PREVIEW); },
            'UTF-8'
          );
        } catch (e) {
          done(EMPTY_PREVIEW);
        }
      },
      function () { done(EMPTY_PREVIEW); },
      'r'
    );
  } catch (e) {
    done(EMPTY_PREVIEW);
  }
}

function publishPreview(jsonText) {
  var payload = EMPTY_PREVIEW;
  try {
    var parsed = JSON.parse(jsonText);
    if (parsed && Array.isArray(parsed.sections)) {
      payload = JSON.stringify(parsed);
    }
  } catch (e) {
    payload = EMPTY_PREVIEW;
  }
  try {
    if (typeof webapis !== 'undefined' && webapis.preview && typeof webapis.preview.setPreviewData === 'function') {
      webapis.preview.setPreviewData(payload, exitService, exitService);
      return;
    }
  } catch (e) {
    /* sem webapis.preview */
  }
  exitService();
}

module.exports.onStart = function () {
  /* Inicialização; o trabalho real roda em onRequest */
};

module.exports.onRequest = function () {
  var direct = readPayloadFromRequest();
  if (direct) {
    publishPreview(direct);
    return;
  }
  readPayloadFromFile(publishPreview);
};
