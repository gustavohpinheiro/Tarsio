// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import android.app.Activity

/**
 * Fábrica do flavor `foss` (sem nenhuma dependência proprietária do Play Services): devolve sempre
 * [UnavailableCastGateway] e a ponte `window.TarsioCast` não é instalada.
 */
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
    ): CastGateway = UnavailableCastGateway
}
