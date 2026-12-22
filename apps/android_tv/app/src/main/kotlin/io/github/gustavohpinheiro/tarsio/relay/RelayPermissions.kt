// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.relay

internal fun allowRemoteAction(child: Boolean, settings: Boolean, type: String): Boolean =
    !child || (type != "source" && type != "text" && !settings)
