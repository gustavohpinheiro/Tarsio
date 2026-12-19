package io.github.gustavohpinheiro.tarsio.player

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Processamento de áudio em ponto flutuante (PCM entrelaçado), sem nada do Android: compressor de faixa
 * dinâmica → equalizador (biquads do "Audio EQ Cookbook") → ganho → limitador. É a mesma ordem e os
 * mesmos filtros da cadeia Web Audio do navegador (`player/webaudio.ts`), para o som ser igual.
 * O limitador tem ataque instantâneo no próprio quadro, então a saída nunca passa do teto (nem estoura).
 */
class AudioDsp {
    private var rate = 48_000f
    private var channels = 2
    private var plan = AudioPlan.NEUTRAL

    /** Coeficientes normalizados (b0, b1, b2, a1, a2) de cada banda ativa. */
    private var coeffs: Array<FloatArray> = emptyArray()
    private var z1 = FloatArray(0)
    private var z2 = FloatArray(0)

    private var compGrDb = 0f
    private var attackCoef = 0f
    private var releaseCoef = 0f
    private var limGain = 1f
    private var limRelease = 0f
    private var ceiling = 0.891f
    private var gainLin = 1f

    fun configure(sampleRate: Int, channelCount: Int, newPlan: AudioPlan) {
        val resized = channelCount != channels || sampleRate.toFloat() != rate
        rate = sampleRate.coerceAtLeast(8_000).toFloat()
        channels = channelCount.coerceAtLeast(1)
        plan = newPlan
        val active = newPlan.bands.indices.filter { abs(newPlan.eqDb[it]) >= AudioPlan.MIN_DB }
        coeffs = Array(active.size) { biquad(newPlan.bands[active[it]], newPlan.eqDb[active[it]], rate) }
        if (resized || z1.size != coeffs.size * channels) {
            z1 = FloatArray(coeffs.size * channels)
            z2 = FloatArray(coeffs.size * channels)
            compGrDb = 0f
            limGain = 1f
        }
        newPlan.comp?.let {
            attackCoef = exp(-1f / (it.attackSec * rate))
            releaseCoef = exp(-1f / (it.releaseSec * rate))
        }
        limRelease = exp(-1f / (LIMITER_RELEASE_SEC * rate))
        ceiling = 10f.pow(newPlan.limitDb / 20f)
        gainLin = 10f.pow(newPlan.gainDb / 20f)
    }

    /** Zera os estados (troca de faixa/seek): a cauda do filtro anterior não vaza para o novo trecho. */
    fun reset() {
        z1.fill(0f); z2.fill(0f)
        compGrDb = 0f
        limGain = 1f
    }

    /** Processa `frames` quadros entrelaçados de `x` no lugar. */
    fun process(x: FloatArray, frames: Int) {
        val ch = channels
        val comp = plan.comp
        for (f in 0 until frames) {
            val base = f * ch
            var cg = 1f
            if (comp != null) {
                var peak = 0f
                for (c in 0 until ch) peak = max(peak, abs(x[base + c]))
                val levelDb = if (peak < 1e-6f) -120f else 20f * ln(peak) * INV_LN10
                val target = levelDb - outputLevel(levelDb, comp)
                val coef = if (target > compGrDb) attackCoef else releaseCoef
                compGrDb = coef * compGrDb + (1f - coef) * target
                cg = 10f.pow(-compGrDb / 20f)
            }
            var peakOut = 0f
            for (c in 0 until ch) {
                var s = x[base + c] * cg
                for (b in coeffs.indices) {
                    val k = coeffs[b]
                    val zi = b * ch + c
                    val y = k[0] * s + z1[zi]
                    z1[zi] = k[1] * s - k[3] * y + z2[zi]
                    z2[zi] = k[2] * s - k[4] * y
                    s = y
                }
                s *= gainLin
                x[base + c] = s
                peakOut = max(peakOut, abs(s))
            }
            val needed = if (peakOut > ceiling) ceiling / peakOut else 1f
            limGain = if (needed < limGain) needed else min(needed, limRelease * limGain + (1f - limRelease))
            for (c in 0 until ch) x[base + c] = (x[base + c] * limGain).coerceIn(-1f, 1f)
        }
    }

    companion object {
        private const val LIMITER_RELEASE_SEC = 0.1f
        private const val INV_LN10 = 0.4342945f

        /** Nível de saída (dB) do compressor com joelho suave para um nível de entrada (dB). */
        fun outputLevel(levelDb: Float, c: CompressorSpec): Float {
            val over = levelDb - c.thresholdDb
            return when {
                2f * over < -c.kneeDb -> levelDb
                c.kneeDb > 0f && 2f * abs(over) <= c.kneeDb -> {
                    val t = over + c.kneeDb / 2f
                    levelDb + (1f / c.ratio - 1f) * t * t / (2f * c.kneeDb)
                }
                else -> c.thresholdDb + over / c.ratio
            }
        }

        /** Coeficientes normalizados (b0, b1, b2, a1, a2) de uma banda; mesma forma dos `BiquadFilterNode` do Web Audio. */
        fun biquad(band: EqBandSpec, gainDb: Float, rate: Float): FloatArray {
            val hz = min(band.hz, rate * 0.45f)
            val a = 10.0.pow(gainDb / 40.0)
            val w0 = 2.0 * PI * hz / rate
            val cosW = cos(w0)
            val sinW = sin(w0)
            val b0: Double; val b1: Double; val b2: Double; val a0: Double; val a1: Double; val a2: Double
            when (band.type) {
                "peaking" -> {
                    val alpha = sinW / (2.0 * band.q)
                    b0 = 1 + alpha * a; b1 = -2 * cosW; b2 = 1 - alpha * a
                    a0 = 1 + alpha / a; a1 = -2 * cosW; a2 = 1 - alpha / a
                }
                else -> {
                    // prateleira com inclinação S = 1 (o Web Audio ignora o Q nas prateleiras)
                    val alpha = sinW / 2.0 * sqrt(2.0)
                    val k2 = 2.0 * sqrt(a) * alpha
                    if (band.type == "lowshelf") {
                        b0 = a * ((a + 1) - (a - 1) * cosW + k2)
                        b1 = 2 * a * ((a - 1) - (a + 1) * cosW)
                        b2 = a * ((a + 1) - (a - 1) * cosW - k2)
                        a0 = (a + 1) + (a - 1) * cosW + k2
                        a1 = -2 * ((a - 1) + (a + 1) * cosW)
                        a2 = (a + 1) + (a - 1) * cosW - k2
                    } else {
                        b0 = a * ((a + 1) + (a - 1) * cosW + k2)
                        b1 = -2 * a * ((a - 1) + (a + 1) * cosW)
                        b2 = a * ((a + 1) + (a - 1) * cosW - k2)
                        a0 = (a + 1) - (a - 1) * cosW + k2
                        a1 = 2 * ((a - 1) - (a + 1) * cosW)
                        a2 = (a + 1) - (a - 1) * cosW - k2
                    }
                }
            }
            return floatArrayOf((b0 / a0).toFloat(), (b1 / a0).toFloat(), (b2 / a0).toFloat(), (a1 / a0).toFloat(), (a2 / a0).toFloat())
        }
    }
}
