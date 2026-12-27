use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(p) = env::var("RC_EXE") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let roots = [
        env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        env::var_os("ProgramFiles").map(PathBuf::from),
    ];
    let mut candidates: Vec<PathBuf> = Vec::new();
    for root in roots.into_iter().flatten() {
        let kit = root.join("Windows Kits").join("10").join("bin");
        if let Ok(entries) = std::fs::read_dir(&kit) {
            for entry in entries.flatten() {
                let rc = entry.path().join("x64").join("rc.exe");
                if rc.exists() {
                    candidates.push(rc);
                }
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let assets = manifest_dir.join("assets");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-env-changed=RC_EXE");

    out_res(&assets);
}

fn out_res(assets: &Path) {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res = out_dir.join("app.res");
    let rc = find_rc().unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(&rc)
        .current_dir(assets)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg("app.rc")
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        }
        Ok(s) => panic!("rc.exe failed with {s}"),
        Err(e) => {
            // 没有资源编译器也允许构建，只是 exe 不带图标和清单。
            println!(
                "cargo:warning=could not run rc.exe ({e}); building without embedded resources"
            );
        }
    }
}
