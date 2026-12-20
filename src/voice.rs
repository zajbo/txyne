//! Push-to-talk voice input: cpal microphone capture + a NeMo speech model (ONNX) through
//! `transcribe-rs` – the same stack Handy uses. Default is NVIDIA Canary 1B v2 (int8), which covers
//! 25 European languages incl. CZ, SK, EN, DE and runs on CPU. The user may pick any other Canary or
//! Parakeet ONNX export from Hugging Face (Settings → Voice input).
//! ONNX Runtime is loaded dynamically from a DLL downloaded on first use.

use crate::config::voice_dir;
use crate::download::{self, Progress};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use transcribe_rs::onnx::canary::CanaryModel;
use transcribe_rs::onnx::parakeet::ParakeetModel;
use transcribe_rs::onnx::Quantization;
use transcribe_rs::{SpeechModel, TranscribeOptions};

const ORT_VERSION: &str = "1.24.2"; // matches ort 2.0.0-rc.12

/// Default speech model. The upstream repo was re-exported on 2026-12-16 (new decoder interface),
/// so we pin the older revision that transcribe-rs 0.3.x understands.
pub const DEFAULT_VOICE_MODEL: &str = "istupakov/canary-1b-v2-onnx@onnx-asr-v0.13";
/// The NeMo 128-mel preprocessor, used when a repo does not ship its own.
const NEMO128_URL: &str = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/nemo128.onnx";
/// Written into the model folder once every file is downloaded.
const COMPLETE_MARKER: &str = "txyne-complete";

/// Languages offered in the UI (Canary 1B v2 / Parakeet v3 cover all of them).
pub const VOICE_LANGS: &[&str] = &["cs", "sk", "en", "de", "pl", "fr", "es", "it", "hu", "uk", "ru", "nl", "pt"];

/// Speech model families Txyne can run (NeMo ONNX exports in the onnx-asr layout).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Arch {
    Canary,
    Parakeet,
}

/// "owner/repo", "owner/repo@revision" or a huggingface.co URL → (repo, revision).
pub fn parse_spec(spec: &str) -> Option<(String, String)> {
    let s = spec.trim().trim_start_matches("https://").trim_start_matches("http://");
    let s = s.strip_prefix("huggingface.co/").unwrap_or(s).trim_end_matches('/');
    let (path, rev) = match s.split_once('@') {
        Some((p, r)) => (p, r.to_string()),
        None => match s.split_once("/tree/") {
            Some((p, r)) => (p, r.to_string()),
            None => (s, "main".to_string()),
        },
    };
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    if owner.is_empty() || name.is_empty() || rev.is_empty() {
        return None;
    }
    Some((format!("{owner}/{name}"), rev))
}

/// Canonical form saved in the config: "owner/repo" or "owner/repo@revision".
pub fn normalize_spec(spec: &str) -> Option<String> {
    parse_spec(spec).map(|(repo, rev)| if rev == "main" { repo } else { format!("{repo}@{rev}") })
}

/// Short display name, e.g. "canary-1b-v2-onnx".
pub fn display_name(spec: &str) -> String {
    parse_spec(spec)
        .map(|(r, _)| r.rsplit('/').next().unwrap_or(&r).to_string())
        .unwrap_or_else(|| spec.to_string())
}

