// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.relay

import java.nio.ByteBuffer
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import okio.ByteString.Companion.decodeBase64
import okio.ByteString.Companion.toByteString
import org.json.JSONObject

internal fun b64(bytes: ByteArray): String = bytes.toByteString().base64Url().trimEnd('=')
internal fun unb64(value: String): ByteArray = requireNotNull(value.decodeBase64()).toByteArray()
internal fun randomBytes(size: Int): ByteArray = ByteArray(size).also { SecureRandom().nextBytes(it) }

internal fun hkdf(secret: ByteArray, salt: ByteArray, info: ByteArray): ByteArray {
    fun hmac(key: ByteArray, data: ByteArray): ByteArray = Mac.getInstance("HmacSHA256").run {
        init(SecretKeySpec(key, "HmacSHA256")); doFinal(data)
    }
    return hmac(hmac(salt, secret), info + byteArrayOf(1))
}
internal fun pairSecret(seed: ByteArray): ByteArray {
    require(seed.size == 32)
    return hkdf(seed, ByteArray(32), "tarsio/relay/pair/v1".toByteArray())
}
internal fun entryToken(secret: ByteArray): String = "tarsio." + b64(hkdf(secret, ByteArray(32), "tarsio/relay/entry/v1".toByteArray()))
internal fun decryptPayload(secret: ByteArray, frame: ByteArray): ByteArray {
    val header = frame.copyOfRange(0, 22); val session = header.copyOfRange(2, 18)
    val counter = ByteBuffer.wrap(header, 18, 4).int
    val key = hkdf(secret, session, "tarsio/relay/session/v1/phone".toByteArray())
    val nonce = ByteArray(12); ByteBuffer.wrap(nonce, 8, 4).putInt(counter)
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
    cipher.updateAAD(header)
    return cipher.doFinal(frame.copyOfRange(22, frame.size))
}

/** Decoder for v1 frames sent by the phone; calls must be serialized. */
internal class RelayCrypto(private val secret: ByteArray, private val received: MutableMap<String, Long> = mutableMapOf(), private val save: (Map<String, Long>) -> Unit = {}) {
    private data class Parts(val count: Int, val pieces: Array<ByteArray?>, var bytes: Int = 0, val at: Long = System.currentTimeMillis())
    private val pending = mutableMapOf<String, Parts>()
    fun decrypt(frame: ByteArray): JSONObject? {
        require(frame.size in 38..65536 && frame[0].toInt() == 1 && frame[1].toInt() == 2)
        val header = frame.copyOfRange(0, 22)
        val session = header.copyOfRange(2, 18)
        val sid = b64(session)
        val counter = ByteBuffer.wrap(header, 18, 4).int.toLong() and 0xffffffffL
        require(counter > (received[sid] ?: 0L))
        val part = JSONObject(String(decryptPayload(secret, frame), Charsets.UTF_8))
        val id = part.getString("id"); val index = part.getInt("i"); val total = part.getInt("total")
        require(id.matches(Regex("[A-Za-z0-9_-]{22}")) && total in 1..103 && index in 0 until total)
        val data = part.getString("data").let { if (it.isEmpty()) ByteArray(0) else unb64(it) }
        require(data.size <= 40 * 1024)
        if (!received.containsKey(sid) && received.size >= 16384) received.remove(received.keys.first())
        received[sid] = counter
        pending.entries.removeAll { System.currentTimeMillis() - it.value.at > 120000 }
        val partId = "$sid:$id"
        val item = pending[partId] ?: run {
            require(pending.size < 4)
            Parts(total, arrayOfNulls(total)).also { pending[partId] = it }
        }
        require(item.count == total && item.pieces[index] == null)
        item.pieces[index] = data; item.bytes += data.size
        require(item.bytes <= 4 * 1024 * 1024)
        if (item.pieces.any { it == null }) return null
        pending.remove(partId)
        val output = ByteArray(item.bytes); var offset = 0
        item.pieces.forEach { val bytes = requireNotNull(it); bytes.copyInto(output, offset); offset += bytes.size }
        val result = JSONObject(String(output, Charsets.UTF_8))
        save(received)
        return result
    }
}
