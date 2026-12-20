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
 * - **Decodificação por software**: liga as extensões de renderizador (`EXTENSION_RENDERER_MODE_ON`). Com a
 *   extensão FFmpeg do Media3 no APK (`org.jellyfin.media3:media3-ffmpeg-decoder`, só decodificadores de
 *   áudio: AC-3, E-AC-3, DTS, MLP/TrueHD, AAC, MP3, FLAC, ALAC e PCM A-law/µ-law), o `DefaultRenderersFactory`
 *   a carrega por reflexão e a coloca DEPOIS do decodificador do aparelho: o `MediaCodec` continua preferido e o
 *   FFmpeg só entra quando o aparelho não tem decodificador do formato (ou quando ele falha na inicialização).
 *   Sem a extensão no classpath a fábrica se comporta como a padrão.
 * - **Mesmo `AudioSink`**: o renderizador FFmpeg recebe o sink criado aqui, então o áudio decodificado por
 *   software passa pelos mesmos [audioProcessors] (normalização, equalizador, amplificador).
 * - **Passthrough**: [passthrough] `true` (padrão) deixa o aparelho decidir pelas capacidades que ele informa
 *   (HDMI/receiver: AC-3, E-AC-3, DTS enviados sem decodificar, como sempre foi); `false` ignora essas capacidades
 *   (só PCM), então o áudio é decodificado no app (aparelho ou FFmpeg).
 */
@UnstableApi
open class TarsioRenderersFactory(
    context: Context,
    private val audioProcessors: List<AudioProcessor> = emptyList(),
    private val passthrough: Boolean = true,
) : DefaultRenderersFactory(context) {

    init {
        setExtensionRendererMode(EXTENSION_RENDERER_MODE_ON)
    }

    /** `null` = capacidades do aparelho (passthrough automático); senão, as capacidades fixas a usar. */
    internal fun capabilitiesOverride(): AudioCapabilities? =
        if (passthrough) null else AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES

    /** O processador entra na cadeia do sink (PCM); o resto é o padrão do ExoPlayer. */
    public override fun buildAudioSink(
        context: Context,
        enableFloatOutput: Boolean,
        enableAudioTrackPlaybackParams: Boolean,
    ): AudioSink {
        val builder = DefaultAudioSink.Builder(context)
            .setEnableFloatOutput(enableFloatOutput)
            .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
        if (audioProcessors.isNotEmpty()) builder.setAudioProcessors(audioProcessors.toTypedArray())
        @Suppress("DEPRECATION") // substituição intencional das capacidades do aparelho quando passthrough = false
        capabilitiesOverride()?.let { builder.setAudioCapabilities(it) }
        return builder.build()
    }
}
