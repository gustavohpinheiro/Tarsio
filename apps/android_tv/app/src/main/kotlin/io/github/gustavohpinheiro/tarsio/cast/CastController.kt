// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Lógica da transmissão para Chromecast, sem tocar em classes do Android (o Play Services fica atrás de [CastBackend]).
 *
 *  - **Preguiçoso e tolerante**: o framework só é iniciado na primeira consulta de estado (assincronamente) e, sem
 *    Play Services (ou se a inicialização falhar de qualquer jeito), fica `available = false` e vira não-faz-nada.
 *  - **Sessão retomada é encerrada**: se o processo morreu durante uma transmissão e o framework retomar uma sessão com
 *    mídia no `init()`, ela é encerrada para não ficar sem controle de acesso nem duplicar conexões ao provedor.
 *  - **O núcleo autoriza**: antes de entregar qualquer URL ao receptor, `playback_request` + `confirm_playback` com o
 *    ticket. Itens que exigem cabeçalhos próprios ou canais MPEG-TS cru sem variante HLS retornam `UNAVAILABLE` sem parar
 *    o player local. Variantes da página só valem se estiverem na lista exata devolvida pelo núcleo.
 *  - **Uma conexão só**: o player local para ANTES de o Chromecast receber o URL; abrir vídeo local depois encerra
 *    qualquer sessão Cast conectada ([stopForLocalPlayer]) e aguarda um prazo curto por `onSessionEnded`.
 *  - **Acesso muda, transmissão cai**: ouvinte de acesso do núcleo + revalidação; se a geração subiu mas o item segue
 *    autorizado pelo núcleo, o ticket é renovado em silêncio; se negado, encerra na hora.
 */
