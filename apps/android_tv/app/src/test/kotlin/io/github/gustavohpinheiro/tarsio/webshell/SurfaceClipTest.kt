// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SurfaceClipTest {
    @Test
    fun noClipWhenSurfaceFitsInsideBox() {
        val p = surfacePlacement(100, 50, 400, 225, 100, 50, 400, 225)
        assertEquals(100, p.boxX)
        assertEquals(50, p.boxY)
        assertEquals(400, p.boxW)
        assertEquals(225, p.boxH)
        assertEquals(0, p.childX)
        assertEquals(0, p.childY)
        assertEquals(400, p.childW)
        assertEquals(225, p.childH)
        assertNull(p.clipLeft)
    }

    @Test
    fun clipsVerticalOverflowForZoomedSurface() {
        val p = surfacePlacement(100, 12, 400, 300, 100, 50, 400, 225)
        assertEquals(100, p.boxX)
        assertEquals(50, p.boxY)
        assertEquals(400, p.boxW)
        assertEquals(225, p.boxH)
        assertEquals(0, p.childX)
        assertEquals(-38, p.childY)
        assertEquals(400, p.childW)
        assertEquals(300, p.childH)
        assertEquals(0, p.clipLeft)
        assertEquals(38, p.clipTop)
        assertEquals(400, p.clipRight)
        assertEquals(263, p.clipBottom)
    }

    @Test
    fun clipsHorizontalOverflowForZoomedSurface() {
        val p = surfacePlacement(33, 50, 533, 300, 100, 50, 400, 300)
        assertEquals(-67, p.childX)
        assertEquals(0, p.childY)
        assertEquals(67, p.clipLeft)
        assertEquals(0, p.clipTop)
        assertEquals(467, p.clipRight)
        assertEquals(300, p.clipBottom)
    }

    @Test
    fun clipsFullscreenTvZoomToViewportBox() {
        val p = surfacePlacement(0, -180, 1920, 1440, 0, 0, 1920, 1080)
        assertEquals(0, p.boxX)
        assertEquals(0, p.boxY)
        assertEquals(1920, p.boxW)
        assertEquals(1080, p.boxH)
        assertEquals(0, p.clipLeft)
        assertEquals(180, p.clipTop)
        assertEquals(1920, p.clipRight)
        assertEquals(1260, p.clipBottom)
    }
}
