//! Typed error definitions for `androplay-bootstrap`.

use thiserror::Error;

/// Errors returned by host bootstrap (`winget` QEMU install, AVD creation/cloning, QCOW2 linked clones).
#[derive(Debug, Error)]
pub enum BootstrapError {
    /// Underlying I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// Failing operation description.
        context: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Required tool or system image is missing.
    #[error("{0}")]
    MissingPrerequisite(String),
    /// External bootstrap command failed.
    #[error("{0}")]
    CommandFailed(String),
    /// Invalid path or state (e.g. missing source AVD or existing destination AVD).
    #[error("{0}")]
    InvalidState(String),
    /// Platform helper error (e.g. TAP adapter creation).
    #[error(transparent)]
    Platform(#[from] androplay_platform::PlatformError),
}

/// Crate-local result alias using [`BootstrapError`].
pub type Result<T> = std::result::Result<T, BootstrapError>;

impl From<std::io::Error> for BootstrapError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            context: "I/O operation failed".to_string(),
            source,
        }
    }
}

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, std::io::Error> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|source| BootstrapError::Io {
            context: msg.to_string(),
            source,
        })
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|source| BootstrapError::Io {
            context: f(),
            source,
        })
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| BootstrapError::MissingPrerequisite(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| BootstrapError::MissingPrerequisite(f()))
    }
}
