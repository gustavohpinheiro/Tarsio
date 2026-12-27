// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Context
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.TrackGroup
import androidx.media3.common.Tracks
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.TransferListener
import android.net.Uri
import android.view.SurfaceView
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.buffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.shadows.ShadowLooper
import java.io.ByteArrayInputStream
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
class StreamRecorderTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()

    @Test
    fun `alinhamento de pacote TS acha byte 0x47 e slug sanitiza nomes`() {
        val raw = byteArrayOf(1, 2, 3, 0x47, 10, 20)
        assertEquals(3, StreamRecorder.findTsSyncOffset(raw, 0, raw.size))
        assertEquals("canal_hd_1", StreamRecorder.sanitizeSlug("Canal HD #1!!"))
        assertEquals("gravacao", StreamRecorder.sanitizeSlug("!!!"))
    }

    @Test
    fun `TeeDataSource grava fluxo continuo sem abrir segunda requisicao ao provedor`() {
        val server = MockWebServer()
        val payload = ByteArray(512) { idx -> if (idx % 188 == 0) 0x47 else (idx and 0x7f).toByte() }
        val events = ArrayList<Pair<String, String>>()
        val recorder = StreamRecorder(context, OkHttpClient()) { type, body -> events += type to body }

        // Simula DataSource upstream entregando os bytes do player (sem segundo request).
        var openCount = 0
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private val input = ByteArrayInputStream(payload)
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    openCount++
                    currentUri = dataSpec.uri
                    return payload.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input.read(buffer, offset, length)
                override fun getUri(): Uri? = currentUri
                override fun close() { input.close() }
            }
        }

        val startRes = recorder.startActiveTap("rec1", "internal", "Canal Teste", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(startRes.getBoolean("ok"))
        val outPath = startRes.getString("path")

        val ds = recorder.wrapDataSourceFactory(upstreamFactory).createDataSource()
        ds.open(DataSpec(Uri.parse("http://127.0.0.1:${server.port}/live/u/p/1.ts")))
        val buf = ByteArray(256)
        var totalRead = 0
        while (true) {
            val n = ds.read(buf, 0, buf.size)
            if (n < 0) break
            totalRead += n
        }
        ds.close()
        val stopRes = recorder.stop("completed", null)
        assertNotNull(stopRes)
        assertEquals(1, openCount)
        assertEquals(payload.size, totalRead)
        val saved = File(outPath)
        assertTrue(saved.exists())
        assertEquals(payload.size.toLong(), saved.length())
        assertTrue(RecordingStorage.deletePath(context, outPath))
        assertFalse(saved.exists())
        server.shutdown()
    }

    @Test
    fun `HLS grava segmentos baixados pelo player e gera playlist local sem nova conexao`() {
        val recorder = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        val manifest = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nhttp://prov.invalid/seg0.ts\n"
        val segBytes = ByteArray(376) { idx -> if (idx % 188 == 0) 0x47 else 0x55 }

        val files = mapOf(
            "http://prov.invalid/live.m3u8" to manifest.toByteArray(),
            "http://prov.invalid/seg0.ts" to segBytes,
        )
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private var input: ByteArrayInputStream? = null
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    val bytes = files[dataSpec.uri.toString()] ?: ByteArray(0)
                    input = ByteArrayInputStream(bytes)
                    return bytes.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input?.read(buffer, offset, length) ?: -1
                override fun getUri(): Uri? = currentUri
                override fun close() { input?.close() }
            }
        }

        val startRes = recorder.startActiveTap("rechls", "internal", "Canal HLS", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(startRes.getBoolean("ok"))

        val wrapped = recorder.wrapDataSourceFactory(upstreamFactory)
        // 1. Player lê o manifest .m3u8
        val mDs = wrapped.createDataSource()
        mDs.open(DataSpec(Uri.parse("http://prov.invalid/live.m3u8")))
        val buf = ByteArray(1024)
        while (mDs.read(buf, 0, buf.size) >= 0) {}
        mDs.close()

        // 2. Player baixa o segmento .ts
        val sDs = wrapped.createDataSource()
        sDs.open(DataSpec(Uri.parse("http://prov.invalid/seg0.ts")))
        while (sDs.read(buf, 0, buf.size) >= 0) {}
        sDs.close()

        val stopRes = recorder.stop("completed", null)!!
        assertEquals("hls", stopRes.getString("format"))
        val playlistFile = File(stopRes.getString("path"))
        assertTrue(playlistFile.exists())
        val playlistText = playlistFile.readText()
        assertTrue(playlistText.contains("#EXT-X-ENDLIST"))
        assertTrue(playlistText.contains("seg_00000.ts"))
        val hlsFolder = playlistFile.parentFile!!
        // Apagar `index.m3u8` remove toda a pasta `_hls` (inclusive segmentos `seg_*`).
        assertTrue(RecordingStorage.deletePath(context, playlistFile.absolutePath))
        assertFalse(hlsFolder.exists())
    }

    @Test
    fun `gravacao em segundo plano usa apenas 1 requisicao HTTP e para ao atingir limite`() {
        val server = MockWebServer()
        val chunk = ByteArray(2048) { idx -> if (idx % 188 == 0) 0x47 else 0x11 }
        server.enqueue(MockResponse().setResponseCode(200).setBody(okio.Buffer().write(chunk)))
        server.start()

        val doneLatch = CountDownLatch(1)
        val recorder = StreamRecorder(context, OkHttpClient()) { _, body ->
            if (body.contains("\"completed\"") || body.contains("\"stopped\"") || body.contains("\"failed\"")) {
                doneLatch.countDown()
            }
        }
        val res = recorder.startBackground(
            id = "bg1",
            url = server.url("/live/u/p/1.ts").toString(),
            userAgent = "TarsioTest/1",
            storageId = "internal",
            titleHint = "BgCanal",
            maxWriteBytes = 1024L,
            reserveBytes = 1024L * 1024L,
        )
        assertTrue(res.getBoolean("ok"))
        assertTrue(doneLatch.await(30, TimeUnit.SECONDS))
        val deadline = System.currentTimeMillis() + 5000
        while (recorder.isActive() && System.currentTimeMillis() < deadline) {
            Thread.sleep(10)
        }
        assertFalse(recorder.isActive())
        assertEquals(1, server.requestCount)
        val path = res.getString("path")
        assertTrue(RecordingStorage.deletePath(context, path))
        server.shutdown()
    }

    @Test
    fun `stop cancela Call HTTP e aguarda thread de fundo antes de liberar isActive`() {
        val server = MockWebServer()
        val body = okio.Buffer().write(ByteArray(4096) { idx -> if (idx % 188 == 0) 0x47 else 0x22 })
        // Envia resposta lenta/parcial mantendo conexão aberta até cancelamento.
        server.enqueue(MockResponse().setResponseCode(200).setBody(body).throttleBody(64, 500, TimeUnit.MILLISECONDS))
        server.start()

        val events = ArrayList<Pair<String, String>>()
        val recorder = StreamRecorder(context, OkHttpClient()) { type, msg -> events += type to msg }
        val res = recorder.startBackground(
            id = "stopwait",
            url = server.url("/live/u/p/2.ts").toString(),
            userAgent = "TarsioTest/1",
            storageId = "internal",
            titleHint = "StopWait",
            maxWriteBytes = 10L * 1024 * 1024L,
            reserveBytes = 1024L * 1024L,
        )
        assertTrue(res.getBoolean("ok"))
        Thread.sleep(150)
        val stopRes = recorder.stop("stopped", "user_stop")
        assertNotNull(stopRes)
        // Ao retornar de `stop()`, a thread de fundo já fechou o Call e `isActive()` é falso.
        assertFalse(recorder.isActive())
        RecordingStorage.deletePath(context, res.getString("path"))
        server.shutdown()
    }

    @Test
    fun `segmento HLS tardio apos finalizacao nao remove EXT-X-ENDLIST`() {
        val recorder = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        val manifest = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nhttp://prov.invalid/seg0.ts\n#EXTINF:4.0,\nhttp://prov.invalid/seg1.ts\n"
        val segBytes = ByteArray(188) { idx -> if (idx == 0) 0x47 else 0x33 }
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private var input: ByteArrayInputStream? = null
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    val bytes = if (dataSpec.uri.toString().endsWith(".m3u8")) manifest.toByteArray() else segBytes
                    input = ByteArrayInputStream(bytes)
                    return bytes.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input?.read(buffer, offset, length) ?: -1
                override fun getUri(): Uri? = currentUri
                override fun close() { input?.close() }
            }
        }
        val wrapped = recorder.wrapDataSourceFactory(upstreamFactory)
        val buf = ByteArray(512)
        val mDs = wrapped.createDataSource()
        mDs.open(DataSpec(Uri.parse("http://prov.invalid/late.m3u8")))
        while (mDs.read(buf, 0, buf.size) >= 0) {}
        mDs.close()

        assertTrue(recorder.startActiveTap("reclate", "internal", "LateHls", 10L * 1024 * 1024, 1024L * 1024).getBoolean("ok"))
        // Conclui o seg0 para criar index.m3u8 antes do stop().
        val s0 = wrapped.createDataSource()
        s0.open(DataSpec(Uri.parse("http://prov.invalid/seg0.ts")))
        while (s0.read(buf, 0, buf.size) >= 0) {}
        s0.close()

        // Abre seg1 ainda durante a gravação, mas só fecha depois de stop().
        val s1 = wrapped.createDataSource()
        s1.open(DataSpec(Uri.parse("http://prov.invalid/seg1.ts")))
        s1.read(buf, 0, 100)

        val stopRes = recorder.stop("stopped", null)!!
        while (s1.read(buf, 0, buf.size) >= 0) {}
        s1.close()

        val playlist = File(stopRes.getString("path"))
        assertTrue(playlist.exists())
        val playlistText = playlist.readText()
        assertTrue(playlistText.contains("#EXT-X-ENDLIST"))
        assertFalse(playlistText.contains("seg_00001.ts"))
        assertTrue(RecordingStorage.deletePath(context, playlist.absolutePath))
    }

    @Test
    fun `recusa playlist cifrada e DRM tanto antes quanto em segundo plano`() {
        assertTrue(StreamRecorder.detectProtectedManifest("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://k\"\n"))
        assertTrue(StreamRecorder.detectProtectedManifest("#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES\n"))
        assertTrue(StreamRecorder.detectProtectedManifest("<MPD><Period><AdaptationSet><ContentProtection/></AdaptationSet></Period></MPD>"))
        assertFalse(StreamRecorder.detectProtectedManifest("#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:4,\nseg.ts\n"))

        // Tap ativo recusa se manifest do player tiver EXT-X-KEY.
        val encManifest = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://k.invalid/key\"\n#EXTINF:4.0,\nhttp://prov.invalid/s.ts\n"
        val events = ArrayList<Pair<String, String>>()
        val recorder = StreamRecorder(context, OkHttpClient()) { type, msg -> events += type to msg }
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private val input = ByteArrayInputStream(encManifest.toByteArray())
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    return encManifest.length.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input.read(buffer, offset, length)
                override fun getUri(): Uri? = currentUri
                override fun close() { input.close() }
            }
        }
        val mDs = recorder.wrapDataSourceFactory(upstreamFactory).createDataSource()
        mDs.open(DataSpec(Uri.parse("http://prov.invalid/drm.m3u8")))
        val buf = ByteArray(1024)
        while (mDs.read(buf, 0, buf.size) >= 0) {}
        mDs.close()

        val refused = recorder.startActiveTap("recdrm", "internal", "Canal DRM", 10L * 1024 * 1024, 1024L * 1024)
        assertFalse(refused.getBoolean("ok"))
        assertEquals("drm_protected", refused.getString("error"))

        // Em segundo plano também recusa playlist cifrada.
        recorder.resetPlaybackDrm()
        val server = MockWebServer()
        server.enqueue(MockResponse().setResponseCode(200).addHeader("Content-Type", "application/vnd.apple.mpegurl").setBody(encManifest))
        server.start()
        val doneLatch = CountDownLatch(1)
        val recBg = StreamRecorder(context, OkHttpClient()) { _, body ->
            if (body.contains("\"drm_protected\"")) doneLatch.countDown()
        }
        val bgRes = recBg.startBackground("bgdrm", server.url("/drm.m3u8").toString(), "UA", "internal", "DRM", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(bgRes.getBoolean("ok"))
        assertTrue(doneLatch.await(5, TimeUnit.SECONDS))
        server.shutdown()
    }

    @Test
    fun `se await do stop expirar isActive continua true ate thread terminar e evento final so sai apos fechar resposta`() {
        val bodyClosed = java.util.concurrent.atomic.AtomicBoolean(false)
        val releaseRead = CountDownLatch(1)
        val readingStarted = CountDownLatch(1)
        val finalizedAfterClose = java.util.concurrent.atomic.AtomicBoolean(false)

        val blockingClient = OkHttpClient.Builder()
            .addInterceptor { chain ->
                val req = chain.request()
                val rawBody = object : okhttp3.ResponseBody() {
                    override fun contentType() = null
                    override fun contentLength() = -1L
                    override fun source(): okio.BufferedSource {
                        val s = object : okio.Source {
                            private var sent = false
                            override fun read(sink: okio.Buffer, byteCount: Long): Long {
                                if (!sent) {
                                    sent = true
                                    val pkt = ByteArray(188) { idx -> if (idx == 0) 0x47 else 0x11 }
                                    sink.write(pkt)
                                    return 188L
                                }
                                readingStarted.countDown()
                                releaseRead.await(3, TimeUnit.SECONDS)
                                return -1L
                            }
                            override fun timeout() = okio.Timeout.NONE
                            override fun close() { bodyClosed.set(true) }
                        }
                        return s.buffer()
                    }
                }
                okhttp3.Response.Builder()
                    .request(req)
                    .protocol(okhttp3.Protocol.HTTP_1_1)
                    .code(200)
                    .message("OK")
                    .body(rawBody)
                    .build()
            }
            .build()

        val doneLatch = CountDownLatch(1)
        val recorder = StreamRecorder(context, blockingClient) { _, body ->
            if (body.contains("\"stopped\"")) {
                finalizedAfterClose.set(bodyClosed.get())
                doneLatch.countDown()
            }
        }
        val res = recorder.startBackground("slow1", "http://prov.invalid/live.ts", "UA", "internal", "Slow", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(res.getBoolean("ok"))
        assertTrue(readingStarted.await(3, TimeUnit.SECONDS))

        // `awaitTimeoutMs = 40`: expira antes da thread soltar `releaseRead`, logo `isActive()` NÃO pode liberar!
        val stopEarly = recorder.stop("stopped", "user", awaitTimeoutMs = 40L)
        assertEquals("stopping", stopEarly?.getString("status"))
        assertTrue(recorder.isActive())

        // Agora libera a thread de leitura: resposta fecha, evento final dispara e `isActive()` cai para falso.
        releaseRead.countDown()
        assertTrue(doneLatch.await(3, TimeUnit.SECONDS))
        Thread.sleep(30)
        assertTrue(finalizedAfterClose.get())
        assertFalse(recorder.isActive())
        RecordingStorage.deletePath(context, res.getString("path"))
    }

    @Test
    fun `TapDataSink avanca position em leitura sequencial aberta no meio do VOD sem disparar seek_interrupt`() {
        val payload = ByteArray(564) { idx -> if (idx % 188 == 0) 0x47 else 0x2a }
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private val input = ByteArrayInputStream(payload)
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    return payload.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input.read(buffer, offset, length)
                override fun getUri(): Uri? = currentUri
                override fun close() { input.close() }
            }
        }
        val events = ArrayList<String>()
        val recorder = StreamRecorder(context, OkHttpClient()) { _, body -> events += body }
        val startRes = recorder.startActiveTap("vodmid", "internal", "VodMeio", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(startRes.getBoolean("ok"))

        val ds = recorder.wrapDataSourceFactory(upstreamFactory).createDataSource()
        ds.open(DataSpec(Uri.parse("http://prov.invalid/movie/1.ts"), 188L, -1L))
        val chunk = ByteArray(188)
        while (ds.read(chunk, 0, chunk.size) >= 0) {}
        ds.close()
        val stopRes = recorder.stop("completed", null)!!
        assertEquals("completed", stopRes.getString("status"))
        assertEquals(payload.size.toLong(), stopRes.getLong("sizeBytes"))
        assertFalse("events=$events", events.any { it.contains("\"reason\":\"seek_interrupt\"") })
        assertTrue(RecordingStorage.deletePath(context, startRes.getString("path")))
    }

    @Test
    fun `HLS recusa audio separado e interrompe ao trocar de variante para nao misturar segmentos`() {
        // 1. Master com #EXT-X-MEDIA TYPE=AUDIO,URI=... é recusado.
        val sepManifest = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"PT\",URI=\"audio.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO=\"aac\"\nvideo.m3u8\n"
        assertTrue(StreamRecorder.detectSeparateAudioHls(sepManifest))
        val recSep = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        recSep.onHlsManifest("http://prov.invalid/master.m3u8", sepManifest)
        val sepRes = recSep.startActiveTap("sep", "internal", "SepAudio", 10L * 1024 * 1024, 1024L * 1024)
        assertFalse(sepRes.getBoolean("ok"))
        assertEquals("hls_separate_audio", sepRes.getString("error"))

        // 2. Troca de variante (playlist A -> playlist B) interrompe mantendo só a variante A íntegra.
        val m720 = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nhttp://prov.invalid/720_0.ts\n"
        val m1080 = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nhttp://prov.invalid/1080_1.ts\n"
        val seg = ByteArray(188) { idx -> if (idx == 0) 0x47 else 0x77 }
        val map = mapOf(
            "http://prov.invalid/720.m3u8" to m720.toByteArray(),
            "http://prov.invalid/1080.m3u8" to m1080.toByteArray(),
            "http://prov.invalid/720_0.ts" to seg,
            "http://prov.invalid/1080_1.ts" to seg,
        )
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private var input: ByteArrayInputStream? = null
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    val bytes = map[dataSpec.uri.toString()] ?: ByteArray(0)
                    input = ByteArrayInputStream(bytes)
                    return bytes.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input?.read(buffer, offset, length) ?: -1
                override fun getUri(): Uri? = currentUri
                override fun close() { input?.close() }
            }
        }
        val recAbr = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        val wrapped = recAbr.wrapDataSourceFactory(upstreamFactory)
        val buf = ByteArray(512)
        for (u in listOf("http://prov.invalid/720.m3u8", "http://prov.invalid/1080.m3u8")) {
            val d = wrapped.createDataSource()
            d.open(DataSpec(Uri.parse(u)))
            while (d.read(buf, 0, buf.size) >= 0) {}
            d.close()
        }
        val abrRes = recAbr.startActiveTap("abr", "internal", "AbrCanal", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(abrRes.getBoolean("ok"))
        val d0 = wrapped.createDataSource()
        d0.open(DataSpec(Uri.parse("http://prov.invalid/720_0.ts")))
        while (d0.read(buf, 0, buf.size) >= 0) {}
        d0.close()
        val d1 = wrapped.createDataSource()
        d1.open(DataSpec(Uri.parse("http://prov.invalid/1080_1.ts")))
        while (d1.read(buf, 0, buf.size) >= 0) {}
        d1.close()
        Thread.sleep(60)
        assertFalse(recAbr.isActive())
        val playlistFile = File(File(RecordingStorage.resolveRoot(context, "internal").dir, "abrcanal_abr_hls"), "index.m3u8")
        if (playlistFile.exists()) {
            val text = playlistFile.readText()
            assertTrue(text.contains("seg_00000.ts"))
            assertFalse(text.contains("seg_00001.ts"))
            RecordingStorage.deletePath(context, playlistFile.absolutePath)
        }
    }

    @androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
    @Test
    fun `NativePlayer fixa variante de video atual durante gravacao via tap e libera ABR ao parar`() {
        val np = NativePlayer(
            context = context,
            surface = SurfaceView(context),
            http = OkHttpClient(),
            emit = {},
            moveSurface = { _, _, _, _ -> },
            viewWidth = { 1920 },
            exit = {},
        )
        try {
            np.playerOpen(1, "http://127.0.0.1/master.m3u8", "{}")
            ShadowLooper.idleMainLooper()

            val f720 = Format.Builder().setId("720").setSampleMimeType("video/avc").setWidth(1280).setHeight(720).setAverageBitrate(1_500_000).build()
            val f1080 = Format.Builder().setId("1080").setSampleMimeType("video/avc").setWidth(1920).setHeight(1080).setAverageBitrate(4_000_000).build()
            val group = TrackGroup("vid", f720, f1080)
            val tracks = Tracks(
                listOf(
                    Tracks.Group(
                        group,
                        true,
                        intArrayOf(C.FORMAT_HANDLED, C.FORMAT_HANDLED),
                        booleanArrayOf(false, true),
                    ),
                ),
            )

            assertTrue(np.currentVideoOverridesForTest().isEmpty())
            val started = org.json.JSONObject(np.recStartActive("tapabr", "internal", "AbrLive", 10_000_000.0, 1_000_000.0))
            assertTrue(started.getBoolean("ok"))
            ShadowLooper.idleMainLooper()
            assertTrue(np.lockVideoVariantFromTracks(tracks))

            val locked = np.currentVideoOverridesForTest()
            assertEquals(1, locked.size)
            assertEquals(group, locked[0].mediaTrackGroup)
            assertEquals(listOf(1), locked[0].trackIndices)

            np.recStop("stopped", "user")
            ShadowLooper.idleMainLooper()
            assertTrue(np.currentVideoOverridesForTest().isEmpty())
        } finally {
            np.release()
        }
    }

    @Test
    fun `bloqueia caminho file fora da pasta de gravacoes`() {
        assertNull(RecordingStorage.resolveAllowedFile(context, "file:///etc/passwd"))
        val roots = RecordingStorage.listRoots(context)
        assertTrue(roots.isNotEmpty())
        val inside = File(roots.first().dir, "teste.ts")
        assertNotNull(RecordingStorage.resolveAllowedFile(context, "file://${inside.absolutePath}"))
    }
}
