// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.net

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.UnknownHostException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import okhttp3.Dns
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.dnsoverhttps.DnsOverHttps

/** DNS escolhido nas configurações: `system`, `google`, `cloudflare` ou `custom` (+ texto). */
data class DnsChoice(val mode: String = "system", val custom: String = "")

/** `Dns` trocável em tempo de execução: o cliente OkHttp é único e a troca vale na hora. */
class SwitchableDns(initial: Dns = Dns.SYSTEM) : Dns {
    @Volatile
    var delegate: Dns = initial

    override fun lookup(hostname: String): List<InetAddress> = delegate.lookup(hostname)
}

/** Tenta o DNS escolhido e, se ele falhar ou não achar o host, cai para o DNS do sistema. */
class FallbackDns(private val primary: Dns, private val fallback: Dns = Dns.SYSTEM) : Dns {
    override fun lookup(hostname: String): List<InetAddress> {
        val first = try {
            primary.lookup(hostname)
        } catch (e: Exception) {
            emptyList()
        }
        return first.ifEmpty { fallback.lookup(hostname) }
    }
}

/** Cache com validade fixa em volta de outro `Dns`; só respostas não vazias entram. */
class CachingDns(
    private val inner: Dns,
    private val ttlMs: Long = 5 * 60_000,
    private val now: () -> Long = System::currentTimeMillis,
) : Dns {
    private class Entry(val addrs: List<InetAddress>, val expires: Long)

    private val cache = ConcurrentHashMap<String, Entry>()

    override fun lookup(hostname: String): List<InetAddress> {
        val key = hostname.lowercase()
        val hit = cache[key]
        if (hit != null && hit.expires > now()) return hit.addrs
        val addrs = inner.lookup(hostname)
        if (addrs.isNotEmpty()) {
            if (cache.size > 512) cache.clear()
            cache[key] = Entry(addrs, now() + ttlMs)
        }
        return addrs
    }
}

/** Pacotes DNS (consulta tipo A e leitura da resposta), sem dependências do Android. */
object DnsPacket {
    fun buildQuery(id: Int, host: String): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        out.write(id shr 8)
        out.write(id and 0xFF)
        out.write(byteArrayOf(0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0)) // RD, QDCOUNT=1
        for (label in host.trimEnd('.').split('.')) {
            require(label.isNotEmpty() && label.length <= 63) { "nome inválido" }
            out.write(label.length)
            out.write(label.toByteArray(Charsets.US_ASCII))
        }
        out.write(0)
        out.write(byteArrayOf(0, 1, 0, 1)) // A, IN
        return out.toByteArray()
    }

    private fun u16(b: ByteArray, at: Int) = ((b[at].toInt() and 0xFF) shl 8) or (b[at + 1].toInt() and 0xFF)

    private fun skipName(b: ByteArray, start: Int): Int {
        var pos = start
        while (true) {
            if (pos >= b.size) throw UnknownHostException("resposta DNS truncada")
            val len = b[pos].toInt() and 0xFF
            if (len == 0) return pos + 1
            if (len and 0xC0 == 0xC0) return pos + 2
            pos += 1 + len
        }
    }

    /** Endereços IPv4 (registros A) da resposta; falha se o id ou o código não conferem. */
    fun parseResponse(b: ByteArray, id: Int): List<InetAddress> {
        if (b.size < 12 || u16(b, 0) != id) throw UnknownHostException("resposta DNS inválida")
        val rcode = b[3].toInt() and 0x0F
        if (rcode != 0) throw UnknownHostException("DNS rcode $rcode")
        val qd = u16(b, 4)
        val an = u16(b, 6)
        var pos = 12
        repeat(qd) { pos = skipName(b, pos) + 4 }
        val out = mutableListOf<InetAddress>()
        repeat(an) {
            pos = skipName(b, pos)
            if (pos + 10 > b.size) throw UnknownHostException("resposta DNS truncada")
            val type = u16(b, pos)
            val rdLen = u16(b, pos + 8)
            pos += 10
            if (pos + rdLen > b.size) throw UnknownHostException("resposta DNS truncada")
            if (type == 1 && rdLen == 4) out += InetAddress.getByAddress(b.copyOfRange(pos, pos + 4))
            pos += rdLen
        }
        return out
    }
}

