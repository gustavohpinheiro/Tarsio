// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.SurfaceView
import android.webkit.JavascriptInterface
import androidx.media3.common.C
import androidx.media3.common.Effect
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.Util
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.effect.Presentation
import androidx.media3.effect.RgbMatrix
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.drm.DrmSessionManagerProvider
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.hls.playlist.DefaultHlsPlaylistParserFactory
import androidx.media3.exoplayer.hls.playlist.HlsMediaPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParserFactory
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.ParsingLoadable
import io.github.gustavohpinheiro.tarsio.player.AudioPlan
import io.github.gustavohpinheiro.tarsio.player.TarsioAudioProcessor
import io.github.gustavohpinheiro.tarsio.player.TarsioRenderersFactory
import io.github.gustavohpinheiro.tarsio.player.VideoFilterMatrix
import okhttp3.OkHttpClient
import org.json.JSONArray
import org.json.JSONObject

/**
 * Ponte `window.TarsioNative`: ExoPlayer desenhando numa SurfaceView ATRÁS do WebView transparente,
 * no mesmo modelo do AVPlay (abrir/tocar/pausar/buscar/retângulo/faixas/eventos). Os métodos
 * `@JavascriptInterface` chegam numa thread do WebView e saltam para a principal; os eventos voltam
 * por `window.__tnNative.onPlayer(...)` (via `emit`, que recebe o JSON do evento).
 */
