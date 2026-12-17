package io.github.gustavohpinheiro.tarsio.webshell

import android.app.ActivityManager
import android.content.Context

/** Perfil de memória do aparelho para a página web: `economy` (pouca RAM) ou `normal`. */
object DeviceProfile {
    /** Abaixo disso (RAM total do sistema) o aparelho entra no modo economia. */
    const val ECONOMY_BELOW_BYTES = 1_600_000_000L

    fun of(context: Context): String {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val info = ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }
        return if (isEconomy(am.isLowRamDevice, info.totalMem)) "economy" else "normal"
    }

    fun isEconomy(lowRamFlag: Boolean, totalMemBytes: Long): Boolean = lowRamFlag || totalMemBytes in 1 until ECONOMY_BELOW_BYTES
}
