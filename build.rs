use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/pillmon.rc");
    println!("cargo:rerun-if-changed=assets/pillmon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_env == "gnu" {
        let obj_path = out_dir.join("pillmon_res.o");
        let target_flag = match target_arch.as_str() {
            "x86_64" => "--target=pe-x86-64",
            "x86" => "--target=pe-i386",
            _ => "",
        };

        let mut compiled = false;
        for tool in ["windres", "x86_64-w64-mingw32-windres"] {
            let mut cmd = Command::new(tool);
            if !target_flag.is_empty() {
                cmd.arg(target_flag);
            }
            cmd.args([
                "-I",
                "assets",
                "-i",
                "assets/pillmon.rc",
                "-O",
                "coff",
                "-o",
            ])
            .arg(&obj_path);
            if let Ok(status) = cmd.status() {
                if status.success() {
                    compiled = true;
                    break;
                }
            }
        }
        if !compiled {
            panic!("failed to compile assets/pillmon.rc with windres");
        }
        println!("cargo:rustc-link-arg={}", obj_path.display());
    } else if target_env == "msvc" {
        let res_path = out_dir.join("pillmon_res.res");
        let status = Command::new("rc.exe")
            .args(["/nologo", "/I", "assets", "/fo"])
            .arg(&res_path)
            .arg("assets/pillmon.rc")
            .status()
            .expect("failed to execute rc.exe");
        if !status.success() {
            panic!("rc.exe failed to compile assets/pillmon.rc");
        }
        println!("cargo:rustc-link-arg={}", res_path.display());
    }
}
