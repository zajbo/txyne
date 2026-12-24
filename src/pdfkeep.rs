//! Translates a PDF that has a text layer and keeps its layout. Each line of text is replaced at
//! its own place: the original glyphs are blanked and the translation is written there, shrunk
//! to the line's width when it is longer. Pictures, vector graphics, tables and page size stay as
//! they are.
//!
//! Lines are found from harumi's text runs: runs on the same baseline make a line, and a wide gap
//! splits a row into cells, so table cells and columns are translated separately.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use harumi::{BatchEntry, Color, Document, FragmentReplaceOpts, TextFragment};

use crate::keepfmt::translate_segments;

/// Summary of a PDF run.
pub struct PdfReport {
    pub pages: u32,
    /// Lines that were translated.
    pub lines: usize,
}

/// One line (or table cell) of text on a page.
struct Line {
    page: u32,
    frags: Vec<TextFragment>,
    text: String,
    x0: f32,
    x1: f32,
    /// Colour of the original text, kept for the translation.
    color: [f32; 3],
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

    // 1) Lines of every page. Lines without letters (numbers, dots, bullets) stay as they are.
    let mut lines: Vec<Line> = Vec::new();
    for p in 1..=pages {
        let runs = doc.extract_text_runs(p).map_err(|e| anyhow::anyhow!("{e}"))?;
        for frags in split_lines(runs) {
            let text = join_text(&frags);
            if text.chars().filter(|c| c.is_alphabetic()).count() < 2 {
                continue;
            }
            let x0 = frags.iter().map(|f| f.x).fold(f32::MAX, f32::min);
            let x1 = frags.iter().map(|f| f.x + f.width).fold(f32::MIN, f32::max);
            let color = frags[0].color;
            lines.push(Line { page: p, frags, text, x0, x1, color });
        }
    }
    if lines.is_empty() {
        bail!("This PDF has no text layer (it is a scan or pictures only). Scanned pages need OCR.");
    }

    // 2) Translate all lines in batches.
    let segs: Vec<(usize, String)> = lines.iter().enumerate().map(|(i, l)| (i, l.text.clone())).collect();
    let tr = translate_segments(&segs, ask, progress, cancel)?;

    // 3) Per page: each translated line is replaced at its place, same font size unless it must shrink.
    for p in 1..=pages {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let mut work: Vec<(&[TextFragment], &str, FragmentReplaceOpts)> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            if l.page != p {
                continue;
            }
            let Some(text) = tr.get(&i) else { continue };
            let mut opts = FragmentReplaceOpts::default();
            opts.max_width = Some((l.x1 - l.x0) * 1.02 + 1.0);
            opts.shrink_to_fit = true;
            opts.min_font_size = 6.0;
            opts.color = Some(Color::Rgb(l.color));
            work.push((&l.frags, text.as_str(), opts));
        }
        if work.is_empty() {
            continue;
        }
        let entries: Vec<BatchEntry> = work
            .iter()
            .map(|(frags, text, opts)| BatchEntry { fragments: frags, new_text: text, opts: opts.clone() })
            .collect();
        doc.page(p)?
            .replace_text_fragments_batch_opts(&entries, font)
            .map_err(|e| anyhow::anyhow!("page {p}: {e}"))?;
    }

    let mut bytes = doc.save_to_bytes().map_err(|e| anyhow::anyhow!("{e}"))?;
    bytes = repair_ext_gstate(bytes)?;
    std::fs::write(dst, bytes).with_context(|| format!("Cannot write {}", dst.display()))?;
    Ok(PdfReport { pages, lines: tr.len() })
}

/// True when the PDF has letters in its text layer. Scanned PDFs have none.
pub fn has_text_layer(path: &Path) -> bool {
    let Ok(doc) = Document::from_file(path) else { return false };
    (1..=doc.page_count()).any(|p| {
        doc.extract_text_runs(p)
            .map(|runs| runs.iter().any(|f| f.text.chars().any(|c| c.is_alphabetic())))
            .unwrap_or(false)
    })
}

