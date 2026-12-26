// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import okhttp3.Call
import okhttp3.ConnectionPool
import okhttp3.Dispatcher
import okhttp3.EventListener
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody
import okio.BufferedSource
import okio.ForwardingSource
import okio.buffer
import java.io.IOException
import java.net.InetAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.IdentityHashMap
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock
import javax.net.SocketFactory
import kotlin.concurrent.withLock

/**
 * As conexões de um reprodutor. `ExoPlayer.release()` só pede o cancelamento das cargas: o socket fecha depois,
 * na thread de carga, e a abertura seguinte chegava ao servidor antes. [close] fecha os sockets na hora, na
 * thread de quem chama, para o provedor nunca ver duas conexões; o que sobra para o OkHttp arrumar vai para
 * [evictOn], porque fechar um socket TLS escreve na rede e na thread principal isso derruba o app.
 *
 * Também serializa os pedidos em curso neste reprodutor para que threads internas do player (ex.: tracker de
 * playlist `.m3u8` + carregador de segmentos `.ts` no HLS) reutilizem o mesmo socket sem abrir um segundo.
 */
class PlayerConnections(
    base: OkHttpClient,
    private val slotWaitMs: Long = DEFAULT_SLOT_WAIT_MS,
    private val evictOn: Executor = cleanup,
) : Call.Factory {
    private val lock = ReentrantLock()
    private val slotFree = lock.newCondition()
    private var closed = false
    private var inFlight = false
    private val callReleases = IdentityHashMap<Call, () -> Unit>()
    private val sockets = ArrayList<Socket>()
    private val baseEvents = base.eventListenerFactory

    private val client = base.newBuilder()
        // conjunto próprio: nada daqui fica guardado para reuso depois de fechado
        .connectionPool(ConnectionPool())
        // e despacho próprio, para cancelar só as cargas deste reprodutor
        .dispatcher(Dispatcher())
        .eventListenerFactory { call -> SlotEventListener(baseEvents.create(call)) }
        .addInterceptor(SingleFlightInterceptor())
        .socketFactory(TrackingSocketFactory())
        .build()

    override fun newCall(request: Request): Call =
        client.newCall(request).also { if (lock.withLock { closed }) it.cancel() }

    fun close() {
        val openSockets: List<Socket>
        lock.withLock {
            closed = true
            openSockets = sockets.toList()
            sockets.clear()
            slotFree.signalAll()
        }
        client.dispatcher.cancelAll()
        // o socket cru, por baixo do TLS: fechar não escreve nada na rede e pode ser na thread principal; quando
        // volta, o servidor já vê o fim da conexão
        openSockets.forEach { runCatching { it.close() } }
        runCatching { evictOn.execute { runCatching { client.connectionPool.evictAll() } } }
    }

    private fun track(socket: Socket): Socket {
        lock.withLock {
            // depois de fechado, uma carga retardatária recebe um socket que não conecta
            if (closed) socket.close() else {
                sockets.removeAll { it.isClosed }
                sockets.add(socket)
            }
        }
        return socket
    }

    private fun acquireSlot(call: Call, release: () -> Unit) {
        val deadlineNanos = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(slotWaitMs)
        lock.withLock {
            while (inFlight && !closed && !call.isCanceled()) {
                val remaining = deadlineNanos - System.nanoTime()
                if (remaining <= 0L) {
                    throw SocketTimeoutException("timed out waiting for active player connection")
                }
                try {
                    slotFree.awaitNanos(remaining)
                } catch (e: InterruptedException) {
                    Thread.currentThread().interrupt()
                    throw IOException("interrupted", e)
                }
            }
            if (closed || call.isCanceled()) throw IOException("closed")
            inFlight = true
            callReleases[call] = release
        }
    }

    private fun releaseFor(call: Call) {
        val release = lock.withLock { callReleases.remove(call) }
        release?.invoke()
    }

    private inner class SlotEventListener(private val delegate: EventListener) : EventListener() {
        override fun canceled(call: Call) {
            delegate.canceled(call)
            releaseFor(call)
            lock.withLock { slotFree.signalAll() }
        }

        override fun callFailed(call: Call, ioe: IOException) {
            delegate.callFailed(call, ioe)
            releaseFor(call)
        }

        override fun callEnd(call: Call) {
            delegate.callEnd(call)
            releaseFor(call)
        }
    }

    private inner class SingleFlightInterceptor : Interceptor {
        override fun intercept(chain: Interceptor.Chain): Response {
            val call = chain.call()
            val released = AtomicBoolean(false)
            val release = {
                if (released.compareAndSet(false, true)) {
                    lock.withLock {
                        callReleases.remove(call)
                        inFlight = false
                        slotFree.signalAll()
                    }
                }
            }
            acquireSlot(call, release)
            val response = try {
                chain.proceed(chain.request())
            } catch (t: Throwable) {
                release()
                throw t
            }
            val body = response.body ?: run {
                release()
                return response
            }
            return response.newBuilder().body(SingleFlightBody(body, release)).build()
        }
    }

    private class SingleFlightBody(
        private val delegate: ResponseBody,
        private val onClose: () -> Unit,
    ) : ResponseBody() {
        private val wrappedSource by lazy {
            object : ForwardingSource(delegate.source()) {
                override fun close() {
                    try {
                        super.close()
                    } finally {
                        onClose()
                    }
                }
            }.buffer()
        }

        override fun contentType() = delegate.contentType()
        override fun contentLength() = delegate.contentLength()
        override fun source(): BufferedSource = wrappedSource
        override fun close() {
            try {
                delegate.close()
            } finally {
                onClose()
            }
        }
    }

    private companion object {
        const val DEFAULT_SLOT_WAIT_MS = 20_000L
        val cleanup: Executor = Executors.newSingleThreadExecutor { task -> Thread(task, "player-close").apply { isDaemon = true } }
    }

    private inner class TrackingSocketFactory : SocketFactory() {
        override fun createSocket(): Socket = track(Socket())
        override fun createSocket(host: String, port: Int): Socket = track(Socket(host, port))
        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket =
            track(Socket(host, port, localHost, localPort))
        override fun createSocket(host: InetAddress, port: Int): Socket = track(Socket(host, port))
        override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket =
            track(Socket(address, port, localAddress, localPort))
    }
}
