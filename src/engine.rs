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
        // A server left by an earlier run would hold the port and make this one exit at once.
        if let Err(e) = clear_leftover() {
            self.set_state(EngineState::Error(e.clone()));
            anyhow::bail!(e);
        }
        if std::net::TcpListener::bind(("127.0.0.1", cfg.port)).is_err() {
            let e = format!("Port {} is in use by another program. Close it, or change the port in Settings.", cfg.port);
            self.set_state(EngineState::Error(e.clone()));
            anyhow::bail!(e);
        }
        let mut args: Vec<String> = vec!["-m".into(), model_path.display().to_string()];
        if let Some(mm) = &mmproj_path {
            args.extend(["--mmproj".into(), mm.display().to_string()]);
        }
        let ngl = if cfg.engine_variant == EngineVariant::Vulkan { "999" } else { "0" };
        args.extend(
            [
                "--host", "127.0.0.1", "--port", &cfg.port.to_string(),
                "-c", &cfg.ctx_size.to_string(),
                "-t", &threads.to_string(),
                "-np", "1", "--no-webui", "--alias", &cfg.local_model,
                "-ngl", ngl,
            ]
            .iter()
            .map(|s| s.to_string()),
        );
        log::info!(
            "engine: starting llama-server {} ({}) on port {}: {}",
            installed_version(cfg.engine_variant).unwrap_or_else(|| "version unknown".into()).trim(),
            exe.display(),
            cfg.port,
            args.join(" ")
        );
        let mut cmd = Command::new(&exe);
        cmd.current_dir(exe.parent().unwrap()).args(&args);
        // stdout is dropped; stderr goes to a file so an exit can be explained in the log.
        let stderr = std::fs::File::create(stderr_log_path())
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null()).stderr(stderr);
        platform::no_window_flag(&mut cmd);
        let child = cmd.spawn().map_err(|e| anyhow::anyhow!("Cannot start llama-server: {e}"))?;
        write_pid(child.id(), &sig);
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
                crate::ocr::set_note("");
                self.set_state(EngineState::Ready(model.to_string()));
                return Ok(());
            }
            {
                let mut inner = self.inner.lock().unwrap();
                if let Some(c) = inner.child.as_mut() {
                    if let Ok(Some(status)) = c.try_wait() {
                        inner.child = None;
                        let _ = std::fs::remove_file(pid_path());
                        let tail = stderr_tail();
                        log::error!("engine: llama-server exited ({status}). Its last output:\n{tail}");
                        let why = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("model too big or not compatible?");
                        let msg = format!("llama-server exited ({status}): {}", why.trim());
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
        let _ = std::fs::remove_file(pid_path());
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

    /// On app exit: unload the model when the user wants that; otherwise leave the server running.
    /// Its pid file stays, so the next Txyne stops it once this Txyne is gone.
    pub fn shutdown(&self, cfg: &Config) {
        if cfg.unload_on_exit {
            self.stop();
        } else {
            self.inner.lock().unwrap().child.take();
        }
    }
}

fn stderr_log_path() -> PathBuf {
    engine_dir().join("llama-server.log")
}

fn pid_path() -> PathBuf {
    engine_dir().join("llama-server.pid")
}

/// The last lines llama-server wrote to stderr in its latest start.
fn stderr_tail() -> String {
    let text = std::fs::read_to_string(stderr_log_path()).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

/// Pid, start time and executable of a process, if it runs.
fn process_info(pid: u32) -> Option<(u64, PathBuf)> {
    let mut sys = sysinfo::System::new().ok()?;
    let p = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[p]), true, sysinfo::ProcessRefreshKind::everything());
    let proc = sys.process(p)?;
    Some((proc.start_time(), proc.exe()?.to_path_buf()))
}

/// Records the llama-server we started, and the Txyne that started it, so a later start can tell
/// an orphan (owner gone) from a server another running Txyne still uses.
/// Lines: server pid, server start, server exe, owner pid, owner start, owner exe, settings signature.
fn write_pid(server: u32, sig: &str) {
    let owner = std::process::id();
    let (Some((s_start, s_exe)), Some((o_start, o_exe))) = (process_info(server), process_info(owner)) else {
        log::warn!("engine: could not read process details, so the server will not be tracked after a restart");
        return;
    };
    let text = format!("{server}\n{s_start}\n{}\n{owner}\n{o_start}\n{}\n{sig}", s_exe.display(), o_exe.display());
    let _ = std::fs::write(pid_path(), text);
}

/// Stops a llama-server recorded in the pid file when the Txyne that started it has gone.
/// Returns an error when another running Txyne still owns it, and leaves that server alone.
fn clear_leftover() -> Result<(), String> {
    let Ok(text) = std::fs::read_to_string(pid_path()) else { return Ok(()) };
    let f: Vec<&str> = text.lines().collect();
    let parsed = (f.len() >= 6)
        .then(|| (f[0].parse::<u32>(), f[1].parse::<u64>(), f[3].parse::<u32>(), f[4].parse::<u64>()));
    let (Some((Ok(server), Ok(s_start), Ok(owner), Ok(o_start))), true) = (parsed, f.len() >= 6) else {
        let _ = std::fs::remove_file(pid_path());
        return Ok(());
    };
    // The server must still be the process Txyne started (pids get reused).
    // Pid plus start time identifies a process; the executable path can differ for scripts.
    let same = matches!(process_info(server), Some((now_start, _)) if now_start == s_start);
    if !same {
        let _ = std::fs::remove_file(pid_path());
        return Ok(());
    }
    // A running Txyne that started it still uses it: leave it alone.
    if let Some((owner_start, _)) = process_info(owner) {
        if owner_start == o_start {
            return Err(format!(
                "Another Txyne (pid {owner}) is still running llama-server (pid {server}). Close that Txyne first."
            ));
        }
    }
    let _ = std::fs::remove_file(pid_path());
    log::warn!("engine: stopping llama-server pid {server} left by a Txyne that has exited");
    let Ok(mut sys) = sysinfo::System::new() else { return Ok(()) };
    let p = sysinfo::Pid::from_u32(server);
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[p]), true);
    if let Some(proc) = sys.process(p) {
        proc.kill();
    }
    std::thread::sleep(Duration::from_millis(500));
    Ok(())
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
        // All-in-one build: the engine is in the bundle, so copy it instead of downloading.
        let server = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        if let Some(src) = crate::bundle::dir().map(|b| b.join("engine").join(v.asset_tag())).filter(|s| s.join(server).exists()) {
            p.set_label(&format!("Installing llama.cpp ({}) from the bundle…", v.label()));
            crate::bundle::copy_tree(&src, &variant_dir(v))?;
            return Ok(());
        }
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
