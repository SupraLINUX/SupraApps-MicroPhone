package com.microphone.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.net.InetSocketAddress
import java.net.Socket
import java.util.ArrayDeque

data class DiscoveredServer(
    val name: String,
    val host: String,
    val port: Int,
) {
    val key: String get() = "$name|$host|$port"
    val endpoint: String get() = "$host:$port"
}

/**
 * Descubre las computadoras con MicroPhone abierto usando DNS-SD (mDNS) sobre `_microphone._tcp`.
 *
 * Además del descubrimiento pasivo, un hilo de fondo verifica cada segundo que el puerto TCP de
 * cada candidato siga aceptando conexiones: así las tarjetas de computadoras que cerraron la app
 * desaparecen en pocos segundos aunque Android conserve entradas viejas en su caché mDNS o no
 * entregue `onServiceLost`. Una conexión de prueba se cierra enseguida y no ocupa la sesión de
 * audio del servidor (que solo reserva el cupo al recibir un `hello` válido).
 */
class ServerDiscovery(context: Context) {
    private val appContext = context.applicationContext
    private val nsdManager = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager

    private val _servers = MutableStateFlow<List<DiscoveredServer>>(emptyList())
    val servers: StateFlow<List<DiscoveredServer>> = _servers

    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    private class Candidate(var server: DiscoveredServer) {
        var failures = 0
        var healthy = false
    }

    private val lock = Object()
    private val pendingResolve = ArrayDeque<NsdServiceInfo>()
    private var resolvingName: String? = null
    private val candidates = ArrayList<Candidate>()
    private var probing = false
    private var probeThread: Thread? = null

    private val resolveListener = object : NsdManager.ResolveListener {
        override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
            finishResolve()
        }

