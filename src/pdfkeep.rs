//! Translates a PDF that has a text layer and keeps its layout: pictures, vector graphics and
//! page size stay as they are. Each text block (from harumi's chunking) gets a white box over
//! it, and its translation is set into the same rectangle, shrunk when the translation is longer.
//! The original text stays under the white box (hidden, but still in the file).
//!
//! Scanned pages (no text layer) are not handled here; they go through the OCR path.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use harumi::{BoxFitOptions, Document, TextChunk};

use crate::keepfmt::translate_segments;

/// Text colour for the translation.
const INK: [f32; 3] = [0.0, 0.0, 0.0];
/// Colour of the box that hides the original text.
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

/// Summary of a PDF run, shown to the user when the file was written.
pub struct PdfReport {
    pub pages: u32,
    pub blocks: usize,
}

/// Translates `src` into `dst`. `ask` sends one numbered batch to the model (see `keepfmt`).
pub fn translate_pdf(
    src: &Path,
    dst: &Path,
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<PdfReport> {
    let mut doc = Document::from_file(src).with_context(|| format!("Cannot open {}", src.display()))?;
    let pages = doc.page_count();
    let font_bytes = system_font().context("No TrueType font found (Arial or DejaVu Sans) for the translation")?;
    let font = doc.embed_font(&font_bytes).map_err(|e| anyhow::anyhow!("{e}"))?;

    // 1) Text blocks of every page. The number of a block is its index in `blocks`.
    let mut blocks: Vec<(u32, TextChunk)> = Vec::new();
    for p in 1..=pages {
        let chunks = doc.extract_text_chunks(p).unwrap_or_default();
        for c in chunks {
            if !c.text.trim().is_empty() {
                blocks.push((p, c));
            }
        }
    }
    if blocks.is_empty() {
        bail!("This PDF has no text layer (it is a scan or pictures only). Scanned pages need OCR.");
    }

    // 2) Translate all blocks in batches.
    let segs: Vec<(usize, String)> = blocks.iter().enumerate().map(|(i, (_, c))| (i, c.text.trim().to_string())).collect();
    let tr = translate_segments(&segs, ask, progress, cancel)?;

    // 3) On each page: a white box over every translated block, then the translation in it.
    // The original text stays under the box, so pictures and drawings are never touched.
    for (i, (p, c)) in blocks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let Some(text) = tr.get(&i) else { continue };
        let rect = padded(c.bbox);
        let fit = doc
            .fit_text_to_box(text, font, rect, c.avg_font_size.max(6.0), BoxFitOptions::default())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut page = doc.page(*p)?;
        page.add_rect(rect, WHITE, 1.0).map_err(|e| anyhow::anyhow!("{e}"))?;
        page.add_text_box(text, font, rect, fit.font_size, INK, fit.font_size * 1.2)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }

    let mut bytes = doc.save_to_bytes().map_err(|e| anyhow::anyhow!("{e}"))?;
    bytes = repair_ext_gstate(bytes)?;
    std::fs::write(dst, bytes).with_context(|| format!("Cannot write {}", dst.display()))?;
    Ok(PdfReport { pages, blocks: tr.len() })
}

/// harumi writes `/GSn gs` for its rectangles and text but leaves the `/ExtGState` resource out
/// (seen in 1.32.1). This adds an entry with full opacity for every name the page uses, so
/// viewers do not report a missing resource. Pages without their own resources are left as they are.
fn repair_ext_gstate(bytes: Vec<u8>) -> Result<Vec<u8>> {
    use harumi::lopdf::{Dictionary, Document as Pdf, Object};
    let mut pdf = Pdf::load_mem(&bytes).context("Cannot re-read the translated PDF")?;
    let pages: Vec<(u32, (u32, u16))> = pdf.get_pages().into_iter().collect();
    for (_, page_id) in pages {
        let content = pdf.get_page_content(page_id);
        let names = gs_names(&content);
        if names.is_empty() {
            continue;
        }
        let page = pdf.get_object(page_id)?.as_dict()?.clone();
        let mut res = match page.get(b"Resources") {
            Ok(Object::Dictionary(d)) => d.clone(),
            Ok(Object::Reference(id)) => pdf.get_dictionary(*id)?.clone(),
            _ => continue,
        };
        let mut gs = match res.get(b"ExtGState") {
            Ok(Object::Dictionary(d)) => d.clone(),
            Ok(Object::Reference(id)) => pdf.get_dictionary(*id)?.clone(),
            _ => Dictionary::new(),
        };
        for name in names {
            if gs.get(name.as_bytes()).is_err() {
                let mut opaque = Dictionary::new();
                opaque.set("ca", Object::Real(1.0));
                opaque.set("CA", Object::Real(1.0));
                gs.set(name.into_bytes(), Object::Dictionary(opaque));
            }
        }
        res.set("ExtGState", Object::Dictionary(gs));
        pdf.get_object_mut(page_id)?.as_dict_mut()?.set("Resources", Object::Dictionary(res));
    }
    let mut out = Vec::new();
    pdf.save_to(&mut out).context("Cannot write the translated PDF")?;
    Ok(out)
}

/// Names used by `/NAME gs` operators in a content stream, such as "GS0".
fn gs_names(content: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(content);
    let mut out: Vec<String> = Vec::new();
    for part in text.split('/').skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let rest = part[name.len()..].trim_start();
        if name.starts_with("GS") && name.len() > 2 && name[2..].chars().all(|c| c.is_ascii_digit()) && rest.starts_with("gs") {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Grows a block's box by a point on each side so the original glyphs are fully covered.
fn padded(b: [f32; 4]) -> [f32; 4] {
    [b[0] - 1.0, b[1] - 1.0, b[2] + 2.0, b[3] + 2.0]
}

/// A TrueType font with Czech letters: Arial on Windows, DejaVu Sans on Linux.
fn system_font() -> Option<Vec<u8>> {
    [
        r"C:\Windows\Fonts\arial.ttf",
        "/Library/Fonts/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for the model: every numbered segment becomes the same Czech sentence.
    fn fake(user: &str) -> Result<String> {
        Ok(user
            .lines()
            .filter_map(|l| l.strip_prefix('[').and_then(|r| r.split_once(']')))
            .map(|(k, _)| format!("[{k}] Ahoj světe"))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    #[test]
    fn pdf_text_is_replaced_by_translation() {
        let src = crate::export::write_preview("pdf", "pdfkeep-test", "Hello world\nSecond line of text").unwrap();
        let dst = src.with_file_name("pdfkeep-test-out.pdf");
        let mut ask = |u: &str| fake(u);
        let mut progress = |_: usize, _: usize| {};
        let cancel = AtomicBool::new(false);
        let report = translate_pdf(&src, &dst, &mut ask, &mut progress, &cancel).unwrap();
        assert!(report.blocks >= 1);
        let out = Document::from_file(&dst).unwrap();
        let text = out.extract_text(1).unwrap();
        // The translation is drawn over the original, which stays under the white box.
        assert!(text.contains("Ahoj"), "{text}");
        assert_eq!(out.page_count(), 1);
        assert_eq!(out.page_count(), 1);
    }

    #[test]
    fn padding_grows_box_on_every_side() {
        assert_eq!(padded([10.0, 20.0, 100.0, 12.0]), [9.0, 19.0, 102.0, 14.0]);
    }
}
