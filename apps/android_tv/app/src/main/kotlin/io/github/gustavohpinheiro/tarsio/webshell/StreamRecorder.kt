// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Context
import android.net.Uri
import android.os.SystemClock
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSink
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.FileDataSource
import androidx.media3.datasource.TeeDataSource
import androidx.media3.datasource.TransferListener
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONObject
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.URI
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Gravador do casco Android:
 * - Quando há reprodução ativa no ExoPlayer, reaproveita a MESMA conexão via `TeeDataSource` + `DataSink`
 *   (zero requisições extras ao provedor), suportando fluxo contínuo (MPEG-TS / contêiner) e segmentos HLS.
 * - Quando não há reprodução ativa (ex.: agendamento pelo EPG com player parado), grava com 1 única conexão
 *   OkHttp em segundo plano, respeitando espaço livre e limite configurável.
 */
@OptIn(UnstableApi::class)
class StreamRecorder(
    private val context: Context,
    private val http: OkHttpClient,
    private val emitEvent: (type: String, body: String) -> Unit,
) {
    data class ActiveSession(
        val id: String,
        val dir: File,
        val rootDir: File,
        val maxWriteBytes: Long,
        val reserveBytes: Long,
        val startedMs: Long,
        val isBackground: Boolean,
        var format: String = "ts",
        var outputFile: File? = null,
        var outputStream: BufferedOutputStream? = null,
        var bytesWritten: Long = 0L,
        var lastSpaceCheckBytes: Long = 0L,
        var tsSynced: Boolean = false,
        var continuousUri: String? = null,
        var continuousOffset: Long = 0L,
        var hlsDir: File? = null,
        var hlsPlaylistFile: File? = null,
        var hlsMediaPlaylistUri: String? = null,
        val hlsSegments: MutableList<Pair<String, Double>> = ArrayList(),
        val hlsSeenUris: MutableSet<String> = HashSet(),
        var hlsInitFileName: String? = null,
        var hlsSeq: Int = 0,
        var lastProgressEmitMs: Long = 0L,
        val stopped: AtomicBoolean = AtomicBoolean(false),
        val finalized: AtomicBoolean = AtomicBoolean(false),
        var endedLocked: Boolean = false,
        var finalStatus: String? = null,
        var finalReason: String? = null,
        @Volatile var activeCall: Call? = null,
        val sleepLatch: CountDownLatch = CountDownLatch(1),
        val finishedLatch: CountDownLatch = CountDownLatch(1),
    )

    private val lock = Any()
    @Volatile private var session: ActiveSession? = null
    @Volatile private var closingSession: ActiveSession? = null
    @Volatile private var playbackDrmProtected: Boolean = false
    @Volatile private var playbackSeparateAudio: Boolean = false
    private val hlsSegmentDurations = ConcurrentHashMap<String, Double>()
    private val hlsSegmentPlaylist = ConcurrentHashMap<String, String>()
    private val hlsInitUris = ConcurrentHashMap.newKeySet<String>()
    private var cachedInitSegment: Pair<String, ByteArray>? = null
    private val bgExecutor = Executors.newSingleThreadExecutor()

    fun isActive(): Boolean = session != null || closingSession != null
    fun isTapActive(): Boolean = session?.isBackground == false

    fun resetPlaybackDrm() {
        playbackDrmProtected = false
        playbackSeparateAudio = false
    }

    fun markPlaybackDrm(uri: String?) {
        playbackDrmProtected = true
        val active: ActiveSession?
        synchronized(lock) {
            active = session?.takeIf { !it.isBackground }
        }
        if (active != null) {
            synchronized(lock) {
                stopInternalLocked(active, "failed", "drm_protected")
            }
        }
        void(uri)
    }

    private fun markPlaybackSeparateAudio(uri: String?) {
        playbackSeparateAudio = true
        val active: ActiveSession?
        synchronized(lock) {
            active = session?.takeIf { !it.isBackground }
        }
        if (active != null) {
            synchronized(lock) {
                stopInternalLocked(active, "failed", "hls_separate_audio")
            }
        }
        void(uri)
    }

    private fun void(unused: String?) {
        if (unused == null) return
    }

    /**
     * Cria um `DataSource.Factory` para o ExoPlayer:
     * - `http://` / `https://` passa por `TeeDataSource` sobre o `upstreamFactory` (mesma conexão!).
     * - `file://` só é aceito se estiver dentro da pasta de gravações do app (`FileDataSource`).
     */
    fun wrapDataSourceFactory(upstreamFactory: DataSource.Factory): DataSource.Factory {
        return DataSource.Factory {
            val httpDs = upstreamFactory.createDataSource()
            val teeDs = TeeDataSource(httpDs, TapDataSink(this))
            LocalOrTeeDataSource(context, teeDs)
        }
    }

    fun startActiveTap(
        id: String,
        storageId: String?,
        titleHint: String,
        maxWriteBytes: Long,
        reserveBytes: Long,
    ): JSONObject {
        synchronized(lock) {
            if (isActive()) {
                return JSONObject().put("ok", false).put("error", "recording_already_active")
            }
            if (playbackDrmProtected) {
                return JSONObject().put("ok", false).put("error", "drm_protected")
            }
            if (playbackSeparateAudio) {
                return JSONObject().put("ok", false).put("error", "hls_separate_audio")
            }
            val root = RecordingStorage.resolveRoot(context, storageId)
            val free = RecordingStorage.statBytes(root.dir).first
            if (free <= reserveBytes) {
                return JSONObject().put("ok", false).put("error", "insufficient_storage")
            }
            val slug = sanitizeSlug(titleHint)
            val file = File(root.dir, "${slug}_${id}.ts")
            val active = ActiveSession(
                id = id,
                dir = root.dir,
                rootDir = root.dir,
                maxWriteBytes = maxWriteBytes,
                reserveBytes = reserveBytes,
                startedMs = SystemClock.uptimeMillis(),
                isBackground = false,
                format = "ts",
                outputFile = file,
            )
            session = active
            emitRec("recording", active, null)
            return JSONObject()
                .put("ok", true)
                .put("path", file.absolutePath)
                .put("format", "ts")
        }
    }

    fun startBackground(
        id: String,
        url: String,
        userAgent: String,
        storageId: String?,
        titleHint: String,
        maxWriteBytes: Long,
        reserveBytes: Long,
    ): JSONObject {
        synchronized(lock) {
            if (isActive()) {
                return JSONObject().put("ok", false).put("error", "recording_already_active")
            }
            val root = RecordingStorage.resolveRoot(context, storageId)
            val free = RecordingStorage.statBytes(root.dir).first
            if (free <= reserveBytes) {
                return JSONObject().put("ok", false).put("error", "insufficient_storage")
            }
            val slug = sanitizeSlug(titleHint)
            val file = File(root.dir, "${slug}_${id}.ts")
            val active = ActiveSession(
                id = id,
                dir = root.dir,
                rootDir = root.dir,
                maxWriteBytes = maxWriteBytes,
                reserveBytes = reserveBytes,
                startedMs = SystemClock.uptimeMillis(),
                isBackground = true,
                format = "ts",
                outputFile = file,
            )
            session = active
            emitRec("recording", active, null)
            bgExecutor.execute {
                try {
                    runBackgroundLoop(active, url, userAgent)
                } finally {
                    synchronized(lock) {
                        if (session === active) session = null
                        if (closingSession === active) closingSession = null
                    }
                    active.finishedLatch.countDown()
                }
            }
            return JSONObject()
                .put("ok", true)
                .put("path", file.absolutePath)
                .put("format", "ts")
        }
    }

    @JvmOverloads
    fun stop(finalStatus: String = "stopped", reason: String? = null, awaitTimeoutMs: Long = 5000L): JSONObject? {
        val active: ActiveSession
        synchronized(lock) {
            active = session ?: closingSession ?: return null
            active.stopped.set(true)
            closingSession = active
            if (session === active) session = null
            active.sleepLatch.countDown()
            active.activeCall?.cancel()
        }
        if (active.isBackground) {
            val finished = runCatching { active.finishedLatch.await(awaitTimeoutMs, TimeUnit.MILLISECONDS) }.getOrDefault(false)
            if (!finished) {
                // Thread de fundo ainda não terminou de fechar a conexão; mantém isActive()=true.
                return statusJson(active, "stopping", reason)
            }
        }
        synchronized(lock) {
            if (closingSession === active) closingSession = null
        }
        finalizeSession(active, finalStatus, reason)
        return statusJson(active, active.finalStatus ?: finalStatus, active.finalReason ?: reason)
    }

    fun status(): JSONObject? {
        val active = session ?: return null
        return statusJson(active, "recording", null)
    }

    internal fun isKnownHlsSegment(uri: String): Boolean = hlsSegmentDurations.containsKey(uri)

    internal fun onHlsManifest(uri: String, text: String) {
        if (detectProtectedManifest(text)) {
            markPlaybackDrm(uri)
            return
        }
        if (detectSeparateAudioHls(text)) {
            markPlaybackSeparateAudio(uri)
            return
        }
        val base = runCatching { URI(uri) }.getOrNull() ?: return
        var pendingDur = 6.0
        var isMaster = false
        for (rawLine in text.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            if (line.startsWith("#EXT-X-STREAM-INF", ignoreCase = true)) {
                isMaster = true
            } else if (line.startsWith("#EXTINF:", ignoreCase = true)) {
                val num = line.substring(8).substringBefore(',').trim().toDoubleOrNull()
                if (num != null && num > 0.0 && num <= 300.0) pendingDur = num
            } else if (line.startsWith("#EXT-X-MAP:", ignoreCase = true)) {
                val mapUri = extractAttrUri(line)
                if (mapUri != null) {
                    val resolved = resolveUri(base, mapUri)
                    if (resolved != null) hlsInitUris.add(resolved)
                }
            } else if (!line.startsWith("#")) {
                if (isMaster) {
                    isMaster = false
                    continue
                }
                val resolved = resolveUri(base, line) ?: continue
                hlsSegmentDurations[resolved] = pendingDur
                hlsSegmentPlaylist[resolved] = uri
            }
        }
        if (hlsSegmentDurations.size > 2000) {
            hlsSegmentDurations.clear()
            hlsSegmentPlaylist.clear()
        }
    }

    internal fun onInitSegmentFetched(uri: String, bytes: ByteArray) {
        if (bytes.size <= 512 * 1024 && hlsInitUris.contains(uri)) {
            cachedInitSegment = uri to bytes
        }
    }

    internal fun isKnownInitUri(uri: String): Boolean = hlsInitUris.contains(uri)

    internal fun openSegmentFile(
        openedAtMs: Long,
        uri: String,
    ): Pair<ActiveSession, File>? {
        synchronized(lock) {
            val active = session ?: return null
            if (active.isBackground || active.stopped.get() || openedAtMs < active.startedMs) return null
            val playlistUri = hlsSegmentPlaylist[uri]
            if (playlistUri != null) {
                if (active.hlsMediaPlaylistUri == null) {
                    active.hlsMediaPlaylistUri = playlistUri
                } else if (active.hlsMediaPlaylistUri != playlistUri) {
                    // Troca de variante/qualidade no meio da gravação HLS: encerra mantendo variante única íntegra.
                    stopInternalLocked(active, "stopped", "hls_variant_changed")
                    return null
                }
            }
            if (!active.hlsSeenUris.add(uri)) return null
            if (active.hlsDir == null) {
                val slug = sanitizeSlug(active.outputFile?.nameWithoutExtension ?: active.id)
                val folder = File(active.rootDir, "${slug}_hls")
                folder.mkdirs()
                active.hlsDir = folder
                active.hlsPlaylistFile = File(folder, "index.m3u8")
                active.format = "hls"
                active.outputFile = active.hlsPlaylistFile
                // Se já havia segmento de inicialização fMP4 em cache, copia para a pasta da gravação.
                cachedInitSegment?.let { (_, initBytes) ->
                    val initFile = File(folder, "init.mp4")
                    runCatching {
                        initFile.writeBytes(initBytes)
                        active.hlsInitFileName = initFile.name
                        active.bytesWritten += initBytes.size.toLong()
                    }
                }
            }
            val ext = guessSegmentExt(uri)
            val segName = "seg_${active.hlsSeq.toString().padStart(5, '0')}$ext"
            active.hlsSeq++
            return active to File(active.hlsDir, segName)
        }
    }

    internal fun finishSegmentFile(active: ActiveSession, segFile: File, uri: String, bytes: Long, complete: Boolean) {
        if (!complete || bytes <= 0L) {
            segFile.delete()
            return
        }
        synchronized(lock) {
            if (active.endedLocked) {
                segFile.delete()
                return
            }
            val dur = hlsSegmentDurations[uri] ?: 6.0
            active.hlsSegments += segFile.name to dur
            active.bytesWritten += bytes
            writeHlsPlaylist(active, ended = false)
            checkProgressAndSpace(active)
        }
    }

    internal fun writeContinuous(
        uri: String,
        position: Long,
        buf: ByteArray,
        offset: Int,
        length: Int,
    ) {
        if (length <= 0) return
        synchronized(lock) {
            val active = session ?: return
            if (active.isBackground || active.stopped.get()) return
            if (active.hlsDir != null) return // sessão já é HLS
            if (active.continuousUri == null) {
                active.continuousUri = uri
                active.continuousOffset = position
            } else if (active.continuousUri != uri) {
                // Mudança de URL (ex.: reconexão): se ainda não tem bytes, aceita; senão continua anexando TS.
                if (active.bytesWritten > 0 && !looksLikeTsStream(uri, buf, offset, length)) {
                    stopInternalLocked(active, "stopped", "stream_changed")
                    return
                }
                active.continuousUri = uri
                active.continuousOffset = position
            } else if (position > 0 && position != active.continuousOffset) {
                // Seek aleatório em VOD quebraria o arquivo contínuo; encerra com segurança.
                stopInternalLocked(active, "stopped", "seek_interrupt")
                return
            }

            var writeOff = offset
            var writeLen = length
            if (!active.tsSynced && active.bytesWritten == 0L) {
                val sync = findTsSyncOffset(buf, offset, length)
                if (sync > 0) {
                    writeOff += sync
                    writeLen -= sync
                    active.tsSynced = true
                } else if (buf[offset] == 0x47.toByte()) {
                    active.tsSynced = true
                } else if (position == 0L) {
                    // Contêiner não-TS iniciado do byte 0 (ex.: MP4/MKV)
                    val ext = guessContainerExt(uri)
                    if (ext != "ts" && active.outputStream == null) {
                        val baseName = active.outputFile?.nameWithoutExtension ?: active.id
                        active.format = ext
                        active.outputFile = File(active.rootDir, "$baseName.$ext")
                    }
                    active.tsSynced = true
                } else {
                    // Início no meio de arquivo não-TS sem cabeçalho não produz arquivo reproduzível.
                    stopInternalLocked(active, "failed", "unplayable_midstream")
                    return
                }
            }
            if (writeLen <= 0) return

            val out = ensureContinuousStream(active) ?: return
            try {
                out.write(buf, writeOff, writeLen)
                active.bytesWritten += writeLen.toLong()
                active.continuousOffset = if (position >= 0) position + length else active.continuousOffset + length
                checkProgressAndSpace(active)
            } catch (e: IOException) {
                stopInternalLocked(active, "failed", "io_error")
            }
        }
    }

    private fun ensureContinuousStream(active: ActiveSession): BufferedOutputStream? {
        active.outputStream?.let { return it }
        val file = active.outputFile ?: return null
        return runCatching {
            file.parentFile?.mkdirs()
            BufferedOutputStream(FileOutputStream(file, false), 64 * 1024).also { active.outputStream = it }
        }.getOrElse {
            stopInternalLocked(active, "failed", "io_error")
            null
        }
    }

    private fun checkProgressAndSpace(active: ActiveSession) {
        if (active.maxWriteBytes in 1..active.bytesWritten) {
            stopInternalLocked(active, "stopped", "storage_limit_reached")
            return
        }
        if (active.bytesWritten - active.lastSpaceCheckBytes >= 256 * 1024) {
            active.lastSpaceCheckBytes = active.bytesWritten
            val free = RecordingStorage.statBytes(active.rootDir).first
            if (free <= active.reserveBytes) {
                stopInternalLocked(active, "stopped", "storage_full")
                return
            }
        }
        val now = SystemClock.uptimeMillis()
        if (now - active.lastProgressEmitMs >= 1000L) {
            active.lastProgressEmitMs = now
            emitRec("recording", active, null)
        }
    }

    private fun stopInternalLocked(active: ActiveSession, finalStatus: String, reason: String?) {
        if (!active.stopped.compareAndSet(false, true)) return
        if (session === active) {
            session = null
        }
        active.sleepLatch.countDown()
        active.activeCall?.cancel()
        if (!active.isBackground) {
            bgExecutor.execute { finalizeSession(active, finalStatus, reason) }
        }
    }

    private fun finalizeSession(active: ActiveSession, finalStatus: String, reason: String?) {
        if (!active.finalized.compareAndSet(false, true)) return
        runCatching {
            active.outputStream?.flush()
            active.outputStream?.close()
            active.outputStream = null
        }
        synchronized(lock) {
            active.endedLocked = true
            if (active.hlsDir != null) {
                writeHlsPlaylist(active, ended = true)
            }
        }
        val effectiveStatus = if (active.bytesWritten <= 0L && finalStatus != "failed") "failed" else finalStatus
        val effectiveReason = if (effectiveStatus == "failed" && reason == null && active.bytesWritten <= 0L) "empty_recording" else reason
        active.finalStatus = effectiveStatus
        active.finalReason = effectiveReason
        emitRec(effectiveStatus, active, effectiveReason)
    }

    private fun writeHlsPlaylist(active: ActiveSession, ended: Boolean) {
        val playlist = active.hlsPlaylistFile ?: return
        val maxDur = active.hlsSegments.maxOfOrNull { it.second }?.let { kotlin.math.ceil(it).toInt().coerceAtLeast(1) } ?: 6
        val sb = StringBuilder()
        sb.append("#EXTM3U\n")
        sb.append("#EXT-X-VERSION:3\n")
        sb.append("#EXT-X-TARGETDURATION:").append(maxDur).append('\n')
        sb.append("#EXT-X-MEDIA-SEQUENCE:0\n")
        sb.append("#EXT-X-PLAYLIST-TYPE:VOD\n")
        active.hlsInitFileName?.let { initName ->
            sb.append("#EXT-X-MAP:URI=\"").append(initName).append("\"\n")
        }
        for ((name, dur) in active.hlsSegments) {
            sb.append("#EXTINF:").append(String.format(java.util.Locale.US, "%.3f", dur)).append(",\n")
            sb.append(name).append('\n')
        }
        if (ended) sb.append("#EXT-X-ENDLIST\n")
        runCatching { playlist.writeText(sb.toString(), Charsets.UTF_8) }
    }

    private inline fun <T> withCall(active: ActiveSession, req: Request, block: (Response) -> T): T? {
        if (active.stopped.get()) return null
        val call = http.newCall(req)
        active.activeCall = call
        if (active.stopped.get()) {
            call.cancel()
            if (active.activeCall === call) active.activeCall = null
            return null
        }
        return try {
            call.execute().use { resp ->
                if (active.stopped.get()) null else block(resp)
            }
        } catch (e: Exception) {
            if (active.stopped.get()) null else throw e
        } finally {
            if (active.activeCall === call) active.activeCall = null
        }
    }

    private sealed class BgInitialOutcome {
        data class Finish(val status: String, val reason: String?) : BgInitialOutcome()
        data class HlsText(val text: String) : BgInitialOutcome()
    }

    private fun runBackgroundLoop(active: ActiveSession, url: String, userAgent: String) {
        val ua = userAgent.ifBlank { "Tarsio/0.1" }
        try {
            if (looksLikeHlsUrl(url) || looksLikeDashUrl(url)) {
                runBackgroundHls(active, url, ua)
                return
            }
            val req = Request.Builder().url(url).header("User-Agent", ua).build()
            val outcome = withCall(active, req) { r ->
                if (!r.isSuccessful) {
                    BgInitialOutcome.Finish("failed", "HTTP ${r.code}")
                } else {
                    val body = r.body
                    if (body == null) {
                        BgInitialOutcome.Finish("failed", "empty_body")
                    } else {
                        val ct = r.header("Content-Type").orEmpty().lowercase()
                        val buf = ByteArray(32 * 1024)
                        val stream = body.byteStream()
                        val firstLen = stream.read(buf)
                        if (firstLen <= 0) {
                            BgInitialOutcome.Finish("failed", "empty_body")
                        } else {
                            val headText = String(buf, 0, minOf(firstLen, 128), Charsets.UTF_8).trimStart('\uFEFF', ' ', '\r', '\n', '\t')
                            if (ct.contains("mpegurl") || ct.contains("dash+xml") || headText.startsWith("#EXTM3U") || headText.startsWith("<MPD", ignoreCase = true)) {
                                val rest = stream.readBytes()
                                val full = ByteArray(firstLen + rest.size)
                                System.arraycopy(buf, 0, full, 0, firstLen)
                                System.arraycopy(rest, 0, full, firstLen, rest.size)
                                BgInitialOutcome.HlsText(String(full, Charsets.UTF_8))
                            } else {
                                val out = ensureContinuousStream(active)
                                if (out == null) {
                                    BgInitialOutcome.Finish("failed", "io_error")
                                } else {
                                    val sync = findTsSyncOffset(buf, 0, firstLen)
                                    val startOff = if (sync >= 0) sync else 0
                                    out.write(buf, startOff, firstLen - startOff)
                                    active.bytesWritten += (firstLen - startOff).toLong()
                                    while (!active.stopped.get()) {
                                        val n = stream.read(buf)
                                        if (n < 0) break
                                        if (n == 0) continue
                                        out.write(buf, 0, n)
                                        active.bytesWritten += n.toLong()
                                        synchronized(lock) { checkProgressAndSpace(active) }
                                    }
                                    BgInitialOutcome.Finish(if (active.stopped.get()) "stopped" else "completed", null)
                                }
                            }
                        }
                    }
                }
            }
            // Só emite/finaliza após `withCall` fechar `Response` e zerar `activeCall`.
            when (outcome) {
                is BgInitialOutcome.HlsText -> runBackgroundHlsText(active, url, ua, outcome.text)
                is BgInitialOutcome.Finish -> finalizeBackground(active, outcome.status, outcome.reason)
                null -> finalizeBackground(active, "stopped", null)
            }
        } catch (_: Exception) {
            if (!active.stopped.get()) finalizeBackground(active, "failed", "network_error")
            else finalizeBackground(active, "stopped", null)
        }
    }

    private fun runBackgroundHls(active: ActiveSession, url: String, ua: String) {
        val text = fetchTextSingle(active, url, ua) ?: run {
            finalizeBackground(active, if (active.stopped.get()) "stopped" else "failed", if (active.stopped.get()) null else "network_error")
            return
        }
        runBackgroundHlsText(active, url, ua, text)
    }

    private fun runBackgroundHlsText(active: ActiveSession, playlistUrl: String, ua: String, initialText: String) {
        if (detectProtectedManifest(initialText)) {
            finalizeBackground(active, "failed", "drm_protected")
            return
        }
        if (detectSeparateAudioHls(initialText)) {
            finalizeBackground(active, "failed", "hls_separate_audio")
            return
        }
        var mediaUrl = playlistUrl
        var text = initialText
        if (text.contains("#EXT-X-STREAM-INF", ignoreCase = true)) {
            val variant = pickFirstVariant(playlistUrl, text) ?: run {
                finalizeBackground(active, "failed", "empty_playlist")
                return
            }
            mediaUrl = variant
            text = fetchTextSingle(active, mediaUrl, ua) ?: run {
                finalizeBackground(active, if (active.stopped.get()) "stopped" else "failed", if (active.stopped.get()) null else "network_error")
                return
            }
            if (detectProtectedManifest(text)) {
                finalizeBackground(active, "failed", "drm_protected")
                return
            }
        }
        val slug = sanitizeSlug(active.outputFile?.nameWithoutExtension ?: active.id)
        val folder = File(active.rootDir, "${slug}_hls").also { it.mkdirs() }
        synchronized(lock) {
            active.hlsDir = folder
            active.hlsPlaylistFile = File(folder, "index.m3u8")
            active.format = "hls"
            active.outputFile = active.hlsPlaylistFile
        }
        val seen = HashSet<String>()
        while (!active.stopped.get()) {
            if (detectProtectedManifest(text)) {
                finalizeBackground(active, "failed", "drm_protected")
                return
            }
            val parsed = parseMediaPlaylist(mediaUrl, text)
            if (parsed.initUri != null && active.hlsInitFileName == null) {
                fetchBytesToFile(active, parsed.initUri, ua, File(folder, "init.mp4"))?.let { bytes ->
                    synchronized(lock) {
                        active.hlsInitFileName = "init.mp4"
                        active.bytesWritten += bytes
                    }
                }
            }
            for ((segUri, dur) in parsed.segments) {
                if (active.stopped.get()) break
                if (!seen.add(segUri)) continue
                val segName = "seg_${active.hlsSeq.toString().padStart(5, '0')}${guessSegmentExt(segUri)}"
                val segFile = File(folder, segName)
                val written = fetchBytesToFile(active, segUri, ua, segFile) ?: continue
                synchronized(lock) {
                    active.hlsSeq++
                    active.hlsSegments += segName to dur
                    active.bytesWritten += written
                    writeHlsPlaylist(active, ended = false)
                    checkProgressAndSpace(active)
                }
            }
            if (parsed.ended || active.stopped.get()) break
            val waitMs = (parsed.targetDurationSec * 500L).coerceIn(1000L, 4000L)
            active.sleepLatch.await(waitMs, TimeUnit.MILLISECONDS)
            if (active.stopped.get()) break
            text = fetchTextSingle(active, mediaUrl, ua) ?: break
        }
        finalizeBackground(active, if (active.stopped.get()) "stopped" else "completed", null)
    }

    private fun finalizeBackground(active: ActiveSession, finalStatus: String, reason: String?) {
        synchronized(lock) {
            active.stopped.set(true)
            if (session === active) session = null
        }
        finalizeSession(active, finalStatus, reason)
    }

    private fun fetchTextSingle(active: ActiveSession, url: String, ua: String): String? = runCatching {
        if (active.stopped.get()) return null
        val req = Request.Builder().url(url).header("User-Agent", ua).build()
        withCall(active, req) { r ->
            if (!r.isSuccessful) null else r.body?.string()
        }
    }.getOrNull()

    private fun fetchBytesToFile(active: ActiveSession, url: String, ua: String, dest: File): Long? = runCatching {
        if (active.stopped.get()) return null
        val req = Request.Builder().url(url).header("User-Agent", ua).build()
        withCall(active, req) { r ->
            if (!r.isSuccessful) return@withCall null
            val body = r.body ?: return@withCall null
            var total = 0L
            BufferedOutputStream(FileOutputStream(dest), 32 * 1024).use { out ->
                val buf = ByteArray(32 * 1024)
                val stream = body.byteStream()
                while (!active.stopped.get()) {
                    val n = stream.read(buf)
                    if (n < 0) break
                    if (n == 0) continue
                    out.write(buf, 0, n)
                    total += n
                }
            }
            if (active.stopped.get()) {
                dest.delete()
                return@withCall null
            }
            total
        }
    }.onFailure {
        if (active.stopped.get()) dest.delete()
    }.getOrNull()

    private fun emitRec(status: String, active: ActiveSession, reason: String?) {
        val dur = ((SystemClock.uptimeMillis() - active.startedMs) / 1000L).coerceAtLeast(0L)
        val body = StringBuilder()
        body.append("\"id\":").append(JSONObject.quote(active.id))
            .append(",\"status\":").append(JSONObject.quote(status))
            .append(",\"sizeBytes\":").append(active.bytesWritten)
            .append(",\"durationSecs\":").append(dur)
            .append(",\"path\":").append(JSONObject.quote(active.outputFile?.absolutePath.orEmpty()))
            .append(",\"format\":").append(JSONObject.quote(active.format))
        if (reason != null) body.append(",\"reason\":").append(JSONObject.quote(reason))
        emitEvent("rec", body.toString())
    }

    private fun statusJson(active: ActiveSession, status: String, reason: String?): JSONObject {
        val dur = ((SystemClock.uptimeMillis() - active.startedMs) / 1000L).coerceAtLeast(0L)
        return JSONObject()
            .put("id", active.id)
            .put("status", status)
            .put("sizeBytes", active.bytesWritten)
            .put("durationSecs", dur)
            .put("path", active.outputFile?.absolutePath.orEmpty())
            .put("format", active.format)
            .apply { if (reason != null) put("reason", reason) }
    }

    /** `DataSink` ligado ao `TeeDataSource` do ExoPlayer (0 requisições extras). */
    private class TapDataSink(private val recorder: StreamRecorder) : DataSink {
        private var uri = ""
        private var position = 0L
        private var openedAtMs = 0L
        private var sniffed = false
        private var isManifest = false
        private var isInitSeg = false
        private val sniffBuf = ByteArrayOutputStream(64)
        private val manifestBuf = ByteArrayOutputStream()
        private var segSession: ActiveSession? = null
        private var segFile: File? = null
        private var segOut: BufferedOutputStream? = null
        private var segBytes = 0L

        override fun open(dataSpec: DataSpec) {
            uri = dataSpec.uri.toString()
            position = dataSpec.position
            openedAtMs = SystemClock.uptimeMillis()
            sniffed = false
            isManifest = looksLikeHlsUrl(uri) || looksLikeDashUrl(uri)
            isInitSeg = recorder.isKnownInitUri(uri)
            sniffBuf.reset()
            manifestBuf.reset()
            segSession = null
            segFile = null
            segOut = null
            segBytes = 0L
        }

        override fun write(buffer: ByteArray, offset: Int, length: Int) {
            if (length <= 0) return
            if (!sniffed) {
                val need = minOf(32 - sniffBuf.size(), length)
                if (need > 0) sniffBuf.write(buffer, offset, need)
                val probe = sniffBuf.toByteArray()
                val textHead = String(probe, Charsets.UTF_8).trimStart('\uFEFF', ' ', '\r', '\n', '\t')
                if (textHead.startsWith("#EXTM3U") || textHead.startsWith("<MPD", ignoreCase = true)) {
                    isManifest = true
                    sniffed = true
                } else if (probe.size >= 16 || length < 32) {
                    sniffed = true
                }
            }
            if (isManifest) {
                if (manifestBuf.size() < 1024 * 1024) {
                    manifestBuf.write(buffer, offset, minOf(length, 1024 * 1024 - manifestBuf.size()))
                }
                return
            }
            if (isInitSeg && manifestBuf.size() < 512 * 1024) {
                manifestBuf.write(buffer, offset, minOf(length, 512 * 1024 - manifestBuf.size()))
            }
            // Segmento HLS: URL presente no manifest `.m3u8` (ou fragmento fMP4 `.m4s`), sem confundir fluxo contínuo `.ts`.
            if ((recorder.isKnownHlsSegment(uri) || isHlsSegmentUrl(uri)) && position == 0L) {
                if (segOut == null && segFile == null) {
                    val opened = recorder.openSegmentFile(openedAtMs, uri)
                    if (opened != null) {
                        segSession = opened.first
                        segFile = opened.second
                        segOut = runCatching { BufferedOutputStream(FileOutputStream(opened.second), 32 * 1024) }.getOrNull()
                    }
                }
                segOut?.let { out ->
                    runCatching {
                        out.write(buffer, offset, length)
                        segBytes += length.toLong()
                    }
                    if (position >= 0L) position += length.toLong()
                    return
                }
                // Segmento já estava aberto antes da gravação começar: descarta para não gerar trecho quebrado.
                if (recorder.isKnownHlsSegment(uri)) {
                    if (position >= 0L) position += length.toLong()
                    return
                }
            }
            // Fluxo contínuo (MPEG-TS / arquivo progressivo)
            recorder.writeContinuous(uri, position, buffer, offset, length)
            if (position >= 0L) position += length.toLong()
        }

        override fun close() {
            if (isManifest && manifestBuf.size() > 0) {
                recorder.onHlsManifest(uri, String(manifestBuf.toByteArray(), Charsets.UTF_8))
            } else if (isInitSeg && manifestBuf.size() > 0) {
                recorder.onInitSegmentFetched(uri, manifestBuf.toByteArray())
            }
            val sf = segFile
            val ss = segSession
            if (sf != null && ss != null) {
                val ok = runCatching {
                    segOut?.flush()
                    segOut?.close()
                    true
                }.getOrDefault(false)
                recorder.finishSegmentFile(ss, sf, uri, segBytes, ok)
            }
            segOut = null
            segFile = null
            segSession = null
        }
    }

    /** Aceita apenas `file://` dentro da pasta de gravações; demais URIs vão pelo `TeeDataSource` (OkHttp). */
    private class LocalOrTeeDataSource(
        private val context: Context,
        private val tee: DataSource,
    ) : DataSource {
        private var active: DataSource = tee
        private val fileDs by lazy { FileDataSource() }

        override fun addTransferListener(transferListener: TransferListener) {
            tee.addTransferListener(transferListener)
        }

        override fun open(dataSpec: DataSpec): Long {
            val scheme = dataSpec.uri.scheme?.lowercase().orEmpty()
            active = if (scheme == "file") {
                val allowed = RecordingStorage.resolveAllowedFile(context, dataSpec.uri.toString())
                    ?: throw IOException("caminho de gravação não autorizado")
                fileDs.also { /* valida antes */ allowed.path }
            } else {
                tee
            }
            return active.open(dataSpec)
        }

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int = active.read(buffer, offset, length)
        override fun getUri(): Uri? = active.uri
        override fun getResponseHeaders(): MutableMap<String, MutableList<String>> = active.responseHeaders
        override fun close() { active.close() }
    }

    companion object {
        internal fun sanitizeSlug(raw: String): String {
            val sb = StringBuilder(48)
            var lastDash = false
            for (c in raw) {
                if (sb.length >= 48) break
                if (c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9') {
                    sb.append(c.lowercaseChar())
                    lastDash = false
                } else if (!lastDash && sb.isNotEmpty()) {
                    sb.append('_')
                    lastDash = true
                }
            }
            while (sb.endsWith('_')) sb.deleteCharAt(sb.length - 1)
            return if (sb.isEmpty()) "gravacao" else sb.toString()
        }

        internal fun findTsSyncOffset(buf: ByteArray, offset: Int, length: Int): Int {
            val end = offset + length
            for (i in offset until end) {
                if (buf[i] != 0x47.toByte()) continue
                if (i + 188 >= end || buf[i + 188] == 0x47.toByte()) {
                    return i - offset
                }
            }
            return -1
        }

        private fun looksLikeHlsUrl(url: String): Boolean {
            val path = url.substringBefore('?').substringBefore('#').lowercase()
            return path.endsWith(".m3u8")
        }

        private fun looksLikeDashUrl(url: String): Boolean {
            val path = url.substringBefore('?').substringBefore('#').lowercase()
            return path.endsWith(".mpd")
        }

        internal fun detectSeparateAudioHls(text: String): Boolean {
            for (raw in text.lineSequence()) {
                val upper = raw.trim().uppercase()
                if (upper.startsWith("#EXT-X-MEDIA") && upper.contains("TYPE=AUDIO") && upper.contains("URI=")) {
                    return true
                }
            }
            return false
        }

        internal fun detectProtectedManifest(text: String): Boolean {
            var isMpd = false
            for (raw in text.lineSequence()) {
                val line = raw.trim().trimStart('\uFEFF')
                if (line.isEmpty()) continue
                val upper = line.uppercase()
                if (upper.startsWith("#EXT-X-SESSION-KEY")) return true
                if (upper.startsWith("#EXT-X-KEY")) {
                    val attrs = upper.substringAfter(':', "")
                    val method = attrs.split(',').firstNotNullOfOrNull { part ->
                        val p = part.trim()
                        if (!p.startsWith("METHOD")) return@firstNotNullOfOrNull null
                        val rhs = p.removePrefix("METHOD").trimStart()
                        if (!rhs.startsWith("=")) return@firstNotNullOfOrNull null
                        rhs.removePrefix("=").trim().trim('"', '\'')
                    }.orEmpty()
                    if (method != "NONE") return true
                }
                if (upper.contains("<MPD")) isMpd = true
                if ((isMpd || upper.contains("URN:MPEG:DASH") || upper.contains("CONTENTPROTECTION")) &&
                    (upper.contains("<CONTENTPROTECTION") || upper.contains("CONTENTPROTECTION"))
                ) {
                    return true
                }
            }
            return false
        }

        private fun isHlsSegmentUrl(url: String): Boolean {
            val path = url.substringBefore('?').substringBefore('#').lowercase()
            return path.endsWith(".m4s")
        }

        private fun looksLikeTsStream(url: String, buf: ByteArray, offset: Int, length: Int): Boolean {
            val path = url.substringBefore('?').substringBefore('#').lowercase()
            if (path.endsWith(".ts") || path.contains("/live/")) return true
            return length > 0 && buf[offset] == 0x47.toByte()
        }

        private fun guessSegmentExt(uri: String): String {
            val path = uri.substringBefore('?').substringBefore('#').lowercase()
            return when {
                path.endsWith(".m4s") -> ".m4s"
                path.endsWith(".mp4") -> ".mp4"
                path.endsWith(".aac") -> ".aac"
                else -> ".ts"
            }
        }

        private fun guessContainerExt(uri: String): String {
            val path = uri.substringBefore('?').substringBefore('#').lowercase()
            return when {
                path.endsWith(".mp4") || path.endsWith(".m4v") -> "mp4"
                path.endsWith(".mkv") -> "mkv"
                path.endsWith(".webm") -> "webm"
                else -> "ts"
            }
        }

        private fun extractAttrUri(line: String): String? {
            val idx = line.indexOf("URI=\"", ignoreCase = true)
            if (idx < 0) return null
            val start = idx + 5
            val end = line.indexOf('"', start)
            return if (end > start) line.substring(start, end) else null
        }

        private fun resolveUri(base: URI, rel: String): String? = runCatching {
            base.resolve(rel.trim()).toString()
        }.getOrNull()

        private data class ParsedHls(
            val segments: List<Pair<String, Double>>,
            val ended: Boolean,
            val targetDurationSec: Int,
            val initUri: String?,
        )

        private fun parseMediaPlaylist(baseUrl: String, text: String): ParsedHls {
            val base = runCatching { URI(baseUrl) }.getOrNull()
            val segs = ArrayList<Pair<String, Double>>()
            var dur = 6.0
            var ended = false
            var target = 6
            var initUri: String? = null
            for (raw in text.lineSequence()) {
                val line = raw.trim()
                if (line.isEmpty()) continue
                when {
                    line.startsWith("#EXT-X-ENDLIST", ignoreCase = true) -> ended = true
                    line.startsWith("#EXT-X-TARGETDURATION:", ignoreCase = true) -> {
                        target = line.substringAfter(':').trim().toIntOrNull()?.coerceIn(1, 30) ?: 6
                    }
                    line.startsWith("#EXTINF:", ignoreCase = true) -> {
                        dur = line.substring(8).substringBefore(',').trim().toDoubleOrNull()?.coerceIn(0.5, 300.0) ?: 6.0
                    }
                    line.startsWith("#EXT-X-MAP:", ignoreCase = true) -> {
                        extractAttrUri(line)?.let { u ->
                            initUri = if (base != null) resolveUri(base, u) else u
                        }
                    }
                    !line.startsWith("#") -> {
                        val abs = if (base != null) resolveUri(base, line) else line
                        if (abs != null) segs += abs to dur
                    }
                }
            }
            return ParsedHls(segs, ended, target, initUri)
        }

        private fun pickFirstVariant(baseUrl: String, text: String): String? {
            val base = runCatching { URI(baseUrl) }.getOrNull()
            var nextIsUrl = false
            for (raw in text.lineSequence()) {
                val line = raw.trim()
                if (line.isEmpty()) continue
                if (line.startsWith("#EXT-X-STREAM-INF", ignoreCase = true)) {
                    nextIsUrl = true
                } else if (nextIsUrl && !line.startsWith("#")) {
                    return if (base != null) resolveUri(base, line) else line
                }
            }
            return null
        }
    }
}
