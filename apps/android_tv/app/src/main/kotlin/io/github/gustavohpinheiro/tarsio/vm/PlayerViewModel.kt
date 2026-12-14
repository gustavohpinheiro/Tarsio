package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.ChannelEntry
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.itemKey
import io.github.gustavohpinheiro.tarsio.core.pushRecent
import io.github.gustavohpinheiro.tarsio.player.PlayerFault
import io.github.gustavohpinheiro.tarsio.player.reconnectDelayMs
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.NowNext
import uniffi.iptv_ffi.PlaybackInfo
import uniffi.iptv_ffi.ProgrammeItem

/** Porta para o reprodutor (Media3 no app; substituto nos testes). */
interface PlayerPort {
    fun play(info: PlaybackInfo)
    fun stop()
    fun togglePause()
    fun seekBy(deltaMs: Long)
    fun seekTo(positionMs: Long)
    fun positionMs(): Long
    fun durationMs(): Long
}

/** O que fazer ao abrir um filme/episódio que tem posição salva. */
enum class ResumeChoice {
    /** Pergunta: "Continuar de mm:ss" ou "Do início". */
    Ask,

    /** Retoma direto (ex.: "Continuar assistindo"). */
    Resume,

    /** Começa do zero. */
    Restart,
}

data class PlayerUiState(
    val item: MediaItem? = null,
    val info: PlaybackInfo? = null,
    val osdVisible: Boolean = false,
    val optionsOpen: Boolean = false,
    val jumpSeconds: Int = 10,
    /** Dígitos digitados do número de canal (vazio = sem entrada). */
    val entryText: String = "",
    val message: String? = null,
    val nowNext: NowNext? = null,
    val loading: Boolean = false,
    val queueSize: Int = 0,
    /** Reproduzindo um programa passado (catch-up), não o ao vivo. */
    val catchup: Boolean = false,
    /** Aguardando a escolha "Continuar de mm:ss" / "Do início". */
    val resumePrompt: PlaybackInfo? = null,
    /** Tentativa de reconexão em andamento (1..[PlayerViewModel.MAX_RETRIES]); 0 = nenhuma. */
    val reconnecting: Int = 0,
    /** Falha definitiva (depois das tentativas) para mostrar ao usuário. */
    val fault: PlayerFault? = null,
    /** Próximo episódio oferecido quando o atual passou de 95%. */
    val nextEpisode: MediaItem? = null,
) {
    val isLive: Boolean get() = item?.kind == MediaKind.LIVE && !catchup
}

/**
 * Lógica do player em tela cheia: fila de canais/episódios, CH±, canal anterior, entrada por
 * dígitos, OSD, retomar, reconexão automática e gravação do progresso. É independente de
 * Media3 (usa [PlayerPort]).
 */
