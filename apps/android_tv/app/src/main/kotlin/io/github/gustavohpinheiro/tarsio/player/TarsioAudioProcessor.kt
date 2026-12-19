package io.github.gustavohpinheiro.tarsio.player

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.AudioProcessor.UnhandledAudioFormatException
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * `AudioProcessor` do Media3 que aplica o plano de áudio da interface web (normalização, equalizador e
 * amplificador com limitador) em PCM 16 bits ou ponto flutuante. Independe do fabricante (não usa
 * `android.media.audiofx`) e o plano troca ao vivo, sem reiniciar o vídeo: [plan] é lido a cada bloco.
 * Áudio que não é PCM (passthrough de AC-3/E-AC-3) não passa por aqui, por definição do ExoPlayer.
 */
@UnstableApi
class TarsioAudioProcessor : BaseAudioProcessor() {
    /** Plano atual; pode ser trocado de qualquer thread. */
    @Volatile var plan: AudioPlan = AudioPlan.NEUTRAL

    private val dsp = AudioDsp()
    private var applied: AudioPlan? = null
    private var scratch = FloatArray(0)

    override fun onConfigure(inputAudioFormat: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat {
        val encoding = inputAudioFormat.encoding
        if ((encoding != C.ENCODING_PCM_16BIT && encoding != C.ENCODING_PCM_FLOAT) || inputAudioFormat.channelCount !in 1..MAX_CHANNELS) {
            throw UnhandledAudioFormatException(inputAudioFormat)
        }
        applied = null
        return inputAudioFormat
    }

    override fun onFlush() {
        applied = null
        dsp.reset()
    }

    override fun queueInput(inputBuffer: ByteBuffer) {
        val size = inputBuffer.remaining()
        if (size == 0) return
        val out = replaceOutputBuffer(size)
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
        val input = inputBuffer.duplicate().order(ByteOrder.nativeOrder())
        val float = inputAudioFormat.encoding == C.ENCODING_PCM_FLOAT
        val frameBytes = ch * (if (float) 4 else 2)
        var frames = size / frameBytes
        if (scratch.size < CHUNK_FRAMES * ch) scratch = FloatArray(CHUNK_FRAMES * ch)
        while (frames > 0) {
            val n = min(frames, CHUNK_FRAMES)
            val samples = n * ch
            if (float) for (i in 0 until samples) scratch[i] = input.getFloat()
            else for (i in 0 until samples) scratch[i] = input.getShort() / 32768f
            dsp.process(scratch, n)
            if (float) for (i in 0 until samples) out.putFloat(scratch[i])
            else for (i in 0 until samples) out.putShort(toPcm16(scratch[i]))
            frames -= n
        }
        // sobra de bytes que não fecha um quadro (não deveria acontecer): repassa sem processar
        val rest = size - (size / frameBytes) * frameBytes
        if (rest > 0) { input.limit(input.position() + rest); out.put(input) }
        inputBuffer.position(inputBuffer.limit())
        out.flip()
    }

    private fun min(a: Int, b: Int) = if (a < b) a else b

    companion object {
        private const val CHUNK_FRAMES = 1024
        private const val MAX_CHANNELS = 8

        fun toPcm16(v: Float): Short = (v.coerceIn(-1f, 1f) * 32767f).toInt().toShort()
    }
}
