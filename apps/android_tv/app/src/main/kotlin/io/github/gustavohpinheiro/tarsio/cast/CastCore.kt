// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import org.json.JSONArray
import org.json.JSONObject

/**
 * Autorização concedida pelo núcleo para um item. O [url] tem as credenciais do provedor: este tipo nunca vai a log
 * (o `toString` esconde tudo) e só viaja até o receptor do Chromecast.
 */
class CastGrant(
    val url: String,
    val live: Boolean,
    val ticket: Long,
    val title: String,
    val headersRequired: Boolean = false,
    val allowedUrls: List<String> = listOf(url),
) {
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
        val jsonText = reply.substring(1)
        val o = try { JSONObject(jsonText) } catch (_: Exception) { return null }
        val url = o.optString("url", "")
        // Lê o ticket como texto bruto para evitar saturação/arredondamento de Double no org.json do Android;
        // valores >= Long.MAX_VALUE (incluindo u64::MAX = acesso em mudança) são recusados.
        val ticket = parseTicket(jsonText)
        if (url.isBlank() || ticket == null) return null
        val headers = o.optJSONObject("headers")
        val headersRequired = headers != null && headers.length() > 0
        val allowed = mutableListOf<String>()
        val arr = o.optJSONArray("urls")
        if (arr != null) {
            for (i in 0 until arr.length()) {
                val u = arr.optString(i, "").trim()
                if (u.isNotEmpty() && u !in allowed) allowed += u
            }
        }
        if (url !in allowed) allowed.add(0, url)
        return CastGrant(url, o.optBoolean("live", false), ticket, o.optString("name", ""), headersRequired, allowed)
    }

    override fun confirm(itemId: String, ticket: Long): Boolean {
        if (ticket < 0 || ticket == Long.MAX_VALUE) return false
        return call("confirm_playback", JSONArray().put(itemId).put(ticket).toString()) == "b1"
    }

    internal companion object {
        /**
         * Extrai `access_ticket` diretamente dos tokens de nível superior do JSON como texto inteiro não-negativo
         * estritamente menor que [Long.MAX_VALUE]. Recusa negativos, decimais, `Long.MAX_VALUE` e `u64::MAX`.
         */
        fun parseTicket(json: String): Long? {
            val raw = extractTopLevelField(json, "access_ticket") ?: return null
            if (raw.isEmpty() || raw.any { it !in '0'..'9' }) return null
            val v = raw.toLongOrNull() ?: return null
            return if (v >= 0L && v < Long.MAX_VALUE) v else null
        }

        private fun extractTopLevelField(json: String, target: String): String? {
            var i = skipWs(json, 0)
            if (i >= json.length || json[i] != '{') return null
            i++
            while (i < json.length) {
                i = skipWs(json, i)
                if (i >= json.length || json[i] == '}') return null
                if (json[i] == ',') { i++; continue }
                if (json[i] != '"') return null
                val (key, afterKey) = readJsonString(json, i) ?: return null
                i = skipWs(json, afterKey)
                if (i >= json.length || json[i] != ':') return null
                i = skipWs(json, i + 1)
                if (i >= json.length) return null
                if (key == target) {
                    return if (json[i] == '"') readJsonString(json, i)?.first
                    else {
                        var end = i
                        while (end < json.length && json[end] !in charArrayOf(',', '}', ' ', '\t', '\r', '\n')) end++
                        json.substring(i, end)
                    }
                }
                i = skipJsonValue(json, i)
            }
            return null
        }

        private fun skipWs(s: String, start: Int): Int {
            var i = start
            while (i < s.length && s[i] in charArrayOf(' ', '\t', '\r', '\n')) i++
            return i
        }

        private fun readJsonString(s: String, start: Int): Pair<String, Int>? {
            if (start >= s.length || s[start] != '"') return null
            val sb = StringBuilder()
            var i = start + 1
            while (i < s.length) {
                val c = s[i++]
                if (c == '"') return sb.toString() to i
                if (c == '\\') {
                    if (i >= s.length) return null
                    sb.append(s[i++])
                } else sb.append(c)
            }
            return null
        }

        private fun skipJsonValue(s: String, start: Int): Int {
            if (start >= s.length) return start
            return when (s[start]) {
                '"' -> readJsonString(s, start)?.second ?: s.length
                '{', '[' -> {
                    var depth = 0
                    var i = start
                    while (i < s.length) {
                        when (s[i]) {
                            '"' -> i = readJsonString(s, i)?.second ?: s.length
                            '{', '[' -> { depth++; i++ }
                            '}', ']' -> { depth--; i++; if (depth <= 0) return i }
                            else -> i++
                        }
                    }
                    i
                }
                else -> {
                    var i = start
                    while (i < s.length && s[i] !in charArrayOf(',', '}', ']', ' ', '\t', '\r', '\n')) i++
                    i
                }
            }
        }
    }
}
