//! Hugging Face lookup and local model management.

use crate::config::models_dir;
use crate::download::{self, Progress};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Quantizations tried, in order, when the user gives no explicit one.
const QUANT_PREFERENCE: &[&str] = &["Q4_K_M", "Q4_K_S", "Q4_0", "Q5_K_M", "Q6_K", "Q8_0"];

/// What the user pasted into the "Hugging Face model" box → (repo, file pattern).
/// Accepts `owner/Model-GGUF`, `owner/Model-GGUF:Q8_0`, `hf.co/owner/Model-GGUF`,
/// a huggingface.co URL, or a link to one .gguf file. Empty pattern = pick the quantization automatically.
pub fn parse_hf_input(input: &str) -> Option<(String, String)> {
    let s = input.trim().trim_start_matches("https://").trim_start_matches("http://");
    let s = s
        .strip_prefix("huggingface.co/")
        .or_else(|| s.strip_prefix("hf.co/"))
        .unwrap_or(s)
        .trim_end_matches('/');
    let (s, mut pattern) = match s.split_once(':') {
        Some((a, b)) => (a, b.trim().to_string()),
        None => (s, String::new()),
    };
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let repo = format!("{}/{}", parts[0], parts[1]);
    // .../blob/main/file.gguf or .../resolve/main/file.gguf → that exact file
    if let Some(file) = parts.last().filter(|f| f.to_lowercase().ends_with(".gguf")) {
        pattern = file.split('?').next().unwrap_or(file).to_string();
    }
    Some((repo, pattern))
}

/// Files in a HF repo matching `pattern` (*.gguf, no mmproj). Returns (path, size).
/// An empty pattern picks the first available quantization of `QUANT_PREFERENCE`.
pub fn hf_resolve(repo: &str, pattern: &str) -> anyhow::Result<Vec<(String, u64)>> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let mut resp = download::agent()
        .get(&url)
        .call()
        .map_err(|e| anyhow::anyhow!("{repo} not found on Hugging Face ({e})"))?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let mut ggufs: Vec<(String, u64)> = v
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
            l.ends_with(".gguf") && !l.contains("mmproj")
        })
        .collect();
    if ggufs.is_empty() {
        anyhow::bail!("{repo} contains no .gguf files – pick a GGUF repo (usually named …-GGUF)");
    }
    ggufs.sort();
    let matches = |pat: &str| -> Vec<(String, u64)> {
        let pat = pat.to_lowercase();
        ggufs.iter().filter(|(p, _)| p.to_lowercase().contains(&pat)).cloned().collect()
    };
    let mut files = if pattern.is_empty() {
        QUANT_PREFERENCE
            .iter()
            .map(|q| matches(q))
            .find(|f| !f.is_empty())
            .unwrap_or_else(|| ggufs.clone())
    } else {
        matches(pattern)
    };
    if files.is_empty() {
        anyhow::bail!("no .gguf matching '{pattern}' in {repo}");
    }
    // Keep one model: the first file, plus its other shards if it is split.
    let first = files[0].0.rsplit('/').next().unwrap_or(&files[0].0).to_string();
    match shard_prefix(&first) {
        Some(prefix) => {
            let prefix = prefix.to_string();
            files.retain(|(p, _)| shard_prefix(p.rsplit('/').next().unwrap_or(p)) == Some(prefix.as_str()));
        }
        None => files.truncate(1),
    }
    Ok(files)
}

/// The repo's `mmproj-*.gguf` that goes with `model_file`, if the repo has one.
fn hf_mmproj(repo: &str, model_file: &str) -> anyhow::Result<Option<(String, u64)>> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main?recursive=true");
    let mut resp = download::agent().get(&url).call().map_err(|e| anyhow::anyhow!("{e}"))?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    let want = name_tokens(model_file);
    let mut best: Option<(usize, String, u64)> = None;
    for f in v.as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let Some(p) = f["path"].as_str() else { continue };
        let name = p.rsplit('/').next().unwrap_or(p);
        if !is_mmproj(name) {
            continue;
        }
        let size = f["lfs"]["size"].as_u64().or(f["size"].as_u64()).unwrap_or(0);
        let score = name_tokens(name).intersection(&want).count();
        if score >= 2 && best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, p.to_string(), size));
        }
    }
    Ok(best.map(|(_, p, s)| (p, s)))
}

