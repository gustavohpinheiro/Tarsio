// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

const val URL_MASK = "***"

private val USERINFO = Regex("^([a-z][a-z0-9+.-]*://[^/?#@]*?):[^/?#@]*@", RegexOption.IGNORE_CASE)
private val QUERY_SECRET = Regex("([?&;](?:password|passwd|pass|pwd|token|secret|apikey|api_key|key)=)[^&#]*", RegexOption.IGNORE_CASE)
private val XTREAM_PATH = Regex("(/(?:live|movie|series|timeshift)/[^/?#]+/)[^/?#]+(?=/)", RegexOption.IGNORE_CASE)

/**
 * URL para mostrar no formulário: senha/token em `password=`/`pass=`..., `usuario:senha@` e o trecho de
 * senha do caminho Xtream viram `***`. Sem segredo, o texto não muda.
 */
fun maskUrl(url: String): String =
    url.replace(USERINFO) { "${it.groupValues[1]}:$URL_MASK@" }
        .replace(QUERY_SECRET) { "${it.groupValues[1]}$URL_MASK" }
        .replace(XTREAM_PATH) { "${it.groupValues[1]}$URL_MASK" }

/**
 * URL a gravar depois da edição: texto igual ao mostrado = nada mudou (vale a guardada, com segredos);
 * texto com `***` mas diferente do mostrado = parcial, recusado (`null`); senão o digitado.
 */
fun resolveEditedUrl(original: String, typed: String): String? {
    val t = typed.trim()
    if (t == maskUrl(original)) return original
    if (t.contains(URL_MASK)) return null
    return t
}

/** Mudou o usuário de uma conta Xtream: a senha guardada era da conta anterior e precisa ser digitada. */
fun passwordRequired(oldUser: String?, newUser: String?, typedPassword: String?): Boolean =
    newUser != null && newUser.trim() != oldUser.orEmpty() && typedPassword.isNullOrBlank()
