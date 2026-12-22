// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

/** Aceita só endereços `http://` ou `https://` com host (sem espaços), como o núcleo exige. */
fun isHttpUrl(raw: String): Boolean {
    val value = raw.trim()
    if (value.isEmpty() || value.any { it.isWhitespace() }) return false
    val schemeEnd = value.indexOf("://")
    if (schemeEnd <= 0) return false
    val scheme = value.substring(0, schemeEnd).lowercase()
    if (scheme != "http" && scheme != "https") return false
    val rest = value.substring(schemeEnd + 3)
    val authority = rest.substringBefore('/').substringBefore('?').substringBefore('#')
    val host = authority.substringAfterLast('@').substringBefore(':')
    return host.isNotEmpty() && !host.startsWith('.') && host.none { it == '<' || it == '>' }
}
