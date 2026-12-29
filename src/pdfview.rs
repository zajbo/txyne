//! Shows the pages of a PDF in the Translate tab. Pages are rendered once by BabelDOC's PyMuPDF
//! into a cache folder in the temp directory, then shown as images.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;

/// Resolution of the rendered pages. Enough for a pane of the Translate tab.
const DPI: u32 = 96;

pub enum PdfState {
    Loading(Receiver<Result<Vec<PathBuf>, String>>),
    Ready(Vec<egui::TextureHandle>),
    Failed(String),
}

pub struct PdfView {
    pub path: PathBuf,
    pub state: PdfState,
}

/// Cache folder for the pages of `pdf`. The name changes when the file changes.
fn cache_dir(pdf: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    pdf.hash(&mut h);
    if let Ok(meta) = std::fs::metadata(pdf) {
        meta.len().hash(&mut h);
        if let Ok(t) = meta.modified() {
            t.hash(&mut h);
        }
    }
    std::env::temp_dir().join("txyne-pdfview").join(format!("{:016x}", h.finish()))
}

/// Starts rendering the pages of `pdf` on a worker thread.
pub fn start(pdf: &Path, ctx: &egui::Context) -> PdfView {
    let (tx, rx) = channel();
    let path = pdf.to_path_buf();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let dir = cache_dir(&path);
        let done = dir.join("done");
        let result = if done.exists() {
            list_pages(&dir).map_err(|e| format!("{e:#}"))
        } else {
            let _ = std::fs::remove_dir_all(&dir);
            crate::babeldoc::render_pages(&path, &dir, DPI)
                .and_then(|pages| std::fs::write(&done, b"").map(|_| pages).map_err(Into::into))
                .map_err(|e| format!("{e:#}"))
        };
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    PdfView { path: pdf.to_path_buf(), state: PdfState::Loading(rx) }
}

fn list_pages(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut pages: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("page-") && n.ends_with(".png")))
        .collect();
    pages.sort();
    Ok(pages)
}

/// Moves a finished render into textures. Call every frame while the view is loading.
pub fn poll(view: &mut PdfView, ctx: &egui::Context) {
    let PdfState::Loading(rx) = &view.state else { return };
    let Ok(result) = rx.try_recv() else { return };
    view.state = match result.and_then(|pages| load_textures(&pages, ctx)) {
        Ok(textures) => PdfState::Ready(textures),
        Err(e) => PdfState::Failed(e),
    };
}

fn load_textures(pages: &[PathBuf], ctx: &egui::Context) -> Result<Vec<egui::TextureHandle>, String> {
    pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let img = decode_png(p).map_err(|e| format!("{e:#}"))?;
            Ok(ctx.load_texture(format!("pdf-page-{i}"), img, egui::TextureOptions::LINEAR))
        })
        .collect()
}

/// Decodes an 8-bit PNG (RGB, RGBA or grey) into an egui image.
fn decode_png(path: &Path) -> anyhow::Result<egui::ColorImage> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut reader = png::Decoder::new(file).read_info()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let data = &buf[..info.buffer_size()];
    let (w, h) = (info.width as usize, info.height as usize);
    let pixels: Vec<egui::Color32> = match info.color_type {
        png::ColorType::Rgb => data.chunks_exact(3).map(|c| egui::Color32::from_rgb(c[0], c[1], c[2])).collect(),
        png::ColorType::Rgba => data.chunks_exact(4).map(|c| egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])).collect(),
        png::ColorType::Grayscale => data.iter().map(|&g| egui::Color32::from_gray(g)).collect(),
        other => anyhow::bail!("unsupported page picture: {other:?}"),
    };
    Ok(egui::ColorImage::new([w, h], pixels))
}

/// Draws the pages one under another, each as wide as `width`.
pub fn show(ui: &mut egui::Ui, view: &PdfView, width: f32) {
    match &view.state {
        PdfState::Loading(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new("Rendering the pages…").weak());
            });
        }
        PdfState::Failed(e) => {
            ui.label(egui::RichText::new(format!("⚠ {e}")).color(egui::Color32::LIGHT_RED));
        }
        PdfState::Ready(pages) => {
            for page in pages {
                let size = page.size_vec2();
                let h = width * size.y / size.x.max(1.0);
                ui.add(egui::Image::new(page).fit_to_exact_size(egui::vec2(width, h)));
                ui.add_space(6.0);
            }
        }
    }
}
