//! Typed error definitions for `androplay-core`.

use thiserror::Error;

/// Errors returned by `androplay-core` configuration, fleet, and theme operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Underlying I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// Human-readable description of the failing operation.
        context: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// TOML deserialization failure.
    #[error("{context}: {source}")]
    TomlDeserialize {
        /// Human-readable context.
        context: String,
        /// Underlying TOML parser error.
        #[source]
        source: toml::de::Error,
    },
    /// TOML serialization failure.
    #[error("{context}: {source}")]
    TomlSerialize {
        /// Human-readable context.
        context: String,
        /// Underlying TOML serializer error.
        #[source]
        source: toml::ser::Error,
    },
    /// JSON serialization or deserialization failure.
    #[error("{context}: {source}")]
    Json {
        /// Human-readable context.
        context: String,
        /// Underlying JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// Validation or domain error.
    #[error("{0}")]
    InvalidInput(String),
}

/// Crate-local result alias using [`CoreError`].
pub type Result<T> = std::result::Result<T, CoreError>;

pub(crate) trait IntoCoreError {
    fn into_core_error(self, context: String) -> CoreError;
}

impl IntoCoreError for std::io::Error {
    fn into_core_error(self, context: String) -> CoreError {
        CoreError::Io {
            context,
            source: self,
        }
    }
}

impl IntoCoreError for toml::de::Error {
    fn into_core_error(self, context: String) -> CoreError {
        CoreError::TomlDeserialize {
            context,
            source: self,
        }
    }
}

impl IntoCoreError for toml::ser::Error {
    fn into_core_error(self, context: String) -> CoreError {
        CoreError::TomlSerialize {
            context,
            source: self,
        }
    }
}

impl IntoCoreError for serde_json::Error {
    fn into_core_error(self, context: String) -> CoreError {
        CoreError::Json {
            context,
            source: self,
        }
    }
}

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T, E: IntoCoreError> ResultExt<T> for std::result::Result<T, E> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|e| e.into_core_error(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|e| e.into_core_error(f()))
    }
}
