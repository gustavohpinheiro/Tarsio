// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

/** A prévia é limitada ao conteúdo; a busca só é enviada ao soltar. */
fun seekPreviewPosition(startMs: Long, durationMs: Long, deltaPx: Float, widthPx: Int): Long {
    if (durationMs <= 0 || widthPx <= 0) return startMs.coerceAtLeast(0)
    return (startMs + (deltaPx / widthPx * durationMs).toLong()).coerceIn(0, durationMs)
}
