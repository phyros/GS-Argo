# Argo: Design Document (draft v0.2)

LAN file and folder sharing between Windows and Android devices running the same app.

| Decision | Choice |
|---|---|
| V1 sharing model | Push/send files **and full folders** to **one** chosen device at a time |
| V2 | Sync folders (continuous mirroring), **between multiple devices** |
| Windows code signing | Not for now (see section 10 for how to add later) |
| Android distribution | Direct APK install (sideload) for now; Play Store later |
| Core | Shared **Rust** library |
| Windows UI | **Tauri 2** (tray + main window) |
| Android UI | **Native Kotlin** (Jetpack Compose) calling the Rust core via **UniFFI** |
| Security | One-time PIN pairing, then mutual-TLS encrypted transfers |
| Transfer size | Mostly < 10 GB (resume is still supported, it's cheap to add) |
| Incoming policy | Configurable per device: *Ask* (default) / *Auto-accept* / *Block* |

---

## 1. Architecture

```mermaid
flowchart TD
    subgraph Core["argo-core (Rust)"]
        D["Discovery (UDP multicast + mDNS)"]
        I["Identity & Pairing (Ed25519 keys, SPAKE2 PIN)"]
        T["Transfer engine (HTTPS/TLS, chunked, resumable)"]
        S["Storage abstraction (fs / Android SAF)"]
        DB["State store (SQLite: peers, policies, history)"]
        API["Public API + event stream"]
        D --> API
        I --> API
        T --> API
        T --> S
        I --> DB
        T --> DB
    end
    API --> W["Windows app: Tauri 2 (tray, window, Explorer 'Send to')"]
    API -->|UniFFI bindings| A["Android app: Kotlin/Compose + Foreground Service"]
```

**Cargo workspace layout**
```
argo/
├─ crates/
│  ├─ core/          # discovery, pairing, transfer, protocol types
│  ├─ ffi/           # UniFFI wrapper -> Kotlin bindings (.so for arm64/armv7/x86_64)
│  └─ cli/           # headless test client (invaluable for debugging)
├─ apps/
│  ├─ windows/       # Tauri 2 app (Rust backend + web frontend)
│  └─ android/       # Gradle project, consumes ffi .so + generated Kotlin
└─ docs/protocol.md  # the protocol spec — the real contract
```

Main libraries: `tokio`, `axum` + `hyper` (server), `reqwest` (client), `rustls`, `rcgen`, `ed25519-dalek`, `spake2`, `mdns-sd`, `blake3`, `rusqlite`, `serde`, `uniffi`.

---

## 2. Device identity

- On first run each device generates an **Ed25519 key pair** and a self-signed TLS certificate from it.
- **Device ID** = first 16 bytes of the BLAKE3 hash of the public key, written in base32 (e.g. `K7QF-2MXA-…`).
- Stored as follows: Windows → DPAPI-protected file in `%APPDATA%\Argo`; Android → Android Keystore-wrapped key.

## 3. Discovery

Two methods run in parallel. Results are merged by device ID.

1. **UDP multicast** to group `239.255.77.77:53317`, an announcement every 5 s and on network change:
   ```json
   {"v":1,"id":"K7QF2MXA…","name":"Office-PC","os":"windows","port":53318,"fp":"<cert fingerprint>"}
   ```
   A device that receives an announcement replies with a unicast announcement, so new devices show up immediately.
2. **mDNS/DNS-SD** service `_argo._tcp.local` with the same data in TXT records (works better on networks that filter multicast).

A peer is marked **offline** after 15 s without an announcement. A manual "Add by IP" is the fallback for networks that block both.

Android: acquire a `WifiManager.MulticastLock` while the app is in the foreground or transferring.

## 4. Pairing (one time per device pair)

```mermaid
sequenceDiagram
    participant A as Device A
    participant B as Device B
    A->>B: POST /v1/pair/start (A's id, name, pubkey)
    B-->>B: Show 6-digit PIN on screen
    Note over A: User types the PIN on A
    A->>B: SPAKE2 exchange using PIN
    B->>A: SPAKE2 reply
    Note over A,B: Shared key confirms PIN; exchange signed pubkeys
    A-->>A: Store B as trusted (pinned cert)
    B-->>B: Store A as trusted (pinned cert)
```

- SPAKE2 means a passive eavesdropper learns nothing about the PIN. It allows **3 attempts**, then the PIN expires.
- After pairing, **every connection uses mutual TLS with pinned certificates**. Unpaired peers can only call `/v1/info` and `/v1/pair/*`.
- Either side can **unpair** (revoke) the other at any time.

## 5. Transfer protocol (HTTPS, REST-style)

| Method & path | Purpose |
|---|---|
| `GET  /v1/info` | Name, OS, version, capabilities |
| `POST /v1/transfers` | Sender offers a **manifest** → receiver returns `accepted` / `pending` / `rejected` |
| `GET  /v1/transfers/{id}` | Status (sender polls or long-polls while the receiver user decides) |
| `PUT  /v1/transfers/{id}/files/{fileId}?offset=N` | Upload a file chunk stream (the receiver pulls missing ranges on resume) |
| `POST /v1/transfers/{id}/complete` | Finalize |
| `DELETE /v1/transfers/{id}` | Cancel (either side) |

**Manifest** (supports full folders natively):
```json
{
  "transferId": "uuid",
  "root": "Photos 2026",
  "totalBytes": 4823112290,
  "entries": [
    {"id":1,"path":"Photos 2026/","type":"dir"},
    {"id":2,"path":"Photos 2026/Trip/img001.jpg","type":"file","size":4211223,"mtime":1765700000,"blake3":"…"},
    {"id":3,"path":"Photos 2026/Empty/","type":"dir"}
  ]
}
```

Rules:
- Paths always use `/` and are relative. The receiver **rejects** `..`, absolute paths and drive letters (path-traversal protection).
- Windows-illegal names (`CON`, `aux.txt`, `:` etc.) coming from Android are escaped on receive.
- **Parallel uploads** (4 files at once). Large files are streamed with no full buffering.
- Each file is written as `name.argo-part` and renamed only after its BLAKE3 hash matches. Partial files allow **resume** at the last verified offset.
- Name conflicts: by default *auto-rename* (`file (1).jpg`). It can be set to *overwrite* or *skip*.
- Empty directories and modification times are preserved.

## 6. Incoming policy (per device)

| Policy | Behaviour |
|---|---|
| **Ask** (default) | Notification/toast: "Office-PC wants to send *Photos 2026* (4.5 GB, 1,203 files)". Accept / Decline / Change destination |
| **Auto-accept** | Saved straight to that device's destination folder |
| **Block** | Rejected silently (shown in history) |

Each device can also have its own destination folder (default: `Downloads\Argo\<DeviceName>`).

## 7. Platform specifics

**Windows (Tauri 2)**
- Runs in the tray at login (autostart plugin). The main window lists devices; drag a file or folder onto a device to send it.
- Explorer integration: **"Send to → Argo"** shortcut (simple), later a modern context-menu entry.
- The installer (MSI/NSIS via Tauri bundler) adds **firewall rules** for UDP 53317 and TCP 53318, limited to Private networks. It supports silent install (`/quiet`) for rolling out to all PCs.

**Android (Kotlin)**
- Folder picking uses the **Storage Access Framework** (`ACTION_OPEN_DOCUMENT_TREE`). The core accesses files through a `StorageProvider` trait implemented in Kotlin (SAF `DocumentFile`), because plain file paths aren't available.
- Transfers run in a **Foreground Service** (type `dataSync`) with a progress notification.
- The app appears in the **Android Share sheet** so other apps can send to it.
- `NsdManager` is used as an mDNS fallback where the Rust mDNS crate is blocked.

## 8. Security summary

- All traffic is TLS 1.3 encrypted. Peers are authenticated by pinned keys after PIN pairing.
- Strict manifest path validation. The receiver enforces size limits and checks free disk space before accepting.
- The server listens only on LAN interfaces. Rate limits apply on the pairing endpoints.
- There is no cloud component and no telemetry.

## 9. Roadmap

| Milestone | Scope |
|---|---|
| **M0: Protocol spike** | Rust core + CLI: discovery, pairing, send folder between 2 PCs |
| **M1: Windows MVP** | Tauri tray app, device list, drag & drop send, Ask/Auto/Block, history, installer |
| **M2: Android MVP** | UniFFI bindings, Kotlin UI, SAF folders, foreground service, share sheet |
| **M3: Polish** | Resume, conflict options, Explorer "Send to", localization, auto-update |
| **V2: Sync folders** | Sync groups of **2+ devices**, file watcher (`notify` crate), index + BLAKE3 hashes, version vectors for multi-device change tracking, conflict copies, deletion propagation (versioned trash) |

> [!NOTE]
> V2 sync reuses the same identity, pairing, and transfer layers. Only the "what to send" logic is new. This is why V1 hashes every file and uses manifests.

## 10. Distribution & signing

### Windows: code signing (deferred)
**For now:** builds are unsigned. When someone runs the installer, Windows SmartScreen shows *"Windows protected your PC"*. Click **More info → Run anyway**. On your own PCs, the silent install can also be run from an admin PowerShell.

**How code signing works (for later):**
1. **Certificate:** you buy a code-signing certificate from a Certificate Authority (e.g. Sectigo, DigiCert, SSL.com). The CA first verifies your identity (as a person or a company).
2. **Signing:** at build time, `signtool` (or Tauri's bundler config) attaches a digital signature to `argo.exe` and the installer. The signature includes a hash of the file, so any later change to the file breaks it.
3. **Timestamping:** a timestamp server records when the file was signed, so the signature stays valid after the certificate expires.
4. **Verification on install:** Windows checks the signature against trusted CAs. The installer then shows your **publisher name** instead of "Unknown publisher".
5. **Reputation:** SmartScreen also builds trust over time per certificate/file. New certificates may still trigger warnings until enough people have installed the app.

**Options (2026):**
| Option | Approx. cost/yr | Notes |
|---|---|---|
| **Azure Trusted Signing** | ~\$120 | Cheapest and cloud-based (no USB token); needs an Azure account + identity validation; integrates with CI |
| **OV certificate** | ~\$200–400 | Private key must sit on a hardware token/HSM (CA/B Forum rule since 2023) |
| **EV certificate** | ~\$300–600 | Same token requirement; historically quicker SmartScreen trust |

Recommendation when the time comes: **Azure Trusted Signing**, wired into the CI build.

### Android: APK sideload (now) → Play Store (later)
- The APK is still **signed with our own release keystore**. Android requires a signature, but no CA is needed. **Keep this keystore safe and backed up:** updates must be signed with the same key, or users will have to uninstall and reinstall.
- To install, users enable *"Install unknown apps"* for their file manager/browser, then open `argo.apk`.
- Updates: the app checks a version file on a local or web URL and offers the new APK (V1 can simply be a manual reinstall).
- Later on the Play Store: Google **Play App Signing** takes over the distribution key; we keep an upload key. Requires a Google Play developer account (one-time \$25), a privacy policy, and justification for the foreground-service and all-files permissions.

## 11. Open items
- Auto-update mechanism for Windows (Tauri updater plugin) and Android (version check URL).
