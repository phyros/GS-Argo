# Argo Wire Protocol Specification (v1)

This document defines the exact wire contract between Argo peers (Windows, Android, CLI).

---

## 1. Device Identity & Certificates

- **Keypair**: Each device generates a persistent **Ed25519** signing keypair on first run.
- **Device ID**:
  - Raw ID = first 16 bytes of `BLAKE3(ed25519_public_key_bytes)`.
  - Wire format (`deviceId` / `id`): unpadded RFC 4648 uppercase Base32 (26 ASCII characters, `[A-Z2-7]{26}`).
  - Display format (`displayId`): grouped by 4 characters separated by `-` (e.g. `K7QF-2MXA-...`).
- **Self-Signed TLS Certificate**:
  - Generated from the device's Ed25519 keypair (X.509 v3, self-signed).
  - Subject Common Name (`CN`): the 26-char `deviceId`.
  - Extended Key Usage: `id-kp-serverAuth` (`1.3.6.1.5.5.7.3.1`) and `id-kp-clientAuth` (`1.3.6.1.5.5.7.3.2`).
  - Certificate fingerprint (`fp`): lowercase hex-encoded 32-byte `BLAKE3(cert_der)`.
- **Identity Verification Rule**:
  - Whenever a peer presents a certificate and claims `(deviceId, pubkey)`:
    1. `ed25519_pubkey` inside the X.509 certificate's SubjectPublicKeyInfo MUST equal the claimed `pubkey`.
    2. `Base32NoPad(BLAKE3(pubkey)[0..16])` MUST equal `deviceId`.

---

## 2. Discovery

Discovery results from UDP multicast and mDNS are merged by `deviceId`. A peer is marked **offline** after **15 s** without an announcement.

### 2.1 UDP Multicast (`239.255.77.77:53317`)

- Multicast group: `239.255.77.77`, UDP port `53317`.
- Periodic announcement interval: every **5 s** (and immediately on startup / network change) with `"reply": false`.
- Payload (UTF-8 JSON, max 1024 bytes):
  ```json
  {
    "v": 1,
    "id": "K7QF2MXA...",
    "name": "Office-PC",
    "os": "windows",
    "port": 53318,
    "fp": "0123abcd...",
    "reply": false
  }
  ```
  - `os`: `"windows"` | `"android"` | `"other"`.
- **Unicast Reply**: When a device receives a valid announcement from a different `id` with `"reply": false`, it immediately sends a **unicast** UDP packet to `src_ip:53317` with `"reply": true` so newly joined peers discover existing devices without waiting 5 s and without creating reply loops.

### 2.2 mDNS / DNS-SD

- Service type: `_argo._tcp.local.`
- Port: peer's HTTPS port (default `53318`).
- TXT records:
  - `v=1`
  - `id=<26-char deviceId>`
  - `name=<device name>`
  - `os=<windows|android|other>`
  - `fp=<hex blake3(cert_der)>`

### 2.3 Manual Add by IP

- Users may enter `<host>:<port>` (default `53318`). The client calls `GET https://<host>:<port>/v1/info` and registers the discovered peer in the in-memory registry.

---

## 3. Transport Security & Access Control

- **TLS**: **TLS 1.3 only**. Server listens on LAN port (default `53318`) and rejects non-LAN/non-loopback source IPs unless configured otherwise.
- **Unauthenticated Endpoints** (any peer, TLS 1.3 server auth):
  - `GET /v1/info`
  - `POST /v1/pair/start`
  - `POST /v1/pair/exchange`
  - `POST /v1/pair/confirm`
- **Authenticated mTLS Endpoints** (mutual TLS with pinned peer certificate in SQLite `peers` table where `revoked = 0`; any missing/unpinned/revoked client cert returns `401 Unauthorized`):
  - `POST /v1/transfers`
  - `GET /v1/transfers/{id}`
  - `PUT /v1/transfers/{id}/files/{fileId}`
  - `POST /v1/transfers/{id}/complete`
  - `DELETE /v1/transfers/{id}`

---

## 4. Device Info (`GET /v1/info`)

