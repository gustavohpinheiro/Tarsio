// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
 * dinâmica → equalizador (biquads do "Audio EQ Cookbook") → ganho → limitador com antecipação. É a mesma
 * ordem e os mesmos filtros da cadeia Web Audio do navegador (`player/webaudio.ts`).
 *
 * - O ganho do compressor é recalculado a cada [BLOCK] quadros e interpolado linearmente dentro do bloco
 *   (sem log/pow por amostra, e sem degraus no ganho).
 * - O limitador enxerga [lookaheadFrames] quadros à frente (≈ 3 ms): o ganho desce com rampa suave antes
 *   do pico chegar, segura o ganho mais baixo por ≈ 25 ms (meio ciclo de graves) e sobe devagar (100 ms),
 *   então nem o +12 dB distorce a forma de onda; a saída nunca
 *   passa do teto. O custo é esse atraso fixo de ≈ 3 ms (imperceptível em sincronia labial).
 */
class AudioDsp {
    private var rate = 48_000f
    private var channels = 2
    private var plan = AudioPlan.NEUTRAL

    /** Coeficientes normalizados (b0, b1, b2, a1, a2) de cada banda ativa. */
    private var coeffs: Array<FloatArray> = emptyArray()
    private var z1 = FloatArray(0)
    private var z2 = FloatArray(0)

    // compressor
    private var compGrDb = 0f
    private var compGain = 1f
    private var gainLin = 1f

    // limitador com antecipação
    private var ceiling = 0.891f
    private var limRelease = 0f
    /** Quadros da janela do limitador (mínimo deslizante e média); o atraso do áudio é `window - 1`. */
    private var window = 0
    /** Quadros em que o ganho mais baixo se mantém (≈ 25 ms): cobre meio ciclo de graves sem o ganho "respirar" dentro da onda. */
    private var hold = 0
    private var delay = FloatArray(0)
    private var delayPos = 0
    private var dqVal = FloatArray(0)
    private var dqIdx = LongArray(0)
    private var dqHead = 0
    private var dqSize = 0
    private var frameNo = 0L
    private var relState = 1f
    private var avgBuf = FloatArray(0)
    private var avgPos = 0
    private var avgSum = 0.0

    /** Atraso (quadros) que o limitador introduz. */
    val lookaheadFrames: Int get() = max(0, window - 1)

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
            compGain = 1f
        }
        if (newPlan.comp == null) { compGrDb = 0f; compGain = 1f }
        limRelease = exp(-1f / (LIMITER_RELEASE_SEC * rate))
        ceiling = 10f.pow(newPlan.limitDb / 20f)
        gainLin = 10f.pow(newPlan.gainDb / 20f)
        val w = max(2, (rate * LOOKAHEAD_SEC).toInt())
        if (resized || w != window) allocLimiter(w)
    }

    private fun allocLimiter(w: Int) {
        window = w
        hold = max(w, (rate * HOLD_SEC).toInt())
        delay = FloatArray((w - 1) * channels)
        dqVal = FloatArray(hold + 1)
        dqIdx = LongArray(hold + 1)
        avgBuf = FloatArray(w)
        resetLimiter()
    }

    private fun resetLimiter() {
        delay.fill(0f)
        delayPos = 0
        dqHead = 0; dqSize = 0; frameNo = 0
        relState = 1f
        avgBuf.fill(1f)
        avgPos = 0
        avgSum = window.toDouble()
    }

    /** Zera os estados (troca de faixa/seek): a cauda do filtro anterior não vaza para o novo trecho. */
    fun reset() {
        z1.fill(0f); z2.fill(0f)
        compGrDb = 0f
        compGain = 1f
        resetLimiter()
    }

    /** Processa `frames` quadros entrelaçados de `x` no lugar. */
    fun process(x: FloatArray, frames: Int) {
        val ch = channels
        val comp = plan.comp
        var f = 0
        while (f < frames) {
            val n = min(BLOCK, frames - f)
            val startGain = compGain
            if (comp != null) {
                var peak = 0f
                for (i in f * ch until (f + n) * ch) peak = max(peak, abs(x[i]))
                val levelDb = if (peak < 1e-6f) -120f else 20f * ln(peak) * INV_LN10
                val target = levelDb - outputLevel(levelDb, comp)
                val coef = exp(-n / ((if (target > compGrDb) comp.attackSec else comp.releaseSec) * rate))
                compGrDb = coef * compGrDb + (1f - coef) * target
                compGain = 10f.pow(-compGrDb / 20f)
            }
            val step = (compGain - startGain) / n
            var cg = startGain
            for (i in 0 until n) {
                cg += step
                val base = (f + i) * ch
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
                limit(x, base, peakOut)
            }
            f += n
        }
    }

    /** Um quadro: calcula o ganho do limitador (mínimo deslizante + liberação + média) e troca pelo quadro atrasado. */
    private fun limit(x: FloatArray, base: Int, peak: Float) {
        val ch = channels
        val needed = if (peak > ceiling) ceiling / peak else 1f
        // mínimo deslizante dos últimos `hold` quadros (fila monotônica; hold ≥ window mantém a garantia do teto)
        while (dqSize > 0 && dqVal[(dqHead + dqSize - 1) % dqVal.size] >= needed) dqSize--
        val tail = (dqHead + dqSize) % dqVal.size
        dqVal[tail] = needed; dqIdx[tail] = frameNo; dqSize++
        if (dqIdx[dqHead] <= frameNo - hold) { dqHead = (dqHead + 1) % dqVal.size; dqSize-- }
        val m = dqVal[dqHead]
        frameNo++
        // desce na hora até o mínimo; sobe devagar
        relState = min(m, limRelease * relState + (1f - limRelease))
        // média da janela: a descida vira rampa de `window` quadros que termina quando o pico sai do atraso
        avgSum += relState - avgBuf[avgPos]
        avgBuf[avgPos] = relState
        avgPos = (avgPos + 1) % window
        val g = (avgSum / window).toFloat()
        val d = delay.size / ch
        for (c in 0 until ch) {
            val i = x[base + c]
            val out = if (d > 0) delay[delayPos * ch + c] else i
            if (d > 0) delay[delayPos * ch + c] = i
            x[base + c] = (out * g).coerceIn(-1f, 1f)
        }
        if (d > 0) delayPos = (delayPos + 1) % d
    }

    companion object {
        /** Quadros por bloco do ganho do compressor (≈ 0,3 ms a 48 kHz). */
        const val BLOCK = 16
        private const val LIMITER_RELEASE_SEC = 0.1f
        private const val LOOKAHEAD_SEC = 0.003f
        private const val HOLD_SEC = 0.025f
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
