// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import kotlin.math.abs

/** Banda do equalizador (`lowshelf`, `peaking` ou `highshelf`), como a interface web a descreve. */
data class EqBandSpec(val type: String, val hz: Float, val q: Float)

/** Compressor de faixa dinâmica (normalização / "modo noturno"). */
data class CompressorSpec(val thresholdDb: Float, val kneeDb: Float, val ratio: Float, val attackSec: Float, val releaseSec: Float)

/**
 * Plano de áudio que a interface web manda pela ponte (`window.TarsioNative.playerAudio`): as tabelas
 * (perfis do equalizador, compressor leve/noturno, compensação de ganho) ficam só na web, em
 * `core/audio.ts`; aqui só se aplica. Toda entrada é limitada, então um valor estranho nunca estoura o som.
 */
data class AudioPlan(
    val comp: CompressorSpec?,
    val bands: List<EqBandSpec>,
    val eqDb: List<Float>,
    val gainDb: Float,
    val limitDb: Float,
) {
    /** Sem nada a fazer: o processador só repassa os bytes. */
    val neutral: Boolean get() = comp == null && eqDb.none { abs(it) >= MIN_DB } && gainDb < MIN_DB

    companion object {
        const val MIN_DB = 0.05f
        const val MAX_EQ_DB = 12f
        /** Amplificador (até +12 dB) mais a compensação do compressor (até +12 dB). */
        const val MAX_GAIN_DB = 24f
        private const val MAX_BANDS = 8

        val NEUTRAL = AudioPlan(null, emptyList(), emptyList(), 0f, -1f)

        /** JSON inválido ou vazio (`{}`) = sem processamento. */
        fun parse(json: String): AudioPlan {
            val root = (MiniJson.parse(json) as? Map<*, *>) ?: return NEUTRAL
            val compMap = root["comp"] as? Map<*, *>
            val comp = compMap?.let {
                CompressorSpec(
                    thresholdDb = num(it["th"], -24f).coerceIn(-80f, 0f),
                    kneeDb = num(it["knee"], 12f).coerceIn(0f, 40f),
                    ratio = num(it["ratio"], 3f).coerceIn(1f, 20f),
                    attackSec = num(it["att"], 0.01f).coerceIn(0.0005f, 1f),
                    releaseSec = num(it["rel"], 0.25f).coerceIn(0.01f, 3f),
                )
            }
            val bands = (root["bands"] as? List<*>).orEmpty().take(MAX_BANDS).mapNotNull { b ->
                val a = b as? List<*> ?: return@mapNotNull null
                val type = a.getOrNull(0) as? String
                if (type != "lowshelf" && type != "peaking" && type != "highshelf") return@mapNotNull null
                EqBandSpec(type, num(a.getOrNull(1), 1000f).coerceIn(20f, 20000f), num(a.getOrNull(2), 1f).coerceIn(0.1f, 10f))
            }
            val eqRaw = (root["eq"] as? List<*>).orEmpty()
            val eq = bands.indices.map { num(eqRaw.getOrNull(it), 0f).coerceIn(-MAX_EQ_DB, MAX_EQ_DB) }
            return AudioPlan(
                comp = comp,
                bands = bands,
                eqDb = eq,
                gainDb = num(root["gain"], 0f).coerceIn(0f, MAX_GAIN_DB),
                limitDb = num(root["limit"], -1f).coerceIn(-12f, 0f),
            )
        }

        private fun num(v: Any?, default: Float): Float {
            val d = (v as? Double)?.toFloat() ?: return default
            return if (d.isNaN() || d.isInfinite()) default else d
        }
    }
}

/** Leitor mínimo de JSON (objeto, lista, número, texto, booleano, nulo) para o plano; sem dependência e testável na JVM. */
internal object MiniJson {
    fun parse(text: String): Any? = try {
        val p = Reader(text)
        val v = p.value()
        p.skip()
        if (p.i == text.length) v else null
    } catch (_: RuntimeException) {
        null
    }

    private class Reader(val s: String) {
        var i = 0
        fun skip() { while (i < s.length && s[i].isWhitespace()) i++ }
        private fun peek(): Char = if (i < s.length) s[i] else throw IllegalStateException("fim")
        private fun expect(c: Char) { skip(); check(peek() == c); i++ }

        fun value(depth: Int = 0): Any? {
            check(depth < 16)
            skip()
            return when (val c = peek()) {
                '{' -> obj(depth)
                '[' -> arr(depth)
                '"' -> str()
                't' -> lit("true", true)
                'f' -> lit("false", false)
                'n' -> lit("null", null)
                else -> if (c == '-' || c.isDigit()) number() else throw IllegalStateException("inesperado")
            }
        }

        private fun lit(word: String, v: Any?): Any? {
            check(s.startsWith(word, i)); i += word.length; return v
        }

        private fun number(): Double {
            val start = i
            while (i < s.length && (s[i].isDigit() || s[i] in "+-.eE")) i++
            return s.substring(start, i).toDouble()
        }

        private fun str(): String {
            expect('"')
            val sb = StringBuilder()
            while (true) {
                val c = peek(); i++
                when (c) {
                    '"' -> return sb.toString()
                    '\\' -> {
                        val e = peek(); i++
                        when (e) {
                            'n' -> sb.append('\n'); 't' -> sb.append('\t'); 'r' -> sb.append('\r')
                            'b' -> sb.append('\b'); 'f' -> sb.append('\u000C')
                            'u' -> { sb.append(s.substring(i, i + 4).toInt(16).toChar()); i += 4 }
                            else -> sb.append(e)
                        }
                    }
                    else -> sb.append(c)
                }
            }
        }

        private fun arr(depth: Int): List<Any?> {
            expect('[')
            val out = ArrayList<Any?>()
            skip()
            if (peek() == ']') { i++; return out }
            while (true) {
                out.add(value(depth + 1))
                skip()
                if (peek() == ',') { i++; continue }
                expect(']'); return out
            }
        }

        private fun obj(depth: Int): Map<String, Any?> {
            expect('{')
            val out = LinkedHashMap<String, Any?>()
            skip()
            if (peek() == '}') { i++; return out }
            while (true) {
                skip()
                val k = str()
                expect(':')
                out[k] = value(depth + 1)
                skip()
                if (peek() == ',') { i++; continue }
                expect('}'); return out
            }
        }
    }
}
