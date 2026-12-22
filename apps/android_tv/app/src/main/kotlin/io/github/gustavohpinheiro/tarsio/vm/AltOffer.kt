// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

/**
 * Aviso "cadastre um servidor alternativo" quando a lista não recarrega: no máximo uma vez por fonte
 * por sessão e de novo só na próxima falha depois de um sucesso. Atualização que deu certo (inclusive
 * por um servidor alternativo que funciona) nunca avisa e zera a marca.
 */
/** Diagnósticos em que um servidor alternativo pode ajudar. */
private val REACHABILITY = setOf("dns", "timeout", "network", "forbidden", "provider_down", "server_closed")
fun isReachabilityFailure(code: String?): Boolean = code != null && code in REACHABILITY

class AltOfferGate {
    private val offered = mutableSetOf<String>()

    /** A fonte foi removida: esquece a marca. */
    fun forget(id: String) { offered.remove(id) }

    /** A atualização da fonte deu certo. */
    fun ok(id: String) { offered.remove(id) }

    /**
     * A atualização falhou: `true` se deve avisar agora. `busy` (player ou outro diálogo aberto) adia sem
     * gastar o aviso. Só vale para falha de alcance do provedor e com internet: conta vencida, senha
     * errada, lista inválida etc. não se resolvem com outro servidor.
     */
    fun failed(id: String, enabled: Boolean, busy: Boolean, code: String?, online: Boolean = true): Boolean {
        if (!enabled || busy || !online || !isReachabilityFailure(code) || id in offered) return false
        offered.add(id)
        return true
    }
}

/** Aviso pendente na tela; [reason] já vem sem credenciais (código estruturado ou erro sanitizado). */
data class AltOffer(val sourceId: String, val name: String, val hasAlt: Boolean, val code: String?, val reason: String, val online: Boolean = true)
