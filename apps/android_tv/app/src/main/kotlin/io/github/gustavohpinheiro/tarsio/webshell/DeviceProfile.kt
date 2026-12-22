// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.ActivityManager
import android.content.Context

/** Perfil de memória do aparelho para a página web: `economy` (pouca RAM) ou `normal`. */
object DeviceProfile {
    /** Abaixo disso (RAM total do sistema) o aparelho entra no modo economia. */
    const val ECONOMY_BELOW_BYTES = 1_600_000_000L

    /** Só debug/medição: força `normal` ou `economy` (`--es perfil`), para comparar os dois no mesmo aparelho. */
    @Volatile var override: String? = null

    /** Só debug/medição: sinalizadores extras para a página (ex.: `noproxy`), separados por `;` no perfil. */
    @Volatile var flags: String = ""

    /** Perfil + sinalizadores, no formato que a página lê (`economy;noproxy`). */
    fun descriptor(context: Context): String = of(context) + flags.split(',').filter { it.isNotBlank() }.joinToString("") { ";$it" }

    fun of(context: Context): String {
        override?.let { return it }
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val info = ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }
        return if (isEconomy(am.isLowRamDevice, info.totalMem)) "economy" else "normal"
    }

    fun isEconomy(lowRamFlag: Boolean, totalMemBytes: Long): Boolean = lowRamFlag || totalMemBytes in 1 until ECONOMY_BELOW_BYTES
}
