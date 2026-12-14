package io.github.gustavohpinheiro.tarsio.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayCryptoTest {
    @Test fun pairingMatchesWebCrypto() {
        val actual = pairSecret(ByteArray(32)).joinToString("") { "%02x".format(it.toInt() and 0xff) }
        assertEquals("8c607dfd96a737cbd65b83f0d3cce32762ccfbfc3fa6f6f2e0a89918e6a0020f", actual)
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
}
