// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.relay

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.gustavohpinheiro.tarsio.core.KeystoreSecretStore
import java.net.URI
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONObject
import org.json.JSONArray
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeout

class RelayClient(context: Context, private val base: String, private val receive: (JSONObject) -> Unit) {
    private val prefs = context.getSharedPreferences("tarsio_relay", Context.MODE_PRIVATE)
    private val vault = KeystoreSecretStore(context)
    private val handler = Handler(Looper.getMainLooper())
    private val client = OkHttpClient.Builder().pingInterval(30, TimeUnit.SECONDS).build()
    private var socket: WebSocket? = null
    private var decoder: RelayCrypto? = null
    private var token = ""
    private var revokeToken = ""
    private var registration: CompletableDeferred<Unit>? = null
    private var foreground = false
    private var generation = 0
    private var delay = 1000L
    val enabled: Boolean = runCatching { URI(base).let { it.scheme == "https" && it.host != null && it.userInfo == null && (it.path.isNullOrEmpty() || it.path == "/") && it.query == null && it.fragment == null } }.getOrDefault(false)
    var paired by mutableStateOf(false); private set
    private val retry = Runnable { connect() }

    init {
        if (enabled) {
            val room = prefs.getString("room", null)
            val last = prefs.getLong("created", 0L)
            val secret = vault.get("relay:secret")
            val revoke = vault.get("relay:revoke")
            if (room != null && secret != null && revoke != null && !relayPairExpired(last, System.currentTimeMillis())) {
                runCatching { val key = unb64(secret); decoder = newDecoder(key); token = entryToken(key); revokeToken = revoke; paired = true }.onFailure { clear() }
            } else clear()
        }
    }
    fun start() { foreground = true; connect() }
    fun stop() { foreground = false; disconnect() }
    suspend fun create(): String {
        revoke()
        val seed = randomBytes(32); val room = b64(randomBytes(24)); val secret = pairSecret(seed)
        check(vault.set("relay:secret", b64(secret)))
        revokeToken = "tv." + b64(randomBytes(32))
        if (!vault.set("relay:revoke", revokeToken)) { clear(); error("Cannot store revocation token") }
        prefs.edit().putString("room", room).putLong("created", System.currentTimeMillis()).apply()
        decoder = newDecoder(secret); token = entryToken(secret); paired = true
        val pending = CompletableDeferred<Unit>(); registration = pending; connect()
        try { withTimeout(15000) { pending.await() } } catch (e: Exception) { revoke(); throw e } finally { registration = null }
        return base.trimEnd('/') + "/#room=$room&key=${b64(seed)}&file=1"
    }
    fun revoke() { if (revokeToken.isNotEmpty()) socket?.send("revoke:$revokeToken"); disconnect(); clear() }
    private fun clear() { vault.delete("relay:secret"); vault.delete("relay:revoke"); prefs.edit().clear().apply(); paired = false; decoder = null; token = ""; revokeToken = "" }
    private fun newDecoder(secret: ByteArray): RelayCrypto {
        val seen = mutableMapOf<String, Long>()
        val saved = prefs.getString("received", "[]") ?: "[]"
        if (saved.startsWith("{")) {
            val old = JSONObject(saved); old.keys().forEach { key -> seen[key] = old.getLong(key) }
        } else {
            val data = JSONArray(saved)
            for (i in 0 until data.length()) { val item = data.getJSONArray(i); seen[item.getString(0)] = item.getLong(1) }
        }
        return RelayCrypto(secret, seen) { received ->
            val items = JSONArray(); received.forEach { (key, count) -> items.put(JSONArray().put(key).put(count)) }
            check(prefs.edit().putString("received", items.toString()).commit())
        }
    }
    private fun disconnect() {
        generation++; handler.removeCallbacks(retry); socket?.close(1000, ""); socket = null
    }
    private fun connect() {
        if (!enabled || !foreground || !paired || socket != null) return
        if (relayPairExpired(prefs.getLong("created", 0L), System.currentTimeMillis())) { revoke(); return }
        val room = prefs.getString("room", null) ?: return
        val epoch = ++generation
        socket = client.newWebSocket(relaySocketRequest(base, room, token, revokeToken), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { handler.post { if (epoch == generation) { delay = 1000; registration?.complete(Unit) } } }
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                val msg = runCatching { decoder?.decrypt(bytes.toByteArray()) }.getOrNull() ?: return
                handler.post {
                    if (epoch == generation && paired && !relayPairExpired(prefs.getLong("created", 0L), System.currentTimeMillis())) {
                        receive(msg)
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
        if (foreground && paired) { handler.postDelayed(retry, delay); delay = nextRelayDelay(delay) }
    } }
}

internal fun relayPairExpired(created: Long, now: Long): Boolean = created <= 0 || now - created >= 90L * 24 * 60 * 60 * 1000
internal fun nextRelayDelay(delay: Long): Long = (delay * 2).coerceAtMost(30000)
internal fun relaySocketRequest(base: String, room: String, token: String, revokeToken: String): Request = Request.Builder()
    .url(base.replaceFirst("https://", "wss://").trimEnd('/') + "/room/$room?role=tv&create=1")
    .header("Sec-WebSocket-Protocol", token + ", tv." + b64(MessageDigest.getInstance("SHA-256").digest(revokeToken.toByteArray(Charsets.UTF_8)))).build()
