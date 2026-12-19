export type DeviceOs = "windows" | "android" | "other";

export type IncomingPolicy = "ask" | "auto_accept" | "block";

export type ConflictPolicy = "auto_rename" | "overwrite" | "skip";

export type TransferDirection = "send" | "receive";

export type TransferStatus =
  | "pending"
  | "accepted"
  | "in_progress"
  | "completed"
  | "rejected"
  | "cancelled"
  | "failed";

export interface LocalDeviceInfo {
  deviceId: string;
  displayId: string;
  name: string;
  os: DeviceOs;
  port: number;
  certFp: string;
}

export interface PeerView {
  deviceId: string;
  displayId: string;
  name: string;
  os: DeviceOs;
  online: boolean;
  paired: boolean;
  ip?: string | null;
  port?: number | null;
  certFp?: string | null;
  incomingPolicy: IncomingPolicy;
  destinationDir?: string | null;
  conflictPolicy: ConflictPolicy;
  clipboardSync: boolean;
  lastSeenAt?: number | null;
}

export interface TransferRecord {
  transferId: string;
  peerId: string;
  peerName: string;
  direction: TransferDirection;
  rootName: string;
  totalBytes: number;
  transferredBytes: number;
  fileCount: number;
  status: TransferStatus;
  destinationDir?: string | null;
  errorMessage?: string | null;
  createdAt: number;
  finishedAt?: number | null;
}

export interface AppSettings {
  deviceName: string;
  defaultDownloadDir: string;
  defaultConflictPolicy: ConflictPolicy;
  listenPort: number;
  launchAtLogin: boolean;
  clipboardSyncEnabled: boolean;
}

export interface PairingStartResult {
  sessionId: string;
  peerId: string;
  peerName: string;
  peerOs: DeviceOs;
  expiresAt: number;
}

export interface ActiveTransferProgress {
  transferId: string;
  peerId: string;
  peerName: string;
  direction: TransferDirection;
  rootName: string;
  bytesTransferred: number;
  totalBytes: number;
  filesCompleted: number;
  fileCount: number;
  speedBytesPerSec: number;
}

export interface IncomingTransferPrompt {
  transferId: string;
  peerId: string;
  peerName: string;
  rootName: string;
  totalBytes: number;
  fileCount: number;
  destinationDir: string;
}

export interface PairingPinPrompt {
  sessionId: string;
  peerId: string;
  peerName: string;
  peerOs: DeviceOs;
  pin: string;
  expiresAt: number;
}

export type BrowseSessionStatus = "pending" | "active" | "rejected" | "closed";

export interface BrowseRoot {
  label: string;
  path: string;
  kind: string;
}

export interface BrowseRootsResponse {
  os: DeviceOs;
  separator: string;
  drives: BrowseRoot[];
  shortcuts: BrowseRoot[];
}

export interface FsEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  mtime?: number | null;
  readonly: boolean;
}

export interface BrowseListResponse {
  path: string;
  parentPath?: string | null;
  entries: FsEntry[];
}

export interface BrowseSessionResponse {
  sessionId: string;
  peerId: string;
  peerName: string;
  status: BrowseSessionStatus;
  message?: string | null;
}

export interface ActiveHostBrowseSession {
  sessionId: string;
  peerId: string;
  peerName: string;
  startedAt: number;
}

export interface IncomingBrowsePrompt {
  sessionId: string;
  peerId: string;
  peerName: string;
}

export interface ClipboardItem {
  id: string;
  peerId: string;
  peerName: string;
  direction: TransferDirection;
  text: string;
  contentHash: string;
  createdAt: number;
}

export interface ClipboardSyncResult {
  item?: ClipboardItem | null;
  deliveredTo: string[];
  failedPeers: string[];
}

export type ArgoEvent =
  | { type: "peerUpdated"; peer: PeerView }
  | { type: "peerOffline"; deviceId: string }
  | ({ type: "pairingPinRequired" } & PairingPinPrompt)
  | { type: "peerPaired"; peer: PeerView }
  | { type: "peerUnpaired"; deviceId: string }
  | ({ type: "incomingTransferRequest" } & IncomingTransferPrompt)
  | ({ type: "transferProgress" } & ActiveTransferProgress)
  | {
      type: "transferCompleted";
      transferId: string;
      peerId: string;
      direction: TransferDirection;
      rootName: string;
      destinationDir?: string | null;
    }
  | {
      type: "transferFailed";
      transferId: string;
      peerId: string;
      direction: TransferDirection;
      rootName: string;
      error: string;
    }
  | {
      type: "transferCancelled";
      transferId: string;
      peerId: string;
      direction: TransferDirection;
      rootName: string;
    }
  | {
      type: "transferRejected";
      transferId: string;
      peerId: string;
      direction: TransferDirection;
      rootName: string;
    }
  | ({ type: "incomingBrowseRequest" } & IncomingBrowsePrompt)
  | {
      type: "browseSessionActive";
      sessionId: string;
      peerId: string;
      peerName: string;
      role: "host" | "client";
    }
  | {
      type: "browseSessionClosed";
      sessionId: string;
      peerId: string;
      peerName: string;
    }
  | {
      type: "clipboardReceived";
      item: ClipboardItem;
    }
  | {
      type: "clipboardSent";
      item: ClipboardItem;
      deliveredCount: number;
    };
