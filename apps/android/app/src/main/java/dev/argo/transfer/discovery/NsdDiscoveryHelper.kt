package dev.argo.transfer.discovery

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import uniffi.argo_ffi.ArgoHandle

class NsdDiscoveryHelper(
    context: Context,
    private val handle: ArgoHandle,
    private val deviceId: String,
    private val deviceName: String,
    private val listenPort: Int,
    private val certFp: String
) {
    companion object {
        private const val SERVICE_TYPE = "_argo._tcp."
    }

    private val nsdManager = context.getSystemService(Context.NSD_SERVICE) as? NsdManager
    private var regListener: NsdManager.RegistrationListener? = null
    private var discListener: NsdManager.DiscoveryListener? = null

    fun start() {
        val mgr = nsdManager ?: return
        val info = NsdServiceInfo().apply {
            serviceName = deviceId
            serviceType = SERVICE_TYPE
            port = listenPort
            setAttribute("v", "1")
            setAttribute("id", deviceId)
            setAttribute("name", deviceName)
            setAttribute("os", "android")
            setAttribute("fp", certFp)
        }

        val rListener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {}
            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) {}
            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
        }
        regListener = rListener
        runCatching { mgr.registerService(info, NsdManager.PROTOCOL_DNS_SD, rListener) }

        val dListener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {}
            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (serviceInfo.serviceName == deviceId) return
                resolveService(mgr, serviceInfo)
            }
            override fun onServiceLost(serviceInfo: NsdServiceInfo) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        }
        discListener = dListener
        runCatching { mgr.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, dListener) }
    }

    @Suppress("DEPRECATION")
    private fun resolveService(mgr: NsdManager, serviceInfo: NsdServiceInfo) {
        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {}
            override fun onServiceResolved(resolved: NsdServiceInfo) {
                val attrs = resolved.attributes
                val peerId = attrs["id"]?.decodeToString().orEmpty()
                if (peerId.isBlank() || peerId == deviceId) return
                val peerName = attrs["name"]?.decodeToString() ?: resolved.serviceName
                val peerOs = attrs["os"]?.decodeToString() ?: "other"
                val peerFp = attrs["fp"]?.decodeToString() ?: ""
                val hostIp = resolved.host?.hostAddress ?: return
                if (resolved.port <= 0) return
                handle.reportDiscoveredPeer(
                    peerId,
                    peerName,
                    peerOs,
                    hostIp,
                    resolved.port.toUShort(),
                    peerFp
                )
            }
        }
        runCatching { mgr.resolveService(serviceInfo, listener) }
    }

    fun stop() {
        val mgr = nsdManager ?: return
        discListener?.let { runCatching { mgr.stopServiceDiscovery(it) } }
        regListener?.let { runCatching { mgr.unregisterService(it) } }
        discListener = null
        regListener = null
    }
}
