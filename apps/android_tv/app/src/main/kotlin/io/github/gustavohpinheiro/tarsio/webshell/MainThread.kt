// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

/** Roda [block] agora se já está na thread principal; senão o entrega a [post]. */
internal fun deliverOnMain(isMain: Boolean, post: (Runnable) -> Unit, block: () -> Unit) {
    if (isMain) block() else post(Runnable { block() })
}
