// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

/** Porcentagem de carregamento estimada: milissegundos já guardados à frente da posição contra o alvo do buffer (0 a 100). */
internal fun bufferPercent(aheadMs: Long, targetMs: Long): Int {
    if (targetMs <= 0) return 0
    return ((aheadMs.coerceAtLeast(0) * 100 + targetMs / 2) / targetMs).coerceIn(0, 100).toInt()
}

/** Limita a frequência do número na tela: só troca depois de [minMs] e se o valor mudou; `null` zera. */
internal class PercentThrottle(private val minMs: Long = 500) {
    private var shown: Int? = null
    private var at = 0L

    fun next(pct: Int?, nowMs: Long): Int? {
        if (pct == null) { shown = null; return null }
        val v = pct.coerceIn(0, 100)
        val current = shown
        if (current == null || (v != current && (nowMs - at >= minMs || v == 100))) { shown = v; at = nowMs }
        return shown
    }
}
