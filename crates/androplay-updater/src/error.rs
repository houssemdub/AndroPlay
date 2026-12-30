//! Typed error definitions for `androplay-updater`.

use thiserror::Error;

/// Errors returned by update checking, downloading, SHA-256 verification, and MSI launching.
#[derive(Debug, Error)]
pub enum UpdaterError {
    /// Underlying I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// Failing operation description.
        context: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// HTTP request failure.
    #[error("{context}: {source}")]
    Http {
        /// Failing request description.
        context: String,
        /// Underlying `ureq` error.
        #[source]
        source: Box<ureq::Error>,
    },
    /// JSON parsing failure.
    #[error("{context}: {source}")]
    Json {
        /// Failing parse description.
        context: String,
        /// Underlying `serde_json` error.
        #[source]
        source: serde_json::Error,
    },
    /// SHA-256 digest verification failed or digest format was invalid.
    #[error("{0}")]
    Verification(String),
    /// Release metadata is missing an expected field or asset.
    #[error("{0}")]
    MissingMetadata(String),
    /// Operation is unsupported on the current platform.
    #[error("{0}")]
    Unsupported(String),
}

/// Crate-local result alias using [`UpdaterError`].
pub type Result<T> = std::result::Result<T, UpdaterError>;

pub(crate) trait IntoUpdaterError {
    fn into_updater_error(self, context: String) -> UpdaterError;
}

impl IntoUpdaterError for std::io::Error {
    fn into_updater_error(self, context: String) -> UpdaterError {
        UpdaterError::Io {
            context,
            source: self,
        }
    }
}

impl IntoUpdaterError for ureq::Error {
    fn into_updater_error(self, context: String) -> UpdaterError {
        UpdaterError::Http {
            context,
            source: Box::new(self),
        }
    }
}

impl IntoUpdaterError for serde_json::Error {
    fn into_updater_error(self, context: String) -> UpdaterError {
        UpdaterError::Json {
            context,
            source: self,
        }
    }
}

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T, E: IntoUpdaterError> ResultExt<T> for std::result::Result<T, E> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|e| e.into_updater_error(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|e| e.into_updater_error(f()))
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| UpdaterError::MissingMetadata(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| UpdaterError::MissingMetadata(f()))
    }
}
