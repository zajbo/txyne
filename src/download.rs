//! Blocking HTTP download with progress, resume (.part) and cancellation.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
    pub finished: AtomicBool,
    pub label: Mutex<String>,
    pub error: Mutex<Option<String>>,
}

impl Progress {
    pub fn new(label: &str) -> Arc<Self> {
        let p = Self::default();
        *p.label.lock().unwrap() = label.to_string();
        Arc::new(p)
    }
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 {
            0.0
        } else {
            self.done.load(Ordering::Relaxed) as f32 / t as f32
        }
    }
    pub fn set_label(&self, s: &str) {
        *self.label.lock().unwrap() = s.to_string();
    }
    pub fn label(&self) -> String {
        self.label.lock().unwrap().clone()
    }
    pub fn fail(&self, e: impl ToString) {
        *self.error.lock().unwrap() = Some(e.to_string());
        self.finished.store(true, Ordering::Relaxed);
    }
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .user_agent("Txyne/0.1")
        .build()
        .into()
}

/// Download `url` into `dest`. Resumes from `dest.part` if it exists.
/// `base` / `grand_total` allow one Progress to span multiple files.
pub fn download(url: &str, dest: &Path, p: &Progress, base: u64) -> anyhow::Result<()> {
    if dest.exists() {
        return Ok(());
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let agent = agent();
    let mut req = agent.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut resp = req.call()?;
    let status = resp.status().as_u16();
    let resumed = status == 206;
    let len: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let start = if resumed { have } else { 0 };
    if p.total.load(Ordering::Relaxed) == 0 && len > 0 {
        p.total.store(start + len, Ordering::Relaxed);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(&part)?;
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = start;
    p.done.store(base + got, Ordering::Relaxed);
    loop {
        if p.cancel.load(Ordering::Relaxed) {
            anyhow::bail!("cancelled");
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        got += n as u64;
        p.done.store(base + got, Ordering::Relaxed);
    }
    file.flush()?;
    drop(file);
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// Content length via HEAD (follows redirects). 0 if unknown.
pub fn head_size(url: &str) -> u64 {
    agent()
        .head(url)
        .call()
        .ok()
        .and_then(|r| {
            r.headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

pub fn extract_zip(zip_path: &Path, dest: &Path, strip_to: Option<&str>) -> anyhow::Result<()> {
    let f = std::fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(name) = e.enclosed_name() else {
            continue;
        };
        // Optionally keep only files whose name ends with `strip_to` (flatten).
        let out = match strip_to {
            Some(want) => {
                let fname = name.file_name().map(|s| s.to_string_lossy().to_string());
                if fname.as_deref() != Some(want) {
                    continue;
                }
                dest.join(want)
            }
            None => dest.join(name),
        };
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut o = std::fs::File::create(&out)?;
        std::io::copy(&mut e, &mut o)?;
    }
    Ok(())
}

pub fn human_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} kB", b / 1e3)
    }
}
