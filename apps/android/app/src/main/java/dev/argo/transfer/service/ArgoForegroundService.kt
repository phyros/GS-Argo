package dev.argo.transfer.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import dev.argo.transfer.MainActivity
import dev.argo.transfer.clipboard.AndroidClipboardSync
import dev.argo.transfer.crypto.AndroidKeyStoreProvider
import dev.argo.transfer.discovery.NsdDiscoveryHelper
import dev.argo.transfer.model.ActiveTransferProgress
import dev.argo.transfer.model.AppSettings
import dev.argo.transfer.model.ArgoJson
import dev.argo.transfer.model.ClipboardItem
import dev.argo.transfer.model.IncomingTransferPrompt
import dev.argo.transfer.model.LocalDeviceInfo
import dev.argo.transfer.model.PairingPinPrompt
import dev.argo.transfer.model.PairingStartResult
import dev.argo.transfer.model.PeerView
import dev.argo.transfer.model.TransferRecord
import dev.argo.transfer.storage.SafStorageProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject
import uniffi.argo_ffi.ArgoHandle
import uniffi.argo_ffi.FfiEventListener
import java.io.File

data class ArgoUiState(
    val ready: Boolean = false,
    val localInfo: LocalDeviceInfo? = null,
    val peers: List<PeerView> = emptyList(),
    val activeTransfers: Map<String, ActiveTransferProgress> = emptyMap(),
    val history: List<TransferRecord> = emptyList(),
    val clipboardHistory: List<ClipboardItem> = emptyList(),
    val settings: AppSettings? = null,
    val pairingPinPrompt: PairingPinPrompt? = null,
    val incomingQueue: List<IncomingTransferPrompt> = emptyList(),
    val statusMessage: String? = null,
    val errorMessage: String? = null
)

object ArgoController {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _state = MutableStateFlow(ArgoUiState())
    val state: StateFlow<ArgoUiState> = _state.asStateFlow()

    @Volatile
    private var handle: ArgoHandle? = null
    @Volatile
    private var nsdHelper: NsdDiscoveryHelper? = null
    @Volatile
    private var clipboardSync: AndroidClipboardSync? = null
    private var onProgressNotify: ((Int, Int, String) -> Unit)? = null
    private var onAlertNotify: ((String, String) -> Unit)? = null

    fun setNotificationCallbacks(
        progressCb: (Int, Int, String) -> Unit,
        alertCb: (String, String) -> Unit
    ) {
        onProgressNotify = progressCb
        onAlertNotify = alertCb
    }

    @Synchronized
    fun ensureStarted(context: Context) {
        if (handle != null) return

        val appCtx = context.applicationContext
        val dataDir = File(appCtx.filesDir, "argo-data").apply { mkdirs() }
        val defaultDownloads = File(appCtx.getExternalFilesDir(null) ?: appCtx.filesDir, "Downloads")
            .apply { mkdirs() }
        val deviceName = Build.MODEL?.takeIf { it.isNotBlank() } ?: "Android Device"

        val listener = object : FfiEventListener {
            override fun onEventJson(eventJson: String) {
                handleCoreEvent(eventJson)
            }
        }

        val h = ArgoHandle.start(
            dataDir = dataDir.absolutePath,
            defaultDownloadDir = defaultDownloads.absolutePath,
            deviceName = deviceName,
            listenPort = 53318u,
            keyStore = AndroidKeyStoreProvider(dataDir),
            storageProvider = SafStorageProvider(appCtx),
            eventListener = listener
        )
        handle = h

        val info = ArgoJson.parseLocalInfo(h.localInfoJson())
        val peers = ArgoJson.parsePeers(h.listPeersJson())
        val history = ArgoJson.parseTransfers(h.listTransfersJson(50u))
        val clipboardHistory = runCatching {
            ArgoJson.parseClipboardHistory(h.listClipboardHistoryJson(50u))
        }.getOrDefault(emptyList())
        val settings = ArgoJson.parseSettings(h.getSettingsJson())

        _state.update {
            it.copy(
                ready = true,
                localInfo = info,
                peers = peers,
                history = history,
                clipboardHistory = clipboardHistory,
                settings = settings
            )
        }

        val clip = AndroidClipboardSync(appCtx)
        clip.startListening { text ->
            pushClipboard(text, targetPeerId = null, auto = true)
        }
        clipboardSync = clip

        val nsd = NsdDiscoveryHelper(
            context = appCtx,
            handle = h,
            deviceId = info.deviceId,
            deviceName = info.name,
            listenPort = info.port,
            certFp = info.certFp
        )
        nsd.start()
        nsdHelper = nsd
    }

