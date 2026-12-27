//! Own llama.cpp engine: downloads the official Windows build of `llama-server`
//! on demand, runs it hidden on 127.0.0.1, keeps the model loaded for a
//! configurable time and unloads it when idle / on exit.

use crate::config::{engine_dir, models_dir, Config, EngineVariant};
use crate::download::{self, Progress};
use crate::llm;
use crate::platform::{self, KillJob};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FALLBACK_TAG: &str = "b13525";

#[derive(Clone, Debug, PartialEq)]
pub enum EngineState {
    Stopped,
    Loading(String),
    Ready(String),
    Error(String),
}

struct Inner {
    child: Option<Child>,
    /// (model file, ctx, threads, variant) the server was started with.
    signature: String,
    last_used: Instant,
}

pub struct Engine {
    inner: Mutex<Inner>,
    pub state: Mutex<EngineState>,
    job: Option<KillJob>,
}

impl Engine {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner { child: None, signature: String::new(), last_used: Instant::now() }),
            state: Mutex::new(EngineState::Stopped),
            job: KillJob::new(),
        })
    }

    pub fn state(&self) -> EngineState {
        self.state.lock().unwrap().clone()
    }

    fn set_state(&self, s: EngineState) {
        *self.state.lock().unwrap() = s;
    }

    pub fn base_url(cfg: &Config) -> String {
        format!("http://127.0.0.1:{}/v1", cfg.port)
    }

    pub fn pid(&self) -> Option<u32> {
        self.inner.lock().unwrap().child.as_ref().map(|c| c.id())
    }

    /// Make sure llama-server runs with the configured model. Blocking.
    pub fn ensure_running(&self, cfg: &Config) -> anyhow::Result<()> {
        if cfg.local_model.is_empty() {
            anyhow::bail!("No local model selected – open the Models tab and download one.");
        }
        let model_path = models_dir().join(&cfg.local_model);
        if !model_path.exists() {
            anyhow::bail!("Model file not found: {}", model_path.display());
        }
        let exe = server_exe(cfg.engine_variant)
            .ok_or_else(|| anyhow::anyhow!("Engine not installed – click 'Install engine' in Settings."))?;
        let mmproj_path = (!cfg.mmproj_file.is_empty()).then(|| models_dir().join(&cfg.mmproj_file));
        if let Some(mm) = &mmproj_path {
            if !mm.exists() {
                anyhow::bail!("Vision projector file not found: {}", mm.display());
            }
        }
        let sig = format!("{}|{}|{}|{:?}|{}", cfg.local_model, cfg.ctx_size, cfg.threads, cfg.engine_variant, cfg.mmproj_file);
        let root = format!("http://127.0.0.1:{}", cfg.port);
        // A job that was stopped before the model is started does not start it.
        if crate::llm::stop_requested() {
            anyhow::bail!("Cancelled");
        }

        let mut inner = self.inner.lock().unwrap();
        inner.last_used = Instant::now();
        if let Some(c) = inner.child.as_mut() {
            let alive = matches!(c.try_wait(), Ok(None));
            if alive && inner.signature == sig {
                drop(inner);
                // Already running – may still be loading.
                return self.wait_ready(&root, &cfg.local_model);
            }
        }
        // (Re)start.
        if let Some(mut c) = inner.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.set_state(EngineState::Loading(cfg.local_model.clone()));
        let threads = if cfg.threads == 0 {
            // physical cores work best for llama.cpp
            sysinfo::System::physical_core_count().unwrap_or(4) as u32
        } else {
            cfg.threads
        };
        let mut cmd = Command::new(&exe);
        cmd.current_dir(exe.parent().unwrap())
            .arg("-m").arg(&model_path);
        if let Some(mm) = &mmproj_path {
            cmd.arg("--mmproj").arg(mm);
        }
        cmd
            .args(["--host", "127.0.0.1", "--port", &cfg.port.to_string()])
            .args(["-c", &cfg.ctx_size.to_string()])
            .args(["-t", &threads.to_string()])
            .args(["-np", "1", "--no-webui", "--alias", &cfg.local_model])
            .args(["-ngl", if cfg.engine_variant == EngineVariant::Vulkan { "999" } else { "0" }])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        platform::no_window_flag(&mut cmd);
        let child = cmd.spawn().map_err(|e| anyhow::anyhow!("Cannot start llama-server: {e}"))?;
        if cfg.unload_on_exit {
            if let Some(j) = &self.job {
                j.assign(&child);
            }
        }
        inner.child = Some(child);
        inner.signature = sig;
        drop(inner);
        self.wait_ready(&root, &cfg.local_model)
    }

    fn wait_ready(&self, root: &str, model: &str) -> anyhow::Result<()> {
        let t = Instant::now();
        crate::ocr::set_note("Loading the model…");
        // Large models on slow CPUs and disks can take many minutes to load. The loop still stops
        // at once when llama-server exits, so a long limit only matters when loading is slow.
        // A stopped job leaves the loop at once too; the server keeps loading for the next job.
        while t.elapsed() < Duration::from_secs(1800) {
            if crate::llm::stop_requested() {
                anyhow::bail!("Cancelled");
            }
            if llm::health(root) {
                self.set_state(EngineState::Ready(model.to_string()));
                return Ok(());
            }
            {
                let mut inner = self.inner.lock().unwrap();
                if let Some(c) = inner.child.as_mut() {
                    if let Ok(Some(status)) = c.try_wait() {
                        inner.child = None;
                        let msg = format!("llama-server exited ({status}) – model too big or not compatible?");
                        log::error!("engine: {msg}");
                        self.set_state(EngineState::Error(msg.clone()));
                        anyhow::bail!(msg);
                    }
                } else {
                    anyhow::bail!("engine stopped");
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        log::error!("engine: model did not load within 30 min");
        self.set_state(EngineState::Error("timeout while loading model (30 min)".into()));
        anyhow::bail!("timeout while loading model (30 min)")
    }

    pub fn touch(&self) {
        self.inner.lock().unwrap().last_used = Instant::now();
    }

    pub fn stop(&self) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(mut c) = inner.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        inner.signature.clear();
        drop(inner);
        self.set_state(EngineState::Stopped);
    }

    /// Unload after `keep_alive_min` of inactivity. Call periodically.
    pub fn tick(&self, cfg: &Config) {
        if cfg.keep_alive_min == 0 {
            return;
        }
        let idle = {
            let inner = self.inner.lock().unwrap();
            if inner.child.is_none() || !matches!(self.state(), EngineState::Ready(_)) {
                return;
            }
            inner.last_used.elapsed()
        };
        if idle > Duration::from_secs(cfg.keep_alive_min as u64 * 60) {
            self.stop();
        }
    }

    /// On app exit: kill unless the user wants the server to stay alive.
    pub fn shutdown(&self, cfg: &Config) {
        if cfg.unload_on_exit {
            self.stop();
        } else {
            // Detach: leave the process running.
            self.inner.lock().unwrap().child.take();
        }
    }
}

fn variant_dir(v: EngineVariant) -> PathBuf {
    engine_dir().join(v.asset_tag())
}

pub fn server_exe(v: EngineVariant) -> Option<PathBuf> {
    let name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let p = variant_dir(v).join(name);
    p.exists().then_some(p)
}

pub fn installed_version(v: EngineVariant) -> Option<String> {
    std::fs::read_to_string(variant_dir(v).join("VERSION")).ok()
}

/// Download + unpack the latest official llama.cpp Windows build. Worker thread.
pub fn install(v: EngineVariant, p: Arc<Progress>) {
    let r = (|| -> anyhow::Result<()> {
        p.set_label("Looking up latest llama.cpp release…");
        let want = format!("bin-win-{}-x64.zip", v.asset_tag());
        let (tag, url) = latest_asset(&want).unwrap_or_else(|_| {
            (
                FALLBACK_TAG.to_string(),
                format!(
                    "https://github.com/ggml-org/llama.cpp/releases/download/{FALLBACK_TAG}/llama-{FALLBACK_TAG}-{want}"
                ),
            )
        });
        p.set_label(&format!("Downloading llama.cpp {tag} ({})", v.label()));
        let dir = variant_dir(v);
        let zip = engine_dir().join(format!("llama-{tag}-{}.zip", v.asset_tag()));
        download::download(&url, &zip, &p, 0)?;
        p.set_label("Unpacking…");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        download::extract_zip(&zip, &dir, None)?;
        let _ = std::fs::remove_file(&zip);
        // Some releases nest files in a folder – flatten if needed.
        if !dir.join("llama-server.exe").exists() {
            if let Some(found) = find_file(&dir, "llama-server.exe") {
                let src = found.parent().unwrap().to_path_buf();
                for e in std::fs::read_dir(&src)?.flatten() {
                    let _ = std::fs::rename(e.path(), dir.join(e.file_name()));
                }
            }
        }
        std::fs::write(dir.join("VERSION"), &tag)?;
        Ok(())
    })();
    match r {
        Ok(()) => {
            p.set_label("Engine installed");
            p.finished.store(true, Ordering::Relaxed);
        }
        Err(e) => p.fail(e),
    }
}

fn find_file(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if e.file_name() == name {
            return Some(p);
        }
    }
    None
}

/// Tag of the newest llama.cpp release that has a Windows build for `v`, e.g. "b6512".
pub fn latest_tag(v: EngineVariant) -> anyhow::Result<String> {
    latest_asset(&format!("bin-win-{}-x64.zip", v.asset_tag())).map(|(tag, _)| tag)
}

fn latest_asset(suffix: &str) -> anyhow::Result<(String, String)> {
    // The newest release is not always uploaded for Windows yet, so the recent releases are checked in order.
    let mut resp = download::agent()
        .get("https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10")
        .header("Accept", "application/vnd.github+json")
        .call()?;
    let releases: Vec<serde_json::Value> = resp.body_mut().read_json()?;
    for v in &releases {
        let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
        let url = v["assets"].as_array().and_then(|a| {
            a.iter().find_map(|x| {
                let n = x["name"].as_str()?;
                (n.ends_with(suffix) && n.starts_with("llama-"))
                    .then(|| x["browser_download_url"].as_str().map(String::from))?
            })
        });
        if let Some(url) = url {
            return Ok((tag, url));
        }
    }
    anyhow::bail!("No Windows build found in the last {} llama.cpp releases, try again later", releases.len())
}
