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
}
