// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class VideoFilterMatrixTest {
    private fun apply(m: FloatArray, r: Float, g: Float, b: Float) =
        List(3) { row -> m[row] * r + m[4 + row] * g + m[8 + row] * b }

    @Test
    fun normalAndUnknownBuildNoProcessing() {
        assertNull(VideoFilterMatrix.of("normal"))
        assertNull(VideoFilterMatrix.of(""))
        assertNull(VideoFilterMatrix.of("neon"))
    }

    @Test
    fun matricesTransformColorsByColumns() {
        val gray = apply(VideoFilterMatrix.of("bw")!!, 1f, 0f, 0f)
        assertEquals(0.2126f, gray[0], 1e-6f)
        assertEquals(gray[0], gray[1], 1e-6f)
        assertEquals(gray[0], gray[2], 1e-6f)
        assertEquals(0.769f, apply(VideoFilterMatrix.of("sepia")!!, 0f, 1f, 0f)[0], 1e-6f)
        assertEquals(listOf(1f, 0.8f, 0.52f), apply(VideoFilterMatrix.of("warm")!!, 1f, 1f, 1f))
        assertEquals(listOf(0.35f, 0.35f, 0.35f), apply(VideoFilterMatrix.of("dim")!!, 1f, 1f, 1f))
    }
}