Response (`200 OK`):
```json
{
  "v": 1,
  "deviceId": "K7QF2MXA...",
  "displayId": "K7QF-2MXA-...",
  "name": "Office-PC",
  "os": "windows",
  "port": 53318,
  "certFp": "0123abcd...",
  "pubkeyB64": "<base64 32-byte Ed25519 pubkey>",
  "certDerB64": "<base64 DER X.509 cert>",
  "capabilities": ["v1", "resume", "folder", "parallel-4", "clipboard"]
}
```

---

## 5. Pairing (One-Time SPAKE2 PIN Exchange)

- Responder displays a random 6-digit PIN (`000000`–`999999`).
- Session TTL: **120 seconds**.
- Max wrong PIN attempts: **3** (after 3 failed `exchange` attempts, the session is invalidated).
- Rate limit on `/v1/pair/start`: max **10** requests per source IP per **60 s** (`429 Too Many Requests`).

### Transcript & Key Confirmation

Let `transcript_hash = BLAKE3("argo-pair-v1" || session_id_utf8 || shared_key_32 || initiator_cert_der || responder_cert_der)`.
- `responder_mac = BLAKE3_keyed(key = BLAKE3("argo-pair-mac-r" || shared_key_32), data = transcript_hash)`
- `initiator_mac = BLAKE3_keyed(key = BLAKE3("argo-pair-mac-i" || shared_key_32), data = transcript_hash)`
- Both sides also sign `transcript_hash` with their Ed25519 private key.

### 5.1 `POST /v1/pair/start`
Request:
```json
{
  "deviceId": "<initiator deviceId>",
  "name": "Phone",
  "os": "android",
  "pubkeyB64": "<base64 32-byte Ed25519 pubkey>",
  "certDerB64": "<base64 DER cert>"
}
```
Response (`200 OK`):
```json
{
  "sessionId": "<uuid>",
  "deviceId": "<responder deviceId>",
  "name": "Office-PC",
  "os": "windows",
  "pubkeyB64": "<base64 32-byte Ed25519 pubkey>",
  "certDerB64": "<base64 DER cert>",
  "expiresAt": 1765700120
}
```

### 5.2 `POST /v1/pair/exchange`
Initiator starts `Spake2::<Ed25519Group>::start_a(pin.as_bytes(), b"argo-pair-init", b"argo-pair-resp")` and sends `msgA`.
Request:
```json
{
  "sessionId": "<uuid>",
  "spakeMsgB64": "<base64 SPAKE2 message A>"
}
```
Responder computes `Spake2::<Ed25519Group>::start_b(pin.as_bytes(), b"argo-pair-init", b"argo-pair-resp")`, derives `shared_key`, computes `responder_mac` + `responder_sig`.
Response (`200 OK`):
```json
{
  "spakeMsgB64": "<base64 SPAKE2 message B>",
  "macB64": "<base64 32-byte responder_mac>",
  "sigB64": "<base64 64-byte Ed25519 signature>"
}
```
If the initiator's PIN was wrong, the MAC check on the initiator fails (or on responder during confirm), and the responder decrements `attemptsRemaining`. Responder returns `403 Forbidden` with `{"error":"invalid_pin","attemptsRemaining":N}` or `410 Gone` (`pin_expired`).

### 5.3 `POST /v1/pair/confirm`
Initiator verifies `responder_mac` (constant-time) and `responder_sig`, then sends `initiator_mac` + `initiator_sig`.
Request:
```json
{
  "sessionId": "<uuid>",
  "macB64": "<base64 32-byte initiator_mac>",
  "sigB64": "<base64 64-byte Ed25519 signature>"
}
```
Responder verifies `initiator_mac` (constant-time) and `initiator_sig` (and verifies `cert_der` matches `pubkey` and `deviceId`). On mismatch, decrements `attemptsRemaining` and returns `403` (`{"error":"invalid_pin","attemptsRemaining":N}`) or `410` if 0 attempts remain.
On success (`200 OK`), both sides persist the peer's pinned `cert_der` and `pubkey` in SQLite:
```json
{
  "paired": true,
  "deviceId": "<responder deviceId>"
}
```

---

## 6. Transfer Protocol (mTLS Required)

