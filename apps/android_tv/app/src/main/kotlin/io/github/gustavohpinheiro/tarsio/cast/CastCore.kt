package io.github.gustavohpinheiro.tarsio.cast

import org.json.JSONArray
import org.json.JSONObject

/**
 * Autorização concedida pelo núcleo para um item. O [url] tem as credenciais do provedor: este tipo nunca vai a log
 * (o `toString` esconde tudo) e só viaja até o receptor do Chromecast.
 */
class CastGrant(val url: String, val live: Boolean, val ticket: Long, val title: String) {
    override fun toString(): String = "CastGrant(***)"
}

/** O que a transmissão pede ao núcleo: o mesmo caminho do player local (`playback_request` + `confirm_playback` com ticket). */
interface CastCore {
    /** Pedido de reprodução do item. `null` quando o núcleo não autoriza (categoria bloqueada, perfil infantil, sessão travada...). */
    fun playback(itemId: String): CastGrant?

    /** O ticket ainda vale e o item continua visível para a sessão atual? Falso após troca de perfil/trava/mudança de acesso. */
    fun confirm(itemId: String, ticket: Long): Boolean
}

/**
 * [CastCore] sobre a superfície `web_call` do núcleo nativo (a mesma do casco fino; `iptv_ffi/src/web.rs`): respostas com
 * tipo na frente (`s` texto, `b` booleano; `e`/`x`/`u` = recusa ou erro).
 */
class EngineCastCore(private val call: (method: String, argsJson: String) -> String) : CastCore {
    override fun playback(itemId: String): CastGrant? {
        val reply = call("playback_request", JSONArray().put(itemId).toString())
        if (!reply.startsWith("s")) return null
        val o = try { JSONObject(reply.substring(1)) } catch (_: Exception) { return null }
        val url = o.optString("url", "")
        // ticket inválido (a conta estava mudando de acesso) vira u64::MAX no núcleo e `-1` aqui
        val ticket = o.optLong("access_ticket", -1L)
        if (url.isBlank() || ticket < 0) return null
        return CastGrant(url, o.optBoolean("live", false), ticket, o.optString("name", ""))
    }

    override fun confirm(itemId: String, ticket: Long): Boolean {
        if (ticket < 0) return false
        return call("confirm_playback", JSONArray().put(itemId).put(ticket).toString()) == "b1"
    }
}