/** Resolvedor UDP simples (porta 53 por padrão) para um IPv4 informado pelo usuário. */
class UdpDns(
    private val server: InetSocketAddress,
    private val timeoutMs: Int = 2500,
) : Dns {
    override fun lookup(hostname: String): List<InetAddress> {
        val id = (System.nanoTime() and 0xFFFF).toInt()
        val query = DnsPacket.buildQuery(id, hostname)
        var last: Exception = UnknownHostException(hostname)
        repeat(2) {
            try {
                DatagramSocket().use { s ->
                    s.soTimeout = timeoutMs
                    s.send(DatagramPacket(query, query.size, server))
                    val buf = ByteArray(1500)
                    val resp = DatagramPacket(buf, buf.size)
                    s.receive(resp)
                    val found = DnsPacket.parseResponse(buf.copyOf(resp.length), id)
                    if (found.isEmpty()) throw UnknownHostException(hostname)
                    return found
                }
            } catch (e: Exception) {
                last = e
            }
        }
        throw UnknownHostException("$hostname: ${last.message}")
    }
}

/** Monta o [Dns] correspondente à escolha do usuário. */
object DnsFactory {
    private fun ip(vararg o: Int) = InetAddress.getByAddress(ByteArray(o.size) { o[it].toByte() })

    /** Cliente só para o DoH alcançar o próprio servidor (sem DNS próprio, sem laço). */
    private fun bootstrapClient() = OkHttpClient.Builder()
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(5, TimeUnit.SECONDS)
        .build()

    private fun doh(url: String, bootstrap: List<InetAddress>): Dns =
        DnsOverHttps.Builder()
            .client(bootstrapClient())
            .url(url.toHttpUrl())
            .bootstrapDnsHosts(bootstrap)
            .includeIPv6(false)
            .build()

    fun create(choice: DnsChoice): Dns {
        val primary: Dns = when (choice.mode) {
            "google" -> doh("https://dns.google/dns-query", listOf(ip(8, 8, 8, 8), ip(8, 8, 4, 4)))
            "cloudflare" -> doh("https://cloudflare-dns.com/dns-query", listOf(ip(1, 1, 1, 1), ip(1, 0, 0, 1)))
            "custom" -> custom(choice.custom.trim()) ?: return Dns.SYSTEM
            else -> return Dns.SYSTEM
        }
        return CachingDns(FallbackDns(primary))
    }

    /** `http(s)://...` = DoH; `ip` ou `ip:porta` = resolvedor UDP; outra coisa = inválido. */
    fun custom(text: String): Dns? {
        if (text.startsWith("https://") || text.startsWith("http://")) {
            return runCatching { doh(text, emptyList()) }.getOrNull()
        }
        val m = Regex("""^(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?$""").matchEntire(text) ?: return null
        val octets = m.groupValues[1].split('.').map { it.toInt() }
        if (octets.any { it > 255 }) return null
        val port = m.groupValues[2].ifEmpty { "53" }.toInt()
        if (port !in 1..65535) return null
        return UdpDns(InetSocketAddress(ip(octets[0], octets[1], octets[2], octets[3]), port))
    }
}

/** Cliente HTTP único do app (player, imagens): DNS trocável, redirecionamentos entre protocolos. */
class HttpClients {
    val dns = SwitchableDns()

    val okHttp: OkHttpClient = OkHttpClient.Builder()
        .dns(dns)
        .followRedirects(true)
        .followSslRedirects(true) // http <-> https
        .retryOnConnectionFailure(true)
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(25, TimeUnit.SECONDS)
        .build()

    fun applyDns(choice: DnsChoice) {
        dns.delegate = DnsFactory.create(choice)
    }
}
