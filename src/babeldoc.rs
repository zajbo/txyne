//! BabelDOC: translates a PDF and keeps its layout (pictures, tables, columns, formulas).
//!
//! BabelDOC is a Python package, so it is installed on demand into `%LOCALAPPDATA%\Txyne\babeldoc`:
//! an embeddable Python from python.org, with pip and the pinned `babeldoc` package in it.
//! Translation runs it as a separate process against the endpoint the user configured
//! (the local engine or an OpenAI-compatible API), so the program itself stays small.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::download::{self, Progress};

/// Pinned so that a later release of BabelDOC cannot change the output unexpectedly.
pub const BABELDOC_VERSION: &str = "0.8.2";
const PY_VERSION: &str = "3.12.10";
const PY_EMBED_URL: &str = "https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip";
const GET_PIP_URL: &str = "https://bootstrap.pypa.io/get-pip.py";
const VERSION_FILE: &str = "VERSION";

/// Windows flag: start the child process without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Folder of the BabelDOC installation.
pub fn dir() -> PathBuf {
    crate::config::sub_dir("babeldoc")
}

fn python_dir() -> PathBuf {
    dir().join("python")
}

fn python_exe() -> PathBuf {
    let name = if cfg!(windows) { "python.exe" } else { "python3" };
    python_dir().join(name)
}

/// Installed BabelDOC version, e.g. "0.8.2", or None when it is not installed.
pub fn installed_version() -> Option<String> {
    if !python_exe().is_file() {
        return None;
    }
    std::fs::read_to_string(dir().join(VERSION_FILE))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The newest BabelDOC release on PyPI, e.g. "0.9.1".
pub fn latest_version() -> Result<String> {
    let mut resp = crate::download::agent()
        .get("https://pypi.org/pypi/babeldoc/json")
        .call()
        .context("Cannot reach PyPI")?;
    let v: serde_json::Value = resp.body_mut().read_json()?;
    v["info"]["version"].as_str().map(str::to_string).context("PyPI did not answer with a version")
}

/// True when the PDF translator can run now.
pub fn ready() -> bool {
    installed_version().is_some()
}

/// Interpreter flags for every Python run here. `-I` ignores PYTHON* environment variables and the
/// user's site-packages folder, so nothing outside our folder can change what runs. `-X utf8` replaces
/// the PYTHONUTF8 variable that `-I` would ignore.
const PY_FLAGS: [&str; 3] = ["-I", "-X", "utf8"];

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.args(PY_FLAGS);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// Runs a Python command and returns an error with the end of its output when it fails.
fn run_python(args: &[&str], log: &Path) -> Result<()> {
    let out = std::fs::File::create(log)?;
    let err = out.try_clone()?;
    let status = command(&python_exe())
        .args(args)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .status()
        .with_context(|| format!("Cannot start {}", python_exe().display()))?;
    if status.success() {
        return Ok(());
    }
    bail!("{} failed:\n{}", args.join(" "), tail(log));
}

/// BabelDOC runs in a job object: when Txyne exits, the job closes and every process of it ends,
/// including the pool workers BabelDOC starts.
static JOB: std::sync::OnceLock<Option<crate::platform::KillJob>> = std::sync::OnceLock::new();

/// Stops BabelDOC and its workers (on Windows the whole process tree; the child alone elsewhere).
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &child.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        crate::platform::no_window_flag(&mut c);
        let _ = c.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The percentage BabelDOC reported last in its log, for example `45%`; empty when it reported none.
/// BabelDOC's tqdm bar writes `NN%|` each time it moves (see `RUNNER`).
fn last_percent(log: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(log) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // Only the end of the log: it grows while the PDF is translated.
    let from = len.saturating_sub(8192);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    // The window can start in the middle of a UTF-8 character (Czech text, bar characters):
    // read it lossily, so one broken character at the start does not hide the percentage.
    let buf = String::from_utf8_lossy(&bytes);
    let Some(at) = buf.rfind("%|") else { return String::new() };
    let digits: String = buf[..at].chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let digits: String = digits.chars().rev().collect();
    if digits.is_empty() { String::new() } else { format!("{digits}%") }
}

fn tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// Runs BabelDOC's own command line (`babeldoc.main`) with its progress bar in plain text.
/// Its rich bar prints nothing when the output goes to a file, so no percentage ever reached the log.
/// The tqdm bar prints `NN%|` on every step; the app reads that in `last_percent`.
const RUNNER: &str = r#"import asyncio, multiprocessing as mp, sys
import babeldoc.main as m
_orig = m.create_progress_handler
def _plain_progress(translation_config, show_log=False):
    translation_config.use_rich_pbar = False
    return _orig(translation_config, show_log)
if __name__ == '__main__':
    mp.set_start_method('spawn' if sys.platform == 'win32' else 'forkserver')
    m.create_progress_handler = _plain_progress
    sys.argv = ['babeldoc'] + sys.argv[1:]
    asyncio.run(m.main())
"#;

/// Installs BabelDOC. Worker thread; progress and errors go to `p`.
/// An existing install is moved aside first: if the new install fails, the old one is put back.
pub fn install(p: Arc<Progress>) {
    let root = dir();
    let py = python_dir();
    let backup = root.join("python-previous");
    let old_version = installed_version();
    let _ = std::fs::remove_dir_all(&backup);
    let had_install = py.exists();
    if had_install {
        if let Err(e) = std::fs::rename(&py, &backup) {
            p.fail(format!("Cannot move the working BabelDOC aside: {e}"));
            return;
        }
    }
    match install_inner(&p) {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&backup);
            p.set_label("BabelDOC installed");
            p.finished.store(true, Ordering::Relaxed);
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&py);
            if had_install {
                let _ = std::fs::rename(&backup, &py);
                if let Some(v) = old_version {
                    let _ = std::fs::write(root.join(VERSION_FILE), v);
                }
            }
            let kept = if had_install { " The working BabelDOC was kept." } else { "" };
            p.fail(format!("{e:#}.{kept}"));
        }
    }
}

