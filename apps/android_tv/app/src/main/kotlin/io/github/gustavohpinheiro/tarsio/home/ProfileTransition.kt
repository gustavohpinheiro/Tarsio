package io.github.gustavohpinheiro.tarsio.home

/** A troca só acontece depois da remoção bem-sucedida das linhas do perfil anterior. */
internal fun clearBeforeProfileChange(clear: () -> Unit, change: () -> Unit) {
    clear()
    change()
}
