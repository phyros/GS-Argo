use thiserror::Error;

#[derive(Debug, Error)]
pub enum ArgoError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("SQLite error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("TLS error: {0}")]
    Tls(String),

    #[error("Crypto error: {0}")]
    Crypto(String),

    #[error("Invalid PIN ({attempts_remaining} attempts remaining)")]
    InvalidPin { attempts_remaining: u8 },

    #[error("Pairing session expired or invalidated")]
    PinExpired,

    #[error("Too many pairing attempts; please wait")]
    RateLimited,

    #[error("Protocol error: {0}")]
    Protocol(String),

    #[error("Invalid manifest path: {0}")]
    PathInvalid(String),

    #[error("Insufficient disk space: need {needed} bytes, available {available} bytes")]
    InsufficientSpace { needed: u64, available: u64 },

    #[error("Peer not found: {0}")]
    PeerNotFound(String),

    #[error("Peer is not paired: {0}")]
    PeerNotPaired(String),

    #[error("Transfer not found: {0}")]
    TransferNotFound(String),

    #[error("Transfer rejected: {0}")]
    TransferRejected(String),

    #[error("Transfer cancelled")]
    Cancelled,

    #[error("Checksum mismatch for file {0}")]
    ChecksumMismatch(String),
}

pub type Result<T> = std::result::Result<T, ArgoError>;
