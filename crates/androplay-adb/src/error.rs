//! Typed error definitions for `androplay-adb`.

use thiserror::Error;

/// Errors returned by ADB command execution, file/screenshot operations, and snapshot management.
#[derive(Debug, Error)]
pub enum AdbError {
    /// `adb.exe` was not found in discovery paths.
    #[error("{0}")]
    NotFound(String),
    /// Underlying I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// Failing operation description.
        context: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// `adb.exe` exited with a non-zero status code.
    #[error("{0}")]
    CommandFailed(String),
    /// Invalid argument (e.g. non-UTF-8 path, invalid rotation, invalid package or snapshot name).
    #[error("{0}")]
    InvalidInput(String),
    /// Device operation timed out or returned an empty payload.
    #[error("{0}")]
    DeviceError(String),
}

/// Crate-local result alias using [`AdbError`].
pub type Result<T> = std::result::Result<T, AdbError>;

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, std::io::Error> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|source| AdbError::Io {
            context: msg.to_string(),
            source,
        })
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|source| AdbError::Io {
            context: f(),
            source,
        })
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| AdbError::InvalidInput(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| AdbError::InvalidInput(f()))
    }
}
