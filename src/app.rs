//! Main window: two-pane translator, Models tab, Settings tab, status bar.

use crate::config::{Backend, Config, EngineVariant, DEFAULT_PROMPT};
use crate::download::{human_bytes, Progress};
use crate::engine::{self, Engine, EngineState};
use crate::hw::{self, HwInfo};
use crate::lang;
use crate::keepfmt;
use crate::llm::{self, LlmEvent};
use crate::models;
use crate::platform;
use crate::update;
use crate::voice::{self, Recorder, Transcriber};
use egui::{Color32, RichText};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Events from background threads (hotkey, tray) to the UI.
pub enum AppEvent {
    Hotkey(Option<String>),
    Show,
    Quit,
}

/// Preset in the "Download any model" box: the 7B model, one click to download.
const DEFAULT_MODEL: &str = "tencent/Hy-MT3-7B-GGUF:Q4_K_M";
/// Where the "Download and Install all needed" job is: step `index` of `total`, and the progress of that step.
#[derive(Default)]
struct DefaultStep {
    index: usize,
    total: usize,
    name: String,
    sub: Option<Arc<Progress>>,
}

/// One thing the "Download all" button installs.
#[derive(Clone)]
enum DefaultItem {
    Engine(EngineVariant),
    BabelDoc,
    Voice,
    Model { repo: &'static str, pattern: &'static str, bytes: u64 },
}

impl DefaultItem {
    fn name(&self) -> String {
        match self {
            DefaultItem::Engine(v) => format!("llama.cpp ({})", v.label()),
            DefaultItem::BabelDoc => "BabelDOC".into(),
            DefaultItem::Voice => "Speech model (voice input)".into(),
            DefaultItem::Model { repo, .. } => repo.to_string(),
        }
    }
    fn bytes(&self) -> u64 {
        match self {
            DefaultItem::Engine(_) => ENGINE_BYTES,
            DefaultItem::BabelDoc => BABELDOC_BYTES,
            DefaultItem::Voice => VOICE_BYTES,
            DefaultItem::Model { bytes, .. } => *bytes,
        }
    }
    /// Whether the item goes to the models folder (true) or to Txyne's data folder (false).
    fn in_models_folder(&self) -> bool {
        matches!(self, DefaultItem::Model { .. })
    }
}

/// The two default language models: (repo, file pattern, is a vision model that needs its mmproj).
/// Ornith's mmproj is fetched together with the model by `models::download_model`.
const BASE_MODELS: [(&str, &str, bool); 2] = [
    ("tencent/Hy-MT3-7B-GGUF", "Q4_K_M", false),
    ("ornith-ai/Ornith-1.5-9B-GGUF", "Q4_K_M", true),
];
/// Approximate download sizes in bytes, used only for the free-space check. Model sizes are the
/// Hugging Face file sizes (Hy-MT3 Q4_K_M 5.15 GB, Ornith Q4_K_M 5.79 GB, Ornith mmproj 0.93 GB);
/// the others are estimates: llama.cpp CPU 28 MB and Vulkan 31 MB, BabelDOC with Python and its
/// layout model and fonts about 0.6 GB, the speech model with ONNX Runtime about 0.72 GB.
const ENGINE_BYTES: u64 = 35_000_000;
const BABELDOC_BYTES: u64 = 600_000_000;
const VOICE_BYTES: u64 = 720_000_000;
const HY_MT3_BYTES: u64 = 5_150_000_000;
const ORNITH_BYTES: u64 = 5_790_000_000;
const MMPROJ_BYTES: u64 = 930_000_000;
/// Free space kept on the disk after the download.
const BASE_SPACE_MARGIN: u64 = 1_000_000_000;
/// Recommended larger model, shown as a hint under the download box.
const RECOMMENDED_LARGE: &str = "tencent/Hy-MT3-30B-A3B-GGUF:Q4_K_M";
/// Vision models (with mmproj) suggested for reading images.
const RECOMMENDED_OCR: [&str; 2] = ["ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M", "empero-ai/Qwythos-9B-v2-GGUF:Q4_K_M"];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Translate,
    Models,
    Settings,
    About,
}

pub struct Shared {
    pub hotkey_id: AtomicU32,
    pub capture_selection: AtomicBool,
}

pub struct TxyneApp {
    cfg: Config,
    tab: Tab,
    ctx: egui::Context,
    events: Receiver<AppEvent>,
    shared: Arc<Shared>,
    hotkeys: Option<GlobalHotKeyManager>,
    current_hotkey: Option<HotKey>,
    hotkey_edit: String,
    hotkey_msg: String,
    tray: Option<tray_icon::TrayIcon>,

    // translation
    input: String,
    output: String,
    /// Source language reported by the model for the current text.
    model_detected: Option<String>,
    tgt_choice: String, // "auto" or code
    detected: Option<lang::Detection>,
    detected_for: String,
    busy: bool,
    phase: String,
    llm_rx: Option<Receiver<LlmEvent>>,
    cancel: Arc<AtomicBool>,
    last_tps: f64,
    last_tokens: u64,
    trans_started: Option<Instant>,
    last_total: Option<Duration>,
    ram_free: u64,
    tray_tx: Sender<AppEvent>,
    tray_misses: u32,
    last_tray_check: Instant,
    last_pair: (String, String),
    error: Option<String>,
    focus_input: bool,
    /// Queue item that goes into the input pane as soon as it is read (a single dropped file).
    pending_select: Option<u64>,
    /// Documents dropped together (two or more), translated one by one.
    queue: Vec<QueuedDoc>,
    next_doc_id: u64,
    /// Index in `queue` of the document being translated now.
    translating: Option<usize>,
    /// Queue item shown in the input and output panes (clicked by its file name).
    selected: Option<usize>,
    /// Extension of the file the current translation came from; decides how Preview shows it.
    output_ext: String,
    show_preview: bool,
    /// A finished row is shown while another file runs (its panes read from the queue, not the live fields).
    peeking: bool,
    /// Stop was pressed and the running jobs are still ending.
    stopping: bool,
    /// Whether a job was running at the last frame; used to end peeking when the queue stops.
    was_working: bool,
    /// The picture of the selected image file shown in the source pane before it is read (text route).
    src_image: Option<(u64, egui::TextureHandle)>,
    /// Stop flag of the file being read (OCR); Stop sets it and the request is dropped.
    read_stop: Arc<AtomicBool>,
    /// Reads started and not yet returned (a stopped read may still be ending).
    read_inflight: usize,
    /// When the latest read started; the reading row shows its elapsed time.
    read_started: Option<Instant>,
    md_cache: egui_commonmark::CommonMarkCache,
    /// "Translate all" is running: start the next pending document when one finishes.
    queue_auto: bool,
    doc_tx: Sender<DocRead>,
    doc_rx: Receiver<DocRead>,
    /// Result of a picture translation (the saved file, or the error).
    pic_tx: Sender<(u64, Result<(Vec<u8>, String), String>)>,
    pic_rx: Receiver<(u64, Result<(Vec<u8>, String), String>)>,
    picture_note: Option<String>,
    /// Pictures of the keep-picture queue items: the picture as dropped and its translation.
    pic_tex: std::collections::HashMap<u64, PicTex>,
    /// File name of the document currently shown in the input field.
    doc_name: Option<String>,
    /// "Save with format" is running: its result (the saved file name, or an error).
    keep_rx: Option<Receiver<Result<String, String>>>,
    /// Source PDF shown on the left of the Translate tab (page pictures).
    pdf_src: Option<crate::pdfview::PdfView>,
    /// Translated PDF from "Save with format", shown on the right.
    pdf_out: Option<crate::pdfview::PdfView>,
    /// Source file that `pdf_out` belongs to.
    /// Translated PDF that the right pane shows: the selected row's `kept` file.
    pdf_out_path: Option<std::path::PathBuf>,
    /// (source, target) of a PDF "Save with format" that is running.
    keep_pending: Option<(std::path::PathBuf, std::path::PathBuf)>,
    /// The file that Translate made: (source, translated file in a temp folder). Save copies it.
    /// Queue item whose file-format translation is running (its result goes to that row).
    keep_item_id: Option<u64>,
    /// Stop of the running file-format job (BabelDOC or the text-layout job).
    keep_cancel: Arc<AtomicBool>,
    /// Stop of the running picture translation.
    pic_cancel: Arc<AtomicBool>,
    /// Progress text of that job, written by its worker thread.
    /// Name of the file the last "Save with format" wrote.
    keep_status: Option<String>,
    /// Source of the last document read or shown. Save suggests its name, also after Clear or pasted text.
    last_source: Option<std::path::PathBuf>,

    // engine & resources
    engine: Arc<Engine>,
    sys: Option<sysinfo::System>,
    last_sys: Instant,
    ram_engine: u64,
    ram_app: u64,

    // models / hardware
    hw: Option<HwInfo>,
    hw_rx: Option<Receiver<HwInfo>>,
    downloads: Vec<(String, Arc<Progress>)>,
    /// The "Download and Install all needed" job: its overall progress and the step it is on.
    default_job: Option<(Arc<Progress>, Arc<Mutex<DefaultStep>>)>,
    /// Why the "Download all" button did not start (not enough free space).
    base_space_note: Option<String>,
    engine_dl: Option<Arc<Progress>>,
    /// BabelDOC install progress (About).
    babel_dl: Option<Arc<Progress>>,
    /// Latest BabelDOC release on PyPI (About).
    babel_check: Check,
    /// Files dropped while BabelDOC is missing: waiting for the user's answer.
    babel_offer: Option<Vec<std::path::PathBuf>>,
    /// The user chose not to install BabelDOC when offered.
    babel_declined: bool,
    /// Remove asked for in About; waiting for the user's confirmation.
    babel_confirm_remove: bool,
    /// Last error of a removal, shown in About.
    babel_remove_error: Option<String>,
    voice_dl: Option<Arc<Progress>>,
    local: Vec<models::LocalModel>,
    custom_repo: String,
    /// (models folder + file, trained context length) — read from the GGUF header once per model.
    ctx_cache: Option<(String, Option<u32>)>,
    logo: Option<egui::TextureHandle>,
    latest_rx: Option<Receiver<Result<update::Release, String>>>,
    latest: Option<Result<update::Release, String>>,
    update_prog: Option<Arc<Progress>>,
    online_rx: Option<Receiver<Result<Vec<models::Suggestion>, String>>>,
    online: Option<Result<Vec<models::Suggestion>, String>>,
    voice_model_edit: String,
    llama_check: Check,
    voice_check: Check,
    api_models: Arc<Mutex<Result<Vec<String>, String>>>,
    api_filter: String,
    confirm_delete: Option<String>,

    // voice
    transcriber: Arc<Transcriber>,
    recorder: Option<Recorder>,
    stt_rx: Option<Receiver<anyhow::Result<String>>>,
    stt_started: Option<Instant>,
    stt_ms: u128,

    quitting: bool,
}