/// Moves BabelDOC to `to` inside the existing install. pip replaces the package only when the new one
/// installs; if the new version does not start, the old one is put back and the error says so.
/// Rollback is a switch to the pinned BABELDOC_VERSION.
pub fn switch_version(p: &Progress, to: &str) -> Result<()> {
    let from = installed_version().context("BabelDOC is not installed")?;
    if from == to {
        return Ok(());
    }
    let root = dir();
    let log = root.join("install.log");
    let pip_cache = root.join("pip-cache");
    let pip_cache_arg = pip_cache.to_string_lossy().to_string();
    p.set_label(&format!("Installing BabelDOC {to} (a few minutes)…"));
    let pkg = format!("babeldoc=={to}");
    let installed = run_python(
        &["-m", "pip", "install", "--isolated", "--cache-dir", &pip_cache_arg, "--no-warn-script-location", "--disable-pip-version-check", &pkg],
        &log,
    )
    .and_then(|()| check_runs(&log));
    let _ = std::fs::remove_dir_all(&pip_cache);
    if let Err(e) = installed {
        // Put the working version back, so the PDF translator keeps running.
        p.set_label(&format!("Restoring BabelDOC {from}…"));
        let back = format!("babeldoc=={from}");
        let _ = run_python(
            &["-m", "pip", "install", "--isolated", "--no-warn-script-location", "--disable-pip-version-check", &back],
            &log,
        );
        bail!("BabelDOC {to} does not work with Txyne, so BabelDOC {from} is kept. Reason: {e:#}");
    }
    std::fs::write(root.join(VERSION_FILE), to)?;
    Ok(())
}

/// Checks that the installed BabelDOC still starts and answers its command line.
fn check_runs(log: &Path) -> Result<()> {
    run_python(&["-c", "import babeldoc.main; import importlib.metadata as m; print(m.version('babeldoc'))"], log)
}

