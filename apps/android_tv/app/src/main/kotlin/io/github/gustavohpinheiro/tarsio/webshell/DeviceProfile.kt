// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.ActivityManager
import android.app.UiModeManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import io.github.gustavohpinheiro.tarsio.DeviceForm
import io.github.gustavohpinheiro.tarsio.deviceForm

/** Perfil de memória do aparelho para a página web: `economy` (pouca RAM) ou `normal`. */
object DeviceProfile {
    /** Abaixo disso (RAM total do sistema) o aparelho entra no modo economia. */
    const val ECONOMY_BELOW_BYTES = 1_600_000_000L

    /** Só debug/medição: força `normal` ou `economy` (`--es perfil`), para comparar os dois no mesmo aparelho. */
    @Volatile var override: String? = null

    /** Só debug/medição: sinalizadores extras para a página (ex.: `noproxy`), separados por `;` no perfil. */
    @Volatile var flags: String = ""

    /** Perfil + sinalizadores, no formato que a página lê (`economy;touch`). `touch` = celular ou tablet, nunca TV. */
    fun descriptor(context: Context): String = describe(of(context), isTouch(context), flags)

    fun isTouch(context: Context): Boolean = formOf(context) != DeviceForm.TV

    fun describe(profile: String, touch: Boolean, extra: String): String =
        profile + (if (touch) ";touch" else "") + extra.split(',').filter { it.isNotBlank() }.joinToString("") { ";$it" }

    private fun formOf(context: Context): DeviceForm {
        val mode = context.getSystemService(Context.UI_MODE_SERVICE) as UiModeManager
        val features = context.packageManager
        return deviceForm(
            mode.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION,
            context.resources.configuration.smallestScreenWidthDp,
            features.hasSystemFeature(PackageManager.FEATURE_LEANBACK),
            features.hasSystemFeature(PackageManager.FEATURE_TELEVISION),
            features.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN),
        )
    }

    fun of(context: Context): String {
        override?.let { return it }
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val info = ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }
        return if (isEconomy(am.isLowRamDevice, info.totalMem)) "economy" else "normal"
    }

    fun isEconomy(lowRamFlag: Boolean, totalMemBytes: Long): Boolean = lowRamFlag || totalMemBytes in 1 until ECONOMY_BELOW_BYTES
}
