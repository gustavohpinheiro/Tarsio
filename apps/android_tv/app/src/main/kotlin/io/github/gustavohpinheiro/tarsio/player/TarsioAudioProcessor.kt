// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * `AudioProcessor` do Media3 que aplica o plano de áudio da interface web (normalização, equalizador e
 * amplificador com limitador) em PCM 16 bits ou ponto flutuante. Independe do fabricante (não usa
 * `android.media.audiofx`) e o plano troca ao vivo, sem reiniciar o vídeo: [plan] é lido a cada bloco.
 *
 * Formato que não é PCM 16 bits/float (ou com mais de 8 canais) deixa o processador INATIVO
 * (`AudioFormat.NOT_SET`): o áudio segue sem processamento em vez de derrubar a reprodução. Áudio enviado
 * direto ao receiver (AC-3/E-AC-3, passthrough) nem chega aqui, por definição do ExoPlayer.
 * O limitador atrasa o som em ≈ 3 ms ([AudioDsp.lookaheadFrames]).
 */
@UnstableApi
class TarsioAudioProcessor : BaseAudioProcessor() {
    /** Plano atual; pode ser trocado de qualquer thread. */
    @Volatile var plan: AudioPlan = AudioPlan.NEUTRAL

    private val dsp = AudioDsp()
    private var applied: AudioPlan? = null
    private var scratch = FloatArray(0)
    private var pcm = ShortArray(0)

    override fun onConfigure(inputAudioFormat: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat {
        applied = null
        return if (supported(inputAudioFormat.encoding, inputAudioFormat.channelCount)) inputAudioFormat else AudioProcessor.AudioFormat.NOT_SET
    }

    override fun onFlush() {
        applied = null
        dsp.reset()
    }

    override fun queueInput(inputBuffer: ByteBuffer) {
        val size = inputBuffer.remaining()
        if (size == 0) return
        val out = replaceOutputBuffer(size).order(ByteOrder.nativeOrder())
        val current = plan
        if (current.neutral) {
            out.put(inputBuffer)
            out.flip()
            return
        }
        if (current !== applied) {
            dsp.configure(inputAudioFormat.sampleRate, inputAudioFormat.channelCount, current)
            applied = current
        }
        val ch = inputAudioFormat.channelCount
        val float = inputAudioFormat.encoding == C.ENCODING_PCM_FLOAT
        val frameBytes = ch * (if (float) 4 else 2)
        val totalFrames = size / frameBytes
        val processedBytes = totalFrames * frameBytes
        if (scratch.size < CHUNK_FRAMES * ch) { scratch = FloatArray(CHUNK_FRAMES * ch); pcm = ShortArray(CHUNK_FRAMES * ch) }
        val input = inputBuffer.duplicate().order(ByteOrder.nativeOrder())
        // leitura e escrita em bloco (visões do ByteBuffer), um pedaço de CHUNK_FRAMES quadros por vez
        if (float) {
            val src = input.asFloatBuffer()
            val dst = out.asFloatBuffer()
            var left = totalFrames
            while (left > 0) {
                val n = min(left, CHUNK_FRAMES)
                src.get(scratch, 0, n * ch)
                dsp.process(scratch, n)
                dst.put(scratch, 0, n * ch)
                left -= n
            }
        } else {
            val src = input.asShortBuffer()
            val dst = out.asShortBuffer()
            var left = totalFrames
            while (left > 0) {
                val n = min(left, CHUNK_FRAMES)
                val samples = n * ch
                src.get(pcm, 0, samples)
                for (i in 0 until samples) scratch[i] = pcm[i] / 32768f
                dsp.process(scratch, n)
                for (i in 0 until samples) pcm[i] = toPcm16(scratch[i])
                dst.put(pcm, 0, samples)
                left -= n
            }
        }
        out.position(out.position() + processedBytes)
        input.position(input.position() + processedBytes)
        // sobra de bytes que não fecha um quadro (não deveria acontecer): repassa sem processar
        if (input.hasRemaining()) out.put(input)
        inputBuffer.position(inputBuffer.limit())
        out.flip()
    }

    private fun min(a: Int, b: Int) = if (a < b) a else b

    companion object {
        private const val CHUNK_FRAMES = 1024
        private const val MAX_CHANNELS = 8

        /** PCM 16 bits ou float, de 1 a 8 canais. */
        fun supported(encoding: Int, channels: Int): Boolean =
            (encoding == C.ENCODING_PCM_16BIT || encoding == C.ENCODING_PCM_FLOAT) && channels in 1..MAX_CHANNELS

        fun toPcm16(v: Float): Short = (v.coerceIn(-1f, 1f) * 32767f).toInt().toShort()
    }
}
