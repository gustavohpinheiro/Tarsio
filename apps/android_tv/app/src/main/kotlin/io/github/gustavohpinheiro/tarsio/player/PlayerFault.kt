package io.github.gustavohpinheiro.tarsio.player

import io.github.gustavohpinheiro.tarsio.R
import java.net.SocketTimeoutException
import java.net.UnknownHostException

/** Causa de uma falha de reprodução, já classificada para virar uma mensagem amigável. */
sealed interface PlayerFault {
    /** O servidor não foi encontrado (indisponívelo ou fora do ar). */
    data object Dns : PlayerFault

    /** Resposta HTTP de erro (4xx/5xx). */
    data class Http(val code: Int) : PlayerFault

    /** Formato/codec que o aparelho não reproduz. */
    data object Codec : PlayerFault

    /** Conexão caiu ou foi recusada. */
    data object Network : PlayerFault

    data object Timeout : PlayerFault

    data object Other : PlayerFault

    /** Vale a pena tentar de novo sozinho (falha de rede/servidor, não de configuração). */
    val retryable: Boolean
        get() = when (this) {
            Network, Timeout -> true
            is Http -> code >= 500 || code == 408 || code == 429
            Dns, Codec, Other -> false
        }
}

/**
 * Classifica o erro do Media3 sem depender das classes dele (testável na JVM): recebe o código
 * (`PlaybackException.ERROR_CODE_*`), o status HTTP (se houver) e a cadeia de causas.
 */
object PlayerFaults {
    // Códigos do Media3 (androidx.media3.common.PlaybackException), repetidos aqui como constantes.
    const val BEHIND_LIVE_WINDOW = 1002
    const val NETWORK_CONNECTION_FAILED = 2001
    const val NETWORK_CONNECTION_TIMEOUT = 2002
    const val BAD_HTTP_STATUS = 2004
    const val FILE_NOT_FOUND = 2005
    const val PARSING_CONTAINER_UNSUPPORTED = 3003
    const val PARSING_MANIFEST_UNSUPPORTED = 3004
    const val DECODER_INIT_FAILED = 4001
    const val DECODER_QUERY_FAILED = 4002
    const val DECODING_FAILED = 4003
    const val DECODING_FORMAT_EXCEEDS_CAPABILITIES = 4004
    const val DECODING_FORMAT_UNSUPPORTED = 4005

    fun classify(errorCode: Int, httpStatus: Int?, causes: List<Throwable>): PlayerFault = when {
        causes.any { it is UnknownHostException } -> PlayerFault.Dns
        httpStatus != null -> PlayerFault.Http(httpStatus)
        causes.any { it is SocketTimeoutException } || errorCode == NETWORK_CONNECTION_TIMEOUT -> PlayerFault.Timeout
        errorCode == FILE_NOT_FOUND -> PlayerFault.Http(404)
        errorCode == NETWORK_CONNECTION_FAILED || errorCode == BEHIND_LIVE_WINDOW -> PlayerFault.Network
        errorCode == PARSING_CONTAINER_UNSUPPORTED || errorCode == PARSING_MANIFEST_UNSUPPORTED ||
            errorCode in DECODER_INIT_FAILED..DECODING_FORMAT_UNSUPPORTED -> PlayerFault.Codec
        errorCode == BAD_HTTP_STATUS -> PlayerFault.Http(0)
        errorCode in 2000..2999 -> PlayerFault.Network
        else -> PlayerFault.Other
    }
}

/** Espera antes da tentativa `attempt` (1, 2, 3…) de reconexão: 2 s, 4 s, 8 s. */
fun reconnectDelayMs(attempt: Int): Long = 1_000L shl attempt.coerceIn(1, 4)

/** Texto amigável (recurso de string) para a falha; o código HTTP entra como `%1$d` quando existe. */
fun PlayerFault.messageRes(): Int = when (this) {
    PlayerFault.Dns -> R.string.fault_dns
    is PlayerFault.Http -> when {
        code == 401 || code == 403 -> R.string.fault_http_auth
        code in 400..499 -> R.string.fault_http_4xx
        code >= 500 -> R.string.fault_http_5xx
        else -> R.string.fault_http_other
    }
    PlayerFault.Codec -> R.string.fault_codec
    PlayerFault.Network -> R.string.fault_network
    PlayerFault.Timeout -> R.string.fault_timeout
    PlayerFault.Other -> R.string.fault_other
}
