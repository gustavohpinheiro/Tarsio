// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.ChannelEntry
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.coreErrorCode
import io.github.gustavohpinheiro.tarsio.core.itemKey
import io.github.gustavohpinheiro.tarsio.core.pushRecent
import io.github.gustavohpinheiro.tarsio.player.PlayerFault
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.withTimeoutOrNull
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
    fun play(info: PlaybackInfo): Boolean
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
    val catalogQuality: String = "",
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
    /** Tentativa de reconexão em andamento; 0 = nenhuma. */
    val reconnecting: Int = 0,
    val reconnectMax: Int = 0,
    /** Falha definitiva (depois das tentativas) para mostrar ao usuário. */
    val fault: PlayerFault? = null,
    /** Próximo episódio oferecido quando o atual passou de 95%. */
    val nextEpisode: MediaItem? = null,
    val nextSeconds: Int = 0,
    val autoNextEpisode: Boolean = true,
    val sleepMinutes: Int = 0,
    val sleepFinished: Boolean = false,
    val invertChannels: Boolean = false,
    val introTargetMs: Long? = null,
    val liveFormat: String = "",
    val accountFormat: String = "ts",
    val diagnosticKind: String = "unknown",
    val connectionWarning: Boolean = false,
    val accessDenied: Boolean = false,
    /** Aviso de borda de série (último/primeiro episódio, lista indisponível). */
    val episodeNote: EpisodeNote = EpisodeNote.None,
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

    private val _state = MutableStateFlow(PlayerUiState(reconnectMax = core.playbackRetryCount()))
    val state: StateFlow<PlayerUiState> get() = _state

    private var ended = false
    private var lastOnline = true
    private var triedAlternate = false
    private var currentAccountFormat = "ts"
    private data class SeriesMarkers(val start: Double? = null, val end: Double? = null, val credits: Double? = null)
    private var markers = SeriesMarkers()
    private var nextDeadline = 0.0
    private var sleepDeadline = 0.0
    private var seekJob: Job? = null
    private var seekTarget: Long? = null
    private var seekRepeats = 0
    private var queue: List<MediaItem> = emptyList()
    private var index = 0
    private var previous: MediaItem? = null
    private var anonymousPrevious: MediaItem? = null
    private var anonymousPreviousProfile: Long = 0
    private var previousProfile: Long = 0
    private var removedPrevious: Pair<Long, MediaItem>? = null
    private var removedAnonymousPrevious: Pair<Long, MediaItem>? = null
    private var currentWasAnonymous = false
    private var explicitFormatPending = false
    private val entry = ChannelEntry()
    private var catchupProgramme: ProgrammeItem? = null
    private var retryAttempt = 0
    private var retryJob: Job? = null
    private var startJob: Job? = null
    private var formatJob: Job? = null
    private var connectionJob: Job? = null
    private var checkingSource: String? = null
    private data class ConnectionSample(val active: Long?, val maximum: Long?, val checkedAt: Double, val includesSelf: Boolean)
    private val connectionSamples = mutableMapOf<String, ConnectionSample>()
    private var playingSince = 0L
    private var watchedEpisodes: Set<String> = emptySet()

    /** Próximo episódio da fila que ainda não foi assistido (pula os já assistidos). */
    private fun nextUnwatchedIndex(): Int? =
        (index + 1 until queue.size).firstOrNull { queue[it].id !in watchedEpisodes }

    /** Abre [item] com a [queue] de onde ele veio (CH± e próximo episódio). */
    fun open(item: MediaItem, queue: List<MediaItem> = listOf(item), resume: ResumeChoice = ResumeChoice.Ask) {
        _state.update { it.copy(invertChannels = core.prefGet("player.invert_channels") == "1", autoNextEpisode = core.autoNextEpisode()) }
        openJob?.cancel()
        stepJob?.cancel()
        pendingIndex = null
        val series = item.parentId
        if (item.kind == MediaKind.EPISODE && queue.size <= 1 && series != null) {
            // Episódio solto (continuar/Home): busca a lista ANTES de tocar, em sequência e com nada tocando (1 conexão).
            port.stop()
            _state.update { it.copy(item = item, loading = true, message = null, fault = null, queueSize = 1) }
            openJob = viewModelScope.launch {
                val pending = async(io) { runCatching { core.seriesInfo(item.sourceId, series) }.getOrNull() }
                val info = withTimeoutOrNull(EPISODE_LIST_TIMEOUT_MS) { pending.await() }
                val list = info?.seasons?.let { s -> orderedEpisodes(s.map { it.number.toInt() to it.episodes }) }.orEmpty()
                openQueue(item, if (list.any { it.id == item.id }) list else listOf(item), resume)
            }
            return
        }
        openQueue(item, queue, resume)
    }

    private fun openQueue(item: MediaItem, queue: List<MediaItem>, resume: ResumeChoice) {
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
        val includesCurrent = playingSince != 0L && _state.value.item?.sourceId == item.sourceId
        saveProgress()
        seekJob?.cancel()
        seekTarget = null
        seekRepeats = 0
        retryJob?.cancel()
        startJob?.cancel()
        formatJob?.cancel()
        retryAttempt = 0
        playingSince = 0
        nextDeadline = 0.0
        sleepDeadline = 0.0
        ended = false
        markers = SeriesMarkers()
        explicitFormatPending = false
        triedAlternate = false
        catchupProgramme = resumeCatchup
        val anonymous = core.anonymousState.value
        if (anonymous && (!currentWasAnonymous || anonymousPreviousProfile != core.state.value.profileId)) {
            anonymousPrevious = previous.takeIf { previousProfile == core.state.value.profileId }
            anonymousPreviousProfile = core.state.value.profileId
        }
        if (anonymous) _state.value.item?.takeIf { it.kind == MediaKind.LIVE && it.id != item.id && anonymousPreviousProfile == core.state.value.profileId }?.let { anonymousPrevious = it }
        if (!anonymous && !currentWasAnonymous) {
            _state.value.item?.takeIf { it.kind == MediaKind.LIVE && it.id != item.id }?.let { previous = it; previousProfile = core.state.value.profileId }
        }
        currentWasAnonymous = anonymous
        val xtream = item.kind == MediaKind.LIVE && core.state.value.sources.any { it.id == item.sourceId && it.kind == uniffi.iptv_ffi.SourceType.XTREAM }
        currentAccountFormat = core.preferredLiveFormat(core.prefGet("live.format.account.${item.sourceId}"), null)
        val saved = core.prefGet("live.formats.${item.sourceId}") ?: "[]"
        val overrideFormat = runCatching {
            val array = org.json.JSONArray(saved)
            (0 until array.length()).mapNotNull { array.optJSONArray(it) }.firstOrNull { it.optString(0) == item.id }?.optString(1)
        }.getOrNull()
        val channelFormat = core.preferredLiveFormat(currentAccountFormat, overrideFormat)
        _state.update {
            it.copy(
                liveFormat = if (xtream && resumeCatchup == null) channelFormat else "", accountFormat = currentAccountFormat, connectionWarning = false,
                item = item, catalogQuality = core.parseQuality(item.title, item.group).badges.joinToString(" · ") { it.label }, info = null, loading = true, message = null, catchup = resumeCatchup != null,
                resumePrompt = null, reconnecting = 0, fault = null, nextEpisode = null, sleepMinutes = 0, sleepFinished = false, accessDenied = false,
            )
        }
        if (xtream) checkConnections(item.sourceId, includesCurrent)
        val recordHistory = !core.anonymousState.value
        startJob = viewModelScope.launch {
            val result = withContext(io) {
                runCatching {
                    val info = if (resumeCatchup != null) {
                        core.catchupUrl(item.sourceId, item.id, resumeCatchup.start, resumeCatchup.stop)
                    } else {
                        if (xtream) core.playbackLiveFormat(item.sourceId, item.id, channelFormat)
                        else core.playbackRequest(item.kind, item.sourceId, item.id)
                    }
                    val nn = if (item.kind == MediaKind.LIVE) core.nowNext(listOf(item.id)).firstOrNull() else null
                    if (recordHistory && item.kind == MediaKind.LIVE && resumeCatchup == null) rememberLive(item)
                    val series = item.parentId
                    val marks = if (item.kind == MediaKind.EPISODE && series != null) SeriesMarkers(
                        core.prefGet("intro.$series.start")?.toDoubleOrNull(),
                        core.prefGet("intro.$series.end")?.toDoubleOrNull(),
                        core.prefGet("credits.$series")?.toDoubleOrNull(),
                    ) else SeriesMarkers()
                    Triple(info, nn, marks)
                }
            }
            result.onSuccess { (info, nn, marks) ->
                markers = marks
                val ask = resume == ResumeChoice.Ask && info.resumeSecs >= MIN_PROMPT_SECS && !info.isLive
                when {
                    ask -> _state.update { it.copy(info = info, nowNext = nn, loading = false, resumePrompt = info) }
                    resume == ResumeChoice.Restart -> begin(info.copy(resumeSecs = 0), nn)
                    else -> begin(info, nn)
                }
            }.onFailure { e ->
                val code = coreErrorCode(e)
                val message = code.takeUnless { it == CoreError.GENERIC } ?: e.message?.takeIf { it.isNotBlank() }
                val diagnostic = core.playbackDiagnostic(e.message.orEmpty(), true, false, null)
                _state.update { it.copy(loading = false, message = message, fault = if (message == null) PlayerFault.Other else null, diagnosticKind = diagnostic) }
            }
        }
    }

    /** A consulta de conta é compartilhada entre zappings e expira rapidamente. */
    private fun checkConnections(sourceId: String, includesCurrent: Boolean) {
        val now = clockMs() / 1000.0
        val cached = connectionSamples[sourceId]
        if (cached != null && now - cached.checkedAt in 0.0..CONNECTION_CACHE_SECS) {
            showConnectionWarning(sourceId, cached, now)
            return
        }
        if (checkingSource == sourceId && connectionJob?.isActive == true) return
        connectionJob?.cancel()
        checkingSource = sourceId
        connectionJob = viewModelScope.launch {
            val counts = withContext(io) { runCatching { core.xtreamConnections(sourceId) }.getOrNull() }
            val checkedAt = clockMs() / 1000.0
            val sample = ConnectionSample(counts?.first, counts?.second, checkedAt, includesCurrent || (playingSince != 0L && _state.value.item?.sourceId == sourceId))
            connectionSamples[sourceId] = sample
            checkingSource = null
            showConnectionWarning(sourceId, sample, checkedAt)
        }
    }

    private fun showConnectionWarning(sourceId: String, sample: ConnectionSample, now: Double) {
        val active = sample.active ?: return
        val maximum = sample.maximum ?: return
        if (_state.value.item?.sourceId == sourceId &&
            core.connectionWarning(false, maximum.toDouble(), core.otherConnections(active.toDouble(), sample.includesSelf), sample.checkedAt, now)) {
            _state.update { it.copy(connectionWarning = true) }
        }
    }

    @androidx.annotation.MainThread
    private fun begin(info: PlaybackInfo, nn: NowNext?) {
        if (!runCatching { core.confirmPlayback(info.kind, info.sourceId, info.itemId, info.accessTicket) }.getOrDefault(false)) {
            denyAccess()
            return
        }
        if (!port.play(info)) { denyAccess(); return }
        _state.update { it.copy(info = info, nowNext = nn, loading = false, osdVisible = true, resumePrompt = null) }
    }

    private fun denyAccess() {
        retryJob?.cancel()
        startJob?.cancel()
        formatJob?.cancel()
        port.stop()
        _state.update { it.copy(info = null, resumePrompt = null, loading = false, reconnecting = 0, accessDenied = true) }
    }

    /** Chamado na thread do player após mudança de acesso. */
    @androidx.annotation.MainThread
    fun onAccessChanged(failed: Boolean = false) {
        val item = _state.value.item ?: return
        if (failed) { denyAccess(); return }
        val allowed = runCatching {
            val fresh = core.playbackRequest(item.kind, item.sourceId, item.id)
            core.confirmPlayback(fresh.kind, fresh.sourceId, fresh.itemId, fresh.accessTicket)
        }.getOrDefault(false)
        if (!allowed) denyAccess()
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

    fun next() = step(if (_state.value.invertChannels) -1 else 1)

    fun previous() = step(if (_state.value.invertChannels) 1 else -1)

    fun toggleInvertChannels() {
        val value = !_state.value.invertChannels
        core.prefSet("player.invert_channels", if (value) "1" else "0")
        _state.update { it.copy(invertChannels = value) }
    }

    fun setAutoNextEpisode(enabled: Boolean) {
        core.setAutoNextEpisode(enabled)
        nextDeadline = 0.0
        _state.update { it.copy(autoNextEpisode = enabled, nextEpisode = null, nextSeconds = 0) }
    }

    fun setSleep(minutes: Int) {
        sleepDeadline = core.sleepDeadline(clockMs().toDouble(), minutes.toDouble())
        _state.update { it.copy(sleepMinutes = minutes, sleepFinished = false) }
    }

    fun markSeriesPoint(point: String) {
        val series = _state.value.item?.parentId ?: return
        if (point !in listOf("intro_start", "intro_end", "credits")) return
        val key = when (point) { "intro_start" -> "intro.$series.start"; "intro_end" -> "intro.$series.end"; else -> "credits.$series" }
        val value = port.positionMs().toDouble()
        markers = when (point) { "intro_start" -> markers.copy(start = value); "intro_end" -> markers.copy(end = value); else -> markers.copy(credits = value) }
        core.prefSet(key, value.toLong().toString())
    }

    fun skipIntro() { _state.value.introTargetMs?.let(port::seekTo) }

    private var noteJob: Job? = null
    private var stepJob: Job? = null
    private var pendingIndex: Int? = null
    private var openJob: Job? = null

    private fun note(code: EpisodeNote) {
        _state.update { it.copy(episodeNote = code) }
        noteJob?.cancel()
        noteJob = viewModelScope.launch { delay(2_500); _state.update { it.copy(episodeNote = EpisodeNote.None) } }
    }

    /**
     * CH±/Cima/Baixo em série: episódio vizinho sem dar a volta; nas bordas só avisa. Usa só a fila já carregada
     * (nenhuma conexão extra) e junta toques rápidos num único episódio, aberto após [EPISODE_STEP_DEBOUNCE_MS].
     */
    fun stepSeries(forward: Boolean) {
        val delta = if (forward != _state.value.invertChannels) 1 else -1
        if (queue.size <= 1) { note(EpisodeNote.Unavailable); return }
        when (val r = stepEpisode(queue.size, pendingIndex ?: index, delta)) {
            is EpisodeStep.To -> {
                pendingIndex = r.index
                stepJob?.cancel()
                stepJob = viewModelScope.launch {
                    delay(EPISODE_STEP_DEBOUNCE_MS)
                    val i = pendingIndex
                    pendingIndex = null
                    if (i != null && i != index && i in queue.indices) { index = i; start(queue[i], null) }
                }
            }
            EpisodeStep.Last -> note(EpisodeNote.Last)
            EpisodeStep.First -> note(EpisodeNote.First)
        }
    }

    private fun step(delta: Int) {
        if (queue.size <= 1) return
        index = Math.floorMod(index + delta, queue.size)
        start(queue[index], null)
    }

    /** Volta ao canal visto antes do atual (tecla "último canal"). */
    fun lastChannel() {
        if (core.anonymousState.value && (!currentWasAnonymous || anonymousPreviousProfile != core.state.value.profileId)) {
            anonymousPrevious = previous.takeIf { previousProfile == core.state.value.profileId }
            anonymousPreviousProfile = core.state.value.profileId
            currentWasAnonymous = true
        }
        val p = if (core.anonymousState.value) anonymousPrevious else {
            if (previousProfile != core.state.value.profileId) return
            previous
        } ?: return
        index = queue.indexOfFirst { it.id == p.id }.let { if (it >= 0) it else index }
        start(p, null)
    }

    fun takePrevious(item: MediaItem): MediaItem? {
        removedPrevious = null
        removedAnonymousPrevious = null
        val old = previous?.takeIf { previousProfile == core.state.value.profileId && it.id == item.id && it.sourceId == item.sourceId }
        val privateOld = anonymousPrevious?.takeIf { anonymousPreviousProfile == core.state.value.profileId && it.id == item.id && it.sourceId == item.sourceId }
        if (old != null) { previous = null; removedPrevious = previousProfile to old }
        if (privateOld != null) { anonymousPrevious = null; removedAnonymousPrevious = anonymousPreviousProfile to privateOld }
        return old ?: privateOld
    }

    fun restorePrevious(item: MediaItem, profile: Long) {
        if (core.state.value.profileId == profile && previous == null) {
            previous = item; previousProfile = profile
        }
    }

    fun restoreTakenPrevious() {
        val saved = removedPrevious
        removedPrevious = null
        if (saved != null) restorePrevious(saved.second, saved.first)
        val privateSaved = removedAnonymousPrevious
        if (core.anonymousState.value && anonymousPrevious == null && privateSaved != null && privateSaved.first == core.state.value.profileId) { anonymousPrevious = privateSaved.second; anonymousPreviousProfile = privateSaved.first }
        removedAnonymousPrevious = null
    }

    fun clearPrevious() { previous = null; anonymousPrevious = null; anonymousPreviousProfile = 0; previousProfile = 0; removedPrevious = null; removedAnonymousPrevious = null }

    // ---------------------------------------------------- entrada por dígitos

    fun onDigit(d: Int) {
        entry.push(d, clockMs())
        _state.update { it.copy(entryText = entry.text, osdVisible = true) }
    }

    /** Chamado periodicamente: confirma a entrada quando o tempo acaba. */
    fun tick(playing: Boolean = true) {
        val now = clockMs().toDouble()
        if (entry.expired(now.toLong())) commitEntry()
        if (core.sleepDue(sleepDeadline, now, false, false)) {
            sleepDeadline = 0.0
            saveProgress(blocking = true)
            port.stop()
            _state.update { it.copy(sleepMinutes = 0, sleepFinished = true) }
            return
        }
        val item = _state.value.item
        if (item?.kind == MediaKind.EPISODE) {
            val pos = port.positionMs().toDouble()
            val duration = port.durationMs().toDouble()
            val introStart = markers.start
            val introEnd = markers.end
            val target = if (introStart != null && introEnd != null) core.introTarget(pos, introStart, introEnd)?.toLong() else null
            val credits = markers.credits
            val automatic = _state.value.autoNextEpisode
            val next = nextUnwatchedIndex()?.let { queue[it] }
            if (next != null && core.nextOffer(automatic, playing, ended, core.nextEpisodeDue(pos, duration, credits))) {
                if (nextDeadline == 0.0) nextDeadline = core.nextDeadline(now, automatic)
                val remaining = core.nextSeconds(nextDeadline, now).toInt()
                _state.update { it.copy(nextEpisode = next, nextSeconds = remaining, introTargetMs = target) }
                if (nextDeadline > 0 && now >= nextDeadline) { nextDeadline = 0.0; playNextEpisode() }
            } else {
                nextDeadline = 0.0
                _state.update { it.copy(introTargetMs = target, nextEpisode = null, nextSeconds = 0) }
            }
        }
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
        ended = true
        val item = _state.value.item ?: return
        if (item.kind == MediaKind.EPISODE || item.kind == MediaKind.MOVIE) {
            val dur = port.durationMs().takeIf { it > 0 }?.div(1000)
            if (dur != null) writeProgress(item, dur, dur, blocking = false)
        }
        if (item.kind == MediaKind.EPISODE) {
            nextUnwatchedIndex()?.let { next ->
                val automatic = _state.value.autoNextEpisode
                if (core.nextOffer(automatic, false, true, true)) {
                    if (automatic) { index = next; start(queue[next], null) }
                    else { nextDeadline = core.nextDeadline(clockMs().toDouble(), false); _state.update { it.copy(nextEpisode = queue[next], nextSeconds = 0, osdVisible = true) } }
                }
            }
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
        // Não coloque na fila uma gravação que poderia ser executada após desligar o modo.
        if (core.anonymousState.value) return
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

    }

    /** O reprodutor começou a tocar (zera o contador de falhas depois de um tempo estável). */
    fun onPlaying() {
        val item = _state.value.item
        val format = _state.value.liveFormat
        if (item != null && format.isNotBlank() && playingSince == 0L) {
            val key = "live.formats.${item.sourceId}"
            runCatching {
                val old = core.prefGet(key) ?: "[]"
                val updated = core.rememberLiveFormat(old, item.id, format, currentAccountFormat)
                if (updated != "null") {
                    if (explicitFormatPending) core.setExplicitChannelFormats(item.sourceId, updated)
                    else if (!core.anonymousState.value && !currentWasAnonymous) core.prefSet(key, updated)
                }
                explicitFormatPending = false
            }
        }
        if (playingSince == 0L) playingSince = clockMs()
        if (_state.value.reconnecting != 0 || _state.value.fault != null) {
            _state.update { it.copy(reconnecting = 0, fault = null) }
        }
    }

    /**
     * Falha do reprodutor: grava a posição e, se for falha de rede, tenta de novo (até
     * até o limite definido pelo núcleo, retomando de onde parou.
     */
    fun onFault(fault: PlayerFault, online: Boolean = true) {
        val item = _state.value.item ?: return
        if (_state.value.resumePrompt != null) return
        lastOnline = online
        val resumeAt = if (item.kind == MediaKind.LIVE || _state.value.catchup) 0L else port.positionMs() / 1000
        saveProgress()
        if (playingSince != 0L && clockMs() - playingSince >= STABLE_MS) retryAttempt = 0
        val hadPlayed = playingSince != 0L
        playingSince = 0
        val evidence = when (fault) {
            PlayerFault.Dns -> "dns"
            PlayerFault.Codec -> "codec"
            PlayerFault.Network -> "network"
            PlayerFault.Timeout -> "timeout"
            is PlayerFault.Http -> "http ${fault.code}"
            PlayerFault.Other -> "unknown"
        }
        val kind = core.playerErrorKind(evidence, hadPlayed)
        val diagnostic = core.playbackDiagnostic(evidence, online, hadPlayed, (fault as? PlayerFault.Http)?.code)
        val alternate = core.alternateLiveFormat(item.kind == MediaKind.LIVE, _state.value.liveFormat, triedAlternate, _state.value.info != null, hadPlayed, kind, online)
        if (alternate.isNotBlank()) { triedAlternate = true; changeLiveFormat(alternate); return }
        val retryDelay = core.playbackRetryDelay(retryAttempt)
        if (core.retryablePlayerError(kind) && retryDelay != null) {
            retryAttempt += 1
            val attempt = retryAttempt
            _state.update { it.copy(reconnecting = attempt, fault = null) }
            retryJob?.cancel()
            retryJob = viewModelScope.launch {
                delay(retryDelay)
                reconnect(item, resumeAt)
            }
        } else {
            _state.update { it.copy(reconnecting = 0, fault = fault, diagnosticKind = diagnostic, loading = false) }
        }
    }

    private suspend fun reconnect(item: MediaItem, resumeAt: Long) {
        val prog = catchupProgramme
        val info = withContext(io) {
            runCatching {
                if (prog != null) {
                    core.catchupUrl(item.sourceId, item.id, prog.start, prog.stop)
                } else {
                    val format = _state.value.liveFormat
                    if (format.isNotBlank()) core.playbackLiveFormat(item.sourceId, item.id, format)
                    else core.playbackRequest(item.kind, item.sourceId, item.id)
                }
            }
        }.getOrNull()
        if (info == null) {
            onFault(PlayerFault.Network, lastOnline)
            return
        }
        val ready = info.copy(resumeSecs = resumeAt)
        begin(ready, _state.value.nowNext)
    }

    fun setAccountFormat(format: String) {
        val item = _state.value.item ?: return
        if (format !in listOf("ts", "hls")) return
        currentAccountFormat = format
        _state.update { it.copy(accountFormat = format) }
        core.prefSet("live.format.account.${item.sourceId}", format)
        changeLiveFormat(format)
    }
    fun switchLiveFormat() {
        val format = _state.value.liveFormat
        if (format.isNotBlank()) {
            val chosen = if (format == "ts") "hls" else "ts"
            explicitFormatPending = true
            changeLiveFormat(chosen)
        }
    }
    private fun changeLiveFormat(format: String) {
        val item = _state.value.item ?: return
        retryJob?.cancel()
        formatJob?.cancel()
        playingSince = 0
        _state.update { it.copy(liveFormat = format, fault = null, reconnecting = 0, loading = true) }
        formatJob = viewModelScope.launch {
            val result = withContext(io) { runCatching { core.playbackLiveFormat(item.sourceId, item.id, format) } }
            result.onSuccess { begin(it, _state.value.nowNext) }
                .onFailure { error ->
                    val diagnostic = core.playbackDiagnostic(error.message.orEmpty(), lastOnline, false, null)
                    _state.update { state -> state.copy(loading = false, fault = PlayerFault.Other, diagnosticKind = diagnostic) }
                }
        }
    }
    fun dismissConnectionWarning() = _state.update { it.copy(connectionWarning = false) }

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
    fun close(keepLivePreview: Boolean = false) {
        retryJob?.cancel()
        startJob?.cancel()
        formatJob?.cancel()
        connectionJob?.cancel()
        checkingSource = null
        sleepDeadline = 0.0
        nextDeadline = 0.0
        markers = SeriesMarkers()
        seekJob?.cancel()
        seekTarget = null
        seekRepeats = 0
        saveProgress(blocking = true)
        if (!keepLivePreview || _state.value.item?.kind != MediaKind.LIVE) port.stop()
        _state.value = PlayerUiState(reconnectMax = core.playbackRetryCount())
        queue = emptyList()
        openJob?.cancel()
        stepJob?.cancel()
        pendingIndex = null
        retryAttempt = 0
    }

    companion object {
        private const val CONNECTION_CACHE_SECS = 60.0

        /** Só pergunta "Continuar de…" se há pelo menos isto assistido. */
        const val MIN_PROMPT_SECS = 10L

        /** Reprodução estável por este tempo zera o contador de falhas. */
        const val STABLE_MS = 15_000L

        /** Intervalo de gravação periódica da posição. */
        const val SAVE_EVERY_MS = 5_000L
    }
}