class CastController(
    private val core: CastCore,
    private val backend: CastBackend,
    /** Para o vídeo local (thread principal). Se lançar, a transmissão não começa. */
    private val stopLocalPlayer: () -> Unit,
    /** Entrega o novo estado à página (chamado na thread principal). */
    private val publish: (CastInfo) -> Unit,
    /** Executa na thread principal (direto, se já estiver nela). */
    private val onMain: (() -> Unit) -> Unit,
    private val postDelayed: (Long, Runnable) -> Unit = { _, _ -> },
    private val removeCallbacks: (Runnable) -> Unit = {},
    /** Diagnóstico sem dados sensíveis (só nomes de classe de erro). */
    private val log: (String) -> Unit = {},
    private val loadWaitMs: Long = LOAD_WAIT_MS,
    private val endWaitMs: Long = END_WAIT_MS,
) : CastGateway, CastBackend.Listener {

    private class Active(val id: String, val ticket: Long)

    @Volatile private var ready = false
    @Volatile private var info = CastInfo()
    private val started = AtomicBoolean(false)

    // as abaixo só mudam na thread principal
    private var active: Active? = null
    private var notice = ""
    private var released = false
    private var pendingLocalCallbacks = mutableListOf<() -> Unit>()
    private val localEndTimeout = Runnable { flushLocalCallbacks() }

    private val check = Runnable { checkNow() }

    override val available: Boolean get() = ready

    override fun state(): CastInfo {
        start()
        return info.copy(notice = "")
    }

    private fun start() {
        if (started.compareAndSet(false, true)) onMain { init() }
    }

    private fun init() {
        if (released) return
        guard("ouvinte") { backend.setListener(this) }
        val syncReady = try {
            backend.init()
        } catch (t: Throwable) {
            if (t is OutOfMemoryError) throw t
            // sem Play Services / framework (ou aparelho que o recusa): segue sem transmissão, sem derrubar o app
            log("cast: indisponível (${t.javaClass.simpleName})")
            false
        }
        if (syncReady) onReady(true) else refresh()
    }

    override fun onReady(ok: Boolean) = onMain {
        if (released) return@onMain
        ready = ok
        if (ok && guard("sessão") { backend.session() } != CastSession.NONE && guard("mídia") { backend.hasMedia() } == true) {
            // sessão retomada após morte do processo/reabertura ficaria sem controle de acesso e duplicaria conexão
            guard("parar") { backend.stopMedia() }
            guard("encerrar") { backend.endSession() }
        }
        refresh()
    }

    override fun startSession(): Boolean {
        start()
        if (!ready) return false
        onMain { if (!released) guard("rotas") { backend.openRoutes() } }
        return true
    }

    override fun cast(request: CastRequest): CastResult {
        start()
        if (!ready) return CastResult.UNAVAILABLE
        val id = CastPlan.cleanId(request.itemId) ?: return CastResult.DENIED
        // 1) o núcleo autoriza (mesmo caminho do player local)
        val grant = try { core.playback(id) } catch (_: Exception) { null }
        if (grant == null || !allowed(id, grant.ticket)) {
            onMain { if (active?.id == id) end("access") }
            return CastResult.DENIED
        }
        // 2) receptor padrão não envia cabeçalhos próprios nem toca MPEG-TS cru; não para o player local nesses casos
        if (grant.headersRequired) return CastResult.UNAVAILABLE
        val url = CastPlan.pickUrl(grant.url, grant.allowedUrls, request.pageUrl, grant.live)
        val mime = CastPlan.mimeFor(url, grant.live)
        if (grant.live && mime == "video/mp2t") return CastResult.UNAVAILABLE
        // 3) precisa de uma sessão com um aparelho
        if (info.session != CastSession.CONNECTED) return CastResult.NO_SESSION
        val media = CastMedia(
            url = url,
            mime = mime,
            title = CastPlan.cleanTitle(grant.title).ifEmpty { CastPlan.cleanTitle(request.title) },
            image = CastPlan.cleanImage(request.image),
            startMs = if (grant.live) 0L else CastPlan.cleanStart(request.startMs),
            live = grant.live,
        )
        // O carregamento roda na thread principal; se o prazo expirar, marcamos desistido para não parar o player local depois.
        val cancelled = AtomicBoolean(false)
        var result = CastResult.ERROR
        val done = CountDownLatch(1)
        onMain {
            try {
                if (!cancelled.get()) result = loadOnMain(id, grant.ticket, media, cancelled)
            } finally {
                done.countDown()
            }
        }
        val settled = try {
            done.count == 0L || done.await(loadWaitMs, TimeUnit.MILLISECONDS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            false
        }
        if (!settled) {
            cancelled.set(true)
            return CastResult.ERROR
        }
        return result
    }

    private fun allowed(id: String, ticket: Long): Boolean = try { core.confirm(id, ticket) } catch (_: Exception) { false }

    private fun castable(grant: CastGrant): Boolean {
        if (grant.headersRequired) return false
        val url = CastPlan.pickUrl(grant.url, grant.allowedUrls, "", grant.live)
        return !(grant.live && CastPlan.mimeFor(url, true) == "video/mp2t")
    }

    private fun loadOnMain(id: String, ticket: Long, media: CastMedia, cancelled: AtomicBoolean): CastResult {
        if (cancelled.get() || released || !ready) return CastResult.ERROR
        // última conferência, já na thread que entrega o URL ao receptor
        if (!allowed(id, ticket)) {
            if (active?.id == id) end("access")
            return CastResult.DENIED
        }
        if (guard("sessão") { backend.session() } != CastSession.CONNECTED) return CastResult.NO_SESSION
        // o vídeo local para ANTES de o Chromecast conectar ao provedor
        try {
            stopLocalPlayer()
        } catch (e: Exception) {
            log("cast: player local não parou (${e.javaClass.simpleName})")
            return CastResult.ERROR
        }
        if (cancelled.get() || released || !ready) return CastResult.ERROR
        val ok = guard("carregar") { backend.load(media) } == true
        if (!ok) {
            active = null
            removeCallbacks(check)
            notice = "error"
            refresh()
            return CastResult.ERROR
        }
        active = Active(id, ticket)
        notice = ""
        removeCallbacks(check)
        postDelayed(CHECK_MS, check)
        refresh()
        return CastResult.OK
    }

    override fun stop() {
        if (!ready) return
        onMain { if (!released && (active != null || info.session != CastSession.NONE)) end("") }
    }

    override fun stopForLocalPlayer(onSettled: () -> Unit) {
        if (!ready) {
            onSettled()
            return
        }
        onMain {
            if (released) {
                onSettled()
                return@onMain
            }
            val currentSession = guard("sessão") { backend.session() } ?: CastSession.NONE
            if (active == null && currentSession == CastSession.NONE && info.session == CastSession.NONE) {
                onSettled()
                return@onMain
            }
            end("")
            val after = guard("sessão") { backend.session() } ?: CastSession.NONE
            if (after == CastSession.NONE) {
                onSettled()
            } else {
                pendingLocalCallbacks += onSettled
                removeCallbacks(localEndTimeout)
                postDelayed(endWaitMs, localEndTimeout)
            }
        }
    }

    private fun flushLocalCallbacks() {
        removeCallbacks(localEndTimeout)
        if (pendingLocalCallbacks.isEmpty()) return
        val list = pendingLocalCallbacks.toList()
        pendingLocalCallbacks.clear()
        for (cb in list) cb()
    }

    override fun revalidate() {
        if (!ready) return
        onMain { checkNow(reschedule = false) }
    }

    private fun checkNow(reschedule: Boolean = true) {
        val a = active ?: return
        if (released) return
        val stillValid = if (allowed(a.id, a.ticket)) {
            true
        } else {
            // Se a geração de acesso subiu (ex.: destravou PIN ou trocou para perfil onde o item segue liberado),
            // renova o ticket em silêncio em vez de derrubar a transmissão.
            val fresh = try { core.playback(a.id) } catch (_: Exception) { null }
            if (fresh != null && castable(fresh) && allowed(a.id, fresh.ticket)) {
                active = Active(a.id, fresh.ticket)
                true
            } else {
                false
            }
        }
        if (!stillValid) {
            end("access")
        } else if (reschedule) {
            removeCallbacks(check)
            postDelayed(CHECK_MS, check)
        }
    }

    /** Encerra a transmissão e a sessão: o Chromecast solta o stream. */
    private fun end(reason: String) {
        active = null
        removeCallbacks(check)
        guard("parar") { backend.stopMedia() }
        guard("encerrar") { backend.endSession() }
        notice = reason
        refresh()
    }

    private fun refresh() {
        val on = ready
        val session = if (on) guard("sessão") { backend.session() } ?: CastSession.NONE else CastSession.NONE
        if (session == CastSession.NONE) flushLocalCallbacks()
        if (active != null && session != CastSession.CONNECTED) {
            // a sessão caiu (aparelho desligado, rede): não há mais o que transmitir
            active = null
            removeCallbacks(check)
            if (notice.isEmpty()) notice = "ended"
        }
        val next = CastInfo(
            available = on,
            devices = on && guard("aparelhos") { backend.hasDevices() } == true,
            session = session,
            deviceName = if (session == CastSession.CONNECTED) guard("nome") { backend.deviceName() } ?: "" else "",
            castingId = active?.id ?: "",
            notice = notice,
        )
        notice = "" // o aviso vale uma vez só
        if (next != info) {
            info = next
            publish(next)
        }
    }

    override fun onChanged() = onMain { if (!released) refresh() }

    override fun onError() = onMain {
        if (released || active == null) return@onMain
        active = null
        removeCallbacks(check)
        guard("parar") { backend.stopMedia() }
        notice = "error"
        refresh()
    }

    override fun onEnded() = onMain {
        if (released || active == null) return@onMain
        active = null
        removeCallbacks(check)
        refresh()
    }

    override fun release() {
        released = true
        removeCallbacks(check)
        flushLocalCallbacks()
        if (!ready) {
            guard("soltar") { backend.setListener(null) }
            guard("soltar") { backend.release() }
            return
        }
        if (active != null || info.session != CastSession.NONE) {
            guard("parar") { backend.stopMedia() }
            guard("encerrar") { backend.endSession() }
        }
        active = null
        guard("soltar") { backend.setListener(null) }
        guard("soltar") { backend.release() }
        ready = false
    }

    /** Qualquer falha do Play Services vira "não deu", nunca uma exceção para a página ou a Activity. */
    private inline fun <T> guard(what: String, block: () -> T): T? = try {
        block()
    } catch (t: Throwable) {
        if (t is OutOfMemoryError) throw t
        log("cast: falha em $what (${t.javaClass.simpleName})")
        null
    }

    companion object {
        /** Intervalo da conferência de acesso durante a transmissão (retaguarda; o ouvinte de acesso age na hora). */
        const val CHECK_MS = 2_000L
        /** Espera máxima pela thread principal ao carregar a mídia na chamada síncrona da ponte. */
        private const val LOAD_WAIT_MS = 5_000L
        /** Prazo curto para aguardar `onSessionEnded` ao abrir vídeo local (evita 2 conexões ao provedor). */
        private const val END_WAIT_MS = 400L
    }
}
