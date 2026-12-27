// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import android.app.UiModeManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.hardware.display.DisplayManager
import android.os.BatteryManager
import android.util.DisplayMetrics
import android.view.Display
import android.view.InputDevice
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import kotlin.math.hypot

enum class DeviceForm { TV, PHONE, TABLET }

/**
 * Classificação do aparelho (`TV`, `PHONE` ou `TABLET`).
 *
 * Regra para box HDMI genérico com firmware de celular/tablet (sem modo TV nem Leanback e declarando
 * `FEATURE_TOUCHSCREEN`):
 * - TV oficial (`isTelevision`, `hasLeanback`, `hasTelevisionFeature`) ou ausência de `FEATURE_TOUCHSCREEN` -> TV.
 * - Box genérico com firmware móvel: tratado como TV somente quando não há bateria (`!hasBattery`), não há
 *   telefonia (`!hasTelephony`) nem perfil de PC/Chromebook (`!isPc`), e existe evidência de uso sem toque real:
 *   navegação/controle por D-pad (`hasDpad`), tela externa/grande (`hasLargeExternalDisplay`) ou nenhum
 *   dispositivo físico de entrada touchscreen (`!hasTouchInput`).
 * - Qualquer aparelho real com bateria (telefone, tablet Wi-Fi, dobrável, Chromebook) ou telefonia nunca
 *   vira TV; a menor largura (`smallestWidthDp >= 600`) separa telefone de tablet.
 */
fun deviceForm(
    isTelevision: Boolean,
    smallestWidthDp: Int,
    hasLeanback: Boolean = false,
    hasTelevisionFeature: Boolean = false,
    hasTouchscreen: Boolean = true,
    hasBattery: Boolean = true,
    hasTelephony: Boolean = false,
    hasDpad: Boolean = false,
    hasLargeExternalDisplay: Boolean = false,
    hasTouchInput: Boolean = true,
    isPc: Boolean = false,
): DeviceForm = when {
    isTelevision || hasLeanback || hasTelevisionFeature || !hasTouchscreen -> DeviceForm.TV
    !hasBattery && !hasTelephony && !isPc && (!hasTouchInput || hasDpad || hasLargeExternalDisplay) -> DeviceForm.TV
    smallestWidthDp >= 600 -> DeviceForm.TABLET
    else -> DeviceForm.PHONE
}

/** Lê os sinais de sistema/hardware para distinguir TV box genérico de telefone, tablet e Chromebook. */
fun deviceFormOf(context: Context): DeviceForm {
    val mode = context.getSystemService(Context.UI_MODE_SERVICE) as UiModeManager
    val config = context.resources.configuration
    val features = context.packageManager
    val batteryIntent = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    val hasBattery = batteryIntent?.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true) ?: true
    val hasTouchInput = InputDevice.getDeviceIds().any { id ->
        id >= 0 && (InputDevice.getDevice(id)?.sources ?: 0) and InputDevice.SOURCE_TOUCHSCREEN == InputDevice.SOURCE_TOUCHSCREEN
    }
    val hasDpad = config.navigation == Configuration.NAVIGATION_DPAD || InputDevice.getDeviceIds().any { id ->
        id >= 0 && (InputDevice.getDevice(id)?.sources ?: 0) and InputDevice.SOURCE_DPAD == InputDevice.SOURCE_DPAD
    }
    val dm = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
    val metrics = DisplayMetrics()
    @Suppress("DEPRECATION")
    val hasLargeExternalDisplay = dm?.displays?.any { d ->
        val external = d.displayId != Display.DEFAULT_DISPLAY || (d.flags and Display.FLAG_PRESENTATION) != 0
        d.getRealMetrics(metrics)
        val diag = if (metrics.xdpi >= 40f && metrics.ydpi >= 40f) {
            hypot((metrics.widthPixels / metrics.xdpi).toDouble(), (metrics.heightPixels / metrics.ydpi).toDouble())
        } else 0.0
        (external && diag >= 18.0) || diag >= 24.0
    } ?: false
    return deviceForm(
        isTelevision = mode.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION,
        smallestWidthDp = config.smallestScreenWidthDp,
        hasLeanback = features.hasSystemFeature(PackageManager.FEATURE_LEANBACK),
        hasTelevisionFeature = features.hasSystemFeature(PackageManager.FEATURE_TELEVISION),
        hasTouchscreen = features.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN),
        hasBattery = hasBattery,
        hasTelephony = features.hasSystemFeature(PackageManager.FEATURE_TELEPHONY),
        hasDpad = hasDpad,
        hasLargeExternalDisplay = hasLargeExternalDisplay,
        hasTouchInput = hasTouchInput,
        isPc = features.hasSystemFeature("android.hardware.type.pc") || features.hasSystemFeature("org.chromium.arc"),
    )
}

@Composable
fun currentDeviceForm(): DeviceForm {
    LocalConfiguration.current
    return deviceFormOf(LocalContext.current)
}

fun usesPhoneNavigation(form: DeviceForm): Boolean = form == DeviceForm.PHONE

fun canEnterPip(form: DeviceForm, api: Int, supported: Boolean, playerOpen: Boolean, playing: Boolean, promptOpen: Boolean): Boolean =
    form != DeviceForm.TV && api >= 26 && supported && playerOpen && playing && !promptOpen

/** Ao dispensar a janela flutuante a atividade já está parada; ao expandi-la continua visível. */
fun shouldPauseAfterPipExit(inPip: Boolean, activityStopped: Boolean): Boolean = !inPip && activityStopped
