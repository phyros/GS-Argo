package dev.argo.transfer.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.argo.transfer.model.AppSettings
import dev.argo.transfer.model.LocalDeviceInfo
import dev.argo.transfer.storage.SafStagingHelper

@Composable
fun SettingsScreen(
    settings: AppSettings?,
    localInfo: LocalDeviceInfo?,
    onPickDownloadFolder: ((String) -> Unit) -> Unit,
    onSave: (AppSettings) -> Unit
) {
    if (settings == null) return
    val ctx = LocalContext.current

    var deviceName by remember { mutableStateOf(settings.deviceName) }
    var downloadDir by remember { mutableStateOf(settings.defaultDownloadDir) }
    var conflictPolicy by remember { mutableStateOf(settings.defaultConflictPolicy) }
    var clipboardSyncEnabled by remember { mutableStateOf(settings.clipboardSyncEnabled) }

    LaunchedEffect(settings) {
        deviceName = settings.deviceName
        downloadDir = settings.defaultDownloadDir
        conflictPolicy = settings.defaultConflictPolicy
        clipboardSyncEnabled = settings.clipboardSyncEnabled
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        OutlinedTextField(
            value = deviceName,
            onValueChange = { deviceName = it },
            label = { Text("Device Name") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth()
        )

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(14.dp)) {
                Text("Default Download Folder (SAF)", style = MaterialTheme.typography.titleSmall)
                Spacer(Modifier.height(4.dp))
                Text(
                    text = SafStagingHelper.folderDisplayName(ctx, downloadDir),
                    style = MaterialTheme.typography.bodySmall
                )
                Spacer(Modifier.height(8.dp))
                OutlinedButton(onClick = {
                    onPickDownloadFolder { uriStr -> downloadDir = uriStr }
                }) {
                    Text("Choose Folder")
                }
            }
        }

        Column {
            Text("File Conflict Policy", style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.height(6.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(
                    "auto_rename" to "Auto-rename",
                    "overwrite" to "Overwrite",
                    "skip" to "Skip"
                ).forEach { (key, label) ->
                    FilterChip(
                        selected = conflictPolicy == key,
                        onClick = { conflictPolicy = key },
                        label = { Text(label) }
                    )
                }
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text("Auto-Sync Clipboard", style = MaterialTheme.typography.titleSmall)
            Switch(
                checked = clipboardSyncEnabled,
                onCheckedChange = { clipboardSyncEnabled = it }
            )
        }

        localInfo?.let { info ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp)) {
                    Text("Device Identity", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        text = "ID: ${info.displayId}\nFP: ${info.certFp}",
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = FontFamily.Monospace
                    )
                }
            }
        }

        Button(
            onClick = {
                onSave(
                    settings.copy(
                        deviceName = deviceName.trim().ifEmpty { settings.deviceName },
                        defaultDownloadDir = downloadDir,
                        defaultConflictPolicy = conflictPolicy,
                        clipboardSyncEnabled = clipboardSyncEnabled
                    )
                )
            },
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Settings")
        }
    }
}
