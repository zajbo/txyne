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

// ---------------------------------------------------------------- online suggestions

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub repo: String,
    pub params_b: f64,
    pub size_gb: f64,
    pub active_gb: f64,
    pub downloads: u64,
    pub likes: u64,
}

/// MoE active parameters from the name, e.g. "35B-A3B" → 3.0.
fn active_params_b(name: &str) -> Option<f64> {
    let l = name.to_lowercase();
    let i = l.find("-a")?;
    let rest = &l[i + 2..];
    let end = rest.find('b')?;
    rest[..end].parse::<f64>().ok().filter(|v| *v > 0.0)
}

/// Asks the Hugging Face API for popular GGUF translation models and keeps the 3 best
/// model families that fit this machine (RAM and an estimated speed of at least 5 tk/s).
pub fn search_online(hw: &crate::hw::HwInfo) -> anyhow::Result<Vec<Suggestion>> {
    let mut cands: Vec<(String, f64, u64, u64)> = Vec::new(); // repo, params(B), downloads, likes
    for q in ["translat", "hy-mt", "madlad", "tower"] {
        let url = format!(
            "https://huggingface.co/api/models?search={q}&filter=gguf&sort=downloads&direction=-1&limit=40\
             &expand[]=downloads&expand[]=likes&expand[]=gguf"
        );
        let Ok(mut resp) = download::agent().get(&url).call() else { continue };
        let Ok(v) = resp.body_mut().read_json::<serde_json::Value>() else { continue };
        for m in v.as_array().cloned().unwrap_or_default() {
            let id = m["id"].as_str().unwrap_or_default().to_string();
            let l = id.to_lowercase();
            if ["uncensored", "heretic", "abliterat", "-to-english", "mtp", "psy", "coder"]
                .iter()
                .any(|b| l.contains(b))
                || !(l.contains("translat") || l.contains("-mt") || l.contains("madlad") || l.contains("tower"))
            {
                continue;
            }
            if m["gguf"]["architecture"].as_str() == Some("clip") {
                continue;
            }
            let Some(total) = m["gguf"]["total"].as_u64() else { continue };
            cands.push((id, total as f64 / 1e9, m["downloads"].as_u64().unwrap_or(0), m["likes"].as_u64().unwrap_or(0)));
        }
    }
    // Group by model family (name without versions/sizes), so we do not suggest 3 versions of one model.
    fn family(id: &str) -> String {
        let name = id.rsplit('/').next().unwrap_or(id).to_lowercase();
        name.split(['-', '_'])
            .filter(|t| !t.is_empty() && !t.chars().any(|c| c.is_ascii_digit()))
            .filter(|t| !["gguf", "it", "instruct", "preview", "i1"].contains(t))
            .collect::<Vec<_>>()
            .join("-")
    }
    let mut fams: std::collections::HashMap<String, Vec<(String, f64, u64, u64)>> = Default::default();
    for c in cands {
        fams.entry(family(&c.0)).or_default().push(c);
    }
    let mut picked: Vec<Suggestion> = Vec::new();
    for (_, mut v) in fams {
        // Biggest model that still runs comfortably (>= 5 tk/s), then most downloaded.
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)));
        for (repo, params_b, downloads, likes) in v {
            let est = params_b * 0.62; // Q4_K_M ≈ 4.9 bit/weight
            let act = active_params_b(&repo).map(|a| a * 0.62).unwrap_or(est);
            if !hw.fits(est) || hw.estimate_tps(act) < 5.0 {
                continue;
            }
            // Confirm a Q4_K_M file really exists and use its real size.
            let Ok(files) = hf_resolve(&repo, "Q4_K_M") else { continue };
            let size_gb = files.iter().map(|f| f.1).sum::<u64>() as f64 / 1e9;
            if size_gb <= 0.0 || !hw.fits(size_gb) {
                continue;
            }
            picked.push(Suggestion { repo, params_b, size_gb, active_gb: act * size_gb / est, downloads, likes });
            break;
        }
    }
    picked.sort_by(|a, b| b.downloads.cmp(&a.downloads));
    picked.truncate(3);
    Ok(picked)
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "needs network"]
    fn search_live() {
        let hw = crate::hw::HwInfo { ram_total_gb: 64.0, bandwidth_gbs: 22.0, ..Default::default() };
        let r = super::search_online(&hw).unwrap();
        for s in &r {
            println!("{s:?} tps={:.1}", hw.estimate_tps(s.active_gb));
        }
        assert!(!r.is_empty());
    }
}
