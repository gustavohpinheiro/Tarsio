// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FrameCaptureTest {
    @Test
    fun `so permite captura quando ha video, surface valida e API 24 ou superior`() {
        assertTrue(FrameCapturePlan.canCapture(sdkInt = 24, surfaceWidth = 1920, surfaceHeight = 1080, surfaceValid = true, hasVideo = true))
        assertFalse(FrameCapturePlan.canCapture(sdkInt = 23, surfaceWidth = 1920, surfaceHeight = 1080, surfaceValid = true, hasVideo = true))
        assertFalse(FrameCapturePlan.canCapture(sdkInt = 30, surfaceWidth = 0, surfaceHeight = 1080, surfaceValid = true, hasVideo = true))
        assertFalse(FrameCapturePlan.canCapture(sdkInt = 30, surfaceWidth = 1920, surfaceHeight = 0, surfaceValid = true, hasVideo = true))
        assertFalse(FrameCapturePlan.canCapture(sdkInt = 30, surfaceWidth = 1920, surfaceHeight = 1080, surfaceValid = false, hasVideo = true))
        assertFalse(FrameCapturePlan.canCapture(sdkInt = 30, surfaceWidth = 1920, surfaceHeight = 1080, surfaceValid = true, hasVideo = false))
    }

    @Test
    fun `reduz quadro preservando proporcao sem ampliar videos menores`() {
        assertEquals(640 to 360, FrameCapturePlan.scaledSize(1920, 1080, 640))
        assertEquals(640 to 266, FrameCapturePlan.scaledSize(1920, 800, 640))
        assertEquals(480 to 360, FrameCapturePlan.scaledSize(480, 360, 640))
        assertNull(FrameCapturePlan.scaledSize(0, 1080, 640))
        assertNull(FrameCapturePlan.scaledSize(1920, -1, 640))
    }

    @Test
    fun `monta data URL JPEG apenas quando ha bytes validos`() {
        assertNull(FrameCapturePlan.toJpegDataUrl(ByteArray(0)) { "x" })
        assertEquals(
            "data:image/jpeg;base64,AQID",
            FrameCapturePlan.toJpegDataUrl(byteArrayOf(1, 2, 3)) { "AQID" },
        )
    }
}
