// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.Socket
import java.security.KeyStore
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.net.ssl.HandshakeCompletedListener
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLServerSocket
import javax.net.ssl.SSLSession
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.thread

/**
 * Fechar um socket TLS escreve na rede: no aparelho, fazer isso na thread principal derruba o app
 * (`NetworkOnMainThreadException`). Aqui a thread do teste faz o papel da principal. Sem Robolectric: basta a regra da thread.
 */
class PlayerConnectionsTlsTest {
    /** Certificado de teste, gerado a cada execução e aceito só pelo cliente deste teste. */
    private val keys: KeyStore = run {
        val file = File.createTempFile("tls", ".p12").apply { delete(); deleteOnExit() }
        val keytool = File(System.getProperty("java.home"), "bin/keytool").path
        val exit = ProcessBuilder(
            keytool, "-genkeypair", "-keyalg", "RSA", "-keysize", "2048", "-alias", "t", "-dname", "CN=127.0.0.1",
            "-ext", "SAN=ip:127.0.0.1", "-validity", "2", "-storetype", "PKCS12", "-keystore", file.path,
            "-storepass", "changeit", "-keypass", "changeit",
        ).inheritIO().start().waitFor()
        check(exit == 0) { "keytool $exit" }
        KeyStore.getInstance("PKCS12").apply { file.inputStream().use { load(it, "changeit".toCharArray()) } }
    }
    private val trust = TrustManagerFactory.getInstance("SunX509")
        .apply { init(keys) }.trustManagers.filterIsInstance<X509TrustManager>().first()
    private val serverContext = SSLContext.getInstance("TLS").apply {
        val managers = KeyManagerFactory.getInstance("SunX509")
        managers.init(keys, "changeit".toCharArray())
        init(managers.keyManagers, null, null)
    }
    private val server =
        serverContext.serverSocketFactory.createServerSocket(0, 10, InetAddress.getByName("127.0.0.1")) as SSLServerSocket
    /** Uma trava por conexão, aberta quando o cliente a fecha. */
    private val closedByClient = CopyOnWriteArrayList<CountDownLatch>()

    init {
        thread(isDaemon = true) {
            while (true) {
                val socket = try { server.accept() } catch (_: IOException) { break }
                val closed = CountDownLatch(1).also { closedByClient.add(it) }
                thread(isDaemon = true) {
                    try {
                        val input = socket.getInputStream()
                        val request = StringBuilder()
                        while (!request.endsWith("\r\n\r\n")) {
                            val next = input.read()
                            if (next < 0) break
                            request.append(next.toChar())
                        }
                        socket.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndata".toByteArray())
                        socket.getOutputStream().flush()
                        while (input.read() >= 0) Unit
                    } catch (e: IOException) {
                    }
                    closed.countDown()
                }
            }
        }
    }

    @After fun tearDown() = server.close()

    private val clientFactory = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }.socketFactory

    private val client = OkHttpClient.Builder().sslSocketFactory(GuardedFactory(clientFactory), trust).build()
    private val url get() = "https://127.0.0.1:${server.localPort}/segment"

    private fun fetch(connections: PlayerConnections) =
        connections.newCall(Request.Builder().url(url).build()).execute().use { it.body!!.string() }

    @Test
    fun closingAnIdleTlsConnectionDoesNotTouchTheNetworkOnTheMainThread() {
        val first = PlayerConnections(client)
        assertEquals("data", fetch(first))
        armed = true
        first.close()
        assertTrue("o servidor viu o fechamento", closedByClient[0].await(2, TimeUnit.SECONDS))
    }

    @Test
    fun theNextStreamConnectsOnlyAfterTheOldOneIsClosedEvenWithTheCleanupStillPending() {
        val pending = ArrayList<Runnable>()
        val first = PlayerConnections(client) { pending.add(it) }
        assertEquals("data", fetch(first))
        armed = true
        first.close()
        assertTrue(closedByClient[0].await(2, TimeUnit.SECONDS))

        val second = PlayerConnections(client)
        assertEquals("data", fetch(second))
        pending.forEach { thread(block = it::run).join() }
        second.close()
        assertTrue(closedByClient[1].await(2, TimeUnit.SECONDS))
    }

    @Volatile private var armed = false
    private val mainThread = Thread.currentThread()

    /** Sockets TLS que, como os do aparelho, não podem ser fechados na thread principal. */
    private inner class GuardedFactory(private val inner: SSLSocketFactory) : SSLSocketFactory() {
        override fun getDefaultCipherSuites() = inner.defaultCipherSuites
        override fun getSupportedCipherSuites() = inner.supportedCipherSuites
        override fun createSocket(s: Socket, host: String, port: Int, autoClose: Boolean): Socket =
            Guarded(inner.createSocket(s, host, port, autoClose) as SSLSocket)
        override fun createSocket(host: String, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket =
            throw UnsupportedOperationException()
        override fun createSocket(host: InetAddress, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket =
            throw UnsupportedOperationException()
    }

    private inner class Guarded(private val inner: SSLSocket) : SSLSocket() {
        override fun close() {
            check(!armed || Thread.currentThread() != mainThread) { "rede na thread principal" }
            inner.close()
        }
        override fun isClosed() = inner.isClosed
        override fun isInputShutdown() = inner.isInputShutdown
        override fun isOutputShutdown() = inner.isOutputShutdown
        override fun getInputStream(): InputStream = inner.inputStream
        override fun getOutputStream(): OutputStream = inner.outputStream
        override fun setSoTimeout(timeout: Int) { inner.soTimeout = timeout }
        override fun getSoTimeout() = inner.soTimeout
        override fun getInetAddress(): InetAddress? = inner.inetAddress
        override fun getPort() = inner.port
        override fun getSupportedCipherSuites(): Array<String> = inner.supportedCipherSuites
        override fun getEnabledCipherSuites(): Array<String> = inner.enabledCipherSuites
        override fun setEnabledCipherSuites(suites: Array<String>) { inner.enabledCipherSuites = suites }
        override fun getSupportedProtocols(): Array<String> = inner.supportedProtocols
        override fun getEnabledProtocols(): Array<String> = inner.enabledProtocols
        override fun setEnabledProtocols(protocols: Array<String>) { inner.enabledProtocols = protocols }
        override fun getSession(): SSLSession = inner.session
        override fun addHandshakeCompletedListener(listener: HandshakeCompletedListener) =
            inner.addHandshakeCompletedListener(listener)
        override fun removeHandshakeCompletedListener(listener: HandshakeCompletedListener) =
            inner.removeHandshakeCompletedListener(listener)
        override fun startHandshake() = inner.startHandshake()
        override fun setUseClientMode(mode: Boolean) { inner.useClientMode = mode }
        override fun getUseClientMode() = inner.useClientMode
        override fun setNeedClientAuth(need: Boolean) { inner.needClientAuth = need }
        override fun getNeedClientAuth() = inner.needClientAuth
        override fun setWantClientAuth(want: Boolean) { inner.wantClientAuth = want }
        override fun getWantClientAuth() = inner.wantClientAuth
        override fun setEnableSessionCreation(flag: Boolean) { inner.enableSessionCreation = flag }
        override fun getEnableSessionCreation() = inner.enableSessionCreation
    }
}
