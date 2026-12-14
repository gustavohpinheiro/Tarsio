package io.github.gustavohpinheiro.tarsio.core

import java.text.Normalizer
import kotlin.math.pow
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/**
 * Recomendação local (espelho de `iptv_core::recommendations`).
 *
 * SWAP(uniffi): quando o agente do núcleo único expuser `recommendations_begin/step/finish`
 * (ou equivalente) via UniFFI, delegar diretamente para o núcleo Rust.
 */
object LocalRecommendationEngine {
    data class Attributes(
        val category: String = "",
        val year: Int? = null,
        val isSeries: Boolean = false,
        val rating: Double? = null,
        val genres: List<Int> = emptyList(),
    )

    data class Signal(
        val id: String,
        val title: String,
        val attributes: Attributes,
        val fraction: Double,
        val atSecs: Long,
        val favorite: Boolean,
        val vote: Int,
    )

    data class Candidate(
        val item: MediaItem,
        val attributes: Attributes,
    )

    data class Recommendation(
        val item: MediaItem,
        val score: Double,
        val because: String?,
        val category: String,
    )

    fun normalizeCategory(category: String): String {
        val s = category.trim()
        val sepIdx = listOf(s.indexOf('|'), s.indexOf(':'), s.indexOf(" - "))
            .filter { it >= 0 }
            .minOrNull()
        val rest = if (sepIdx != null) {
            val step = if (s.startsWith(" - ", sepIdx)) 3 else 1
            s.substring(sepIdx + step).trim()
        } else {
            s
        }
        val nfd = Normalizer.normalize(rest, Normalizer.Form.NFD)
        val noMarks = buildString(nfd.length) {
            for (c in nfd) {
                if (Character.getType(c) != Character.NON_SPACING_MARK.toInt()) append(c.lowercaseChar())
            }
        }
        return noMarks.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    }

    fun signalWeight(signal: Signal, nowSecs: Long): Double {
        val fraction = signal.fraction.coerceIn(0.0, 1.0)
        val watched = if (fraction >= 0.9) 3.0 else 1.5 * fraction
        val v = signal.vote.coerceIn(-1, 1)
        val voteContrib = v.toDouble() * if (v < 0) 4.0 else 3.0
        val raw = watched + (if (signal.favorite) 1.0 else 0.0) + voteContrib
        val ageSecs = (nowSecs - signal.atSecs).coerceAtLeast(0).toDouble()
        return raw * 2.0.pow(-(ageSecs / (30.0 * 86_400.0)))
    }

    fun similarity(a: Attributes, b: Attributes): Double {
        val sameGenre = a.genres.isNotEmpty() && a.genres.any { it in b.genres }
        val sameCategory = a.category.isNotEmpty() && a.category == b.category
        if (!sameGenre && !sameCategory) return 0.0
        var score = if (sameCategory) 3.0 else 0.0
        if (a.isSeries == b.isSeries) score += 0.5
        if (a.year != null && b.year != null && a.year / 10 == b.year / 10) score += 1.0
        if (sameGenre) score += 2.0
        return score
    }

    fun rank(
        signals: List<Signal>,
        candidates: List<Candidate>,
        nowSecs: Long,
        capacity: Int = 24,
        maxPerCategory: Int = 4,
    ): List<Recommendation> {
        if (capacity <= 0 || signals.isEmpty() || candidates.isEmpty()) return emptyList()
        val excluded = signals
            .filter { it.vote < 0 || it.fraction >= 0.9 }
            .mapTo(HashSet()) { it.id }

        val weighted = signals
            .map { s ->
                val norm = s.copy(attributes = s.attributes.copy(category = normalizeCategory(s.attributes.category)))
                norm to signalWeight(norm, nowSecs)
            }
            .filter { (_, w) -> kotlin.math.abs(w) > 0.0001 }
            .sortedWith(
                compareByDescending<Pair<Signal, Double>> { kotlin.math.abs(it.second) }
                    .thenBy { it.first.id },
            )
            .take(64)

        if (weighted.isEmpty()) return emptyList()

        val scored = mutableListOf<Recommendation>()
        for (c in candidates) {
            if (c.item.id in excluded) continue
            val candCat = normalizeCategory(c.attributes.category)
            val candAttrs = c.attributes.copy(category = candCat)
            var totalScore = 0.0
            var bestBecause: String? = null
            var bestContrib = 0.0
            for ((sig, w) in weighted) {
                if (sig.id == c.item.id) continue
                val contrib = similarity(candAttrs, sig.attributes) * w
                totalScore += contrib
                if (sig.fraction > 0.0 && contrib > 0.0 && contrib > bestContrib) {
                    bestContrib = contrib
                    bestBecause = sig.title
                }
            }
            if (totalScore <= 0.0) continue
            val ratingTie = (c.attributes.rating?.takeIf { it.isFinite() } ?: 0.0).coerceIn(0.0, 10.0) * 0.001
            scored += Recommendation(
                item = c.item,
                score = totalScore + ratingTie,
                because = bestBecause,
                category = candCat,
            )
        }

        val sorted = scored.sortedWith(
            compareByDescending<Recommendation> { it.score }.thenBy { it.item.id },
        )
        val catCounts = HashMap<String, Int>()
        val result = mutableListOf<Recommendation>()
        for (rec in sorted) {
            val n = catCounts[rec.category] ?: 0
            if (n >= maxPerCategory) continue
            catCounts[rec.category] = n + 1
            result += rec
            if (result.size >= capacity) break
        }
        return result
    }

    fun attributesOf(item: MediaItem, categoryName: String?): Attributes = Attributes(
        category = categoryName ?: item.group ?: item.categoryId.orEmpty(),
        year = item.year,
        isSeries = item.kind == MediaKind.SERIES,
        rating = item.imdbRating ?: item.rating,
    )
}