class PlayerViewModel(
    private val core: TvCore,
    private val port: PlayerPort,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val clockMs: () -> Long = System::currentTimeMillis,
) : ViewModel() {

    private val _state = MutableStateFlow(PlayerUiState())
    val state: StateFlow<PlayerUiState> get() = _state

    private var seekJob: Job? = null
    private var seekTarget: Long? = null
    private var seekRepeats = 0
    private var queue: List<MediaItem> = emptyList()
    private var index = 0
    private var previous: MediaItem? = null
    private val entry = ChannelEntry()
    private var catchupProgramme: ProgrammeItem? = null
    private var retryAttempt = 0
    private var retryJob: Job? = null
    private var playingSince = 0L
    private var watchedEpisodes: Set<String> = emptySet()

    /** Próximo episódio da fila que ainda não foi assistido (pula os já assistidos). */
    private fun nextUnwatchedIndex(): Int? =
        (index + 1 until queue.size).firstOrNull { queue[it].id !in watchedEpisodes }

    /** Abre [item] com a [queue] de onde ele veio (CH± e próximo episódio). */
    fun open(item: MediaItem, queue: List<MediaItem> = listOf(item), resume: ResumeChoice = ResumeChoice.Ask) {
        this.queue = queue.ifEmpty { listOf(item) }
        index = this.queue.indexOfFirst { it.id == item.id }.coerceAtLeast(0)
        _state.update { it.copy(queueSize = this.queue.size, message = null) }
        if (item.kind == MediaKind.EPISODE) {
            viewModelScope.launch {
                watchedEpisodes = withContext(io) { runCatching { core.watchedIds(MediaKind.EPISODE) }.getOrDefault(emptySet()) }
            }
        }
        start(item, resumeCatchup = null, resume = resume)
    }

    private fun start(item: MediaItem, resumeCatchup: ProgrammeItem?, resume: ResumeChoice = ResumeChoice.Ask) {
        saveProgress()
        retryJob?.cancel()
        retryAttempt = 0
        playingSince = 0
        catchupProgramme = resumeCatchup
        _state.value.item?.takeIf { it.kind == MediaKind.LIVE && it.id != item.id }?.let { previous = it }
        _state.update {
            it.copy(
                item = item, loading = true, message = null, catchup = resumeCatchup != null,
                resumePrompt = null, reconnecting = 0, fault = null, nextEpisode = null,
            )
        }
        viewModelScope.launch {
            val result = withContext(io) {
                runCatching {
                    val info = if (resumeCatchup != null) {
                        core.catchupUrl(item.sourceId, item.id, resumeCatchup.start, resumeCatchup.stop)
                    } else {
                        core.playbackRequest(item.kind, item.sourceId, item.id)
                    }
                    val nn = if (item.kind == MediaKind.LIVE) core.nowNext(listOf(item.id)).firstOrNull() else null
                    if (item.kind == MediaKind.LIVE && resumeCatchup == null) rememberLive(item)
                    info to nn
                }
            }
            result.onSuccess { (info, nn) ->
                val ask = resume == ResumeChoice.Ask && info.resumeSecs >= MIN_PROMPT_SECS && !info.isLive
                when {
                    ask -> _state.update { it.copy(info = info, nowNext = nn, loading = false, resumePrompt = info) }
                    resume == ResumeChoice.Restart -> begin(info.copy(resumeSecs = 0), nn)
                    else -> begin(info, nn)
                }
            }.onFailure { e ->
                _state.update { it.copy(loading = false, message = e.message ?: "erro") }
            }
        }
    }

    private fun begin(info: PlaybackInfo, nn: NowNext?) {
        port.play(info)
        _state.update { it.copy(info = info, nowNext = nn, loading = false, osdVisible = true, resumePrompt = null) }
    }

    /** Resposta do aviso "Continuar de mm:ss" (`fromStart = false`) ou "Do início". */
    fun chooseResume(fromStart: Boolean) {
        val info = _state.value.resumePrompt ?: return
        begin(if (fromStart) info.copy(resumeSecs = 0) else info, _state.value.nowNext)
    }

    /** Guarda o canal como último visto e na lista de recentes (não bloqueia a UI). */
    private fun rememberLive(item: MediaItem) {
        val key = itemKey(item.sourceId, item.id)
        core.prefSet(PrefKeys.LAST_LIVE, key)
        core.prefSet(PrefKeys.RECENT_LIVE, pushRecent(core.prefGet(PrefKeys.RECENT_LIVE), key))
    }

    /** Programa passado do canal atual (guia): reproduz via catch-up. */
    fun playCatchup(programme: ProgrammeItem) {
        val item = _state.value.item ?: return
        start(item, programme)
    }

    // ---------------------------------------------------------------- zapping

    fun next() = step(+1)

    fun previous() = step(-1)

    private fun step(delta: Int) {
        if (queue.size <= 1) return
        index = Math.floorMod(index + delta, queue.size)
        start(queue[index], null)
    }

    /** Volta ao canal visto antes do atual (tecla "último canal"). */
    fun lastChannel() {
        val p = previous ?: return
        index = queue.indexOfFirst { it.id == p.id }.let { if (it >= 0) it else index }
        start(p, null)
    }

    // ---------------------------------------------------- entrada por dígitos

    fun onDigit(d: Int) {
        entry.push(d, clockMs())
        _state.update { it.copy(entryText = entry.text, osdVisible = true) }
    }

    /** Chamado periodicamente: confirma a entrada quando o tempo acaba. */
    fun tick() {
        if (entry.expired(clockMs())) commitEntry()
    }

    fun commitEntry() {
        val number = entry.take() ?: return
        _state.update { it.copy(entryText = "") }
        viewModelScope.launch {
            val ch = withContext(io) { runCatching { core.channelByNumber(number) }.getOrNull() }
            if (ch == null) {
                _state.update { it.copy(message = "#$number") }
            } else {
                val i = queue.indexOfFirst { it.id == ch.id }
                if (i >= 0) {
                    index = i
                } else {
                    queue = listOf(ch)
                    index = 0
                }
                start(ch, null)
            }
        }
    }

    fun cancelEntry() {
        entry.cancel()
        _state.update { it.copy(entryText = "") }
    }

    // ----------------------------------------------------------- OSD e controles

    fun showOsd() = _state.update { it.copy(osdVisible = true) }

    fun toggleOsd() = _state.update { it.copy(osdVisible = !it.osdVisible, optionsOpen = false) }

    fun hideOsd() = _state.update { it.copy(osdVisible = false, optionsOpen = false) }

    fun setJumpSeconds(seconds: Int) { _state.update { it.copy(jumpSeconds = seconds) } }

    fun toggleOptions() = _state.update { it.copy(optionsOpen = !it.optionsOpen, osdVisible = true) }

    fun closeOptions() = _state.update { it.copy(optionsOpen = false) }

    fun dismissMessage() = _state.update { it.copy(message = null) }

    fun togglePause() {
        port.togglePause()
        // pausar também grava a posição (se o app morrer parado, nada se perde)
        saveProgress()
    }

    /** Avança/retrocede (só em conteúdo sob demanda). */
    fun seek(deltaMs: Long) {
        if (!_state.value.isLive) port.seekBy(deltaMs)
    }

    /** Acumula repetições e executa uma única busca após o fim da sequência. */
    fun acceleratedSeek(direction: Int) {
        if (_state.value.isLive) return
        val duration = port.durationMs().takeIf { it > 0 } ?: Long.MAX_VALUE
        val step = core.seekStepMs(seekRepeats++)
        seekTarget = ((seekTarget ?: port.positionMs()) + direction * step.toLong()).coerceIn(0, duration)
        seekJob?.cancel()
        seekJob = viewModelScope.launch {
            delay(500)
            seekTarget?.let(port::seekTo)
            seekTarget = null
            seekRepeats = 0
        }
    }

    /** Vai para uma posição absoluta (clique na barra de progresso). */
    fun seekTo(positionMs: Long) {
        if (!_state.value.isLive) port.seekTo(positionMs.coerceAtLeast(0))
    }

    fun toggleFavorite() {
        val item = _state.value.item ?: return
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(item, !item.favorite) } }
            _state.update { it.copy(item = item.copy(favorite = !item.favorite)) }
        }
    }

    /** O vídeo terminou: marca como concluído e, em séries, passa ao próximo episódio da fila. */
    fun onEnded() {
        val item = _state.value.item ?: return
        if (item.kind == MediaKind.EPISODE || item.kind == MediaKind.MOVIE) {
            val dur = port.durationMs().takeIf { it > 0 }?.div(1000)
            if (dur != null) writeProgress(item, dur, dur, blocking = false)
        }
        if (item.kind == MediaKind.EPISODE) {
            nextUnwatchedIndex()?.let { index = it; start(queue[it], null) }
        }
    }

    /** Toca já o episódio oferecido (botão "Próximo episódio"). */
    fun playNextEpisode() {
        val next = nextUnwatchedIndex() ?: return
        saveProgress()
        index = next
        start(queue[index], null)
    }

    // ------------------------------------------------- progresso e reconexão

    private fun writeProgress(item: MediaItem, pos: Long, dur: Long?, blocking: Boolean) {
        if (blocking) {
            // gravação curta (SQLite local) feita na hora, para valer mesmo se o app for encerrado
            runCatching { core.saveProgress(item.kind, item.sourceId, item.id, pos, dur) }
        } else {
            viewModelScope.launch {
                withContext(io) { runCatching { core.saveProgress(item.kind, item.sourceId, item.id, pos, dur) } }
            }
        }
    }

    /**
     * Grava a posição de filmes/episódios. Chamado a cada 5 s, ao pausar, ao sair, em erros e
     * quando a tela para (`blocking = true` espera terminar, para o caso de o app ser encerrado).
     */
    fun saveProgress(blocking: Boolean = false) {
        val item = _state.value.item ?: return
        if (item.kind != MediaKind.MOVIE && item.kind != MediaKind.EPISODE) return
        if (_state.value.resumePrompt != null) return // ainda não começou: não sobrescreve a posição salva
        val pos = port.positionMs() / 1000
        val dur = port.durationMs().takeIf { it > 0 }?.div(1000)
        if (pos <= 0) return
        writeProgress(item, pos, dur, blocking)
        // passou de 95%: oferece o próximo episódio
        val nextIdx = nextUnwatchedIndex()
        if (item.kind == MediaKind.EPISODE && dur != null && pos * 100 >= dur * 95 && nextIdx != null) {
            val next = queue[nextIdx]
            if (_state.value.nextEpisode?.id != next.id) _state.update { it.copy(nextEpisode = next) }
        }
    }

    /** O reprodutor começou a tocar (zera o contador de falhas depois de um tempo estável). */
    fun onPlaying() {
        if (playingSince == 0L) playingSince = clockMs()
        if (_state.value.reconnecting != 0 || _state.value.fault != null) {
            _state.update { it.copy(reconnecting = 0, fault = null) }
        }
    }

    /**
     * Falha do reprodutor: grava a posição e, se for falha de rede, tenta de novo (até
     * [MAX_RETRIES] vezes, com espera crescente) retomando de onde parou.
     */
    fun onFault(fault: PlayerFault) {
        val item = _state.value.item ?: return
        if (_state.value.resumePrompt != null) return
        val resumeAt = if (item.kind == MediaKind.LIVE || _state.value.catchup) 0L else port.positionMs() / 1000
        saveProgress()
        if (playingSince != 0L && clockMs() - playingSince >= STABLE_MS) retryAttempt = 0
        playingSince = 0
        if (fault.retryable && retryAttempt < MAX_RETRIES) {
            retryAttempt += 1
            val attempt = retryAttempt
            _state.update { it.copy(reconnecting = attempt, fault = null) }
            retryJob?.cancel()
            retryJob = viewModelScope.launch {
                delay(reconnectDelayMs(attempt))
                reconnect(item, resumeAt)
            }
        } else {
            _state.update { it.copy(reconnecting = 0, fault = fault, loading = false) }
        }
    }

    private suspend fun reconnect(item: MediaItem, resumeAt: Long) {
        val prog = catchupProgramme
        val info = withContext(io) {
            runCatching {
                if (prog != null) {
                    core.catchupUrl(item.sourceId, item.id, prog.start, prog.stop)
                } else {
                    core.playbackRequest(item.kind, item.sourceId, item.id)
                }
            }
        }.getOrNull()
        if (info == null) {
            onFault(PlayerFault.Network)
            return
        }
        val ready = info.copy(resumeSecs = resumeAt)
        port.play(ready)
        _state.update { it.copy(info = ready) }
    }

    /** "Tentar de novo" na tela de erro: recomeça o ciclo de tentativas do ponto salvo. */
    fun retry() {
        val item = _state.value.item ?: return
        val resumeAt = if (item.kind == MediaKind.LIVE) 0L else port.positionMs() / 1000
        retryAttempt = 0
        retryJob?.cancel()
        _state.update { it.copy(fault = null, message = null, reconnecting = 1, loading = false) }
        retryJob = viewModelScope.launch { reconnect(item, resumeAt) }
    }

    /** Fecha o player: grava o progresso e para a reprodução. */
    fun close() {
        retryJob?.cancel()
        seekJob?.cancel()
        seekTarget = null
        seekRepeats = 0
        saveProgress(blocking = true)
        port.stop()
        _state.value = PlayerUiState()
        queue = emptyList()
        retryAttempt = 0
    }

    companion object {
        const val MAX_RETRIES = 3

        /** Só pergunta "Continuar de…" se há pelo menos isto assistido. */
        const val MIN_PROMPT_SECS = 10L

        /** Reprodução estável por este tempo zera o contador de falhas. */
        const val STABLE_MS = 15_000L

        /** Intervalo de gravação periódica da posição. */
        const val SAVE_EVERY_MS = 5_000L
    }
}
