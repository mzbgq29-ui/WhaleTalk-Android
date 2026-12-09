use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("I/O operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON operation failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("HTTP operation failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
    #[error(transparent)]
    Core(#[from] whaletalk_core::CoreError),
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid path: {0}")]
    InvalidPath(PathBuf),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("service is not ready: {0}")]
    NotReady(String),
    #[error("operation timed out: {0}")]
    Timeout(String),
    #[error("integrity check failed: {0}")]
    Integrity(String),
}

impl HostError {
    pub fn message(value: impl Into<String>) -> Self {
        Self::Invalid(value.into())
    }
}

pub type Result<T> = std::result::Result<T, HostError>;
