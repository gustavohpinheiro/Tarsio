// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import android.content.Context
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.Renderer
import java.util.concurrent.atomic.AtomicLong
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import io.github.gustavohpinheiro.tarsio.vm.PlayerPort
import okhttp3.Call
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.iptv_ffi.PlaybackInfo

internal fun classifyMedia3Error(error: PlaybackException): PlayerFault {
    val causes = generateSequence<Throwable>(error) { it.cause }.take(8).toList()
    val http = causes.filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()?.responseCode
    return PlayerFaults.classify(error.errorCode, http, causes)
}

/** Uma faixa (áudio ou legenda) selecionável. */
data class TrackOption(val label: String, val selected: Boolean, val group: Int, val index: Int)

data class PlayerStatus(
    val active: Boolean = false,
    val playing: Boolean = false,
    val buffering: Boolean = false,
    val ended: Boolean = false,
    /** Falha classificada (DNS, HTTP, codec...); a UI a transforma em mensagem. */
    val fault: PlayerFault? = null,
    val audio: List<TrackOption> = emptyList(),
    val text: List<TrackOption> = emptyList(),
    val textEnabled: Boolean = false,
    val quality: String = "",
    val statistics: String = "",
    /** Carregamento estimado (0 a 100) enquanto `buffering`; `null` sem estimativa. */
    val bufferPercent: Int? = null,
)

/**
 * Reprodutor Media3 compartilhado pelo preview do "Ao vivo" e pelo player em tela cheia
 * (uma única instância evita reconectar ao trocar de tela). Implementa [PlayerPort].
 */
