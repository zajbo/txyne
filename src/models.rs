//! Curated GGUF catalog, Hugging Face lookup and local model management.

use crate::config::models_dir;
use crate::download::{self, Progress};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Clone)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub repo: &'static str,
    /// Substring that selects the file in the repo (quantisation).
    pub pattern: &'static str,
    /// Approximate file size, GB.
    pub size_gb: f64,
    /// GB read per generated token (≈ size for dense, active experts for MoE).
    pub active_gb: f64,
    pub note: &'static str,
}

/// Ordered from smallest to highest quality.
pub const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        name: "Qwen3 4B Instruct 2507",
        repo: "unsloth/Qwen3-4B-Instruct-2507-GGUF",
        pattern: "Q4_K_M",
        size_gb: 2.5,
        active_gb: 2.5,
        note: "Small and fast, 100+ languages",
    },
    CatalogEntry {
        name: "Gemma 3 4B Instruct",
        repo: "unsloth/gemma-3-4b-it-GGUF",
        pattern: "Q4_K_M",
        size_gb: 2.5,
        active_gb: 2.5,
        note: "Small, strong in European languages",
    },
    CatalogEntry {
        name: "Gemma 3 12B Instruct",
        repo: "unsloth/gemma-3-12b-it-GGUF",
        pattern: "Q4_K_M",
        size_gb: 7.3,
        active_gb: 7.3,
        note: "Very good CZ/SK/DE quality, medium speed",
    },
    CatalogEntry {
        name: "Qwen3 30B-A3B Instruct 2507 (MoE)",
        repo: "unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF",
        pattern: "Q4_K_M",
        size_gb: 18.6,
        active_gb: 2.0,
        note: "Big-model quality at small-model speed on CPU (needs RAM)",
    },
    CatalogEntry {
        name: "Gemma 3 27B Instruct",
        repo: "unsloth/gemma-3-27b-it-GGUF",
        pattern: "Q4_K_M",
        size_gb: 16.5,
        active_gb: 16.5,
        note: "Top quality, slow on CPU",
    },
];

/// Files in a HF repo matching `pattern` (*.gguf, no mmproj). Returns (path, size).
pub fn hf_resolve(repo: &str, pattern: &str) -> anyhow::Result<Vec<(String, u64)>> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let mut resp = download::agent().get(&url).call()?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let mut files: Vec<(String, u64)> = v
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("unexpected HF response"))?
        .iter()
        .filter_map(|f| {
            let p = f["path"].as_str()?;
            let size = f["lfs"]["size"].as_u64().or(f["size"].as_u64()).unwrap_or(0);
            Some((p.to_string(), size))
        })
        .filter(|(p, _)| {
            let l = p.to_lowercase();
            l.ends_with(".gguf") && !l.contains("mmproj") && p.contains(pattern)
        })
        .collect();
    if files.is_empty() {
        anyhow::bail!("no .gguf matching '{pattern}' in {repo}");
    }
    files.sort();
    // If several different quant files match (not shards), keep the first only.
    let is_sharded = files.iter().all(|(p, _)| p.contains("-of-"));
    if !is_sharded {
        files.truncate(1);
    }
    Ok(files)
}

/// Download a model (all shards). Runs on a worker thread.
pub fn download_model(repo: String, pattern: String, p: Arc<Progress>) {
    let r = (|| -> anyhow::Result<()> {
        p.set_label(&format!("Resolving {repo}…"));
        let files = hf_resolve(&repo, &pattern)?;
        let total: u64 = files.iter().map(|f| f.1).sum();
        p.total.store(total, Ordering::Relaxed);
        let mut base = 0;
        for (path, size) in &files {
            let fname = path.rsplit('/').next().unwrap_or(path);
            p.set_label(&format!("Downloading {fname}"));
            let url = format!("https://huggingface.co/{repo}/resolve/main/{path}");
            download::download(&url, &models_dir().join(fname), &p, base)?;
            base += size;
        }
        Ok(())
    })();
    match r {
        Ok(()) => {
            p.set_label("Done");
            p.finished.store(true, Ordering::Relaxed);
        }
        Err(e) => p.fail(e),
    }
}

pub struct LocalModel {
    pub file: String,
    #[allow(dead_code)]
    pub path: PathBuf,
    pub size: u64,
}

/// Downloaded models. For sharded models only the first shard is listed (size = all shards).
pub fn local_models() -> Vec<LocalModel> {
    let mut out: Vec<LocalModel> = Vec::new();
    let Ok(rd) = std::fs::read_dir(models_dir()) else { return out };
    let mut all: Vec<(String, PathBuf, u64)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.to_lowercase()
                .ends_with(".gguf")
                .then(|| (name, e.path(), e.metadata().map(|m| m.len()).unwrap_or(0)))
        })
        .collect();
    all.sort();
    for (name, path, size) in &all {
        if let Some(prefix) = shard_prefix(name) {
            if !name.contains("-00001-of-") {
                continue;
            }
            let total = all.iter().filter(|a| shard_prefix(&a.0) == Some(prefix)).map(|a| a.2).sum();
            out.push(LocalModel { file: name.clone(), path: path.clone(), size: total });
        } else {
            out.push(LocalModel { file: name.clone(), path: path.clone(), size: *size });
        }
    }
    out
}

fn shard_prefix(name: &str) -> Option<&str> {
    let i = name.find("-of-")?;
    let j = name[..i].rfind('-')?;
    Some(&name[..j])
}

pub fn delete_model(file: &str) {
    let dir = models_dir();
    match shard_prefix(file) {
        Some(prefix) => {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if shard_prefix(&n) == Some(prefix) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        None => {
            let _ = std::fs::remove_file(dir.join(file));
        }
    }
}

pub fn is_downloaded(entry_repo: &str, pattern: &str) -> Option<String> {
    let stem = entry_repo.rsplit('/').next()?.trim_end_matches("-GGUF").to_lowercase();
    local_models()
        .into_iter()
        .find(|m| {
            let f = m.file.to_lowercase();
            f.starts_with(&stem) && m.file.contains(pattern)
        })
        .map(|m| m.file)
}