### 6.1 `POST /v1/transfers`
Sender offers a manifest:
```json
{
  "transferId": "uuid",
  "root": "Photos 2026",
  "totalBytes": 4823112290,
  "entries": [
    {"id": 1, "path": "Photos 2026/", "type": "dir"},
    {"id": 2, "path": "Photos 2026/Trip/img001.jpg", "type": "file", "size": 4211223, "mtime": 1765700000, "blake3": "hex..."},
    {"id": 3, "path": "Photos 2026/Empty/", "type": "dir"}
  ]
}
```
Response (`200 OK`):
```json
{
  "transferId": "uuid",
  "status": "accepted",
  "resumeOffsets": {
    "2": 0
  },
  "message": null
}
```
- `status`: `"accepted"` | `"pending"` | `"rejected"`.
- `resumeOffsets`: map of `fileId` (stringified integer) -> verified byte offset of any existing `.argo-part` file (`0` if none).
- Policy:
  - `Block`: immediately returns `"rejected"`.
  - `AutoAccept`: creates directories immediately, checks disk space, returns `"accepted"`.
  - `Ask`: returns `"pending"` and notifies receiver user.

### 6.2 `GET /v1/transfers/{id}?wait=true`
Sender polls or long-polls (receiver waits up to 25 s for user decision when `wait=true` and status is `pending`).
Response (`200 OK`):
```json
{
  "transferId": "uuid",
  "status": "accepted",
  "resumeOffsets": { "2": 0 },
  "receivedBytes": 0,
  "message": null
}
```
`status`: `"pending"` | `"accepted"` | `"rejected"` | `"completed"` | `"cancelled"` | `"failed"`.

### 6.3 `PUT /v1/transfers/{id}/files/{fileId}?offset=N`
- Sender streams raw file bytes starting at byte offset `N` (`Content-Type: application/octet-stream`).
- Up to **4 files** are uploaded concurrently per transfer.
- Receiver writes directly to `<dest>/<sanitized_rel_path>.argo-part` at offset `N` without buffering the whole file in RAM.
- Once EOF is reached and file length matches manifest `size`:
  - Receiver streams `<file>.argo-part` through BLAKE3 and compares against manifest `blake3`.
  - On mismatch, deletes `.argo-part` and returns `422 Unprocessable Entity`.
  - On match, resolves target path using peer's `conflictPolicy` (`auto_rename`, `overwrite`, `skip`), renames `.argo-part` -> target path, and sets file `mtime` if provided.
Response (`200 OK`):
```json
{
  "fileId": 2,
  "bytesWritten": 4211223,
  "verified": true,
  "skipped": false
}
```

### 6.4 `POST /v1/transfers/{id}/complete`
Sender calls after all files finish uploading. Receiver verifies all manifest files are finalized (or skipped per conflict policy), ensures empty directories exist, marks transfer `completed` in SQLite, and returns `200 OK`:
```json
{
  "transferId": "uuid",
  "status": "completed"
}
```

### 6.5 `DELETE /v1/transfers/{id}`
Cancels an active or pending transfer from either side. Partial `.argo-part` files may be preserved for future resume or cleaned up depending on user/cancel semantics (preserved if `offset > 0` unless explicitly purged). Returns `200 OK`.

---

## 7. Path Validation & Sanitization Rules

1. Paths MUST use `/` as separator and be relative.
2. Receiver MUST **reject** (`400 Bad Request`) any manifest entry whose path:
   - Is empty or starts with `/` or `\`
   - Contains `\`
   - Contains any `.` or `..` path component
   - Contains a Windows drive prefix (e.g. `C:` or `c:foo`)
   - Contains NUL (`\0`) or ASCII control characters (`< 0x20`)
3. For each valid path component, the receiver escapes Windows-illegal characters (`<`, `>`, `:`, `"`, `|`, `?`, `*`) to `_`, replaces trailing `.` or space with `_`, and prefixes Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, case-insensitive, bare or before `.`) with `_`.

---

## 8. Remote File Manager (Browse Mode, mTLS Required)

All `/v1/browse/*` endpoints require an authenticated, non-revoked mTLS peer certificate.

### 8.1 Session Lifecycle

