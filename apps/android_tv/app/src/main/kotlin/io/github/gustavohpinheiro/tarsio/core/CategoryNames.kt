// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

import java.text.Normalizer
import java.util.Locale

/**
 * Nomes de categoria legíveis nas listas laterais: as listas costumam repetir o mesmo prefixo
 * ("FILMES | DRAMA", "FILMES | AÇÃO"...), que ocupava toda a largura e escondia o que importa.
 * Só muda o texto exibido; o id da categoria continua o mesmo. Espelha `ui/catnames.ts` do Tizen.
 */
object CategoryNames {
    private val SEP = Regex("""\s*[|:]\s*|\s+[-–]\s+""")
    private val MARKS = Regex("""\p{M}+""")
    private val SMALL = setOf(
        "e", "de", "da", "do", "das", "dos", "a", "o", "as", "os", "em", "no", "na", "nos", "nas",
        "com", "para", "por", "ou", "of", "the", "and", "y", "del", "la", "el",
    )

    private fun fold(s: String): String =
        Normalizer.normalize(s, Normalizer.Form.NFD).replace(MARKS, "").lowercase(Locale.ROOT).trim()

    private class Split(val prefix: String, val rest: String)

    /** Prefixo antes do primeiro separador (`|`, `:` ou ` - `), ou `null` se não houver. */
    private fun prefixOf(name: String): Split? {
        val m = SEP.find(name) ?: return null
        if (m.range.first == 0) return null
        val rest = name.substring(m.range.last + 1).trim()
        if (rest.isEmpty()) return null
        return Split(fold(name.substring(0, m.range.first)), rest)
    }

    /** "DRAMA E ROMANCE" -> "Drama e Romance"; nomes que já têm minúsculas ficam como estão. */
    fun softCase(name: String): String {
        if (name != name.uppercase() || name == name.lowercase()) return name
        return name.split(Regex("""(?<=\s)|(?=\s)""")).withIndex().joinToString("") { (i, w) ->
            if (w.isEmpty() || w.isBlank()) return@joinToString w
            // siglas curtas e tokens com dígitos (4K, HD, UFC, 24H, DC) ficam em maiúsculas
            if (w.any { it.isDigit() } || (w.length <= 3 && w.lowercase() !in SMALL)) return@joinToString w
            val lw = w.lowercase()
            if (i > 0 && lw in SMALL) lw else lw.replaceFirstChar { it.uppercase() }
        }
    }

    /**
     * Remove o prefixo repetido (em pelo menos 40% das categorias e em 3 ou mais) e suaviza nomes
     * todos em maiúsculas. Devolve um nome por entrada, na mesma ordem.
     */
    fun display(names: List<String>): List<String> {
        val parts = names.map { prefixOf(it) }
        val freq = HashMap<String, Int>()
        for (p in parts) if (p != null) freq[p.prefix] = (freq[p.prefix] ?: 0) + 1
        val common = freq.filter { it.value >= 3 && it.value >= names.size * 0.4 }.keys
        return names.mapIndexed { i, n ->
            val p = parts[i]
            softCase(if (p != null && p.prefix in common) p.rest else n.trim())
        }
    }
}
