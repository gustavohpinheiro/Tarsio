package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.ChannelEntry
import io.github.gustavohpinheiro.tarsio.core.TvCore
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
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
    fun positionMs(): Long
    fun durationMs(): Long
}

data class PlayerUiState(
    val item: MediaItem? = null,
    val info: PlaybackInfo? = null,
    val osdVisible: Boolean = false,
    val optionsOpen: Boolean = false,
    /** Dígitos digitados do número de canal (vazio = sem entrada). */
    val entryText: String = "",
    val message: String? = null,
    val nowNext: NowNext? = null,
    val loading: Boolean = false,
    val queueSize: Int = 0,
    /** Reproduzindo um programa passado (catch-up), não o ao vivo. */
    val catchup: Boolean = false,
) {
    val isLive: Boolean get() = item?.kind == MediaKind.LIVE && !catchup
}

/**
 * Lógica do player em tela cheia: fila de canais/episódios, CH±, canal anterior, entrada por
 * dígitos, OSD, retomar e gravar progresso. É independente de Media3 (usa [PlayerPort]).
 */
class PlayerViewModel(
    private val core: TvCore,
    private val port: PlayerPort,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val clockMs: () -> Long = System::currentTimeMillis,
) : ViewModel() {

    private val _state = MutableStateFlow(PlayerUiState())
    val state: StateFlow<PlayerUiState> get() = _state

    private var queue: List<MediaItem> = emptyList()
    private var index = 0
    private var previous: MediaItem? = null
    private val entry = ChannelEntry()

    /** Abre [item] com a [queue] de onde ele veio (CH± e próximo episódio). */
    fun open(item: MediaItem, queue: List<MediaItem> = listOf(item)) {
        this.queue = queue.ifEmpty { listOf(item) }
        index = this.queue.indexOfFirst { it.id == item.id }.coerceAtLeast(0)
        _state.update { it.copy(queueSize = this.queue.size, message = null) }
        start(item, resumeCatchup = null)
    }

    private fun start(item: MediaItem, resumeCatchup: ProgrammeItem?) {
        saveProgress()
        _state.value.item?.takeIf { it.kind == MediaKind.LIVE && it.id != item.id }?.let { previous = it }
        _state.update { it.copy(item = item, loading = true, message = null, catchup = resumeCatchup != null) }
        viewModelScope.launch {
            val result = withContext(io) {
                runCatching {
                    val info = if (resumeCatchup != null) {
                        core.catchupUrl(item.sourceId, item.id, resumeCatchup.start, resumeCatchup.stop)
                    } else {
                        core.playbackRequest(item.kind, item.sourceId, item.id)
                    }
                    val nn = if (item.kind == MediaKind.LIVE) core.nowNext(listOf(item.id)).firstOrNull() else null
                    info to nn
                }
            }
            result.onSuccess { (info, nn) ->
                port.play(info)
                _state.update { it.copy(info = info, nowNext = nn, loading = false, osdVisible = true) }
            }.onFailure { e ->
                _state.update { it.copy(loading = false, message = e.message ?: "erro") }
            }
        }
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

    fun hideOsd() = _state.update { it.copy(osdVisible = false, optionsOpen = false) }

    fun toggleOptions() = _state.update { it.copy(optionsOpen = !it.optionsOpen, osdVisible = true) }

    fun closeOptions() = _state.update { it.copy(optionsOpen = false) }

    fun dismissMessage() = _state.update { it.copy(message = null) }

    fun togglePause() = port.togglePause()

    /** Avança/retrocede (só em conteúdo sob demanda). */
    fun seek(deltaMs: Long) {
        if (!_state.value.isLive) port.seekBy(deltaMs)
    }

    fun toggleFavorite() {
        val item = _state.value.item ?: return
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(item, !item.favorite) } }
            _state.update { it.copy(item = item.copy(favorite = !item.favorite)) }
        }
    }

    /** O vídeo terminou: em séries, passa ao próximo episódio da fila. */
    fun onEnded() {
        val item = _state.value.item ?: return
        if (item.kind == MediaKind.EPISODE) {
            clearProgress(item)
            if (index + 1 < queue.size) {
                index += 1
                start(queue[index], null)
            }
        }
    }

    private fun clearProgress(item: MediaItem) {
        viewModelScope.launch {
            withContext(io) {
                runCatching { core.saveProgress(item.kind, item.sourceId, item.id, 0, null) }
            }
        }
    }

    /** Grava a posição de filmes/episódios (chamado a cada ~15 s e ao sair). */
    fun saveProgress() {
        val item = _state.value.item ?: return
        if (item.kind != MediaKind.MOVIE && item.kind != MediaKind.EPISODE) return
        val pos = port.positionMs() / 1000
        val dur = port.durationMs().takeIf { it > 0 }?.div(1000)
        if (pos <= 0) return
        viewModelScope.launch {
            withContext(io) {
                runCatching { core.saveProgress(item.kind, item.sourceId, item.id, pos, dur) }
            }
        }
    }

    /** Fecha o player: grava o progresso e para a reprodução. */
    fun close() {
        saveProgress()
        port.stop()
        _state.value = PlayerUiState()
        queue = emptyList()
    }
}
