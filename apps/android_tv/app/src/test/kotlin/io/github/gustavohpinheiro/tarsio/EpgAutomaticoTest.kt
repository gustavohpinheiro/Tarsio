// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.iptv_ffi.EpgSourceInfo
import uniffi.iptv_ffi.EpgSourceOriginKind
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.SourceType

@OptIn(ExperimentalCoroutinesApi::class)
class EpgAutomaticoTest : VmTest() {
    @Test fun configuracoesMostramFonteAutomaticaEContagem() = runTest(dispatcher) {
        val core = object : StubCore() {
            override fun epgSources() = listOf(EpgSourceInfo("e", "Automático do provedor", "epg-secret://ref", EpgSourceOriginKind.AUTO_PLAYLIST, true, 0, 123L, 5uL, 10uL, null))
            override fun epgBindingCount(sourceId: String) = 3uL
            override fun sourceStats(sourceId: String) = SourceStats(8u, 0u, 0u, null)
        }
        core.state.value = snapshot().copy(sources = listOf(SourceInfo("s", "Lista", SourceType.M3U_URL, "https://example.invalid/list", null, null, null, false, null, null)))
        val vm = SettingsViewModel(core, dispatcher)
        vm.load(); advanceUntilIdle()
        assertEquals("Automático do provedor", vm.ui.value.epgSources.single().name)
        assertEquals(3uL, vm.ui.value.epgMatched)
        assertEquals(8uL, vm.ui.value.epgChannels)
    }
}
