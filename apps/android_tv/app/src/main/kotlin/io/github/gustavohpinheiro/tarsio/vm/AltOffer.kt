package io.github.gustavohpinheiro.tarsio.vm

/**
 * Aviso "cadastre um servidor alternativo" quando a lista não recarrega: no máximo uma vez por fonte
 * por sessão e de novo só na próxima falha depois de um sucesso. Atualização que deu certo (inclusive
 * por um servidor alternativo que funciona) nunca avisa e zera a marca.
 */
class AltOfferGate {
    private val offered = mutableSetOf<String>()

    /** A atualização da fonte deu certo. */
    fun ok(id: String) { offered.remove(id) }

    /** A atualização falhou: `true` se deve avisar agora. `busy` (player aberto) adia sem gastar o aviso. */
    fun failed(id: String, enabled: Boolean, busy: Boolean): Boolean {
        if (!enabled || busy || id in offered) return false
        offered.add(id)
        return true
    }
}

/** Aviso pendente na tela; [reason] já vem sem credenciais (código estruturado ou erro sanitizado). */
data class AltOffer(val sourceId: String, val name: String, val hasAlt: Boolean, val code: String?, val reason: String)