impl TxyneApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        setup_style(&ctx);
        let (doc_tx, doc_rx) = channel();
        let (pic_tx, pic_rx) = channel();

        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    platform::set_hwnd(w.hwnd.get());
                }
            }
        }
        platform::register_toast_app();

        let cfg = Config::load();
        lang::set_extra(&cfg.extra_languages);
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            hotkey_id: AtomicU32::new(0),
            capture_selection: AtomicBool::new(cfg.capture_selection),
        });

        // Global hotkey: handled on the event-loop thread, work moved to a worker.
        {
            let tx = tx.clone();
            let ctx = ctx.clone();
            let shared = shared.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state != HotKeyState::Pressed || e.id != shared.hotkey_id.load(Ordering::SeqCst) {
                    return;
                }
                if platform::is_foreground() {
                    platform::hide_window();
                    return;
                }
                let tx = tx.clone();
                let ctx = ctx.clone();
                let grab = shared.capture_selection.load(Ordering::SeqCst);
                std::thread::spawn(move || {
                    let sel = if grab { platform::grab_selection() } else { None };
                    let _ = tx.send(AppEvent::Hotkey(sel));
                    platform::show_window();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                });
            }));
        }
        let tray = build_tray(tx.clone(), ctx.clone());

        let mut app = Self {
            hotkey_edit: cfg.hotkey.clone(),
            cfg,
            tab: Tab::Translate,
            ctx: ctx.clone(),
            events: rx,
            shared,
            hotkeys: GlobalHotKeyManager::new().ok(),
            current_hotkey: None,
            hotkey_msg: String::new(),
            tray,
            input: String::new(),
            output: String::new(),
            model_detected: None,
            tgt_choice: "auto".into(),
            detected: None,
            detected_for: String::new(),
            busy: false,
            phase: String::new(),
            llm_rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            last_tps: 0.0,
            last_tokens: 0,
            trans_started: None,
            last_total: None,
            ram_free: 0,
            tray_tx: tx.clone(),
            tray_misses: 0,
            last_tray_check: Instant::now(),
            last_pair: (String::new(), String::new()),
            error: None,
            focus_input: true,
            pending_select: None,
            queue: Vec::new(),
            next_doc_id: 1,
            translating: None,
            selected: None,
            output_ext: String::new(),
            show_preview: false,
            peeking: false,
            stopping: false,
            was_working: false,
            src_image: None,
            read_stop: Arc::new(AtomicBool::new(false)),
            read_inflight: 0,
            read_started: None,
            md_cache: egui_commonmark::CommonMarkCache::default(),
            queue_auto: false,
            doc_tx,
            doc_rx,
            pic_tx,
            pic_rx,
            picture_note: None,
            pic_tex: std::collections::HashMap::new(),
            doc_name: None,
            keep_rx: None,
            pdf_src: None,
            pdf_out: None,
            pdf_out_path: None,
            keep_pending: None,
            keep_item_id: None,
            keep_cancel: Arc::new(AtomicBool::new(false)),
            pic_cancel: Arc::new(AtomicBool::new(false)),
            keep_status: None,
            last_source: None,
            engine: Engine::new(),
            sys: sysinfo::System::new().ok(),
            last_sys: Instant::now() - Duration::from_secs(10),
            ram_engine: 0,
            ram_app: 0,
            hw: None,
            hw_rx: None,
            downloads: Vec::new(),
            default_job: None,
            base_space_note: None,
            engine_dl: None,
            babel_dl: None,
            babel_check: Check::default(),
            babel_offer: None,
            babel_declined: false,
            babel_confirm_remove: false,
            babel_remove_error: None,
            voice_dl: None,
            local: models::local_models(),
            custom_repo: DEFAULT_MODEL.into(),
            ctx_cache: None,
            logo: None,
            latest_rx: None,
            latest: None,
            update_prog: None,
            online_rx: None,
            online: None,
            voice_model_edit: String::new(),
            llama_check: Check::default(),
            voice_check: Check::default(),
            api_models: Arc::new(Mutex::new(Ok(Vec::new()))),
            api_filter: String::new(),
            confirm_delete: None,
            transcriber: Transcriber::new(),
            recorder: None,
            stt_rx: None,
            stt_started: None,
            stt_ms: 0,
            quitting: false,
        };
        app.voice_model_edit = app.cfg.voice_model.clone();
        app.apply_hotkey();
        app.check_update();
        if app.cfg.voice_enabled && app.cfg.voice_preload && voice::is_installed(&app.cfg.voice_model) {
            let (t, spec) = (app.transcriber.clone(), app.cfg.voice_model.clone());
            std::thread::spawn(move || {
                let _ = t.load(&spec);
            });
        }
        if app.cfg.start_hidden {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        app
    }

    fn apply_hotkey(&mut self) {
        let Some(mgr) = &self.hotkeys else {
            self.hotkey_msg = "Global hotkeys unavailable".into();
            return;
        };
        if let Some(old) = self.current_hotkey.take() {
            let _ = mgr.unregister(old);
        }
        match self.cfg.hotkey.parse::<HotKey>() {
            Ok(hk) => match mgr.register(hk) {
                Ok(()) => {
                    self.shared.hotkey_id.store(hk.id(), Ordering::SeqCst);
                    self.current_hotkey = Some(hk);
                    self.hotkey_msg = format!("Active: {}", self.cfg.hotkey);
                }
                Err(e) => self.hotkey_msg = format!("Cannot register (in use?): {e}"),
            },
            Err(e) => self.hotkey_msg = format!("Invalid hotkey: {e}"),
        }
    }

    fn save(&self) {
        self.cfg.save();
        self.shared.capture_selection.store(self.cfg.capture_selection, Ordering::SeqCst);
    }

    // ------------------------------------------------------------ translation

    fn source_code(&self) -> String {
        if !self.cfg.auto_detect {
            return self.cfg.source_lang.clone();
        }
        if let Some(m) = &self.model_detected {
            return m.clone();
        }
        self.detected.as_ref().map(|d| d.code.to_string()).unwrap_or_default()
    }

    fn target_code(&self) -> String {
        if self.tgt_choice != "auto" {
            return self.tgt_choice.clone();
        }
        let src = self.source_code();
        lang::smart_target(&src, &self.cfg.primary_lang, &self.cfg.secondary_lang)
    }

    /// A dropped PDF while BabelDOC is missing waits for the user's answer; anything else starts at once.
    fn offer_or_start(&mut self, ctx: &egui::Context, paths: Vec<std::path::PathBuf>) {
        let has_pdf = paths.iter().any(|p| is_pdf(p));
        if has_pdf && !crate::babeldoc::ready() && !self.babel_declined {
            match self.babel_offer.as_mut() {
                Some(list) => list.extend(paths),
                None => self.babel_offer = Some(paths),
            }
            return;
        }
        self.start_documents(ctx, paths);
    }

    /// Asks once whether to install BabelDOC for PDF layout. Yes installs it and then starts the files.
    fn ui_babel_offer(&mut self, ctx: &egui::Context) {
        if self.babel_offer.is_none() {
            return;
        }
        let installing = self.babel_dl.as_ref().is_some_and(|p| !p.finished.load(Ordering::Relaxed));
        let failed = self.babel_dl.as_ref().and_then(|p| p.error());
        if crate::babeldoc::ready() {
            // Installed (now or earlier): the waiting files go on.
            if let Some(paths) = self.babel_offer.take() {
                self.start_documents(ctx, paths);
            }
            return;
        }
        let mut answer: Option<bool> = None; // Some(true) = install, Some(false) = not now
        egui::Window::new("PDF with layout")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("A PDF was dropped in. Txyne can translate PDFs and keep their layout (pictures, tables, columns) with BabelDOC.");
                ui.label(RichText::new("BabelDOC is a separate download, a few hundred MB, needed only once. It runs on your computer.").weak().small());
                ui.add_space(8.0);
                if installing {
                    if let Some(p) = &self.babel_dl {
                        bar(ui, p.fraction(), 360.0, p.label());
                    }
                    return;
                }
                if let Some(e) = &failed {
                    err_label(ui, e);
                }
                ui.horizontal(|ui| {
                    if ui.button(if failed.is_some() { "Try again" } else { "Download BabelDOC" }).clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Not now, translate without layout").clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => self.start_babel_install(),
            Some(false) => {
                self.babel_declined = true;
                if let Some(paths) = self.babel_offer.take() {
                    self.start_documents(ctx, paths);
                }
            }
            None => {}
        }
    }

    /// Update or Rollback of BabelDOC to `to`, in the background, like the install.
    fn start_babel_switch(&mut self, to: String) {
        let p = Progress::new("Starting…");
        self.babel_dl = Some(p.clone());
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let p2 = p.clone();
            let h = std::thread::spawn(move || crate::babeldoc::switch(p2, to));
            while !h.is_finished() {
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(250));
            }
            ctx.request_repaint();
        });
    }

    fn start_babel_install(&mut self) {
        let p = Progress::new("Starting…");
        self.babel_dl = Some(p.clone());
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let p2 = p.clone();
            let h = std::thread::spawn(move || crate::babeldoc::install(p2));
            while !h.is_finished() {
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(250));
            }
            ctx.request_repaint();
        });
    }

    /// Files dropped on the window. One file goes into the input field; several go into the queue.
    fn start_documents(&mut self, ctx: &egui::Context, paths: Vec<std::path::PathBuf>) {
        self.tab = Tab::Translate;
        self.error = None;
        // Every dropped file goes into the list. A single file is also shown in the input pane once read.
        let single = paths.len() == 1;
        for path in paths {
            let id = self.next_doc_id;
            self.next_doc_id += 1;
            self.last_source = Some(path.clone());
            // Pictures and scanned PDFs (no text layer) are read only when Translate runs: no OCR while dropping.
            let scan = is_pdf(&path) && !crate::pdfkeep::has_text_layer(&path);
            let picture = crate::docs::is_image(&path) || scan;
            if self.cfg.keep_picture && picture {
                self.add_picture_item(ctx, id, &path);
                if single {
                    self.selected = Some(self.queue.len() - 1);
                }
                continue;
            }
            if single {
                self.pending_select = Some(id);
            }
            self.queue.push(QueuedDoc {
                id,
                source: path.clone(),
                name: file_name(&path),
                status: if picture { DocStatus::Ready } else { DocStatus::Reading },
                text: String::new(),
                output: String::new(),
                target: String::new(),
                picture_mode: false,
                picture: None,
                needs_read: picture,
                translate_after_read: false,
                kept: None,
                started: None,
                took: None,
            });
            if picture {
                if single {
                    self.select_queue_item(self.queue.len() - 1);
                }
            } else {
                self.spawn_read(ctx, id, path);
            }
        }
    }

    /// Keep-picture item: a picture (or a scanned PDF) that Translate turns into a translated copy in its own layout.
    fn add_picture_item(&mut self, ctx: &egui::Context, id: u64, path: &std::path::Path) {
        if let Ok(im) = image::open(path) {
            let rgb = im.to_rgb8();
            let ci = egui::ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw());
            let src = ctx.load_texture("picture-source", ci, egui::TextureOptions::LINEAR);
            self.pic_tex.insert(id, PicTex { src, out: None });
        }
        self.queue.push(QueuedDoc {
            id,
            source: path.to_path_buf(),
            name: file_name(path),
            status: DocStatus::Ready,
            text: String::new(),
            output: String::new(),
            target: String::new(),
            picture_mode: true,
            picture: None,
            needs_read: false,
            translate_after_read: false,
            kept: None,
            started: None,
            took: None,
        });
    }

    fn spawn_picture(&self, ctx: &egui::Context, id: u64, path: std::path::PathBuf, cancel: Arc<AtomicBool>) {
        // Its result is the picture as PNG bytes and the target language code.
        let tx = self.pic_tx.clone();
        let ctx = ctx.clone();
        let cfg = self.cfg.clone();
        let engine = self.engine.clone();
        std::thread::spawn(move || {
            crate::llm::set_stop_flag(cancel.clone());
            crate::ocr::start_clock();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| translate_picture(&path, &cfg, &engine, &cancel)))
                .unwrap_or_else(|p| {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "unknown error".into());
                    log::error!("picture: panic: {msg}");
                    Err(format!("internal error: {msg}"))
                });
            crate::ocr::stop_clock();
            if let Err(e) = &result {
                log::error!("picture: failed: {e}");
            }
            let _ = tx.send((id, result));
            ctx.request_repaint();
        });
    }

    fn spawn_read(&mut self, ctx: &egui::Context, id: u64, path: std::path::PathBuf) {
        let tx = self.doc_tx.clone();
        let ctx = ctx.clone();
        let cfg = self.cfg.clone();
        let engine = self.engine.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.read_stop = stop.clone();
        self.read_inflight += 1;
        self.read_started = Some(Instant::now());
        std::thread::spawn(move || {
            crate::llm::set_stop_flag(stop);
            crate::ocr::set_note("");
            let result = read_document(&path, &cfg, &engine);
            crate::ocr::set_note("");
            let _ = tx.send(DocRead { id, result });
            ctx.request_repaint();
        });
    }

    /// Saves the translation on screen. For one queued document the file goes next to its source.
    /// Empties the input, output and file name, as the Clear button does.
    fn clear_input(&mut self) {
        self.input.clear();
        self.output.clear();
        self.doc_name = None;
        self.error = None;
    }

    /// Asks for a file name, then translates the document again in its own format and writes it there.
    /// Runs one KeepJob on a worker thread; the result comes back through `keep_rx`.
    #[allow(clippy::too_many_arguments)]
    fn spawn_keep_job(
        &mut self,
        ctx: &egui::Context,
        source: std::path::PathBuf,
        dst: std::path::PathBuf,
        sample: String,
        fixed_src: Option<String>,
        fixed_tgt: Option<String>,
        hint: String,
    ) {
        self.error = None;
        self.keep_status = None;
        self.keep_pending = Some((source.clone(), dst.clone()));
        self.keep_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.keep_cancel.clone();
        let (tx, rx) = channel();
        self.keep_rx = Some(rx);
        let cfg = self.cfg.clone();
        let engine = self.engine.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            crate::llm::set_stop_flag(cancel.clone());
            let job = KeepJob {
                cfg: &cfg,
                engine: &engine,
                source: &source,
                dst: &dst,
                sample: &sample,
                fixed_src,
                fixed_tgt,
                hint: &hint,
                cancel: &cancel,
            };
            crate::ocr::start_clock();
            let result = job.run(&ctx).map(|_| file_name(&dst));
            crate::ocr::stop_clock();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    /// The "Keep formatting in translated pictures" option is read when a row is translated, not only when it was dropped.
    /// A picture row turns into a text row when the option is off, and a text row of a picture turns into a picture row when it is on.
    /// The old result of the row is dropped in both directions.
    fn sync_picture_mode(&mut self, ctx: &egui::Context, i: usize) {
        let Some(d) = self.queue.get(i) else { return };
        if d.status == DocStatus::Translating {
            return;
        }
        let id = d.id;
        let path = d.source.clone();
        let is_picture = crate::docs::is_image(&path) || (is_pdf(&path) && !crate::pdfkeep::has_text_layer(&path));
        if !is_picture {
            return;
        }
        if self.cfg.keep_picture {
            if !d.picture_mode {
                if let Ok(im) = image::open(&path) {
                    let rgb = im.to_rgb8();
                    let ci = egui::ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw());
                    let src = ctx.load_texture("picture-source", ci, egui::TextureOptions::LINEAR);
                    self.pic_tex.insert(id, PicTex { src, out: None });
                }
                let d = &mut self.queue[i];
                d.picture_mode = true;
                d.picture = None;
                d.kept = None;
                d.text.clear();
                d.output.clear();
                d.target.clear();
                d.needs_read = false;
                d.translate_after_read = false;
                d.status = DocStatus::Ready;
            }
        } else if d.picture_mode {
            self.pic_tex.remove(&id);
            let d = &mut self.queue[i];
            d.picture_mode = false;
            d.picture = None;
            d.kept = None;
            d.text.clear();
            d.output.clear();
            d.target.clear();
            d.needs_read = true;
            d.translate_after_read = false;
            d.status = DocStatus::Ready;
        }
    }

    /// Translate button: a file in the list is translated as that file (see start_queue_item);
    /// typed text, or no file, goes through the text pipeline.
    fn translate_clicked(&mut self, ctx: &egui::Context) {
        // One file at a time: while a job runs, the button is Stop, and nothing else starts.
        if self.working() {
            return;
        }
        if let Some(i) = self.selected {
            self.sync_picture_mode(ctx, i);
            if let Some(d) = self.queue.get(i) {
                let typed = !self.input.trim().is_empty() && self.input != d.text;
                if !d.picture_mode && d.can_translate() && !typed {
                    self.start_queue_item(i);
                    return;
                }
            }
        }
        self.start_translation();
    }

    /// Translates queue item `i` into a file in its own format, in a temp folder. Its result comes back in poll_misc.
    fn start_keep_item(&mut self, i: usize) {
        let ctx = self.ctx.clone();
        let (id, source, sample) = (self.queue[i].id, self.queue[i].source.clone(), self.queue[i].text.clone());
        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "translation".into());
        let fixed_src = (!self.cfg.auto_detect).then(|| self.cfg.source_lang.clone());
        let fixed_tgt = (self.tgt_choice != "auto").then(|| self.tgt_choice.clone());
        let tgt = fixed_tgt.clone().unwrap_or_else(|| self.target_code());
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("txyne-keep-{id}-{stamp}"));
        if std::fs::create_dir_all(&dir).is_err() {
            self.queue[i].status = DocStatus::TranslateFailed("Cannot create a folder for the translated file".into());
            self.advance_queue();
            return;
        }
        let ext = ext_of(&source);
        let dst = dir.join(format!("{stem}.translated_{}.{ext}", tgt.to_uppercase()));
        let hint = self.detected.as_ref().map(|d| d.code.to_string()).unwrap_or_default();
        self.queue[i].status = DocStatus::Translating;
        self.queue[i].kept = None;
        self.keep_item_id = Some(id);
        self.selected = Some(i);
        self.spawn_keep_job(&ctx, source, dst, sample, fixed_src, fixed_tgt, hint);
    }

    /// Save of a translated file: copies the file the queue made to the chosen place, in its own format.
    fn save_made_file(source: &std::path::Path, made: &std::path::Path) -> Result<(), String> {
        let name = made.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "translation".into());
        let ext = ext_of(made);
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(name)
            .add_filter(ext.to_uppercase(), std::slice::from_ref(&ext));
        if let Some(dir) = source.parent().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(dst) = dialog.save_file() else { return Ok(()) };
        std::fs::copy(made, &dst).map(|_| ()).map_err(|e| format!("Cannot save {}: {e}", dst.display()))
    }

    fn save_current_translation(&mut self) {
        // One queued document: its own name. Otherwise (typed or pasted text) the last document's name.
        let source = match self.queue.as_slice() {
            [only] => only.source.clone(),
            [] => self.last_source.clone().unwrap_or_else(|| std::path::PathBuf::from("translation")),
            _ => std::path::PathBuf::from(self.doc_name.clone().unwrap_or_else(|| "translation".into())),
        };
        let text = self.output.clone();
        let target = self.last_pair.1.clone();
        if let Err(e) = save_translation(&source, &text, &target) {
            self.error = Some(e);
        }
    }

    /// Shows a queue item: its text in the input pane and its translation (if any) in the output pane.
    fn select_queue_item(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        if self.working() {
            // While a file runs, a finished row can be shown beside it, and the running row shows its live progress.
            // The running translation's own fields are left alone.
            self.selected = Some(i);
            self.peeking = self.queue[i].status != DocStatus::Translating;
            return;
        }
        let d = &self.queue[i];
        self.input = d.text.clone();
        self.output = d.output.clone();
        self.doc_name = Some(d.name.clone());
        self.error = None;
        self.selected = Some(i);

        self.output_ext = output_ext_for(&d.name);
    }

    /// Translates queue item `i` by handing its text to the normal translation pipeline.
    fn start_queue_item(&mut self, i: usize) {
        if self.working() || i >= self.queue.len() {
            return;
        }
        let ctx = self.ctx.clone();
        // A finished row the user is looking at stays on screen while the next file runs.
        if !self.peeking {
            self.selected = Some(i);
        }
        self.sync_picture_mode(&ctx, i);
        if self.queue[i].picture_mode {
            let id = self.queue[i].id;
            self.translate_picture_item(&ctx, id);
            return;
        }
        if self.queue[i].needs_read {
            // OCR runs now, when translation is asked for, not while the files are dropped.
            self.queue[i].needs_read = false;
            self.queue[i].translate_after_read = true;
            self.queue[i].status = DocStatus::Reading;
            let (id, path) = (self.queue[i].id, self.queue[i].source.clone());
            self.spawn_read(&ctx, id, path);
            return;
        }
        if keep_capable(&self.queue[i]) {
            self.start_keep_item(i);
            return;
        }
        self.input = self.queue[i].text.clone();
        self.doc_name = Some(self.queue[i].name.clone());
        self.last_source = Some(self.queue[i].source.clone());
        self.queue[i].status = DocStatus::Translating;
        self.translating = Some(i);
        self.start_translation();
        if !self.busy {
            self.translating = None;
            self.queue[i].status = DocStatus::TranslateFailed("Nothing to translate".into());
            self.advance_queue();
        }
    }

    /// "Translate all": starts the next waiting item, once nothing else is being read or translated.
    /// A failed item is shown with its error, and the next one goes on.
    /// A translation or a file-format job is running.
    fn working(&self) -> bool {
        any_job_running(self.busy, self.keep_rx.is_some(), self.queue.iter().map(|d| &d.status), self.read_inflight)
    }

    /// Stop: every job stops at its next check, and a file being read goes back to Ready. Late results are dropped.
    fn stop_all(&mut self) {
        self.stopping = true;
        self.cancel.store(true, Ordering::Relaxed);
        self.keep_cancel.store(true, Ordering::Relaxed);
        self.pic_cancel.store(true, Ordering::Relaxed);
        self.read_stop.store(true, Ordering::Relaxed);
        self.queue_auto = false;
        for d in self.queue.iter_mut().filter(|d| d.status == DocStatus::Reading) {
            d.status = DocStatus::Ready;
            d.needs_read = true;
            d.translate_after_read = false;
        }
    }

    /// A file is being read (OCR or text extraction).
    fn reading(&self) -> bool {
        self.read_inflight > 0 || self.queue.iter().any(|d| d.status == DocStatus::Reading)
    }

    fn advance_queue(&mut self) {
        if !self.queue_auto {
            return;
        }
        if self.working() || self.queue.iter().any(|d| matches!(d.status, DocStatus::Reading | DocStatus::Translating)) {
            return;
        }
        match self.queue.iter().position(|d| d.is_pending()) {
            Some(next) => self.start_queue_item(next),
            None => self.queue_auto = false,
        }
    }

    /// Called when one translation ends: stores the result on its queue item and goes on if "Translate all" runs.
    fn finish_queue_item(&mut self) {
        let Some(i) = self.translating.take() else { return };
        if self.cancel.load(Ordering::Relaxed) {
            // Stopped by the user: the row is ready again, with no partial result, and Translate all stops.
            self.queue[i].status = DocStatus::Ready;
            self.queue[i].output.clear();
            self.queue_auto = false;
            return;
        }
        match self.error.clone() {
            Some(e) => {
                self.queue[i].status = DocStatus::TranslateFailed(e);
            }
            None => {
                self.queue[i].output = self.output.clone();
                self.queue[i].target = self.last_pair.1.clone();
                self.queue[i].status = DocStatus::Done;
            }
        }
        self.advance_queue();
    }

    /// Preview of the translation in its original format: Markdown is rendered, HTML opens in the browser
    /// with scripts blocked, other formats show the text as it is.
    fn ui_preview(&mut self, ctx: &egui::Context) {
        if !self.show_preview {
            return;
        }
        let mut open = true;
        // A finished row shown while another file runs previews its own name and translation.
        let (ext, text, name) = match self.peek_row() {
            Some(d) => (output_ext_for(&d.name), d.output.clone(), Some(d.name.clone())),
            None => (self.output_ext.clone(), self.output.clone(), self.doc_name.clone()),
        };
        let stem = name
            .as_deref()
            .and_then(|n| std::path::Path::new(n).file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "translation".into());
        let mut browser_error: Option<String> = None;
        egui::Window::new("Preview")
            .open(&mut open)
            .default_size([560.0, 480.0])
            .resizable(true)
            .show(ctx, |ui| match ext.as_str() {
                "md" | "markdown" => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui_commonmark::CommonMarkViewer::new().show(ui, &mut self.md_cache, &text);
                    });
                }
                "html" | "htm" | "xhtml" => {
                    ui.label(RichText::new("HTML opens in your web browser, the way it looks on a web page. Scripts are switched off.").weak().small());
                    if ui.button("Open in browser").clicked() {
                        browser_error = crate::docs::open_html_preview(&text).err();
                    }
                }
                e if crate::export::can_export(e) => {
                    ui.label(RichText::new(format!("The reader can write .{e} files, so Preview saves the translation as a .{e} file and opens it in the program for that format.")).weak().small());
                    if ui.button(format!("Open as .{e}")).clicked() {
                        browser_error = crate::export::write_preview(e, &stem, &text)
                            .map_err(|err| format!("{err:#}"))
                            .and_then(|path| crate::docs::open_file(&path))
                            .err();
                    }
                }
                _ => {
                    ui.label(RichText::new("This format has no formatting in the reader, so the text is shown as it is.").weak().small());
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(&text);
                    });
                }
            });
        if let Some(e) = browser_error {
            self.error = Some(e);
        }
        if !open {
            self.show_preview = false;
        }
    }

    /// Placeholder of the right pane: the same wording for text, PDF and picture files.
    fn pane_hint(&self) -> &'static str {
        if self.working() || self.busy {
            "Translating…"
        } else {
            "Press Translate. The translation appears here."
        }
    }

    /// The finished row shown while another file runs, if the user picked one.
    fn peek_index(&self) -> Option<usize> {
        if !self.working() || !self.peeking {
            return None;
        }
        self.selected.filter(|&i| self.queue.get(i).is_some_and(|d| d.status != DocStatus::Translating))
    }

    fn peek_row(&self) -> Option<&QueuedDoc> {
        self.peek_index().and_then(|i| self.queue.get(i))
    }

    /// The translation the output pane shows: the peeked row's, or the live one.
    fn shown_output(&self) -> &str {
        match self.peek_row() {
            Some(d) => d.output.as_str(),
            None => self.output.as_str(),
        }
    }

    /// Saves queue item `i` as its own file: a picture as PNG, a file in its own format, or its text.
    fn save_queue_item(&mut self, i: usize) {
        let d = &self.queue[i];
        let result = if let Some(png) = d.picture.clone() {
            save_picture(&d.source, &png, &d.target)
        } else if let Some(made) = d.kept.clone() {
            Self::save_made_file(&d.source, &made)
        } else {
            save_translation(&d.source, &d.output, &d.target)
        };
        if let Err(e) = result {
            self.error = Some(e);
        }
    }

    /// The selected row when its translation is a file or a picture (not plain text).
    fn selected_result_row(&self) -> Option<&QueuedDoc> {
        self.selected
            .and_then(|i| self.queue.get(i))
            .filter(|d| d.kept.is_some() || d.picture.is_some())
    }

    /// Opens the selected row's translation as it will be saved, from a temporary copy, in the program for its type.
    /// Nothing is written to the user's files. HTML keeps its script protection.
    fn open_result_preview(&self) -> Result<(), String> {
        let d = self.selected_result_row().ok_or_else(|| "Nothing to preview".to_string())?;
        let dir = std::env::temp_dir().join("txyne-preview");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Preview folder: {e}"))?;
        let path = if let Some(k) = &d.kept {
            let name = k.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "translation".into());
            let p = dir.join(name);
            std::fs::copy(k, &p).map_err(|e| format!("Preview could not copy the translation: {e}"))?;
            p
        } else {
            let png = d.picture.as_deref().unwrap_or_default();
            let stem = d.source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
            let p = dir.join(format!("{stem}-{}.png", d.target));
            std::fs::write(&p, png).map_err(|e| format!("Preview could not write the picture: {e}"))?;
            p
        };
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "html" | "htm" | "xhtml") {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("Preview could not read the translation: {e}"))?;
            return crate::docs::open_html_preview(&text);
        }
        crate::docs::open_file(&path)
    }

    /// Translates the keep-picture queue item `id` in the background; its result comes back in `poll_misc`.
    fn translate_picture_item(&mut self, ctx: &egui::Context, id: u64) {
        let Some(d) = self.queue.iter_mut().find(|d| d.id == id) else { return };
        d.status = DocStatus::Translating;
        d.picture = None;
        let path = d.source.clone();
        self.pic_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.pic_cancel.clone();
        self.spawn_picture(ctx, id, path, cancel);
    }

    fn start_translation(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        self.output_ext = output_ext_for(self.doc_name.as_deref().unwrap_or(""));
        self.update_detection();
        // Quick local guess – used as fallback if the model cannot tell.
        let hint = self.detected.as_ref().map(|d| d.code.to_string()).unwrap_or_default();
        let local_sure = self
            .detected
            .as_ref()
            .filter(|d| d.confidence >= 0.9)
            .map(|d| d.code.to_string());
        let fixed_src = (!self.cfg.auto_detect).then(|| self.cfg.source_lang.clone());
        let fixed_tgt = (self.tgt_choice != "auto").then(|| self.tgt_choice.clone());

        self.output.clear();
        self.error = None;
        self.busy = true;
        self.trans_started = Some(Instant::now());
        self.model_detected = None;
        self.last_pair = (self.source_code(), self.target_code());
        self.cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        self.llm_rx = Some(rx);
        let cfg = self.cfg.clone();
        let engine = self.engine.clone();
        let cancel = self.cancel.clone();
        let ctx = self.ctx.clone();
        self.phase = match cfg.backend {
            Backend::Local => "Starting engine…".into(),
            Backend::Api => "Translating…".into(),
        };
        std::thread::spawn(move || {
            crate::llm::set_stop_flag(cancel.clone());
            let (base, key, model) = match cfg.backend {
                Backend::Api => (cfg.api_url.clone(), cfg.api_key.clone(), cfg.api_model.clone()),
                Backend::Local => {
                    ctx.request_repaint();
                    if let Err(e) = engine.ensure_running(&cfg) {
                        let _ = tx.send(LlmEvent::Error(e.to_string()));
                        ctx.request_repaint();
                        return;
                    }
                    (Engine::base_url(&cfg), String::new(), cfg.local_model.clone())
                }
            };
            // 1) Source language: fixed by the user, or asked from the model.
            let src = match fixed_src {
                Some(s) => s,
                None => {
                    let all = lang::all();
                    let codes: Vec<&str> = all.iter().map(|l| l.0.as_str()).collect();
                    // A confident local guess (whatlang over the whole text) is decided without the model.
                    // Otherwise the model answers, and the local guess is the fallback.
                    let s = match &local_sure {
                        Some(code) => code.clone(),
                        None => {
                            let sample: String = text.chars().take(1500).collect();
                            llm::detect_language(&base, &key, &model, &sample, &codes)
                                .unwrap_or_else(|_| hint.clone())
                        }
                    };
                    let _ = tx.send(LlmEvent::Detected(s.clone()));
                    ctx.request_repaint();
                    s
                }
            };
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(LlmEvent::Error("cancelled".into()));
                return;
            }
            // 2) Target: fixed or smart pair.
            let tgt = fixed_tgt
                .unwrap_or_else(|| lang::smart_target(&src, &cfg.primary_lang, &cfg.secondary_lang));
            let src_name = if src.is_empty() { "the source language".to_string() } else { lang::name(&src).to_string() };
            let system = cfg
                .system_prompt
                .replace("{source}", &src_name)
                .replace("{target}", &lang::name(&tgt));
            let template = llm::Request {
                base_url: base,
                api_key: key,
                model,
                system,
                user: String::new(),
                temperature: cfg.temperature,
            };
            let c2 = ctx.clone();
            llm::translate_chunks(template, &text, tx, cancel, move || c2.request_repaint(), true);
            engine.touch();
        });
    }

    fn poll_translation(&mut self) {
        let Some(rx) = &self.llm_rx else { return };
        let mut finished = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                LlmEvent::Detected(code) => {
                    self.model_detected = Some(code);
                    self.last_pair = (self.source_code(), self.target_code());
                    self.phase = "Translating…".into();
                }
                LlmEvent::Token(t) => {
                    if self.output.is_empty() {
                        self.output.push_str(t.trim_start());
                    } else {
                        self.output.push_str(&t);
                    }
                    self.phase = "Translating…".into();
                }
                LlmEvent::Done { tokens_per_sec, tokens } => {
                    self.last_tps = tokens_per_sec;
                    self.last_tokens = tokens;
                    self.last_total = self.trans_started.map(|t| t.elapsed());
                    self.output = self.output.trim_end().to_string();
                    finished = true;
                    self.notify_done();
                }
                LlmEvent::Error(e) => {
                    log::error!("translation failed: {e}");
                    self.error = Some(e);
                    finished = true;
                }
            }
        }
        if finished {
            self.busy = false;
            self.llm_rx = None;
            self.phase.clear();
            self.finish_queue_item();
        } else if self.busy && matches!(self.engine.state(), EngineState::Loading(_)) {
            self.phase = "Loading model into RAM…".into();
        }
    }

    fn notify_done(&self) {
        if !self.cfg.notify_on_done || self.output.is_empty() {
            return;
        }
        if self.cfg.notify_only_background && platform::is_foreground() {
            return;
        }
        let (s, t) = &self.last_pair;
        let title = format!(
            "Txyne · {} → {}",
            if s.is_empty() { "?".to_string() } else { s.to_uppercase() },
            t.to_uppercase()
        );
        let mut body: String = self.output.chars().take(180).collect();
        if self.output.chars().count() > 180 {
            body.push('…');
        }
        platform::notify(&title, &body);
    }

    fn update_detection(&mut self) {
        if self.detected_for != self.input {
            if !self.busy {
                self.model_detected = None;
            }
            self.detected = lang::detect(&self.input);
            self.detected_for = self.input.clone();
        }
    }

    // ------------------------------------------------------------ background

    fn handle_events(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                AppEvent::Hotkey(sel) => {
                    self.tab = Tab::Translate;
                    self.focus_input = true;
                    if let Some(s) = sel {
                        self.input = s;
                        if self.cfg.auto_translate_on_hotkey && !self.working() {
                            self.start_translation();
                        }
                    }
                }
                AppEvent::Show => {
                    self.focus_input = true;
                }
                AppEvent::Quit => {
                    self.quitting = true;
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn refresh_resources(&mut self) {
        if self.last_sys.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_sys = Instant::now();
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
        let me = Pid::from_u32(std::process::id());
        let mut pids = vec![me];
        let eng = self.engine.pid().map(Pid::from_u32);
        if let Some(p) = eng {
            pids.push(p);
        }
        if let Some(sys) = self.sys.as_mut() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pids),
                true,
                ProcessRefreshKind::nothing().with_memory(),
            );
            self.ram_app = sys.process(me).map(|p| p.memory()).unwrap_or(0);
            self.ram_engine = eng.and_then(|p| sys.process(p)).map(|p| p.memory()).unwrap_or(0);
            sys.refresh_memory();
            self.ram_free = sys.available_memory();
        }
        self.engine.tick(&self.cfg);
    }

    fn check_update(&mut self) {
        let (tx, rx) = channel();
        self.latest_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::latest().map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }

    fn poll_misc(&mut self) {
        let ctx = self.ctx.clone();
        while let Ok((id, res)) = self.pic_rx.try_recv() {
            match res {
                Ok((png, tgt)) => {
                    if let (Ok(im), Some(pt)) = (image::load_from_memory(&png), self.pic_tex.get_mut(&id)) {
                        let rgb = im.to_rgb8();
                        let ci = egui::ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw());
                        pt.out = Some(ctx.load_texture("picture-result", ci, egui::TextureOptions::LINEAR));
                    }
                    if let Some(d) = self.queue.iter_mut().find(|d| d.id == id) {
                        d.picture = Some(png);
                        d.target = tgt;
                        d.status = DocStatus::Done;
                    }
                    // A translated scanned PDF is shown on the right, as the PDF made by Save with format.
                    let pdf = self
                        .queue
                        .iter()
                        .find(|d| d.id == id)
                        .filter(|d| is_pdf(&d.source))
                        .map(|d| (d.source.clone(), d.target.clone(), d.picture.clone()));
                    if let Some((src, tgt, Some(bytes))) = pdf {
                        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or_default();
                        let dir = std::env::temp_dir().join(format!("txyne-picture-out-{stamp}"));
                        let dst = dir.join(format!("{stem}-{tgt}.pdf"));
                        if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&dst, &bytes).is_ok() {
                            if let Some(d) = self.queue.iter_mut().find(|d| d.id == id) {
                                d.kept = Some(dst);
                            }
                        }
                    }
                }
                Err(e) if e.to_lowercase().contains("cancel") => {
                    log::info!("Picture translation stopped");
                    self.queue_auto = false;
                    if let Some(d) = self.queue.iter_mut().find(|d| d.id == id) {
                        d.status = DocStatus::Ready;
                    }
                }
                Err(e) => {
                    if let Some(d) = self.queue.iter_mut().find(|d| d.id == id) {
                        d.status = DocStatus::TranslateFailed(e);
                    }
                }
            }
            self.advance_queue();
        }
        let finished = self.keep_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(result) = finished {
            self.keep_rx = None;
            let item = self.keep_item_id.take();
            let pending = self.keep_pending.take();
            match result {
                Ok(name) => {
                    log::info!("Translation file written: {name}");
                    // A file on a list row shows Done on the row; a single file without one gets the word here.
                    self.keep_status = if item.is_some() { None } else { Some("Done".to_string()) };
                    self.error = None;
                    if let (Some(id), Some((_src, dst))) = (item, pending) {
                        // A removed row (Remove or Clear during the run) drops its result.
                        if let Some(i) = self.queue.iter().position(|d| d.id == id) {
                            self.queue[i].kept = Some(dst);
                            self.queue[i].status = DocStatus::Done;
                        }
                    }
                }
                Err(e) if e.to_lowercase().contains("cancel") => {
                    // Stopped by the user: the row is ready again, and Translate all does not go on.
                    log::info!("Translation to the file's own format stopped");
                    self.keep_status = None;
                    self.queue_auto = false;
                    if let Some(i) = item.and_then(|id| self.queue.iter().position(|d| d.id == id)) {
                        self.queue[i].status = DocStatus::Ready;
                        self.queue[i].kept = None;
                    }
                }
                Err(e) => {
                    log::error!("Translation to the file's own format failed: {e}");
                    self.keep_status = None;
                    match item {
                        Some(id) => {
                            if let Some(i) = self.queue.iter().position(|d| d.id == id) {
                                self.queue[i].status = DocStatus::TranslateFailed(e);
                            }
                        }
                        None => self.error = Some(e),
                    }
                }
            }
            self.advance_queue();
        }
        while let Ok(msg) = self.doc_rx.try_recv() {
            self.read_inflight = self.read_inflight.saturating_sub(1);
            if self.read_inflight == 0 {
                self.read_started = None;
            }
            let id = msg.id;
            let mut translate_now = false;
            // A read that was stopped (the row went back to Ready) is dropped when its result comes.
            if self.queue.iter().any(|d| d.id == id && d.status != DocStatus::Reading) {
                continue;
            }
            if let Some(d) = self.queue.iter_mut().find(|d| d.id == id) {
                translate_now = std::mem::take(&mut d.translate_after_read);
                match msg.result {
                    Ok(text) => {
                        d.text = text;
                        d.status = DocStatus::Ready;
                    }
                    Err(e) => d.status = DocStatus::ReadFailed(e),
                }
            }
            if translate_now {
                if let Some(i) = self.queue.iter().position(|d| d.id == id && d.status == DocStatus::Ready) {
                    self.start_queue_item(i);
                }
            }
            // A file that failed to read must not stop "Translate all": the next one goes on.
            self.advance_queue();
            if self.pending_select == Some(id) {
                self.pending_select = None;
                if let Some(i) = self.queue.iter().position(|d| d.id == id) {
                    if self.queue[i].status == DocStatus::Ready {
                        self.select_queue_item(i);
                        self.focus_input = true;
                    }
                }
            }
        }
        if let Some(rx) = &self.latest_rx {
            if let Ok(r) = rx.try_recv() {
                self.latest = Some(r);
                self.latest_rx = None;
            }
        }
        if self.update_prog.as_ref().map(|p| p.finished.load(Ordering::Relaxed)).unwrap_or(false) {
            // New exe is already running (or about to) – quit this instance.
            self.update_prog = None;
            self.quitting = true;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if let Some(rx) = &self.online_rx {
            if let Ok(r) = rx.try_recv() {
                self.online = Some(r);
                self.online_rx = None;
            }
        }
        if let Some(rx) = &self.hw_rx {
            if let Ok(h) = rx.try_recv() {
                self.hw = Some(h);
                self.hw_rx = None;
                self.start_online_search();
            }
        }
        if let Some(rx) = &self.stt_rx {
            if let Ok(r) = rx.try_recv() {
                self.stt_rx = None;
                self.stt_ms = self.stt_started.take().map(|t| t.elapsed().as_millis()).unwrap_or(0);
                match r {
                    Ok(text) if !text.is_empty() => {
                        if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                            self.input.push(' ');
                        }
                        self.input.push_str(&text);
                        self.focus_input = true;
                    }
                    Ok(_) => {
                        let facts = voice::last_stats()
                            .map(|s| format!(" (mic {} Hz, {} ch, level {:.0} %)", s.device_rate, s.channels, s.raw_peak * 100.0))
                            .unwrap_or_default();
                        self.error = Some(format!(
                            "Voice: no speech recognised{facts}. Check the spoken language next to the 🎤 button, listen to the recording (Settings → Voice input), or try another voice model."
                        ));
                    }
                    Err(e) => self.error = Some(format!("Voice: {e}")),
                }
            }
        }
        let before = self.downloads.len();
        self.downloads.retain(|(_, p)| !(p.finished.load(Ordering::Relaxed) && p.error().is_none()));
        if self.downloads.len() != before {
            self.local = models::local_models();
            if self.cfg.local_model.is_empty() {
                if let Some(m) = self.local.first() {
                    self.cfg.local_model = m.file.clone();
                    self.save();
                }
            }
        }
    }

    // ------------------------------------------------------------ UI: translate

    /// The picture of the selected queue item, if it is a keep-picture item with a texture.
    fn selected_pic(&self) -> Option<PicTex> {
        let d = self.queue.get(self.selected?)?;
        self.pic_tex.get(&d.id).cloned()
    }

    fn ui_translate(&mut self, ui: &mut egui::Ui) {
        self.update_detection();
        self.update_pdf_views(ui.ctx());
        self.update_source_image(ui.ctx());
        let pic = self.selected_pic();
        // Language bar
        ui.horizontal(|ui| {
            // Source language: model auto-detection, or a manual list.
            if ui
                .checkbox(&mut self.cfg.auto_detect, "Auto-detect")
                .on_hover_text("The model identifies the source language before translating")
                .changed()
            {
                if !self.cfg.auto_detect {
                    // Pre-select whatever we detected so far.
                    let cur = self.source_code();
                    if !cur.is_empty() {
                        self.cfg.source_lang = cur;
                    }
                }
                self.save();
            }
            if self.cfg.auto_detect {
                let (txt, hover) = match (&self.model_detected, &self.detected) {
                    (Some(m), _) => (format!("{} ✔", lang::name(m)), "identified by the model"),
                    (None, Some(d)) => (format!("{}?", lang::name(d.code)), "quick local guess – the model decides when you translate"),
                    _ => ("–".to_string(), "type some text"),
                };
                ui.add_sized([150.0, 20.0], egui::Label::new(RichText::new(txt).strong()))
                    .on_hover_text(hover);
            } else if code_combo(ui, "src", &mut self.cfg.source_lang, &self.cfg.favorite_langs.clone()) {
                self.save();
            }
            if ui.button("↔").on_hover_text("Swap languages").clicked() {
                let s = self.source_code();
                let t = self.target_code();
                if !s.is_empty() {
                    self.cfg.auto_detect = false;
                    self.cfg.source_lang = t;
                    self.tgt_choice = s;
                    self.save();
                }
                if !self.output.is_empty() {
                    std::mem::swap(&mut self.input, &mut self.output);
                }
            }
            let tgt_auto = format!("Smart · {}", lang::name(&self.target_code()));
            lang_combo(ui, "tgt", &mut self.tgt_choice, &tgt_auto, &self.cfg.favorite_langs.clone());

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.working() || self.reading() {
                    if ui.button("⏹ Stop").clicked() {
                        self.stop_all();
                    }
                    // A spinner asks for a repaint every frame; while a picture waits for the model, one a second is enough.
                    if crate::ocr::note().is_empty() {
                        ui.spinner();
                    }
                    ui.label(RichText::new(if self.stopping { "Stopping…" } else { self.phase.as_str() }).weak());
                } else {
                    let b = egui::Button::new(RichText::new("Translate").strong())
                        .fill(accent());
                    // A selected picture is translated as a picture; otherwise the input text is.
                    let pic_item = self
                        .selected
                        .and_then(|i| self.queue.get(i))
                        .filter(|d| d.picture_mode && d.status != DocStatus::Translating)
                        .map(|d| d.id);
                    let sel_unread = self.selected.and_then(|i| self.queue.get(i)).is_some_and(|d| d.needs_read);
                    let enabled = pic_item.is_some() || sel_unread || !self.input.trim().is_empty();
                    if ui.add_enabled(enabled, b)
                        .on_hover_text("Ctrl+Enter")
                        .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        match pic_item {
                            Some(id) => self.translate_picture_item(&ctx, id),
                            None => self.translate_clicked(&ctx),
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);

        let avail = ui.available_size();
        let queue_h = if self.queue.is_empty() { 0.0 } else { 36.0 + queue_list_h(self.queue.len()) };
        // The controls row under the input is hidden while the queue is shown.
        let bottom = if self.queue.is_empty() { 98.0 } else { 68.0 };
        let pane_h = (avail.y - bottom - queue_h).max(120.0);
        let pane_w = (avail.x - 12.0) / 2.0;
        ui.horizontal_top(|ui| {
            // ---- left: input
            ui.vertical(|ui| {
                ui.set_width(pane_w);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_height(pane_h - 16.0);
                    egui::ScrollArea::vertical().id_salt("in").max_height(pane_h - 16.0).auto_shrink([false, false]).show(ui, |ui| {
                        if let Some(pt) = &pic {
                            ui.add(egui::Image::new(&pt.src).max_size(egui::vec2(ui.available_width(), pane_h - 24.0)));
                            return;
                        }
                        if let Some(view) = self.pdf_src.as_ref() {
                            crate::pdfview::show(ui, view, pane_w - 24.0);
                            return;
                        }
                        if let Some((_, tex)) = &self.src_image {
                            ui.add(egui::Image::new(tex).max_size(egui::vec2(ui.available_width(), pane_h - 24.0)));
                            return;
                        }
                        // A finished row shown while another file runs: its text, read-only.
                        if let Some(d) = self.peek_row() {
                            let mut shown = d.text.as_str();
                            ui.add(
                                egui::TextEdit::multiline(&mut shown)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(((pane_h - 20.0) / 18.0) as usize)
                                    .frame(egui::Frame::NONE),
                            );
                            return;
                        }
                        let te = egui::TextEdit::multiline(&mut self.input)
                            .hint_text("Type, paste, or click 🎤 and speak…")
                            .desired_width(f32::INFINITY)
                            .desired_rows(((pane_h - 20.0) / 18.0) as usize)
                            .frame(egui::Frame::NONE);
                        let r = ui.add(te);
                        if self.focus_input {
                            r.request_focus();
                            self.focus_input = false;
                        }
                    });
                });
                // Clear sits right under the source field, level with Copy/Preview/Save under the translation.
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // With several files listed, "Clear list" is the way to empty them.
                        let can_clear = self.queue.len() <= 1 && !self.working();
                        if ui.add_enabled(can_clear, egui::Button::new("Clear")).clicked() {
                            self.queue.clear();
                            self.queue_auto = false;
                            self.selected = None;
                            self.clear_input();
                        }
                    });
                });
                ui.add(
                    egui::Label::new(
                        RichText::new("Drop a file here to read it.")
                            .weak()
                            .small(),
                    )
                    .wrap(),
                )
                .on_hover_text(format!("Documents: {}\nImages (OCR): {}", crate::docs::FORMATS, crate::docs::IMAGE_FORMATS));
                ui.add_space(6.0);
                // The file name is already visible in the list; "From:" is only for a file that is not listed.
                if let Some(name) = self.doc_name.as_ref().filter(|_| self.queue.is_empty()) {
                    ui.add(egui::Label::new(RichText::new(format!("From: {name}")).weak().small()).truncate())
                        .on_hover_text(name);
                }
                ui.add_space(8.0);
                // With a queue on screen, the controls row comes back once the list is cleared.
                if self.queue.is_empty() {
                    ui.horizontal(|ui| {
                        self.ui_mic(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} chars", self.input.chars().count())).weak().small());
                        });
                    });
                }
            });
            // ---- right: output
            ui.vertical(|ui| {
                ui.set_width(pane_w);
                egui::Frame::group(ui.style()).fill(ui.visuals().faint_bg_color).show(ui, |ui| {
                    // The pane keeps its full height, so the same placeholder sits in the same place for every file type.
                    ui.set_min_height(pane_h - 16.0);
                    egui::ScrollArea::vertical().id_salt("out").max_height(pane_h - 16.0).auto_shrink([false, false]).stick_to_bottom(self.busy).show(ui, |ui| {
                        if let Some(pt) = &pic {
                            match &pt.out {
                                Some(out) => {
                                    ui.add(egui::Image::new(out).max_size(egui::vec2(ui.available_width(), pane_h - 24.0)));
                                }
                                None => {
                                    ui.label(RichText::new(self.pane_hint()).weak());
                                }
                            }
                            return;
                        }
                        if let Some(view) = self.pdf_out.as_ref() {
                            crate::pdfview::show(ui, view, pane_w - 24.0);
                            return;
                        }
                        if self.pdf_src.is_some() && self.shown_output().is_empty() {
                            ui.label(RichText::new(self.pane_hint()).weak());
                            return;
                        }
                        if self.selected.and_then(|i| self.queue.get(i)).is_some_and(|d| d.kept.is_some()) {
                            ui.label(RichText::new("Translated in the file's own format. Save translation writes it.").weak().small());
                        }
                        let mut shown: &str = self.shown_output();
                        let te = egui::TextEdit::multiline(&mut shown)
                            .hint_text(self.pane_hint())
                            .desired_width(f32::INFINITY)
                            .desired_rows(((pane_h - 20.0) / 18.0) as usize)
                            .frame(egui::Frame::NONE);
                        ui.add(te);
                    });
                });
                // An error gets its own line, so it never runs under the buttons on this row.
                if let Some(e) = &self.error {
                    err_label(ui, format!("⚠ {e}"));
                }
                ui.horizontal(|ui| {
                    if let Some(n) = &self.picture_note {
                        ui.label(RichText::new(n).weak());
                    }
                    if self.error.is_none() {
                        if self.keep_rx.is_some() {
                            // The status of the job is on the file's row.
                        } else if let Some(text) = &self.keep_status {
                            ui.label(RichText::new(text.as_str()).weak().small());
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let shown_text = self.shown_output().to_string();
                        if ui.add_enabled(!shown_text.is_empty(), egui::Button::new("📋 Copy")).clicked() {
                            ui.ctx().copy_text(shown_text.clone());
                        }
                        // A finished file or picture row is previewed in its own program; text uses the Preview window.
                        let has_file = self.selected_result_row().is_some();
                        if ui.add_enabled(has_file || !shown_text.is_empty(), egui::Button::new("Preview")).clicked() {
                            if has_file {
                                if let Err(e) = self.open_result_preview() {
                                    self.error = Some(e);
                                }
                            } else {
                                self.show_preview = true;
                            }
                        }
                        // A translated picture is saved as PNG.
                        let pic_sel = self
                            .selected
                            .and_then(|i| self.queue.get(i))
                            .filter(|d| d.picture.is_some())
                            .map(|d| (d.source.clone(), d.picture.clone().unwrap_or_default(), d.target.clone()));
                        if let Some((src, png, tgt)) = pic_sel {
                            if ui.button("Save").clicked() {
                                if let Err(e) = save_picture(&src, &png, &tgt) {
                                    self.error = Some(e);
                                }
                            }
                        } else if let Some(i) = self.peek_index() {
                            // A finished row shown while another file runs: its own translation is saved.
                            let has_out = self.queue[i].kept.is_some() || !self.queue[i].output.is_empty();
                            if ui.add_enabled(has_out, egui::Button::new("Save translation")).clicked() {
                                self.save_queue_item(i);
                            }
                        } else if self.queue.len() <= 1 && ui.add_enabled(!self.output.is_empty(), egui::Button::new("Save as text")).clicked() {
                            // Save as text beside Preview when only one document (or typed text) is translated.
                            self.save_current_translation();
                        }
                    });
                });
            });
        });
        // The file list sits under both panes, so long names get room: 1.2 columns, never past the window.
        if !self.queue.is_empty() {
            let width = (pane_w * 1.2).min(ui.available_width());
            ui.allocate_ui_with_layout(egui::vec2(width, queue_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(width);
                self.ui_queue(ui);
            });
        }
    }

    /// Loads the picture of the selected image file while it is not read yet (text route), so the source pane shows it.
    /// After OCR the recognised text is shown instead.
    fn update_source_image(&mut self, ctx: &egui::Context) {
        let want = self
            .selected
            .and_then(|i| self.queue.get(i))
            .filter(|d| !d.picture_mode && d.text.is_empty() && crate::docs::is_image(&d.source))
            .map(|d| (d.id, d.source.clone()));
        match want {
            Some((id, path)) => {
                if self.src_image.as_ref().is_none_or(|(k, _)| *k != id) {
                    self.src_image = image::open(&path).ok().map(|im| {
                        let rgb = im.to_rgb8();
                        let ci = egui::ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw());
                        (id, ctx.load_texture("image-source-text", ci, egui::TextureOptions::LINEAR))
                    });
                }
            }
            None => self.src_image = None,
        }
    }

    /// Keeps the PDF page views in step with the shown document: its pages on the left,
    /// its translated file (after "Save with format") on the right.
    fn update_pdf_views(&mut self, ctx: &egui::Context) {
        // The document shown in the panes decides: the selected one, or the only one in the list.
        let shown = self
            .selected
            .filter(|&i| i < self.queue.len())
            .or_else(|| (self.queue.len() == 1).then_some(0));
        let picture_item = shown.and_then(|i| self.queue.get(i)).is_some_and(|d| d.picture_mode);
        let wanted = shown
            .and_then(|i| self.queue.get(i))
            .map(|d| d.source.clone())
            .filter(|p| is_pdf(p))
            .filter(|_| crate::babeldoc::ready() || picture_item);
        match wanted {
            Some(p) if self.pdf_src.as_ref().is_none_or(|v| v.path != p) => {
                self.pdf_src = Some(crate::pdfview::start(&p, ctx));
            }
            Some(_) => {}
            None => self.pdf_src = None,
        }
        let want_out = shown
            .and_then(|i| self.queue.get(i))
            .and_then(|d| d.kept.clone())
            .filter(|k| is_pdf(k));
        if want_out != self.pdf_out_path {
            self.pdf_out = want_out.as_ref().map(|k| crate::pdfview::start(k, ctx));
            self.pdf_out_path = want_out;
        }
        if let Some(v) = self.pdf_src.as_mut() {
            crate::pdfview::poll(v, ctx);
        }
        if let Some(v) = self.pdf_out.as_mut() {
            crate::pdfview::poll(v, ctx);
        }
    }

    /// List of dropped documents: each one translated separately, with its own Copy and Save.
    /// Starts the download of the chosen local model's vision projector, when it is missing and its source is known.
    fn fetch_projector_if_missing(&mut self) {
        let model = self.cfg.image_model.clone();
        if crate::models::mmproj_for(&model).is_some() {
            return;
        }
        if let Some(repo) = crate::models::repo_of(&model) {
            let running = self.downloads.iter().any(|(r, p)| *r == repo && !p.finished.load(Ordering::Relaxed));
            if !running {
                self.start_projector_download(repo, model);
            }
        }
    }

    /// Model name shown while OCR runs: the OCR model, or the translation model when none is set.
    fn ocr_model_label(&self) -> String {
        let name = if !self.cfg.image_model.is_empty() {
            self.cfg.image_model.clone()
        } else if self.cfg.backend == Backend::Api {
            self.cfg.api_model.clone()
        } else {
            self.cfg.local_model.clone()
        };
        name.chars().take(40).collect::<String>()
    }

    /// One prompt editor row of the Generation grid: label, text box, note and Reset on one line.
