// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

/**
 * Matrizes de cor 4x4 (por colunas, como no OpenGL) dos filtros de imagem do player.
 * O Media3 aplica em luz linear, por isso os ganhos são menores que os do CSS.
 * `null` = sem filtro: nenhum processamento de vídeo é montado.
 */
object VideoFilterMatrix {
    fun of(name: String): FloatArray? = when (name) {
        "bw" -> rgb(
            0.2126f, 0.7152f, 0.0722f,
            0.2126f, 0.7152f, 0.0722f,
            0.2126f, 0.7152f, 0.0722f,
        )
        "sepia" -> rgb(
            0.393f, 0.769f, 0.189f,
            0.349f, 0.686f, 0.168f,
            0.272f, 0.534f, 0.131f,
        )
        "warm" -> rgb(1f, 0f, 0f, 0f, 0.8f, 0f, 0f, 0f, 0.52f)
        "dim" -> rgb(0.35f, 0f, 0f, 0f, 0.35f, 0f, 0f, 0f, 0.35f)
        else -> null
    }

    /** Recebe a matriz 3x3 por linhas (saída R, G, B). */
    private fun rgb(
        rr: Float, rg: Float, rb: Float,
        gr: Float, gg: Float, gb: Float,
        br: Float, bg: Float, bb: Float,
    ) = floatArrayOf(
        rr, gr, br, 0f,
        rg, gg, bg, 0f,
        rb, gb, bb, 0f,
        0f, 0f, 0f, 1f,
    )
}
