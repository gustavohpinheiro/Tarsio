// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

/** Situação da sessão de transmissão com o aparelho Chromecast. */
enum class CastSession(val wire: String) {
    NONE("none"),
    CONNECTING("connecting"),
    CONNECTED("connected"),
}

/**
 * Retrato do que a página precisa saber (vai como JSON em `window.TarsioCast.state()` e nos avisos
 * `window.__tnCast.onState`). Nunca carrega URL de stream.
 */
data class CastInfo(
    /** Play Services com o framework de transmissão pronto neste aparelho. */
    val available: Boolean = false,
    /** Há ao menos um aparelho de transmissão na rede. */
    val devices: Boolean = false,
    val session: CastSession = CastSession.NONE,
    val deviceName: String = "",
    /** Id do item em transmissão (vazio = nada sendo transmitido). */
    val castingId: String = "",
    /** Último motivo de parada/recusa para a página avisar: `access`, `error`, `ended` ou vazio. */
    val notice: String = "",
)

/** Resultado do pedido de transmitir um item. */
enum class CastResult(val wire: String) {
    /** Pedido aceito (o resultado do carregamento chega pelo estado). */
    OK("ok"),

    /** O núcleo não autoriza o item (categoria bloqueada, perfil infantil, sessão travada, item inexistente). */
    DENIED("denied"),

    /** Nenhuma sessão com um aparelho: a página abre a escolha de aparelho e repete o pedido. */
    NO_SESSION("nosession"),

    /** Sem Play Services, sem suporte de transmissão neste aparelho ou mídia incompatível (MPEG-TS cru / cabeçalhos). */
    UNAVAILABLE("unavailable"),
    ERROR("error"),
}

/**
 * Pedido da página para transmitir. O URL do stream NÃO vem daqui: a transmissão usa o do núcleo; [pageUrl] é só uma
 * variante que [CastPlan.pickUrl] valida por pertinência exata à lista devolvida pelo núcleo.
 */
class CastRequest(
    val itemId: String,
    val startMs: Long,
    val title: String,
    val image: String,
    val pageUrl: String,
) {
    override fun toString(): String = "CastRequest(***)"
}

/**
 * Fronteira da transmissão para Chromecast (Media3 Cast + Play Services Cast). A implementação é
 * [CastController]; [UnavailableCastGateway] serve no flavor `foss` e onde não há suporte.
 */
interface CastGateway {
    /** O framework de transmissão está pronto (Play Services presentes e iniciados)? Nunca lança. */
    val available: Boolean

    /** Estado atual (a primeira chamada inicia o framework, sem bloquear). */
    fun state(): CastInfo

    /** Abre a escolha de aparelho do sistema. `false` se não há como abrir. */
    fun startSession(): Boolean

    /** Autoriza pelo núcleo, para o player local e transmite o item. */
    fun cast(request: CastRequest): CastResult

    /** Para a transmissão e encerra a sessão (o Chromecast solta o stream). */
    fun stop()

    /**
     * Vai tocar vídeo no aparelho: se há sessão Cast conectada ou em curso, encerra-a e chama [onSettled] quando
     * a sessão terminar (ou expirar o prazo curto), evitando duas conexões simultâneas ao provedor.
     */
    fun stopForLocalPlayer(onSettled: () -> Unit = {})

    /** Reconfere o acesso do item em transmissão agora (troca de perfil, trava). */
    fun revalidate()

    /** Solta tudo (a tela foi destruída). */
    fun release()
}

object UnavailableCastGateway : CastGateway {
    override val available: Boolean = false
    override fun state(): CastInfo = CastInfo()
    override fun startSession(): Boolean = false
    override fun cast(request: CastRequest): CastResult = CastResult.UNAVAILABLE
    override fun stop() {}
    override fun stopForLocalPlayer(onSettled: () -> Unit) { onSettled() }
    override fun revalidate() {}
    override fun release() {}
}