fn prompt_editor(ui: &mut egui::Ui, label: &str, text: &mut String, note: &str, default: &str, changed: &mut bool) {
    ui.label(label);
    ui.vertical(|ui| {
        *changed |= ui.add(egui::TextEdit::multiline(text).desired_width(520.0).desired_rows(5)).changed();
        ui.horizontal(|ui| {
            ui.label(RichText::new(note).weak().small());
            if ui.small_button("Reset").clicked() {
                *text = default.to_string();
                *changed = true;
            }
        });
    });
    ui.end_row();
}

/// "OCR/Vision Model" dropdown, one row of the Translation engine grid. Empty = the translation model.
/// The list comes from the API endpoint, so it is only read in API mode.
    fn ocr_model_row(&mut self, ui: &mut egui::Ui, changed: &mut bool) {
        let api = self.cfg.backend == Backend::Api;
        let models: Vec<String> = if api {
            self.api_models.lock().unwrap().clone().unwrap_or_default()
        } else {
            self.local.iter().map(|m| m.file.clone()).collect()
        };
        let fetch_err = if api { self.api_models.lock().unwrap().clone().err() } else { None };
        ui.label("OCR/Vision Model");
        ui.horizontal(|ui| {
            // In local mode a name left over from API mode is not a model: it counts as "not chosen".
            let chosen = if api || models.contains(&self.cfg.image_model) { self.cfg.image_model.clone() } else { String::new() };
            let shown = if chosen.is_empty() { "same as translation model".to_string() } else { chosen.clone() };
            let mut picked = false;
            egui::ComboBox::from_id_salt("ocr_model").width(340.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(self.cfg.image_model.is_empty(), "same as translation model").clicked() {
                    self.cfg.image_model.clear();
                    *changed = true;
                }
                for m in &models {
                    if ui.selectable_value(&mut self.cfg.image_model, m.clone(), m).changed() {
                        *changed = true;
                        picked = true;
                    }
                }
            });
            if picked && !api {
                self.fetch_projector_if_missing();
            }
            if !api && !chosen.is_empty() && !picked {
                if crate::models::mmproj_for(&chosen).is_some() {
                    ui.label(RichText::new("✔ vision projector ready").weak().small());
                } else {
                    let repo = crate::models::repo_of(&chosen);
                    let download = repo.as_ref().and_then(|r| self.downloads.iter().rev().find(|(x, _)| x == r).map(|(_, p)| p.clone()));
                    match download {
                        Some(p) if !p.finished.load(Ordering::Relaxed) => bar(ui, p.fraction(), 220.0, p.label()),
                        Some(p) if p.error().is_some() => {
                            err_label(ui, format!("Projector download failed: {}", p.error().unwrap_or_default()));
                        }
                        _ => {
                            ui.label(RichText::new("cannot read images: no vision projector").small().color(Color32::LIGHT_RED))
                                .on_hover_text("Choose a vision (VL) model. If this is one, pick it again to download its mmproj, or put a file named mmproj-<model name>.gguf into the models folder.");
                        }
                    }
                }
            }
            if api && ui.small_button("⟳").on_hover_text("Load the model list from the endpoint").clicked() {
                let (u, k, slot, ctx) = (self.cfg.api_url.clone(), self.cfg.api_key.clone(), self.api_models.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    *slot.lock().unwrap() = crate::llm::list_models(&u, &k).map_err(|e| e.to_string());
                    ctx.request_repaint();
                });
            }
            if let Some(e) = fetch_err {
                err_label(ui, e);
            }
        });
        ui.end_row();
    }

    fn ui_queue(&mut self, ui: &mut egui::Ui) {
        let mut action: Option<(usize, QueueAction)> = None;
        let mut translate_all = false;
        let mut clear = false;
        let mut save_all = false;
        let n = self.queue.len();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Files: {n}")).strong().small());
            let runnable = self.queue.iter().any(|d| d.can_translate());
            if ui.add_enabled(!self.working() && runnable, egui::Button::new("▶ Translate all").small()).clicked() {
                translate_all = true;
            }
            // Shown once every translation has finished.
            let any_done = self.queue.iter().any(|d| d.status == DocStatus::Done);
            if !self.working() && any_done && ui.add(egui::Button::new("Save All").small()).on_hover_text("Save every finished translation into one folder").clicked() {
                save_all = true;
            }
            if ui.add_enabled(!self.working(), egui::Button::new("Clear list").small()).clicked() {
                clear = true;
            }
        });
        if save_all {
            self.save_all_translations();
        }
        egui::ScrollArea::vertical()
            .id_salt("queue")
            .max_height(queue_list_h(n))
            .show(ui, |ui| {
                for (i, d) in self.queue.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new("Remove").small()).on_hover_text("Remove from list (a running file is stopped first)").clicked() {
                                action = Some((i, QueueAction::Remove));
                            }
                            if d.picture.is_some() {
                                if ui.small_button("Save translation").clicked() {
                                    action = Some((i, QueueAction::Save));
                                }
                            } else if d.status == DocStatus::Done {
                                if ui.small_button("Save translation").clicked() {
                                    action = Some((i, QueueAction::Save));
                                }
                                if d.kept.is_none() && ui.small_button("Copy").clicked() {
                                    action = Some((i, QueueAction::Copy));
                                }
                            }
                            if d.can_translate() && !self.working() && ui.small_button("Translate").clicked() {
                                action = Some((i, QueueAction::Translate));
                            }
                            match &d.status {
                                DocStatus::Reading => {
                                    let ocr = crate::docs::is_image(&d.source);
                                    let label = if self.stopping {
                                        "Stopping…".to_string()
                                    } else if ocr {
                                        format!("Doing OCR… ({})", self.ocr_model_label())
                                    } else {
                                        "Reading…".to_string()
                                    };
                                    ui.label(RichText::new(label).weak().small());
                                    // Always a spinner and the time, so a read never looks idle.
                                    ui.spinner();
                                    if let Some(t) = self.read_started {
                                        ui.label(RichText::new(format!("{} s", t.elapsed().as_secs())).weak().small());
                                    }
                                }
                                DocStatus::ReadFailed(e) | DocStatus::TranslateFailed(e) => {
                                    err_label(ui, format!("⚠ {e}"));
                                }
                                DocStatus::Ready => {
                                    ui.label(RichText::new("Ready").weak().small());
                                }
                                DocStatus::Translating => {
                                    let note = crate::ocr::note();
                                    let base = if self.stopping {
                                        "Stopping…".to_string()
                                    } else if note.is_empty() {
                                        "Translating…".to_string()
                                    } else {
                                        note
                                    };
                                    // A picture job has its own clock; a text translation counts from its start.
                                    let elapsed = crate::ocr::elapsed().or_else(|| self.trans_started.map(|t| t.elapsed()));
                                    let label = match elapsed {
                                        Some(d) => format!("{base} · {}", crate::ocr::clock_text(d)),
                                        None => base,
                                    };
                                    ui.label(RichText::new(label).weak().small());
                                    ui.spinner();
                                }
                                DocStatus::Done => {
                                    let done = match d.took {
                                        Some(t) => format!("Done · {}", crate::ocr::clock_text(t)),
                                        None => "Done".to_string(),
                                    };
                                    ui.label(RichText::new(done).weak().small());
                                }
                            }
                            // The name comes last and takes the space left over: it starts at the left edge,
                            // is cut with "…" when long, and the full name is in the tooltip.
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.spacing_mut().button_padding.x = 3.0;
                                let selected = self.selected == Some(i);
                                if ui
                                    .add(egui::Button::selectable(selected, RichText::new(&d.name).small()).truncate())
                                    .on_hover_text(format!("{}\nShow this file in the panes", d.name))
                                    .clicked()
                                {
                                    action = Some((i, QueueAction::Select));
                                }
                            });
                        });
                    });
                }
            });
        ui.add_space(4.0);

        if clear {
            self.queue.clear();
            self.queue_auto = false;
            self.selected = None;
            self.clear_input();
        }
        if translate_all {
            // Nothing is waiting, so the finished and failed files go back to Ready and run again.
            if !self.queue.iter().any(|d| d.is_pending()) {
                for d in self.queue.iter_mut() {
                    if matches!(d.status, DocStatus::Done | DocStatus::TranslateFailed(_)) {
                        d.status = DocStatus::Ready;
                    }
                }
            }
            self.queue_auto = true;
            self.advance_queue();
        }
        match action {
            Some((i, QueueAction::Translate)) => {
                self.queue_auto = false;
                self.sync_picture_mode(ui.ctx(), i);
                if self.queue[i].picture_mode {
                    let id = self.queue[i].id;
                    self.translate_picture_item(ui.ctx(), id);
                } else {
                    self.start_queue_item(i);
                }
            }
            Some((i, QueueAction::Copy)) => {
                let text = self.queue[i].output.clone();
                ui.ctx().copy_text(text);
            }
            Some((i, QueueAction::Save)) => self.save_queue_item(i),
            Some((i, QueueAction::Select)) => self.select_queue_item(i),
            Some((i, QueueAction::Remove)) => {
                if matches!(self.queue[i].status, DocStatus::Translating | DocStatus::Reading) {
                    self.stop_all();
                }
                self.queue.remove(i);
                // The running text translation keeps its index in step with the list.
                self.translating = match self.translating {
                    Some(t) if t == i => None,
                    Some(t) if t > i => Some(t - 1),
                    other => other,
                };
                match self.selected {
                    Some(sel) if sel == i => {
                        self.selected = None;
                        self.clear_input();
                    }
                    Some(sel) if sel > i => self.selected = Some(sel - 1),
                    _ => {}
                }
            }
            None => {}
        }
    }

    fn ui_mic(&mut self, ui: &mut egui::Ui) {
        if !self.cfg.voice_enabled {
            return;
        }
        if !voice::is_installed(&self.cfg.voice_model) {
            match &self.voice_dl {
                Some(p) if !p.finished.load(Ordering::Relaxed) => {
                    bar(ui, p.fraction(), 180.0, p.label());
                }
                Some(p) if p.error().is_some() => {
                    err_label(ui, format!("Voice download failed: {}", p.error().unwrap()));
                    if ui.small_button("Retry").clicked() {
                        self.start_voice_install();
                    }
                }
                _ => {
                    if ui.button("🎤 Enable voice input (~1 GB)").on_hover_text(format!("Downloads {} + ONNX Runtime", voice::display_name(&self.cfg.voice_model))).clicked() {
                        self.start_voice_install();
                    }
                }
            }
            return;
        }
        // Spoken language (Canary needs a hint).
        egui::ComboBox::from_id_salt("vlang")
            .width(52.0)
            .selected_text(self.cfg.voice_lang.to_uppercase())
            .show_ui(ui, |ui| {
                for l in voice::VOICE_LANGS {
                    if ui.selectable_value(&mut self.cfg.voice_lang, l.to_string(), format!("{} {}", l.to_uppercase(), lang::name(l))).changed() {
                        self.cfg.save();
                    }
                }
            })
            .response
            .on_hover_text("Language you speak");

        let recording = self.recorder.is_some();
        let transcribing = self.stt_rx.is_some();
        let label = if recording {
            let lvl = self.recorder.as_ref().map(|r| *r.level.lock().unwrap()).unwrap_or(0.0);
            let bars = ((lvl * 40.0).min(8.0)) as usize;
            format!("🔴 Listening {}", "■".repeat(bars.max(1)))
        } else if transcribing {
            "⏳ Transcribing…".to_string()
        } else {
            "🎤 Click to talk".to_string()
        };
        let btn = egui::Button::new(label).fill(if recording { Color32::from_rgb(150, 40, 40) } else { ui.visuals().widgets.inactive.bg_fill });
        let r = ui.add_enabled(!transcribing, btn);
        let clicked = r.clicked();
        if clicked && !recording && !transcribing {
            if !self.transcriber.is_loaded() {
                // warm up model while the user speaks
                let (t, spec) = (self.transcriber.clone(), self.cfg.voice_model.clone());
                std::thread::spawn(move || {
                    let _ = t.load(&spec);
                });
            }
            let ctx = self.ctx.clone();
            self.recorder = Some(Recorder::start(self.cfg.mic_device.clone(), move || ctx.request_repaint()));
        }
        if clicked && recording {
            let rec = self.recorder.take().unwrap();
            let (tx, rx) = channel();
            self.stt_rx = Some(rx);
            self.stt_started = Some(Instant::now());
            let t = self.transcriber.clone();
            let ctx = self.ctx.clone();
            let lang = self.cfg.voice_lang.clone();
            let spec = self.cfg.voice_model.clone();
            std::thread::spawn(move || {
                let r = rec.stop().and_then(|s| {
                    if s.len() < 16_000 / 4 {
                        anyhow::bail!("Recording too short ({} ms) – click once to start and once to stop", s.len() / 16);
                    }
                    if voice::is_silent(&s) {
                        anyhow::bail!("The microphone delivers silence. Check Windows Settings → Privacy → Microphone (allow desktop apps) and pick the right device in Settings → Voice input");
                    }
                    t.transcribe(&spec, &s, &lang)
                });
                let _ = tx.send(r);
                ctx.request_repaint();
            });
        }
        if self.stt_ms > 0 && !recording && !transcribing {
            ui.label(RichText::new(format!("{} ms", self.stt_ms)).weak().small());
        }
    }

    fn start_engine_install(&mut self) {
        let v = self.cfg.engine_variant;
        self.engine.stop();
        let p = Progress::new("Starting…");
        self.engine_dl = Some(p.clone());
        self.llama_check = Check::default();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let p2 = p.clone();
            let h = std::thread::spawn(move || engine::install(v, p2));
            while !h.is_finished() {
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(250));
            }
            ctx.request_repaint();
        });
    }

    fn start_voice_install(&mut self) {
        let p = Progress::new("Preparing voice…");
        self.voice_dl = Some(p.clone());
        let ctx = self.ctx.clone();
        let spec = self.cfg.voice_model.trim().to_string();
        std::thread::spawn(move || {
            let p2 = p.clone();
            let h = std::thread::spawn(move || voice::install(spec, p2));
            while !h.is_finished() {
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(250));
            }
            ctx.request_repaint();
        });
    }

    // ------------------------------------------------------------ UI: models

    fn ui_models(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Download and Install all needed");
            let busy = self.downloads.iter().any(|(_, p)| !p.finished.load(Ordering::Relaxed));
            let todo = self.default_models_todo();
            if todo.is_empty() {
                ui.label(RichText::new("Everything Txyne needs is installed.").weak());
            } else {
                let names: Vec<String> = todo.iter().map(|i| i.name()).collect();
                let total: u64 = todo.iter().map(|i| i.bytes()).sum();
                ui.label(RichText::new(format!("Still to install: {}", names.join(", "))).weak().small());
                ui.label(RichText::new(format!("Needs about {} of free disk space.", human_bytes(total))).weak().small());
                ui.add_space(4.0);
                if ui
                    .add_enabled(!busy, egui::Button::new("⬇ Download and Install all needed"))
                    .clicked()
                {
                    self.start_default_models(todo);
                }
            }
            self.default_job_ui(ui);
            if let Some(note) = &self.base_space_note {
                err_label(ui, note.clone());
            }
            ui.add_space(12.0);

            section(ui, "Hardware");
            match (&self.hw, &self.hw_rx) {
                (_, Some(_)) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Measuring CPU, RAM and memory bandwidth…");
                    });
                }
                (Some(h), None) => {
                    egui::Grid::new("hw").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                        ui.label("CPU");
                        ui.label(format!("{} · {} cores / {} threads · {}", h.cpu, h.cores, h.threads, h.simd));
                        ui.end_row();
                        ui.label("RAM");
                        ui.label(format!("{:.1} GB total · {:.1} GB free", h.ram_total_gb, h.ram_avail_gb));
                        ui.end_row();
                        ui.label("Memory bandwidth");
                        ui.label(format!("{:.1} GB/s (decides CPU token speed)", h.bandwidth_gbs));
                        ui.end_row();
                        ui.label("GPU");
                        ui.label(if h.gpus.is_empty() { "–".to_string() } else { h.gpus.join(", ") });
                        ui.end_row();
                    });
                    if h.has_discrete_gpu() && self.cfg.engine_variant == EngineVariant::Cpu {
                        ui.label(RichText::new("💡 Discrete GPU found – the Vulkan engine (Settings) may be faster.").color(accent()));
                    }
                    if ui.button("Re-run test").clicked() {
                        self.run_hw_test();
                    }
                }
                (None, None) => {
                    if ui.button("Test this computer & suggest models").clicked() {
                        self.run_hw_test();
                    }
                }
            }

            section(ui, "Best translation models for this computer (online)");
            ui.label(RichText::new("Searches Hugging Face for popular GGUF translation models and keeps the 3 that fit your CPU/RAM/memory speed.").weak().small());
            if self.hw.is_none() {
                ui.label(RichText::new("Run the hardware test above first.").weak());
            } else if self.online_rx.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Searching Hugging Face…");
                });
            } else if ui.button("🔎 Find best models online").clicked() {
                self.start_online_search();
            }
            match self.online.clone() {
                Some(Err(e)) => {
                    err_label(ui, e);
                }
                Some(Ok(v)) if v.is_empty() => {
                    ui.label("Nothing suitable found.");
                }
                Some(Ok(v)) => {
                    egui::Grid::new("online").num_columns(4).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                        for s in &v {
                            ui.vertical(|ui| {
                                ui.set_min_width(340.0);
                                ui.label(RichText::new(&s.repo).strong());
                                ui.label(RichText::new(format!("{:.1}B params · ⬇ {} · ♥ {}", s.params_b, s.downloads, s.likes)).weak().small());
                            });
                            ui.label(format!("{:.1} GB", s.size_gb));
                            ui.label(match &self.hw {
                                Some(h) => format!("~{:.0} tk/s", h.estimate_tps(s.active_gb)),
                                None => "–".into(),
                            });
                            let downloading = self.downloads.iter().any(|(r, _)| *r == s.repo);
                            if let Some(f) = models::is_downloaded(&s.repo, "Q4_K_M") {
                                if self.cfg.local_model == f {
                                    ui.label("✔ in use");
                                } else if ui.button("Use").clicked() {
                                    self.cfg.local_model = f.clone();
                                    self.cfg.backend = Backend::Local;
                                    self.save();
                                }
                                // A vision model without its projector: fetch it from the same repo.
                                let vision = s.repo.to_lowercase().contains("vl") || s.repo.to_lowercase().contains("vision");
                                if vision && models::mmproj_for(&f).is_none() && !downloading {
                                    if ui.small_button("⬇ Vision projector").on_hover_text("Downloads the mmproj file of this model").clicked() {
                                        self.start_projector_download(s.repo.clone(), f.clone());
                                    }
                                }
                            } else if downloading {
                                ui.label("downloading…");
                            } else if ui.button("⬇ Download").clicked() {
                                self.start_model_download(s.repo.clone(), "Q4_K_M".into());
                            }
                            ui.end_row();
                        }
                    });
                }
                None => {}
            }

            section(ui, "Download any model from Hugging Face");
            ui.label(RichText::new("Paste the full repo name as shown on Hugging Face. Txyne picks Q4_K_M automatically; add :Q8_0 (or another quantization) to choose one.").weak().small());
            ui.add_space(4.0);
            let parsed = models::parse_hf_input(&self.custom_repo);
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.custom_repo).hint_text("e.g. tencent/Hy-MT3-7B-GGUF").desired_width(420.0));
                field_menu(&r, &mut self.custom_repo);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(parsed.is_some(), egui::Button::new("⬇ Download")).clicked() || enter) && parsed.is_some() {
                    let (repo, pattern) = parsed.clone().unwrap();
                    self.start_model_download(repo, pattern);
                    self.custom_repo = DEFAULT_MODEL.into();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Recommended for higher quality: ").weak().small());
                if ui.small_button(RECOMMENDED_LARGE).clicked() {
                    self.custom_repo = RECOMMENDED_LARGE.into();
                }
                ui.label(RichText::new("(~19.5 GB, needs more RAM and is slower)").weak().small());
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Recommended for OCR: ").weak().small());
                for (n, repo) in RECOMMENDED_OCR.iter().enumerate() {
                    if n > 0 {
                        ui.label(RichText::new("or").weak().small());
                    }
                    if ui.small_button(*repo).clicked() {
                        self.custom_repo = (*repo).into();
                    }
                }
            });

            // Active downloads
            if !self.downloads.is_empty() {
                section(ui, "Downloads");
                let mut remove = None;
                for (i, (repo, p)) in self.downloads.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if let Some(e) = p.error() {
                            err_label(ui, format!("{repo}: {e}"));
                            if ui.small_button("✖").clicked() {
                                remove = Some(i);
                            }
                        } else {
                            let done = p.done.load(Ordering::Relaxed);
                            let total = p.total.load(Ordering::Relaxed);
                            bar(ui, p.fraction(), 320.0, format!(
                                "{} · {} / {}",
                                p.label(),
                                human_bytes(done),
                                human_bytes(total)
                            ));
                            if ui.small_button("Cancel").clicked() {
                                p.cancel.store(true, Ordering::Relaxed);
                            }
                        }
                    });
                }
                if let Some(i) = remove {
                    self.downloads.remove(i);
                }
            }

            section_line(ui);
            ui.horizontal(|ui| {
                ui.heading("Downloaded models");
                if ui.small_button("⟳").clicked() {
                    self.local = models::local_models();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Folder");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.models_dir)
                        .hint_text(crate::config::sub_dir("models").display().to_string())
                        .desired_width(420.0),
                );
                field_menu(&r, &mut self.cfg.models_dir);
                if r.lost_focus() {
                    self.apply_models_dir();
                }
                if ui.button("Select Folder").clicked() {
                    let start = crate::config::models_dir();
                    if let Some(dir) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                        self.cfg.models_dir = dir.display().to_string();
                        self.apply_models_dir();
                    }
                }
            });
            ui.label(RichText::new("Share one folder of .gguf files between Txyne and other apps. Empty = the default folder.").weak().small());
            if self.local.is_empty() {
                ui.label(RichText::new("No models yet.").weak());
            }
            let mut delete = None;
            egui::Grid::new("local").num_columns(3).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                let local: Vec<(String, u64)> = self.local.iter().map(|m| (m.file.clone(), m.size)).collect();
                for (file, size) in &local {
                    let m = models::LocalModel { file: file.clone(), path: Default::default(), size: *size };
                    let active = self.cfg.local_model == m.file;
                    ui.label(if active { RichText::new(format!("▶ {}", m.file)).strong() } else { RichText::new(&m.file) });
                    ui.label(human_bytes(m.size));
                    ui.horizontal(|ui| {
                        if !active && ui.button("Use").clicked() {
                            self.cfg.local_model = m.file.clone();
                            self.cfg.backend = Backend::Local;
                            self.save();
                        }
                        if self.confirm_delete.as_deref() == Some(&m.file) {
                            if ui.button(RichText::new("Really delete?").color(Color32::LIGHT_RED)).clicked() {
                                delete = Some(m.file.clone());
                            }
                            if ui.button("No").clicked() {
                                self.confirm_delete = None;
                            }
                        } else if ui.button("🗑 Delete").clicked() {
                            self.confirm_delete = Some(m.file.clone());
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(f) = delete {
                if self.cfg.local_model == f {
                    self.engine.stop();
                    self.cfg.local_model.clear();
                    self.save();
                }
                models::delete_model(&f);
                self.confirm_delete = None;
                self.local = models::local_models();
            }
        });
    }

    fn start_online_search(&mut self) {
        let Some(hw) = self.hw.clone() else { return };
        let (tx, rx) = channel();
        self.online_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(models::search_online(&hw).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }

    fn run_hw_test(&mut self) {
        let (tx, rx) = channel();
        self.hw_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(hw::probe());
            ctx.request_repaint();
        });
    }

    /// Trained context length of the selected local model (cached until the file or folder changes).
    fn model_ctx_max(&mut self) -> Option<u32> {
        if self.cfg.local_model.is_empty() {
            return None;
        }
        let key = format!("{}|{}", crate::config::models_dir().display(), self.cfg.local_model);
        if let Some((k, v)) = &self.ctx_cache {
            if *k == key {
                return *v;
            }
        }
        let v = models::gguf_context_length(&crate::config::models_dir().join(&self.cfg.local_model));
        self.ctx_cache = Some((key, v));
        v
    }

    /// Saves the models folder from the field (or picker), then rescans the list.
    fn apply_models_dir(&mut self) {
        self.cfg.models_dir = self.cfg.models_dir.trim().to_string();
        crate::config::set_models_override(&self.cfg.models_dir);
        self.save();
        self.local = models::local_models();
        self.ctx_cache = None;
    }

    /// Downloads only the vision projector of an installed model.
    fn start_projector_download(&mut self, repo: String, model: String) {
        let r = repo.clone();
        self.start_download(repo, move |p| models::download_projector(r, model, p));
    }

    /// What the "Download all" button still has to install (skips what is already there).
    fn default_models_todo(&self) -> Vec<DefaultItem> {
        let mut todo = Vec::new();
        for v in [EngineVariant::Cpu, EngineVariant::Vulkan] {
            if engine::installed_version(v).is_none() {
                todo.push(DefaultItem::Engine(v));
            }
        }
        if crate::babeldoc::installed_version().is_none() {
            todo.push(DefaultItem::BabelDoc);
        }
        if !voice::is_installed(voice::DEFAULT_VOICE_MODEL) {
            todo.push(DefaultItem::Voice);
        }
        for (repo, pattern, vision) in BASE_MODELS {
            let main = if repo.starts_with("tencent/") { HY_MT3_BYTES } else { ORNITH_BYTES };
            match models::is_downloaded(repo, pattern) {
                None => {
                    let bytes = if vision { main + MMPROJ_BYTES } else { main };
                    todo.push(DefaultItem::Model { repo, pattern, bytes });
                }
                Some(file) if vision && models::mmproj_for(&file).is_none() => {
                    todo.push(DefaultItem::Model { repo, pattern, bytes: MMPROJ_BYTES });
                }
                Some(_) => {}
            }
        }
        todo
    }

    /// Installs everything in `todo` one after another in a single job. Stops at the first failure.
    /// The step being installed is shown next to the button (see `default_job_ui`).
    fn start_default_models(&mut self, todo: Vec<DefaultItem>) {
        self.base_space_note = None;
        // Free space: the models folder gets the models, Txyne's data folder gets the rest.
        let models_need: u64 = todo.iter().filter(|i| i.in_models_folder()).map(|i| i.bytes()).sum();
        let data_need: u64 = todo.iter().filter(|i| !i.in_models_folder()).map(|i| i.bytes()).sum();
        let checks = [
            ("the models folder", models::models_dir_path(), models_need),
            ("Txyne's data folder", crate::config::data_dir(), data_need),
        ];
        for (what, folder, need) in checks {
            if need == 0 {
                continue;
            }
            let need = need + BASE_SPACE_MARGIN;
            if let Some(free) = models::free_space(&folder) {
                if free < need {
                    self.base_space_note = Some(format!(
                        "Not enough free space for {what} ({}): about {} is needed plus {} spare, but only {} is free. Free {} or choose another models folder in Models.",
                        folder.display(),
                        human_bytes(need - BASE_SPACE_MARGIN),
                        human_bytes(BASE_SPACE_MARGIN),
                        human_bytes(free),
                        human_bytes(need - free),
                    ));
                    return;
                }
            }
        }
        let step = Arc::new(Mutex::new(DefaultStep { total: todo.len(), ..Default::default() }));
        let job_step = step.clone();
        let p = self.start_download("download all".to_string(), move |p| {
            for (i, item) in todo.into_iter().enumerate() {
                let s = Progress::new(&item.name());
                {
                    let mut st = job_step.lock().unwrap();
                    st.index = i + 1;
                    st.name = item.name();
                    st.sub = Some(s.clone());
                }
                p.set_label(&format!("{} of {}: {}", i + 1, { let t = job_step.lock().unwrap().total; t }, item.name()));
                match item {
                    DefaultItem::Engine(v) => engine::install(v, s.clone()),
                    DefaultItem::BabelDoc => crate::babeldoc::install(s.clone()),
                    DefaultItem::Voice => voice::install(voice::DEFAULT_VOICE_MODEL.to_string(), s.clone()),
                    DefaultItem::Model { repo, pattern, .. } => {
                        models::download_model(repo.to_string(), pattern.to_string(), s.clone())
                    }
                }
                if let Some(e) = s.error() {
                    p.fail(format!("{}: {e}", item.name()));
                    return;
                }
            }
            p.set_label("Everything is installed");
            p.finished.store(true, Ordering::Relaxed);
        });
        self.default_job = Some((p, step));
    }

    /// The row next to the button: the step on, its progress bar, or the error.
    fn default_job_ui(&mut self, ui: &mut egui::Ui) {
        let Some((p, step)) = &self.default_job else { return };
        if let Some(e) = p.error() {
            err_label(ui, format!("Stopped: {e}"));
            return;
        }
        if p.finished.load(Ordering::Relaxed) {
            ui.label(RichText::new("Everything is installed.").weak());
            return;
        }
        let st = step.lock().unwrap();
        ui.label(format!("Step {} of {}: {}", st.index.max(1), st.total, if st.name.is_empty() { "starting…".to_string() } else { st.name.clone() }));
        match &st.sub {
            Some(sub) if sub.total.load(Ordering::Relaxed) > 0 => {
                let done = sub.done.load(Ordering::Relaxed);
                let total = sub.total.load(Ordering::Relaxed);
                bar(ui, sub.fraction(), 520.0, format!("{} · {} / {}", sub.label(), human_bytes(done), human_bytes(total)));
            }
            Some(sub) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(sub.label());
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(p.label());
                });
            }
        }
    }

    fn start_model_download(&mut self, repo: String, pattern: String) {
        let r = repo.clone();
        self.start_download(repo, move |p| models::download_model(r, pattern, p));
    }

    fn start_download(&mut self, repo: String, job: impl FnOnce(Arc<Progress>) + Send + 'static) -> Arc<Progress> {
        let p = Progress::new("Starting…");
        self.downloads.push((repo.clone(), p.clone()));
        let ctx = self.ctx.clone();
        let p_ret = p.clone();
        std::thread::spawn(move || {
            let p2 = p.clone();
            let h = std::thread::spawn(move || job(p2));
            while !h.is_finished() {
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(250));
            }
            ctx.request_repaint();
        });
        p_ret
    }

    // ------------------------------------------------------------ UI: settings

    fn ui_settings(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Translation engine");
            ui.add_space(4.0);
            changed |= ui.radio_value(&mut self.cfg.backend, Backend::Local, "Own engine (llama.cpp, runs locally)").changed();
            changed |= ui.radio_value(&mut self.cfg.backend, Backend::Api, "API endpoint (Ollama, LM Studio, OpenAI-compatible)").changed();
            ui.add_space(8.0);
            match self.cfg.backend {
                Backend::Api => {
                    egui::Grid::new("api").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Base URL");
                        { let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.api_url).desired_width(360.0)); changed |= r.changed() | field_menu(&r, &mut self.cfg.api_url); }
                        ui.end_row();
                        ui.label("API key");
                        { let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.api_key).password(true).hint_text("optional").desired_width(360.0)); changed |= r.changed() | field_menu(&r, &mut self.cfg.api_key); }
                        ui.end_row();
                        ui.label("Translation model");
                        ui.horizontal(|ui| {
                            { let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.api_model).desired_width(340.0)); changed |= r.changed() | field_menu(&r, &mut self.cfg.api_model); }
                            if ui.small_button("⟳").on_hover_text("Load the model list from the endpoint").clicked() {
                                let (u, k, slot, ctx) = (self.cfg.api_url.clone(), self.cfg.api_key.clone(), self.api_models.clone(), self.ctx.clone());
                                std::thread::spawn(move || {
                                    *slot.lock().unwrap() = llm::list_models(&u, &k).map_err(|e| e.to_string());
                                    ctx.request_repaint();
                                });
                            }
                        });
                        ui.end_row();
                        self.ocr_model_row(ui, &mut changed);
                        ui.label("OCR timeout");
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::DragValue::new(&mut self.cfg.image_timeout_s).range(30..=36000).suffix(" s")).changed();
                            ui.label(RichText::new("per image, slow CPUs need more").weak().small());
                        });
                        ui.end_row();
                    });
                    let list = self.api_models.lock().unwrap().clone();
                    match list {
                        Ok(v) if !v.is_empty() => {
                            ui.horizontal(|ui| {
                                ui.label("Search");
                                let r = ui.add(egui::TextEdit::singleline(&mut self.api_filter).hint_text("keywords, e.g. qwen 30b").desired_width(260.0));
                                field_menu(&r, &mut self.api_filter);
                                if !self.api_filter.is_empty() && ui.small_button("✕").clicked() {
                                    self.api_filter.clear();
                                }
                            });
                            let words: Vec<String> = self.api_filter.to_lowercase().split_whitespace().map(String::from).collect();
                            let shown: Vec<&String> = v
                                .iter()
                                .filter(|m| {
                                    let l = m.to_lowercase();
                                    words.iter().all(|w| l.contains(w))
                                })
                                .collect();
                            ui.label(RichText::new(format!("{} of {} models", shown.len(), v.len())).weak().small());
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                for m in shown {
                                    if ui.selectable_label(self.cfg.api_model == *m, m).clicked() {
                                        self.cfg.api_model = m.clone();
                                        changed = true;
                                    }
                                }
                            });
                        }
                        Err(e) => {
                            err_label(ui, e);
                        }
                        _ => {}
                    }
                    ui.label(RichText::new("Presets: Ollama http://localhost:11434/v1 · LM Studio http://localhost:1234/v1").weak().small());
                }
                Backend::Local => {
                    egui::Grid::new("local_eng").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label("Engine build");
                        ui.vertical(|ui| {
                            changed |= ui.radio_value(&mut self.cfg.engine_variant, EngineVariant::Cpu, "CPU").changed();
                            changed |= ui.radio_value(&mut self.cfg.engine_variant, EngineVariant::Vulkan, "Vulkan (GPU)").changed();
                        });
                        ui.end_row();

                        ui.label("llama.cpp");
                        ui.horizontal(|ui| {
                            let v = self.cfg.engine_variant;
                            match &self.engine_dl {
                                Some(p) if !p.finished.load(Ordering::Relaxed) => {
                                    bar(ui, p.fraction(), 260.0, p.label());
                                }
                                _ => {
                                    match engine::installed_version(v) {
                                        Some(ver) => ui.label(format!("✔ installed ({ver})")),
                                        None => ui.colored_label(Color32::LIGHT_RED, "not installed"),
                                    };
                                    let txt = if engine::installed_version(v).is_some() { "Update" } else { "⬇ Install engine" };
                                    if ui.button(txt).clicked() {
                                        self.start_engine_install();
                                    }
                                    if let Some(e) = self.engine_dl.as_ref().and_then(|p| p.error()) {
                                        err_label(ui, e);
                                    }
                                }
                            }
                        });
                        ui.end_row();

                        ui.label("Translation model");
                        egui::ComboBox::from_id_salt("lm")
                            .width(360.0)
                            .selected_text(if self.cfg.local_model.is_empty() { "— choose in Models tab —" } else { &self.cfg.local_model })
                            .show_ui(ui, |ui| {
                                for m in &self.local {
                                    changed |= ui.selectable_value(&mut self.cfg.local_model, m.file.clone(), &m.file).changed();
                                }
                            });
                        ui.end_row();

                        self.ocr_model_row(ui, &mut changed);
                        ui.label("Context size");
                        ui.horizontal(|ui| {
                            let max = self.model_ctx_max().unwrap_or(32768).max(2048);
                            changed |= ui
                                .add(egui::Slider::new(&mut self.cfg.ctx_size, 2048..=max).show_value(false).clamping(egui::SliderClamping::Never))
                                .changed();
                            changed |= ui.add(egui::DragValue::new(&mut self.cfg.ctx_size).speed(256.0).suffix(" tokens")).changed();
                            let note = match self.model_ctx_max() {
                                Some(m) => format!("model supports {m}"),
                                None => "model unknown, max 32768".into(),
                            };
                            ui.label(RichText::new(note).weak().small());
                        });
                        ui.end_row();
                        ui.label("CPU threads");
                        changed |= ui.add(egui::Slider::new(&mut self.cfg.threads, 0..=64).text("0 = auto")).changed();
                        ui.end_row();
                        ui.label("Keep model in RAM");
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::Slider::new(&mut self.cfg.keep_alive_min, 0..=240).suffix(" min")).changed();
                            ui.label(RichText::new("0 = until app exits").weak().small());
                        });
                        ui.end_row();
                        ui.label("Timeout");
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::DragValue::new(&mut self.cfg.image_timeout_s).range(30..=36000).suffix(" s")).changed();
                            ui.label(RichText::new("waiting time for an OCR answer").weak().small());
                        });
                        ui.end_row();
                        ui.label("On exit");
                        changed |= ui.checkbox(&mut self.cfg.unload_on_exit, "Unload model (stop engine) when Txyne quits").changed();
                        ui.end_row();
                        ui.label("Port");
                        changed |= ui.add(egui::DragValue::new(&mut self.cfg.port).range(1024..=65535)).changed();
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        match self.engine.state() {
                            EngineState::Ready(_) | EngineState::Loading(_) => {
                                if ui.button("⏏ Unload model now").clicked() {
                                    self.engine.stop();
                                }
                            }
                            _ => {
                                if ui.button("▶ Load model now").clicked() {
                                    let (e, c) = (self.engine.clone(), self.cfg.clone());
                                    let ctx = self.ctx.clone();
                                    std::thread::spawn(move || {
                                        let _ = e.ensure_running(&c);
                                        ctx.request_repaint();
                                    });
                                }
                            }
                        }
                        if ui.button("📂 Data folder").clicked() {
                            open_path(&crate::config::data_dir());
                        }
                    });
                }
            }

            section(ui, "Generation");
            egui::Grid::new("gen").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Temperature");
                changed |= ui.add(egui::Slider::new(&mut self.cfg.temperature, 0.0..=1.5).step_by(0.05)).changed();
                ui.end_row();
                Self::prompt_editor(ui, "System prompt", &mut self.cfg.system_prompt, "Placeholders: {source} {target}", DEFAULT_PROMPT, &mut changed);
                Self::prompt_editor(ui, "OCR/Vision prompt", &mut self.cfg.image_prompt, "Sent with every image", crate::config::DEFAULT_IMAGE_PROMPT, &mut changed);
                ui.label("Pictures");
                changed |= ui
                    .checkbox(&mut self.cfg.keep_picture, "Keep formatting in translated pictures")
                    .on_hover_text("Pictures and scanned PDFs are translated in place: the text changes, the layout stays. Save writes the file. Off: the picture is read as text by the vision model.")
                    .changed();
                ui.end_row();
            });

            section(ui, "Languages");
            ui.horizontal(|ui| {
                ui.label("Smart pair: text in");
                changed |= code_combo(ui, "prim", &mut self.cfg.primary_lang, &[]);
                ui.label("translate to");
                changed |= code_combo(ui, "sec", &mut self.cfg.secondary_lang, &[]);
                ui.label("(anything else goes to the primary language)");
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Favourite languages");
                while self.cfg.favorite_langs.len() < 3 {
                    self.cfg.favorite_langs.push("en".into());
                }
                for i in 0..3 {
                    let mut v = self.cfg.favorite_langs[i].clone();
                    if code_combo(ui, &format!("fav{i}"), &mut v, &[]) {
                        self.cfg.favorite_langs[i] = v;
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new("Pinned at the top of the language lists next to the translate button. In any list, press a letter to jump to a language, Enter to choose.").weak().small());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Extra languages");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.extra_languages)
                        .hint_text("e.g. sw Swahili, eu Basque")
                        .desired_width(380.0),
                );
                if field_menu(&r, &mut self.cfg.extra_languages) || r.changed() {
                    lang::set_extra(&self.cfg.extra_languages);
                    changed = true;
                }
            });
            ui.label(
                RichText::new(format!(
                    "{} built-in languages. Add more as \"code Name\", separated by commas; they appear in every language list.",
                    lang::LANGUAGES.len()
                ))
                .weak()
                .small(),
            );

            section(ui, "Appearance");
            ui.horizontal(|ui| {
                ui.label("Theme");
                for (v, l) in [("dark", "Dark"), ("light", "Light"), ("system", "System")] {
                    changed |= ui.radio_value(&mut self.cfg.theme, v.to_string(), l).changed();
                }
            });

            section(ui, "Hotkey & behaviour");
            ui.horizontal(|ui| {
                ui.label("Global hotkey");
                let r = ui.add(egui::TextEdit::singleline(&mut self.hotkey_edit).desired_width(160.0));
                field_menu(&r, &mut self.hotkey_edit);
                if ui.button("Apply").clicked() {
                    self.cfg.hotkey = self.hotkey_edit.trim().to_string();
                    self.apply_hotkey();
                    changed = true;
                }
                ui.label(RichText::new(&self.hotkey_msg).weak().small());
            });
            ui.label(RichText::new("Format e.g. Ctrl+Alt+T, Ctrl+Shift+Space, Alt+F1").weak().small());
            changed |= ui.checkbox(&mut self.cfg.capture_selection, "Hotkey takes the text selected in the active app").changed();
            changed |= ui.checkbox(&mut self.cfg.auto_translate_on_hotkey, "…and translates it immediately").changed();
            changed |= ui.checkbox(&mut self.cfg.notify_on_done, "Notification bubble when a translation is done").changed();
            ui.indent("nb", |ui| {
                changed |= ui.checkbox(&mut self.cfg.notify_only_background, "only when Txyne is in the background").changed();
            });
            changed |= ui.checkbox(&mut self.cfg.start_hidden, "Start hidden in tray").changed();
            changed |= ui.checkbox(&mut self.cfg.close_to_tray, "Close button hides to tray (otherwise it quits and frees RAM)").changed();
            changed |= ui.checkbox(&mut self.cfg.hide_on_minimize, "Hide to system tray when minimized").changed();

            section(ui, "Voice input");
            changed |= ui.checkbox(&mut self.cfg.voice_enabled, "Enable push-to-talk (speech model runs on CPU)").changed();
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut self.cfg.voice_preload, "Load voice model at startup (~1.5 GB RAM, instant first use)").changed();
                if self.transcriber.is_loaded() && ui.small_button("Unload now").clicked() {
                    self.transcriber.unload();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Microphone");
                let cur = if self.cfg.mic_device.is_empty() { "System default".to_string() } else { self.cfg.mic_device.clone() };
                egui::ComboBox::from_id_salt("mic_dev").width(320.0).selected_text(cur).show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.cfg.mic_device, String::new(), "System default").changed();
                    for d in voice::input_devices() {
                        changed |= ui.selectable_value(&mut self.cfg.mic_device, d.clone(), d).changed();
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Voice model");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.voice_model_edit)
                        .hint_text("owner/repo, e.g. istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13")
                        .desired_width(380.0),
                );
                field_menu(&r, &mut self.voice_model_edit);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let norm = voice::normalize_spec(&self.voice_model_edit);
                let edited = norm.as_deref().is_some_and(|n| n != self.cfg.voice_model);
                if ui.add_enabled(edited, egui::Button::new("Apply")).clicked() || (enter && edited) {
                    self.cfg.voice_model = norm.unwrap();
                    self.voice_model_edit = self.cfg.voice_model.clone();
                    self.transcriber.unload();
                    self.voice_dl = None;
                    changed = true;
                }
                if self.cfg.voice_model != voice::DEFAULT_VOICE_MODEL && ui.small_button("Default").clicked() {
                    self.cfg.voice_model = voice::DEFAULT_VOICE_MODEL.into();
                    self.voice_model_edit = self.cfg.voice_model.clone();
                    self.transcriber.unload();
                    self.voice_dl = None;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Always keep the ending @onnx-asr-v0.13.").small().color(accent()));
                ui.hyperlink_to(RichText::new("Find voice models on Hugging Face").small(), "https://huggingface.co/istupakov?search_models=onnx");
            });
            if voice::last_recording_path().exists() && ui.small_button("▶ Play last recording").on_hover_text("What the speech model heard (16 kHz mono)").clicked() {
                open_path(&voice::last_recording_path());
            }
            ui.label(
                RichText::new("Any NeMo Canary or Parakeet ONNX export from Hugging Face (onnx-asr layout), not GGUF. istupakov models need @onnx-asr-v0.13, e.g. istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13.")
                    .weak()
                    .small(),
            );
            let installed = voice::is_installed(&self.cfg.voice_model);
            // Name typed in the field but not applied yet.
            let edited_spec = voice::normalize_spec(&self.voice_model_edit).filter(|n| *n != self.cfg.voice_model);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if edited_spec.is_some() { "new model typed – not applied yet" } else if installed { "✔ voice model installed" } else { "voice model not installed" })
                        .weak()
                        .small(),
                );
                match &self.voice_dl {
                    Some(p) if !p.finished.load(Ordering::Relaxed) => {
                        bar(ui, p.fraction(), 260.0, p.label());
                    }
                    Some(p) if p.error().is_some() && edited_spec.is_none() => {
                        err_label(ui, p.error().unwrap());
                        if ui.small_button("Retry").clicked() {
                            self.start_voice_install();
                        }
                    }
                    _ if !installed || edited_spec.is_some() => {
                        // Downloads what is in the field (applying it first), not only the saved model.
                        let target = edited_spec.clone().unwrap_or_else(|| self.cfg.voice_model.clone());
                        let already = voice::is_installed(&target);
                        let label = if already { "Use this model".to_string() } else { format!("⬇ Download {}", voice::display_name(&target)) };
                        if ui.button(label).clicked() {
                            if edited_spec.is_some() {
                                self.cfg.voice_model = target.clone();
                                self.voice_model_edit = target.clone();
                                self.transcriber.unload();
                                self.voice_dl = None;
                                changed = true;
                            }
                            if !already {
                                self.start_voice_install();
                            }
                        }
                    }
                    _ => {}
                }
                // A download that ended without error but left an incomplete install.
                if let Some(p) = &self.voice_dl {
                    if p.finished.load(Ordering::Relaxed) && p.error().is_none() && !installed && edited_spec.is_none() {
                        err_label(ui, "Download finished, but the model is not complete. Press Download again.");
                    }
                }
            });
        });
        if changed {
            self.save();
        }
    }

    // ------------------------------------------------------------ About

    fn ui_about(&mut self, ui: &mut egui::Ui) {
        let b = crate::brand::brand();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(t) = &self.logo {
                    ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(56.0, 56.0)));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&b.name).heading().strong());
                    ui.label(format!("Version {}", update::VERSION));
                    if !b.tagline.is_empty() {
                        ui.label(RichText::new(&b.tagline).weak());
                    }
                    if !b.vendor.is_empty() {
                        ui.label(RichText::new(&b.vendor).weak().small());
                    }
                });
            });
            if let Some(p) = &self.update_prog {
                ui.add_space(8.0);
                if let Some(e) = p.error() {
                    err_label(ui, e);
                    if ui.button("OK").clicked() {
                        self.update_prog = None;
                    }
                } else {
                    bar(ui, p.fraction(), 360.0, p.label());
                }
            }

            section(ui, "Components and updates");
            ui.label(RichText::new("Each part that can be updated on its own has its own button. Libraries built into the program update together with it.").weak().small());
            ui.add_space(6.0);
            self.llama_check.poll();
            self.babel_check.poll();
            self.voice_check.poll();
            egui::Grid::new("tools").num_columns(4).striped(true).spacing([18.0, 8.0]).show(ui, |ui| {
                ui.strong("Component");
                ui.strong("Purpose");
                ui.strong("Installed");
                ui.strong("Update");
                ui.end_row();

                // The app itself
                ui.label(&b.name);
                ui.label(RichText::new("This program").weak());
                ui.label(update::VERSION);
                ui.horizontal(|ui| self.ui_app_update(ui));
                ui.end_row();

                // llama.cpp
                let v = self.cfg.engine_variant;
                let installed = engine::installed_version(v).map(|x| x.trim().to_string());
                ui.label("llama.cpp");
                ui.label(RichText::new(format!("Translation engine ({})", v.label())).weak());
                ui.label(installed.clone().unwrap_or_else(|| "not installed".into()));
                ui.horizontal(|ui| match &self.engine_dl {
                    Some(p) if !p.finished.load(Ordering::Relaxed) => {
                        bar(ui, p.fraction(), 200.0, p.label());
                    }
                    _ => {
                        if let Some(e) = self.engine_dl.as_ref().and_then(|p| p.error()) {
                            err_label(ui, e);
                        }
                        match (&installed, &self.llama_check.res.clone()) {
                            (None, _) => {
                                if ui.small_button("⬇ Install").clicked() {
                                    self.start_engine_install();
                                }
                            }
                            (Some(cur), Some(Ok(latest))) if latest != cur => {
                                if ui.small_button(format!("⬆ Update to {latest}")).clicked() {
                                    self.start_engine_install();
                                }
                            }
                            (Some(_), Some(Ok(_))) => {
                                ui.label("✔ latest");
                            }
                            (Some(_), res) => {
                                if self.llama_check.busy() {
                                    ui.spinner();
                                } else if ui.small_button("Check").clicked() {
                                    self.llama_check.start(&self.ctx, move || engine::latest_tag(v));
                                }
                                if let Some(Err(e)) = res {
                                    ui.label(RichText::new(e).weak().small());
                                }
                            }
                        }
                    }
                });
                ui.end_row();

                // Speech model
                let spec = self.cfg.voice_model.clone();
                let installed = voice::is_installed(&spec);
                ui.label(voice::display_name(&spec));
                ui.label(RichText::new("Speech-to-text model").weak());
                ui.label(if installed { "installed" } else { "not installed" });
                ui.horizontal(|ui| match &self.voice_dl {
                    Some(p) if !p.finished.load(Ordering::Relaxed) => {
                        bar(ui, p.fraction(), 200.0, p.label());
                    }
                    _ => {
                        if let Some(e) = self.voice_dl.as_ref().and_then(|p| p.error()) {
                            err_label(ui, e);
                        }
                        let local = voice::installed_revision(&spec);
                        match (installed, &self.voice_check.res.clone()) {
                            (false, _) => {
                                if ui.small_button("⬇ Download").clicked() {
                                    self.start_voice_install();
                                }
                            }
                            (true, Some(Ok(remote))) if local.as_deref() != Some(remote.as_str()) => {
                                if ui.small_button("⬆ Update").on_hover_text("Downloads the current files from Hugging Face").clicked() {
                                    self.transcriber.unload();
                                    voice::remove(&spec);
                                    self.voice_check = Check::default();
                                    self.start_voice_install();
                                }
                            }
                            (true, Some(Ok(_))) => {
                                ui.label("✔ latest");
                            }
                            (true, res) => {
                                if self.voice_check.busy() {
                                    ui.spinner();
                                } else if ui.small_button("Check").clicked() {
                                    let s = spec.clone();
                                    self.voice_check.start(&self.ctx, move || voice::remote_revision(&s));
                                }
                                if let Some(Err(e)) = res {
                                    ui.label(RichText::new(e).weak().small());
                                }
                            }
                        }
                    }
                });
                ui.end_row();

                let fixed: [(&str, &str, &str); 8] = [
                    ("ONNX Runtime", "Runs the speech model on CPU", "1.24.2"),
                    ("transcribe-rs", "Speech-to-text library (same as Handy)", "0.3"),
                    ("egui / eframe", "User interface", "0.38"),
                    ("whatlang", "Offline language guess", "0.18"),
                    ("cpal", "Microphone capture", "0.18"),
                    ("global-hotkey · tray-icon", "System-wide shortcut and tray icon", "0.11 · 0.28"),
                    ("Hugging Face", "Model downloads", "online"),
                    ("GitHub Releases", "llama.cpp builds and app updates", "online"),
                ];
                for (n, p, v) in fixed {
                    ui.label(n);
                    ui.label(RichText::new(p).weak());
                    ui.label(v);
                    ui.label(RichText::new(if v == "online" { "–" } else { "updates with the program" }).weak().small());
                    ui.end_row();
                }
            });
            section(ui, "Translate PDFs and keep their layout");
            ui.label(RichText::new("Uses BabelDOC, a free add-on. With it, a translated PDF keeps its pictures, tables and columns. Without it, you get plain text. One download of a few hundred MB, runs on your computer.").weak().small());
            ui.add_space(6.0);
            let babel_ver = crate::babeldoc::installed_version();
            match &babel_ver {
                Some(v) => ui.label(format!("✔ installed {v}")),
                None => ui.colored_label(Color32::LIGHT_RED, "not installed"),
            };
            ui.horizontal(|ui| {
                match &self.babel_dl {
                    Some(p) if !p.finished.load(Ordering::Relaxed) => {
                        bar(ui, p.fraction(), 200.0, p.label());
                    }
                    _ => {
                        if let Some(e) = self.babel_dl.as_ref().and_then(|p| p.error()) {
                            err_label(ui, e);
                        }
                        let txt = if babel_ver.is_some() { "Reinstall" } else { "⬇ Install" };
                        if ui.small_button(txt).on_hover_text("Downloads Python and BabelDOC into Txyne's data folder, once").clicked() {
                            self.start_babel_install();
                        }
                        if babel_ver.is_some() && ui.small_button("Remove").clicked() {
                            self.babel_confirm_remove = true;
                        }
                        if let Some(cur) = babel_ver.clone() {
                            // Update: the newest release on PyPI. Rollback: the pinned, tested version.
                            match &self.babel_check.res.clone() {
                                _ if self.babel_check.busy() => {
                                    ui.spinner();
                                }
                                Some(Ok(latest)) if *latest != cur => {
                                    if ui.small_button(format!("⬆ Update to {latest}")).on_hover_text("Installs the newest BabelDOC; the working one is kept if it fails").clicked() {
                                        self.start_babel_switch(latest.clone());
                                    }
                                }
                                Some(Ok(_)) => {
                                    ui.label("✔ latest");
                                }
                                _ => {
                                    if ui.small_button("Check").clicked() {
                                        self.babel_check.start(&self.ctx, crate::babeldoc::latest_version);
                                    }
                                }
                            }
                            // Rollback goes to the pinned version that Txyne was tested with.
                            if cur != crate::babeldoc::BABELDOC_VERSION {
                                let pinned = crate::babeldoc::BABELDOC_VERSION.to_string();
                                if ui.small_button(format!("↩ Rollback to {pinned}")).on_hover_text("Goes back to the version Txyne was tested with").clicked() {
                                    self.start_babel_switch(pinned);
                                }
                            }
                            if let Some(Err(e)) = &self.babel_check.res {
                                ui.label(RichText::new(e).weak().small());
                            }
                        }
                    }
                }
            });

            if self.babel_confirm_remove {
                ui.label(RichText::new("Delete BabelDOC from Txyne's data folder and its layout-model cache in your user profile (.cache\\babeldoc)? Txyne can download it again later.").small());
                ui.horizontal(|ui| {
                    if ui.small_button("Yes, delete").clicked() {
                        self.babel_confirm_remove = false;
                        self.babel_remove_error = match crate::babeldoc::remove() {
                            Ok(()) => None,
                            Err(e) => Some(format!("{e:#}")),
                        };
                    }
                    if ui.small_button("Cancel").clicked() {
                        self.babel_confirm_remove = false;
                    }
                });
            }
            if let Some(e) = &self.babel_remove_error {
                err_label(ui, e);
            }
            section(ui, "Log");
            ui.label(RichText::new(format!("Errors are written to {}", crate::applog::path().display())).weak().small());
            if ui.button("Open log file").clicked() {
                let _ = crate::docs::open_file(&crate::applog::path());
            }
            section(ui, "Readable document formats");
            ui.label(RichText::new("Drop a file on the Translate tab and its text is loaded into the input field. Everything is read by libraries built into the program, so nothing is downloaded. Images are read by a vision model on the API endpoint (OCR).").weak().small());
            ui.add_space(6.0);
            egui::Grid::new("formats").num_columns(2).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                ui.strong("Format");
                ui.strong("How the text is read");
                ui.end_row();
                let rows: [(&str, &str); 9] = [
                    ("PDF", "Text layer of the PDF. With BabelDOC installed the layout is kept. Scanned pages: tick Keep formatting in translated pictures, or they are read by the vision model"),
                    ("DOCX", "Word document XML inside the file (paragraphs, tabs, line breaks)"),
                    ("ODT", "OpenDocument XML inside the file (paragraphs, headings, spaces)"),
                    ("EPUB", "Chapters in reading order, with markup removed"),
                    ("RTF", "Built-in RTF reader (Windows-1250 or 1252 characters)"),
                    ("TXT · MD · CSV · JSON", "Plain text as is (UTF-8, or Windows-1250 when not UTF-8)"),
                    ("HTML", "Tags, scripts and styles removed, entities decoded"),
                    ("SRT · VTT", "Subtitle text only, without numbers and timestamps"),
                    ("Other files", "Not read; the file is rejected with a message"),
                ];
                for (f, how) in rows {
                    ui.label(f);
                    ui.label(RichText::new(how).weak());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            if !b.website.is_empty() {
                ui.hyperlink_to(&b.website, &b.website);
            }
            ui.label(RichText::new("MIT license · all processing happens on your computer").weak().small());
        });
    }

    /// Update / rollback cell for the program itself.
    fn ui_app_update(&mut self, ui: &mut egui::Ui) {
        if self.update_prog.is_some() {
            return;
        }
        if self.latest_rx.is_some() {
            ui.spinner();
            return;
        }
        let latest = self.latest.as_ref().and_then(|r| r.as_ref().ok());
        match update::decide(latest) {
            update::Action::Upgrade(r) => {
                let btn = egui::Button::new(RichText::new(format!("⬆ Update to {}", r.version)).strong().color(Color32::WHITE)).fill(accent());
                if ui.add(btn).on_hover_text(r.notes.lines().take(6).collect::<Vec<_>>().join("\n")).clicked() {
                    let p = Progress::new("Starting…");
                    self.update_prog = Some(p.clone());
                    std::thread::spawn(move || update::upgrade(r, p));
                }
            }
            update::Action::Rollback(v) => {
                if ui.small_button(format!("↩ Rollback to {v}")).on_hover_text("You are on the latest version").clicked() {
                    let p = Progress::new("Starting…");
                    self.update_prog = Some(p.clone());
                    std::thread::spawn(move || update::rollback(v, p));
                }
            }
            update::Action::UpToDate => match &self.latest {
                Some(Err(e)) => {
                    ui.label(RichText::new(e).weak().small());
                }
                Some(Ok(_)) => {
                    ui.label("✔ latest");
                }
                None => {}
            },
        }
        if ui.small_button("Check").clicked() {
            self.check_update();
        }
    }

    // ------------------------------------------------------------ status bar

    fn ui_status(&mut self, ui: &mut egui::Ui) {
        // The whole status line uses the small text style, so the bar stays slim.
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        ui.horizontal(|ui| {
            match self.cfg.backend {
                Backend::Local => {
                    let (dot, st) = match self.engine.state() {
                        EngineState::Ready(_) => (Color32::from_rgb(80, 200, 120), "ready"),
                        EngineState::Loading(_) => (Color32::from_rgb(230, 180, 60), "loading"),
                        EngineState::Stopped => (Color32::GRAY, "unloaded"),
                        EngineState::Error(_) => (Color32::from_rgb(230, 90, 90), "error"),
                    };
                    if matches!(self.engine.state(), EngineState::Loading(_)) {
                        ui.spinner();
                    } else {
                        ui.label(RichText::new("•").color(dot).size(11.0));
                    }
                    let model = if self.cfg.local_model.is_empty() { "no model" } else { self.cfg.local_model.as_str() };
                    if matches!(self.engine.state(), EngineState::Loading(_)) {
                        ui.label(RichText::new(format!("Loading {model} into RAM…")).color(Color32::from_rgb(230, 180, 60)).small().strong());
                    } else {
                        ui.label(RichText::new(format!("llama.cpp {} · {model} · {st}", self.cfg.engine_variant.label())).small());
                    }
                    if let EngineState::Error(e) = self.engine.state() {
                        ui.label(RichText::new("⚠").color(Color32::LIGHT_RED)).on_hover_text(e);
                    }
                }
                Backend::Api => {
                    ui.label(RichText::new("•").color(Color32::from_rgb(90, 160, 240)).size(11.0));
                    let model = if self.cfg.api_model.is_empty() { "(default)" } else { self.cfg.api_model.as_str() };
                    ui.label(RichText::new(format!("API {} · {model}", self.cfg.api_url)).small());
                }
            }
            if self.transcriber.is_loading() {
                ui.separator();
                ui.spinner();
                ui.label(RichText::new("Loading voice model into RAM…").color(Color32::from_rgb(230, 180, 60)).strong());
            }
            ui.separator();
            if self.last_tps > 0.0 {
                ui.label(format!("{:.1} tk/s", self.last_tps)).on_hover_text(format!("{} tokens last translation", self.last_tokens));
            } else {
                ui.label("– tk/s");
            }
            ui.separator();
            match self.last_total {
                Some(d) => ui.label(format!("last {:.1} s", d.as_secs_f32())).on_hover_text("Total time of the last translation (incl. language detection and model loading)"),
                None => ui.label("last – s"),
            };
            ui.separator();
            let mut ram = format!("FreeRAM {} · app {}", human_bytes(self.ram_free), human_bytes(self.ram_app));
            if self.ram_engine > 0 {
                ram.push_str(&format!(" · engine {}", human_bytes(self.ram_engine)));
            }
            ui.label(ram);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(&self.cfg.hotkey).weak().small());
            });
        });
    }
}

