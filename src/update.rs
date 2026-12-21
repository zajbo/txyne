//! Self-update and rollback from GitHub Releases (one button in About).

use crate::config::data_dir;
use crate::download::{self, Progress};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "zajbo/txyne";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub notes: String,
}

/// What the single button in About should do.
pub enum Action {
    /// A newer release exists.
    Upgrade(Release),
    /// No newer release, but a previous version is stored locally.
    Rollback(String),
    UpToDate,
}

fn parse(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split(['.', '-'])
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    parse(candidate) > parse(current)
}

pub fn latest() -> anyhow::Result<Release> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut resp = match download::agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Err(ureq::Error::StatusCode(404)) => anyhow::bail!("no version published yet"),
        r => r?,
    };
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("no release published yet"))?;
    let asset = v["assets"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|x| x["name"].as_str() == Some("txyne.exe"))
                .or_else(|| {
                    a.iter().find(|x| {
                        x["name"]
                            .as_str()
                            .map(|n| n.ends_with(".exe"))
                            .unwrap_or(false)
                    })
                })
        })
        .ok_or_else(|| anyhow::anyhow!("release {tag} has no .exe asset"))?;
    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        url: asset["browser_download_url"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        size: asset["size"].as_u64().unwrap_or(0),
        notes: v["body"].as_str().unwrap_or_default().to_string(),
    })
}

fn versions_dir() -> PathBuf {
    data_dir().join("versions")
}
fn backup_path(v: &str) -> PathBuf {
    versions_dir().join(format!("txyne-{v}.exe"))
}

/// Version stored for rollback (the one we upgraded from), if its file still exists.
pub fn previous() -> Option<String> {
    let v = std::fs::read_to_string(versions_dir().join("previous.txt"))
        .ok()?
        .trim()
        .to_string();
    (!v.is_empty() && v != VERSION && backup_path(&v).exists()).then_some(v)
}

pub fn decide(latest: Option<&Release>) -> Action {
    if let Some(r) = latest {
        if is_newer(&r.version, VERSION) {
            return Action::Upgrade(r.clone());
        }
    }
    match previous() {
        Some(v) => Action::Rollback(v),
        None => Action::UpToDate,
    }
}

/// Remove the `.old` exe left behind by the last swap.
pub fn cleanup_old() {
    if let Ok(cur) = std::env::current_exe() {
        let _ = std::fs::remove_file(cur.with_extension("old"));
    }
}

fn backup_current() -> anyhow::Result<()> {
    std::fs::create_dir_all(versions_dir())?;
    std::fs::copy(std::env::current_exe()?, backup_path(VERSION))?;
    std::fs::write(versions_dir().join("previous.txt"), VERSION)?;
    Ok(())
}

/// Replace the running exe with `new` (a running exe can be renamed on Windows) and start it.
fn swap_in(new: PathBuf) -> anyhow::Result<()> {
    let cur = std::env::current_exe()?;
    let old = cur.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&cur, &old)?;
    if let Err(e) = std::fs::rename(&new, &cur) {
        let _ = std::fs::rename(&old, &cur);
        return Err(e.into());
    }
    std::process::Command::new(&cur)
        .arg("--restarted")
        .spawn()?;
    Ok(())
}

/// Worker thread: download, back up the current version, swap, relaunch.
pub fn upgrade(r: Release, p: Arc<Progress>) {
    let res = (|| -> anyhow::Result<()> {
        let cur = std::env::current_exe()?;
        let new = cur.with_extension("new");
        p.set_label(&format!("Downloading Txyne {}…", r.version));
        p.total.store(r.size, Ordering::Relaxed);
        download::download(&r.url, &new, &p, 0)?;
        backup_current()?;
        swap_in(new)
    })();
    finish(res, &p);
}

/// Worker thread: put the stored previous version back.
pub fn rollback(prev: String, p: Arc<Progress>) {
    let res = (|| -> anyhow::Result<()> {
        let cur = std::env::current_exe()?;
        let new = cur.with_extension("new");
        p.set_label(&format!("Restoring Txyne {prev}…"));
        std::fs::copy(backup_path(&prev), &new)?;
        backup_current()?; // keeps the version we are leaving, so it can be restored again
        swap_in(new)
    })();
    finish(res, &p);
}

fn finish(r: anyhow::Result<()>, p: &Progress) {
    match r {
        Ok(()) => p.finished.store(true, Ordering::Relaxed),
        Err(e) => p.fail(e),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::is_newer("0.10.0", "0.9.9"));
        assert!(super::is_newer("v1.0.0", "0.2.0"));
        assert!(!super::is_newer("0.2.0", "0.2.0"));
    }
}