fn ort_dll() -> PathBuf {
    voice_dir().join(if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" })
}

fn model_dir(spec: &str) -> PathBuf {
    if spec.trim() == DEFAULT_VOICE_MODEL {
        // Folder name used before custom voice models existed – keeps old installs valid.
        return voice_dir().join("canary-1b-v2-int8");
    }
    let name: String = spec
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_' { c } else { '_' })
        .collect();
    voice_dir().join(name)
}

fn has_onnx(dir: &std::path::Path, base: &str) -> bool {
    dir.join(format!("{base}.int8.onnx")).exists() || dir.join(format!("{base}.onnx")).exists()
}

fn detect_arch(dir: &std::path::Path) -> Option<Arch> {
    if !dir.join("vocab.txt").exists() || !dir.join("nemo128.onnx").exists() || !has_onnx(dir, "encoder-model") {
        return None;
    }
    if has_onnx(dir, "decoder_joint-model") {
        Some(Arch::Parakeet)
    } else if has_onnx(dir, "decoder-model") {
        Some(Arch::Canary)
    } else {
        None
    }
}

pub fn is_installed(spec: &str) -> bool {
    let dir = model_dir(spec);
    let complete = dir.join(COMPLETE_MARKER).exists() || (spec.trim() == DEFAULT_VOICE_MODEL && detect_arch(&dir).is_some());
    ort_dll().exists() && complete
}

/// Files of `repo` at `rev`: (path, size).
fn hf_tree(repo: &str, rev: &str) -> anyhow::Result<Vec<(String, u64)>> {
    let url = format!("https://huggingface.co/api/models/{repo}/tree/{rev}?recursive=true");
    let mut resp = download::agent()
        .get(&url)
        .call()
        .map_err(|e| anyhow::anyhow!("{repo}@{rev} not found on Hugging Face ({e})"))?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    Ok(v.as_array()
        .ok_or_else(|| anyhow::anyhow!("unexpected HF response"))?
        .iter()
        .filter_map(|f| {
            let p = f["path"].as_str()?;
            let size = f["lfs"]["size"].as_u64().or(f["size"].as_u64()).unwrap_or(0);
            Some((p.to_string(), size))
        })
        .collect())
}

/// Picks the files to download: int8 weights where available, otherwise fp32 (+ external data).
fn plan_files(tree: &[(String, u64)]) -> anyhow::Result<Vec<(String, u64)>> {
    let has = |p: &str| tree.iter().any(|(f, _)| f == p);
    let decoder = if has("decoder_joint-model.int8.onnx") || has("decoder_joint-model.onnx") {
        "decoder_joint-model"
    } else if has("decoder-model.int8.onnx") || has("decoder-model.onnx") {
        "decoder-model"
    } else {
        anyhow::bail!(
            "Unsupported speech model: Txyne needs a NeMo Canary or Parakeet ONNX export \
             (files encoder-model.onnx, decoder-model.onnx or decoder_joint-model.onnx, vocab.txt), \
             e.g. istupakov/parakeet-tdt-0.6b-v3-onnx"
        );
    };
    if !has("vocab.txt") {
        anyhow::bail!("vocab.txt missing in the repo");
    }
    let mut want = vec!["vocab.txt".to_string()];
    for base in ["encoder-model", decoder] {
        let int8 = format!("{base}.int8.onnx");
        if has(&int8) {
            want.push(int8);
        } else if has(&format!("{base}.onnx")) {
            want.push(format!("{base}.onnx"));
            want.push(format!("{base}.onnx.data"));
        } else {
            anyhow::bail!("{base}.onnx missing in the repo");
        }
    }
    if has("nemo128.onnx") {
        want.push("nemo128.onnx".into());
    }
    Ok(tree.iter().filter(|(p, _)| want.contains(p)).cloned().collect())
}

/// Download ONNX Runtime DLL + the speech model `spec`. Worker thread.
pub fn install(spec: String, p: Arc<Progress>) {
    let r = (|| -> anyhow::Result<()> {
        let (repo, rev) = parse_spec(&spec).ok_or_else(|| anyhow::anyhow!("Invalid model name '{spec}' – use owner/repo"))?;
        // 1) Model file list first, so a typo fails fast.
        p.set_label(&format!("Resolving {repo}…"));
        let files = plan_files(&hf_tree(&repo, &rev)?)?;
        // 2) ONNX Runtime
        if !ort_dll().exists() {
            let name = format!("onnxruntime-win-x64-{ORT_VERSION}");
            let url = format!(
                "https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{name}.zip"
            );
            p.set_label("Downloading ONNX Runtime…");
            p.total.store(download::head_size(&url), Ordering::Relaxed);
            p.done.store(0, Ordering::Relaxed);
            let zip = voice_dir().join(format!("{name}.zip"));
            download::download(&url, &zip, &p, 0)?;
            download::extract_zip(&zip, &voice_dir(), Some("onnxruntime.dll"))?;
            let _ = std::fs::remove_file(zip);
        }
        // 3) Model files
        let dir = model_dir(&spec);
        let mut urls: Vec<(String, String, u64)> = files
            .iter()
            .map(|(f, size)| (f.clone(), format!("https://huggingface.co/{repo}/resolve/{rev}/{f}"), *size))
            .collect();
        if !urls.iter().any(|(f, _, _)| f == "nemo128.onnx") {
            urls.push(("nemo128.onnx".into(), NEMO128_URL.into(), download::head_size(NEMO128_URL)));
        }
        p.total.store(urls.iter().map(|u| u.2).sum(), Ordering::Relaxed);
        p.done.store(0, Ordering::Relaxed);
        let mut base = 0;
        for (f, url, size) in &urls {
            p.set_label(&format!("Downloading voice model: {f}"));
            download::download(url, &dir.join(f), &p, base)?;
            base += size;
        }
        std::fs::write(dir.join(COMPLETE_MARKER), &spec)?;
        Ok(())
    })();
    match r {
        Ok(()) => {
            p.set_label("Voice ready");
            p.finished.store(true, Ordering::Relaxed);
        }
        Err(e) => p.fail(e),
    }
}

static ORT_INIT: OnceLock<Result<(), String>> = OnceLock::new();

fn init_ort() -> anyhow::Result<()> {
    let r = ORT_INIT.get_or_init(|| {
        ort::init_from(ort_dll().to_string_lossy().to_string())
            .map_err(|e| e.to_string())
            .map(|b| {
                b.with_name("txyne").commit();
            })
    });
    r.clone().map_err(|e| anyhow::anyhow!("ONNX Runtime: {e}"))
}

/// Lazily loaded speech model shared between threads.
pub struct Transcriber {
    /// (model spec, loaded model)
    model: Mutex<Option<(String, Box<dyn SpeechModel>)>>,
    loaded: AtomicBool,
    loading: AtomicBool,
}

impl Transcriber {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { model: Mutex::new(None), loaded: AtomicBool::new(false), loading: AtomicBool::new(false) })
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.load(Ordering::Relaxed)
    }

    /// True while the model is being read into RAM (never blocks the UI thread).
    pub fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Relaxed)
    }

    /// Loads `spec` (replacing a different model that may be loaded).
    pub fn load(&self, spec: &str) -> anyhow::Result<()> {
        let mut m = self.model.lock().unwrap();
        if m.as_ref().map(|(s, _)| s.as_str()) != Some(spec) {
            *m = None;
            self.loaded.store(false, Ordering::Relaxed);
            self.loading.store(true, Ordering::Relaxed);
            let dir = model_dir(spec);
            let r = init_ort().and_then(|_| -> anyhow::Result<Box<dyn SpeechModel>> {
                let q = Quantization::Int8; // falls back to fp32 files when no int8 exist
                Ok(match detect_arch(&dir) {
                    Some(Arch::Canary) => Box::new(CanaryModel::load(&dir, &q).map_err(|e| anyhow::anyhow!("load voice model: {e}"))?),
                    Some(Arch::Parakeet) => Box::new(ParakeetModel::load(&dir, &q).map_err(|e| anyhow::anyhow!("load voice model: {e}"))?),
                    None => anyhow::bail!("voice model {spec} is incomplete – download it again"),
                })
            });
            self.loading.store(false, Ordering::Relaxed);
            *m = Some((spec.to_string(), r?));
            self.loaded.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn unload(&self) {
        *self.model.lock().unwrap() = None;
        self.loaded.store(false, Ordering::Relaxed);
    }

    /// 16 kHz mono f32 → text in `lang`.
    pub fn transcribe(&self, spec: &str, samples: &[f32], lang: &str) -> anyhow::Result<String> {
        self.load(spec)?;
        let mut m = self.model.lock().unwrap();
        let (_, model) = m.as_mut().unwrap();
        let r = model
            .transcribe(samples, &TranscribeOptions { language: Some(lang.to_string()), ..Default::default() })
            .map_err(|e| anyhow::anyhow!("transcribe: {e}"))?;
        Ok(r.text.trim().to_string())
    }
}

/// Microphone recording on its own thread (cpal streams are not Send).
pub struct Recorder {
    stop_tx: mpsc::Sender<()>,
    done_rx: mpsc::Receiver<anyhow::Result<Vec<f32>>>,
    pub level: Arc<Mutex<f32>>,
}

impl Recorder {
    pub fn start(device: String, wake: impl Fn() + Send + 'static) -> Self {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel();
        let level = Arc::new(Mutex::new(0.0f32));
        let lvl = level.clone();
        std::thread::spawn(move || {
            let r = record(&device, stop_rx, lvl, wake);
            let _ = done_tx.send(r);
        });
        Self { stop_tx, done_rx, level }
    }

    /// Stop and return 16 kHz mono samples.
    pub fn stop(self) -> anyhow::Result<Vec<f32>> {
        let _ = self.stop_tx.send(());
        self.done_rx
            .recv()
            .map_err(|_| anyhow::anyhow!("recorder thread died"))?
    }
}

/// Names of the available input devices.
pub fn input_devices() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|d| d.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

fn record(
    device: &str,
    stop_rx: mpsc::Receiver<()>,
    level: Arc<Mutex<f32>>,
    wake: impl Fn(),
) -> anyhow::Result<Vec<f32>> {
    let host = cpal::default_host();
    let dev = (!device.is_empty())
        .then(|| {
            host.input_devices()
                .ok()?
                .find(|d| d.description().map(|x| x.name() == device).unwrap_or(false))
        })
        .flatten()
        .or_else(|| host.default_input_device())
        .ok_or_else(|| anyhow::anyhow!("No microphone found"))?;
    let sup = dev.default_input_config()?;
    let fmt = sup.sample_format();
    let cfg: cpal::StreamConfig = sup.into();
    let channels = cfg.channels as usize;
    let rate = cfg.sample_rate;
    let buf = Arc::new(Mutex::new(Vec::<f32>::with_capacity(rate as usize * 30)));

    fn push(buf: &Mutex<Vec<f32>>, level: &Mutex<f32>, ch: usize, it: impl Iterator<Item = f32>) {
        let mut b = buf.lock().unwrap();
        let mut acc = 0.0f32;
        let mut frame = 0.0f32;
        let mut n = 0usize;
        let mut cnt = 0usize;
        for s in it {
            frame += s;
            n += 1;
            if n == ch {
                let m = frame / ch as f32;
                b.push(m);
                acc = acc.max(m.abs());
                frame = 0.0;
                n = 0;
                cnt += 1;
            }
        }
        if cnt > 0 {
            *level.lock().unwrap() = acc;
        }
    }

    let err = |e| log::error!("audio: {e}");
    let (b, l) = (buf.clone(), level.clone());
    let stream = match fmt {
        cpal::SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(
            cfg,
            move |d: &[f32], _| push(&b, &l, channels, d.iter().copied()),
            err,
            None,
        )?,
        cpal::SampleFormat::I16 => dev.build_input_stream::<i16, _, _>(
            cfg,
            move |d: &[i16], _| push(&b, &l, channels, d.iter().map(|&s| s as f32 / 32768.0)),
            err,
            None,
        )?,
        cpal::SampleFormat::U16 => dev.build_input_stream::<u16, _, _>(
            cfg,
            move |d: &[u16], _| {
                push(&b, &l, channels, d.iter().map(|&s| (s as f32 - 32768.0) / 32768.0))
            },
            err,
            None,
        )?,
        f => anyhow::bail!("Unsupported microphone sample format {f:?}"),
    };
    stream.play()?;
    // Repaint the UI while recording so the level meter moves.
    loop {
        match stop_rx.recv_timeout(std::time::Duration::from_millis(60)) {
            Err(mpsc::RecvTimeoutError::Timeout) => wake(),
            _ => break,
        }
    }
    drop(stream);
    let raw = std::mem::take(&mut *buf.lock().unwrap());
    let mut out = resample(&raw, rate, 16_000);
    // Quiet microphones: normalise to ~0.7 peak (only if there is some signal at all).
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.003 && peak < 0.5 {
        let g = 0.7 / peak;
        out.iter_mut().for_each(|s| *s *= g);
    }
    Ok(out)
}

/// Peak amplitude of raw (un-normalised) audio is lost after normalisation, so detect silence here:
/// returns true if the recording is essentially digital silence.
pub fn is_silent(samples: &[f32]) -> bool {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs())) < 0.003
}

/// Linear resampling – plenty for speech.
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let j = pos as usize;
            let f = (pos - j as f64) as f32;
            let a = x[j];
            let b = *x.get(j + 1).unwrap_or(&a);
            a + (b - a) * f
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs() {
        assert_eq!(normalize_spec("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/").as_deref(), Some("istupakov/parakeet-tdt-0.6b-v3-onnx"));
        assert_eq!(normalize_spec(DEFAULT_VOICE_MODEL).as_deref(), Some(DEFAULT_VOICE_MODEL));
        assert_eq!(normalize_spec("huggingface.co/a/b/tree/v1").as_deref(), Some("a/b@v1"));
        assert_eq!(normalize_spec("nonsense"), None);
    }

    #[test]
    fn plan_prefers_int8() {
        let tree: Vec<(String, u64)> = ["vocab.txt", "encoder-model.onnx", "encoder-model.onnx.data", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx", "nemo128.onnx", "README.md"]
            .iter()
            .map(|f| (f.to_string(), 1))
            .collect();
        let files: Vec<String> = plan_files(&tree).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(files, ["vocab.txt", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx", "nemo128.onnx"]);
        assert!(plan_files(&[("model.onnx".to_string(), 1)]).is_err());
    }
}
