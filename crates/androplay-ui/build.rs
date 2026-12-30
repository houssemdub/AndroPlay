use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("..\\..\\assets\\androplay.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || !ico_path.exists() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("androplay.rc");
    let res_path = out_dir.join("androplay.res");

    let canonical = ico_path.canonicalize().unwrap_or(ico_path);
    let ico_clean = canonical.to_string_lossy();
    let ico_no_unc = ico_clean.strip_prefix("\\\\?\\").unwrap_or(&ico_clean);
    let ico_escaped = ico_no_unc.replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{ico_escaped}\"\n");
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let rc_tool = find_rc_tool();

    let Some(tool) = rc_tool else {
        println!("cargo:warning=No resource compiler (llvm-rc/rc.exe) found; skipping exe icon.");
        return;
    };

    let status = Command::new(tool)
        .args([
            "/fo",
            &res_path.to_string_lossy(),
            &rc_path.to_string_lossy(),
        ])
        .status();

    if matches!(status, Ok(s) if s.success()) && res_path.exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}

fn find_rc_tool() -> Option<String> {
    let mut candidates: Vec<String> = vec![
        "rc.exe".to_string(),
        "llvm-rc.exe".to_string(),
        "C:\\Program Files\\LLVM\\bin\\llvm-rc.exe".to_string(),
    ];

    let kits_bin = PathBuf::from("C:\\Program Files (x86)\\Windows Kits\\10\\bin");
    if let Ok(entries) = fs::read_dir(&kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for ver in versions {
            let x64_rc = ver.join("x64").join("rc.exe");
            if x64_rc.exists() {
                candidates.push(x64_rc.to_string_lossy().into_owned());
            }
        }
    }

    candidates.into_iter().find(|cand| {
        Command::new(cand)
            .arg("/?")
            .output()
            .map(|_| true)
            .unwrap_or(false)
    })
}
