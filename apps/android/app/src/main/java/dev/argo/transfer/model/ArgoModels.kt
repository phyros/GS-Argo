package dev.argo.transfer.model

import org.json.JSONArray
import org.json.JSONObject

data class LocalDeviceInfo(
    val deviceId: String,
    val displayId: String,
    val name: String,
    val os: String,
    val port: Int,
    val certFp: String
)

data class PeerView(
    val deviceId: String,
    val displayId: String,
    val name: String,
    val os: String,
    val online: Boolean,
    val paired: Boolean,
    val ip: String?,
    val port: Int?,
    val certFp: String?,
    val incomingPolicy: String,
    val destinationDir: String?,
    val conflictPolicy: String,
    val clipboardSync: Boolean = true
)

data class TransferRecord(
    val transferId: String,
    val peerId: String,
    val peerName: String,
    val direction: String,
    val rootName: String,
    val totalBytes: Long,
    val transferredBytes: Long,
    val fileCount: Long,
    val status: String,
    val destinationDir: String?,
    val errorMessage: String?,
    val createdAt: Long
)

data class AppSettings(
    val deviceName: String,
    val defaultDownloadDir: String,
    val defaultConflictPolicy: String,
    val listenPort: Int,
    val launchAtLogin: Boolean,
    val clipboardSyncEnabled: Boolean = true
)

data class ClipboardItem(
    val id: String,
    val peerId: String,
    val peerName: String,
    val direction: String,
    val text: String,
    val contentHash: String,
    val createdAt: Long
)

data class PairingStartResult(
    val sessionId: String,
    val peerId: String,
    val peerName: String,
    val peerOs: String,
    val expiresAt: Long
)

data class PairingPinPrompt(
    val sessionId: String,
    val peerId: String,
    val peerName: String,
    val pin: String,
    val expiresAt: Long
)

data class IncomingTransferPrompt(
    val transferId: String,
    val peerId: String,
    val peerName: String,
    val rootName: String,
    val totalBytes: Long,
    val fileCount: Long,
    val destinationDir: String
)

data class ActiveTransferProgress(
    val transferId: String,
    val peerId: String,
    val peerName: String,
    val direction: String,
    val rootName: String,
    val bytesTransferred: Long,
    val totalBytes: Long,
    val filesCompleted: Long,
    val fileCount: Long,
    val speedBytesPerSec: Long
)

object ArgoJson {
    fun parseLocalInfo(json: String): LocalDeviceInfo {
        val o = JSONObject(json)
        return LocalDeviceInfo(
            deviceId = o.getString("deviceId"),
            displayId = o.getString("displayId"),
            name = o.getString("name"),
            os = o.optString("os", "android"),
            port = o.getInt("port"),
            certFp = o.getString("certFp")
        )
    }

    fun parsePeer(o: JSONObject): PeerView = PeerView(
        deviceId = o.getString("deviceId"),
        displayId = o.getString("displayId"),
        name = o.getString("name"),
        os = o.optString("os", "other"),
        online = o.optBoolean("online", false),
        paired = o.optBoolean("paired", false),
        ip = o.optString("ip").takeIf { it.isNotBlank() && it != "null" },
        port = if (o.isNull("port")) null else o.optInt("port"),
        certFp = o.optString("certFp").takeIf { it.isNotBlank() && it != "null" },
        incomingPolicy = o.optString("incomingPolicy", "ask"),
        destinationDir = o.optString("destinationDir").takeIf { it.isNotBlank() && it != "null" },
        conflictPolicy = o.optString("conflictPolicy", "auto_rename"),
        clipboardSync = o.optBoolean("clipboardSync", true)
    )

    fun parsePeers(json: String): List<PeerView> {
        val arr = JSONArray(json)
        return List(arr.length()) { i -> parsePeer(arr.getJSONObject(i)) }
    }

    fun parseTransfers(json: String): List<TransferRecord> {
        val arr = JSONArray(json)
        return List(arr.length()) { i ->
            val o = arr.getJSONObject(i)
            TransferRecord(
                transferId = o.getString("transferId"),
                peerId = o.getString("peerId"),
                peerName = o.getString("peerName"),
                direction = o.getString("direction"),
                rootName = o.getString("rootName"),
                totalBytes = o.getLong("totalBytes"),
                transferredBytes = o.getLong("transferredBytes"),
                fileCount = o.getLong("fileCount"),
                status = o.getString("status"),
                destinationDir = o.optString("destinationDir").takeIf { it.isNotBlank() && it != "null" },
                errorMessage = o.optString("errorMessage").takeIf { it.isNotBlank() && it != "null" },
                createdAt = o.getLong("createdAt")
            )
        }
    }

    fun parseSettings(json: String): AppSettings {
        val o = JSONObject(json)
        return AppSettings(
            deviceName = o.getString("deviceName"),
            defaultDownloadDir = o.getString("defaultDownloadDir"),
            defaultConflictPolicy = o.optString("defaultConflictPolicy", "auto_rename"),
            listenPort = o.optInt("listenPort", 53318),
            launchAtLogin = o.optBoolean("launchAtLogin", false),
            clipboardSyncEnabled = o.optBoolean("clipboardSyncEnabled", true)
        )
    }

    fun settingsToJson(s: AppSettings): String = JSONObject().apply {
        put("deviceName", s.deviceName)
        put("defaultDownloadDir", s.defaultDownloadDir)
        put("defaultConflictPolicy", s.defaultConflictPolicy)
        put("listenPort", s.listenPort)
        put("launchAtLogin", s.launchAtLogin)
        put("clipboardSyncEnabled", s.clipboardSyncEnabled)
    }.toString()

    fun parseClipboardItem(o: JSONObject): ClipboardItem = ClipboardItem(
        id = o.getString("id"),
        peerId = o.getString("peerId"),
        peerName = o.getString("peerName"),
        direction = o.getString("direction"),
        text = o.getString("text"),
        contentHash = o.optString("contentHash", ""),
        createdAt = o.getLong("createdAt")
    )

    fun parseClipboardHistory(json: String): List<ClipboardItem> {
        val arr = JSONArray(json)
        return List(arr.length()) { i -> parseClipboardItem(arr.getJSONObject(i)) }
    }

    fun parsePairingStart(json: String): PairingStartResult {
        val o = JSONObject(json)
        return PairingStartResult(
            sessionId = o.getString("sessionId"),
            peerId = o.getString("peerId"),
            peerName = o.getString("peerName"),
            peerOs = o.optString("peerOs", "other"),
            expiresAt = o.getLong("expiresAt")
        )
    }

    fun formatBytes(bytes: Long): String {
        if (bytes <= 0L) return "0 B"
        val units = arrayOf("B", "KB", "MB", "GB", "TB")
        var v = bytes.toDouble()
        var idx = 0
        while (v >= 1024.0 && idx < units.lastIndex) {
            v /= 1024.0
            idx++
        }
        return if (idx == 0 || v >= 10.0) "${v.toInt()} ${units[idx]}" else String.format("%.1f %s", v, units[idx])
    }
}
