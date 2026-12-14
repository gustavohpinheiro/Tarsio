package io.github.gustavohpinheiro.tarsio

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext

enum class DeviceForm { TV, PHONE, TABLET }

/** TV tem prioridade; a menor largura evita trocar a navegação ao girar o aparelho. */
fun deviceForm(isTelevision: Boolean, smallestWidthDp: Int): DeviceForm = when {
    isTelevision -> DeviceForm.TV
    smallestWidthDp >= 600 -> DeviceForm.TABLET
    else -> DeviceForm.PHONE
}

@Composable
fun currentDeviceForm(): DeviceForm {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val mode = context.getSystemService(Context.UI_MODE_SERVICE) as UiModeManager
    return deviceForm(mode.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION, configuration.smallestScreenWidthDp)
}

fun usesPhoneNavigation(form: DeviceForm): Boolean = form == DeviceForm.PHONE

fun canEnterPip(form: DeviceForm, api: Int, supported: Boolean, playerOpen: Boolean, playing: Boolean, promptOpen: Boolean): Boolean =
    form != DeviceForm.TV && api >= 26 && supported && playerOpen && playing && !promptOpen