- `POST /v1/browse/sessions`: Client requests a remote browse session.
  - Host applies the peer's `IncomingPolicy`:
    - `block`: immediately returns `"rejected"`.
    - `auto_accept`: immediately returns `"active"`.
    - `ask`: creates a `"pending"` session and notifies the host user to Allow or Decline.
  - Response:
    ```json
    {
      "sessionId": "uuid",
      "peerId": "...",
      "peerName": "...",
      "status": "pending|active|rejected|closed",
      "message": null
    }
    ```
- `GET /v1/browse/sessions/{id}?wait=true`: Polls or long-polls (up to 25 s) while `"pending"`.
- `DELETE /v1/browse/sessions/{id}`: Closes/disconnects an active or pending browse session from either side.

### 8.2 Directory Navigation & File Management (Requires `active` session)

- `GET /v1/browse/sessions/{id}/roots`: Returns host OS, path separator, logical drives (`C:\`, etc. on Windows; `/` on Unix), and existing user shortcut folders (`Home`, `Desktop`, `Documents`, `Downloads`).
- `GET /v1/browse/sessions/{id}/list?path=<url-encoded>`: Lists entries in `path` (or logical drives when `path` is empty). Returns `{ "path", "parentPath", "entries": [...] }`.
- `POST /v1/browse/sessions/{id}/mkdir`: `{ "parentPath": "...", "name": "..." }` → creates a single folder inside `parentPath` (rejects separators, `..`, and Windows-reserved names).
- `POST /v1/browse/sessions/{id}/rename`: `{ "path": "...", "newName": "..." }` → renames an item within its parent directory (refuses drive/filesystem roots).
- `POST /v1/browse/sessions/{id}/delete`: `{ "paths": ["..."] }` → deletes selected files/directories (refuses drive/filesystem roots).

### 8.3 Bidirectional Transfers in Browse Mode

- **Upload (client → host browsed folder)**:
  - `POST /v1/browse/sessions/{id}/upload` with `{ "destDir": "...", "manifest": { ... } }`: validates manifest and creates an immediately-accepted receive transfer targeting `destDir`, returning `TransferOfferResponse` (`status: "accepted"`, `resumeOffsets`).
  - Client then uploads chunks via `PUT /v1/transfers/{transferId}/files/{fileId}?offset=N` and finalizes with `POST /v1/transfers/{transferId}/complete`.
- **Download (host browsed folder → client)**:
  - `POST /v1/browse/sessions/{id}/download/manifest` with `{ "paths": ["..."] }` → host walks selected files/folders, computes BLAKE3 hashes, and returns `{ "downloadId": "uuid", "manifest": { ... } }`.
  - Client streams up to 4 files concurrently via `GET /v1/browse/sessions/{id}/download/{downloadId}/files/{fileId}?offset=N` with BLAKE3 verification, `.argo-part` resume, conflict handling, and `mtime` preservation.
  - Client releases host download handle via `DELETE /v1/browse/sessions/{id}/download/{downloadId}`.

---

## 9. Clipboard Synchronization (mTLS Required)

### 9.1 `POST /v1/clipboard`
Authenticated paired peer pushes a plain-text clipboard snapshot over mTLS.

Request:
```json
{
  "id": "uuid",
  "mimeType": "text/plain",
  "text": "copied text",
  "contentHash": "<lowercase hex BLAKE3 hash of UTF-8 text>",
  "timestamp": 1765700000
}
```

Response (`200 OK`):
```json
{
  "accepted": true,
  "duplicate": false
}
```

Rules & safety:
- Requires an authenticated, non-revoked mTLS peer certificate (`401 Unauthorized` otherwise).
- Payload `text` must be non-empty and at most **1 MiB** (`1,048,576` bytes); otherwise returns `400 Bad Request`.
- Receiver verifies `contentHash` (when non-empty) against `BLAKE3(text)`; mismatch returns `422 Unprocessable Entity`.
- If the global `clipboardSyncEnabled` setting is `false`, per-peer `clipboardSync` is `false`, or the peer's `incomingPolicy` is `block`, receiver returns `403 Forbidden`.
- Anti-loop deduplication: if the incoming BLAKE3 hash matches the receiver's `last_hash`, receiver returns `{"accepted": true, "duplicate": true}` without re-emitting or re-broadcasting.
- OS clients suppress sensitive clips (Windows `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory = 0`; Android `EXTRA_IS_SENSITIVE`).

