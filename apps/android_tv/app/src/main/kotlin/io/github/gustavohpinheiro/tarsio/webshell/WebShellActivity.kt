// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.annotation.SuppressLint
import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.graphics.Bitmap
import android.net.Uri
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import java.util.concurrent.TimeUnit
import okhttp3.OkHttpClient

/**
 * PROTÓTIPO: o Android com a MESMA interface web do app Samsung (build de `apps/tizen_web` nos assets).
 *
 *  - `WebView` transparente por cima; o vídeo é uma `SurfaceView` por baixo, controlada pela ponte
 *    `window.TarsioNative` ([NativePlayer]), igual ao modelo do AVPlay.
 *  - Rede sem CORS: `/__proxy?url=` atendido por [NativeProxy] (OkHttp em fluxo).
 *  - Teclas que o WebView não entrega à página (mídia, canal, cores, menu) e o Voltar vão por `window.__tnKey`.
 *
 * Isolado do app Compose: Activity própria, a única com ícone no lançador.
 */
open class WebShellActivity : ComponentActivity() {
    private lateinit var root: FrameLayout
    private lateinit var videoHost: FrameLayout
    private lateinit var video: SurfaceView
    protected lateinit var web: WebView
    private lateinit var player: NativePlayer
    private lateinit var voice: VoiceController
    private lateinit var windowBridge: WindowBridge
    private val assets by lazy { WebAssets(applicationContext.assets) }
    private val proxy by lazy {
        val economy = DeviceProfile.of(this) == "economy"
        NativeProxy(imageCacheDir = java.io.File(cacheDir, "img_proxy"), imageCacheMaxBytes = if (economy) 24L * 1024 * 1024 else 64L * 1024 * 1024)
    }
    private val t0 = SystemClock.uptimeMillis()

    /** A página atual foi aberta na origem do app (`appassets`)? As pontes só respondem a ela. */
    @Volatile private var trustedPage = false
    protected fun isTrusted(): Boolean = trustedPage

    /** Gancho do casco fino: roda na thread principal antes de abrir vídeo local (encerra a transmissão Chromecast). */
    protected var beforeLocalPlay: (() -> Unit) -> Unit = { it() }

    /** Para o vídeo local já (usado antes de entregar o stream ao Chromecast). Thread principal. */
    protected fun stopLocalVideo() { player.release() }

    /** Entrega código JavaScript à página (thread principal), só se ela for a do app. */
    protected fun runInPage(js: String) { if (trustedPage) web.evaluateJavascript(js, null) }