    private fun handleCoreEvent(json: String) {
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return
        when (o.optString("type")) {
            "peerUpdated", "peerPaired" -> {
                val peer = ArgoJson.parsePeer(o.getJSONObject("peer"))
                _state.update { st ->
                    val next = st.peers.filterNot { it.deviceId == peer.deviceId } + peer
                    st.copy(
                        peers = next.sortedWith(
                            compareByDescending<PeerView> { it.online }
                                .thenByDescending { it.paired }
                                .thenBy { it.name.lowercase() }
                        ),
                        pairingPinPrompt = if (o.optString("type") == "peerPaired") null else st.pairingPinPrompt,
                        statusMessage = if (o.optString("type") == "peerPaired") "Paired with ${peer.name}" else st.statusMessage
                    )
                }
            }
            "peerOffline" -> {
                val id = o.getString("deviceId")
                _state.update { st ->
                    st.copy(peers = st.peers.map { if (it.deviceId == id) it.copy(online = false) else it })
                }
            }
            "peerUnpaired" -> {
                val id = o.getString("deviceId")
                _state.update { st ->
                    st.copy(
                        peers = st.peers.map { if (it.deviceId == id) it.copy(paired = false) else it },
                        statusMessage = "Device unpaired"
                    )
                }
            }
            "pairingPinRequired" -> {
                val prompt = PairingPinPrompt(
                    sessionId = o.getString("sessionId"),
                    peerId = o.getString("peerId"),
                    peerName = o.getString("peerName"),
                    pin = o.getString("pin"),
                    expiresAt = o.getLong("expiresAt")
                )
                _state.update { it.copy(pairingPinPrompt = prompt) }
                onAlertNotify?.invoke("Argo pairing request", "${prompt.peerName} PIN: ${prompt.pin}")
            }
            "incomingTransferRequest" -> {
                val req = IncomingTransferPrompt(
                    transferId = o.getString("transferId"),
                    peerId = o.getString("peerId"),
                    peerName = o.getString("peerName"),
                    rootName = o.getString("rootName"),
                    totalBytes = o.getLong("totalBytes"),
                    fileCount = o.getLong("fileCount"),
                    destinationDir = o.getString("destinationDir")
                )
                _state.update { it.copy(incomingQueue = it.incomingQueue + req) }
                onAlertNotify?.invoke(
                    "Incoming Argo transfer",
                    "${req.peerName} wants to send ${req.rootName} (${req.fileCount} files)"
                )
            }
            "transferProgress" -> {
                val prog = ActiveTransferProgress(
                    transferId = o.getString("transferId"),
                    peerId = o.getString("peerId"),
                    peerName = o.getString("peerName"),
                    direction = o.getString("direction"),
                    rootName = o.getString("rootName"),
                    bytesTransferred = o.getLong("bytesTransferred"),
                    totalBytes = o.getLong("totalBytes"),
                    filesCompleted = o.getLong("filesCompleted"),
                    fileCount = o.getLong("fileCount"),
                    speedBytesPerSec = o.getLong("speedBytesPerSec")
                )
                _state.update { st ->
                    st.copy(activeTransfers = st.activeTransfers + (prog.transferId to prog))
                }
                val pct = if (prog.totalBytes > 0) ((prog.bytesTransferred * 100) / prog.totalBytes).toInt().coerceIn(0, 100) else 100
                onProgressNotify?.invoke(pct, 100, "${prog.rootName} ($pct%)")
            }
            "transferCompleted" -> {
                val tid = o.getString("transferId")
                val root = o.getString("rootName")
                val dir = o.getString("direction")
                refreshHistory()
                _state.update { st ->
                    st.copy(
                        activeTransfers = st.activeTransfers - tid,
                        statusMessage = "${if (dir == "send") "Sent" else "Received"} $root"
                    )
                }
                onProgressNotify?.invoke(0, 0, "Listening for LAN devices")
            }
            "transferFailed" -> {
                val tid = o.getString("transferId")
                val root = o.getString("rootName")
                val err = o.optString("error", "Failed")
                refreshHistory()
                _state.update { st ->
                    st.copy(
                        activeTransfers = st.activeTransfers - tid,
                        errorMessage = "Transfer failed ($root): $err"
                    )
                }
                onProgressNotify?.invoke(0, 0, "Listening for LAN devices")
            }
            "transferCancelled", "transferRejected" -> {
                val tid = o.getString("transferId")
                val root = o.getString("rootName")
                val label = if (o.optString("type") == "transferRejected") "declined" else "cancelled"
                refreshHistory()
                _state.update { st ->
                    st.copy(
                        activeTransfers = st.activeTransfers - tid,
                        incomingQueue = st.incomingQueue.filterNot { it.transferId == tid },
                        statusMessage = "$root $label"
                    )
                }
                onProgressNotify?.invoke(0, 0, "Listening for LAN devices")
            }
            "clipboardReceived" -> {
                val item = ArgoJson.parseClipboardItem(o.getJSONObject("item"))
                clipboardSync?.writeClipboard(item.text)
                _state.update { st ->
                    st.copy(
                        clipboardHistory = (listOf(item) + st.clipboardHistory.filterNot { it.id == item.id }).take(50),
                        statusMessage = "Clipboard synced from ${item.peerName}"
                    )
                }
            }
            "clipboardSent" -> {
                val item = ArgoJson.parseClipboardItem(o.getJSONObject("item"))
                _state.update { st ->
                    st.copy(
                        clipboardHistory = (listOf(item) + st.clipboardHistory.filterNot { it.id == item.id }).take(50)
                    )
                }
            }
        }
    }

