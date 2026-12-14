package io.github.gustavohpinheiro.tarsio.relay

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.gustavohpinheiro.tarsio.core.KeystoreSecretStore
import java.net.URI
import java.util.concurrent.TimeUnit
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONObject

class RelayClient(context: Context, private val base: String, private val receive: (JSONObject) -> Unit) {
    private val prefs = context.getSharedPreferences("tarsio_relay", Context.MODE_PRIVATE)
    private val vault = KeystoreSecretStore(context)
    private val handler = Handler(Looper.getMainLooper())
    private val client = OkHttpClient.Builder().pingInterval(30, TimeUnit.SECONDS).build()
    private var socket: WebSocket? = null
    private var decoder: RelayCrypto? = null
    private var foreground = false
    private var generation = 0
    private var delay = 1000L
    val enabled: Boolean = runCatching { URI(base).let { it.scheme == "https" && it.host != null && it.userInfo == null && (it.path.isNullOrEmpty() || it.path == "/") && it.query == null && it.fragment == null } }.getOrDefault(false)
    var paired by mutableStateOf(false); private set
    private val retry = Runnable { connect() }

    init {
        if (enabled) {
            val room = prefs.getString("room", null)
            val last = prefs.getLong("last", 0L)
            val secret = vault.get("relay:secret")
            if (room != null && secret != null && System.currentTimeMillis() - last < TTL) {
                runCatching { decoder = newDecoder(unb64(secret)); paired = true }.onFailure { clear() }
            } else clear()
        }
    }
    fun start() { foreground = true; connect() }
    fun stop() { foreground = false; disconnect() }
    fun create(): String {
        revoke()
        val seed = randomBytes(32); val room = b64(randomBytes(24)); val secret = pairSecret(seed)
        check(vault.set("relay:secret", b64(secret)))
        prefs.edit().putString("room", room).putLong("last", System.currentTimeMillis()).apply()
        decoder = newDecoder(secret); paired = true; connect()
        return base.trimEnd('/') + "/#room=$room&key=${b64(seed)}"
    }
    fun revoke() { socket?.send("revoke"); disconnect(); clear() }
    private fun clear() { vault.delete("relay:secret"); prefs.edit().clear().apply(); paired = false; decoder = null }
    private fun newDecoder(secret: ByteArray): RelayCrypto {
        val data = JSONObject(prefs.getString("received", "{}") ?: "{}")
        val seen = mutableMapOf<String, Long>()
        data.keys().forEach { key -> seen[key] = data.getLong(key) }
        return RelayCrypto(secret, seen) { received -> check(prefs.edit().putString("received", JSONObject(received).toString()).commit()) }
    }
    private fun disconnect() {
        generation++; handler.removeCallbacks(retry); socket?.close(1000, ""); socket = null
    }
    private fun connect() {
        if (!enabled || !foreground || !paired || socket != null) return
        if (System.currentTimeMillis() - prefs.getLong("last", 0L) >= TTL) { revoke(); return }
        val room = prefs.getString("room", null) ?: return
        val url = base.replaceFirst("https://", "wss://").trimEnd('/') + "/room/$room?role=tv"
        val epoch = ++generation
        socket = client.newWebSocket(Request.Builder().url(url).build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { handler.post { if (epoch == generation) delay = 1000 } }
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                val msg = runCatching { decoder?.decrypt(bytes.toByteArray()) }.getOrNull() ?: return
                handler.post {
                    if (epoch == generation && paired) {
                        prefs.edit().putLong("last", System.currentTimeMillis()).apply(); receive(msg)
                    }
                }
            }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(code, reason) }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { disconnected(epoch) }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) { disconnected(epoch) }
        })
    }
    private fun disconnected(epoch: Int) { handler.post {
        if (epoch != generation) return@post
        socket = null
        if (foreground && paired) { handler.postDelayed(retry, delay); delay = (delay * 2).coerceAtMost(30000) }
    } }
    private companion object { const val TTL = 90L * 24 * 60 * 60 * 1000 }
}
