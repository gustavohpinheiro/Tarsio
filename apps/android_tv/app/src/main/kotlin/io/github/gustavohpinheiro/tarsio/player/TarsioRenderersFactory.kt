// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import android.content.Context
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioCapabilities
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink

/**
 * Fábrica de renderizadores do ExoPlayer do app.
 *
 * - **Decodificação por software**: quando [passthrough] é `true`, usa sempre
 *   `EXTENSION_RENDERER_MODE_ON` (passthrough vence sobre [preferSoftwareAudio]); quando
 *   [passthrough] é `false`, usa `EXTENSION_RENDERER_MODE_PREFER` se [preferSoftwareAudio] estiver
 *   ligado (`sw_audio_decoder`) ou `EXTENSION_RENDERER_MODE_ON` por padrão (`FfmpegAudioRenderer`
 *   entra DEPOIS do `MediaCodecAudioRenderer`, só quando o aparelho não tem decodificador ou falha).
 * - **Mesmo `AudioSink`**: o renderizador FFmpeg recebe o sink criado aqui, então o áudio decodificado
 *   passa pelos mesmos [audioProcessors] (normalização, equalizador, amplificador).
 * - **Passthrough**: [passthrough] `false` (padrão da interface: "Áudio passthrough: Desligado")
 *   constrói o `DefaultAudioSink.Builder()` sem `Context` e fixa [AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES`],
 *   impedindo que o `AudioCapabilitiesReceiver` de HDMI sobrescreva as capacidades (entrega só PCM);
 *   `true` passa `context` ao `Builder(context)`, habilitando passthrough quando o HDMI/aparelho anuncia
 *   AC-3/E-AC-3/DTS.
 */
@UnstableApi
open class TarsioRenderersFactory(
    context: Context,
    private val audioProcessors: List<AudioProcessor> = emptyList(),
    private val passthrough: Boolean = false,
    private val preferSoftwareAudio: Boolean = false,
) : DefaultRenderersFactory(context) {

    init {
        setExtensionRendererMode(
            if (preferSoftwareAudio && !passthrough) EXTENSION_RENDERER_MODE_PREFER else EXTENSION_RENDERER_MODE_ON,
        )
    }

    /** `null` = capacidades dinâmicas do aparelho/HDMI; senão, PCM fixo (sem receptor HDMI). */
    internal fun capabilitiesOverride(): AudioCapabilities? =
        if (passthrough) null else AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES

    /** O processador entra na cadeia do sink (PCM); `passthrough = false` omite `context` para não ouvir HDMI. */
    public override fun buildAudioSink(
        context: Context,
        enableFloatOutput: Boolean,
        enableAudioTrackPlaybackParams: Boolean,
    ): AudioSink {
        val fixed = capabilitiesOverride()
        val builder = if (fixed == null) {
            DefaultAudioSink.Builder(context)
        } else {
            @Suppress("DEPRECATION") // sem Context, AudioCapabilitiesReceiver não sobrescreve o PCM fixo
            DefaultAudioSink.Builder().setAudioCapabilities(fixed)
        }
        builder
            .setEnableFloatOutput(enableFloatOutput)
            .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
        if (audioProcessors.isNotEmpty()) builder.setAudioProcessors(audioProcessors.toTypedArray())
        return builder.build()
    }
}