        override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
            val host = serviceInfo.host?.hostAddress
            val port = serviceInfo.port
            val name = serviceInfo.serviceName
            if (!host.isNullOrBlank() && port in 1..65535 && !name.isNullOrBlank()) {
                upsertCandidate(DiscoveredServer(name = name, host = host, port = port))
            }
            finishResolve()
        }
    }

    // ----- Resolución secuencial de servicios encontrados -----

    private fun finishResolve() {
        synchronized(lock) {
            resolvingName = null
            val next = pendingResolve.pollFirst()
            if (next != null) startResolveLocked(next)
        }
    }

    private fun startResolveLocked(info: NsdServiceInfo) {
        resolvingName = info.serviceName
        try {
            nsdManager.resolveService(info, resolveListener)
        } catch (_: Exception) {
            resolvingName = null
            val next = pendingResolve.pollFirst()
            if (next != null) startResolveLocked(next)
        }
    }

    private fun enqueueResolve(info: NsdServiceInfo) {
        val name = info.serviceName ?: return
        synchronized(lock) {
            if (resolvingName == name || pendingResolve.any { it.serviceName == name }) return
            pendingResolve.addLast(info)
            if (resolvingName == null) {
                val next = pendingResolve.pollFirst() ?: return
                startResolveLocked(next)
            }
        }
    }

    private fun upsertCandidate(server: DiscoveredServer) {
        synchronized(lock) {
            val existing = candidates.firstOrNull { it.server.endpoint == server.endpoint }
            if (existing == null) {
                candidates.add(Candidate(server))
            } else if (server.name.length < existing.server.name.length) {
                // Misma IP:puerto con otro nombre (p. ej. "… (2)" por dos instancias de la app
                // Linux): quedarse con el nombre más corto y no duplicar la tarjeta.
                existing.server = server
            }
            lock.notifyAll()
        }
    }

    // ----- Verificación activa de candidatos -----

    private fun probe(host: String, port: Int): Boolean {
        return try {
            Socket().use { socket ->
                socket.tcpNoDelay = true
                socket.connect(InetSocketAddress(host, port), PROBE_TIMEOUT_MS)
            }
            true
        } catch (_: Exception) {
            false
        }
    }

    private fun publishVisible() {
        val visible = synchronized(lock) {
            candidates.filter { it.healthy }.map { it.server }.sortedBy { it.name }
        }
        if (visible != _servers.value) {
            _servers.value = visible
        }
    }

    private fun probeLoop() {
        while (true) {
            val snapshot: List<Candidate>
            synchronized(lock) {
                if (!probing) return
                snapshot = candidates.toList()
            }
            if (snapshot.isNotEmpty()) {
                for (cand in snapshot) {
                    val srv: DiscoveredServer = synchronized(lock) {
                        if (!probing) return
                        cand.server
                    }
                    val ok = probe(srv.host, srv.port)
                    synchronized(lock) {
                        if (!probing) return
                        if (candidates.contains(cand)) {
                            if (ok) {
                                cand.healthy = true
                                cand.failures = 0
                            } else {
                                cand.failures += 1
                                if (cand.failures >= MAX_FAILURES) {
                                    cand.healthy = false
                                }
                                if (cand.failures >= PRUNE_FAILURES) {
                                    // Candidato viejo (app cerrada o caché mDNS): dejar de sondearlo.
                                    candidates.remove(cand)
                                }
                            }
                        }
                    }
                }
                publishVisible()
            }
            synchronized(lock) {
                if (!probing) return
                try {
                    lock.wait(PROBE_INTERVAL_MS)
                } catch (_: InterruptedException) {
                    return
                }
            }
        }
    }

    fun start() {
        stop()
        _servers.value = emptyList()
        synchronized(lock) {
            pendingResolve.clear()
            resolvingName = null
            candidates.clear()
            probing = true
        }
        val thread = Thread({ probeLoop() }, "microphone-probe")
        thread.isDaemon = true
        probeThread = thread
        thread.start()

        // mDNS necesita recibir multicast; en algunos equipos hay que pedirlo explícitamente.
        try {
            val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            multicastLock = wifi?.createMulticastLock("microphone-mdns")?.apply {
                setReferenceCounted(false)
                acquire()
            }
        } catch (_: Exception) {
            multicastLock = null
        }

        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) = Unit

            override fun onServiceFound(service: NsdServiceInfo) {
                if (service.serviceType == SERVICE_TYPE) {
                    enqueueResolve(service)
                }
            }

            override fun onServiceLost(service: NsdServiceInfo) {
                val name = service.serviceName ?: return
                synchronized(lock) {
                    pendingResolve.removeAll { it.serviceName == name }
                    candidates.removeAll { it.server.name == name }
                    lock.notifyAll()
                }
                publishVisible()
            }

            override fun onDiscoveryStopped(serviceType: String) = Unit

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                stop()
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                stop()
            }
        }
        discoveryListener = listener
        try {
            nsdManager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
        } catch (_: Exception) {
            stop()
        }
    }

    fun stop() {
        discoveryListener?.let { listener ->
            try {
                nsdManager.stopServiceDiscovery(listener)
            } catch (_: Exception) {
            }
        }
        discoveryListener = null
        try {
            multicastLock?.let { if (it.isHeld) it.release() }
        } catch (_: Exception) {
        }
        multicastLock = null
        synchronized(lock) {
            probing = false
            pendingResolve.clear()
            resolvingName = null
            candidates.clear()
            lock.notifyAll()
        }
        probeThread?.let { thread ->
            if (thread !== Thread.currentThread()) {
                try {
                    thread.join(500)
                } catch (_: InterruptedException) {
                }
            }
        }
        probeThread = null
    }

    fun restart() {
        start()
    }

    companion object {
        const val SERVICE_TYPE = "_microphone._tcp."
        private const val PROBE_TIMEOUT_MS = 400
        private const val PROBE_INTERVAL_MS = 1000L
        private const val MAX_FAILURES = 2
        private const val PRUNE_FAILURES = 5
    }
}
