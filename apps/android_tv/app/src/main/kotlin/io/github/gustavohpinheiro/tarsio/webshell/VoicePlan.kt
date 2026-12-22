// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Activity
import android.speech.SpeechRecognizer
import android.view.KeyEvent

/** Resultado de um ditado entregue à página: `status` é `ok`, `cancel`, `unavailable`, `denied` ou `error`. */
data class VoiceOutcome(val status: String, val text: String = "") {
    companion object {
        val CANCEL = VoiceOutcome("cancel")
        val UNAVAILABLE = VoiceOutcome("unavailable")
        val DENIED = VoiceOutcome("denied")
        val ERROR = VoiceOutcome("error")
    }
}

/** Caminho usado para pedir o ditado ao sistema. */
enum class VoiceRoute {
    /** Tela de voz do sistema (`RecognizerIntent`): o app não toca no microfone nem precisa de permissão. */
    INTENT,

    /** `SpeechRecognizer` direto (sem tela do sistema): exige RECORD_AUDIO, pedida só no primeiro uso. */
    RECOGNIZER,
    NONE,
}

/** Passo para obter o microfone no caminho direto. */
enum class MicStep {
    /** Já concedida. */
    LISTEN,

    /** Primeira vez (ou o sistema ainda aceita perguntar): explica e pede. */
    EXPLAIN_AND_ASK,

    /** Negada de vez (o sistema não mostra mais o pedido): oferece abrir as configurações do app. */
    OPEN_SETTINGS,
}

/** Decisões puras da voz do casco web (testáveis na JVM). */
object VoicePlan {
    /** `askedBefore`: o app já pediu a permissão alguma vez; `canAskAgain`: `shouldShowRequestPermissionRationale`. */
    fun micStep(granted: Boolean, askedBefore: Boolean, canAskAgain: Boolean): MicStep = when {
        granted -> MicStep.LISTEN
        askedBefore && !canAskAgain -> MicStep.OPEN_SETTINGS
        else -> MicStep.EXPLAIN_AND_ASK
    }

    /** A tela do sistema é preferida: sem permissão de microfone no app e com a interface de voz da TV. */
    fun choose(hasIntentActivity: Boolean, recognizerAvailable: Boolean): VoiceRoute = when {
        hasIntentActivity -> VoiceRoute.INTENT
        recognizerAvailable -> VoiceRoute.RECOGNIZER
        else -> VoiceRoute.NONE
    }

    private val LANG = Regex("[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})?")

    /** Etiqueta de idioma vinda da página: só formatos BCP 47 simples; qualquer outra coisa vira inglês. */
    fun cleanLang(raw: String): String = if (LANG.matches(raw)) raw else "en-US"

    /** Primeira hipótese não vazia, sem espaços sobrando. */
    fun bestText(results: List<String>?): String = results.orEmpty().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()

    /** Resposta da tela de voz do sistema. */
    fun fromIntentResult(resultCode: Int, results: List<String>?): VoiceOutcome {
        if (resultCode == Activity.RESULT_CANCELED) return VoiceOutcome.CANCEL
        if (resultCode != Activity.RESULT_OK) return VoiceOutcome.ERROR
        val text = bestText(results)
        return if (text.isEmpty()) VoiceOutcome.CANCEL else VoiceOutcome("ok", text)
    }

    /** Resposta do `SpeechRecognizer` (`onResults`). */
    fun fromRecognizerResults(results: List<String>?): VoiceOutcome {
        val text = bestText(results)
        return if (text.isEmpty()) VoiceOutcome.ERROR else VoiceOutcome("ok", text)
    }

    /** Erro do `SpeechRecognizer`: silêncio e cancelamento nossos não viram mensagem; permissão negada tem a sua. */
    fun fromRecognizerError(error: Int): VoiceOutcome = when (error) {
        SpeechRecognizer.ERROR_SPEECH_TIMEOUT, SpeechRecognizer.ERROR_CLIENT -> VoiceOutcome.CANCEL
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> VoiceOutcome.DENIED
        else -> VoiceOutcome.ERROR
    }
}

/** Teclas do controle que abrem a busca por voz (o sistema pode reservar algumas delas ao assistente da TV). */
object VoiceKeys {
    fun isVoiceKey(keyCode: Int): Boolean =
        keyCode == KeyEvent.KEYCODE_SEARCH || keyCode == KeyEvent.KEYCODE_ASSIST || keyCode == KeyEvent.KEYCODE_VOICE_ASSIST
}

/** Texto seguro para JavaScript: o que veio do reconhecedor nunca vira código. */
object VoiceJs {
    fun quote(s: String): String {
        val sb = StringBuilder("\"")
        for (c in s) {
            when {
                c == '\\' -> sb.append("\\\\")
                c == '"' -> sb.append("\\\"")
                c == '\n' -> sb.append("\\n")
                c == '\r' -> sb.append("\\r")
                c == '<' -> sb.append("\\u003c")
                c == '\u2028' || c == '\u2029' || c.isISOControl() -> sb.append(String.format("\\u%04x", c.code))
                else -> sb.append(c)
            }
        }
        return sb.append('"').toString()
    }

    fun result(id: Int, outcome: VoiceOutcome): String =
        "window.__tnVoice&&window.__tnVoice.onResult&&window.__tnVoice.onResult($id,${quote(outcome.status)},${quote(outcome.text)})"
}
