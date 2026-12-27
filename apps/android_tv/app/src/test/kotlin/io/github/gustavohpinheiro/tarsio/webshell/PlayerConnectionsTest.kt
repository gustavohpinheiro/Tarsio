// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class PlayerConnectionsTest {
    /**
     * Servidor local que, a cada conexão nova, anota quantas anteriores o cliente ainda não tinha fechado.
     * `/stream` nunca termina (canal ao vivo); o resto termina e deixaria a conexão para reuso.
     */
    private class CountingServer {
        private val server = ServerSocket(0, 10, InetAddress.getByName("127.0.0.1"))
        private val accepted = CopyOnWriteArrayList<Socket>()
        val stillOpenAtAccept = CopyOnWriteArrayList<Int>()
        fun url(path: String) = "http://127.0.0.1:${server.localPort}$path"

        init {
            thread(isDaemon = true) {
                while (true) {
                    val socket = try { server.accept() } catch (_: IOException) { break }
                    stillOpenAtAccept.add(accepted.count { isOpen(it) })
                    accepted.add(socket)
                    serve(socket)
                }
            }
        }

        private fun serve(socket: Socket) {
            val request = StringBuilder()
            val input = socket.getInputStream()
            while (!request.endsWith("\r\n\r\n")) {
                val next = input.read()
                if (next < 0) return
                request.append(next.toChar())
            }
            val endless = request.startsWith("GET /stream")
            val head = "HTTP/1.1 200 OK\r\n" + (if (endless) "" else "Content-Length: 4\r\n") + "\r\ndata"
            socket.getOutputStream().write(head.toByteArray())
            socket.getOutputStream().flush()
        }

        /** O cliente já fechou? O fechamento chega antes da conexão seguinte na interface local. */
        fun isOpen(socket: Socket): Boolean = try {
            socket.soTimeout = 200
            socket.getInputStream().read() >= 0
        } catch (_: SocketTimeoutException) {
            true
        } catch (_: IOException) {
            false
        }

        fun openCount() = accepted.count { isOpen(it) }
        fun close() {
            server.close()
            accepted.forEach { it.close() }
        }
    }

    private val server = CountingServer()
    private val base = OkHttpClient()

    @After fun tearDown() = server.close()

    private fun request(path: String) = Request.Builder().url(server.url(path)).build()

    @Test
    fun closingEndsAStreamBeforeTheNextOneConnects() {
        val first = PlayerConnections(base)
        val live = first.newCall(request("/stream")).execute()
        assertEquals("data", live.body!!.source().readUtf8(4))
        first.close()

        val second = PlayerConnections(base)
        second.newCall(request("/stream")).execute()
        assertEquals(listOf(0, 0), server.stillOpenAtAccept.toList())
        second.close()
        assertEquals(0, server.openCount())
    }

    @Test
    fun closingAlsoDropsAnIdleKeptAliveConnection() {
        val connections = PlayerConnections(base)
        connections.newCall(request("/segment")).execute().use { it.body!!.string() }
        assertEquals(1, server.openCount())
        connections.close()
        assertEquals(0, server.openCount())
    }

    @Test
    fun aLateLoadCannotConnectAfterClosing() {
        val connections = PlayerConnections(base)
        connections.close()
        val failed = runCatching { connections.newCall(request("/stream")).execute() }
        assertTrue(failed.isFailure)
        assertEquals(0, server.stillOpenAtAccept.size)
    }

    @Test
    fun concurrentRequestsWithinOnePlayerNeverOverlapAtServer() {
        val connections = PlayerConnections(base)
        val workers = (1..4).map {
            thread {
                repeat(5) {
                    val req = Request.Builder().url(server.url("/segment")).header("Connection", "close").build()
                    connections.newCall(req).execute().use { resp ->
                        assertEquals("data", resp.body!!.string())
                    }
                }
            }
        }
        workers.forEach { it.join() }
        assertEquals(20, server.stillOpenAtAccept.size)
        assertEquals(listOf(0), server.stillOpenAtAccept.distinct())
        connections.close()
        assertEquals(0, server.openCount())
    }

    @Test
    fun cancelingAnUnclosedCallReleasesItsSlotWithoutEverReleasingAnotherCallsSlot() {
        val connections = PlayerConnections(base, slotWaitMs = 5_000L)
        val call1 = connections.newCall(request("/segment"))
        val resp1 = call1.execute()
        // Thread interrompida após a resposta chegar: Media3 cancela a chamada e descarta o corpo sem fechar.
        call1.cancel()

        val call2 = connections.newCall(request("/stream"))
        val resp2 = call2.execute()
        assertEquals("data", resp2.body!!.source().readUtf8(4))

        // Fechar tardiamente a resposta antiga da call1 não pode soltar o slot ocupado pela call2.
        resp1.close()
        val call3Started = CountDownLatch(1)
        val call3Finished = CountDownLatch(1)
        val t3 = thread {
            call3Started.countDown()
            connections.newCall(request("/segment")).execute().use { resp ->
                assertEquals("data", resp.body!!.string())
            }
            call3Finished.countDown()
        }
        assertTrue(call3Started.await(2, TimeUnit.SECONDS))
        Thread.sleep(150)
        assertEquals(1L, call3Finished.count)

        resp2.close()
        assertTrue(call3Finished.await(3, TimeUnit.SECONDS))
        t3.join(2_000)
        connections.close()
        assertEquals(0, server.openCount())
    }

    @Test
    fun waitingPastSlotDeadlineFailsWithTimeoutWithoutOpeningASecondConnection() {
        val connections = PlayerConnections(base, slotWaitMs = 200L)
        val held = connections.newCall(request("/stream")).execute()
        assertEquals("data", held.body!!.source().readUtf8(4))

        val error = runCatching { connections.newCall(request("/segment")).execute() }.exceptionOrNull()
        assertTrue("esperava SocketTimeoutException, veio $error", error is SocketTimeoutException)
        assertEquals(1, server.stillOpenAtAccept.size)

        held.close()
        connections.close()
        assertEquals(0, server.openCount())
    }

    @Test
    fun closeIgnoresCleanupExecutorFailure() {
        val connections = PlayerConnections(base, evictOn = Executor { throw RejectedExecutionException("parado") })
        connections.newCall(request("/segment")).execute().use { assertEquals("data", it.body!!.string()) }
        connections.close()
        assertEquals(0, server.openCount())
    }
}
