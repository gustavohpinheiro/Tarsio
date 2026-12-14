package io.github.gustavohpinheiro.tarsio.home

/** Entradas que sumiram do provedor foram removidas pelo usuário. */
internal fun dismissedEntries(tracked: Set<String>, present: Set<String>, dismissed: Set<String>): Set<String> {
    val result = dismissed.toMutableSet()
    tracked.forEach { entry ->
        val pair = entry.split("|", limit = 2)
        if (pair.size == 2 && pair[0] !in present) result.add(pair[1])
    }
    return result
}

/** Um perfil protegido ou desconhecido não publica conteúdo pessoal. */
internal fun canPublishProfile(hasPin: Boolean?): Boolean = hasPin == false