class PlaybackController(
    private val context: Context,
    /** Cliente HTTP compartilhado (DNS próprio e redirecionamentos entre protocolos). */
    private val calls: Call.Factory,
    readPreference: (String) -> String?,
    writePreference: (String, String) -> Unit,
    val core: io.github.gustavohpinheiro.tarsio.core.TvCore,
) : PlayerPort {
    val audioEffects = AudioEffects(readPreference, writePreference)
    private val audioSessions = AudioSessionLifecycle(audioEffects::attach, audioEffects::release)
    private var exo: ExoPlayer? = null
    private var currentInfo: PlaybackInfo? = null
    private var currentBufferMs = 0
    private var currentPassthrough = false
    private var currentSwAudioDecoder = false
    private var rendered = false
    private val percentThrottle = PercentThrottle(500)
    private val handler = android.os.Handler(android.os.Looper.getMainLooper())
    private var polling = false
    private val pollPercent = object : Runnable {
        override fun run() {
            polling = false
            val p = exo ?: return
            if (p.playbackState != Player.STATE_BUFFERING) return
            val target = if (rendered) currentBufferMs.toLong() * 2 else currentBufferMs.toLong().coerceAtLeast(500)
            // Ainda carregando: nunca mostra 100% (limite de 99% até sair do buffering).
            val pct = percentThrottle.next(bufferPercent(p.bufferedPosition - p.currentPosition, target.coerceAtLeast(1_000)).coerceAtMost(99), android.os.SystemClock.uptimeMillis())
            if (_status.value.bufferPercent != pct) _status.value = _status.value.copy(bufferPercent = pct)
            schedulePoll()
        }
    }
    private fun schedulePoll() { if (!polling) { polling = true; handler.postDelayed(pollPercent, 500) } }
    private val subtitleOffsetUs = AtomicLong(0)

    private val _status = MutableStateFlow(PlayerStatus())
    val status: StateFlow<PlayerStatus> get() = _status

    /** Proporção: 0 = ajustar, 1 = zoom, 2 = preencher (aplicado pelo PlayerView). */
    private val _aspect = MutableStateFlow(0)
    val aspect: StateFlow<Int> get() = _aspect

    data class SubtitleStyle(val size: Int = 1, val color: Int = 0, val background: Boolean = true, val position: Int = 0, val delayMs: Int = 0, val custom: Boolean = false)
    private val _subtitleStyle = MutableStateFlow(SubtitleStyle(
        size = core.prefGet("subtitle.size")?.toIntOrNull()?.coerceIn(0, 2) ?: 1,
        color = core.prefGet("subtitle.color")?.toIntOrNull()?.coerceIn(0, 2) ?: 0,
        background = core.prefGet("subtitle.background") != "0",
        position = core.prefGet("subtitle.position")?.toIntOrNull()?.coerceIn(0, 2) ?: 0,
        delayMs = core.prefGet("subtitle.delay")?.toIntOrNull()?.coerceIn(-10000, 10000) ?: 0,
        custom = core.prefGet("subtitle.custom") == "1",
    ))
    val subtitleStyle: StateFlow<SubtitleStyle> get() = _subtitleStyle
    fun setSubtitleStyle(style: SubtitleStyle) {
        val previous = _subtitleStyle.value
        val customized = previous.custom || style.size != previous.size || style.color != previous.color ||
            style.background != previous.background || style.position != previous.position
        val normalized = style.copy(delayMs = core.subtitleDelay(style.delayMs.toDouble()).toInt().coerceIn(-10000, 10000), custom = customized)
        val changed = normalized.delayMs != _subtitleStyle.value.delayMs
        _subtitleStyle.value = normalized
        subtitleOffsetUs.set(normalized.delayMs * 1000L)
        if (changed) exo?.let { if (it.isCurrentMediaItemSeekable) it.seekTo(it.currentPosition) }
        core.prefSet("subtitle.size", normalized.size.toString())
        core.prefSet("subtitle.color", normalized.color.toString())
        core.prefSet("subtitle.background", if (normalized.background) "1" else "0")
        core.prefSet("subtitle.position", normalized.position.toString())
        core.prefSet("subtitle.delay", normalized.delayMs.toString())
        core.prefSet("subtitle.custom", if (normalized.custom) "1" else "0")
    }

    val player: ExoPlayer
        get() = exo ?: create(2_500, core.state.value.audioPassthrough, core.state.value.swAudioDecoder).also { exo = it }

    private fun create(bufferMs: Int, passthrough: Boolean, swAudioDecoder: Boolean): ExoPlayer {
        currentBufferMs = bufferMs
        currentPassthrough = passthrough
        currentSwAudioDecoder = swAudioDecoder
        // Buffer inicial configurável (limite de 50 s no núcleo); "ao vivo" usa o mínimo para zapping rápido.
        val load = DefaultLoadControl.Builder()
            .setBufferDurationsMs(
                maxOf(bufferMs, 15_000),
                maxOf(bufferMs, 50_000),
                bufferMs.coerceAtLeast(500),
                (bufferMs * 2).coerceAtLeast(1_000),
            )
            .build()
        val http = OkHttpDataSource.Factory(calls)
        subtitleOffsetUs.set(_subtitleStyle.value.delayMs * 1000L)
        // Fábrica do app: decodificação por software (extensão FFmpeg) quando o aparelho não decodifica.
        val renderers = object : TarsioRenderersFactory(context, passthrough = passthrough, preferSoftwareAudio = swAudioDecoder) {
            override fun createRenderers(
                handler: android.os.Handler,
                video: androidx.media3.exoplayer.video.VideoRendererEventListener,
                audio: androidx.media3.exoplayer.audio.AudioRendererEventListener,
                text: androidx.media3.exoplayer.text.TextOutput,
                metadata: androidx.media3.exoplayer.metadata.MetadataOutput,
            ): Array<Renderer> = super.createRenderers(handler, video, audio, text, metadata).map { renderer ->
                if (renderer.trackType != C.TRACK_TYPE_TEXT) renderer else object : Renderer by renderer {
                    override fun render(positionUs: Long, elapsedRealtimeUs: Long) {
                        renderer.render(positionUs - subtitleOffsetUs.get(), elapsedRealtimeUs)
                    }
                }
            }.toTypedArray()
        }
        val p = ExoPlayer.Builder(context, renderers)
            .setLoadControl(load)
            .setMediaSourceFactory(DefaultMediaSourceFactory(context).setDataSourceFactory(http))
            .build()
        audioSessions.playerCreated(p.audioSessionId)
        p.addListener(object : Player.Listener {
            override fun onAudioSessionIdChanged(audioSessionId: Int) { audioSessions.sessionChanged(audioSessionId) }
            override fun onPlaybackStateChanged(state: Int) = publish()
            override fun onIsPlayingChanged(isPlaying: Boolean) = publish()
            override fun onTracksChanged(tracks: Tracks) = publish()
            override fun onVideoSizeChanged(videoSize: androidx.media3.common.VideoSize) = publish()
            override fun onPlayerError(error: PlaybackException) {
                _status.value = _status.value.copy(fault = classifyMedia3Error(error), playing = false, buffering = false)
            }
        })
        return p
    }

    private fun publish() {
        val p = exo ?: return
        val tracks = p.currentTracks
        fun opts(type: Int) = tracks.groups.withIndex().filter { it.value.type == type }.flatMap { (gi, g) ->
            (0 until g.length).map { ti ->
                val f = g.getTrackFormat(ti)
                val lang = f.language?.let { l -> java.util.Locale.forLanguageTag(l).displayLanguage }
                val label = listOfNotNull(f.label ?: lang, f.codecs?.takeIf { type == C.TRACK_TYPE_AUDIO })
                    .joinToString(" · ").ifBlank { "#${ti + 1}" }
                TrackOption(label, g.isTrackSelected(ti), gi, ti)
            }
        }
        val format = p.videoFormat
        val size = p.videoSize
        val resolution = core.videoResolution(size.width.toDouble(), size.height.toDouble())
        val codec = core.videoCodec(format?.codecs ?: format?.sampleMimeType ?: "")
        val transfer = when (format?.colorInfo?.colorTransfer) {
            C.COLOR_TRANSFER_ST2084 -> "smpte2084"
            C.COLOR_TRANSFER_HLG -> "hlg"
            else -> ""
        }
        val hdr = if (core.videoHdr("{\"transfer\":\"$transfer\"}")) "HDR" else ""
        val quality = listOf(resolution, codec, hdr).filter { it.isNotBlank() }.joinToString(" · ")
        if (p.isPlaying) rendered = true
        if (p.playbackState == Player.STATE_BUFFERING) schedulePoll() else percentThrottle.next(null, 0)
        _status.value = PlayerStatus(
            active = currentInfo != null,
            quality = quality,
            statistics = listOf("${size.width} × ${size.height}", format?.sampleMimeType ?: "", "${format?.bitrate ?: 0} bit/s").joinToString(" · "),
            playing = p.isPlaying,
            buffering = p.playbackState == Player.STATE_BUFFERING,
            bufferPercent = _status.value.bufferPercent.takeIf { p.playbackState == Player.STATE_BUFFERING },
            ended = p.playbackState == Player.STATE_ENDED,
            fault = _status.value.fault.takeIf { p.playerError != null },
            audio = opts(C.TRACK_TYPE_AUDIO),
            text = opts(C.TRACK_TYPE_TEXT),
            textEnabled = !p.trackSelectionParameters.disabledTrackTypes.contains(C.TRACK_TYPE_TEXT) &&
                tracks.groups.any { it.type == C.TRACK_TYPE_TEXT && it.isSelected },
        )
    }

    @androidx.annotation.MainThread
    override fun play(info: PlaybackInfo): Boolean {
        // A prévia também chega por esta porta; a confirmação e o início rodam na thread principal.
        if (!runCatching { core.confirmPlayback(info.kind, info.sourceId, info.itemId, info.accessTicket) }.getOrDefault(false)) {
            stop()
            return false
        }
        val previous = currentInfo
        if (previous != null && previous.kind == info.kind && previous.sourceId == info.sourceId &&
            previous.itemId == info.itemId && previous.url == info.url && previous.headers == info.headers &&
            previous.bufferMs == info.bufferMs && previous.audioPassthrough == info.audioPassthrough &&
            previous.swAudioDecoder == info.swAudioDecoder &&
            exo?.playerError == null && exo?.playbackState != Player.STATE_ENDED) {
            currentInfo = info
            return true
        }
        // Recria o player se o buffer configurado, o passthrough ou a preferência de decodificador SW mudou.
        val wanted = info.bufferMs.toInt()
        val wantedPassthrough = info.audioPassthrough
        val wantedSwAudio = info.swAudioDecoder
        if (exo != null && (wanted != currentBufferMs || wantedPassthrough != currentPassthrough || wantedSwAudio != currentSwAudioDecoder)) release()
        val p = exo ?: create(wanted, wantedPassthrough, wantedSwAudio).also { exo = it }
        val ua = info.headers.firstOrNull { it.name.equals("User-Agent", true) }?.value
        val extra = info.headers.filterNot { it.name.equals("User-Agent", true) }.associate { it.name to it.value }
        val http = OkHttpDataSource.Factory(calls)
            .setDefaultRequestProperties(extra)
            .apply { if (ua != null) setUserAgent(ua) }
        p.setMediaSource(DefaultMediaSourceFactory(context).setDataSourceFactory(http).createMediaSource(MediaItem.fromUri(info.url)))
        rendered = false
        percentThrottle.next(null, 0)
        _status.value = PlayerStatus(active = true, buffering = true)
        schedulePoll()
        if (!runCatching { core.confirmPlayback(info.kind, info.sourceId, info.itemId, info.accessTicket) }.getOrDefault(false)) { stop(); return false }
        p.prepare()
        if (info.resumeSecs > 0) p.seekTo(info.resumeSecs * 1000)
        if (!runCatching { core.confirmPlayback(info.kind, info.sourceId, info.itemId, info.accessTicket) }.getOrDefault(false)) { stop(); return false }
        p.playWhenReady = true
        currentInfo = info
        publish()
        return true
    }

    @androidx.annotation.MainThread
    override fun stop() {
        currentInfo = null
        exo?.stop()
        exo?.clearMediaItems()
        _status.value = PlayerStatus()
    }

    /** Revalida com ticket novo: uma revisão pode mudar sem bloquear o item atual. */
    @androidx.annotation.MainThread
    fun revalidateAccess(): Boolean {
        val info = currentInfo ?: return true
        val fresh = runCatching { core.playbackRequest(info.kind, info.sourceId, info.itemId) }.getOrNull()
        val allowed = fresh != null && runCatching { core.confirmPlayback(fresh.kind, fresh.sourceId, fresh.itemId, fresh.accessTicket) }.getOrDefault(false)
        if (!allowed) stop() else currentInfo = fresh
        return allowed
    }

    fun setPlaying(playing: Boolean) {
        if (playing && (currentInfo == null || !revalidateAccess())) return
        exo?.playWhenReady = playing
    }

    override fun togglePause() {
        exo?.let { if (it.playWhenReady || (currentInfo != null && revalidateAccess())) it.playWhenReady = !it.playWhenReady }
    }

    override fun seekBy(deltaMs: Long) {
        val p = exo ?: return
        val dur = p.duration.takeIf { it != C.TIME_UNSET } ?: Long.MAX_VALUE
        p.seekTo((p.currentPosition + deltaMs).coerceIn(0, dur))
    }

    override fun seekTo(positionMs: Long) {
        exo?.seekTo(positionMs)
    }

    override fun positionMs(): Long = exo?.currentPosition ?: 0

    override fun durationMs(): Long = exo?.duration?.takeIf { it != C.TIME_UNSET } ?: 0

    fun selectAudio(o: TrackOption) = select(C.TRACK_TYPE_AUDIO, o)

    fun selectText(o: TrackOption?) {
        val p = exo ?: return
        if (o == null) {
            p.trackSelectionParameters = p.trackSelectionParameters.buildUpon()
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
            publish()
        } else {
            select(C.TRACK_TYPE_TEXT, o)
        }
    }

    private fun select(type: Int, o: TrackOption) {
        val p = exo ?: return
        val group = p.currentTracks.groups.getOrNull(o.group) ?: return
        p.trackSelectionParameters = p.trackSelectionParameters.buildUpon()
            .setTrackTypeDisabled(type, false)
            .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, o.index))
            .build()
        publish()
    }

    fun cycleAspect() {
        _aspect.value = (_aspect.value + 1) % 6
    }

    fun release() {
        currentInfo = null
        audioSessions.playerReleased()
        exo?.release()
        exo = null
        _status.value = PlayerStatus()
    }
}
