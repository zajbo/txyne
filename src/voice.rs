//! Push-to-talk voice input: cpal microphone capture + NVIDIA Canary 1B v2
//! (int8, ONNX) through `transcribe-rs` – the same stack Handy uses.
//! Canary 1B v2 covers 25 European languages incl. CZ, SK, EN, DE and runs on CPU.
//! Unlike Parakeet it needs a language hint, so the UI passes the spoken language.
//! ONNX Runtime is loaded dynamically from a DLL downloaded on first use.

use crate::config::voice_dir;
use crate::download::{self, Progress};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use transcribe_rs::onnx::canary::{CanaryModel, CanaryParams};
use transcribe_rs::onnx::Quantization;

const ORT_VERSION: &str = "1.24.2"; // matches ort 2.0.0-rc.12
/// Model files (int8). The upstream repo was re-exported on 2026-12-16 (new decoder interface, no
/// nemo128.onnx on `main`), so we pin the older revision that transcribe-rs 0.3.x understands.
/// The NeMo 128-mel preprocessor is shared with Parakeet.
const MODEL_FILES: &[(&str, &str)] = &[
    ("encoder-model.int8.onnx", "https://huggingface.co/istupakov/canary-1b-v2-onnx/resolve/onnx-asr-v0.13/encoder-model.int8.onnx"),
    ("decoder-model.int8.onnx", "https://huggingface.co/istupakov/canary-1b-v2-onnx/resolve/onnx-asr-v0.13/decoder-model.int8.onnx"),
    ("vocab.txt", "https://huggingface.co/istupakov/canary-1b-v2-onnx/resolve/onnx-asr-v0.13/vocab.txt"),
    ("nemo128.onnx", "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/nemo128.onnx"),
];

/// Languages Canary 1B v2 can transcribe (subset shown in the UI).
pub const VOICE_LANGS: &[&str] = &["cs", "sk", "en", "de", "pl", "fr", "es", "it", "hu", "uk", "ru", "nl", "pt"];

fn ort_dll() -> PathBuf {
    voice_dir().join(if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" })
}
fn model_dir() -> PathBuf {
    voice_dir().join("canary-1b-v2-int8")
}

pub fn is_installed() -> bool {
    ort_dll().exists() && MODEL_FILES.iter().all(|(f, _)| model_dir().join(f).exists())
}

/// Download ONNX Runtime DLL + Canary model. Worker thread.
pub fn install(p: Arc<Progress>) {
    let r = (|| -> anyhow::Result<()> {
        // 1) ONNX Runtime
        if !ort_dll().exists() {
            let name = format!("onnxruntime-win-x64-{ORT_VERSION}");
            let url = format!(
                "https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{name}.zip"
            );
            p.set_label("Downloading ONNX Runtime…");
            p.total.store(download::head_size(&url), Ordering::Relaxed);
            let zip = voice_dir().join(format!("{name}.zip"));
            download::download(&url, &zip, &p, 0)?;
            download::extract_zip(&zip, &voice_dir(), Some("onnxruntime.dll"))?;
            let _ = std::fs::remove_file(zip);
        }
        // 2) Canary model files
        p.set_label("Checking model files…");
        let sizes: Vec<u64> = MODEL_FILES.iter().map(|(_, u)| download::head_size(u)).collect();
        p.total.store(sizes.iter().sum(), Ordering::Relaxed);
        p.done.store(0, Ordering::Relaxed);
        let mut base = 0;
        for ((f, url), size) in MODEL_FILES.iter().zip(sizes) {
            p.set_label(&format!("Downloading voice model: {f}"));
            download::download(url, &model_dir().join(f), &p, base)?;
            base += size;
        }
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
    model: Mutex<Option<CanaryModel>>,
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

    pub fn load(&self) -> anyhow::Result<()> {
        let mut m = self.model.lock().unwrap();
        if m.is_none() {
            self.loading.store(true, Ordering::Relaxed);
            let r = init_ort().and_then(|_| {
                CanaryModel::load(&model_dir(), &Quantization::Int8)
                    .map_err(|e| anyhow::anyhow!("load voice model: {e}"))
            });
            self.loading.store(false, Ordering::Relaxed);
            *m = Some(r?);
            self.loaded.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn unload(&self) {
        *self.model.lock().unwrap() = None;
        self.loaded.store(false, Ordering::Relaxed);
    }

    /// 16 kHz mono f32 → text in `lang`.
    pub fn transcribe(&self, samples: &[f32], lang: &str) -> anyhow::Result<String> {
        self.load()?;
        let mut m = self.model.lock().unwrap();
        let model = m.as_mut().unwrap();
        let r = model
            .transcribe_with(
                samples,
                &CanaryParams { language: Some(lang.to_string()), ..Default::default() },
            )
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
