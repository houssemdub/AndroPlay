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

    let ico_escaped = ico_path
        .canonicalize()
        .unwrap_or(ico_path)
        .to_string_lossy()
        .replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{ico_escaped}\"\n");
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let rc_tool = ["llvm-rc.exe", "C:\\Program Files\\LLVM\\bin\\llvm-rc.exe", "rc.exe"]
        .into_iter()
        .find(|cand| {
            Command::new(cand)
                .arg("/?")
                .output()
                .map(|_| true)
                .unwrap_or(false)
        });

    let Some(tool) = rc_tool else {
        println!("cargo:warning=No resource compiler (llvm-rc/rc.exe) found; skipping exe icon.");
        return;
    };

    let status = Command::new(tool)
        .args(["/fo", &res_path.to_string_lossy(), &rc_path.to_string_lossy()])
        .status();

    if matches!(status, Ok(s) if s.success()) && res_path.exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}
