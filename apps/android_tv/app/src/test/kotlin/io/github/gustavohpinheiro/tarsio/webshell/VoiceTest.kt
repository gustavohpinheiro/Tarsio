// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Activity
import android.speech.SpeechRecognizer
import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTest {
    @Test
    fun `prefere a tela de voz do sistema e cai no reconhecedor direto`() {
        assertEquals(VoiceRoute.INTENT, VoicePlan.choose(hasIntentActivity = true, recognizerAvailable = true))
        assertEquals(VoiceRoute.INTENT, VoicePlan.choose(hasIntentActivity = true, recognizerAvailable = false))
        assertEquals(VoiceRoute.RECOGNIZER, VoicePlan.choose(hasIntentActivity = false, recognizerAvailable = true))
        assertEquals(VoiceRoute.NONE, VoicePlan.choose(hasIntentActivity = false, recognizerAvailable = false))
    }

    @Test
    fun `permissao do microfone, explica na primeira vez e oferece as configuracoes quando negada de vez`() {
        assertEquals(MicStep.LISTEN, VoicePlan.micStep(granted = true, askedBefore = true, canAskAgain = false))
        assertEquals(MicStep.EXPLAIN_AND_ASK, VoicePlan.micStep(granted = false, askedBefore = false, canAskAgain = false))
        assertEquals(MicStep.EXPLAIN_AND_ASK, VoicePlan.micStep(granted = false, askedBefore = true, canAskAgain = true))
        assertEquals(MicStep.OPEN_SETTINGS, VoicePlan.micStep(granted = false, askedBefore = true, canAskAgain = false))
    }

    @Test
    fun `idioma so aceita etiqueta simples`() {        assertEquals("pt-BR", VoicePlan.cleanLang("pt-BR"))
        assertEquals("es", VoicePlan.cleanLang("es"))
        assertEquals("en-US", VoicePlan.cleanLang("\"; alert(1)//"))
        assertEquals("en-US", VoicePlan.cleanLang(""))
    }

    @Test
    fun `resposta da tela de voz`() {
        assertEquals(VoiceOutcome("ok", "batman"), VoicePlan.fromIntentResult(Activity.RESULT_OK, listOf("  batman ", "outro")))
        assertEquals(VoiceOutcome.CANCEL, VoicePlan.fromIntentResult(Activity.RESULT_CANCELED, listOf("x")))
        assertEquals(VoiceOutcome.CANCEL, VoicePlan.fromIntentResult(Activity.RESULT_OK, listOf("  ")))
        assertEquals(VoiceOutcome.CANCEL, VoicePlan.fromIntentResult(Activity.RESULT_OK, null))
        assertEquals(VoiceOutcome.ERROR, VoicePlan.fromIntentResult(2, null))
    }

    @Test
    fun `resposta e erros do SpeechRecognizer`() {
        assertEquals(VoiceOutcome("ok", "matrix"), VoicePlan.fromRecognizerResults(listOf("", "matrix")))
        assertEquals(VoiceOutcome.ERROR, VoicePlan.fromRecognizerResults(emptyList()))
        assertEquals(VoiceOutcome.CANCEL, VoicePlan.fromRecognizerError(SpeechRecognizer.ERROR_SPEECH_TIMEOUT))
        assertEquals(VoiceOutcome.CANCEL, VoicePlan.fromRecognizerError(SpeechRecognizer.ERROR_CLIENT))
        assertEquals(VoiceOutcome.DENIED, VoicePlan.fromRecognizerError(SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS))
        assertEquals(VoiceOutcome.ERROR, VoicePlan.fromRecognizerError(SpeechRecognizer.ERROR_NETWORK))
        assertEquals(VoiceOutcome.ERROR, VoicePlan.fromRecognizerError(SpeechRecognizer.ERROR_NO_MATCH))
    }

    @Test
    fun `teclas de voz do controle`() {
        assertTrue(VoiceKeys.isVoiceKey(KeyEvent.KEYCODE_SEARCH))
        assertTrue(VoiceKeys.isVoiceKey(KeyEvent.KEYCODE_ASSIST))
        assertTrue(VoiceKeys.isVoiceKey(KeyEvent.KEYCODE_VOICE_ASSIST))
        assertFalse(VoiceKeys.isVoiceKey(KeyEvent.KEYCODE_DPAD_CENTER))
        assertFalse(VoiceKeys.isVoiceKey(KeyEvent.KEYCODE_MENU))
    }

    @Test
    fun `texto reconhecido nunca vira codigo JavaScript`() {
        assertEquals("\"a\\\"b\\\\c\\n\"", VoiceJs.quote("a\"b\\c\n"))
        assertEquals("\"\\u003c/script>\"", VoiceJs.quote("</script>"))
        assertEquals("\"\\u2028\"", VoiceJs.quote("\u2028"))
        assertEquals("\"\\u0001\"", VoiceJs.quote("\u0001"))
        assertEquals("\"avó é ótima\"", VoiceJs.quote("avó é ótima"))
        assertEquals(
            "window.__tnVoice&&window.__tnVoice.onResult&&window.__tnVoice.onResult(7,\"ok\",\"matrix\")",
            VoiceJs.result(7, VoiceOutcome("ok", "matrix")),
        )
    }

    private class FakeHost(var available: Boolean = true, var failAvailable: Boolean = false) : VoiceHost {
        val calls = mutableListOf<String>()
        override fun isAvailable(): Boolean {
            if (failAvailable) throw IllegalStateException("sem pacote")
            return available
        }
        override fun start(id: Int, lang: String) { calls += "start:$id:$lang" }
        override fun cancel() { calls += "cancel" }
        override fun showKeyboard() { calls += "keyboard" }
    }

    @Test
    fun `ponte encaminha para a thread principal quando a pagina e confiavel`() {
        val host = FakeHost()
        val queued = mutableListOf<() -> Unit>()
        val bridge = VoiceBridge({ true }, host) { queued += it }
        assertTrue(bridge.available())
        bridge.start(3, "pt-BR")
        bridge.cancel()
        bridge.showKeyboard()
        assertTrue("nada roda antes de a thread principal executar", host.calls.isEmpty())
        queued.forEach { it() }
        assertEquals(listOf("start:3:pt-BR", "cancel", "keyboard"), host.calls)
    }

    @Test
    fun `ponte ignora pagina nao confiavel e sanitiza o idioma`() {
        val host = FakeHost()
        val queued = mutableListOf<() -> Unit>()
        var trusted = false
        val bridge = VoiceBridge({ trusted }, host) { queued += it }
        assertFalse(bridge.available())
        bridge.start(1, "pt-BR")
        bridge.cancel()
        bridge.showKeyboard()
        assertTrue(queued.isEmpty())
        trusted = true
        bridge.start(2, "x\"y")
        queued.forEach { it() }
        assertEquals(listOf("start:2:en-US"), host.calls)
    }

    @Test
    fun `ponte sem reconhecedor ou com falha na consulta responde falso`() {
        assertFalse(VoiceBridge({ true }, FakeHost(available = false)) { it() }.available())
        assertFalse(VoiceBridge({ true }, FakeHost(failAvailable = true)) { it() }.available())
    }
}