/// Download a model (all shards) and its vision projector when the repo has one. Runs on a worker thread.
pub fn download_model(repo: String, pattern: String, p: Arc<Progress>) {
    let r = (|| -> anyhow::Result<()> {
        p.set_label(&format!("Resolving {repo}…"));
        let mut files = hf_resolve(&repo, &pattern)?;
        let main_name = files.first().map(|f| f.0.rsplit('/').next().unwrap_or(&f.0).to_string());
        if let Some(first) = files.first() {
            let main = first.0.rsplit('/').next().unwrap_or(&first.0).to_string();
            match hf_mmproj(&repo, &main) {
                Ok(Some(mm)) => files.push(mm),
                Ok(None) => {}
                Err(e) => log::info!("vision projector lookup for {repo} failed: {e}"),
            }
        }
        let total: u64 = files.iter().map(|f| f.1).sum();
        p.total.store(total, Ordering::Relaxed);
        let mut base = 0;
        for (path, size) in &files {
            let fname = path.rsplit('/').next().unwrap_or(path);
            // A finished file is never downloaded twice; a partial one is kept as .part until complete.
            let dest = models_dir().join(fname);
            if dest.exists() {
                p.set_label(&format!("{fname} is already here"));
                base += size;
                continue;
            }
            p.set_label(&format!("Downloading {fname}"));
            let url = format!("https://huggingface.co/{repo}/resolve/main/{path}");
            download::download(&url, &dest, &p, base)?;
            base += size;
        }
        // Remember where the model came from, so its vision projector can be fetched later.
        if let Some(main) = main_name {
            let _ = std::fs::write(models_dir().join(format!("{main}.repo")), repo.as_bytes());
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

/// Vision projector files (`mmproj-*.gguf`). They belong to a vision model, so they are not listed as models.
fn is_mmproj(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".gguf") && l.contains("mmproj")
}

/// Name parts that say how a file was packed, not which model it is.
fn name_tokens(name: &str) -> std::collections::HashSet<String> {
    let stem = name.to_lowercase();
    let stem = stem.trim_end_matches(".gguf");
    stem.split(['-', '_', '.', ' '])
        .filter(|t| {
            !t.is_empty()
                && *t != "mmproj"
                && *t != "f16"
                && *t != "f32"
                && *t != "bf16"
                && *t != "gguf"
                && !(t.starts_with('q') && t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
                && !t.starts_with("iq")
        })
        .map(String::from)
        .collect()
}

/// The Hugging Face repository a downloaded model came from (recorded at download time).
pub fn repo_of(model_file: &str) -> Option<String> {
    std::fs::read_to_string(models_dir().join(format!("{model_file}.repo")))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The folder for downloaded models (for messages).
pub fn models_dir_path() -> PathBuf {
    models_dir()
}

/// The vision projector that belongs to `model_file`: the downloaded `mmproj-*.gguf` sharing the most
/// name parts with it (at least two, so that e.g. a 3B projector is not used for a 7B model).
pub fn mmproj_for(model_file: &str) -> Option<String> {
    let names: Vec<String> = std::fs::read_dir(models_dir())
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    best_projector(model_file, names.iter().map(String::as_str)).map(String::from)
}

/// Pure part of `mmproj_for`: the projector name among `names` that best matches `model_file`.
fn best_projector<'a>(model_file: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let want = name_tokens(model_file);
    let mut best: Option<(usize, &str)> = None;
    for name in names {
        if !is_mmproj(name) {
            continue;
        }
        let score = name_tokens(name).intersection(&want).count();
        if score >= 2 && best.is_none_or(|(s, _)| score > s) {
            best = Some((score, name));
        }
    }
    best.map(|(_, n)| n)
}

#[cfg(test)]
mod projector_tests {
    use super::best_projector;

    #[test]
    fn projector_matches_its_own_model_size() {
        let files = ["mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf", "mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf"];
        let pick = |m: &str| best_projector(m, files.iter().copied());
        assert_eq!(pick("Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf"), Some("mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf"));
        assert_eq!(pick("Qwen2.5-VL-3B-Instruct-Q8_0.gguf"), Some("mmproj-Qwen2.5-VL-3B-Instruct-f16.gguf"));
    }

    #[test]
    fn text_only_model_and_no_projector_give_none() {
        let files = ["mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf", "Hy-MT3-7B-Q4_K_M.gguf"];
        assert_eq!(best_projector("Hy-MT3-7B-Q4_K_M.gguf", files.iter().copied()), None);
        assert_eq!(best_projector("Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf", ["Hy-MT3-7B-Q4_K_M.gguf"].into_iter()), None);
    }
}

/// Downloaded models. For sharded models only the first shard is listed (size = all shards).
pub fn local_models() -> Vec<LocalModel> {
    let mut out: Vec<LocalModel> = Vec::new();
    let Ok(rd) = std::fs::read_dir(models_dir()) else { return out };
    let mut all: Vec<(String, PathBuf, u64)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (name.to_lowercase().ends_with(".gguf") && !is_mmproj(&name))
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
    fn parse_input() {
        use super::parse_hf_input as p;
        assert_eq!(p("tencent/Hy-MT3-7B-GGUF"), Some(("tencent/Hy-MT3-7B-GGUF".into(), "".into())));
        assert_eq!(p(" tencent/Hy-MT3-7B-GGUF:Q8_0 "), Some(("tencent/Hy-MT3-7B-GGUF".into(), "Q8_0".into())));
        assert_eq!(p("https://huggingface.co/tencent/Hy-MT3-7B-GGUF/"), Some(("tencent/Hy-MT3-7B-GGUF".into(), "".into())));
        assert_eq!(p("hf.co/a/b-GGUF:Q4_K_M"), Some(("a/b-GGUF".into(), "Q4_K_M".into())));
        assert_eq!(
            p("https://huggingface.co/a/b-GGUF/blob/main/b-Q5_K_M.gguf"),
            Some(("a/b-GGUF".into(), "b-Q5_K_M.gguf".into()))
        );
        assert_eq!(p("nonsense"), None);
    }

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

// ---------------------------------------------------------------- GGUF header

/// Trained context length of a GGUF model (`<arch>.context_length` in the header).
/// Reads only the metadata at the start of the file; None if the file is not GGUF or has no such key.
pub fn gguf_context_length(path: &std::path::Path) -> Option<u32> {
    use std::io::{BufReader, Read};
    let mut r = BufReader::new(std::fs::File::open(path).ok()?);
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic).ok()?;
    if &magic != b"GGUF" {
        return None;
    }
    read_u32(&mut r)?; // version
    read_u64(&mut r)?; // tensor count
    let kv_count = read_u64(&mut r)?;
    for _ in 0..kv_count {
        let key = read_string(&mut r)?;
        let ty = read_u32(&mut r)?;
        if key.ends_with(".context_length") {
            match ty {
                4 | 5 => return Some(read_u32(&mut r)?),
                10 | 11 => return Some(read_u64(&mut r)?.min(u32::MAX as u64) as u32),
                _ => {}
            }
        }
        skip_value(&mut r, ty)?;
    }
    None
}

fn read_u32<R: std::io::Read>(r: &mut R) -> Option<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

fn read_u64<R: std::io::Read>(r: &mut R) -> Option<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).ok()?;
    Some(u64::from_le_bytes(b))
}

fn read_string<R: std::io::Read>(r: &mut R) -> Option<String> {
    let n = read_u64(r)?;
    if n > 1 << 20 {
        return None;
    }
    let mut v = vec![0u8; n as usize];
    r.read_exact(&mut v).ok()?;
    String::from_utf8(v).ok()
}

/// Skips one metadata value of GGUF type `ty`.
fn skip_value<R: std::io::Read + std::io::Seek>(r: &mut R, ty: u32) -> Option<()> {
    use std::io::SeekFrom;
    let fixed = |n: i64, r: &mut R| r.seek(SeekFrom::Current(n)).ok().map(|_| ());
    match ty {
        0 | 1 | 7 => fixed(1, r),
        2 | 3 => fixed(2, r),
        4..=6 => fixed(4, r),
        10..=12 => fixed(8, r),
        8 => read_string(r).map(|_| ()),
        9 => {
            let elem = read_u32(r)?;
            let n = read_u64(r)?;
            match elem {
                0 | 1 | 7 => fixed(n as i64, r),
                2 | 3 => fixed(2 * n as i64, r),
                4..=6 => fixed(4 * n as i64, r),
                10..=12 => fixed(8 * n as i64, r),
                _ => (0..n).try_for_each(|_| skip_value(r, elem)),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod gguf_tests {
    use super::gguf_context_length;

    fn s(v: &mut Vec<u8>, t: &str) {
        v.extend((t.len() as u64).to_le_bytes());
        v.extend(t.as_bytes());
    }

    #[test]
    fn reads_context_length_past_arrays() {
        let mut b = b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes()); // version
        b.extend(0u64.to_le_bytes()); // tensors
        b.extend(4u64.to_le_bytes()); // kv count
        s(&mut b, "general.architecture");
        b.extend(8u32.to_le_bytes());
        s(&mut b, "hunyuan");
        s(&mut b, "tokenizer.ggml.tokens"); // array of strings
        b.extend(9u32.to_le_bytes());
        b.extend(8u32.to_le_bytes());
        b.extend(2u64.to_le_bytes());
        s(&mut b, "a");
        s(&mut b, "bc");
        s(&mut b, "x.scores"); // array of f32
        b.extend(9u32.to_le_bytes());
        b.extend(6u32.to_le_bytes());
        b.extend(3u64.to_le_bytes());
        b.extend([0u8; 12]);
        s(&mut b, "hunyuan.context_length");
        b.extend(4u32.to_le_bytes());
        b.extend(1_048_576u32.to_le_bytes());
        let path = std::env::temp_dir().join("txyne_gguf_test.gguf");
        std::fs::write(&path, &b).unwrap();
        assert_eq!(gguf_context_length(&path), Some(1_048_576));
        std::fs::write(&path, b"nope").unwrap();
        assert_eq!(gguf_context_length(&path), None);
        let _ = std::fs::remove_file(&path);
    }
}
