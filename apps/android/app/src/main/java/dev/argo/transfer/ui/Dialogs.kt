package dev.argo.transfer.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.argo.transfer.model.ArgoJson
import dev.argo.transfer.model.IncomingTransferPrompt
import dev.argo.transfer.model.PairingPinPrompt
import dev.argo.transfer.model.PairingStartResult
import dev.argo.transfer.model.PeerView
import dev.argo.transfer.service.ArgoController
import dev.argo.transfer.storage.SafStagingHelper

@Composable
fun AddByIpDialog(
    onDismiss: () -> Unit,
    onAdded: () -> Unit
) {
    var host by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("53318") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add Device by IP") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = host,
                    onValueChange = { host = it },
                    label = { Text("IP Address") },
                    placeholder = { Text("192.168.1.42") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = port,
                    onValueChange = { port = it.filter { ch -> ch.isDigit() } },
                    label = { Text("Port") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            }
        },
        confirmButton = {
            Button(
                enabled = !busy && host.isNotBlank(),
                onClick = {
                    busy = true
                    error = null
                    ArgoController.addPeerByIp(host.trim(), port.toIntOrNull() ?: 53318) { res ->
                        busy = false
                        res.onSuccess { onAdded() }
                            .onFailure { error = it.message ?: "Connection failed" }
                    }
                }
            ) {
                Text(if (busy) "Connecting..." else "Connect")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
fun PairingPinDisplayDialog(
    prompt: PairingPinPrompt,
    onDismiss: () -> Unit
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Pairing Request") },
        text = {
            Column {
                Text("Enter this 6-digit PIN on ${prompt.peerName}:")
                Spacer(Modifier.height(12.dp))
                Text(
                    text = prompt.pin,
                    style = MaterialTheme.typography.displaySmall,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Dismiss") }
        }
    )
}

@Composable
fun PairingPinEntryDialog(
    session: PairingStartResult,
    onDismiss: () -> Unit,
    onPaired: () -> Unit
) {
    var pin by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Pair with ${session.peerName}") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Enter the 6-digit PIN displayed on ${session.peerName}:")
                OutlinedTextField(
                    value = pin,
                    onValueChange = { pin = it.filter { ch -> ch.isDigit() }.take(6) },
                    label = { Text("6-digit PIN") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            }
        },
        confirmButton = {
            Button(
                enabled = !busy && pin.length == 6,
                onClick = {
                    busy = true
                    error = null
                    ArgoController.submitPairingPin(session.sessionId, pin) { res ->
                        busy = false
                        res.onSuccess { onPaired() }
                            .onFailure { error = it.message ?: "Invalid PIN" }
                    }
                }
            ) {
                Text(if (busy) "Verifying..." else "Pair")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
fun IncomingTransferDialog(
    prompt: IncomingTransferPrompt,
    onPickFolder: ((String) -> Unit) -> Unit,
    onDecision: (Boolean, String?) -> Unit
) {
    val ctx = LocalContext.current
    var destDir by remember(prompt.transferId) { mutableStateOf(prompt.destinationDir) }

    AlertDialog(
        onDismissRequest = { onDecision(false, null) },
        title = { Text("Incoming Transfer") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("${prompt.peerName} wants to send ${prompt.rootName} (${ArgoJson.formatBytes(prompt.totalBytes)}, ${prompt.fileCount} files).")
                Text(
                    text = "Destination: ${SafStagingHelper.folderDisplayName(ctx, destDir)}",
                    style = MaterialTheme.typography.bodySmall
                )
                OutlinedButton(onClick = {
                    onPickFolder { uri -> destDir = uri }
                }) {
                    Text("Change Folder")
                }
            }
        },
        confirmButton = {
            Button(onClick = {
                val override = if (destDir != prompt.destinationDir) destDir else null
                onDecision(true, override)
            }) {
                Text("Accept")
            }
        },
        dismissButton = {
            TextButton(onClick = { onDecision(false, null) }) {
                Text("Decline")
            }
        }
    )
}

@Composable
fun PeerSettingsDialog(
    peer: PeerView,
    onDismiss: () -> Unit,
    onPickFolder: ((String) -> Unit) -> Unit,
    onSave: (String, String?, String, Boolean) -> Unit,
    onUnpair: () -> Unit
) {
    val ctx = LocalContext.current
    var policy by remember(peer.deviceId) { mutableStateOf(peer.incomingPolicy) }
    var conflict by remember(peer.deviceId) { mutableStateOf(peer.conflictPolicy) }
    var destDir by remember(peer.deviceId) { mutableStateOf(peer.destinationDir ?: "") }
    var clipboardSync by remember(peer.deviceId) { mutableStateOf(peer.clipboardSync) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("${peer.name} Settings") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Incoming Policy", style = MaterialTheme.typography.labelLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf("ask" to "Ask", "auto_accept" to "Auto", "block" to "Block").forEach { (k, label) ->
                        FilterChip(
                            selected = policy == k,
                            onClick = { policy = k },
                            label = { Text(label) }
                        )
                    }
                }
                Text("Conflict Handling", style = MaterialTheme.typography.labelLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf("auto_rename" to "Rename", "overwrite" to "Overwrite", "skip" to "Skip").forEach { (k, label) ->
                        FilterChip(
                            selected = conflict == k,
                            onClick = { conflict = k },
                            label = { Text(label) }
                        )
                    }
                }
                Text(
                    text = "Folder: ${if (destDir.isBlank()) "Default" else SafStagingHelper.folderDisplayName(ctx, destDir)}",
                    style = MaterialTheme.typography.bodySmall
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { onPickFolder { destDir = it } }) {
                        Text("Pick Folder")
                    }
                    if (destDir.isNotBlank()) {
                        TextButton(onClick = { destDir = "" }) {
                            Text("Reset")
                        }
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("Clipboard Sync", style = MaterialTheme.typography.labelLarge)
                    Switch(
                        checked = clipboardSync,
                        onCheckedChange = { clipboardSync = it }
                    )
                }
                TextButton(onClick = onUnpair) {
                    Text("Unpair Device", color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            Button(onClick = {
                onSave(policy, destDir.trim().ifEmpty { null }, conflict, clipboardSync)
            }) {
                Text("Save")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}
