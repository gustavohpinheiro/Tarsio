// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.graphics.Bitmap
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.view.PixelCopy
import android.view.SurfaceView
import androidx.annotation.RequiresApi
import java.io.ByteArrayOutputStream

/**
 * Regras puras para captura do último quadro da SurfaceView do player nativo (testáveis na JVM).
 */
object FrameCapturePlan {
    const val MIN_SDK_PIXEL_COPY = Build.VERSION_CODES.N
    const val DEFAULT_MAX_WIDTH = 640
    const val JPEG_QUALITY = 80

    fun canCapture(
        sdkInt: Int,
        surfaceWidth: Int,
        surfaceHeight: Int,
        surfaceValid: Boolean,
        hasVideo: Boolean,
    ): Boolean = sdkInt >= MIN_SDK_PIXEL_COPY && surfaceWidth > 0 && surfaceHeight > 0 && surfaceValid && hasVideo

    /** Calcula dimensões reduzidas preservando a proporção (evita alocações grandes em TVs de 1 GB). */
    fun scaledSize(srcWidth: Int, srcHeight: Int, maxWidth: Int = DEFAULT_MAX_WIDTH): Pair<Int, Int>? {
        if (srcWidth <= 0 || srcHeight <= 0 || maxWidth <= 0) return null
        if (srcWidth <= maxWidth) return srcWidth to srcHeight
        val scaledHeight = ((srcHeight.toLong() * maxWidth) / srcWidth).toInt().coerceAtLeast(1)
        return maxWidth to scaledHeight
    }

    fun toJpegDataUrl(jpegBytes: ByteArray, encodeBase64: (ByteArray) -> String): String? {
        if (jpegBytes.isEmpty()) return null
        return "data:image/jpeg;base64," + encodeBase64(jpegBytes)
    }
}

/**
 * Captura o quadro atual da [SurfaceView] via [PixelCopy] antes de o player ser solto em segundo plano.
 */
class FrameCapturer(private val main: Handler = Handler(Looper.getMainLooper())) {
    fun capture(surface: SurfaceView, videoWidth: Int, videoHeight: Int, onResult: (String?) -> Unit) {
        val holderSurface = surface.holder?.surface
        val valid = holderSurface != null && holderSurface.isValid
        if (!FrameCapturePlan.canCapture(Build.VERSION.SDK_INT, surface.width, surface.height, valid, videoWidth > 0 && videoHeight > 0)) {
            onResult(null)
            return
        }
        val size = FrameCapturePlan.scaledSize(surface.width, surface.height) ?: run {
            onResult(null)
            return
        }
        requestPixelCopy(surface, size.first, size.second, onResult)
    }

    @RequiresApi(Build.VERSION_CODES.N)
    private fun requestPixelCopy(surface: SurfaceView, width: Int, height: Int, onResult: (String?) -> Unit) {
        val bitmap = try {
            Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        } catch (_: OutOfMemoryError) {
            onResult(null)
            return
        }
        try {
            PixelCopy.request(surface, bitmap, { copyResult ->
                try {
                    if (copyResult != PixelCopy.SUCCESS) {
                        onResult(null)
                        return@request
                    }
                    val out = ByteArrayOutputStream()
                    val ok = bitmap.compress(Bitmap.CompressFormat.JPEG, FrameCapturePlan.JPEG_QUALITY, out)
                    val url = if (ok) FrameCapturePlan.toJpegDataUrl(out.toByteArray()) { bytes ->
                        Base64.encodeToString(bytes, Base64.NO_WRAP)
                    } else null
                    onResult(url)
                } finally {
                    bitmap.recycle()
                }
            }, main)
        } catch (_: IllegalArgumentException) {
            bitmap.recycle()
            onResult(null)
        } catch (_: RuntimeException) {
            bitmap.recycle()
            onResult(null)
        }
    }
}