impl eframe::App for TxyneApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        self.poll_translation();
        self.poll_misc();
        // Keep each file's start and its time once Done, from the status it has now.
        for d in self.queue.iter_mut() {
            match d.status {
                DocStatus::Reading | DocStatus::Translating => {
                    if d.took.is_some() {
                        d.took = None;
                        d.started = None;
                    }
                    d.started.get_or_insert_with(Instant::now);
                }
                DocStatus::Done => {
                    if d.took.is_none() {
                        d.took = d.started.map(|t| t.elapsed());
                    }
                }
                _ => {
                    d.started = None;
                    d.took = None;
                }
            }
        }
        // When the last running file ends, the panes show the selected row, with its own text and translation.
        let working_now = self.working();
        if !working_now && !self.reading() {
            self.stopping = false;
        }
        if self.was_working && !working_now {
            self.peeking = false;
            if let Some(i) = self.selected.filter(|&i| i < self.queue.len()) {
                self.select_queue_item(i);
            }
        }
        self.was_working = working_now;
        self.refresh_resources();
        ctx.set_theme(match self.cfg.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "system" => egui::ThemePreference::System,
            _ => egui::ThemePreference::Dark,
        });

        // Close button → hide to tray (Quit is in the tray menu).
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.cfg.close_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            platform::hide_window();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        // Minimize → hide to tray as well (restore via tray icon or hotkey).
        if self.cfg.hide_on_minimize && ctx.input(|i| i.viewport().minimized.unwrap_or(false)) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            platform::hide_window();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        // Tray watchdog: if Windows dropped the icon, rebuild it.
        if cfg!(windows) && self.last_tray_check.elapsed() > Duration::from_secs(3) {
            self.last_tray_check = Instant::now();
            let missing = self.tray.as_ref().map(|t| t.rect().is_none()).unwrap_or(true);
            self.tray_misses = if missing { self.tray_misses + 1 } else { 0 };
            if self.tray_misses >= 2 {
                self.tray_misses = 0;
                self.tray = None;
                self.tray = build_tray(self.tray_tx.clone(), ctx.clone());
            }
        }
        // Text pasted while no field has focus (e.g. dictation apps such as Handy that
        // press Ctrl+V into the window) goes into the left panel instead of being dropped.
        if self.tab == Tab::Translate && ctx.memory(|m| m.focused().is_none()) {
            let incoming: String = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Paste(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect()
            });
            if !incoming.is_empty() {
                self.input.push_str(&incoming);
                self.focus_input = true;
            }
        }
        // Periodic refresh for status bar / keep-alive. While a picture waits for the model, one frame a second is enough.
        let slow_wait = self.busy || !crate::ocr::note().is_empty() || crate::ocr::elapsed().is_some();
        ctx.request_repaint_after(Duration::from_secs(if slow_wait { 1 } else { 2 }));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ui_preview(&ctx);
        // Files dropped on the window: one goes into the input field, several go into the queue.
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| {
                    let p = f.path();
                    (!p.as_os_str().is_empty()).then(|| p.to_path_buf())
                })
                .collect()
        });
        if !dropped.is_empty() {
            self.offer_or_start(&ctx, dropped);
        }
        // Ctrl+V with a picture and no text on the clipboard: egui sends the picture as PasteImage.
        // It goes into the file list like a dropped file. Text pastes stay with the text fields.
        let pasted: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PasteImage(img) => save_pasted_picture(img),
                    _ => None,
                })
                .collect()
        });
        if !pasted.is_empty() && self.tab == Tab::Translate && !self.working() {
            self.offer_or_start(&ctx, pasted);
        }
        self.ui_babel_offer(&ctx);
        // While a file is held over the window, show where it goes.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let rect = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_hint")));
            painter.rect_filled(rect, 0.0, Color32::from_black_alpha(160));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop the document to read its text",
                egui::FontId::proportional(22.0),
                Color32::WHITE,
            );
        }
        // Shortcuts
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)) && !self.working() {
            self.start_translation();
        }
        // Esc minimises to the taskbar ("Hide to system tray when minimized" still applies).
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        egui::Panel::top("tabs").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if self.logo.is_none() {
                    let b = crate::brand::brand();
                    let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::brand::logo_scaled(128));
                    self.logo = Some(ui.ctx().load_texture("logo", img, egui::TextureOptions::LINEAR));
                    let _ = b;
                }
                if let Some(t) = &self.logo {
                    ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(26.0, 26.0)));
                }
                ui.label(RichText::new(&crate::brand::brand().name).strong().size(18.0).color(accent()));
                ui.add_space(12.0);
                ui.selectable_value(&mut self.tab, Tab::Translate, "Translate");
                ui.selectable_value(&mut self.tab, Tab::Models, "Models");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Settings");
                ui.selectable_value(&mut self.tab, Tab::About, "About");
            });
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(0.0);
            self.ui_status(ui);
            ui.add_space(0.0);
        });
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Translate => self.ui_translate(ui),
            Tab::Models => self.ui_models(ui),
            Tab::Settings => self.ui_settings(ui),
            Tab::About => self.ui_about(ui),
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cfg.save();
        self.engine.shutdown(&self.cfg);
    }
}