    @SuppressLint("SetJavaScriptEnabled", "JavascriptInterface")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setBackgroundDrawable(null)
        root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        videoHost = FrameLayout(this).apply {
            clipChildren = true
            clipToPadding = true
        }
        video = SurfaceView(this)
        videoHost.addView(video, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(videoHost, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        val debuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        if (debuggable) WebView.setWebContentsDebuggingEnabled(true)

        web = WebView(this).apply {
            setBackgroundColor(Color.TRANSPARENT)
            overScrollMode = View.OVER_SCROLL_NEVER
            isFocusable = true
            isFocusableInTouchMode = true
            // na TV a página conta em pixels da tela; no celular e no tablet, em pixels da densidade do aparelho
            if (!DeviceProfile.isTouch(this@WebShellActivity)) setInitialScale(100)
            settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                mediaPlaybackRequiresUserGesture = false
                mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
                allowFileAccess = false
                allowContentAccess = false
                cacheMode = WebSettings.LOAD_DEFAULT
                useWideViewPort = true
                loadWithOverviewMode = false
                setSupportZoom(false)
                setSupportMultipleWindows(false)
                javaScriptCanOpenWindowsAutomatically = false
            }
            webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                    val u = request.url
                    if (u.scheme == "https" && u.host == "appassets.androidplatform.net") {
                        if (NativeProxy.isProxy(u)) return proxy.handle(request)
                        return assets.open(u.path.orEmpty())
                            ?: WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), "".byteInputStream())
                    }
                    return null
                }

                // nada de navegar para fora do app: a página só abre o próprio `appassets`
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = !isAppUri(request.url)

                @Suppress("OVERRIDE_DEPRECATION")
                override fun shouldOverrideUrlLoading(view: WebView, url: String): Boolean = !isAppUri(Uri.parse(url))

                override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
                    trustedPage = isAppUri(Uri.parse(url))
                    if (::windowBridge.isInitialized) windowBridge.resetImmersive()
                }

                // o renderizador foi morto (pouca memória): recria a tela em vez de derrubar o app
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    trustedPage = false
                    // no máximo 3 recriações em 60 s; depois disso desiste (sem laço de reinício) e fecha a tela
                    val now = SystemClock.uptimeMillis()
                    renderGoneTimes.removeAll { now - it > 60_000 }
                    renderGoneTimes.add(now)
                    Log.w(TAG, "renderizador encerrado (crash=${detail.didCrash()}); vez ${renderGoneTimes.size}")
                    if (renderGoneTimes.size > 3) runOnUiThread { finishAndRemoveTask() }
                    else web.postDelayed({ recreate() }, 500L * renderGoneTimes.size)
                    return true
                }

                override fun onPageFinished(view: WebView, url: String) {
                    Log.i(TAG, "page finished after ${SystemClock.uptimeMillis() - t0} ms: $url")
                }
            }
        }
        root.addView(web, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        setContentView(root)

        val http = OkHttpClient.Builder().connectTimeout(15, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()
        player = NativePlayer(
            context = this,
            surface = video,
            http = http,
            emit = { json -> web.evaluateJavascript("window.__tnNative&&window.__tnNative.onPlayer&&window.__tnNative.onPlayer($json)", null) },
            moveSurface = { x, y, w, h ->
                val lp = FrameLayout.LayoutParams(w.coerceAtLeast(1), h.coerceAtLeast(1))
                lp.leftMargin = x
                lp.topMargin = y
                video.layoutParams = lp
            },
            viewWidth = { web.width },
            exit = { finishAndRemoveTask() },
            trusted = { trustedPage },
            beforeOpen = { proceed -> beforeLocalPlay(proceed) },
            holdBackground = { holdNativeBackground() },
            clipSurface = { sx, sy, sw, sh, bx, by, bw, bh ->
                val p = surfacePlacement(sx, sy, sw, sh, bx, by, bw, bh)
                val hostLp = FrameLayout.LayoutParams(p.boxW, p.boxH)
                hostLp.leftMargin = p.boxX
                hostLp.topMargin = p.boxY
                videoHost.layoutParams = hostLp
                val childLp = FrameLayout.LayoutParams(p.childW, p.childH)
                childLp.leftMargin = p.childX
                childLp.topMargin = p.childY
                video.layoutParams = childLp
                video.clipBounds = if (p.clipLeft != null) {
                    android.graphics.Rect(p.clipLeft, p.clipTop!!, p.clipRight!!, p.clipBottom!!)
                } else null
            },
        )
        web.addJavascriptInterface(player, "TarsioNative")
        windowBridge = WindowBridge(window, root) { trustedPage }
        windowBridge.fitInsets()
        web.addJavascriptInterface(windowBridge, "TarsioWindow")
        // voz (ditado pelo reconhecedor do sistema) e teclado do sistema; a página só recebe o texto
        voice = VoiceController(this, { web }) { id, outcome -> web.evaluateJavascript(VoiceJs.result(id, outcome), null) }
        web.addJavascriptInterface(VoiceBridge({ trustedPage }, voice) { run -> runOnUiThread(run) }, "TarsioVoice")
        onWebReady(web)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                // a página decide (fecha modal, sobe de tela...); `false` na raiz fecha a Activity
                web.evaluateJavascript("window.__tnKey?window.__tnKey(4):false") { r -> if (r != "true") finishAndRemoveTask() }
            }
        })

        // a página nossa já é a confiável antes do primeiro `onPageStarted` (que chega em paralelo ao JS);
        // qualquer navegação para fora é barrada em `shouldOverrideUrlLoading`
        trustedPage = true
        web.loadUrl("${WebAssets.ORIGIN}/index.html")
    }

    /** Gancho do casco fino: instala a ponte do núcleo nativo antes de a página carregar. */
    protected open fun onWebReady(web: WebView) {}

    /** Downloads de fundo do núcleo nativo, que o casco fino para antes de conectar ao provedor. */
    protected open fun holdNativeBackground() {}

    /** Teclas que o WebView não passa à página: viram o código que a interface web já mapeia. */
    private fun forwardedCode(keyCode: Int): Int? = when (keyCode) {
        KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_STOP, KeyEvent.KEYCODE_MEDIA_NEXT,
        KeyEvent.KEYCODE_MEDIA_PREVIOUS, KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> keyCode
        KeyEvent.KEYCODE_MEDIA_PLAY -> 415
        KeyEvent.KEYCODE_MEDIA_PAUSE -> 19
        KeyEvent.KEYCODE_CHANNEL_UP -> 427
        KeyEvent.KEYCODE_CHANNEL_DOWN -> 428
        KeyEvent.KEYCODE_PROG_RED -> 112
        KeyEvent.KEYCODE_PROG_GREEN -> 113
        KeyEvent.KEYCODE_PROG_YELLOW -> 114
        KeyEvent.KEYCODE_PROG_BLUE -> 115
        KeyEvent.KEYCODE_INFO -> 457
        KeyEvent.KEYCODE_GUIDE -> 458
        KeyEvent.KEYCODE_MENU -> 10133
        else -> null
    }

    /**
     * Devolve a memória ao sistema quando o app fica parado: sem isso o Java heap fica com ~20 MB de lixo ainda não
     * coletado (a coleta explícita deixa ~3 MB vivos), o que pesa em TV de 1 GB. Roda uma vez, 4 s depois da última tecla.
     */
    private val idleTrim = Runnable { Runtime.getRuntime().gc() }
    protected fun scheduleIdleTrim() {
        if (ThinDebugHooks.flag("noidle")) return
        root.removeCallbacks(idleTrim)
        root.postDelayed(idleTrim, IDLE_TRIM_MS)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        scheduleIdleTrim()
        // tecla de voz/busca do controle: abre a busca por voz da página (o sistema pode reservá-la ao assistente da TV)
        if (VoiceKeys.isVoiceKey(event.keyCode)) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) web.evaluateJavascript("window.__tnVoiceKey&&window.__tnVoiceKey()", null)
            return true
        }
        val code = forwardedCode(event.keyCode)
        if (code != null) {
            if (event.action == KeyEvent.ACTION_DOWN) web.evaluateJavascript("window.__tnKey&&window.__tnKey($code)", null)
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && ::windowBridge.isInitialized) windowBridge.onWindowFocus()
    }

    override fun onResume() {
        super.onResume()
        player.onActivityResume()
    }

    override fun onPause() {
        player.captureFrame()
        super.onPause()
    }

    override fun onStop() {
        super.onStop()
        voice.onActivityStop()
        web.onPause()
        player.release(keepFrame = true)
    }

    override fun onStart() {
        super.onStart()
        voice.refreshAvailability()
        web.onResume()
    }

    override fun onDestroy() {
        voice.release()
        player.releaseAll()
        root.removeAllViews()
        web.destroy()
        super.onDestroy()
    }

    companion object {
        const val TAG = "TarsioWeb"
        /** Instantes das últimas mortes do renderizador (vale entre recriações da Activity). */
        private val renderGoneTimes = ArrayList<Long>()
        private const val IDLE_TRIM_MS = 4_000L

        fun isAppUri(u: Uri): Boolean = u.scheme == "https" && u.host == "appassets.androidplatform.net" && u.port == -1
    }
}

