package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.player.AudioDsp
import io.github.gustavohpinheiro.tarsio.player.AudioPlan
import io.github.gustavohpinheiro.tarsio.player.CompressorSpec
import io.github.gustavohpinheiro.tarsio.player.EqBandSpec
import io.github.gustavohpinheiro.tarsio.player.TarsioAudioProcessor
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.log10
import kotlin.math.sin
import kotlin.math.sqrt

/** Configuração e DSP do processador de áudio do casco fino (plano da interface web, `core/audio.ts`). */
class AudioProcessorTest {
    // exatamente o que a web manda para "Noturna" + "Voz/Diálogo" + 4 dB (4 + 6 de compensação = 10)
    private val nightVoice4 = """{"comp":{"th":-32,"knee":12,"ratio":6,"att":0.005,"rel":0.3},"eq":[-3,0,3,3,-1],""" +
        """"bands":[["lowshelf",120,0.707],["peaking",500,1],["peaking",1500,1],["peaking",4000,1],["highshelf",8000,0.707]],""" +
        """"gain":10,"limit":-1}"""

    private val rate = 48_000
    private fun sine(hz: Double, amp: Double, frames: Int, channels: Int = 2): FloatArray =
        FloatArray(frames * channels) { i -> (amp * sin(2 * PI * hz * (i / channels) / rate)).toFloat() }
    private fun rms(x: FloatArray, from: Int): Double {
        var s = 0.0
        for (i in from until x.size) s += x[i] * x[i]
        return sqrt(s / (x.size - from))
    }
    private fun db(v: Double) = 20 * log10(v)

    @Test fun parsesThePlanTheWebSends() {
        val plan = AudioPlan.parse(nightVoice4)
        assertFalse(plan.neutral)
        assertEquals(CompressorSpec(-32f, 12f, 6f, 0.005f, 0.3f), plan.comp)
        assertEquals(listOf(-3f, 0f, 3f, 3f, -1f), plan.eqDb)
        assertEquals(EqBandSpec("lowshelf", 120f, 0.707f), plan.bands[0])
        assertEquals(5, plan.bands.size)
        assertEquals(10f, plan.gainDb, 0f)
        assertEquals(-1f, plan.limitDb, 0f)
    }

    @Test fun emptyOrBrokenPlansDoNothing() {
        assertTrue(AudioPlan.parse("{}").neutral)
        assertTrue(AudioPlan.parse("").neutral)
        assertTrue(AudioPlan.parse("não é json").neutral)
        assertTrue(AudioPlan.parse("[1,2]").neutral)
        assertTrue(AudioPlan.parse("{\"gain\": 3} lixo").neutral)
    }

    @Test fun valuesAreBoundedSoTheAmplifierCannotBlowUp() {
        val plan = AudioPlan.parse(
            """{"comp":{"th":-500,"knee":999,"ratio":0,"att":0,"rel":99},"eq":[99,-99,"x"],"bands":[["lowshelf",5,0],["notch",1000,1],["peaking",1e9,1],["peaking",1000,1]],"gain":99,"limit":5}""",
        )
        val c = plan.comp!!
        assertEquals(-80f, c.thresholdDb, 0f)
        assertEquals(40f, c.kneeDb, 0f)
        assertEquals(1f, c.ratio, 0f)
        assertTrue(c.attackSec > 0f && c.releaseSec <= 3f)
        assertEquals(3, plan.bands.size) // "notch" não existe
        assertEquals(20f, plan.bands[0].hz, 0f)
        assertEquals(20000f, plan.bands[1].hz, 0f)
        assertEquals(listOf(12f, -12f, 0f), plan.eqDb)
        assertEquals(AudioPlan.MAX_GAIN_DB, plan.gainDb, 0f)
        assertEquals(0f, plan.limitDb, 0f)
    }

    @Test fun neutralPlanIsDetectedFromFlatEqNoCompressorAndNoGain() {
        assertTrue(AudioPlan.parse("""{"eq":[0,0.01],"bands":[["peaking",500,1],["peaking",1500,1]],"gain":0}""").neutral)
        assertFalse(AudioPlan.parse("""{"gain":1}""").neutral)
        assertFalse(AudioPlan.parse("""{"eq":[2],"bands":[["peaking",500,1]]}""").neutral)
        assertNull(io.github.gustavohpinheiro.tarsio.player.AudioPlan.NEUTRAL.comp)
    }

    @Test fun amplifierDoublesTheLevelAndTheLimiterNeverLetsItClip() {
        val dsp = AudioDsp()
        dsp.configure(rate, 2, AudioPlan(null, emptyList(), emptyList(), 6f, -1f))
        val quiet = sine(440.0, 0.1, 4800)
        dsp.process(quiet, 4800)
        assertEquals(0.2, quiet.maxOf { abs(it) }.toDouble(), 0.01) // +6 dB ≈ x2

        val dsp2 = AudioDsp()
        dsp2.configure(rate, 2, AudioPlan(null, emptyList(), emptyList(), 12f, -1f))
        val loud = sine(440.0, 0.9, 48_000)
        dsp2.process(loud, 48_000)
        val ceiling = Math.pow(10.0, -1.0 / 20)
        assertTrue("pico ${loud.maxOf { abs(it) }}", loud.all { abs(it) <= ceiling + 1e-4 })
    }

