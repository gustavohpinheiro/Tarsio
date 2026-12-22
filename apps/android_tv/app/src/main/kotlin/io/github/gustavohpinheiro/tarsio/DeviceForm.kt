// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext

enum class DeviceForm { TV, PHONE, TABLET }

/** TV tem prioridade; a menor largura evita trocar a navegação ao girar o aparelho. */
fun deviceForm(isTelevision: Boolean, smallestWidthDp: Int, hasLeanback: Boolean = false,
    hasTelevisionFeature: Boolean = false, hasTouchscreen: Boolean = true): DeviceForm = when {
    isTelevision || hasLeanback || hasTelevisionFeature || !hasTouchscreen -> DeviceForm.TV
    smallestWidthDp >= 600 -> DeviceForm.TABLET
    else -> DeviceForm.PHONE
}

@Composable
fun currentDeviceForm(): DeviceForm {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val mode = context.getSystemService(Context.UI_MODE_SERVICE) as UiModeManager
    val features = context.packageManager
    return deviceForm(
        mode.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION,
        configuration.smallestScreenWidthDp,
        features.hasSystemFeature(android.content.pm.PackageManager.FEATURE_LEANBACK),
        features.hasSystemFeature(android.content.pm.PackageManager.FEATURE_TELEVISION),
        features.hasSystemFeature(android.content.pm.PackageManager.FEATURE_TOUCHSCREEN),
    )
}

fun usesPhoneNavigation(form: DeviceForm): Boolean = form == DeviceForm.PHONE

fun canEnterPip(form: DeviceForm, api: Int, supported: Boolean, playerOpen: Boolean, playing: Boolean, promptOpen: Boolean): Boolean =
    form != DeviceForm.TV && api >= 26 && supported && playerOpen && playing && !promptOpen

/** Ao dispensar a janela flutuante a atividade já está parada; ao expandi-la continua visível. */
fun shouldPauseAfterPipExit(inPip: Boolean, activityStopped: Boolean): Boolean = !inPip && activityStopped