data class SurfacePlacement(
    val boxX: Int,
    val boxY: Int,
    val boxW: Int,
    val boxH: Int,
    val childX: Int,
    val childY: Int,
    val childW: Int,
    val childH: Int,
    val clipLeft: Int?,
    val clipTop: Int?,
    val clipRight: Int?,
    val clipBottom: Int?,
)

/** Calcula a posição da `SurfaceView` dentro do contêiner da caixa e o recorte que impede o zoom de vazar. */
fun surfacePlacement(sx: Int, sy: Int, sw: Int, sh: Int, bx: Int, by: Int, bw: Int, bh: Int): SurfacePlacement {
    val boxW = bw.coerceAtLeast(1)
    val boxH = bh.coerceAtLeast(1)
    val childW = sw.coerceAtLeast(1)
    val childH = sh.coerceAtLeast(1)
    val childX = sx - bx
    val childY = sy - by
    val overflows = sx < bx || sy < by || sx + sw > bx + bw || sy + sh > by + bh
    return if (overflows) {
        SurfacePlacement(
            boxX = bx,
            boxY = by,
            boxW = boxW,
            boxH = boxH,
            childX = childX,
            childY = childY,
            childW = childW,
            childH = childH,
            clipLeft = (bx - sx).coerceAtLeast(0),
            clipTop = (by - sy).coerceAtLeast(0),
            clipRight = ((bx + bw) - sx).coerceAtMost(childW),
            clipBottom = ((by + bh) - sy).coerceAtMost(childH),
        )
    } else {
        SurfacePlacement(bx, by, boxW, boxH, childX, childY, childW, childH, null, null, null, null)
    }
}