    @Test fun nightCompressorNarrowsTheGapBetweenLoudAndQuiet() {
        val comp = CompressorSpec(-32f, 12f, 6f, 0.005f, 0.3f)
        fun level(amp: Double): Double {
            val dsp = AudioDsp()
            dsp.configure(rate, 2, AudioPlan(comp, emptyList(), emptyList(), 0f, -1f))
            val x = sine(440.0, amp, 48_000)
            dsp.process(x, 48_000)
            return db(rms(x, 24_000 * 2)) // depois de o ataque assentar
        }
        val before = db(0.5 / sqrt(2.0)) - db(0.01 / sqrt(2.0))
        val after = level(0.5) - level(0.01)
        assertTrue("antes $before depois $after", after < before - 12)
        assertTrue(level(0.5) < db(0.5 / sqrt(2.0))) // o forte baixou
    }

    @Test fun compressorKneeIsContinuous() {
        val c = CompressorSpec(-24f, 12f, 3f, 0.01f, 0.25f)
        assertEquals(-40f, AudioDsp.outputLevel(-40f, c), 1e-4f) // abaixo do joelho: igual
        assertEquals(-24f + 10f / 3f, AudioDsp.outputLevel(-14f, c), 1e-4f) // acima: razão 3:1
        val below = AudioDsp.outputLevel(-30.001f, c); val inside = AudioDsp.outputLevel(-29.999f, c)
        assertEquals(below, inside, 0.01f)
    }

    @Test fun equalizerBoostsOnlyItsBand() {
        val low = EqBandSpec("lowshelf", 120f, 0.707f)
        fun gain(hz: Double, band: EqBandSpec, eq: Float): Double {
            val dsp = AudioDsp()
            dsp.configure(rate, 2, AudioPlan(null, listOf(band), listOf(eq), 0f, -1f))
            val x = sine(hz, 0.1, 48_000)
            dsp.process(x, 48_000)
            return db(rms(x, 24_000 * 2)) - db(0.1 / sqrt(2.0))
        }
        assertEquals(6.0, gain(40.0, low, 6f), 0.6)
        assertEquals(0.0, gain(4000.0, low, 6f), 0.3)
        val mid = EqBandSpec("peaking", 1500f, 1f)
        assertEquals(6.0, gain(1500.0, mid, 6f), 0.4)
        assertEquals(0.0, gain(100.0, mid, 6f), 0.5)
        val high = EqBandSpec("highshelf", 8000f, 0.707f)
        assertEquals(-6.0, gain(16000.0, high, -6f), 1.0)
        assertEquals(0.0, gain(500.0, high, -6f), 0.3)
    }

    @Test fun monoSignalsAndOtherSampleRatesWork() {
        val dsp = AudioDsp()
        dsp.configure(44_100, 1, AudioPlan.parse(nightVoice4))
        val x = FloatArray(2048) { (0.3 * sin(it * 0.05)).toFloat() }
        dsp.process(x, 2048)
        assertTrue(x.all { !it.isNaN() && abs(it) <= 1f })
    }

    @Test fun pcm16ConversionClamps() {
        assertEquals(32767, TarsioAudioProcessor.toPcm16(2f).toInt())
        assertEquals(-32767, TarsioAudioProcessor.toPcm16(-2f).toInt())
        assertEquals(0, TarsioAudioProcessor.toPcm16(0f).toInt())
    }

    private fun pcm16(vararg s: Int): ByteBuffer {
        val b = ByteBuffer.allocate(s.size * 2).order(ByteOrder.nativeOrder())
        s.forEach { b.putShort(it.toShort()) }
        b.flip()
        return b
    }

    @Test fun processorPassesNeutralBytesThroughAndAmplifiesWhenAsked() {
        val p = TarsioAudioProcessor()
        p.configure(AudioProcessor.AudioFormat(rate, 2, C.ENCODING_PCM_16BIT))
        p.flush()
        p.queueInput(pcm16(1000, -1000, 2000, -2000))
        val same = p.output
        assertEquals(1000, same.short.toInt())
        assertEquals(-1000, same.short.toInt())

        p.plan = AudioPlan(null, emptyList(), emptyList(), 6f, -1f) // trocado ao vivo, sem novo flush
        p.queueInput(pcm16(1000, -1000))
        val out = p.output
        val l = out.short.toInt(); val r = out.short.toInt()
        assertTrue("esquerdo $l", abs(l - 1995) < 60) // +6 dB ≈ x1,995
        assertTrue("direito $r", abs(r + 1995) < 60)
        assertFalse(out.hasRemaining())
    }

    @Test fun processorRejectsEncodedAudio() {
        val p = TarsioAudioProcessor()
        try {
            p.configure(AudioProcessor.AudioFormat(rate, 2, C.ENCODING_AC3))
            fail("AC-3 não é PCM: deve ficar de fora da cadeia")
        } catch (e: AudioProcessor.UnhandledAudioFormatException) {
            assertNotNull(e)
        }
    }
}