// ------------------------------------------------------------ helpers

/// Progress bar whose full text is shown on hover (long labels are cut off in the bar).
fn bar(ui: &mut egui::Ui, fraction: f32, width: f32, text: impl Into<String>) {
    let text = text.into();
    ui.add(egui::ProgressBar::new(fraction).desired_width(width).text(text.clone())).on_hover_text(text);
}

/// Red message, cut to fit the line, with the whole text on hover and a right-click "Copy".
fn err_label(ui: &mut egui::Ui, text: impl Into<String>) {
    let text: String = text.into();
    let r = ui
        .add(egui::Label::new(RichText::new(&text).color(Color32::from_rgb(230, 90, 90))).wrap().sense(egui::Sense::click()))
        .on_hover_text(&text);
    r.context_menu(|ui| {
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(text.clone());
            ui.close();
        }
    });
}

/// A picture pasted with Ctrl+V, saved as a PNG in the temp folder. None if it cannot be saved.
fn save_pasted_picture(img: &egui::ColorImage) -> Option<std::path::PathBuf> {
    let [w, h] = img.size();
    let rgba = image::RgbaImage::from_raw(w as u32, h as u32, img.as_raw().to_vec())?;
    let dir = std::env::temp_dir().join("txyne-pasted");
    std::fs::create_dir_all(&dir).ok()?;
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    let path = dir.join(format!("pasted-{millis}.png"));
    rgba.save(&path).ok()?;
    Some(path)
}

