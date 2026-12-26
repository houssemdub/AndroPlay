//! Virtual machine manager, runtime discovery, launch planning, and ADB bridge for AndroPlay.

pub mod adb;
pub mod backend;
pub mod bootstrap;
pub mod discovery;
pub mod snapshots;
pub mod window_embed;

pub use adb::{parse_adb_devices, AdbClient, AdbDevice};
pub use backend::{
    build_launch_plan, generate_avd_config_ini, InstanceManager, LaunchPlan, RunningInstance,
};
pub use bootstrap::{
    androplay_sdk_dir, clone_avd_data, create_avd_if_missing, install_qemu_via_winget,
    merge_config_ini, sanitize_avd_name,
};
pub use discovery::{discover_runtimes, RuntimeDiscovery};
pub use snapshots::{
    delete_avd_snapshot, list_avd_snapshots, load_avd_snapshot, parse_avd_snapshot_list,
    save_avd_snapshot, SnapshotInfo,
};
pub use window_embed::{
    arrange_windows_grid, compute_grid_rects, find_main_window_by_pid, toggle_borderless_window,
    WindowRect,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use androplay_core::{BackendKind, GpuBackend, InstanceConfig};

    use super::*;

    fn mock_discovery() -> RuntimeDiscovery {
        RuntimeDiscovery {
            adb_path: Some(PathBuf::from(r"C:\Android\Sdk\platform-tools\adb.exe")),
            android_emulator_path: Some(PathBuf::from(r"C:\Android\Sdk\emulator\emulator.exe")),
            sdkmanager_path: Some(PathBuf::from(
                r"C:\Android\Sdk\cmdline-tools\latest\bin\sdkmanager.bat",
            )),
            avdmanager_path: Some(PathBuf::from(
                r"C:\Android\Sdk\cmdline-tools\latest\bin\avdmanager.bat",
            )),
            qemu_path: Some(PathBuf::from(r"C:\Program Files\qemu\qemu-system-x86_64.exe")),
            crosvm_path: Some(PathBuf::from(
                r"C:\Program Files\Google\Play Games\current\emulator\crosvm.exe",
            )),
            wsa_installed: true,
        }
    }

    #[test]
    fn build_launch_plan_android_sdk() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("PixelGaming");
        instance.backend = BackendKind::AndroidSdk;
        instance.gpu = GpuBackend::VulkanHost;
        instance.avd_or_image_path = Some("Pixel_8_Pro_API_34".to_string());

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert_eq!(
            plan.program,
            PathBuf::from(r"C:\Android\Sdk\emulator\emulator.exe")
        );
        assert!(plan.args.windows(2).any(|w| w == ["-avd", "Pixel_8_Pro_API_34"]));
        assert!(plan.args.windows(2).any(|w| w == ["-cores", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["-memory", "8192"]));
        assert!(plan.args.windows(2).any(|w| w == ["-gpu", "host"]));
        assert!(plan.args.windows(2).any(|w| w == ["-feature", "Vulkan"]));
        assert!(plan.args.contains(&"-no-boot-anim".to_string()));
        assert!(plan.args.windows(2).any(|w| w == ["-skin", "1080x1920"]));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "ANDROID_SDK_ROOT" && v == r"C:\Android\Sdk"));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "ANDROID_HOME" && v == r"C:\Android\Sdk"));

        instance.gpu = GpuBackend::AngleD3d11;
        let angle_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(angle_plan
            .args
            .windows(2)
            .any(|w| w == ["-gpu", "angle_indirect"]));
        assert!(!angle_plan.args.contains(&"Vulkan".to_string()));
    }

    #[test]
    fn build_launch_plan_qemu_whpx() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("QemuAndroid");
        instance.backend = BackendKind::QemuWhpx;
        instance.avd_or_image_path = Some(r"D:\VMs\android-14.qcow2".to_string());

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert_eq!(
            plan.program,
            PathBuf::from(r"C:\Program Files\qemu\qemu-system-x86_64.exe")
        );
        assert!(plan.args.windows(2).any(|w| w == ["-accel", "whpx"]));
        assert!(plan.args.windows(2).any(|w| w == ["-smp", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["-m", "8192"]));
        assert!(plan.args.windows(2).any(|w| w == ["-vga", "virtio"]));
        assert!(plan.args.windows(2).any(|w| w == ["-display", "sdl,gl=on"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-netdev", "user,id=net0"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "virtio-net-pci,netdev=net0"]));
        assert!(plan
            .args
            .iter()
            .any(|a| a.contains(r"D:\VMs\android-14.qcow2")));
    }

    #[test]
    fn build_launch_plan_wsa_adb() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("WsaGaming");
        instance.backend = BackendKind::WsaAdb;
        instance.width = 1440;
        instance.height = 2560;
        instance.dpi = 480;

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert_eq!(
            plan.program,
            PathBuf::from(r"C:\Android\Sdk\platform-tools\adb.exe")
        );
        assert_eq!(plan.args, vec!["connect", "127.0.0.1:58526"]);
        assert!(plan.notes.iter().any(|n| n.contains("wm size 1440x2560")));
        assert!(plan.notes.iter().any(|n| n.contains("wm density 480")));
    }

    #[test]
    fn build_launch_plan_crosvm_custom() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("CrosvmGaming");
        instance.backend = BackendKind::CrosvmCustom;
        instance.avd_or_image_path = Some(r"D:\VMs\crosvm_userdata.img".to_string());

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert_eq!(
            plan.program,
            PathBuf::from(r"C:\Program Files\Google\Play Games\current\emulator\crosvm.exe")
        );
        assert!(plan.args.windows(2).any(|w| w == ["--cpus", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["--mem", "8192"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["--gpu", "backend=gfxstream"]));
        assert!(plan
            .args
            .iter()
            .any(|a| a.contains("crosvm_userdata.img")));
    }

    #[test]
    fn generate_avd_config_ini_formats_expected_keys() {
        let instance = InstanceConfig::create_preset_gaming_portrait("AvdTest");
        let ini = generate_avd_config_ini(&instance);

        assert!(ini.contains("hw.cpu.ncore=6"));
        assert!(ini.contains("hw.ramSize=8192"));
        assert!(ini.contains("hw.lcd.width=1080"));
        assert!(ini.contains("hw.lcd.height=1920"));
        assert!(ini.contains("hw.lcd.density=420"));
        assert!(ini.contains("hw.gpu.enabled=yes"));
        assert!(ini.contains("hw.gpu.mode=host"));
    }

    #[test]
    fn build_launch_plan_errors_when_backend_binary_missing() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("MissingBinary");
        instance.backend = BackendKind::QemuWhpx;
        let discovery = RuntimeDiscovery::default();

        let err = build_launch_plan(&instance, &discovery).unwrap_err();
        assert!(err.to_string().contains("qemu-system-x86_64.exe"));
    }
}
