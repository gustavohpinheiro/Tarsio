package io.github.gustavohpinheiro.tarsio.player

/** Liga efeitos à sessão inicial e acompanha a substituição ou liberação do player. */
internal class AudioSessionLifecycle(
    private val attach: (Int) -> Unit,
    private val release: () -> Unit,
) {
    fun playerCreated(sessionId: Int) = attach(sessionId)
    fun sessionChanged(sessionId: Int) = attach(sessionId)
    fun playerReleased() = release()
}
