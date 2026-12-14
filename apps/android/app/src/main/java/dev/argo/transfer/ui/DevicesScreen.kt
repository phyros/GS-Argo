package dev.argo.transfer.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Laptop
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.Send
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Smartphone
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.argo.transfer.model.ArgoJson
import dev.argo.transfer.model.PeerView
import dev.argo.transfer.service.ArgoUiState

@Composable
fun DevicesScreen(
    state: ArgoUiState,
    sharedUris: List<Uri>,
    onSendSharedToPeer: (PeerView) -> Unit,
    onDismissShared: () -> Unit,
    onPair: (PeerView) -> Unit,
    onSendFiles: (PeerView) -> Unit,
    onSendFolder: (PeerView) -> Unit,
    onEditPeer: (PeerView) -> Unit,
    onCancelTransfer: (String) -> Unit
) {
    val ctx = LocalContext.current

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        state.localInfo?.let { info ->
            item {
                Card(
                    modifier = Modifier.fillMaxWidth(),
                    colors = CardDefaults.cardColors(
                        containerColor = MaterialTheme.colorScheme.surfaceVariant
                    )
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(14.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "This Device • Port ${info.port}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary
                            )
                            Text(
                                text = info.displayId,
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = FontFamily.Monospace
                            )
                        }
                        IconButton(onClick = {
                            val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            cm.setPrimaryClip(ClipData.newPlainText("Argo ID", info.displayId))
                        }) {
                            Icon(Icons.Default.ContentCopy, contentDescription = "Copy Device ID")
                        }
                    }
                }
            }
        }

        if (sharedUris.isNotEmpty()) {
            item {
                Card(
                    modifier = Modifier.fillMaxWidth(),
                    colors = CardDefaults.cardColors(
                        containerColor = MaterialTheme.colorScheme.primaryContainer
                    )
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(14.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "Ready to send ${sharedUris.size} shared item(s). Tap Send on a paired device.",
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.weight(1f)
                        )
                        TextButton(onClick = onDismissShared) {
                            Text("Cancel")
                        }
                    }
                }
            }
        }

        items(state.activeTransfers.values.toList(), key = { it.transferId }) { prog ->
            val pct = if (prog.totalBytes > 0) {
                (prog.bytesTransferred.toFloat() / prog.totalBytes.toFloat()).coerceIn(0f, 1f)
            } else 1f
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${if (prog.direction == "send") "Sending" else "Receiving"} ${prog.rootName}",
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                text = "${prog.peerName} • ${ArgoJson.formatBytes(prog.bytesTransferred)} / ${ArgoJson.formatBytes(prog.totalBytes)} • ${ArgoJson.formatBytes(prog.speedBytesPerSec)}/s",
                                style = MaterialTheme.typography.bodySmall
                            )
                        }
                        IconButton(onClick = { onCancelTransfer(prog.transferId) }) {
                            Icon(Icons.Default.Close, contentDescription = "Cancel transfer")
                        }
                    }
                    Spacer(Modifier.height(6.dp))
                    LinearProgressIndicator(
                        progress = { pct },
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            }
        }

        if (state.peers.isEmpty()) {
            item {
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally
                    ) {
                        Text(
                            text = "Searching for Argo devices on Wi-Fi...",
                            style = MaterialTheme.typography.titleMedium
                        )
                        Spacer(Modifier.height(6.dp))
                        Text(
                            text = "Open Argo on your Windows PC on the same LAN, or tap + to add a device by IP.",
                            style = MaterialTheme.typography.bodySmall
                        )
                    }
                }
            }
        } else {
            items(state.peers, key = { it.deviceId }) { peer ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(14.dp)) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(
                                    imageVector = if (peer.os == "android") Icons.Default.Smartphone else Icons.Default.Laptop,
                                    contentDescription = null,
                                    modifier = Modifier.size(28.dp),
                                    tint = MaterialTheme.colorScheme.primary
                                )
                                Column(modifier = Modifier.padding(start = 12.dp)) {
                                    Text(
                                        text = peer.name,
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.SemiBold
                                    )
                                    Text(
                                        text = "${peer.displayId} • ${if (peer.online) "Online" else "Offline"}${peer.ip?.let { " • $it" } ?: ""}",
                                        style = MaterialTheme.typography.bodySmall,
                                        fontFamily = FontFamily.Monospace
                                    )
                                }
                            }
                            if (peer.paired) {
                                IconButton(onClick = { onEditPeer(peer) }) {
                                    Icon(Icons.Default.Settings, contentDescription = "Peer settings")
                                }
                            }
                        }

                        Spacer(Modifier.height(10.dp))

                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            if (peer.paired) {
                                AssistChip(
                                    onClick = { onEditPeer(peer) },
                                    label = {
                                        Text(
                                            when (peer.incomingPolicy) {
                                                "auto_accept" -> "Auto-accept"
                                                "block" -> "Blocked"
                                                else -> "Ask"
                                            }
                                        )
                                    }
                                )
                                Spacer(Modifier.weight(1f))
                                if (sharedUris.isNotEmpty()) {
                                    Button(
                                        enabled = peer.online,
                                        onClick = { onSendSharedToPeer(peer) }
                                    ) {
                                        Icon(Icons.Default.Send, contentDescription = null, modifier = Modifier.size(16.dp))
                                        Text(" Send Shared", modifier = Modifier.padding(start = 4.dp))
                                    }
                                } else {
                                    Button(
                                        enabled = peer.online,
                                        onClick = { onSendFiles(peer) }
                                    ) {
                                        Icon(Icons.Default.Send, contentDescription = null, modifier = Modifier.size(16.dp))
                                        Text(" Files", modifier = Modifier.padding(start = 4.dp))
                                    }
                                    OutlinedButton(
                                        enabled = peer.online,
                                        onClick = { onSendFolder(peer) }
                                    ) {
                                        Icon(Icons.Default.Folder, contentDescription = null, modifier = Modifier.size(16.dp))
                                        Text(" Folder", modifier = Modifier.padding(start = 4.dp))
                                    }
                                }
                            } else {
                                Spacer(Modifier.weight(1f))
                                Button(
                                    enabled = peer.online,
                                    onClick = { onPair(peer) }
                                ) {
                                    Icon(Icons.Default.Link, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Text(" Pair", modifier = Modifier.padding(start = 4.dp))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
