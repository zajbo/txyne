//! Picks the branding folder (`branding/<TXYNE_BRAND>`, default `default`) and copies it into OUT_DIR.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=TXYNE_BRAND");
    println!("cargo:rerun-if-changed=branding");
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
