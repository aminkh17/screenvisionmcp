use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir.join("../../assets/eagleeye.ico");
    println!("cargo:rerun-if-changed={}", icon_path.display());

    if !icon_path.exists() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("eagleeye.rc");
    let escaped = icon_path
        .canonicalize()
        .unwrap_or(icon_path)
        .to_string_lossy()
        .replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{escaped}\"\n");
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_env == "gnu" {
        let windres = match target_arch.as_str() {
            "x86_64" => "x86_64-w64-mingw32-windres",
            "aarch64" => "aarch64-w64-mingw32-windres",
            _ => "windres",
        };
        let obj_path = out_dir.join("eagleeye_res.o");
        let status = Command::new(windres)
            .args([
                "-i",
                rc_path.to_str().unwrap(),
                "-o",
                obj_path.to_str().unwrap(),
                "-O",
                "coff",
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", obj_path.display());
            }
        }
    } else if target_env == "msvc" {
        let res_path = out_dir.join("eagleeye.res");
        let status = Command::new("rc.exe")
            .args([
                "/nologo",
                "/fo",
                res_path.to_str().unwrap(),
                rc_path.to_str().unwrap(),
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_path.display());
            }
        }
    }
}
