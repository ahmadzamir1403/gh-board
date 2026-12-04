use serde::Serialize;
use thiserror::Error;

/// Unified application error returned across Tauri IPC commands and internal services.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("HTTP request error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("GitHub API error (status {status}): {message}")]
    GitHubApi { status: u16, message: String },

    #[error("GitHub GraphQL error: {0}")]
    GraphQL(String),

    #[error("Rate limit exceeded; resets at {reset_at:?}")]
    RateLimited { reset_at: Option<String> },

    #[error("Resource not found: {0}")]
    NotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Sync error: {0}")]
    Sync(String),

    #[error("Keyring error: {0}")]
    Keyring(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Internal error: {0}")]
    Internal(String),
}

pub type AppResult<T> = Result<T, AppError>;

/// Dedicated error alias for the sync engine (`StatusBackend` trait).
pub type SyncError = AppError;

/// Tauri v2 requires command errors to implement `serde::Serialize`.
impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
