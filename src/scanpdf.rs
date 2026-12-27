//! Translates a scanned PDF (pages are pictures, with no text layer). The vision model reads each
//! page as Markdown (headings, paragraphs, lists, tables). The text is translated line by line,
//! keeping the Markdown structure, and each translated page is set as an HTML page and rendered
//! to PDF with the same structure. The scan itself is not kept: the output is the translated text.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use harumi::{Document, HtmlRenderOptions};

use crate::keepfmt::translate_segments;

/// Summary of a scan run.
pub struct ScanReport {
    pub pages: usize,
}

/// Translates the scanned PDF `src` into a text PDF at `dst`.
/// `transcribe` reads one picture (bytes, MIME type) and returns its Markdown; `ask` sends one
/// numbered batch to the model (see `keepfmt`).
pub fn translate_scan(
    src: &Path,
    dst: &Path,
    transcribe: &mut dyn FnMut(&[u8], &str) -> Result<String>,
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<ScanReport> {
    let pictures = crate::docs::pdf_page_images(src)?;
    if pictures.is_empty() {
        bail!("No readable pictures were found in this PDF.");
    }
    let source = Document::from_file(src).with_context(|| format!("Cannot open {}", src.display()))?;
    let font = crate::pdfkeep::system_font().context("No TrueType font found (Arial or DejaVu Sans) for the translation")?;
    let total = pictures.len();

    // 1) Read every page as Markdown.
    let mut pages: Vec<Vec<String>> = Vec::new();
    for (i, (bytes, mime)) in pictures.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        progress(i, total * 2);
        let md = transcribe(bytes, mime)?;
        pages.push(md.lines().map(|l| l.trim_end().to_string()).collect());
    }

    // 2) Translate the text of each line, keeping its Markdown marks (#, -, 1., table bars).
    let mut segs: Vec<(usize, String)> = Vec::new();
    for (p, lines) in pages.iter().enumerate() {
        for (l, line) in lines.iter().enumerate() {
            for (k, content) in contents(line).into_iter().enumerate() {
                let _ = (p, l, k);
                if content.chars().filter(|c| c.is_alphabetic()).count() >= 2 {
                    segs.push((segs.len(), content));
                }
            }
        }
    }
    let tr = translate_segments(&segs, ask, &mut |d, t| progress(total + d * total / t.max(1), total * 2), cancel)?;

    // Put the translations back in the same order.
    let mut next = 0usize;
    let mut translated: Vec<Vec<String>> = Vec::new();
    for lines in &pages {
        let mut out = Vec::new();
        for line in lines {
            let mut parts: Vec<String> = Vec::new();
            let pieces = contents(line);
            let mut replaced = Vec::new();
            for content in pieces {
                if content.chars().filter(|c| c.is_alphabetic()).count() >= 2 {
                    let id = next;
                    next += 1;
                    replaced.push(tr.get(&id).cloned().unwrap_or(content));
                } else {
                    replaced.push(content);
                }
            }
            parts.push(rebuild(line, &replaced));
            out.extend(parts);
        }
        translated.push(out);
    }

    // 3) One PDF page per scanned page, merged into one document.
    let mut out_doc: Option<Document> = None;
    for (i, lines) in translated.iter().enumerate() {
        progress(total + i, total * 2);
        let (w, h) = source.page_size(((i as u32) + 1).min(source.page_count().max(1))).unwrap_or((595.0, 842.0));
        let html = to_html(lines);
        let options = HtmlRenderOptions {
            font_bytes: font.clone(),
            page_size: (w, h),
            body_font_size: 10.5,
            ..Default::default()
        };
        let bytes = harumi::render_html_to_pdf(&html, options).map_err(|e| anyhow::anyhow!("{e}"))?;
        let page_doc = Document::from_bytes(&bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
        match out_doc.as_mut() {
            None => out_doc = Some(page_doc),
            Some(acc) => {
                let n = acc.page_count();
                acc.insert_pages_from(n, page_doc).map_err(|e| anyhow::anyhow!("{e}"))?;
            }
        }
    }
    let mut doc = out_doc.context("No page was written")?;
    let bytes = doc.save_to_bytes().map_err(|e| anyhow::anyhow!("{e}"))?;
    let bytes = crate::pdfkeep::repair_ext_gstate(bytes)?;
    std::fs::write(dst, bytes).with_context(|| format!("Cannot write {}", dst.display()))?;
    Ok(ScanReport { pages: pages.len() })
}

/// The parts of a Markdown line that are text: the whole line, or each cell of a table row.
/// Headings, bullets and numbers are not part of the text.
fn contents(line: &str) -> Vec<String> {
    let t = line.trim();
    if t.starts_with('|') {
        return t.trim_matches('|').split('|').map(|c| c.trim().to_string()).filter(|c| !is_rule(c)).collect();
    }
    vec![strip_mark(t).1.to_string()]
}

/// Puts the (translated) contents back into a line with its marks.
fn rebuild(line: &str, parts: &[String]) -> String {
    let t = line.trim();
    if t.starts_with('|') {
        if parts.iter().all(|p| is_rule(p) || p.is_empty()) && t.contains("--") {
            return t.to_string();
        }
        let cells: Vec<&str> = parts.iter().map(|s| s.as_str()).collect();
        return format!("| {} |", cells.join(" | "));
    }
    let (mark, _) = strip_mark(t);
    format!("{mark}{}", parts.first().map(|s| s.as_str()).unwrap_or(""))
}

/// Splits a line into its Markdown mark (heading, bullet or number) and the text after it.
fn strip_mark(t: &str) -> (&str, &str) {
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes > 0 && t[hashes..].starts_with(' ') {
        return t.split_at(hashes + 1);
    }
    if t.starts_with("- ") || t.starts_with("* ") {
        return t.split_at(2);
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && t[digits..].starts_with(". ") {
        return t.split_at(digits + 2);
    }
    ("", t)
}

/// A table separator cell such as `---` or `:--:`.
fn is_rule(cell: &str) -> bool {
    let c = cell.trim();
    !c.is_empty() && c.contains('-') && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
}

/// Markdown lines as HTML: headings, paragraphs, lists and tables.
fn to_html(lines: &[String]) -> String {
    let mut html = String::from("<html><body>");
    let mut para: Vec<String> = Vec::new();
    let mut list: Option<&str> = None;
    let mut table: Vec<Vec<String>> = Vec::new();

    fn flush_para(html: &mut String, para: &mut Vec<String>) {
        if !para.is_empty() {
            html.push_str(&format!("<p>{}</p>", esc(&para.join(" "))));
            para.clear();
        }
    }
    fn flush_list(html: &mut String, list: &mut Option<&str>) {
        if let Some(tag) = list.take() {
            html.push_str(&format!("</{tag}>"));
        }
    }
    fn flush_table(html: &mut String, table: &mut Vec<Vec<String>>) {
        if table.is_empty() {
            return;
        }
        html.push_str("<table>");
        for (r, row) in table.iter().enumerate() {
            html.push_str("<tr>");
            for cell in row {
                let tag = if r == 0 { "th" } else { "td" };
                html.push_str(&format!("<{tag}>{}</{tag}>", esc(cell)));
            }
            html.push_str("</tr>");
        }
        html.push_str("</table>");
        table.clear();
    }

    for line in lines {
        let t = line.trim();
        if t.starts_with('|') {
            flush_para(&mut html, &mut para);
            flush_list(&mut html, &mut list);
            let cells: Vec<String> = t.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect();
            if !cells.iter().all(|c| is_rule(c)) {
                table.push(cells);
            }
            continue;
        }
        flush_table(&mut html, &mut table);
        if t.is_empty() {
            flush_para(&mut html, &mut para);
            flush_list(&mut html, &mut list);
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && t[hashes..].starts_with(' ') {
            flush_para(&mut html, &mut para);
            flush_list(&mut html, &mut list);
            let level = hashes.min(6);
            html.push_str(&format!("<h{level}>{}</h{level}>", esc(&t[hashes + 1..])));
            continue;
        }
        let bullet = t.starts_with("- ") || t.starts_with("* ");
        let number = t.chars().take_while(|c| c.is_ascii_digit()).count();
        let numbered = number > 0 && t[number..].starts_with(". ");
        if bullet || numbered {
            flush_para(&mut html, &mut para);
            let tag = if bullet { "ul" } else { "ol" };
            if list != Some(tag) {
                flush_list(&mut html, &mut list);
                html.push_str(&format!("<{tag}>"));
                list = Some(tag);
            }
            let text = strip_mark(t).1;
            html.push_str(&format!("<li>{}</li>", esc(text)));
            continue;
        }
        flush_list(&mut html, &mut list);
        para.push(t.to_string());
    }
    flush_para(&mut html, &mut para);
    flush_list(&mut html, &mut list);
    flush_table(&mut html, &mut table);
    html.push_str("</body></html>");
    html
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a scanned PDF given in TXYNE_TEST_SCAN (output to TXYNE_TEST_OUT). The vision model
    /// is replaced by a fixed Markdown page, and the translation by upper-case text.
    #[test]
    #[ignore = "set TXYNE_TEST_SCAN and TXYNE_TEST_OUT"]
    fn live_scan() {
        let (Ok(src), Ok(out)) = (std::env::var("TXYNE_TEST_SCAN"), std::env::var("TXYNE_TEST_OUT")) else { return };
        let mut transcribe = |_: &[u8], _: &str| {
            Ok("# Titulní strana\n\nTo je první odstavec textu, který se má přeložit.\n\n- první bod seznamu\n- druhý bod seznamu\n\n| Sloupec | Hodnota |\n|---|---|\n| Název dokumentu | 42 |".to_string())
        };
        let mut ask = |u: &str| {
            Ok(u.lines()
                .filter_map(|l| l.strip_prefix('[').and_then(|r| r.split_once("] ")))
                .map(|(k, t)| format!("[{k}] {}", t.to_uppercase()))
                .collect::<Vec<_>>()
                .join("\n"))
        };
        let mut progress = |_: usize, _: usize| {};
        let cancel = AtomicBool::new(false);
        let report = translate_scan(Path::new(&src), Path::new(&out), &mut transcribe, &mut ask, &mut progress, &cancel).unwrap();
        println!("pages {}", report.pages);
    }

    #[test]
    fn strips_and_rebuilds_marks() {
        assert_eq!(strip_mark("## Nadpis"), ("## ", "Nadpis"));
        assert_eq!(strip_mark("- bod"), ("- ", "bod"));
        assert_eq!(strip_mark("3. položka"), ("3. ", "položka"));
        assert_eq!(rebuild("## Nadpis", &["Heading".into()]), "## Heading");
        assert_eq!(rebuild("| a | b |", &["x".into(), "y".into()]), "| x | y |");
        assert!(is_rule("---"));
        assert!(!is_rule("Název"));
    }
}
