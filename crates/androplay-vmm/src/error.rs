//! Typed error definitions for `androplay-vmm`.

use thiserror::Error;

/// Errors returned by VM runtime discovery, launch planning, and process management.
#[derive(Debug, Error)]
pub enum VmmError {
    /// Underlying I/O error with operation context.
    #[error("{context}: {source}")]
    Io {
        /// Failing operation description.
        context: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Required backend binary (`emulator.exe`, `qemu-system-x86_64.exe`, `adb.exe`, `crosvm.exe`) is missing.
    #[error("{0}")]
    MissingBinary(String),
    /// Instance is not running.
    #[error("instance {0} is not running")]
    NotRunning(uuid::Uuid),
    /// Instance is already running.
    #[error("{0}")]
    AlreadyRunning(String),
    /// Configured bridged TAP/network adapter was not found on the host.
    #[error("{0}")]
    MissingNetworkAdapter(String),
    /// Platform error (e.g. efficiency mode / process control).
    #[error(transparent)]
    Platform(#[from] androplay_platform::PlatformError),
}

/// Crate-local result alias using [`VmmError`].
pub type Result<T> = std::result::Result<T, VmmError>;

pub(crate) trait ResultExt<T> {
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, std::io::Error> {
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.map_err(|source| VmmError::Io {
            context: f(),
            source,
        })
    }
}

impl<T> ResultExt<T> for Option<T> {
    fn with_context<F: FnOnce() -> String>(self, f: F) -> Result<T> {
        self.ok_or_else(|| VmmError::MissingBinary(f()))
    }
}

pub(crate) trait OptionContext<T> {
    fn context(self, msg: &str) -> Result<T>;
}

impl<T> OptionContext<T> for Option<T> {
    fn context(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| VmmError::MissingBinary(msg.to_string()))
    }
}