class NativePlayer(
    private val context: Context,
    private val surface: SurfaceView,
    private val http: OkHttpClient,
    private val emit: (String) -> Unit,
    private val moveSurface: (Int, Int, Int, Int) -> Unit,
    private val viewWidth: () -> Int,
    private val exit: () -> Unit,
    /** `true` só enquanto a página carregada é a do app (origem `appassets`); senão a ponte recusa tudo. */
    private val trusted: () -> Boolean = { true },
    /** Antes de abrir vídeo local (thread principal): encerra eventual sessão Chromecast e avisa quando pronta. */
    private val beforeOpen: (() -> Unit) -> Unit = { it() },
    private val renderersFactory: (Context, List<AudioProcessor>, Boolean, Boolean) -> TarsioRenderersFactory = { ctx, procs, pass, sw ->
        TarsioRenderersFactory(ctx, procs, pass, sw)
    },
    /** Antes de conectar ao provedor (vídeo ou gravação): solta os downloads de fundo do núcleo nativo. */
    private val holdBackground: () -> Unit = {},
    /** Posiciona a superfície e recorta dentro da caixa (por padrão encaminha para `moveSurface`). */
    private val clipSurface: (Int, Int, Int, Int, Int, Int, Int, Int) -> Unit = { x, y, w, h, _, _, _, _ ->
        moveSurface(x, y, w, h)
    },
) {
    private val main = Handler(Looper.getMainLooper())
    private val capturer = FrameCapturer(main)
    private val recorder = StreamRecorder(context, http) { type, body ->
        if (type == "rec" && !isTapRecordingNow() && videoVariantLockedForTap) {
            runOnMain { if (!isTapRecordingNow()) unlockVideoVariantAfterTap() }
        }
        emitEvent(type, body)
    }
    private var player: ExoPlayer? = null
    /** Sockets do [player] atual; fechados junto com ele, antes de qualquer outra abertura. */
    private var connections: PlayerConnections? = null
    /** O item atual foi aberto com o processamento de vídeo (filtro de imagem) montado. */
    private var effectsOn = false
    private var filterName = ""
    /** Tamanho da superfície em px: com filtro, o quadro é esticado para ela (4:3, 16:9, "preencher"). */
    private var surfaceWidth = 0
    private var surfaceHeight = 0
    private var generation = 0
    private var captureGeneration = 0
    private var currentStreamUrl = ""
    private var lastState = ""
    private var lastQualityKey = ""
    @Volatile private var videoVariantLockedForTap = false
    private var savedVideoOverrides: List<TrackSelectionOverride> = emptyList()

    private fun isTapRecordingNow(): Boolean = recorder.isTapActive()

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == main.looper) block() else main.post(block)
    }

    /** Último quadro capturado em JPEG (data URL) antes de pausar em segundo plano. */
    @Volatile var lastFrameDataUrl: String? = null
        private set

    /** Plano de áudio da interface web (normalização, equalizador, amplificador); vale para o vídeo atual e os próximos. */
    @Volatile private var audioPlan: AudioPlan = AudioPlan.NEUTRAL
    /** Processador do ExoPlayer atual: criado junto com ele e solto com ele ao trocar de item. */
    @Volatile private var audioProcessor: TarsioAudioProcessor? = null
    /** Instante (uptimeMillis) do pedido de abertura e do primeiro quadro, para as medições. */
    @Volatile var openedAt = 0L
    @Volatile var firstFrameMs = -1L

    @androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
    private fun droppedFrames(p: ExoPlayer?): Int =
        p?.videoDecoderCounters?.droppedBufferCount ?: -1

    private val ticker = object : Runnable {
        override fun run() {
            val p = player ?: return
            if (p.playbackState == Player.STATE_READY || p.playbackState == Player.STATE_BUFFERING) {
                val dur = if (p.duration == C.TIME_UNSET || p.isCurrentMediaItemLive) 0 else p.duration
                val aheadMs = (p.bufferedPosition - p.currentPosition).coerceAtLeast(0L)
                val dropped = droppedFrames(p)
                emitEvent("time", "\"p\":${p.currentPosition},\"d\":$dur,\"b\":$aheadMs,\"dr\":$dropped")
            }
            main.postDelayed(this, 500)
        }
    }

    private fun emitEvent(type: String, body: String) {
        val json = "{\"t\":\"$type\",\"g\":$generation,$body}"
        // o gravador avisa pela thread de carga do ExoPlayer, e a WebView só aceita a principal
        deliverOnMain(Looper.myLooper() == Looper.getMainLooper(), { main.post(it) }) { emit(json) }
    }

    private fun state(v: String) {
        if (v != lastState) {
            lastState = v
            emitEvent("state", "\"v\":\"$v\"")
        }
    }

    /** A página pediu a tela acesa (espera de reconexão). */
    private var pageHold = false
    /** O vídeo acabou sozinho: a tela espera o próximo episódio. */
    private var endedHold = false
    private val dropPageHold = Runnable { pageHold = false; updateScreen() }
    private val dropEndedHold = Runnable { endedHold = false; updateScreen() }

    /** Sem isto a tela apaga (ou o protetor de tela entra) no meio do vídeo. */
    private fun updateScreen() {
        val p = player
        surface.keepScreenOn = pageHold || endedHold || (p != null && keepsScreenOn(p.playWhenReady, p.playbackState))
    }

    internal fun screenFollows(playWhenReady: Boolean, playbackState: Int) {
        val ended = playWhenReady && playbackState == Player.STATE_ENDED
        main.removeCallbacks(dropEndedHold)
        if (ended) main.postDelayed(dropEndedHold, BETWEEN_ITEMS_MS)
        endedHold = ended
        updateScreen()
    }

    private fun holdForPage(on: Boolean) {
        if (!on) main.removeCallbacks(dropPageHold)
        // o prazo conta do primeiro pedido: um fluxo morto não segura a tela para sempre
        else if (!pageHold) main.postDelayed(dropPageHold, PAGE_HOLD_MAX_MS)
        pageHold = on
        updateScreen()
    }

    @JavascriptInterface
    fun playerKeepAwake(on: Boolean) {
        if (!trusted()) return
        main.post { holdForPage(on) }
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) {
            val p = player ?: return
            when (playbackState) {
                Player.STATE_BUFFERING -> state("buffering")
                Player.STATE_READY -> {
                    emitEvent("ready", "\"x\":0")
                    state(if (p.playWhenReady) "playing" else "paused")
                }
                Player.STATE_ENDED -> state("ended")
                else -> {}
            }
            screenFollows(p.playWhenReady, playbackState)
        }

        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
            val p = player ?: return
            if (p.playbackState == Player.STATE_READY) state(if (playWhenReady) "playing" else "paused")
            screenFollows(playWhenReady, p.playbackState)
        }

        override fun onRenderedFirstFrame() {
            firstFrameMs = android.os.SystemClock.uptimeMillis() - openedAt
            emitEvent("frame", "\"ms\":$firstFrameMs")
        }

        override fun onPlayerError(error: PlaybackException) {
            screenFollows(playWhenReady = false, Player.STATE_IDLE)
            // o aparelho não deu conta do filtro: a página o desliga e reabre sem ele
            if (effectsOn && (error.errorCode == PlaybackException.ERROR_CODE_VIDEO_FRAME_PROCESSOR_INIT_FAILED ||
                    error.errorCode == PlaybackException.ERROR_CODE_VIDEO_FRAME_PROCESSING_FAILED)
            ) {
                emitEvent("filter_off", "\"broken\":true")
                return
            }
            val httpCode = generateSequence<Throwable>(error) { it.cause }
                .take(8)
                .filterIsInstance<HttpDataSource.InvalidResponseCodeException>()
                .firstOrNull()
                ?.responseCode
            val msg = if (httpCode != null) "${error.errorCodeName} HTTP $httpCode" else error.errorCodeName
            emitEvent("error", "\"msg\":${JSONObject.quote(msg)}")
        }

        override fun onCues(cueGroup: CueGroup) {
            val pos = player?.currentPosition ?: return
            val arr = JSONArray()
            for (cue in cueGroup.cues) {
                val text = cue.text?.toString()?.trim()?.takeIf { it.isNotEmpty() } ?: continue
                arr.put(text)
            }
            emitEvent("cues", "\"p\":$pos,\"list\":$arr")
        }

        override fun onTracksChanged(tracks: Tracks) {
            val p = player
            if (p != null && recorder.isTapActive() && !videoVariantLockedForTap) {
                lockVideoVariantFromTracks(p, tracks)
            }
            val list = JSONArray()
            var idx = 0
            for (g in tracks.groups) {
                val kind = when (g.type) {
                    C.TRACK_TYPE_AUDIO -> "audio"
                    C.TRACK_TYPE_TEXT -> "subtitle"
                    else -> { idx += g.length; continue }
                }
                for (i in 0 until g.length) {
                    val f = g.getTrackFormat(i)
                    if (f.drmInitData != null) {
                        recorder.markPlaybackDrm(currentStreamUrl)
                    }
                    list.put(
                        JSONObject().put("index", idx).put("kind", kind).put("lang", f.language ?: "")
                            .put("label", f.label ?: f.language ?: "").put("selected", g.isTrackSelected(i)),
                    )
                    idx++
                }
            }
            for (g in tracks.groups) {
                if (g.type == C.TRACK_TYPE_AUDIO || g.type == C.TRACK_TYPE_TEXT) continue
                for (i in 0 until g.length) {
                    if (g.getTrackFormat(i).drmInitData != null) {
                        recorder.markPlaybackDrm(currentStreamUrl)
                    }
                }
            }
            emitEvent("tracks", "\"list\":$list")
        }

        override fun onVideoSizeChanged(videoSize: VideoSize) {
            val f = player?.videoFormat
            val key = "${videoSize.width}x${videoSize.height}"
            if (videoSize.width > 0 && key != lastQualityKey) {
                lastQualityKey = key
                val dropped = droppedFrames(player)
                emitEvent(
                    "quality",
                    "\"w\":${videoSize.width},\"h\":${videoSize.height},\"sar\":${videoSize.pixelWidthHeightRatio}," +
                        "\"bitrate\":${f?.bitrate?.takeIf { it > 0 } ?: 0},\"codec\":${JSONObject.quote(f?.sampleMimeType ?: "")},\"dropped\":$dropped",
                )
            }
        }
    }

    @JavascriptInterface
    fun playerOpen(gen: Int, url: String, optsJson: String) {
        if (!trusted()) return
        main.post {
            generation = gen
            val openNow = {
                if (generation == gen) openLocal(gen, url, optsJson)
            }
            try {
                beforeOpen(openNow)
            } catch (_: Exception) {
                /* a transmissão que não parou não impede o vídeo local */
                openNow()
            }
        }
    }

    @androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
    private fun openLocal(gen: Int, url: String, optsJson: String) {
            if (recorder.isActive() && !recorder.isTapActive()) {
                emitEvent("error", "\"msg\":\"recording_active\"")
                return
            }
            holdBackground()
            release(keepFrame = false)
            recorder.resetPlaybackDrm()
            generation = gen
            currentStreamUrl = url
            lastState = ""
            lastQualityKey = ""
            openedAt = android.os.SystemClock.uptimeMillis()
            firstFrameMs = -1
            val o = try { JSONObject(optsJson) } catch (_: Exception) { JSONObject() }
            val ua = o.optString("userAgent", "").ifEmpty { "Tarsio/0.1" }
            val live = o.optBoolean("live", false)
            val bufMs = o.optInt("bufferMs", 0).coerceIn(0, 60_000)
            val own = PlayerConnections(http).also { connections = it }
            val okHttpFactory = OkHttpDataSource.Factory(own).setUserAgent(ua)
            val factory = buildMediaSourceFactory(recorder.wrapDataSourceFactory(okHttpFactory))
            val minBuf = if (live && bufMs > 0) bufMs.coerceAtLeast(1500) else DefaultLoadControl.DEFAULT_MIN_BUFFER_MS
            val load = DefaultLoadControl.Builder()
                .setBufferDurationsMs(minBuf, maxOf(minBuf, DefaultLoadControl.DEFAULT_MAX_BUFFER_MS), 1000, 2000)
                .build()
            val processor = TarsioAudioProcessor().also { it.plan = audioPlan }
            audioProcessor = processor
            // Passthrough: padrão `false` ("Áudio passthrough: Desligado") decodifica no aparelho ou FFmpeg para PCM;
            // `true` habilita passthrough quando o HDMI/aparelho anuncia o formato. `swAudioDecoder` liga PREFER.
            val passthrough = o.optBoolean("passthrough", false)
            val swAudio = o.optBoolean("swAudioDecoder", false)
            val renderers = renderersFactory(context, listOf(processor), passthrough, swAudio)
            val p = ExoPlayer.Builder(context, renderers).setMediaSourceFactory(factory).setLoadControl(load).build()
            p.addListener(listener)
            p.addAnalyticsListener(object : AnalyticsListener {
                override fun onDrmSessionAcquired(eventTime: AnalyticsListener.EventTime, state: Int) {
                    recorder.markPlaybackDrm(currentStreamUrl)
                }
            })
            p.setVideoSurfaceView(surface)
            // só com filtro ligado: a simples chamada a setVideoEffects já monta o processamento
            val filter = o.optString("filter", "")
            if (VideoFilterMatrix.of(filter) != null) {
                effectsOn = applyFilter(p, filter)
                if (!effectsOn) emitEvent("filter_off", "\"broken\":false")
            }
            p.setMediaItem(MediaItem.fromUri(url))
            val start = o.optLong("startMs", 0)
            if (start > 0) p.seekTo(start)
            p.playWhenReady = !o.optBoolean("startPaused", false)
            // atribuído antes do `prepare()` para não perder transições iniciais de estado nem sobrescrevê-las
            player = p
            updateScreen()
            state("loading")
            p.prepare()
            if (p.playbackState == Player.STATE_READY) {
                emitEvent("ready", "\"x\":0")
                state(if (p.playWhenReady) "playing" else "paused")
            } else if (p.playbackState == Player.STATE_BUFFERING) {
                state("buffering")
            }
            main.postDelayed(ticker, 500)
    }

    @JavascriptInterface fun playerPlay() { if (!trusted()) return; main.post { clearCapturedFrame(); player?.play() } }
    @JavascriptInterface fun playerPause() { if (!trusted()) return; main.post { player?.pause() } }
    @JavascriptInterface fun playerStop() { if (!trusted()) return; main.post { release(keepFrame = false) } }
    @JavascriptInterface fun playerSuspend() { if (!trusted()) return; main.post { release(keepFrame = true) } }
    @JavascriptInterface fun playerLastFrame(): String = if (!trusted()) "" else lastFrameDataUrl ?: ""
    @JavascriptInterface fun playerSeek(ms: Double) { if (!trusted()) return; main.post { player?.seekTo(ms.toLong()) } }

    fun clearCapturedFrame() {
        captureGeneration++
        lastFrameDataUrl = null
    }

    /** Se a Activity voltou de pausa leve sem `onStop` (player ainda ativo), descarta eventual quadro capturado. */
    fun onActivityResume() {
        if (player != null) clearCapturedFrame()
    }

    /** Captura o quadro atual da SurfaceView antes de o app ser ocultado em segundo plano. */
    fun captureFrame() {
        val p = player ?: return
        val vs = p.videoSize
        if (vs.width <= 0 || vs.height <= 0) return
        val capGen = captureGeneration
        val capUrl = currentStreamUrl
        capturer.capture(surface, vs.width, vs.height) { url ->
            if (url != null && captureGeneration == capGen && currentStreamUrl == capUrl) {
                lastFrameDataUrl = url
                emitEvent("frame_captured", "\"fg\":$capGen,\"url\":${JSONObject.quote(url)}")
            }
        }
    }

    /**
     * Plano de áudio (JSON de `audioPlanJson`, ver `core/audio.ts`). Troca ao vivo, sem reiniciar o vídeo,
     * e fica guardado para os próximos itens. JSON inválido = sem processamento.
     */
    @JavascriptInterface
    fun playerAudio(planJson: String) {
        if (!trusted()) return
        val plan = AudioPlan.parse(planJson.take(4096))
        audioPlan = plan
        audioProcessor?.plan = plan
    }

    /** Troca o filtro de um vídeo aberto com filtro (`normal` = lista de efeitos vazia). */
    @JavascriptInterface
    fun playerFilter(name: String) {
        if (!trusted()) return
        main.post {
            val p = player ?: return@post
            if (effectsOn && !applyFilter(p, name)) emitEvent("filter_off", "\"broken\":false")
        }
    }

    @androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
    private fun applyFilter(p: ExoPlayer, name: String): Boolean = try {
        filterName = name
        val matrix = VideoFilterMatrix.of(name)
        val effects = mutableListOf<Effect>()
        if (matrix != null) {
            effects += RgbMatrix { _, _ -> matrix }
            // o processamento de vídeo encaixaria o quadro na superfície; o aspecto escolhido é o da própria superfície
            if (surfaceWidth > 0 && surfaceHeight > 0) {
                effects += Presentation.createForWidthAndHeight(surfaceWidth, surfaceHeight, Presentation.LAYOUT_STRETCH_TO_FIT)
            }
        }
        p.setVideoEffects(effects)
        true
    } catch (_: Exception) {
        false
    } catch (_: LinkageError) {
        false
    }

    @JavascriptInterface
    fun playerRect(x: Int, y: Int, w: Int, h: Int, cssWidth: Int) {
        playerRectClipped(x, y, w, h, x, y, w, h, cssWidth)
    }

    @JavascriptInterface
    fun playerRectClipped(x: Int, y: Int, w: Int, h: Int, bx: Int, by: Int, bw: Int, bh: Int, cssWidth: Int) {
        if (!trusted()) return
        main.post {
            // pixels CSS -> pixels reais: a largura do WebView dividida pela largura CSS do viewport
            val f = if (cssWidth > 0) viewWidth().toFloat() / cssWidth else 1f
            val width = Math.round(w * f)
            val height = Math.round(h * f)
            clipSurface(
                Math.round(x * f), Math.round(y * f), width, height,
                Math.round(bx * f), Math.round(by * f), Math.round(bw * f), Math.round(bh * f),
            )
            if (width != surfaceWidth || height != surfaceHeight) {
                surfaceWidth = width
                surfaceHeight = height
                val p = player
                if (p != null && effectsOn && !applyFilter(p, filterName)) emitEvent("filter_off", "\"broken\":false")
            }
        }
    }

    @JavascriptInterface
    fun playerSelectTrack(kind: String, index: Int) {
        if (!trusted()) return
        main.post {
            val p = player ?: return@post
            val want = if (kind == "audio") C.TRACK_TYPE_AUDIO else C.TRACK_TYPE_TEXT
            var idx = 0
            for (g in p.currentTracks.groups) {
                if (g.type != C.TRACK_TYPE_AUDIO && g.type != C.TRACK_TYPE_TEXT) { idx += g.length; continue }
                for (i in 0 until g.length) {
                    if (idx == index && g.type == want) {
                        p.trackSelectionParameters = p.trackSelectionParameters.buildUpon()
                            .setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i)).build()
                        return@post
                    }
                    idx++
                }
            }
        }
    }

    @JavascriptInterface fun recStorages(): String = if (!trusted()) "[]" else RecordingStorage.toJson(RecordingStorage.listRoots(context))

    @JavascriptInterface
    fun recStartActive(id: String, storageId: String, titleHint: String, maxWriteBytes: Double, reserveBytes: Double): String {
        if (!trusted()) return "{\"ok\":false,\"error\":\"untrusted\"}"
        if (player == null) return "{\"ok\":false,\"error\":\"no_active_player\"}"
        val res = recorder.startActiveTap(id, storageId.ifBlank { null }, titleHint, maxWriteBytes.toLong().coerceAtLeast(0L), reserveBytes.toLong().coerceAtLeast(0L))
        if (res.optBoolean("ok")) {
            runOnMain { lockVideoVariantForTap() }
        }
        return res.toString()
    }

    @JavascriptInterface
    fun recStartBackground(id: String, url: String, optsJson: String, storageId: String, titleHint: String, maxWriteBytes: Double, reserveBytes: Double): String {
        if (!trusted()) return "{\"ok\":false,\"error\":\"untrusted\"}"
        if (player != null) return "{\"ok\":false,\"error\":\"parallel_connection_forbidden\"}"
        val o = try { JSONObject(optsJson) } catch (_: Exception) { JSONObject() }
        val ua = o.optString("userAgent", "").ifEmpty { "Tarsio/0.1" }
        holdBackground()
        return recorder.startBackground(id, url, ua, storageId.ifBlank { null }, titleHint, maxWriteBytes.toLong().coerceAtLeast(0L), reserveBytes.toLong().coerceAtLeast(0L)).toString()
    }

    @JavascriptInterface
    fun recStop(status: String, reason: String): String {
        if (!trusted()) return "null"
        val st = status.ifBlank { "stopped" }
        val rs = reason.ifBlank { null }
        val res = recorder.stop(st, rs)
        if (!recorder.isTapActive()) {
            runOnMain { unlockVideoVariantAfterTap() }
        }
        return res?.toString() ?: "null"
    }

    internal fun currentVideoOverridesForTest(): List<TrackSelectionOverride> =
        player?.trackSelectionParameters?.overrides?.values?.filter { it.type == C.TRACK_TYPE_VIDEO } ?: emptyList()

    private fun lockVideoVariantForTap() {
        val p = player ?: return
        lockVideoVariantFromTracks(p, p.currentTracks)
    }

    internal fun lockVideoVariantFromTracks(tracks: Tracks): Boolean {
        val p = player ?: return false
        return lockVideoVariantFromTracks(p, tracks)
    }

    private fun lockVideoVariantFromTracks(p: ExoPlayer, tracks: Tracks): Boolean {
        if (videoVariantLockedForTap) return true
        for (g in tracks.groups) {
            if (g.type != C.TRACK_TYPE_VIDEO) continue
            for (i in 0 until g.length) {
                if (g.isTrackSelected(i)) {
                    val cur = p.trackSelectionParameters
                    savedVideoOverrides = cur.overrides.values.filter { it.type == C.TRACK_TYPE_VIDEO }
                    p.trackSelectionParameters = cur.buildUpon()
                        .setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i))
                        .build()
                    videoVariantLockedForTap = true
                    return true
                }
            }
        }
        return false
    }

    internal fun unlockVideoVariantAfterTap() {
        if (!videoVariantLockedForTap) return
        val p = player
        if (p != null) {
            val b = p.trackSelectionParameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_VIDEO)
            for (ov in savedVideoOverrides) {
                b.addOverride(ov)
            }
            p.trackSelectionParameters = b.build()
        }
        videoVariantLockedForTap = false
        savedVideoOverrides = emptyList()
    }

    @JavascriptInterface fun recStatus(): String = if (!trusted()) "null" else (recorder.status()?.toString() ?: "null")

    @JavascriptInterface fun recDeleteFile(path: String): Boolean = trusted() && RecordingStorage.deletePath(context, path)

    @JavascriptInterface fun exitApp() { if (!trusted()) return; main.post { exit() } }

    fun releaseAll() {
        recorder.stop("stopped", "app_closed")
        main.removeCallbacks(dropEndedHold)
        endedHold = false
        holdForPage(false)
        release(keepFrame = false)
    }

    fun release(keepFrame: Boolean = false) {
        if (recorder.isTapActive()) {
            recorder.stop("completed", null)
        }
        unlockVideoVariantAfterTap()
        recorder.resetPlaybackDrm()
        generation++
        if (!keepFrame) {
            currentStreamUrl = ""
            clearCapturedFrame()
        }
        main.removeCallbacks(ticker)
        player?.let {
            it.removeListener(listener)
            it.release()
        }
        connections?.close()
        connections = null
        player = null
        updateScreen()
        effectsOn = false
        audioProcessor = null
    }
}

