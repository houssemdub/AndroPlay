//! Guest network modes.

use serde::{Deserialize, Serialize};

/// Network connectivity mode for an Android emulator instance.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum NetworkMode {
    /// Standard user-mode NAT networking (default).
    #[default]
    NatDefault,
    /// Bridged L2 TAP adapter networking on the host.
    BridgedTap {
        /// Host Windows network interface / TAP adapter name.
        interface_name: String,
        /// Optional MAC address override for the guest Wi-Fi/NIC.
        #[serde(default)]
        mac_address: Option<String>,
    },
}
