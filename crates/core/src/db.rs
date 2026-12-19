use crate::error::Result;
use crate::types::{
    AppSettings, ClipboardItem, ConflictPolicy, DeviceOs, IncomingPolicy, TransferDirection,
    TransferRecord, TransferStatus, DEFAULT_TRANSFER_PORT,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct StoredPeer {
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub pubkey: Vec<u8>,
    pub cert_der: Vec<u8>,
    pub cert_fp: String,
    pub incoming_policy: IncomingPolicy,
    pub destination_dir: Option<String>,
    pub conflict_policy: ConflictPolicy,
    pub clipboard_sync: bool,
    pub last_ip: Option<String>,
    pub last_port: Option<u16>,
    pub last_seen_at: Option<i64>,
    pub paired_at: i64,
    pub revoked: bool,
}

#[derive(Clone)]
pub struct StateStore {
    conn: Arc<Mutex<Connection>>,
}

impl StateStore {
    pub fn open(db_path: impl AsRef<Path>, default_settings: &AppSettings) -> Result<Self> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;

        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS peers (
                device_id       TEXT PRIMARY KEY,
                name            TEXT NOT NULL,
                os              TEXT NOT NULL,
                pubkey          BLOB NOT NULL,
                cert_der        BLOB NOT NULL,
                cert_fp         TEXT NOT NULL,
                incoming_policy TEXT NOT NULL DEFAULT 'ask',
                destination_dir TEXT,
                conflict_policy TEXT NOT NULL DEFAULT 'auto_rename',
                clipboard_sync  INTEGER NOT NULL DEFAULT 1,
                last_ip         TEXT,
                last_port       INTEGER,
                last_seen_at    INTEGER,
                paired_at       INTEGER NOT NULL,
                revoked         INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_peers_cert_der ON peers(cert_der);

            CREATE TABLE IF NOT EXISTS transfers (
                transfer_id       TEXT PRIMARY KEY,
                peer_id           TEXT NOT NULL,
                peer_name         TEXT NOT NULL,
                direction         TEXT NOT NULL,
                root_name         TEXT NOT NULL,
                total_bytes       INTEGER NOT NULL,
                transferred_bytes INTEGER NOT NULL DEFAULT 0,
                file_count        INTEGER NOT NULL DEFAULT 0,
                status            TEXT NOT NULL,
                destination_dir   TEXT,
                error_message     TEXT,
                created_at        INTEGER NOT NULL,
                finished_at       INTEGER
            );

            CREATE INDEX IF NOT EXISTS idx_transfers_created_at ON transfers(created_at DESC);

            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS clipboard_history (
                id           TEXT PRIMARY KEY,
                peer_id      TEXT NOT NULL,
                peer_name    TEXT NOT NULL,
                direction    TEXT NOT NULL,
                content      TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                created_at   INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_clipboard_created_at ON clipboard_history(created_at DESC);
            "#,
        )?;

        let has_clipboard_sync: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(peers)")?;
            let names: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(|r| r.ok())
                .collect();
            names.iter().any(|n| n == "clipboard_sync")
        };
        if !has_clipboard_sync {
            conn.execute(
                "ALTER TABLE peers ADD COLUMN clipboard_sync INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }

        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.ensure_default_settings(default_settings)?;
        store.cleanup_interrupted_transfers()?;
        Ok(store)
    }

    fn cleanup_interrupted_transfers(&self) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transfers SET status = 'failed', error_message = 'Interrupted', finished_at = ?1 WHERE status IN ('pending', 'accepted', 'in_progress')",
            params![now],
        )?;
        Ok(())
    }

    fn ensure_default_settings(&self, defaults: &AppSettings) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let insert = |k: &str, v: &str| -> rusqlite::Result<()> {
            conn.execute(
                "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
            Ok(())
        };
        insert("device_name", &defaults.device_name)?;
        insert("default_download_dir", &defaults.default_download_dir)?;
        insert(
            "default_conflict_policy",
            defaults.default_conflict_policy.as_str(),
        )?;
        insert("listen_port", &defaults.listen_port.to_string())?;
        insert(
            "launch_at_login",
            if defaults.launch_at_login {
                "true"
            } else {
                "false"
            },
        )?;
        insert(
            "clipboard_sync_enabled",
            if defaults.clipboard_sync_enabled {
                "true"
            } else {
                "false"
            },
        )?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut device_name = String::from("Argo Device");
        let mut default_download_dir = String::from(".");
        let mut default_conflict_policy = ConflictPolicy::AutoRename;
        let mut listen_port = DEFAULT_TRANSFER_PORT;
        let mut launch_at_login = false;
        let mut clipboard_sync_enabled = true;

        for r in rows {
            let (k, v) = r?;
            match k.as_str() {
                "device_name" => device_name = v,
                "default_download_dir" => default_download_dir = v,
                "default_conflict_policy" => default_conflict_policy = ConflictPolicy::from_db(&v),
                "listen_port" => listen_port = v.parse().unwrap_or(DEFAULT_TRANSFER_PORT),
                "launch_at_login" => launch_at_login = v == "true",
                "clipboard_sync_enabled" => clipboard_sync_enabled = v != "false",
                _ => {}
            }
        }

        Ok(AppSettings {
            device_name,
            default_download_dir,
            default_conflict_policy,
            listen_port,
            launch_at_login,
            clipboard_sync_enabled,
        })
    }

    pub fn save_settings(&self, s: &AppSettings) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let upsert = |k: &str, v: &str| -> rusqlite::Result<()> {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
            Ok(())
        };
        upsert("device_name", &s.device_name)?;
        upsert("default_download_dir", &s.default_download_dir)?;
        upsert("default_conflict_policy", s.default_conflict_policy.as_str())?;
        upsert("listen_port", &s.listen_port.to_string())?;
        upsert(
            "launch_at_login",
            if s.launch_at_login { "true" } else { "false" },
        )?;
        upsert(
            "clipboard_sync_enabled",
            if s.clipboard_sync_enabled {
                "true"
            } else {
                "false"
            },
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_paired_peer(
        &self,
        device_id: &str,
        name: &str,
        os: DeviceOs,
        pubkey: &[u8],
        cert_der: &[u8],
        cert_fp: &str,
        last_ip: Option<&str>,
        last_port: Option<u16>,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO peers (
                device_id, name, os, pubkey, cert_der, cert_fp,
                last_ip, last_port, last_seen_at, paired_at, revoked
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, 0)
            ON CONFLICT(device_id) DO UPDATE SET
                name = excluded.name,
                os = excluded.os,
                pubkey = excluded.pubkey,
                cert_der = excluded.cert_der,
                cert_fp = excluded.cert_fp,
                last_ip = COALESCE(excluded.last_ip, peers.last_ip),
                last_port = COALESCE(excluded.last_port, peers.last_port),
                last_seen_at = excluded.last_seen_at,
                paired_at = excluded.paired_at,
                revoked = 0
            "#,
            params![
                device_id,
                name,
                os.as_str(),
                pubkey,
                cert_der,
                cert_fp,
                last_ip,
                last_port.map(|p| p as i64),
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get_peer(&self, device_id: &str) -> Result<Option<StoredPeer>> {
        let conn = self.conn.lock().unwrap();
        let peer = conn
            .query_row(
                "SELECT device_id, name, os, pubkey, cert_der, cert_fp, incoming_policy, destination_dir, conflict_policy, last_ip, last_port, last_seen_at, paired_at, revoked, clipboard_sync FROM peers WHERE device_id = ?1 AND revoked = 0",
                params![device_id],
                row_to_peer,
            )
            .optional()?;
        Ok(peer)
    }

    pub fn get_peer_by_cert_der(&self, cert_der: &[u8]) -> Result<Option<StoredPeer>> {
        let conn = self.conn.lock().unwrap();
        let peer = conn
            .query_row(
                "SELECT device_id, name, os, pubkey, cert_der, cert_fp, incoming_policy, destination_dir, conflict_policy, last_ip, last_port, last_seen_at, paired_at, revoked, clipboard_sync FROM peers WHERE cert_der = ?1 AND revoked = 0",
                params![cert_der],
                row_to_peer,
            )
            .optional()?;
        Ok(peer)
    }

    pub fn list_paired_peers(&self) -> Result<Vec<StoredPeer>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT device_id, name, os, pubkey, cert_der, cert_fp, incoming_policy, destination_dir, conflict_policy, last_ip, last_port, last_seen_at, paired_at, revoked, clipboard_sync FROM peers WHERE revoked = 0 ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], row_to_peer)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn revoke_peer(&self, device_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE peers SET revoked = 1 WHERE device_id = ?1",
            params![device_id],
        )?;
        Ok(())
    }

    pub fn update_peer_policy(
        &self,
        device_id: &str,
        incoming_policy: IncomingPolicy,
        destination_dir: Option<&str>,
        conflict_policy: ConflictPolicy,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE peers SET incoming_policy = ?2, destination_dir = ?3, conflict_policy = ?4 WHERE device_id = ?1",
            params![
                device_id,
                incoming_policy.as_str(),
                destination_dir,
                conflict_policy.as_str()
            ],
        )?;
        Ok(())
    }

    pub fn update_peer_endpoint(
        &self,
        device_id: &str,
        name: &str,
        ip: &str,
        port: u16,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE peers SET name = ?2, last_ip = ?3, last_port = ?4, last_seen_at = ?5 WHERE device_id = ?1 AND revoked = 0",
            params![device_id, name, ip, port as i64, now],
        )?;
        Ok(())
    }

    pub fn upsert_transfer(&self, rec: &TransferRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO transfers (
                transfer_id, peer_id, peer_name, direction, root_name,
                total_bytes, transferred_bytes, file_count, status,
                destination_dir, error_message, created_at, finished_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(transfer_id) DO UPDATE SET
                transferred_bytes = excluded.transferred_bytes,
                status = excluded.status,
                destination_dir = COALESCE(excluded.destination_dir, transfers.destination_dir),
                error_message = excluded.error_message,
                finished_at = excluded.finished_at
            "#,
            params![
                rec.transfer_id,
                rec.peer_id,
                rec.peer_name,
                rec.direction.as_str(),
                rec.root_name,
                rec.total_bytes as i64,
                rec.transferred_bytes as i64,
                rec.file_count as i64,
                rec.status.as_str(),
                rec.destination_dir,
                rec.error_message,
                rec.created_at,
                rec.finished_at,
            ],
        )?;
        Ok(())
    }

    pub fn update_transfer_progress(
        &self,
        transfer_id: &str,
        transferred_bytes: u64,
        status: TransferStatus,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transfers SET transferred_bytes = ?2, status = ?3 WHERE transfer_id = ?1",
            params![transfer_id, transferred_bytes as i64, status.as_str()],
        )?;
        Ok(())
    }

    pub fn finish_transfer(
        &self,
        transfer_id: &str,
        status: TransferStatus,
        transferred_bytes: u64,
        error_message: Option<&str>,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE transfers SET status = ?2, transferred_bytes = ?3, error_message = ?4, finished_at = ?5 WHERE transfer_id = ?1",
            params![
                transfer_id,
                status.as_str(),
                transferred_bytes as i64,
                error_message,
                now
            ],
        )?;
        Ok(())
    }

    pub fn update_peer_clipboard_sync(&self, device_id: &str, enabled: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE peers SET clipboard_sync = ?2 WHERE device_id = ?1",
            params![device_id, if enabled { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn insert_clipboard_item(&self, item: &ClipboardItem) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT OR REPLACE INTO clipboard_history (
                id, peer_id, peer_name, direction, content, content_hash, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            "#,
            params![
                item.id,
                item.peer_id,
                item.peer_name,
                item.direction.as_str(),
                item.text,
                item.content_hash,
                item.created_at,
            ],
        )?;
        conn.execute(
            "DELETE FROM clipboard_history WHERE id NOT IN (SELECT id FROM clipboard_history ORDER BY created_at DESC LIMIT 50)",
            [],
        )?;
        Ok(())
    }

    pub fn list_clipboard_history(&self, limit: usize) -> Result<Vec<ClipboardItem>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, peer_id, peer_name, direction, content, content_hash, created_at FROM clipboard_history ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(ClipboardItem {
                id: row.get(0)?,
                peer_id: row.get(1)?,
                peer_name: row.get(2)?,
                direction: TransferDirection::from_db(&row.get::<_, String>(3)?),
                text: row.get(4)?,
                content_hash: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_clipboard_item(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM clipboard_history WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn clear_clipboard_history(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM clipboard_history", [])?;
        Ok(())
    }

    pub fn list_transfers(&self, limit: usize) -> Result<Vec<TransferRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT transfer_id, peer_id, peer_name, direction, root_name, total_bytes, transferred_bytes, file_count, status, destination_dir, error_message, created_at, finished_at FROM transfers ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(TransferRecord {
                transfer_id: row.get(0)?,
                peer_id: row.get(1)?,
                peer_name: row.get(2)?,
                direction: TransferDirection::from_db(&row.get::<_, String>(3)?),
                root_name: row.get(4)?,
                total_bytes: row.get::<_, i64>(5)? as u64,
                transferred_bytes: row.get::<_, i64>(6)? as u64,
                file_count: row.get::<_, i64>(7)? as u64,
                status: TransferStatus::from_db(&row.get::<_, String>(8)?),
                destination_dir: row.get(9)?,
                error_message: row.get(10)?,
                created_at: row.get(11)?,
                finished_at: row.get(12)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn row_to_peer(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredPeer> {
    Ok(StoredPeer {
        device_id: row.get(0)?,
        name: row.get(1)?,
        os: DeviceOs::from_str_lossy(&row.get::<_, String>(2)?),
        pubkey: row.get(3)?,
        cert_der: row.get(4)?,
        cert_fp: row.get(5)?,
        incoming_policy: IncomingPolicy::from_db(&row.get::<_, String>(6)?),
        destination_dir: row.get(7)?,
        conflict_policy: ConflictPolicy::from_db(&row.get::<_, String>(8)?),
        last_ip: row.get(9)?,
        last_port: row.get::<_, Option<i64>>(10)?.map(|p| p as u16),
        last_seen_at: row.get(11)?,
        paired_at: row.get(12)?,
        revoked: row.get::<_, i64>(13)? != 0,
        clipboard_sync: row.get::<_, i64>(14)? != 0,
    })
}
