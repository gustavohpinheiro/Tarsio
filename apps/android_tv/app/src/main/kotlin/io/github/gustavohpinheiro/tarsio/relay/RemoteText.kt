// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.relay

/** The focused Compose text field owns the callback; stale fields cannot clear a newer owner. */
internal class RemoteTextTarget {
    private var owner: Any? = null
    private var apply: ((String) -> Unit)? = null
    fun focus(id: Any, action: (String) -> Unit) { owner = id; apply = action }
    fun blur(id: Any) { if (owner === id) { owner = null; apply = null } }
    fun send(text: String): Boolean { val action = apply ?: return false; action(text); return true }
}
internal val focusedRemoteText = RemoteTextTarget()