/// Right-click menu with Paste / Copy / Clear for a text field.
fn field_menu(r: &egui::Response, value: &mut String) -> bool {
    let mut changed = false;
    r.context_menu(|ui| {
        if ui.button("Paste").clicked() {
            if let Some(t) = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()) {
                value.push_str(t.trim());
                changed = true;
            }
            ui.close();
        }
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(value.clone());
            ui.close();
        }
        if ui.button("Clear").clicked() {
            value.clear();
            changed = true;
            ui.close();
        }
    });
    changed
}

/// Extension used for a translation of the named file. Images read by OCR come out as plain text.
fn output_ext_for(name: &str) -> String {
    let path = std::path::Path::new(name);
    if crate::docs::is_image(path) {
        return "txt".into();
    }
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Translates the text inside a picture and saves the copy next to it (`name-<code>.png`).
/// The lines are found by the built-in OCR; the translation runs on the configured model.
fn translate_picture(path: &std::path::Path, cfg: &crate::config::Config, engine: &crate::engine::Engine, cancel: &Arc<AtomicBool>) -> Result<(Vec<u8>, String), String> {
    log::info!("picture: start {}", path.display());
    if is_pdf(path) {
        return translate_picture_pdf(path, cfg, engine, cancel);
    }
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgb8();
    translate_picture_image(img, cfg, engine, cancel)
}

/// A scanned PDF: each page picture is translated in place; the pages go back into a PDF.
/// A page without text is kept as it is.
fn translate_picture_pdf(path: &std::path::Path, cfg: &crate::config::Config, engine: &crate::engine::Engine, cancel: &Arc<AtomicBool>) -> Result<(Vec<u8>, String), String> {
    let pages = crate::docs::pdf_page_images(path).map_err(|e| format!("{e:#}"))?;
    if pages.is_empty() {
        return Err("no pictures found in the PDF".into());
    }
    let mut out = Vec::new();
    let mut tgt = String::new();
    for (i, (bytes, _mime)) in pages.iter().enumerate() {
        log::info!("picture pdf: page {} of {}", i + 1, pages.len());
        let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_rgb8();
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        match translate_picture_image(img.clone(), cfg, engine, cancel) {
            Ok((png, t)) => {
                tgt = t;
                out.push(png);
            }
            Err(e) if e.contains("no text found") => {
                let mut png = Vec::new();
                image::DynamicImage::ImageRgb8(img)
                    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                out.push(png);
            }
            Err(e) => return Err(e),
        }
    }
    if tgt.is_empty() {
        tgt = lang::smart_target("", &cfg.primary_lang, &cfg.secondary_lang);
    }
    Ok((build_pdf(&out)?, tgt))
}

/// Puts each page picture (PNG) on one PDF page of its own size, in order.
fn build_pdf(pages: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    use lopdf::{Dictionary, Document, Object, Stream};
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for png in pages {
        let img = image::load_from_memory(png).map_err(|e| e.to_string())?.to_rgb8();
        let (w, h) = img.dimensions();
        let mut idict = Dictionary::new();
        idict.set("Type", Object::Name(b"XObject".to_vec()));
        idict.set("Subtype", Object::Name(b"Image".to_vec()));
        idict.set("Width", i64::from(w));
        idict.set("Height", i64::from(h));
        idict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        idict.set("BitsPerComponent", 8i64);
        let mut image_stream = Stream::new(idict, img.into_raw());
        image_stream.compress().map_err(|e| e.to_string())?;
        let image_id = doc.add_object(image_stream);
        let content = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
        let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let mut xobjects = Dictionary::new();
        xobjects.set("Im0", Object::Reference(image_id));
        let mut resources = Dictionary::new();
        resources.set("XObject", Object::Dictionary(xobjects));
        let mut page = Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(pages_id));
        page.set(
            "MediaBox",
            Object::Array(vec![Object::Integer(0), Object::Integer(0), Object::Integer(i64::from(w)), Object::Integer(i64::from(h))]),
        );
        page.set("Resources", Object::Dictionary(resources));
        page.set("Contents", Object::Reference(content_id));
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let count = kids.len() as i64;
    let mut tree = Dictionary::new();
    tree.set("Type", Object::Name(b"Pages".to_vec()));
    tree.set("Kids", Object::Array(kids));
    tree.set("Count", count);
    doc.objects.insert(pages_id, Object::Dictionary(tree));
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Translates the text in one picture; the picture keeps its layout. Returns PNG bytes and the target code.
/// The OCR/Vision Model reads the text of each detected area, one area at a time, with no translation.
/// Returns the lines that have text. Fails when the model errors or the whole reading takes too long.
fn read_areas_with_vision(
    img: &image::RgbImage,
    boxes: &[[u32; 4]],
    base: &str,
    key: &str,
    model: &str,
    cfg: &crate::config::Config,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<crate::imgtrans::Line>, String> {
    const PROMPT: &str = "Read the text in this image exactly as written, in its original language. Do not translate. Output only the text, nothing else. If there is no text, output nothing.";
    let timeout = std::time::Duration::from_secs(u64::from(cfg.image_timeout_s.clamp(30, 300)));
    let budget = std::time::Duration::from_secs(1200);
    let started = std::time::Instant::now();
    let n = boxes.len();
    log::info!("picture: reading {n} areas with the vision model {model}");
    let mut lines = Vec::new();
    for (i, b) in boxes.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            crate::ocr::set_note("");
            return Err("Cancelled".into());
        }
        if started.elapsed() > budget {
            return Err(format!("the vision model took more than {} minutes", budget.as_secs() / 60));
        }
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let crop = image::imageops::crop_imm(img, b[0], b[1], w, h).to_image();
        // A small line is enlarged: a vision model reads small text poorly.
        let k = (48.0 / h.max(1) as f32).clamp(1.0, 4.0);
        let crop = if k > 1.0 {
            image::imageops::resize(&crop, (w as f32 * k).round() as u32, (h as f32 * k).round() as u32, image::imageops::FilterType::Triangle)
        } else {
            crop
        };
        let mut png = Vec::new();
        crop.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        crate::ocr::set_note(&format!("Reading {} of {n} · {}%", i + 1, i * 100 / n.max(1)));
        let text = match crate::llm::read_image_limited(base, key, model, PROMPT, &png, "image/png", timeout, Some(96)) {
            Ok(t) => t.trim().to_string(),
            Err(e) if format!("{e:#}").contains("returned no text") => String::new(),
            Err(e) => {
                let s = format!("{e:#}");
                return Err(if s.contains("image input is not supported") {
                    "The OCR/Vision Model cannot read pictures. Choose a vision model in Settings › OCR/Vision Model.".to_string()
                } else {
                    s
                });
            }
        };
        if i % 10 == 0 {
            log::info!("picture: vision model read {} of {n} areas, {:.0} s so far", i + 1, started.elapsed().as_secs_f32());
        }
        // A text that is far longer than its box is not a reading (the model described the picture): the small reader reads that area.
        let line_chars = w as f32 / (h.max(1) as f32 * 0.5);
        let text = if text.chars().count() as f32 > 3.0 * line_chars + 20.0 {
            log::error!("picture: area {} answer is too long for its box ({} characters); the built-in reader reads it", i + 1, text.chars().count());
            let small = crate::ocr::read_lines(&crop).map(|l| l.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            small.trim().to_string()
        } else {
            text
        };
        if !text.is_empty() {
            lines.push(crate::imgtrans::Line { text, bbox: [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32] });
        }
    }
    log::info!("picture: vision model finished {n} areas in {:.0} s, {} with text", started.elapsed().as_secs_f32(), lines.len());
    crate::ocr::set_note("");
    Ok(lines)
}

/// Runs the text detector on its own thread, so Stop returns at once. The detector run itself cannot be
/// interrupted: it finishes in the background and its result is dropped. A new run waits for it (the
/// detector's session is locked while it runs), so two runs never overlap.
fn find_boxes_stoppable(img: &image::RgbImage, cancel: &Arc<AtomicBool>) -> Result<Vec<[u32; 4]>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let img = img.clone();
    std::thread::spawn(move || {
        let _ = tx.send(crate::ocr::find_boxes(&img).map_err(|e| format!("{e:#}")));
    });
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(result) => return result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("the text detector stopped".into()),
        }
    }
}

