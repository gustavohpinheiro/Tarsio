// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import okhttp3.Call
import okhttp3.ConnectionPool
import okhttp3.Dispatcher
import okhttp3.OkHttpClient
import okhttp3.Request
import java.net.InetAddress
import java.net.Socket
import javax.net.SocketFactory

/**
 * As conexões de um reprodutor. `ExoPlayer.release()` só pede o cancelamento das cargas: o socket fecha depois,
 * na thread de carga, e a abertura seguinte chegava ao servidor antes. [close] fecha os sockets na hora, na
 * thread de quem chama, para o provedor nunca ver duas conexões.
 */
class PlayerConnections(base: OkHttpClient) : Call.Factory {
    private val lock = Any()
    private var closed = false
    private val sockets = ArrayList<Socket>()

    private val client = base.newBuilder()
        // conjunto próprio: nada daqui fica guardado para reuso depois de fechado
        .connectionPool(ConnectionPool())
        // e despacho próprio, para cancelar só as cargas deste reprodutor
        .dispatcher(Dispatcher())
        .socketFactory(TrackingSocketFactory())
        .build()

    override fun newCall(request: Request): Call =
        client.newCall(request).also { if (synchronized(lock) { closed }) it.cancel() }

    fun close() {
        val openSockets: List<Socket>
        synchronized(lock) {
            closed = true
            openSockets = sockets.toList()
            sockets.clear()
        }
        client.dispatcher.cancelAll()
        // o socket cru, por baixo do TLS: fechar não escreve nada na rede e pode ser na thread principal
        openSockets.forEach { runCatching { it.close() } }
        client.connectionPool.evictAll()
    }

    private fun track(socket: Socket): Socket {
        synchronized(lock) {
            // depois de fechado, uma carga retardatária recebe um socket que não conecta
            if (closed) socket.close() else {
                sockets.removeAll { it.isClosed }
                sockets.add(socket)
            }
        }
        return socket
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
