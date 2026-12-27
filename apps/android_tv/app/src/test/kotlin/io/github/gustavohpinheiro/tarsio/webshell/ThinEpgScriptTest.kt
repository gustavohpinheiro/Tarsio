// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.EngineEvent

class ThinEpgScriptTest {
    @Test
    fun guiaImportadoRedesenhaAPagina() {
        assertEquals("window.__tnThinChanged&&window.__tnThinChanged()", thinEpgScript(EngineEvent.EpgImported(3uL)))
    }

    @Test
    fun falhaDoGuiaChegaComOMotivo() {
        assertTrue(thinEpgScript(EngineEvent.EpgFailed("sem resposta"))!!.contains("__tnThinEpgFailed(\"sem resposta\")"))
    }

    @Test
    fun outrosEventosNaoMexemNaPagina() {
        assertNull(thinEpgScript(EngineEvent.SourceRefreshFailed("a", "x", "y")))
    }

    @Test
    fun cancelamentoOuAdiamentoDeListaEnviaIdleParaAPagina() {
        val script = thinSourceStatusScript(EngineEvent.SourceRefreshEnded("s1"))
        assertTrue(script != null && script.contains("__tnThinSourceStatus('idle',\"s1\",'','')"))
    }
}
