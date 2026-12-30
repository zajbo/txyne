//! The all-in-one build. Support files sit in a `txyne-bundle` folder next to `txyne.exe`:
//! `engine/<cpu|vulkan>/` (llama.cpp), `voice/` (ONNX Runtime and the default speech model),
//! `babeldoc/` (embeddable Python with BabelDOC) and `babeldoc-assets/` (BabelDOC offline assets).
//! The installers copy these into Txyne's data folder instead of downloading them. Without the
//! folder, nothing changes. The folder is made by `scripts/make-bundle.ps1`.
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "txyne-bundle";

/// The bundle folder next to the running exe, when there is one.
pub fn dir() -> Option<PathBuf> {
    let d = std::env::current_exe().ok()?.parent()?.join(FOLDER);
    d.is_dir().then_some(d)
}

/// Copies the folder tree `from` to `to`, replacing `to`.
pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_dir_all(to);
    copy_into(from, to)
}

fn copy_into(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let src = e.path();
        let dst = to.join(e.file_name());
        if src.is_dir() {
            copy_into(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}
