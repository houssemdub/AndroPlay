//! ADB device-target resolution.

use androplay_adb::{AdbClient, AdbDevice};
use anyhow::{bail, Result};

/// Picks the single online device from `devices`, or explains why that is not possible.
pub fn pick_single_online(devices: Vec<AdbDevice>) -> Result<String> {
    let online: Vec<_> = devices
        .into_iter()
        .filter(|d| d.state == "device")
        .collect();
    match online.len() {
        0 => bail!("no online ADB devices found; start an instance or pass --serial"),
        1 => Ok(online
            .into_iter()
            .next()
            .map(|d| d.serial)
            .unwrap_or_default()),
        n => {
            let list = online
                .iter()
                .map(|d| d.serial.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            bail!("found {n} online ADB devices ({list}); specify one with --serial")
        }
    }
}

/// Returns `serial` if provided, otherwise the only online ADB device.
pub fn resolve_serial(adb: &AdbClient, serial: Option<&str>) -> Result<String> {
    match serial {
        Some(s) => Ok(s.to_string()),
        None => pick_single_online(adb.devices()?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(serial: &str, state: &str) -> AdbDevice {
        AdbDevice {
            serial: serial.into(),
            state: state.into(),
            model: None,
        }
    }

    #[test]
    fn picks_only_online_device() {
        let got = pick_single_online(vec![dev("a", "offline"), dev("b", "device")]).unwrap();
        assert_eq!(got, "b");
    }

    #[test]
    fn rejects_zero_or_many() {
        assert!(pick_single_online(vec![]).is_err());
        let err = pick_single_online(vec![dev("a", "device"), dev("b", "device")]).unwrap_err();
        assert!(err.to_string().contains("a, b"));
    }
}
