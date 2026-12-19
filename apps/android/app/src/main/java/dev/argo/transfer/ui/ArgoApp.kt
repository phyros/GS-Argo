package dev.argo.transfer.ui

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.argo.transfer.model.PairingStartResult
import dev.argo.transfer.model.PeerView
import dev.argo.transfer.service.ArgoController
import dev.argo.transfer.storage.SafStagingHelper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ArgoApp(
    sharedUris: List<Uri>,
    onConsumeSharedUris: () -> Unit,
    sharedText: String? = null,
    onConsumeSharedText: () -> Unit = {}
) {
    val ctx = LocalContext.current
    val state by ArgoController.state.collectAsStateWithLifecycle()
    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    var tabIndex by remember { mutableIntStateOf(0) }
    var addByIpOpen by remember { mutableStateOf(false) }
    var pairingStart by remember { mutableStateOf<PairingStartResult?>(null) }
    var editingPeer by remember { mutableStateOf<PeerView?>(null) }
    var targetSendPeer by remember { mutableStateOf<PeerView?>(null) }
    var safPickerTarget by remember { mutableStateOf<((String) -> Unit)?>(null) }

    val filePickerLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenMultipleDocuments()
    ) { uris ->
        val peer = targetSendPeer ?: return@rememberLauncherForActivityResult
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            val staged = withContext(Dispatchers.IO) { SafStagingHelper.stageFileUris(ctx, uris) }
            if (staged.isNotEmpty()) {
                val cleanup = File(staged.first()).parentFile
                ArgoController.sendPaths(peer.deviceId, staged, cleanup)
            }
        }
    }

    val folderSendLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree()
    ) { treeUri ->
        val peer = targetSendPeer ?: return@rememberLauncherForActivityResult
        if (treeUri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val stagedDir = withContext(Dispatchers.IO) {
                SafStagingHelper.stageDocumentTree(ctx, treeUri)
            }
            if (stagedDir != null) {
                val cleanup = File(stagedDir).parentFile
                ArgoController.sendPaths(peer.deviceId, listOf(stagedDir), cleanup)
            }
        }
    }

    val safFolderPickerLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree()
    ) { treeUri ->
        val cb = safPickerTarget
        safPickerTarget = null
        if (treeUri != null && cb != null) {
            runCatching {
                ctx.contentResolver.takePersistableUriPermission(
                    treeUri,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            }
            cb(treeUri.toString())
        }
    }

    LaunchedEffect(state.statusMessage, state.errorMessage) {
        val msg = state.errorMessage ?: state.statusMessage ?: return@LaunchedEffect
        snackbarHostState.showSnackbar(msg)
        ArgoController.dismissMessages()
    }

    LaunchedEffect(sharedText) {
        if (!sharedText.isNullOrEmpty()) {
            tabIndex = 1
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    val name = state.localInfo?.name ?: "Argo"
                    Text("Argo • $name")
                }
            )
        },
        snackbarHost = { SnackbarHost(snackbarHostState) },
        floatingActionButton = {
            if (tabIndex == 0) {
                FloatingActionButton(onClick = { addByIpOpen = true }) {
                    Icon(Icons.Default.Add, contentDescription = "Add device by IP")
                }
            }
        },
        bottomBar = {
            NavigationBar {
                NavigationBarItem(
                    selected = tabIndex == 0,
                    onClick = { tabIndex = 0 },
                    icon = { Icon(Icons.Default.Devices, contentDescription = null) },
                    label = { Text("Devices") }
                )
                NavigationBarItem(
                    selected = tabIndex == 1,
                    onClick = {
                        tabIndex = 1
                        ArgoController.refreshClipboardHistory()
                    },
                    icon = { Icon(Icons.Default.ContentPaste, contentDescription = null) },
                    label = { Text("Clipboard") }
                )
                NavigationBarItem(
                    selected = tabIndex == 2,
                    onClick = {
                        tabIndex = 2
                        ArgoController.refreshHistory()
                    },
                    icon = { Icon(Icons.Default.History, contentDescription = null) },
                    label = { Text("History") }
                )
                NavigationBarItem(
                    selected = tabIndex == 3,
                    onClick = { tabIndex = 3 },
                    icon = { Icon(Icons.Default.Settings, contentDescription = null) },
                    label = { Text("Settings") }
                )
            }
        }
    ) { padding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
        ) {
            when (tabIndex) {
                0 -> DevicesScreen(
                    state = state,
                    sharedUris = sharedUris,
                    onSendSharedToPeer = { peer ->
                        val uris = sharedUris
                        onConsumeSharedUris()
                        scope.launch {
                            val staged = withContext(Dispatchers.IO) {
                                SafStagingHelper.stageFileUris(ctx, uris)
                            }
                            if (staged.isNotEmpty()) {
                                val cleanup = File(staged.first()).parentFile
                                ArgoController.sendPaths(peer.deviceId, staged, cleanup)
                            }
                        }
                    },
                    onDismissShared = onConsumeSharedUris,
                    onPair = { peer ->
                        ArgoController.startPairing(peer.deviceId) { res ->
                            res.onSuccess { pairingStart = it }
                        }
                    },
                    onSendFiles = { peer ->
                        targetSendPeer = peer
                        filePickerLauncher.launch(arrayOf("*/*"))
                    },
                    onSendFolder = { peer ->
                        targetSendPeer = peer
                        folderSendLauncher.launch(null)
                    },
                    onEditPeer = { editingPeer = it },
                    onCancelTransfer = { ArgoController.cancelTransfer(it) }
                )
                1 -> ClipboardScreen(
                    state = state,
                    sharedText = sharedText,
                    onConsumeSharedText = onConsumeSharedText,
                    onToggleGlobalSync = { ArgoController.setClipboardSyncEnabled(it) },
                    onTogglePeerSync = { id, enabled -> ArgoController.setPeerClipboardSync(id, enabled) },
                    onSendCurrent = { ArgoController.sendCurrentClipboard(it) },
                    onPushText = { text, target -> ArgoController.pushClipboard(text, target, auto = false) },
                    onCopyItem = { ArgoController.copyLocally(it.text) },
                    onDeleteItem = { ArgoController.deleteClipboardItem(it) },
                    onClearAll = { ArgoController.clearClipboardHistory() }
                )
                2 -> HistoryScreen(records = state.history)
                3 -> SettingsScreen(
                    settings = state.settings,
                    localInfo = state.localInfo,
                    onPickDownloadFolder = { onChosen ->
                        safPickerTarget = onChosen
                        safFolderPickerLauncher.launch(null)
                    },
                    onSave = { ArgoController.updateSettings(it) }
                )
            }
        }
    }

    if (addByIpOpen) {
        AddByIpDialog(
            onDismiss = { addByIpOpen = false },
            onAdded = { addByIpOpen = false }
        )
    }

    state.pairingPinPrompt?.let { prompt ->
        PairingPinDisplayDialog(
            prompt = prompt,
            onDismiss = { ArgoController.dismissPinDisplay() }
        )
    }

    pairingStart?.let { session ->
        PairingPinEntryDialog(
            session = session,
            onDismiss = { pairingStart = null },
            onPaired = { pairingStart = null }
        )
    }

    state.incomingQueue.firstOrNull()?.let { req ->
        IncomingTransferDialog(
            prompt = req,
            onPickFolder = { onChosen ->
                safPickerTarget = onChosen
                safFolderPickerLauncher.launch(null)
            },
            onDecision = { accept, destOverride ->
                ArgoController.respondIncoming(req.transferId, accept, destOverride)
            }
        )
    }

    editingPeer?.let { peer ->
        PeerSettingsDialog(
            peer = peer,
            onDismiss = { editingPeer = null },
            onPickFolder = { onChosen ->
                safPickerTarget = onChosen
                safFolderPickerLauncher.launch(null)
            },
            onSave = { policy, dest, conflict, clipSync ->
                ArgoController.setPeerPolicy(peer.deviceId, policy, dest, conflict)
                if (clipSync != peer.clipboardSync) {
                    ArgoController.setPeerClipboardSync(peer.deviceId, clipSync)
                }
                editingPeer = null
            },
            onUnpair = {
                ArgoController.unpairPeer(peer.deviceId)
                editingPeer = null
            }
        )
    }
}