/// Groups the runs of one page into lines. Runs on the same baseline form a row; a row is cut
/// into cells where the horizontal gap is wide.
fn split_lines(mut runs: Vec<TextFragment>) -> Vec<Vec<TextFragment>> {
    runs.retain(|f| !f.text.trim().is_empty());
    runs.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(std::cmp::Ordering::Equal));
    // Rows: runs whose baseline is within half a font size of the row's first run.
    let mut rows: Vec<Vec<TextFragment>> = Vec::new();
    for f in runs {
        let fits = rows.last().and_then(|r| r.first()).is_some_and(|first| (first.y - f.y).abs() <= first.font_size.max(1.0) * 0.5);
        match rows.last_mut() {
            Some(row) if fits => row.push(f),
            _ => rows.push(vec![f]),
        }
    }
    let mut out: Vec<Vec<TextFragment>> = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let mut cur: Vec<TextFragment> = Vec::new();
        for f in row {
            let split = cur.last().is_some_and(|last: &TextFragment| {
                let end = last.x + last.width;
                f.x - end > last.font_size.max(1.0) * 2.0
            });
            if split {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(f);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// Text of a line: runs that touch are joined directly, runs with a gap get a space.
fn join_text(frags: &[TextFragment]) -> String {
    let mut out = String::new();
    let mut prev: Option<&TextFragment> = None;
    for f in frags {
        if let Some(p) = prev {
            let gap = f.x - (p.x + p.width);
            if gap > p.font_size.max(1.0) * 0.15 && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(&f.text);
        prev = Some(f);
    }
    out.trim().to_string()
}

/// A TrueType font with Czech letters: Arial on Windows, DejaVu Sans on Linux.
pub(crate) fn system_font() -> Option<Vec<u8>> {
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

    /// Runs on a real file given in TXYNE_TEST_PDF (output to TXYNE_TEST_OUT). The model is replaced
    /// by a stand-in that keeps the length of each text, so the layout effect can be checked.
    #[test]
    #[ignore = "set TXYNE_TEST_PDF and TXYNE_TEST_OUT"]
    fn live_example() {
        let (Ok(src), Ok(out)) = (std::env::var("TXYNE_TEST_PDF"), std::env::var("TXYNE_TEST_OUT")) else { return };
        let mut ask = |u: &str| {
            Ok(u.lines()
                .filter_map(|l| l.strip_prefix('[').and_then(|r| r.split_once("] ")))
                .map(|(k, t)| format!("[{k}] {}", t.to_uppercase()))
                .collect::<Vec<_>>()
                .join("\n"))
        };
        let mut progress = |_: usize, _: usize| {};
        let cancel = AtomicBool::new(false);
        let report = translate_pdf(Path::new(&src), Path::new(&out), &mut ask, &mut progress, &cancel).unwrap();
        println!("pages {} lines {}", report.pages, report.lines);
    }

    #[test]
    fn pdf_text_is_replaced_by_translation() {
        let src = crate::export::write_preview("pdf", "pdfkeep-test", "Hello world\nSecond line of text").unwrap();
        let dst = src.with_file_name("pdfkeep-test-out.pdf");
        let mut ask = |u: &str| fake(u);
        let mut progress = |_: usize, _: usize| {};
        let cancel = AtomicBool::new(false);
        let report = translate_pdf(&src, &dst, &mut ask, &mut progress, &cancel).unwrap();
        assert!(report.lines >= 1);
        let out = Document::from_file(&dst).unwrap();
        let text = out.extract_text(1).unwrap();
        assert!(text.contains("Ahoj"), "{text}");
        assert!(!text.contains("Hello"), "{text}");
        assert_eq!(out.page_count(), 1);
    }
}

/// harumi writes `/GSn gs` for its rectangles and text but leaves the `/ExtGState` resource out
/// (seen in 1.32.1). This adds an entry with full opacity for every name the page uses, so
/// viewers do not report a missing resource. Pages without their own resources are left as they are.
pub(crate) fn repair_ext_gstate(bytes: Vec<u8>) -> Result<Vec<u8>> {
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

/// True when the fragment's anchor point lies inside the block's box (with a small margin).
fn inside(f: &TextFragment, b: [f32; 4]) -> bool {
    const M: f32 = 2.0;
    f.x >= b[0] - M && f.x <= b[0] + b[2] + M && f.y >= b[1] - M && f.y <= b[1] + b[3] + M
}

