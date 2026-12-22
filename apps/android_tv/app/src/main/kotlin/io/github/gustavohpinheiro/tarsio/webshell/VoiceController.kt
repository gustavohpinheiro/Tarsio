// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.Manifest
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import io.github.gustavohpinheiro.tarsio.R

/**
 * Voz do casco web: o texto reconhecido volta à página; o Tarsio não capta nem guarda áudio.
 *
 * 1. Preferência: tela de voz do sistema (`RecognizerIntent`), que cuida do microfone e da permissão.
 * 2. Sem ela, `SpeechRecognizer` direto; aí a permissão RECORD_AUDIO é pedida só no primeiro uso, depois de explicar.
 *
 * Deve ser criada em `onCreate` (registra os contratos de resultado). Tudo roda na thread principal, exceto [isAvailable].
 */
class VoiceController(
    private val activity: ComponentActivity,
    private val web: () -> View,
    /** Entrega o resultado à página (thread principal). */
    private val emit: (Int, VoiceOutcome) -> Unit,
) : VoiceHost {
    private var pendingId: Int? = null
    private var pendingLang = "en-US"
    private var recognizer: SpeechRecognizer? = null
    private var rationale: AlertDialog? = null
    private var viaIntent = false
    @Volatile private var cachedRoute: VoiceRoute? = null

    private val intentLauncher = activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val id = pendingId ?: return@registerForActivityResult
        finish(id, VoicePlan.fromIntentResult(r.resultCode, r.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)))
    }
    private val permissionLauncher = activity.registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val id = pendingId ?: return@registerForActivityResult
        if (granted) listen(id) else finish(id, VoiceOutcome.DENIED)
    }

    private fun speechIntent(lang: String) = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE, lang)
        .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)

    private fun computeRoute(): VoiceRoute = VoicePlan.choose(
        hasIntentActivity = speechIntent(pendingLang).resolveActivity(activity.packageManager) != null,
        recognizerAvailable = SpeechRecognizer.isRecognitionAvailable(activity),
    )

    /** Consulta o sistema uma vez e guarda (a página pergunta ao abrir a Busca; [refreshAvailability] renova ao voltar ao app). */
    private fun route(): VoiceRoute = cachedRoute ?: computeRoute().also { cachedRoute = it }

    fun refreshAvailability() {
        cachedRoute = null
    }

    override fun isAvailable(): Boolean = route() != VoiceRoute.NONE

    override fun start(id: Int, lang: String) {
        pendingId?.let { finish(it, VoiceOutcome.CANCEL) }
        pendingId = id
        pendingLang = lang
        when (route()) {
            VoiceRoute.INTENT -> try {
                viaIntent = true
                intentLauncher.launch(speechIntent(lang))
            } catch (_: ActivityNotFoundException) {
                cachedRoute = null
                finish(id, VoiceOutcome.UNAVAILABLE)
            }
            VoiceRoute.RECOGNIZER -> ensurePermissionThenListen(id)
            VoiceRoute.NONE -> finish(id, VoiceOutcome.UNAVAILABLE)
        }
    }

    override fun cancel() {
        pendingId?.let { finish(it, VoiceOutcome.CANCEL) }
    }

    /**
     * O app saiu de cena: encerra o ditado direto e a explicação de permissão. A tela de voz do sistema fica de fora, pois
     * ela mesma coloca o app em segundo plano e devolve o resultado depois.
     */
    fun onActivityStop() {
        if (!viaIntent) cancel()
    }

    /** Primeiro uso do caminho direto: explica, só então pede o microfone; negado de vez, oferece as configurações. */
    private fun ensurePermissionThenListen(id: Int) {
        val prefs = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val step = VoicePlan.micStep(
            granted = activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED,
            askedBefore = prefs.getBoolean(KEY_MIC_ASKED, false),
            canAskAgain = activity.shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO),
        )
        when (step) {
            MicStep.LISTEN -> listen(id)
            MicStep.EXPLAIN_AND_ASK -> rationale = AlertDialog.Builder(activity)
                .setTitle(R.string.voice_search)
                .setMessage(R.string.voice_permission_rationale)
                .setPositiveButton(android.R.string.ok) { _, _ ->
                    prefs.edit().putBoolean(KEY_MIC_ASKED, true).apply()
                    permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> finish(id, VoiceOutcome.CANCEL) }
                .setOnCancelListener { finish(id, VoiceOutcome.CANCEL) }
                .show()
            MicStep.OPEN_SETTINGS -> rationale = AlertDialog.Builder(activity)
                .setTitle(R.string.voice_search)
                .setMessage(R.string.voice_permission_settings)
                .setPositiveButton(R.string.voice_open_settings) { _, _ ->
                    try {
                        activity.startActivity(
                            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null)),
                        )
                    } catch (_: ActivityNotFoundException) {
                        // TV sem a tela de configurações do app: a página avisa que falta a permissão
                        finish(id, VoiceOutcome.DENIED)
                    }
                    finish(id, VoiceOutcome.CANCEL)
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> finish(id, VoiceOutcome.DENIED) }
                .setOnCancelListener { finish(id, VoiceOutcome.DENIED) }
                .show()
        }
    }

    private fun listen(id: Int) {
        val sr = try {
            SpeechRecognizer.createSpeechRecognizer(activity)
        } catch (_: RuntimeException) {
            finish(id, VoiceOutcome.UNAVAILABLE)
            return
        }
        recognizer = sr
        sr.setRecognitionListener(object : RecognitionListener {
            override fun onResults(results: Bundle?) =
                finish(id, VoicePlan.fromRecognizerResults(results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)))

            override fun onError(error: Int) = finish(id, VoicePlan.fromRecognizerError(error))
            override fun onReadyForSpeech(params: Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onPartialResults(partialResults: Bundle?) {}
            override fun onEvent(eventType: Int, params: Bundle?) {}
        })
        Toast.makeText(activity, R.string.voice_listening, Toast.LENGTH_SHORT).show()
        try {
            sr.startListening(speechIntent(pendingLang).putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, false))
        } catch (_: RuntimeException) {
            finish(id, VoiceOutcome.ERROR)
        }
    }

    private fun finish(id: Int, outcome: VoiceOutcome) {
        if (pendingId != id) return
        pendingId = null
        viaIntent = false
        dismissRecognizer()
        emit(id, outcome)
    }

    private fun dismissRecognizer() {
        rationale?.setOnCancelListener(null)
        rationale?.dismiss()
        rationale = null
        recognizer?.let {
            it.setRecognitionListener(null)
            it.cancel()
            it.destroy()
        }
        recognizer = null
    }

    override fun showKeyboard() {
        val view = web()
        view.requestFocus()
        // o foco do campo na página chega ao WebView de forma assíncrona: dá um instante antes de pedir o teclado
        view.postDelayed({
            activity.getSystemService(InputMethodManager::class.java)?.showSoftInput(view, 0)
        }, KEYBOARD_DELAY_MS)
    }

    /** A Activity vai embora: nada de reconhecedor vivo nem resposta a uma página que não existe mais. */
    fun release() {
        pendingId = null
        dismissRecognizer()
    }

    private companion object {
        const val KEYBOARD_DELAY_MS = 120L
        const val PREFS = "voice"
        const val KEY_MIC_ASKED = "mic_asked"
    }
}
