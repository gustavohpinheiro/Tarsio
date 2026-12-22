// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.tmdbEstimateText
import io.github.gustavohpinheiro.tarsio.core.tmdbMaskText
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.TmdbStatus

class TmdbFormatTest {
    @Test fun mascaraMostraSoBolinhas() {
        assertEquals("", tmdbMaskText(false))
        val m = tmdbMaskText(true)
        assertTrue(m.isNotEmpty() && m.all { it == '•' })
        assertFalse(m.contains("chave-de-teste"))
    }

    @Test fun estimativaDeTempo() {
        assertEquals("~1 min", tmdbEstimateText(0))
        assertEquals("~1 min", tmdbEstimateText(30))
        assertEquals("~4 min", tmdbEstimateText(181))
        assertEquals("~59 min", tmdbEstimateText(3540))
        assertEquals("~1 h 00 min", tmdbEstimateText(3600))
        assertEquals("~1 h 05 min", tmdbEstimateText(3900))
        assertEquals("~2 h 30 min", tmdbEstimateText(9000))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class TmdbSettingsViewModelTest : VmTest() {

    @Test fun acoesChamamONucleo() = runTest(dispatcher) {
        val c = StubCore().apply { tmdb = TmdbStatus(false, 0u, 0u, 0u, null, true, true, false, 5u, 9u, 40u, 120u, false, null, false, null) }
        val vm = SettingsViewModel(c, dispatcher)
        vm.load(); advanceUntilIdle()
        assertEquals(40u, vm.ui.value.tmdb?.queue)
        vm.tmdbStart(false); advanceUntilIdle()
        vm.tmdbStart(true); advanceUntilIdle()
        vm.tmdbCancel(); advanceUntilIdle()
        vm.tmdbSetAuto(false); advanceUntilIdle()
        vm.tmdbSetVerifyAll(true); advanceUntilIdle()
        vm.tmdbSaveKey("chave-de-teste", "ok", "falha"); advanceUntilIdle()
        vm.tmdbClearKey("removida"); advanceUntilIdle()
        assertEquals(
            listOf("tmdbStart:false", "tmdbStart:true", "tmdbCancel", "tmdbAuto:false", "tmdbVerifyAll:true", "tmdbSave:14", "tmdbClear"),
            c.calls.filter { it.startsWith("tmdb") },
        )
        assertEquals("removida", vm.ui.value.message)
    }

    @Test fun testeDeChaveMostraOkOuErro() = runTest(dispatcher) {
        val c = StubCore()
        val vm = SettingsViewModel(c, dispatcher)
        vm.tmdbTestKey("chave-de-teste", "aceita"); advanceUntilIdle()
        assertEquals("aceita", vm.ui.value.tmdbTestResult)
        assertFalse(vm.ui.value.tmdbTestIsError)
        c.tmdbTestError = "Chave recusada"
        vm.tmdbTestKey("chave-de-teste", "aceita"); advanceUntilIdle()
        assertTrue(vm.ui.value.tmdbTestResult.orEmpty().contains("Chave recusada"))
        assertTrue(vm.ui.value.tmdbTestIsError)
    }
}