fn translate_picture_image(img: image::RgbImage, cfg: &crate::config::Config, engine: &crate::engine::Engine, cancel: &Arc<AtomicBool>) -> Result<(Vec<u8>, String), String> {
    log::info!("picture: loaded {}x{}", img.width(), img.height());
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    // The detector gives the positions; the OCR/Vision Model reads each area; if it fails or takes too long,
    // the built-in reader reads the picture instead. The translation model translates the result.
    crate::ocr::set_note("Finding text areas…");
    let detect_started = std::time::Instant::now();
    let boxes = find_boxes_stoppable(&img, cancel)?;
    log::info!("picture: detector took {:.2} s", detect_started.elapsed().as_secs_f32());
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    log::info!("picture: {} text areas found", boxes.len());
    if boxes.is_empty() {
        return Err("no text found in the picture".into());
    }
    let (vbase, vkey, vmodel) = ocr_endpoint(cfg, engine)?;
    let lines = match read_areas_with_vision(&img, &boxes, &vbase, &vkey, &vmodel, cfg, cancel) {
        Ok(lines) if !lines.is_empty() => lines,
        Err(e) if e == "Cancelled" => return Err(e),
        other => {
            let why = match other {
                Ok(_) => "the vision model found no text".to_string(),
                Err(e) => e,
            };
            log::error!("picture: the vision model did not read the picture ({why}); the built-in reader is used");
            crate::ocr::set_note("The vision model did not finish, the built-in reader was used");
            crate::ocr::read_lines(&img).map_err(|e| format!("{e:#}"))?
        }
    };
    log::info!("picture: {} lines to translate", lines.len());
    if lines.is_empty() {
        crate::ocr::set_note("");
        return Err("no text found in the picture".into());
    }
    let (base, key, model) = match cfg.backend {
        Backend::Api => (cfg.api_url.clone(), cfg.api_key.clone(), cfg.api_model.clone()),
        Backend::Local => {
            engine.ensure_running(cfg).map_err(|e| e.to_string())?;
            (Engine::base_url(cfg), String::new(), cfg.local_model.clone())
        }
    };
    let codes: Vec<String> = lang::all().into_iter().map(|l| l.0).collect();
    let code_refs: Vec<&str> = codes.iter().map(String::as_str).collect();
    let joined: String = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    let src = llm::detect_language(&base, &key, &model, &joined, &code_refs).unwrap_or_default();
    let tgt = lang::smart_target(&src, &cfg.primary_lang, &cfg.secondary_lang);
    log::info!("picture: source {src:?}, target {tgt}");
    let src_name = if src.is_empty() { "the source language".to_string() } else { lang::name(&src).to_string() };
    let template = llm::Request {
        base_url: base,
        api_key: key,
        model,
        system: cfg.system_prompt.replace("{source}", &src_name).replace("{target}", &lang::name(&tgt)),
        user: String::new(),
        temperature: cfg.temperature,
    };
    let translate = |numbered: &str| -> anyhow::Result<String> {
        let (tx, rx) = channel::<LlmEvent>();
        llm::translate_chunks(template.clone(), numbered, tx, cancel.clone(), || {}, false);
        let mut out = String::new();
        for ev in rx.try_iter() {
            match ev {
                LlmEvent::Token(t) => out.push_str(&t),
                LlmEvent::Error(e) => {
                    log::error!("picture: translation failed: {e}");
                    anyhow::bail!(e)
                }
                _ => {}
            }
        }
        log::info!("picture: translated {} characters", out.len());
        Ok(out)
    };
    crate::ocr::set_note("Translating");
    let progress = |done: usize, total: usize| {
        let line = (done + 1).min(total);
        crate::ocr::set_note(&format!("Translating the text: line {line} of {total}"));
    };
    let out = crate::imgtrans::translate_image(&img, lines, translate, progress).map_err(|e| format!("{e:#}"))?;
    crate::ocr::set_note("");
    log::info!("picture: rendered");
    let mut png = Vec::new();
    out.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    log::info!("picture: encoded {} bytes", png.len());
    Ok((png, tgt))
}

/// Reads a dropped file: images through the vision model (OCR), everything else by `docs`.
fn read_document(path: &std::path::Path, cfg: &crate::config::Config, engine: &crate::engine::Engine) -> Result<String, String> {
    let result = read_document_inner(path, cfg, engine).map_err(|e| {
        if e.contains("image input is not supported") {
            "This model cannot read images. Choose a vision model (with its mmproj file) as OCR/Vision Model in Settings.".to_string()
        } else {
            e
        }
    });
    if let Err(e) = &result {
        log::error!("reading {}: {e}", path.display());
    }
    result
}

