// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.isHttpUrl
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceType

@OptIn(ExperimentalCoroutinesApi::class)
class FonteUrlTest : VmTest() {
    @Test fun urlVaziaOuSemEsquemaHttpEhRejeitada() {
        listOf("", "   ", "ftp://x.com/a", "exemplo.com/lista", "http://", "https:///x", "http://a b.com", "http://.x").forEach {
            assertFalse("deveria rejeitar '$it'", isHttpUrl(it))
        }
        listOf("http://a.com/l.m3u", " HTTPS://host:8080/get.php?username=u&password=p ", "http://u:p@host/x").forEach {
            assertTrue("deveria aceitar '$it'", isHttpUrl(it))
        }
    }

    @Test fun adicionarM3uComUrlVaziaMostraErroEspecificoSemChamarONucleo() = runTest(dispatcher) {
        val core = object : StubCore() {
            var chamadas = 0
            override fun addSourceM3u(name: String, url: String, userAgent: String?): String { chamadas++; return "id" }
        }
        val vm = SettingsViewModel(core, dispatcher)
        vm.addM3u("Lista", "  ", null, "ok"); advanceUntilIdle()
        assertEquals(CoreError.SOURCE_URL_INVALID, vm.ui.value.message)
        assertTrue(vm.ui.value.messageIsError)
        assertEquals(0, core.chamadas)
        vm.addM3u("Lista", "http://exemplo.invalid/l.m3u", null, "ok"); advanceUntilIdle()
        assertEquals(1, core.chamadas)
    }

    @Test fun xtreamSemUsuarioTemMensagemPropria() = runTest(dispatcher) {
        val vm = SettingsViewModel(StubCore(), dispatcher)
        vm.addXtream("X", "http://exemplo.invalid", " ", "senha", null, "ok"); advanceUntilIdle()
        assertEquals(CoreError.SOURCE_USER_MISSING, vm.ui.value.message)
    }

    @Test fun editarXtreamComUsuarioEmBrancoTemMensagemPropria() = runTest(dispatcher) {
        val core = object : StubCore() { var chamadas = 0 }
        core.state.value = snapshot().copy(sources = listOf(SourceInfo("s", "Painel", SourceType.XTREAM, "https://exemplo.invalid", null, null, null, false, null, null)))
        val vm = SettingsViewModel(core, dispatcher)
        vm.updateSource("s", "Painel", "https://exemplo.invalid", "  ", null, null, "ok"); advanceUntilIdle()
        assertEquals(CoreError.SOURCE_USER_MISSING, vm.ui.value.message)
    }
}
