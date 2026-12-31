package com.microphone.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.util.ArrayDeque

data class DiscoveredServer(
    val name: String,
    val host: String,
    val port: Int,
) {
    val key: String get() = "$name|$host|$port"
}

/**
 * Descubre las computadoras con MicroPhone abierto usando DNS-SD (mDNS) sobre `_microphone._tcp`.
 * Las resoluciones se hacen de a una porque `NsdManager.resolveService` no admite bien
 * resoluciones concurrentes en algunos dispositivos.
 */
class ServerDiscovery(context: Context) {
    private val appContext = context.applicationContext
    private val nsdManager = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager

    private val _servers = MutableStateFlow<List<DiscoveredServer>>(emptyList())
    val servers: StateFlow<List<DiscoveredServer>> = _servers

    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    private val lock = Any()
    private val pendingResolve = ArrayDeque<NsdServiceInfo>()
    private var resolvingName: String? = null

    private val resolveListener = object : NsdManager.ResolveListener {
        override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
            finishResolve()
        }

        override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
            val host = serviceInfo.host?.hostAddress
            val port = serviceInfo.port
            val name = serviceInfo.serviceName
            if (!host.isNullOrBlank() && port in 1..65535 && !name.isNullOrBlank()) {
                val server = DiscoveredServer(name = name, host = host, port = port)
                val updated = _servers.value.filterNot { it.name == name } + server
                _servers.value = updated.sortedBy { it.name }
            }
            finishResolve()
        }
    }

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

    fun start() {
        stop()
        _servers.value = emptyList()
        synchronized(lock) {
            pendingResolve.clear()
            resolvingName = null
        }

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
                }
                _servers.value = _servers.value.filterNot { it.name == name }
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
            pendingResolve.clear()
            resolvingName = null
        }
    }

    fun restart() {
        start()
    }

    companion object {
        const val SERVICE_TYPE = "_microphone._tcp."
    }
}