fn is_pdf(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Reads a scanned PDF: each embedded page picture goes through the OCR model, in page order.
/// Tables are asked for as Markdown tables, so their structure stays.
fn read_pdf_scan(path: &std::path::Path, cfg: &crate::config::Config, engine: &crate::engine::Engine) -> Result<String, String> {
    let pictures = crate::docs::pdf_page_images(path).map_err(|e| format!("{e:#}"))?;
    let (base, key, model) = ocr_endpoint(cfg, engine)?;
    let base_prompt = if cfg.image_prompt.trim().is_empty() {
        crate::config::DEFAULT_IMAGE_PROMPT.to_string()
    } else {
        cfg.image_prompt.clone()
    };
    let prompt = format!("{base_prompt} Keep tables as Markdown tables, with their rows and columns.");
    let timeout = std::time::Duration::from_secs(u64::from(cfg.image_timeout_s.max(30)));
    let mut parts = Vec::new();
    for (i, (bytes, mime)) in pictures.iter().enumerate() {
        log::info!("scan {}: picture {} of {} ({} bytes)", path.display(), i + 1, pictures.len(), bytes.len());
        let text = crate::llm::read_image(&base, &key, &model, &prompt, bytes, mime, timeout).map_err(|e| e.to_string())?;
        if !text.trim().is_empty() {
            parts.push(text.trim().to_string());
        }
    }
    if parts.is_empty() {
        return Err("The model found no text in the scanned pages.".into());
    }
    Ok(parts.join("\n\n"))
}

/// Where images are read: the API endpoint, or the own engine that also translates.
/// The OCR model is used when set; otherwise the translation model.
/// Lower-case extension of a path, empty when there is none.
fn ext_of(path: &std::path::Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// One "Save with format" job: detect the language, translate the file, write it.
struct KeepJob<'a> {
    cfg: &'a crate::config::Config,
    engine: &'a crate::engine::Engine,
    source: &'a std::path::Path,
    dst: &'a std::path::Path,
    sample: &'a str,
    fixed_src: Option<String>,
    fixed_tgt: Option<String>,
    hint: &'a str,
    cancel: &'a Arc<AtomicBool>,
}

impl KeepJob<'_> {
    fn run(&self, ctx: &egui::Context) -> Result<(), String> {
        let cfg = self.cfg;
        // Each step before the translation reports itself, so the row never shows a bare "Translating…".
        crate::ocr::set_note("Starting…");
        let (base, key, model) = match cfg.backend {
            Backend::Api => (cfg.api_url.clone(), cfg.api_key.clone(), cfg.api_model.clone()),
            Backend::Local => {
                crate::ocr::set_note("Starting the model…");
                self.engine.ensure_running(cfg).map_err(|e| e.to_string())?;
                (Engine::base_url(cfg), String::new(), cfg.local_model.clone())
            }
        };
        let src = match &self.fixed_src {
            Some(s) => s.clone(),
            None => {
                let all = lang::all();
                let codes: Vec<&str> = all.iter().map(|l| l.0.as_str()).collect();
                let sample: String = self.sample.chars().take(1500).collect();
                crate::ocr::set_note("Detecting language…");
                llm::detect_language(&base, &key, &model, &sample, &codes).unwrap_or_else(|_| self.hint.to_string())
            }
        };
        let tgt = self
            .fixed_tgt
            .clone()
            .unwrap_or_else(|| lang::smart_target(&src, &cfg.primary_lang, &cfg.secondary_lang));
        let src_name = if src.is_empty() { "the source language".to_string() } else { lang::name(&src) };
        // A PDF with a text layer goes through BabelDOC when it is installed: the layout is kept.
        // Scans keep the vision-model path below, since BabelDOC needs a text layer.
        if ext_of(self.source) == "pdf" && crate::babeldoc::ready() && crate::pdfkeep::has_text_layer(self.source) {
            log::info!("Save with format: PDF through BabelDOC ({src} -> {tgt}, endpoint {base}, model {model})");
            let lang_in = if src.is_empty() { cfg.source_lang.clone() } else { src.clone() };
            crate::ocr::set_note("Starting BabelDOC…");
            let mut status = |text: &str| {
                // The row shows the status, with the clock.
                crate::ocr::set_note(text);
                ctx.request_repaint();
            };
            crate::babeldoc::translate(self.source, self.dst, &lang_in, &tgt, &base, &key, &model, self.cancel, &mut status)
                .map_err(|e| format!("{e:#}"))?;
            self.engine.touch();
            return Ok(());
        }
        let system = format!(
            "{}\n\n{}",
            cfg.system_prompt.replace("{source}", &src_name).replace("{target}", &lang::name(&tgt)),
            keepfmt::MARKER_RULE
        );
        let temperature = cfg.temperature;
        let mut ask = |user: &str| llm::complete(&base, &key, &model, &system, user, temperature);
        let mut progress = |done: usize, total: usize| {
            crate::ocr::set_note(&format!("Translating {done} of {total} parts · {}%", done * 100 / total.max(1)));
            ctx.request_repaint();
        };
        let cancel = self.cancel.clone();
        let scanned = ext_of(self.source) == "pdf" && !crate::pdfkeep::has_text_layer(self.source);
        if scanned {
            // A scan has no text: the vision model reads each page first (same prompt as OCR).
            let (vbase, vkey, vmodel) = ocr_endpoint(cfg, self.engine)?;
            let base_prompt = if cfg.image_prompt.trim().is_empty() {
                crate::config::DEFAULT_IMAGE_PROMPT.to_string()
            } else {
                cfg.image_prompt.clone()
            };
            let prompt = format!("{base_prompt} Keep tables as Markdown tables, with their rows and columns.");
            let timeout = std::time::Duration::from_secs(u64::from(cfg.image_timeout_s.max(30)));
            let mut transcribe = |bytes: &[u8], mime: &str| llm::read_image(&vbase, &vkey, &vmodel, &prompt, bytes, mime, timeout);
            crate::scanpdf::translate_scan(self.source, self.dst, &mut transcribe, &mut ask, &mut progress, &cancel)
                .map_err(|e| format!("{e:#}"))?;
        } else {
            // Until the first part is counted (the file is still being read), say so on the row.
            crate::ocr::set_note("Reading the file…");
            keepfmt::translate_file(self.source, self.dst, &mut ask, &mut progress, &cancel).map_err(|e| format!("{e:#}"))?;
        }
        self.engine.touch();
        Ok(())
    }
}

fn ocr_endpoint(cfg: &crate::config::Config, engine: &crate::engine::Engine) -> Result<(String, String, String), String> {
    let mut chosen = cfg.image_model.clone();
    if cfg.backend == Backend::Local && !chosen.is_empty() && !crate::config::models_dir().join(&chosen).is_file() {
        log::info!("OCR model {chosen} is not a local file; using the translation model");
        chosen.clear();
    }
    match cfg.backend {
        Backend::Api => {
            let model = if chosen.is_empty() { cfg.api_model.clone() } else { chosen };
            Ok((cfg.api_url.clone(), cfg.api_key.clone(), model))
        }
        Backend::Local => {
            // A chosen vision model runs with its projector; otherwise the translation model runs as it is.
            let mut ocr_cfg = cfg.clone();
            let model = if chosen.is_empty() {
                // Without a chosen vision model the translation model must carry its own projector.
                if crate::models::mmproj_for(&cfg.local_model).is_none() {
                    return Err(format!(
                        "{} cannot read pictures: it has no vision projector. Choose a vision (VL) model in Settings › OCR/Vision Model.",
                        cfg.local_model
                    ));
                }
                cfg.local_model.clone()
            } else {
                ocr_cfg.local_model = chosen.clone();
                ocr_cfg.mmproj_file = crate::models::mmproj_for(&chosen).ok_or_else(|| {
                    format!(
                        "{chosen} cannot read images: it has no vision projector. Choose a vision (VL) model in Settings › OCR/Vision Model. (If it is a VL model, pick it there again to download its mmproj, or put mmproj-<model name>.gguf into {}.)",
                        crate::models::models_dir_path().display()
                    )
                })?;
                chosen
            };
            crate::ocr::set_note("Starting the vision model…");
            engine.ensure_running(&ocr_cfg).map_err(|e| e.to_string())?;
            Ok((crate::engine::Engine::base_url(cfg), String::new(), model))
        }
    }
}

fn read_document_inner(path: &std::path::Path, cfg: &crate::config::Config, engine: &crate::engine::Engine) -> Result<String, String> {
    if !crate::docs::is_image(path) {
        return match crate::docs::read_text(path) {
            Ok(text) => Ok(text),
            // A PDF without a text layer is a scan: its pictures go through the vision model.
            Err(e) if e.to_string().contains("no readable text") && is_pdf(path) => read_pdf_scan(path, cfg, engine),
            Err(e) => Err(e.to_string()),
        };
    }
    let len = std::fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())?;
    if len > crate::docs::MAX_IMAGE_BYTES {
        return Err(format!("Image is larger than {} MB", crate::docs::MAX_IMAGE_BYTES / (1024 * 1024)));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mime = crate::docs::image_mime(path).unwrap_or("image/png");
    let (base, key, model) = ocr_endpoint(cfg, engine)?;
    let prompt = if cfg.image_prompt.trim().is_empty() {
        crate::config::DEFAULT_IMAGE_PROMPT.to_string()
    } else {
        cfg.image_prompt.clone()
    };
    let timeout = std::time::Duration::from_secs(u64::from(cfg.image_timeout_s.max(30)));
    crate::llm::read_image(&base, &key, &model, &prompt, &bytes, mime, timeout)
        .map_err(|e| e.to_string())
}

/// A document in the queue, from drop to translated output.
struct QueuedDoc {
    id: u64,
    /// Where the document was read from; Save starts in this folder.
    source: std::path::PathBuf,
    name: String,
    status: DocStatus,
    /// Text read from the file.
    text: String,
    /// Translation result, once done.
    output: String,
    /// Language code the result was translated into (for the file name).
    target: String,
    /// Keep-picture mode: the item is a picture, translated by Translate into `picture` (PNG, or PDF for a scan).
    picture_mode: bool,
    picture: Option<Vec<u8>>,
    /// Not read yet (a picture or a scanned PDF): read, with OCR, only when Translate runs on it.
    needs_read: bool,
    /// Translate was asked while the read was running: translate as soon as the read is done.
    translate_after_read: bool,
    /// Translated file in its own format (DOCX, PDF with BabelDOC, ...), in a temp folder, once done.
    kept: Option<std::path::PathBuf>,
    /// When this file started its current run, and how long it took once Done.
    started: Option<Instant>,
    took: Option<Duration>,
}

#[derive(Clone, PartialEq)]
enum DocStatus {
    Reading,
    ReadFailed(String),
    Ready,
    Translating,
    Done,
    TranslateFailed(String),
}

impl QueuedDoc {
    /// Waiting to be translated by "Translate all".
    fn is_pending(&self) -> bool {
        matches!(self.status, DocStatus::Ready)
    }
    /// Can be translated with its own button right now.
    fn can_translate(&self) -> bool {
        matches!(self.status, DocStatus::Ready | DocStatus::TranslateFailed(_) | DocStatus::Done)
    }
}

/// A keep-picture queue item's pictures: as dropped, and translated once Translate has run.
#[derive(Clone)]
struct PicTex {
    src: egui::TextureHandle,
    out: Option<egui::TextureHandle>,
}

/// What a row of the document queue was asked to do.
enum QueueAction {
    Translate,
    Copy,
    Save,
    Remove,
    Select,
}

/// Height of the queue list: up to four rows, then it scrolls.
fn queue_list_h(n: usize) -> f32 {
    n.clamp(1, 4) as f32 * 30.0
}

fn translated_file_name(stem: &str, target: &str) -> String {
    if target.is_empty() {
        format!("{stem}.translated.txt")
    } else {
        format!("{stem}.translated_{}.txt", target.to_uppercase())
    }
}

/// Asks where to save a translation and writes it as a text file.
/// Save a translated picture as PNG. The name is `<name>-<LANG>.png`, as for pictures in the folder.
fn save_picture(source: &std::path::Path, png: &[u8], target: &str) -> Result<(), String> {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "picture".into());
    // A translated picture is PNG; a translated scanned PDF is PDF.
    let ext = if is_pdf(source) { "pdf" } else { "png" };
    let mut dialog = rfd::FileDialog::new()
        .set_file_name(format!("{stem}-{target}.{ext}"))
        .add_filter(ext.to_uppercase(), &[ext]);
    if let Some(dir) = source.parent().filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog.save_file() else {
        return Ok(());
    };
    std::fs::write(&path, png).map_err(|e| format!("Cannot save {}: {e}", path.display()))
}

/// Save one translation. The dialog starts in the folder the source document came from.
/// The file name is `<name>.translated_<LANG>.txt`, e.g. `contract.translated_DE.txt`.
fn save_translation(source: &std::path::Path, text: &str, target: &str) -> Result<(), String> {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "translation".into());
    let mut dialog = rfd::FileDialog::new()
        .set_file_name(translated_file_name(&stem, target))
        .add_filter("Text", &["txt"]);
    if let Some(dir) = source.parent().filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog.save_file() else {
        return Ok(());
    };
    std::fs::write(&path, text).map_err(|e| format!("Cannot save {}: {e}", path.display()))
}

impl TxyneApp {
    /// Save All: asks for one folder and writes every finished translation there.
    fn save_all_translations(&mut self) {
        // Each finished row is saved in its own form: its file, its picture, or its text.
        let done: Vec<(std::path::PathBuf, Option<std::path::PathBuf>, Option<Vec<u8>>, String, String)> = self
            .queue
            .iter()
            .filter(|d| d.status == DocStatus::Done)
            .map(|d| (d.source.clone(), d.kept.clone(), d.picture.clone(), d.output.clone(), d.target.clone()))
            .collect();
        let Some((first, ..)) = done.first() else { return };
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = first.parent().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(dir) = dialog.pick_folder() else { return };
        let mut failed = Vec::new();
        for (source, kept, picture, text, target) in &done {
            let stem = source
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "translation".into());
            let result = if let Some(made) = kept {
                let name = made.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                std::fs::copy(made, dir.join(name)).map(|_| ()).map_err(|e| e.to_string())
            } else if let Some(png) = picture {
                let ext = if is_pdf(source) { "pdf" } else { "png" };
                std::fs::write(dir.join(format!("{stem}-{target}.{ext}")), png).map_err(|e| e.to_string())
            } else {
                std::fs::write(dir.join(translated_file_name(&stem, target)), text).map_err(|e| e.to_string())
            };
            if let Err(e) = result {
                log::error!("Save all: {stem}: {e}");
                failed.push(format!("{stem} ({e})"));
            }
        }
        self.error = (!failed.is_empty()).then(|| format!("Cannot save: {}", failed.join(", ")));
    }
}

/// Result of reading a dropped file. `id` is None for a single file that goes into the input field.
struct DocRead {
    id: u64,
    result: Result<String, String>,
}

/// A file that Translate turns into a translated file in its own format: DOCX, ODT, EPUB, HTML, SRT/VTT,
/// and a PDF with a text layer when BabelDOC is installed. Pictures and files read by text are not.
fn keep_capable(d: &QueuedDoc) -> bool {
    if d.picture_mode || d.needs_read {
        return false;
    }
    if is_pdf(&d.source) {
        return crate::babeldoc::ready() && crate::pdfkeep::has_text_layer(&d.source);
    }
    keepfmt::supported(&ext_of(&d.source))
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A background "is there something newer?" lookup.
#[derive(Default)]
struct Check {
    rx: Option<Receiver<Result<String, String>>>,
    res: Option<Result<String, String>>,
}

impl Check {
    fn start(&mut self, ctx: &egui::Context, f: impl FnOnce() -> anyhow::Result<String> + Send + 'static) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.res = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f().map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        if let Some(r) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.res = Some(r);
            self.rx = None;
        }
    }
    fn busy(&self) -> bool {
        self.rx.is_some()
    }
}

/// Horizontal rule with breathing room, separating sections of a tab.
fn section_line(ui: &mut egui::Ui) {
    ui.add_space(14.0);
    ui.separator();
    ui.add_space(8.0);
}

/// Starts a new section: rule + heading.
fn section(ui: &mut egui::Ui, title: &str) {
    section_line(ui);
    ui.heading(title);
    ui.add_space(4.0);
}

fn accent() -> Color32 {
    let c = crate::brand::brand().accent;
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Language dropdown with keyboard search: typing a letter jumps to the next language starting with it
/// (repeat to go on), arrows move, Enter picks. `auto` adds a first "automatic" entry (code "auto"),
/// `favs` are pinned right below it.
fn lang_dropdown(ui: &mut egui::Ui, id: &str, value: &mut String, auto: Option<&str>, favs: &[String], width: f32) -> bool {
    let selected = match (value.as_str(), auto) {
        ("auto", Some(a)) => a.to_string(),
        (v, _) => lang::name(v),
    };
    let all = lang::all();
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(a) = auto {
        entries.push(("auto".into(), a.to_string()));
    }
    let n_auto = entries.len();
    for f in favs {
        if all.iter().any(|(c, _)| c == f) && !entries[n_auto..].iter().any(|(c, _)| c == f) {
            entries.push((f.clone(), lang::name(f)));
        }
    }
    let n_pinned = entries.len();
    entries.extend(all);

    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(width).selected_text(selected).show_ui(ui, |ui| {
        let key = ui.id().with("kbd_cursor");
        let mut cursor: Option<usize> = ui.data(|d| d.get_temp(key));
        let before = cursor;
        let mut commit = false;
        let n = entries.len();
        for e in ui.input(|i| i.events.clone()) {
            match e {
                egui::Event::Text(t) => {
                    if let Some(c) = t.chars().next().filter(|c| c.is_alphabetic()) {
                        let c = c.to_lowercase().next().unwrap_or(c);
                        let start = cursor.map(|x| x + 1).unwrap_or(0);
                        let hit = (0..n).map(|k| (start + k) % n).find(|&i| entries[i].1.to_lowercase().starts_with(c));
                        if hit.is_some() {
                            cursor = hit;
                        }
                    }
                }
                egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. } => {
                    cursor = Some(cursor.map(|x| (x + 1).min(n - 1)).unwrap_or(0));
                }
                egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. } => {
                    cursor = Some(cursor.map(|x| x.saturating_sub(1)).unwrap_or(0));
                }
                egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } if cursor.is_some() => commit = true,
                _ => {}
            }
        }
        for (i, (code, name)) in entries.iter().enumerate() {
            // Rules between the groups: automatic entry | pinned favourites | everything.
            if (i == n_auto && n_auto > 0) || (i == n_pinned && n_pinned > n_auto) {
                ui.separator();
            }
            let r = ui.selectable_label(*value == *code, name);
            if cursor == Some(i) {
                ui.painter().rect_stroke(r.rect, 3.0, egui::Stroke::new(1.5, accent()), egui::StrokeKind::Inside);
                if cursor != before {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
            }
            if r.clicked() || (commit && cursor == Some(i)) {
                *value = code.clone();
                changed = true;
                cursor = None;
                ui.close();
            }
        }
        ui.data_mut(|d| {
            if let Some(c) = cursor {
                d.insert_temp(key, c);
            } else {
                d.remove::<usize>(key);
            }
        });
    });
    changed
}

fn lang_combo(ui: &mut egui::Ui, id: &str, value: &mut String, auto_label: &str, favs: &[String]) {
    lang_dropdown(ui, id, value, Some(auto_label), favs, 190.0);
}

fn code_combo(ui: &mut egui::Ui, id: &str, value: &mut String, favs: &[String]) -> bool {
    lang_dropdown(ui, id, value, None, favs, 130.0)
}

fn open_path(p: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}

fn setup_style(ctx: &egui::Context) {
    // Prefer Segoe UI on Windows (full diacritics, native look); egui fonts stay as fallback (emoji).
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("segoe_symbol", "C:\\Windows\\Fonts\\seguisym.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
            // Segoe UI first, Segoe UI Symbol right after it; egui's emoji fonts remain the last resort.
            let pos = if name == "segoe" { 0 } else { 1.min(fam.len()) };
            fam.insert(pos, name.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        for (ts, size) in [
            (egui::TextStyle::Body, 15.0),
            (egui::TextStyle::Button, 14.5),
            (egui::TextStyle::Heading, 18.0),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 14.0),
        ] {
            if let Some(f) = s.text_styles.get_mut(&ts) {
                f.size = size;
            }
        }
        s.visuals.selection.bg_fill = accent();
    });
}

fn icon_rgba(size: u32) -> Vec<u8> {
    crate::brand::app_icon_scaled(size)
}

pub fn window_icon() -> egui::IconData {
    egui::IconData { rgba: icon_rgba(64), width: 64, height: 64 }
}

fn build_tray(tx: Sender<AppEvent>, ctx: egui::Context) -> Option<tray_icon::TrayIcon> {
    // Windows-only target; on other OSes tray-icon would need a GTK main loop.
    if !cfg!(windows) {
        return None;
    }
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let menu = Menu::new();
    let show = MenuItem::new(&format!("Show {}", crate::brand::brand().name), true, None);
    let quit = MenuItem::new("Quit", true, None);
    let _ = menu.append(&show);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&quit);
    let (show_id, quit_id) = (show.id().clone(), quit.id().clone());
    {
        let tx = tx.clone();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            if e.id == show_id {
                let _ = tx.send(AppEvent::Show);
                platform::show_window();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            } else if e.id == quit_id {
                let _ = tx.send(AppEvent::Quit);
            }
            ctx.request_repaint();
        })));
    }
    {
        let ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let _ = tx.send(AppEvent::Show);
                platform::show_window();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.request_repaint();
            }
        }));
    }
    let icon = tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(&format!("{} – local translator", crate::brand::brand().name))
        .with_icon(icon)
        .build()
        .ok()
}

/// True when any job is running or still ending: a translation, a file-format job, or a file being read.
/// Every way of starting work checks this, so one file runs at a time.
fn any_job_running<'a>(busy: bool, keep_running: bool, statuses: impl Iterator<Item = &'a DocStatus>, reads_in_flight: usize) -> bool {
    busy || keep_running || reads_in_flight > 0 || statuses.into_iter().any(|s| matches!(s, DocStatus::Translating | DocStatus::Reading))
}

#[cfg(test)]
mod job_guard_tests {
    use super::*;

    #[test]
    fn a_reading_file_is_a_running_job() {
        assert!(any_job_running(false, false, [DocStatus::Reading].iter(), 0));
    }

    #[test]
    fn a_read_still_ending_is_a_running_job() {
        assert!(any_job_running(false, false, [DocStatus::Ready].iter(), 1));
    }

    #[test]
    fn a_translation_or_file_job_is_a_running_job() {
        assert!(any_job_running(true, false, std::iter::empty(), 0));
        assert!(any_job_running(false, true, std::iter::empty(), 0));
        assert!(any_job_running(false, false, [DocStatus::Translating].iter(), 0));
    }

    #[test]
    fn an_idle_queue_is_free() {
        assert!(!any_job_running(false, false, [DocStatus::Ready, DocStatus::Done].iter(), 0));
    }
}