    fun dismissMessages() {
        _state.update { it.copy(statusMessage = null, errorMessage = null) }
    }

    fun dismissPinDisplay() {
        _state.update { it.copy(pairingPinPrompt = null) }
    }

    fun refreshHistory() {
        val h = handle ?: return
        scope.launch {
            runCatching { ArgoJson.parseTransfers(h.listTransfersJson(50u)) }
                .onSuccess { list -> _state.update { it.copy(history = list) } }
        }
    }

    fun addPeerByIp(host: String, port: Int, onDone: (Result<PeerView>) -> Unit) {
        val h = handle ?: return
        scope.launch {
            val res = runCatching {
                val peer = ArgoJson.parsePeer(JSONObject(h.addPeerByIpJson(host, port.toUShort())))
                _state.update { st ->
                    val next = st.peers.filterNot { it.deviceId == peer.deviceId } + peer
                    st.copy(peers = next, statusMessage = "Added ${peer.name}")
                }
                peer
            }
            onDone(res)
        }
    }

    fun startPairing(deviceId: String, onDone: (Result<PairingStartResult>) -> Unit) {
        val h = handle ?: return
        scope.launch {
            val res = runCatching {
                ArgoJson.parsePairingStart(h.startPairingJson(deviceId))
            }
            onDone(res)
        }
    }

    fun submitPairingPin(sessionId: String, pin: String, onDone: (Result<PeerView>) -> Unit) {
        val h = handle ?: return
        scope.launch {
            val res = runCatching {
                ArgoJson.parsePeer(JSONObject(h.submitPairingPinJson(sessionId, pin)))
            }
            onDone(res)
        }
    }

