package io.github.gustavohpinheiro.tarsio.core

import java.util.Collections

/** Categoria visual do selo (alinhada ao `iptv_core::quality::BadgeKind`). */
enum class BadgeKind {
    RES_4K,
    RES_FHD,
    RES_HD,
    RES_SD,
    HDR,
    CODEC,
    LANG,
}

data class QualityBadge(val label: String, val kind: BadgeKind)

data class QualityInfo(val title: String, val badges: List<QualityBadge>)

/**
 * Parser local de selos de qualidade e idioma (espelho de `iptv_core::quality::parse_quality`).
 *
 * SWAP(uniffi): quando o agente do núcleo único expuser `Engine.parseQuality(name, group)` via
 * UniFFI, delegar diretamente para `engine.parseQuality(name, group)`.
 */
object LocalQualityParser {
    private const val CACHE_MAX = 512

    private val cache: MutableMap<Pair<String, String?>, QualityInfo> =
        Collections.synchronizedMap(
            object : LinkedHashMap<Pair<String, String?>, QualityInfo>(64, 0.75f, true) {
                override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Pair<String, String?>, QualityInfo>?): Boolean =
                    size > CACHE_MAX
            },
        )

    private enum class Res(val order: Int) {
        SD(1), HD(2), FHD(3), UHD4K(4);

        fun badge(): QualityBadge = when (this) {
            UHD4K -> QualityBadge("4K", BadgeKind.RES_4K)
            FHD -> QualityBadge("FHD", BadgeKind.RES_FHD)
            HD -> QualityBadge("HD", BadgeKind.RES_HD)
            SD -> QualityBadge("SD", BadgeKind.RES_SD)
        }
    }

    private data class Extracted(
        var res: Res? = null,
        var dv: Boolean = false,
        var hdr: Boolean = false,
        var hevc: Boolean = false,
        var leg: Boolean = false,
        var dub: Boolean = false,
        var dual: Boolean = false,
    ) {
        fun mergeFrom(other: Extracted) {
            if (other.res != null) res = other.res
            dv = dv || other.dv
            hdr = hdr || other.hdr
            hevc = hevc || other.hevc
            leg = leg || other.leg
            dub = dub || other.dub
            dual = dual || other.dual
        }

        fun hasLang(): Boolean = leg || dub || dual
        fun any(): Boolean = res != null || dv || hdr || hevc || hasLang()
    }

    private sealed interface MatchKind {
        data class Resolution(val res: Res) : MatchKind
        data object Dv : MatchKind
        data object Hdr : MatchKind
        data object Hevc : MatchKind
        data object Leg : MatchKind
        data object Dub : MatchKind
        data object Dual : MatchKind

        fun apply(e: Extracted) {
            when (this) {
                is Resolution -> if (e.res == null || res.order >= e.res!!.order) e.res = res
                Dv -> e.dv = true
                Hdr -> e.hdr = true
                Hevc -> e.hevc = true
                Leg -> e.leg = true
                Dub -> e.dub = true
                Dual -> e.dual = true
            }
        }
    }

    private data class MatchHit(val kind: MatchKind, val used: Int, val ambiguous: Boolean)

    private sealed interface ItemTok {
        data class Word(val start: Int, val end: Int) : ItemTok
        data class MetaBracket(val start: Int, val end: Int, val ext: Extracted) : ItemTok
        data class Sep(val start: Int, val end: Int) : ItemTok
        data object Space : ItemTok
    }

    private sealed interface Entry {
        data class Word(val tokIdx: Int, val start: Int, val end: Int) : Entry
        data class Meta(val start: Int, val end: Int, val ext: Extracted) : Entry
    }

    private fun isSepChar(c: Char): Boolean =
        c == '|' || c == '/' || c == '·' || c == '•' || c == '-' || c == '–' || c == '—' || c == ':' || c == ','

    private fun isWordChar(c: Char): Boolean = c.isLetterOrDigit() || c == '+' || c == '.'

    private fun foldUpper(s: String): String = buildString(s.length) {
        for (c in s) {
            append(
                when (c) {
                    'á', 'à', 'ã', 'â', 'Á', 'À', 'Ã', 'Â' -> 'A'
                    'é', 'ê', 'É', 'Ê' -> 'E'
                    'í', 'Í' -> 'I'
                    'ó', 'õ', 'ô', 'Ó', 'Õ', 'Ô' -> 'O'
                    'ú', 'ü', 'Ú', 'Ü' -> 'U'
                    'ç', 'Ç' -> 'C'
                    else -> c.uppercaseChar()
                },
            )
        }
    }

    private fun matchWords(w1Raw: String, w2Raw: String?, allowBracketL: Boolean): MatchHit? {
        val w1 = foldUpper(w1Raw.trim('.'))
        val w2 = w2Raw?.let { foldUpper(it.trim('.')) }
        if (w2 != null) {
            when (w1 to w2) {
                "ULTRA" to "HD" -> return MatchHit(MatchKind.Resolution(Res.UHD4K), 2, false)
                "FULL" to "HD" -> return MatchHit(MatchKind.Resolution(Res.FHD), 2, false)
                "DOLBY" to "VISION" -> return MatchHit(MatchKind.Dv, 2, false)
                "DUAL" to "AUDIO" -> return MatchHit(MatchKind.Dual, 2, false)
                "HDR" to "10" -> return MatchHit(MatchKind.Hdr, 2, false)
                "H" to "265" -> return MatchHit(MatchKind.Hevc, 2, false)
            }
        }
        return when (w1) {
            "4K", "UHD", "ULTRAHD", "2160P", "3840X2160" -> MatchHit(MatchKind.Resolution(Res.UHD4K), 1, false)
            "FHD", "FULLHD", "1080P" -> MatchHit(MatchKind.Resolution(Res.FHD), 1, false)
            "720P" -> MatchHit(MatchKind.Resolution(Res.HD), 1, false)
            "480P", "360P" -> MatchHit(MatchKind.Resolution(Res.SD), 1, false)
            "HD" -> MatchHit(MatchKind.Resolution(Res.HD), 1, true)
            "SD" -> MatchHit(MatchKind.Resolution(Res.SD), 1, true)
            "HDR10", "HDR10+" -> MatchHit(MatchKind.Hdr, 1, false)
            "HDR" -> MatchHit(MatchKind.Hdr, 1, true)
            "DOLBYVISION" -> MatchHit(MatchKind.Dv, 1, false)
            "DV" -> MatchHit(MatchKind.Dv, 1, true)
            "HEVC", "H265", "H.265", "X265" -> MatchHit(MatchKind.Hevc, 1, false)
            "LEGENDADO", "LEGENDADA", "LEGENDADOS", "LEGENDADAS" -> MatchHit(MatchKind.Leg, 1, true)
            "DUBLADO", "DUBLADA", "DUBLADOS", "DUBLADAS" -> MatchHit(MatchKind.Dub, 1, true)
            "LEG" -> MatchHit(MatchKind.Leg, 1, true)
            "DUB" -> MatchHit(MatchKind.Dub, 1, true)
            "DUAL" -> MatchHit(MatchKind.Dual, 1, true)
            "L" -> if (allowBracketL) MatchHit(MatchKind.Leg, 1, false) else null
            else -> null
        }
    }

    private fun tokenizeWordsOnly(s: String): List<String> {
        val out = mutableListOf<String>()
        var i = 0
        while (i < s.length) {
            val ch = s[i]
            if (isWordChar(ch)) {
                val start = i
                i++
                while (i < s.length && isWordChar(s[i])) i++
                out += s.substring(start, i)
            } else {
                i++
            }
        }
        return out
    }

    private fun parseBracketInner(inner: String): Extracted? {
        val words = tokenizeWordsOnly(inner)
        if (words.isEmpty()) return null
        val out = Extracted()
        var wi = 0
        while (wi < words.size) {
            val hit = matchWords(words[wi], words.getOrNull(wi + 1), allowBracketL = true) ?: return null
            hit.kind.apply(out)
            wi += hit.used
        }
        return out.takeIf { it.any() }
    }

    private data class MetaRange(val start: Int, val end: Int, val ext: Extracted)

    private fun tokenizeUnified(s: String): List<ItemTok> {
        val metaRanges = mutableListOf<MetaRange>()
        var i = 0
        while (i < s.length) {
            val b = s[i]
            if (b == '[' || b == '(') {
                val close = if (b == '[') ']' else ')'
                val rel = s.indexOf(close, i + 1)
                if (rel >= 0) {
                    val end = rel + 1
                    val inner = s.substring(i + 1, end - 1)
                    val ext = parseBracketInner(inner)
                    if (ext != null) {
                        metaRanges += MetaRange(i, end, ext)
                        i = end
                        continue
                    }
                }
            }
            i++
        }

        val tokens = mutableListOf<ItemTok>()
        var mi = 0
        var pos = 0
        while (pos < s.length) {
            if (mi < metaRanges.size && pos == metaRanges[mi].start) {
                val m = metaRanges[mi++]
                tokens += ItemTok.MetaBracket(m.start, m.end, m.ext)
                pos = m.end
                continue
            }
            val nextMeta = metaRanges.getOrNull(mi)?.start ?: s.length
            val ch = s[pos]
            when {
                ch.isWhitespace() -> {
                    var end = pos + 1
                    while (end < nextMeta && s[end].isWhitespace()) end++
                    tokens += ItemTok.Space
                    pos = end
                }
                isSepChar(ch) -> {
                    tokens += ItemTok.Sep(pos, pos + 1)
                    pos++
                }
                isWordChar(ch) -> {
                    val start = pos
                    pos++
                    while (pos < nextMeta && isWordChar(s[pos])) pos++
                    tokens += ItemTok.Word(start, pos)
                }
                else -> {
                    tokens += ItemTok.Sep(pos, pos + 1)
                    pos++
                }
            }
        }
        return tokens
    }

    private fun cleanTitleFromRanges(original: String, removals: List<Pair<Int, Int>>): String {
        if (removals.isEmpty()) return original.trim()
        val sorted = removals.sortedBy { it.first }
        val merged = mutableListOf<Pair<Int, Int>>()
        for ((s, e) in sorted) {
            val last = merged.lastOrNull()
            if (last != null && s <= last.second) {
                merged[merged.lastIndex] = last.first to maxOf(last.second, e)
            } else {
                merged += s to e
            }
        }
        val buf = StringBuilder(original.length)
        var pos = 0
        for ((s, e) in merged) {
            if (s > pos) buf.append(original, pos, s)
            pos = e
        }
        if (pos < original.length) buf.append(original, pos, original.length)

        var cleaned = buf.toString().trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
        val startChars = charArrayOf('|', '-', '–', '—', '·', '•', '/')
        val endChars = charArrayOf('|', '-', '–', '—', '·', '•', '/', ':')
        while (true) {
            val trimmed = cleaned.trim().trimStart(*startChars).trimEnd(*endChars).trim()
            if (trimmed == cleaned) break
            cleaned = trimmed
        }
        return cleaned.ifEmpty { original.trim() }
    }

    private data class WordMatch(
        val ws: Int,
        val we: Int,
        val kind: MatchKind,
        val amb: Boolean,
        val startByte: Int,
        val endByte: Int,
    )

    private fun parseText(s: String, inGroup: Boolean): Pair<Extracted, String> {
        val tokens = tokenizeUnified(s)
        if (tokens.isEmpty()) return Extracted() to s.trim()

        val entries = mutableListOf<Entry>()
        tokens.forEachIndexed { ti, tok ->
            when (tok) {
                is ItemTok.Word -> entries += Entry.Word(ti, tok.start, tok.end)
                is ItemTok.MetaBracket -> entries += Entry.Meta(tok.start, tok.end, tok.ext)
                is ItemTok.Sep, ItemTok.Space -> {}
            }
        }

        val wordMatches = mutableListOf<WordMatch>()
        var ei = 0
        while (ei < entries.size) {
            when (val entry = entries[ei]) {
                is Entry.Meta -> ei++
                is Entry.Word -> {
                    val w1 = s.substring(entry.start, entry.end)
                    val nextEntry = entries.getOrNull(ei + 1) as? Entry.Word
                    val w2Pair = if (nextEntry != null) {
                        val between = tokens.subList(entry.tokIdx + 1, nextEntry.tokIdx)
                        val ok = between.all { t ->
                            t is ItemTok.Space || (t is ItemTok.Sep && s.substring(t.start, t.end) == "-")
                        }
                        if (ok) s.substring(nextEntry.start, nextEntry.end) to nextEntry.end else null
                    } else {
                        null
                    }
                    val hit = matchWords(w1, w2Pair?.first, allowBracketL = false)
                    if (hit != null) {
                        val endByte = if (hit.used == 2) w2Pair!!.second else entry.end
                        wordMatches += WordMatch(ei, ei + hit.used, hit.kind, hit.ambiguous, entry.start, endByte)
                        ei += hit.used
                    } else {
                        ei++
                    }
                }
            }
        }

        val isTailEntry = BooleanArray(entries.size)
        var cursor = entries.size
        while (cursor > 0) {
            if (entries[cursor - 1] is Entry.Meta) {
                isTailEntry[cursor - 1] = true
                cursor--
                continue
            }
            val wm = wordMatches.firstOrNull { it.we == cursor }
            if (wm != null) {
                for (k in wm.ws until wm.we) isTailEntry[k] = true
                cursor = wm.ws
            } else {
                break
            }
        }

        val isPrefixEntry = BooleanArray(entries.size)
        val pipeTok = tokens.indexOfFirst { it is ItemTok.Sep && s.substring(it.start, it.end) == "|" }
        if (pipeTok >= 0) {
            val pipeStart = (tokens[pipeTok] as ItemTok.Sep).start
            val prefixCount = entries.takeWhile { e ->
                when (e) {
                    is Entry.Word -> e.tokIdx < pipeTok
                    is Entry.Meta -> e.end <= pipeStart
                }
            }.size
            if (prefixCount in 1 until entries.size) {
                var covered = 0
                while (covered < prefixCount) {
                    if (entries[covered] is Entry.Meta) {
                        covered++
                    } else {
                        val wm = wordMatches.firstOrNull { it.ws == covered && it.we <= prefixCount } ?: break
                        covered = wm.we
                    }
                }
                if (covered == prefixCount) {
                    for (k in 0 until prefixCount) isPrefixEntry[k] = true
                }
            }
        }

        val coveredEntry = BooleanArray(entries.size)
        entries.forEachIndexed { idx, e -> if (e is Entry.Meta) coveredEntry[idx] = true }
        for (wm in wordMatches) {
            if (inGroup || isTailEntry[wm.ws] || isPrefixEntry[wm.ws] || !wm.amb) {
                for (k in wm.ws until wm.we) coveredEntry[k] = true
            }
        }
        val hasRemainingTitleWord = coveredEntry.any { !it }

        val out = Extracted()
        val removals = mutableListOf<Pair<Int, Int>>()
        for (e in entries) {
            if (e is Entry.Meta) {
                out.mergeFrom(e.ext)
                removals += e.start to e.end
            }
        }

        for (wm in wordMatches) {
            val inTail = isTailEntry[wm.ws]
            val inPrefix = isPrefixEntry[wm.ws]
            if (!inGroup) {
                if (wm.amb) {
                    if (!((inTail || inPrefix) && hasRemainingTitleWord)) continue
                } else if (!(inTail || inPrefix)) {
                    if (!hasRemainingTitleWord) {
                        wm.kind.apply(out)
                        continue
                    }
                }
            }
            wm.kind.apply(out)
            if (inTail || inPrefix || (!wm.amb && hasRemainingTitleWord)) {
                removals += wm.startByte to wm.endByte
            }
        }

        val title = cleanTitleFromRanges(s, removals)
        return out to title
    }

    fun parse(name: String, group: String? = null): QualityInfo {
        val key = name to group
        cache[key]?.let { return it }

        val (nameExt, title) = parseText(name, inGroup = false)
        val groupExt = group?.let { parseText(it, inGroup = true).first } ?: Extracted()

        val res = nameExt.res ?: groupExt.res
        val dv = nameExt.dv || groupExt.dv
        val hdr = nameExt.hdr || groupExt.hdr
        val hevc = nameExt.hevc || groupExt.hevc
        val (leg, dub, dual) = if (nameExt.hasLang()) {
            Triple(nameExt.leg, nameExt.dub, nameExt.dual)
        } else {
            Triple(groupExt.leg, groupExt.dub, groupExt.dual)
        }

        val badges = mutableListOf<QualityBadge>()
        if (res != null) badges += res.badge()
        if (dv) badges += QualityBadge("DV", BadgeKind.HDR)
        if (hdr) badges += QualityBadge("HDR", BadgeKind.HDR)
        if (hevc) badges += QualityBadge("HEVC", BadgeKind.CODEC)
        if (dual) {
            badges += QualityBadge("DUAL", BadgeKind.LANG)
        } else {
            if (dub) badges += QualityBadge("DUB", BadgeKind.LANG)
            if (leg) badges += QualityBadge("LEG", BadgeKind.LANG)
        }

        return QualityInfo(title = title, badges = badges).also { cache[key] = it }
    }
}
