// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import org.junit.Assert.assertEquals
import org.junit.Test

class DeviceFormTest {
    @Test fun classifiesByTvModeAndSmallestWidth() {
        assertEquals(DeviceForm.TV, deviceForm(true, 320))
        assertEquals(DeviceForm.PHONE, deviceForm(false, 599))
        assertEquals(DeviceForm.TABLET, deviceForm(false, 600))
    }
    @Test fun tvKeepsRemoteNavigationAndCannotEnterPip() {
        org.junit.Assert.assertFalse(usesPhoneNavigation(DeviceForm.TV))
        org.junit.Assert.assertTrue(usesPhoneNavigation(DeviceForm.PHONE))
        org.junit.Assert.assertFalse(usesPhoneNavigation(DeviceForm.TABLET))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.TV, 35, true, true, true, false))
    }
    @Test fun pipRequiresSupportedActiveUnobstructedPlayback() {
        org.junit.Assert.assertTrue(canEnterPip(DeviceForm.PHONE, 26, true, true, true, false))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.PHONE, 25, true, true, true, false))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.PHONE, 35, false, true, true, false))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.PHONE, 35, true, false, true, false))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.PHONE, 35, true, true, false, false))
        org.junit.Assert.assertFalse(canEnterPip(DeviceForm.PHONE, 35, true, true, true, true))
    }
    @Test fun dragPreviewIsClamped() {
        assertEquals(60_000L, io.github.gustavohpinheiro.tarsio.player.seekPreviewPosition(30_000, 120_000, 25f, 100))
        assertEquals(0L, io.github.gustavohpinheiro.tarsio.player.seekPreviewPosition(30_000, 120_000, -100f, 100))
        assertEquals(120_000L, io.github.gustavohpinheiro.tarsio.player.seekPreviewPosition(30_000, 120_000, 100f, 100))
    }
    @Test fun tvFeaturesOverrideWidthAndKeyboardDoesNotOverrideTouch() {
        assertEquals(DeviceForm.TV, deviceForm(false, 540, hasLeanback = true, hasTouchscreen = false))
        assertEquals(DeviceForm.TV, deviceForm(false, 540, hasLeanback = true, hasTouchscreen = true))
        assertEquals(DeviceForm.TV, deviceForm(false, 960, hasTelevisionFeature = true))
        assertEquals(DeviceForm.TV, deviceForm(false, 960, hasTouchscreen = false))
        assertEquals(DeviceForm.TABLET, deviceForm(false, 800, hasTouchscreen = true))
    }
    @Test fun dismissingPipWhileStoppedPausesButExpandingDoesNot() {
        org.junit.Assert.assertTrue(shouldPauseAfterPipExit(inPip = false, activityStopped = true))
        org.junit.Assert.assertFalse(shouldPauseAfterPipExit(inPip = false, activityStopped = false))
        org.junit.Assert.assertFalse(shouldPauseAfterPipExit(inPip = true, activityStopped = true))
    }

    @Test fun distinguishesPhoneTabletFoldableChromebookOfficialTvAndGenericBox() {
        // Telefone real (mesmo com controle/tela externa): bateria + telefonia mantêm PHONE
        assertEquals(DeviceForm.PHONE, deviceForm(false, 412, hasTouchscreen = true, hasBattery = true, hasTelephony = true, hasDpad = true))
        // Tablet Wi-Fi real (sem telefonia, com bateria): mesmo plugado em HDMI/controle, segue TABLET
        assertEquals(DeviceForm.TABLET, deviceForm(false, 800, hasTouchscreen = true, hasBattery = true, hasTelephony = false, hasDpad = true, hasLargeExternalDisplay = true))
        // Dobrável fechado e aberto
        assertEquals(DeviceForm.PHONE, deviceForm(false, 374, hasTouchscreen = true, hasBattery = true, hasTelephony = true))
        assertEquals(DeviceForm.TABLET, deviceForm(false, 720, hasTouchscreen = true, hasBattery = true, hasTelephony = true))
        // Chromebook e Chromebox (PC nunca cai como TV)
        assertEquals(DeviceForm.TABLET, deviceForm(false, 1024, hasTouchscreen = true, hasBattery = true, hasTelephony = false, isPc = true))
        assertEquals(DeviceForm.TABLET, deviceForm(false, 1024, hasTouchscreen = true, hasBattery = false, hasTelephony = false, isPc = true))
        // TV oficial
        assertEquals(DeviceForm.TV, deviceForm(true, 540, hasLeanback = true))
        // TV box genérico com firmware de celular (sem leanback, sem modo TV, declara touchscreen, mas sem bateria nem telefonia + D-pad/HDMI/sem touch físico)
        assertEquals(DeviceForm.TV, deviceForm(false, 360, hasTouchscreen = true, hasBattery = false, hasTelephony = false, hasDpad = true, hasTouchInput = true))
        assertEquals(DeviceForm.TV, deviceForm(false, 480, hasTouchscreen = true, hasBattery = false, hasTelephony = false, hasLargeExternalDisplay = true, hasTouchInput = true))
        assertEquals(DeviceForm.TV, deviceForm(false, 360, hasTouchscreen = true, hasBattery = false, hasTelephony = false, hasTouchInput = false))
    }
}
