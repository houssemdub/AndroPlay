//! Virtual machine manager, runtime discovery, launch planning, and ADB bridge for AndroPlay.

pub mod backend;
pub mod discovery;
pub mod doctor;
pub mod error;

pub use backend::{
    build_android_sdk_plan_with_host_hz, build_launch_plan, generate_avd_config_ini,
    generate_avd_config_ini_with_host_hz, is_auxiliary_helper_process, resolve_guest_vsync_hz,
    resolve_render_dimensions, InstanceManager, LaunchPlan, RunningInstance,
};
pub use discovery::{default_avd_root, discover_runtimes, RuntimeDiscovery};
pub use doctor::{run_doctor, CheckStatus, DoctorCheck, DoctorReport};
pub use error::{Result, VmmError};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use androplay_core::{BackendKind, FpsCap, GpuBackend, InstanceConfig, NetworkMode};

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
            qemu_path: Some(PathBuf::from(
                r"C:\Program Files\qemu\qemu-system-x86_64.exe",
            )),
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
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-avd", "Pixel_8_Pro_API_34"]));
        assert!(plan.args.windows(2).any(|w| w == ["-cores", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["-memory", "8192"]));
        assert!(plan.args.windows(2).any(|w| w == ["-gpu", "host"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-feature", "-GLPipeChecksum"]));
        assert!(plan.args.windows(2).any(|w| w == ["-feature", "Vulkan"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-feature", "VulkanBatchedDescriptorSetUpdate"]));
        assert!(!plan.args.contains(&"-prop".to_string()));
        assert!(plan.args.contains(&"-no-boot-anim".to_string()));
        assert!(plan.args.windows(2).any(|w| w == ["-skin", "1080x1920"]));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "__GL_SHADER_DISK_CACHE" && v == "1"));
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
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-machine", "q35,accel=whpx,kernel-irqchip=off"]));
        assert!(plan.args.windows(2).any(|w| w == ["-cpu", "host"]));
        assert!(plan.args.windows(2).any(|w| w == ["-smp", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["-m", "8192"]));
        assert!(plan.args.windows(2).any(|w| w == ["-device", "qemu-xhci"]));
        assert!(plan.args.windows(2).any(|w| w == ["-device", "usb-tablet"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-audiodev", "dsound,id=snd0,out.buffer-length=20000,timer-period=5000"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "ich9-intel-hda"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "hda-output,audiodev=snd0"]));
        assert!(plan.args.windows(2).any(|w| w == ["-vga", "none"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "virtio-vga-gl,xres=1080,yres=1920"]));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "SDL_VIDEO_CENTERED" && v == "1"));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "virtio-blk-pci,drive=disk0"]));
        assert!(!plan.args.iter().any(|a| a.contains("iothread")));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "virtio-keyboard-pci"]));
        assert!(plan.args.windows(2).any(|w| w == ["-display", "sdl,gl=on"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-netdev", "user,id=net0,hostfwd=tcp:127.0.0.1:5555-:5555"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-device", "virtio-net-pci,netdev=net0"]));
        assert!(plan
            .args
            .iter()
            .any(|a| a.contains(r"D:\VMs\android-14.qcow2")));

        // Boot ISO + direct kernel/initrd support for BlissOS / Android-x86.
        instance.boot_iso_path = Some(r"D:\ISOs\BlissOS-16.iso".to_string());
        instance.kernel_path = Some(r"D:\VMs\bzImage".to_string());
        instance.initrd_path = Some(r"D:\VMs\initrd.img".to_string());
        let iso_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(iso_plan
            .args
            .windows(2)
            .any(|w| w == ["-cdrom", r"D:\ISOs\BlissOS-16.iso"]));
        assert!(iso_plan.args.windows(2).any(|w| w == ["-boot", "d"]));
        assert!(iso_plan
            .args
            .windows(2)
            .any(|w| w == ["-kernel", r"D:\VMs\bzImage"]));
        assert!(iso_plan
            .args
            .windows(2)
            .any(|w| w == ["-initrd", r"D:\VMs\initrd.img"]));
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
        instance.kernel_path = Some(r"D:\VMs\kernel-ranchu".to_string());
        instance.initrd_path = Some(r"D:\VMs\ramdisk.img".to_string());

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert_eq!(
            plan.program,
            PathBuf::from(r"C:\Program Files\Google\Play Games\current\emulator\crosvm.exe")
        );
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["--hypervisor", "whpx"]));
        assert!(plan.args.windows(2).any(|w| w == ["--cpus", "6"]));
        assert!(plan.args.windows(2).any(|w| w == ["--mem", "8192"]));
        assert!(plan.args.contains(&"--no-balloon".to_string()));
        assert!(plan.args.contains(&"--host-cpu-topology".to_string()));
        assert!(plan.args.contains(&"--display-window-keyboard".to_string()));
        assert!(plan.args.contains(&"--display-window-mouse".to_string()));
        assert!(plan.args.contains(&"--virtio-snd".to_string()));
        assert!(plan.args.windows(2).any(|w| {
            w[0] == "--gpu"
                && w[1].contains("backend=gfxstream")
                && w[1].contains("wsi=vk")
                && w[1].contains("width=1080")
                && w[1].contains("height=1920")
        }));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["--block", r"path=D:\VMs\crosvm_userdata.img,ro=false"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-i", r"D:\VMs\ramdisk.img"]));
        assert_eq!(plan.args.last().map(String::as_str), Some(r"D:\VMs\kernel-ranchu"));
    }

    #[test]
    fn generate_avd_config_ini_formats_expected_keys() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("AvdTest");
        let ini = generate_avd_config_ini_with_host_hz(&instance, 60);

        assert!(ini.contains("hw.cpu.ncore=6"));
        assert!(ini.contains("hw.ramSize=8192"));
        assert!(ini.contains("vm.heapSize=512M"));
        assert!(ini.contains("hw.lcd.width=1080"));
        assert!(ini.contains("hw.lcd.height=1920"));
        assert!(ini.contains("hw.lcd.density=420"));
        assert!(ini.contains("hw.lcd.vsync=165"));
        assert!(ini.contains("hw.gpu.enabled=yes"));
        assert!(ini.contains("hw.gpu.mode=host"));
        assert!(ini.contains("hw.gpu.blacklisted=no"));
        assert!(ini.contains("hw.gltransport=pipe"));
        assert!(ini.contains("hw.gltransport.asg.dataRingSize=131072"));
        assert!(ini.contains("hw.gltransport.asg.writeBufferSize=4194304"));
        assert!(ini.contains("disk.cachePartition.size=1024M"));
        assert!(ini.contains("showDeviceFrame=no"));
        assert!(ini.contains("hw.gps=no"));

        // Unlimited + vsync=true matches host refresh (60 Hz) instead of 144 Hz judder.
        instance.ram_mb = 4096;
        instance.cpu_cores = 8;
        instance.fps_cap = FpsCap::Unlimited;
        instance.vsync = true;
        let low_ram_ini = generate_avd_config_ini_with_host_hz(&instance, 60);
        assert!(low_ram_ini.contains("vm.heapSize=256M"));
        assert!(low_ram_ini.contains("hw.cpu.ncore=6"));
        assert!(low_ram_ini.contains("hw.lcd.vsync=60"));

        // Unlimited + vsync=false uses 2x integer multiple of host refresh (120 Hz on 60 Hz).
        instance.vsync = false;
        let uncapped_ini = generate_avd_config_ini_with_host_hz(&instance, 60);
        assert!(uncapped_ini.contains("hw.lcd.vsync=120"));

        // render_scale scales render width/height/dpi cleanly to even pixels.
        instance.graphics.render_scale = 0.75;
        let scaled_ini = generate_avd_config_ini_with_host_hz(&instance, 60);
        assert!(scaled_ini.contains("hw.lcd.width=810"));
        assert!(scaled_ini.contains("hw.lcd.height=1440"));
        assert!(scaled_ini.contains("hw.lcd.density=315"));
    }

    #[test]
    fn auxiliary_helper_process_filter_identifies_netsimd_and_adb() {
        assert!(is_auxiliary_helper_process("netsimd.exe"));
        assert!(is_auxiliary_helper_process("adb.exe"));
        assert!(is_auxiliary_helper_process("crashpad_handler.exe"));
        assert!(!is_auxiliary_helper_process("qemu-system-x86_64.exe"));
        assert!(!is_auxiliary_helper_process("emulator.exe"));
    }

    #[test]
    fn build_launch_plan_wires_advanced_graphics_config() {
        use androplay_core::{AngleBackend, GlEsVersion, GpuPowerMode};

        let mut instance = InstanceConfig::create_preset_gaming_portrait("AdvGfx");
        instance.backend = BackendKind::AndroidSdk;
        instance.gpu = GpuBackend::VulkanHost;
        instance.graphics.shader_cache = false;
        instance.graphics.gpu_cache_size_mb = 1024;
        instance.graphics.hw_video_decode = true;
        instance.graphics.gl_es_version = GlEsVersion::Es32;
        instance.graphics.gpu_power_mode = GpuPowerMode::HighPerformance;
        instance.graphics.gpu_adapter_index = Some(1);

        let plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(plan.args.windows(2).any(|w| w == ["-feature", "Vulkan"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-feature", "GLDirectMem"]));
        assert!(plan
            .args
            .windows(2)
            .any(|w| w == ["-feature", "GLESDynamicVersion"]));
        assert!(!plan.args.contains(&"HWDecoder".to_string()));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "MESA_SHADER_CACHE_DISABLE" && v == "1"));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "MESA_SHADER_CACHE_MAX_SIZE" && v == "1024M"));
        assert!(plan
            .env
            .iter()
            .any(|(k, v)| k == "ANDROID_EMU_ENABLE_VULKAN" && v == "1"));

        // SwiftShader overrides GPU mode and disables Vulkan.
        instance.graphics.angle_backend = AngleBackend::SwiftShader;
        let swift_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(swift_plan
            .args
            .windows(2)
            .any(|w| w == ["-gpu", "swiftshader_indirect"]));
        assert!(!swift_plan.args.contains(&"Vulkan".to_string()));
        assert!(swift_plan
            .env
            .iter()
            .any(|(k, v)| k == "ANDROID_EMU_ENABLE_VULKAN" && v == "0"));

        // QEMU WHPX includes virtio-vga-gl when Vulkan/VirtioGpu is enabled.
        instance.backend = BackendKind::QemuWhpx;
        instance.graphics.angle_backend = AngleBackend::Auto;
        instance.graphics.vulkan_enabled = true;
        let qemu_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(qemu_plan
            .args
            .windows(2)
            .any(|w| w[0] == "-device" && w[1].starts_with("virtio-vga-gl")));
        assert!(qemu_plan.notes.iter().any(|n| n.contains("adapter #1")));
    }

    #[test]
    fn build_launch_plan_errors_when_backend_binary_missing() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("MissingBinary");
        instance.backend = BackendKind::QemuWhpx;
        let discovery = RuntimeDiscovery::default();

        let err = build_launch_plan(&instance, &discovery).unwrap_err();
        assert!(err.to_string().contains("qemu-system-x86_64.exe"));
    }

    #[test]
    fn build_launch_plan_bridged_tap_vsync_rate_and_cold_boot() {
        let mut instance = InstanceConfig::create_preset_gaming_portrait("BridgedTest");
        instance.backend = BackendKind::AndroidSdk;
        instance.network_mode = NetworkMode::BridgedTap {
            interface_name: "TAP-Windows Adapter V9".to_string(),
            mac_address: Some("02:11:22:33:44:55".to_string()),
        };
        instance.vsync = false;
        instance.fps_cap = FpsCap::Fps120;
        instance.cold_boot = true;

        let sdk_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        if cfg!(windows) {
            assert!(!sdk_plan.args.contains(&"-wifi-tap".to_string()));
            assert!(sdk_plan.args.windows(2).any(|w| w == ["-netspeed", "full"]));
            assert!(sdk_plan.args.contains(&"-netfast".to_string()));
            assert!(sdk_plan
                .args
                .windows(2)
                .any(|w| w == ["-netsim-args", "--no-test-beacons"]));
        } else {
            assert!(sdk_plan
                .args
                .windows(2)
                .any(|w| w == ["-wifi-tap", "TAP-Windows Adapter V9"]));
            assert!(sdk_plan
                .args
                .windows(2)
                .any(|w| w == ["-wifi-mac-address", "02:11:22:33:44:55"]));
            assert!(!sdk_plan.args.contains(&"-netspeed".to_string()));
        }
        assert!(sdk_plan
            .args
            .windows(2)
            .any(|w| w == ["-vsync-rate", "120"]));
        assert!(sdk_plan.args.contains(&"-no-snapshot-load".to_string()));
        assert!(sdk_plan.args.contains(&"-no-snapshot-save".to_string()));

        // -vsync-rate matches fps_cap; Unlimited + vsync=true matches host refresh (60 Hz).
        instance.vsync = true;
        instance.cold_boot = false;
        let capped_plan =
            build_android_sdk_plan_with_host_hz(&instance, &mock_discovery(), 60).unwrap();
        assert!(capped_plan
            .args
            .windows(2)
            .any(|w| w == ["-vsync-rate", "120"]));
        assert!(!capped_plan.args.contains(&"-no-snapshot-load".to_string()));
        assert!(!capped_plan.args.contains(&"-no-snapshot-save".to_string()));

        instance.fps_cap = FpsCap::Unlimited;
        let unlimited_vsync_plan =
            build_android_sdk_plan_with_host_hz(&instance, &mock_discovery(), 60).unwrap();
        assert!(unlimited_vsync_plan
            .args
            .windows(2)
            .any(|w| w == ["-vsync-rate", "60"]));

        instance.vsync = false;
        let unlimited_uncapped_plan =
            build_android_sdk_plan_with_host_hz(&instance, &mock_discovery(), 60).unwrap();
        assert!(unlimited_uncapped_plan
            .args
            .windows(2)
            .any(|w| w == ["-vsync-rate", "120"]));

        // QEMU WHPX BridgedTap & writeback/threads drive flags.
        instance.backend = BackendKind::QemuWhpx;
        instance.avd_or_image_path = Some(r"D:\VMs\android-14.qcow2".to_string());
        let qemu_plan = build_launch_plan(&instance, &mock_discovery()).unwrap();
        assert!(qemu_plan.args.windows(2).any(|w| {
            w == [
                "-netdev",
                "tap,id=net0,ifname=TAP-Windows Adapter V9,script=no,downscript=no",
            ]
        }));
        assert!(qemu_plan
            .args
            .iter()
            .any(|a| a.ends_with(",if=none,id=disk0,format=qcow2,cache=writeback,aio=threads,discard=unmap,detect-zeroes=unmap")));
    }
}
