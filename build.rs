//! Picks the branding folder (`branding/<TXYNE_BRAND>`, default `default`) and copies it into OUT_DIR.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=TXYNE_BRAND");
    println!("cargo:rerun-if-changed=branding");
    // The commit this build comes from, written to the log at startup.
    println!("cargo:rerun-if-changed=.git/HEAD");
    let commit = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "no git".into());
    println!("cargo:rustc-env=TXYNE_COMMIT={commit}");
    let brand = env::var("TXYNE_BRAND").unwrap_or_else(|_| "default".into());
    let src = PathBuf::from("branding").join(&brand);
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    for f in ["brand.toml", "logo.png"] {
        let from = src.join(f);
        if !from.exists() {
            panic!("branding file missing: {}", from.display());
        }
        fs::copy(&from, out.join(f)).unwrap();
    }
    // The app icon (window title bar, taskbar, tray) is always the Txyne "T", whatever the branding.
    fs::copy("branding/default/logo.png", out.join("app_icon.png")).unwrap();
}
