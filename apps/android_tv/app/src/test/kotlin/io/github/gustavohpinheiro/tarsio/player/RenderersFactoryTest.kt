package io.github.gustavohpinheiro.tarsio.player

import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.Metadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.decoder.ffmpeg.ExperimentalFfmpegVideoRenderer
import androidx.media3.decoder.ffmpeg.FfmpegAudioRenderer
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.RendererCapabilities
import androidx.media3.exoplayer.audio.AudioCapabilities
import androidx.media3.exoplayer.audio.AudioRendererEventListener
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.metadata.MetadataOutput
import androidx.media3.exoplayer.text.TextOutput
import androidx.media3.exoplayer.video.VideoRendererEventListener
import io.github.gustavohpinheiro.tarsio.webshell.NativePlayer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * a fábrica de renderizadores liga as extensões (FFmpeg) com o decodificador do aparelho
 * preferido, usa o mesmo sink (e os processadores do ) e respeita a preferência de passthrough.
 */
@UnstableApi
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class RenderersFactoryTest {
    private val context: Context
        get() = RuntimeEnvironment.getApplication()

    private fun renderers(factory: DefaultRenderersFactory): List<Renderer> {
        val handler = Handler(Looper.getMainLooper())
        return factory.createRenderers(
            handler,
            object : VideoRendererEventListener {},
            object : AudioRendererEventListener {},
            object : TextOutput {
                override fun onCues(cueGroup: CueGroup) {}
            },
            object : MetadataOutput {
                override fun onMetadata(metadata: Metadata) {}
            },
        ).toList()
    }

    private fun audio(list: List<Renderer>) = list.filter { it.trackType == C.TRACK_TYPE_AUDIO }

    @Test
    fun `liga a extensao FFmpeg depois do decodificador do aparelho`() {
        val audio = audio(renderers(TarsioRenderersFactory(context)))
        val ffmpeg = audio.indexOfFirst { it is FfmpegAudioRenderer }
        val device = audio.indexOfFirst { it.name == "MediaCodecAudioRenderer" }
        assertTrue("renderizador FFmpeg ausente: ${audio.map { it.name }}", ffmpeg >= 0)
        assertTrue("MediaCodecAudioRenderer ausente: ${audio.map { it.name }}", device >= 0)
        // EXTENSION_RENDERER_MODE_ON: o decodificador do aparelho tem prioridade; o FFmpeg vem depois
        assertTrue("o aparelho deve vir antes do FFmpeg: ${audio.map { it.name }}", device < ffmpeg)
    }

    @Test
    fun `o FFmpeg nao decodifica video e e carregado para audio`() {
        val all = renderers(TarsioRenderersFactory(context))
        val h264 = Format.Builder().setSampleMimeType(MimeTypes.VIDEO_H264).setWidth(1920).setHeight(1080).build()
        all.filterIsInstance<ExperimentalFfmpegVideoRenderer>().forEach {
            assertEquals(C.FORMAT_UNSUPPORTED_TYPE, RendererCapabilities.getFormatSupport(it.supportsFormat(h264)))
        }
        val ffmpeg = audio(all).filterIsInstance<FfmpegAudioRenderer>()
        assertEquals(1, ffmpeg.size)
        assertEquals("FfmpegAudioRenderer", ffmpeg[0].name)
        // sem libffmpegJNI.so compilada para host Windows/Linux na JVM, FfmpegLibrary fica indisponivel e recusa sem lancar
        val ac3 = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_AC3).setChannelCount(6).setSampleRate(48_000).build()
        assertEquals(C.FORMAT_UNSUPPORTED_TYPE, RendererCapabilities.getFormatSupport(ffmpeg[0].supportsFormat(ac3)))
    }

    @Test
    fun `modo de extensao ligado so por esta fabrica`() {
        // a fábrica padrão (EXTENSION_RENDERER_MODE_OFF) não carrega o FFmpeg: prova que o ligar vem da nossa fábrica
        val semExtensao = renderers(DefaultRenderersFactory(context))
        assertTrue(semExtensao.none { it is FfmpegAudioRenderer })
        assertTrue(renderers(TarsioRenderersFactory(context)).any { it is FfmpegAudioRenderer })
    }

    @Test
    fun `passthrough ligado deixa o aparelho decidir e desligado fixa PCM`() {
        assertNull(TarsioRenderersFactory(context).capabilitiesOverride())
        assertNull(TarsioRenderersFactory(context, passthrough = true).capabilitiesOverride())
        val fixed = TarsioRenderersFactory(context, passthrough = false).capabilitiesOverride()
        assertNotNull(fixed)
        assertSame(AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES, fixed)
        assertFalse(fixed!!.supportsEncoding(C.ENCODING_AC3))
        assertFalse(fixed.supportsEncoding(C.ENCODING_E_AC3))
        assertFalse(fixed.supportsEncoding(C.ENCODING_DTS))
        assertTrue(fixed.supportsEncoding(C.ENCODING_PCM_16BIT))
    }

    @Test
    fun `sink com passthrough desligado recusa AC-3, E-AC-3 e DTS direto e aceita PCM para o processador do `() {
        val processor = TarsioAudioProcessor()
        val off = TarsioRenderersFactory(context, listOf<AudioProcessor>(processor), passthrough = false)
        val sink = off.buildAudioSink(context, enableFloatOutput = false, enableAudioTrackPlaybackParams = false)
        assertTrue(sink is DefaultAudioSink)
        for (mime in listOf(MimeTypes.AUDIO_AC3, MimeTypes.AUDIO_E_AC3, MimeTypes.AUDIO_DTS)) {
            val encoded = Format.Builder().setSampleMimeType(mime).setChannelCount(6).setSampleRate(48_000).build()
            // sem passthrough o sink não aceita fluxo comprimido cru: só PCM (que o FFmpeg/MediaCodec entregam decodificado)
            assertEquals(mime, AudioSink.SINK_FORMAT_UNSUPPORTED, sink.getFormatSupport(encoded))
        }
        val pcm = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_RAW).setPcmEncoding(C.ENCODING_PCM_16BIT)
            .setChannelCount(2).setSampleRate(48_000).build()
        assertTrue(sink.supportsFormat(pcm))
    }

    @Test
    fun `sink com passthrough ligado usa as capacidades do aparelho sem travar o build`() {
        val on = TarsioRenderersFactory(context, listOf(TarsioAudioProcessor()), passthrough = true)
        val sink = on.buildAudioSink(context, enableFloatOutput = false, enableAudioTrackPlaybackParams = false)
        assertTrue(sink is DefaultAudioSink)
        val pcm = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_RAW).setPcmEncoding(C.ENCODING_PCM_16BIT)
            .setChannelCount(2).setSampleRate(48_000).build()
        assertTrue(sink.supportsFormat(pcm))
    }

    @Test
    fun `renderizador de audio usa o sink da fabrica`() {
        // o FFmpeg e o MediaCodec recebem o mesmo sink criado aqui (com os processadores): um sink por createRenderers
        val factory = object : TarsioRenderersFactory(context, listOf(TarsioAudioProcessor())) {
            var built = 0
            override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioTrackPlaybackParams: Boolean): AudioSink {
                built++
                return super.buildAudioSink(context, enableFloatOutput, enableAudioTrackPlaybackParams)
            }
        }
        val list = renderers(factory)
        assertEquals(1, factory.built)
        assertTrue(audio(list).size >= 2)
    }

    @Test
    fun `NativePlayer le a preferencia de passthrough do JSON sem quebrar o padrao`() {
        assertFalse(NativePlayer.parsePassthrough("""{"passthrough":false}"""))
        assertTrue(NativePlayer.parsePassthrough("""{"passthrough":true}"""))
        assertTrue(NativePlayer.parsePassthrough("""{}"""))
        assertTrue(NativePlayer.parsePassthrough("invalido"))
    }
}