/** Tocando ou enchendo o buffer para tocar: a tela fica acesa; pausado, parado ou em erro, não. */
internal fun keepsScreenOn(playWhenReady: Boolean, playbackState: Int): Boolean =
    playWhenReady && (playbackState == Player.STATE_BUFFERING || playbackState == Player.STATE_READY)

/** Um pouco além do tempo total de tentativas de reconexão da página. */
internal const val PAGE_HOLD_MAX_MS = 11 * 60_000L
internal const val BETWEEN_ITEMS_MS = 60_000L

/**
 * Desliga `CAN-BLOCK-RELOAD` em playlists LL-HLS: o recarregamento bloqueante seguraria a requisição da
 * playlist e impediria o carregamento dos segmentos sob a trava de conexão única do reprodutor.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class NonBlockingHlsPlaylistParserFactory(
    private val delegate: HlsPlaylistParserFactory = DefaultHlsPlaylistParserFactory(),
) : HlsPlaylistParserFactory {
    override fun createPlaylistParser(): ParsingLoadable.Parser<HlsPlaylist> =
        wrap(delegate.createPlaylistParser())

    override fun createPlaylistParser(
        multivariantPlaylist: HlsMultivariantPlaylist,
        previousMediaPlaylist: HlsMediaPlaylist?,
    ): ParsingLoadable.Parser<HlsPlaylist> =
        wrap(delegate.createPlaylistParser(multivariantPlaylist, previousMediaPlaylist))

    private fun wrap(inner: ParsingLoadable.Parser<HlsPlaylist>) = ParsingLoadable.Parser { uri, inputStream ->
        val parsed = inner.parse(uri, inputStream)
        if (parsed is HlsMediaPlaylist && parsed.serverControl.canBlockReload) {
            val sc = parsed.serverControl
            HlsMediaPlaylist(
                parsed.playlistType,
                parsed.baseUri,
                parsed.tags,
                parsed.startOffsetUs,
                parsed.preciseStart,
                parsed.startTimeUs,
                parsed.hasDiscontinuitySequence,
                parsed.discontinuitySequence,
                parsed.mediaSequence,
                parsed.version,
                parsed.targetDurationUs,
                parsed.partTargetDurationUs,
                parsed.hasIndependentSegments,
                parsed.hasEndTag,
                parsed.hasProgramDateTime,
                parsed.protectionSchemes,
                parsed.segments,
                parsed.trailingParts,
                HlsMediaPlaylist.ServerControl(
                    sc.skipUntilUs,
                    sc.canSkipDateRanges,
                    sc.holdBackUs,
                    C.TIME_UNSET,
                    false,
                ),
                parsed.renditionReports,
            )
        } else {
            parsed
        }
    }
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal fun buildMediaSourceFactory(dataSourceFactory: DataSource.Factory): MediaSource.Factory {
    val defaultFactory = DefaultMediaSourceFactory(dataSourceFactory)
    val hlsFactory = HlsMediaSource.Factory(dataSourceFactory)
        .setPlaylistParserFactory(NonBlockingHlsPlaylistParserFactory())
    return object : MediaSource.Factory {
        override fun setDrmSessionManagerProvider(drmSessionManagerProvider: DrmSessionManagerProvider): MediaSource.Factory {
            defaultFactory.setDrmSessionManagerProvider(drmSessionManagerProvider)
            hlsFactory.setDrmSessionManagerProvider(drmSessionManagerProvider)
            return this
        }

        override fun setLoadErrorHandlingPolicy(loadErrorHandlingPolicy: LoadErrorHandlingPolicy): MediaSource.Factory {
            defaultFactory.setLoadErrorHandlingPolicy(loadErrorHandlingPolicy)
            hlsFactory.setLoadErrorHandlingPolicy(loadErrorHandlingPolicy)
            return this
        }

        override fun getSupportedTypes(): IntArray = defaultFactory.supportedTypes

        override fun createMediaSource(mediaItem: MediaItem): MediaSource {
            val local = mediaItem.localConfiguration
            val type = Util.inferContentTypeForUriAndMimeType(local?.uri ?: Uri.EMPTY, local?.mimeType)
            return if (type == C.CONTENT_TYPE_HLS) hlsFactory.createMediaSource(mediaItem)
            else defaultFactory.createMediaSource(mediaItem)
        }
    }
}
