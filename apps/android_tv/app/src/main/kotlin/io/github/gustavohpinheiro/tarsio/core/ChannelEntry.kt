// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

/**
 * Entrada de número de canal pelos dígitos do controle: acumula até [maxDigits] dígitos e
 * confirma por OK ou por tempo (ver [expired]). Lógica pura, com relógio injetado pelo chamador.
 */
class ChannelEntry(private val maxDigits: Int = 5, private val timeoutMs: Long = 2_000) {
    private val digits = StringBuilder()
    private var lastMs = 0L

    val text: String get() = digits.toString()
    val isEmpty: Boolean get() = digits.isEmpty()

    /** Acrescenta um dígito (0–9). Ao exceder [maxDigits], recomeça com o novo dígito. */
    fun push(digit: Int, nowMs: Long) {
        require(digit in 0..9) { "dígito fora de 0..9" }
        if (digits.length >= maxDigits) digits.clear()
        digits.append(digit)
        lastMs = nowMs
    }

    /** Passou o tempo sem novo dígito? */
    fun expired(nowMs: Long): Boolean = !isEmpty && nowMs - lastMs >= timeoutMs

    fun cancel() {
        digits.clear()
    }

    /** Número digitado (e limpa a entrada), ou `null` se vazia. */
    fun take(): Int? {
        if (isEmpty) return null
        val n = digits.toString().toIntOrNull()
        digits.clear()
        return n
    }
}