/// Worker thread for the switch; the result comes back through `p` like an install.
pub fn switch(p: Arc<Progress>, to: String) {
    match switch_version(&p, &to) {
        Ok(()) => {
            p.set_label(&format!("BabelDOC {to} installed"));
            p.finished.store(true, Ordering::Relaxed);
        }
        Err(e) => p.fail(format!("{e:#}")),
    }
}

fn install_inner(p: &Progress) -> Result<()> {
    // All-in-one build: Python, BabelDOC and its offline assets are in the bundle.
    if let Some(b) = crate::bundle::dir().filter(|b| b.join("babeldoc").join(VERSION_FILE).is_file()) {
        p.set_label("Installing BabelDOC from the bundle…");
        crate::bundle::copy_tree(&b.join("babeldoc"), &dir())?;
        let assets = b.join("babeldoc-assets");
        let log = dir().join("install.log");
        p.set_label("Restoring BabelDOC offline assets…");
        if let Err(e) = run_python(&["-m", "babeldoc.main", "--restore-offline-assets", &assets.to_string_lossy()], &log) {
            // Not fatal: BabelDOC downloads what is missing on first use.
            log::warn!("BabelDOC offline assets could not be restored: {e:#}");
        }
        std::fs::write(dir().join(VERSION_FILE), BABELDOC_VERSION)?;
        return Ok(());
    }
    let root = dir();
    let _ = std::fs::remove_file(root.join(VERSION_FILE));
    let py = python_dir();
    let _ = std::fs::remove_dir_all(&py);
    std::fs::create_dir_all(&py)?;
    let zip = root.join(format!("python-{PY_VERSION}-embed.zip"));
    let log = root.join("install.log");

    p.set_label(&format!("Downloading Python {PY_VERSION}…"));
    download::download(PY_EMBED_URL, &zip, p, 0)?;
    p.set_label("Unpacking Python…");
    download::extract_zip(&zip, &py, None)?;
    let _ = std::fs::remove_file(&zip);

    // The embeddable build ignores site-packages until `import site` is enabled in its ._pth file.
    let pth = std::fs::read_dir(&py)?
        .flatten()
        .map(|e| e.path())
        .find(|f| f.extension().is_some_and(|x| x == "_pth"))
        .context("Python package is missing its ._pth file")?;
    let mut text = std::fs::read_to_string(&pth)?.replace("#import site", "import site");
    if !text.contains("Lib\\site-packages") {
        text.push_str("\nLib\\site-packages\n");
    }
    std::fs::write(&pth, text)?;

    p.set_label("Installing pip…");
    let get_pip = py.join("get-pip.py");
    download::download(GET_PIP_URL, &get_pip, p, 0)?;
    // pip keeps its downloads in a folder of ours (not in the user's pip cache), removed when done.
    let pip_cache = root.join("pip-cache");
    let pip_cache_arg = pip_cache.to_string_lossy().to_string();
    run_python(
        &[get_pip.to_str().unwrap_or("get-pip.py"), "--isolated", "--cache-dir", &pip_cache_arg, "--no-warn-script-location"],
        &log,
    )?;
    let _ = std::fs::remove_file(&get_pip);

    p.set_label(&format!("Installing BabelDOC {BABELDOC_VERSION} (a few minutes)…"));
    let pkg = format!("babeldoc=={BABELDOC_VERSION}");
    run_python(
        &["-m", "pip", "install", "--isolated", "--cache-dir", &pip_cache_arg, "--no-warn-script-location", "--disable-pip-version-check", &pkg],
        &log,
    )?;
    let _ = std::fs::remove_dir_all(&pip_cache);

    // Downloads the layout model and fonts now, so the first translation is not slow.
    // If this fails, BabelDOC tries again on the first translation.
    p.set_label("Downloading layout model and fonts…");
    if let Err(e) = run_python(&["-m", "babeldoc.main", "--warmup"], &log) {
        log::warn!("BabelDOC warm-up failed, it will retry on first use: {e:#}");
    }

    std::fs::write(root.join(VERSION_FILE), BABELDOC_VERSION)?;
    Ok(())
}

