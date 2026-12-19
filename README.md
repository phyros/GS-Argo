# Argo

Fast, private, zero-cloud LAN file and folder transfer between Windows PCs and Android devices.

## Features

- **LAN Discovery**: Automatically finds Argo devices on your local network via UDP multicast (`239.255.77.77:53317`) and mDNS (`_argo._tcp.local.`), with manual **Add by IP** fallback.
- **One-Time PIN Pairing & Mutual TLS**: Devices pair using a 6-digit **SPAKE2** password-authenticated key exchange (3 attempts, 120s TTL) and communicate over **TLS 1.3** with pinned Ed25519 self-signed certificates.
- **Drag-and-Drop & Full Folders**: Drag files or entire folder trees onto a paired device card to send—empty directories and modification times (`mtime`) are preserved.
- **Dual-Pane File Manager**: AnyDesk-style side-by-side local & remote browser to navigate drives/folders, upload or download in both directions, create folders, rename, and delete (with confirmation).
- **Clipboard Sync**: mTLS-encrypted plain-text clipboard synchronization between Windows and Android with anti-loop deduplication, sensitive-clip skipping, per-device toggles, and recent history.
- **Resumable & Verified**: 4-way parallel streaming uploads/downloads with `.argo-part` resume and per-file **BLAKE3** checksum verification.
- **Per-Device Policies**: Configure each paired device to **Ask** (default), **Auto-accept**, or **Block**, with custom destination folders and conflict handling (`Auto-rename`, `Overwrite`, `Skip`).
- **Signed Auto-Updates**: Built-in Tauri 2 updater checks GitHub Releases (`latest.json`) and verifies Ed25519 release signatures before installing.

## Installing on Windows

1. Download the latest `Argo_*_x64-setup.exe` installer from [GitHub Releases](https://github.com/phyros/GS-Argo/releases).
2. Because releases are currently unsigned with a commercial Authenticode certificate, Windows SmartScreen may show *"Windows protected your PC"* — click **More info → Run anyway**.
3. The installer automatically adds Private-network Windows Firewall rules for UDP `53317` (discovery) and TCP `53318` (transfers) and supports silent installation (`/S`).

## Installing on Android

1. Download the latest `Argo_*_android.apk` (Android 8.0+ / `arm64-v8a`, `armeabi-v7a`, `x86_64`) from [GitHub Releases](https://github.com/phyros/GS-Argo/releases).
2. Enable installing apps from unknown sources when prompted and grant notifications / folder access (via Android Storage Access Framework).

## Headless CLI (`argo-cli`)

A cross-platform CLI is included for testing and headless peers:

```powershell
# Start a listener daemon (prints 6-digit PINs for pairing)
cargo run -p argo-cli -- daemon --auto-accept

# Pair with another peer
cargo run -p argo-cli -- pair 192.168.1.42:53318

# Send files or folders
cargo run -p argo-cli -- send 192.168.1.42:53318 "C:\Path\To\Folder"
```

## Building from Source

### Prerequisites
- Rust toolchain (`x86_64-pc-windows-msvc`) + Visual Studio Build Tools (C++ & Windows SDK)
- Node.js 22+ & WebView2 Runtime (pre-installed on Windows 10/11)
- For Android: JDK 17, Android SDK & NDK, `cargo-ndk`, and Android Rust targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`)

### Test & Build

```powershell
# Run core unit + end-to-end integration tests
cargo test --workspace

# Build Windows app & NSIS installer
cd apps/windows
npm ci
npm run tauri build -- --bundles nsis

# Build Android native libraries + APK
.\scripts\build-android.ps1 -Release
```

## Project Layout

```text
GS-Argo/
├─ crates/
│  ├─ core/          # Discovery, identity, SPAKE2 pairing, mTLS server/client, transfer & browse engines
│  ├─ cli/           # Headless CLI client (argo-cli)
│  └─ ffi/           # UniFFI bridge (argo-ffi) for Android Kotlin bindings
├─ apps/
│  ├─ windows/       # Tauri 2 desktop app (React + TypeScript + Tailwind CSS)
│  └─ android/       # Kotlin + Jetpack Compose Android app
├─ scripts/          # Build scripts (build-android.ps1)
├─ docs/protocol.md  # Wire protocol specification
└─ design.md         # Architecture & roadmap
```

## Documentation & License

- Architecture & roadmap: [design.md](design.md)
- Wire protocol specification: [docs/protocol.md](docs/protocol.md)
- Licensed under the [MIT License](LICENSE).
