// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayCryptoTest {
    @Test fun pairingMatchesWebCrypto() {
        val actual = pairSecret(ByteArray(32)).joinToString("") { "%02x".format(it.toInt() and 0xff) }
        assertEquals("8c607dfd96a737cbd65b83f0d3cce32762ccfbfc3fa6f6f2e0a89918e6a0020f", actual)
        assertEquals("tarsio.HD-p7is9gt1fMt0bWjxpwj3_2kPFMNEtSW0-aHvMmJY", entryToken(pairSecret(ByteArray(32))))
    }
    @Test fun decryptsWebCryptoFrame() {
        val hex = "0102000000000000000000000000000000000000000163aecf2f0f9f09b4bcfacebbf0c8fc36f4f37f92816109ce"
        val frame = hex.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        assertEquals("mensagem", String(decryptPayload(pairSecret(ByteArray(32)), frame), Charsets.UTF_8))
    }
    @Test fun childCannotSendSourcesOrChangeSettings() {
        assertFalse(allowRemoteAction(true, false, "source"))
        assertFalse(allowRemoteAction(true, true, "key"))
        assertFalse(allowRemoteAction(true, false, "text"))
        assertTrue(allowRemoteAction(true, false, "key"))
        assertTrue(allowRemoteAction(false, true, "source"))
    }
    @Test fun textGoesOnlyToTheCurrentlyFocusedComposeField() {
        val target = RemoteTextTarget(); val first = Any(); val second = Any(); var value = ""
        assertFalse(target.send("ignored"))
        target.focus(first) { value = "first:$it" }
        target.focus(second) { value = "second:$it" }
        target.blur(first)
        assertTrue(target.send("hello")); assertEquals("second:hello", value)
        target.blur(second); assertFalse(target.send("ignored"))
    }
    @Test fun relayClientExpiresFromPairingAndBacksOffReconnects() {
        val day = 24L * 60 * 60 * 1000
        assertFalse(relayPairExpired(day, day + 89 * day))
        assertTrue(relayPairExpired(day, day + 90 * day))
        assertTrue(relayPairExpired(0, day))
        assertEquals(2000L, nextRelayDelay(1000))
        assertEquals(30000L, nextRelayDelay(30000))
        val token = entryToken(pairSecret(ByteArray(32)))
        val request = relaySocketRequest("https://relay.example", "roomid", token, "tv." + "A".repeat(43))
        assertTrue(request.header("Sec-WebSocket-Protocol")!!.startsWith(token + ", tv."))
        assertFalse(request.url.toString().contains(token))
    }
}
