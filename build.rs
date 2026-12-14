use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_os == "macos" {
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=IOKit");
        if target_arch == "aarch64" {
            println!("cargo:rustc-link-lib=dylib=IOReport");
        }
    }

    // FreeBSD/NetBSD/OpenBSD use pure libc sysctl/ioctl — no libkvm/libdevstat needed.

    // Record rustc version and git commit for --version output.
    let rustc_ver = Command::new(env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "rustc".into());
    println!("cargo:rustc-env=ETOP_RUSTC_VERSION={rustc_ver}");

    let git_rev = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=ETOP_GIT_COMMIT={git_rev}");

    // Generate compile-time table of all bundled themes from themes/*.theme.
    println!("cargo:rerun-if-changed=themes");
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let dest_path = Path::new(&out_dir).join("bundled_themes.rs");

    let mut entries: Vec<(String, String)> = Vec::new();
    if let Ok(read_dir) = fs::read_dir("themes") {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("theme")
                && let Some(fname) = path.file_name().and_then(|n| n.to_str())
                && let Ok(abs) = fs::canonicalize(&path)
            {
                println!("cargo:rerun-if-changed={}", path.display());
                entries.push((fname.to_string(), abs.to_string_lossy().into_owned()));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::from("pub static BUNDLED_THEMES: &[(&str, &str)] = &[\n");
    for (fname, abs) in &entries {
        code.push_str(&format!("    ({fname:?}, include_str!({abs:?})),\n"));
    }
    code.push_str("];\n");
    fs::write(&dest_path, code).expect("failed to write bundled_themes.rs");
}