    fun setPeerPolicy(
        deviceId: String,
        incomingPolicy: String,
        destinationDir: String?,
        conflictPolicy: String
    ) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                val updated = ArgoJson.parsePeer(
                    JSONObject(h.setPeerPolicyJson(deviceId, incomingPolicy, destinationDir, conflictPolicy))
                )
                _state.update { st ->
                    st.copy(
                        peers = st.peers.map { if (it.deviceId == updated.deviceId) updated else it },
                        statusMessage = "Updated settings for ${updated.name}"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun unpairPeer(deviceId: String) {
        val h = handle ?: return
        scope.launch {
            runCatching { h.unpairPeer(deviceId) }
                .onFailure { err -> _state.update { it.copy(errorMessage = err.message) } }
        }
    }

    fun sendPaths(peerId: String, paths: List<String>, cleanupDir: File? = null) {
        val h = handle ?: return
        _state.update { it.copy(statusMessage = "Offering ${paths.size} item(s)...") }
        scope.launch {
            runCatching { h.sendPaths(peerId, paths) }
                .onFailure { err -> _state.update { it.copy(errorMessage = "Send failed: ${err.message}") } }
            cleanupDir?.deleteRecursively()
        }
    }

    fun respondIncoming(transferId: String, accept: Boolean, destinationOverride: String?) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                h.respondIncomingTransfer(transferId, accept, destinationOverride)
                _state.update { st ->
                    st.copy(incomingQueue = st.incomingQueue.filterNot { it.transferId == transferId })
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun cancelTransfer(transferId: String) {
        val h = handle ?: return
        scope.launch {
            runCatching { h.cancelTransfer(transferId) }
        }
    }

    fun updateSettings(settings: AppSettings) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                val saved = ArgoJson.parseSettings(h.updateSettingsJson(ArgoJson.settingsToJson(settings)))
                val info = ArgoJson.parseLocalInfo(h.localInfoJson())
                _state.update {
                    it.copy(
                        settings = saved,
                        localInfo = info,
                        statusMessage = "Settings saved"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun onAppFocusGained() {
        if (_state.value.settings?.clipboardSyncEnabled == false) return
        clipboardSync?.checkClipboardNow { text ->
            pushClipboard(text, targetPeerId = null, auto = true)
        }
    }

    fun refreshClipboardHistory() {
        val h = handle ?: return
        scope.launch {
            runCatching { ArgoJson.parseClipboardHistory(h.listClipboardHistoryJson(50u)) }
                .onSuccess { list -> _state.update { it.copy(clipboardHistory = list) } }
        }
    }

    fun pushClipboard(text: String, targetPeerId: String?, auto: Boolean) {
        val h = handle ?: return
        if (text.isEmpty()) return
        scope.launch {
            runCatching {
                val resJson = JSONObject(h.pushClipboardJson(text, targetPeerId, auto))
                if (!auto) {
                    val deliveredArr = resJson.optJSONArray("deliveredTo")
                    val failedArr = resJson.optJSONArray("failedPeers")
                    val delivered = List(deliveredArr?.length() ?: 0) { deliveredArr!!.getString(it) }
                    val failed = List(failedArr?.length() ?: 0) { failedArr!!.getString(it) }
                    val msg = when {
                        delivered.isNotEmpty() && failed.isEmpty() -> "Clipboard sent to ${delivered.joinToString(", ")}"
                        delivered.isNotEmpty() -> "Sent to ${delivered.joinToString(", ")}; failed: ${failed.joinToString(", ")}"
                        failed.isNotEmpty() -> "Clipboard send failed: ${failed.joinToString(", ")}"
                        else -> "No online paired devices with clipboard sync enabled"
                    }
                    _state.update {
                        if (delivered.isEmpty() && failed.isNotEmpty()) it.copy(errorMessage = msg)
                        else it.copy(statusMessage = msg)
                    }
                }
            }.onFailure { err ->
                if (!auto) {
                    _state.update { it.copy(errorMessage = "Clipboard send failed: ${err.message}") }
                }
            }
        }
    }

    fun sendCurrentClipboard(targetPeerId: String?) {
        val text = clipboardSync?.readClipboard(skipSensitive = false)
        if (text.isNullOrEmpty()) {
            _state.update { it.copy(errorMessage = "Clipboard does not contain text") }
            return
        }
        pushClipboard(text, targetPeerId, auto = false)
    }

    fun copyLocally(text: String) {
        handle?.markLocalClipboardHash(text)
        clipboardSync?.writeClipboard(text)
        _state.update { it.copy(statusMessage = "Copied to clipboard") }
    }

    fun setClipboardSyncEnabled(enabled: Boolean) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                val saved = ArgoJson.parseSettings(h.setClipboardSyncEnabledJson(enabled))
                _state.update {
                    it.copy(
                        settings = saved,
                        statusMessage = if (enabled) "Auto clipboard sync enabled" else "Auto clipboard sync paused"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun setPeerClipboardSync(deviceId: String, enabled: Boolean) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                val updated = ArgoJson.parsePeer(JSONObject(h.setPeerClipboardSyncJson(deviceId, enabled)))
                _state.update { st ->
                    st.copy(
                        peers = st.peers.map { if (it.deviceId == updated.deviceId) updated else it },
                        statusMessage = "${updated.name} clipboard sync ${if (enabled) "enabled" else "disabled"}"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun deleteClipboardItem(id: String) {
        val h = handle ?: return
        scope.launch {
            runCatching {
                h.deleteClipboardItem(id)
                _state.update { st ->
                    st.copy(clipboardHistory = st.clipboardHistory.filterNot { it.id == id })
                }
            }
        }
    }

    fun clearClipboardHistory() {
        val h = handle ?: return
        scope.launch {
            runCatching {
                h.clearClipboardHistory()
                _state.update { it.copy(clipboardHistory = emptyList(), statusMessage = "Clipboard history cleared") }
            }
        }
    }

    @Synchronized
    fun shutdown() {
        clipboardSync?.stopListening()
        clipboardSync = null
        nsdHelper?.stop()
        nsdHelper = null
        handle?.shutdown()
        handle = null
    }
}

class ArgoForegroundService : Service() {

    companion object {
        private const val CHANNEL_SERVICE = "argo_service"
        private const val CHANNEL_ALERTS = "argo_alerts"
        private const val NOTIF_ID_SERVICE = 1001
        private const val ACTION_STOP = "dev.argo.transfer.STOP"

        fun start(context: Context) {
            val intent = Intent(context, ArgoForegroundService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }
    }

    private var multicastLock: WifiManager.MulticastLock? = null

    override fun onCreate() {
        super.onCreate()
        createNotificationChannels()

        val notif = buildServiceNotification(0, 0, "Listening for LAN devices")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIF_ID_SERVICE,
                notif,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            )
        } else {
            startForeground(NOTIF_ID_SERVICE, notif)
        }

        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
        multicastLock = wifi?.createMulticastLock("ArgoMulticast")?.apply {
            setReferenceCounted(false)
            acquire()
        }

        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        ArgoController.setNotificationCallbacks(
            progressCb = { prog, max, text ->
                nm.notify(NOTIF_ID_SERVICE, buildServiceNotification(prog, max, text))
            },
            alertCb = { title, body ->
                val pi = PendingIntent.getActivity(
                    this,
                    2,
                    Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
                )
                val alert = NotificationCompat.Builder(this, CHANNEL_ALERTS)
                    .setSmallIcon(android.R.drawable.stat_sys_download)
                    .setContentTitle(title)
                    .setContentText(body)
                    .setPriority(NotificationCompat.PRIORITY_HIGH)
                    .setAutoCancel(true)
                    .setContentIntent(pi)
                    .build()
                nm.notify((System.currentTimeMillis() % 100000).toInt() + 2000, alert)
            }
        )

        Thread {
            runCatching { ArgoController.ensureStarted(this) }
        }.start()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            ArgoController.shutdown()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        return START_STICKY
    }

    override fun onDestroy() {
        runCatching {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        }
        ArgoController.shutdown()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun buildServiceNotification(progress: Int, max: Int, text: String): Notification {
        val openPi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val stopIntent = Intent(this, ArgoForegroundService::class.java).setAction(ACTION_STOP)
        val stopPi = PendingIntent.getService(
            this,
            1,
            stopIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        return NotificationCompat.Builder(this, CHANNEL_SERVICE)
            .setSmallIcon(android.R.drawable.stat_sys_upload_done)
            .setContentTitle("Argo File Transfer")
            .setContentText(text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openPi)
            .addAction(0, "Stop", stopPi)
            .apply {
                if (max > 0) setProgress(max, progress, false)
            }
            .build()
    }

    private fun createNotificationChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_SERVICE,
                    "Argo Background Service",
                    NotificationManager.IMPORTANCE_LOW
                )
            )
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ALERTS,
                    "Argo Transfer & Pairing Requests",
                    NotificationManager.IMPORTANCE_HIGH
                )
            )
        }
    }
}
