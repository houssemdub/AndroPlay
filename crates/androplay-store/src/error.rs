//! Typed error definitions for `androplay-store`.

use thiserror::Error;

/// Errors returned by repository indexing, HTTP downloads, SHA-256 verification, XAPK extraction,
/// and ADB package installation.
#[derive(Debug, Error)]
pub enum StoreError {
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
    /// JSON parsing or serialization failure.
    #[error("{context}: {source}")]
    Json {
        /// Failing operation description.
        context: String,
        /// Underlying `serde_json` error.
        #[source]
        source: serde_json::Error,
    },
    /// TOML deserialization failure.
    #[error("{context}: {source}")]
    TomlDeserialize {
        /// Failing operation description.
        context: String,
        /// Underlying TOML parser error.
        #[source]
        source: toml::de::Error,
    },
    /// TOML serialization failure.
    #[error("{context}: {source}")]
    TomlSerialize {
        /// Failing operation description.
        context: String,
        /// Underlying TOML serializer error.
        #[source]
        source: toml::ser::Error,
    },
    /// ZIP/XAPK archive error.
    #[error("{context}: {source}")]
    Zip {
        /// Failing operation description.
        context: String,
        /// Underlying `zip` error.
        #[source]
        source: zip::result::ZipError,
    },
    /// Core config error.
    #[error(transparent)]
    Core(#[from] androplay_core::CoreError),
    /// ADB installation error.
    #[error(transparent)]
    Adb(#[from] androplay_adb::AdbError),
    /// Validation, cancellation, verification, or format error.
    #[error("{0}")]
    Invalid(String),
}

/// Crate-local result alias using [`StoreError`].
pub type Result<T> = std::result::Result<T, StoreError>;

impl From<std::io::Error> for StoreError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            context: "I/O operation failed".to_string(),
            source,
        }
    }
}

pub(crate) trait IntoStoreError {
    fn into_store_error(self, context: String) -> StoreError;
}

impl IntoStoreError for std::io::Error {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::Io {
            context,
            source: self,
        }
    }
}

impl IntoStoreError for ureq::Error {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::Http {
            context,
            source: Box::new(self),
        }
    }
}

impl IntoStoreError for serde_json::Error {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::Json {
            context,
            source: self,
        }
    }
}

impl IntoStoreError for toml::de::Error {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::TomlDeserialize {
            context,
            source: self,
        }
    }
}

impl IntoStoreError for toml::ser::Error {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::TomlSerialize {
            context,
            source: self,
        }
    }
}

impl IntoStoreError for zip::result::ZipError {
    fn into_store_error(self, context: String) -> StoreError {
        StoreError::Zip {
            context,
            source: self,
        }
    }
}

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T, E: IntoStoreError> ResultExt<T> for std::result::Result<T, E> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|e| e.into_store_error(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|e| e.into_store_error(f()))
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| StoreError::Invalid(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| StoreError::Invalid(f()))
    }
}

macro_rules! bail {
    ($($arg:tt)*) => {
        return Err($crate::error::StoreError::Invalid(format!($($arg)*)))
    };
}
pub(crate) use bail;
