package io.github.gustavohpinheiro.tarsio.player

/** Fronteira para uma futura implementação de transmissão; nenhuma sessão é iniciada aqui. */
interface CastGateway {
    val available: Boolean
}

object UnavailableCastGateway : CastGateway {
    override val available: Boolean = false
}
