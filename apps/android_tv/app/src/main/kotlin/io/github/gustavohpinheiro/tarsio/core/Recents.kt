package io.github.gustavohpinheiro.tarsio.core

/** Chaves das preferências do núcleo usadas para estado leve da casca Android. */
object PrefKeys {
    const val LAST_LIVE = "last_live"
    const val RECENT_LIVE = "recent_live"
    const val LIGHT_AUTO_DONE = "light_auto_done"

    /** Preferência visual: `dark` | `light` | `auto`. SWAP(uniffi): migrar para AppSnapshot quando exposto. */
    const val THEME_PREF = "theme_pref"

    /** Idioma: `auto` | `pt-BR` | `en` | `es`. SWAP(uniffi): migrar para AppSnapshot quando exposto. */
    const val LANG_MODE = "lang_mode"

    /** Perguntar perfil ao abrir o aplicativo (`1` | `0`). */
    const val ASK_PROFILE_ON_OPEN = "ask_profile_on_open"

    /** Carimbos Unix de assistidos por perfil (`watched_at:<profileId>`). SWAP(uniffi): usar `watched_summary` quando exposto. */
    const val WATCHED_AT_PREFIX = "watched_at:"

    /** Itens com voto do perfil (`known_votes:<profileId>`). SWAP(uniffi): usar `recommendations_*` do núcleo quando exposto. */
    const val KNOWN_VOTES_PREFIX = "known_votes:"

    /** Nome da chave do TMDb no cofre (Keystore); nunca vai para o SQLite nem para o backup. */
    const val TMDB_KEY = "tmdb_api_key"
}

/** Identifica um item como `fonte|id` (formato gravado nas preferências). */
fun itemKey(sourceId: String, id: String) = "$sourceId|$id"

fun splitItemKey(key: String): Pair<String, String>? {
    val i = key.indexOf('|')
    return if (i <= 0 || i == key.lastIndex) null else key.substring(0, i) to key.substring(i + 1)
}

/** Lista de chaves (uma por linha) com [key] na frente, sem repetidos e limitada a [max]. */
fun pushRecent(current: String?, key: String, max: Int = 20): String =
    (listOf(key) + current.orEmpty().lines().filter { it.isNotBlank() && it != key })
        .take(max)
        .joinToString("\n")

fun parseRecents(text: String?): List<Pair<String, String>> =
    text.orEmpty().lines().mapNotNull { splitItemKey(it.trim()) }
