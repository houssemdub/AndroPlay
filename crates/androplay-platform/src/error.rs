//! Typed error definitions for `androplay-platform`.

use thiserror::Error;

/// Errors returned by Win32 FFI, process tuning, registry, shell, and windowing helpers.
#[derive(Debug, Error)]
pub enum PlatformError {
    /// Win32 API or OS error with context.
    #[error("{context}: {source}")]
    Os {
        /// Failing operation description.
        context: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// Win32 call failed without a `GetLastError` `io::Error` payload.
    #[error("{0}")]
    Win32(String),
    /// Invalid argument or state (e.g. null HWND, empty path, invalid URL).
    #[error("{0}")]
    InvalidInput(String),
    /// Operation is unsupported on the current platform.
    #[error("{0}")]
    Unsupported(String),
}

/// Crate-local result alias using [`PlatformError`].
pub type Result<T> = std::result::Result<T, PlatformError>;

pub(crate) trait ResultExt<T> {
    fn context(self, msg: &str) -> Result<T>;
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, std::io::Error> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|source| PlatformError::Os {
            context: msg.to_string(),
            source,
        })
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|source| PlatformError::Os {
            context: f(),
            source,
        })
    }
}

impl<T> ResultExt<T> for std::result::Result<T, std::num::TryFromIntError> {
    fn context(self, msg: &str) -> Result<T> {
        self.map_err(|e| PlatformError::InvalidInput(format!("{msg}: {e}")))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|e| PlatformError::InvalidInput(format!("{}: {e}", f())))
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| PlatformError::InvalidInput(msg.to_string()))
    }

    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| PlatformError::InvalidInput(f()))
    }
}

macro_rules! bail {
    ($($arg:tt)*) => {
        return Err($crate::error::PlatformError::Win32(format!($($arg)*)))
    };
}
pub(crate) use bail;
