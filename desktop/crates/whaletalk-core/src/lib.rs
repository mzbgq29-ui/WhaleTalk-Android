// SPDX-License-Identifier: MIT
//! Platform-independent algorithms and Android-compatible WhaleTalk wire formats.
//!
//! This workspace deliberately has no dependency on the Android JNI workspace or
//! the desktop UI. Callers own process supervision and supply monotonic times to
//! policy functions. Archive imports always validate in an isolated staging tree.

pub mod archive;
pub mod backup;
pub mod config_sync;
pub mod files;
pub mod logs;
pub mod policy;
pub mod redactor;
pub mod rules;
pub mod tavern;

/// Errors contain operational context, never the contents of credentials/cards.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("integrity check failed: {0}")]
    Integrity(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
