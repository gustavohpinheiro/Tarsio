package io.github.gustavohpinheiro.tarsio.relay

internal fun allowRemoteAction(child: Boolean, settings: Boolean, type: String): Boolean =
    !child || (type != "source" && type != "text" && !settings)