/// BabelDOC's own cache (layout model, fonts). It sits in the user's profile, next to `.cache`.
pub fn cache_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".cache").join("babeldoc"))
}

/// Deletes the BabelDOC installation and its cache. Safe to call when nothing is installed.
pub fn remove() -> Result<()> {
    let _ = std::fs::remove_file(dir().join(VERSION_FILE));
    std::fs::remove_dir_all(dir()).with_context(|| format!("Cannot delete {}", dir().display()))?;
    if let Some(cache) = cache_dir() {
        if cache.exists() {
            std::fs::remove_dir_all(&cache).with_context(|| format!("Cannot delete {}", cache.display()))?;
        }
    }
    Ok(())
}

/// Translates `src` (a PDF) into `dst` with its layout kept.
/// `base`, `key` and `model` select the OpenAI-compatible endpoint that does the translation.
/// `status` receives short progress labels.
#[allow(clippy::too_many_arguments)]
pub fn translate(
    src: &Path,
    dst: &Path,
    lang_in: &str,
    lang_out: &str,
    base: &str,
    key: &str,
    model: &str,
    cancel: &AtomicBool,
    status: &mut dyn FnMut(&str),
) -> Result<()> {
    if !ready() {
        bail!("BabelDOC is not installed. Install it in About.");
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    // A short ASCII path avoids trouble with accents and long names in the Python process.
    let work = std::env::temp_dir().join(format!("txyne-babel-{stamp}"));
    let out = work.join("out");
    std::fs::create_dir_all(&out)?;
    let input = work.join("input.pdf");
    std::fs::copy(src, &input).with_context(|| format!("Cannot read {}", src.display()))?;
    let babel_work = work.join("babel-work");
    std::fs::create_dir_all(&babel_work)?;
    let log = work.join("babeldoc.log");
    let key = if key.is_empty() { "txyne" } else { key };

    let log_file = std::fs::File::create(&log)?;
    let log_err = log_file.try_clone()?;
    let mut child = command(&python_exe())
        .args([
            "-c", RUNNER,
            "--files", input.to_str().unwrap_or("input.pdf"),
            "--lang-in", lang_in,
            "--lang-out", lang_out,
            "--openai",
            "--openai-base-url", base,
            "--openai-api-key", key,
            "--openai-model", model,
            "--output", out.to_str().unwrap_or("out"),
            "--working-dir", babel_work.to_str().unwrap_or("babel-work"),
            "--no-watermark",
            "--no-dual",
            "--pool-max-workers", "4",
        ])
        .stdin(Stdio::null())
        .stdout(log_file)
        .stderr(log_err)
        .spawn()
        .context("Cannot start BabelDOC")?;

    JOB.get_or_init(crate::platform::KillJob::new).as_ref().map(|j| j.assign(&child));
    let status_ok = loop {
        if let Some(st) = child.try_wait()? {
            break st.success();
        }
        if cancel.load(Ordering::Relaxed) {
            kill_tree(&mut child);
            let _ = std::fs::remove_dir_all(&work);
            bail!("Cancelled");
        }
        // Short: the row shows the elapsed time, so only BabelDOC's percentage is added.
        let pct = last_percent(&log);
        status(&if pct.is_empty() { "BabelDOC".to_string() } else { format!("BabelDOC {pct}") });
        std::thread::sleep(Duration::from_millis(500));
    };

    let result = if !status_ok {
        Err(anyhow::anyhow!("BabelDOC stopped with an error:\n{}", tail(&log)))
    } else {
        match find_mono_pdf(&out) {
            Some(pdf) => std::fs::copy(&pdf, dst)
                .map(|_| ())
                .with_context(|| format!("Cannot write {}", dst.display())),
            None => Err(anyhow::anyhow!("BabelDOC wrote no PDF:\n{}", tail(&log))),
        }
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Renders every page of `pdf` to a PNG in `out`, at `dpi`, with PyMuPDF from BabelDOC's Python.
/// Returns the files in page order. Used to show the PDF pages in the Translate tab.
pub fn render_pages(pdf: &Path, out: &Path, dpi: u32) -> Result<Vec<PathBuf>> {
    if !ready() {
        bail!("BabelDOC is not installed. Install it in About to see PDF pages.");
    }
    std::fs::create_dir_all(out)?;
    // One line per statement; no backslash continuation, which would strip the indentation.
    let script = "import sys, pymupdf\ndoc = pymupdf.open(sys.argv[1])\nfor i, page in enumerate(doc): page.get_pixmap(dpi=int(sys.argv[3])).save(sys.argv[2] + '/page-%03d.png' % (i + 1))\n";
    let log = out.join("render.log");
    let out_log = std::fs::File::create(&log)?;
    let err_log = out_log.try_clone()?;
    let status = command(&python_exe())
        .args(["-c", script])
        .arg(pdf)
        .arg(out)
        .arg(dpi.to_string())
        .stdin(Stdio::null())
        .stdout(out_log)
        .stderr(err_log)
        .status()
        .context("Cannot start BabelDOC's Python")?;
    if !status.success() {
        bail!("Cannot read the PDF pages:\n{}", tail(&log));
    }
    let mut pages: Vec<PathBuf> = std::fs::read_dir(out)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("page-") && n.ends_with(".png")))
        .collect();
    pages.sort();
    if pages.is_empty() {
        bail!("The PDF has no pages");
    }
    Ok(pages)
}

/// The translated-only PDF that BabelDOC writes into `dir` (its name ends in `.mono.pdf`).
fn find_mono_pdf(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".mono.pdf")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_translated_only_pdf() {
        let dir = std::env::temp_dir().join(format!("txyne-babel-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("input.no_watermark.cs.dual.pdf"), b"x").unwrap();
        std::fs::write(dir.join("input.no_watermark.cs.mono.pdf"), b"x").unwrap();
        let found = find_mono_pdf(&dir).unwrap();
        assert!(found.file_name().unwrap().to_string_lossy().ends_with(".mono.pdf"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(find_mono_pdf(&dir).is_none());
    }

    /// Runs the real translate path against an OpenAI-compatible endpoint (for example a local stub).
    /// Needs a prepared install (see the notes in the PR) and these environment variables:
    /// TXYNE_BABEL_TEST_PDF (input) and TXYNE_BABEL_TEST_BASE (endpoint URL).
    #[test]
    #[ignore]
    fn translates_a_pdf_with_a_local_endpoint() {
        let src = PathBuf::from(std::env::var("TXYNE_BABEL_TEST_PDF").expect("set TXYNE_BABEL_TEST_PDF"));
        let base = std::env::var("TXYNE_BABEL_TEST_BASE").unwrap_or_else(|_| "http://127.0.0.1:8000/v1".into());
        let dst = std::env::temp_dir().join("txyne-babel-test-out.pdf");
        let _ = std::fs::remove_file(&dst);
        let cancel = AtomicBool::new(false);
        translate(&src, &dst, "de", "cs", &base, "", "stub", &cancel, &mut |_| {}).unwrap();
        assert!(std::fs::metadata(&dst).unwrap().len() > 1000);
    }
}

#[cfg(test)]
mod progress_tests {
    use super::last_percent;

    fn log_with(text: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("txyne-test-log-{}-{}.log", std::process::id(), text.len()));
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn reads_the_last_tqdm_percentage() {
        let p = log_with("translate:   1%|  | 1/100\rtranslate:  45%|████| 45/100\r");
        assert_eq!(last_percent(&p), "45%");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn no_percentage_gives_empty() {
        let p = log_with("INFO starting\n");
        assert_eq!(last_percent(&p), "");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn window_starting_inside_a_character_still_reads() {
        // 12001 bytes of 2-byte characters after one ASCII byte: the 8 KB window starts mid-character.
        let text = format!("x{}translate:  37%|", "á".repeat(6000));
        let p = log_with(&text);
        assert_eq!(last_percent(&p), "37%");
        let _ = std::fs::remove_file(p);
    }
}
