// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro
// Additional permission under GPLv3 section 7: see LICENSE-EXCEPTION

package io.github.gustavohpinheiro.tarsio.cast

import android.app.Activity

/** Fábrica do flavor `gms`: cria o [CastController] sobre o Play Services Cast e o Media3 Cast. */
object CastGatewayFactory {
    fun create(
        activity: Activity,
        core: CastCore,
        stopLocalPlayer: () -> Unit,
        publish: (CastInfo) -> Unit,
        onMain: (() -> Unit) -> Unit,
        postDelayed: (Long, Runnable) -> Unit,
        removeCallbacks: (Runnable) -> Unit,
        log: (String) -> Unit,
    ): CastGateway = CastController(
        core = core,
        backend = PlayServicesCastBackend(activity),
        stopLocalPlayer = stopLocalPlayer,
        publish = publish,
        onMain = onMain,
        postDelayed = postDelayed,
        removeCallbacks = removeCallbacks,
        log = log,
    )
}
