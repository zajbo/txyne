//! Translates a document and writes it back in its own format, so the layout survives:
//! styles, tables, pictures, page layout, EPUB chapters, and subtitle timings.
//!
//! The method: the text is found in the file's XML (or text) and split into units, one per
//! paragraph (DOCX `w:p`, ODT `text:p`/`text:h`, HTML block elements) or one per subtitle cue.
//! Units are translated in batches numbered `[1]`, `[2]`, …; the answers are matched back by
//! number. Each unit's translation replaces its text in the first text node of that unit, the
//! other text nodes of the unit are emptied, and everything else in the file is copied as it was.
//!
//! Limits: a paragraph is translated as one piece, so bold or italic words inside it take the
//! formatting of the first run. Units whose translation fails keep their original text.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use quick_xml::escape::{escape, unescape};
use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::{Reader, Writer};

use crate::docs::{decode, general_ref, read_bytes};

/// Added to the system prompt when a file is translated. Tells the model how the batch is numbered.
pub const MARKER_RULE: &str = "The user message is a list of numbered segments, each starting with a marker like [1]. \
Translate every segment and start its translation with the same marker, [1], [2], … in the same order, one per segment. \
Keep line breaks inside a segment. Write nothing else: no comments, no notes.";

/// Largest batch sent to the model in one request, in characters.
const BATCH_CHARS: usize = 2500;

/// Extensions that Preview-with-format can translate.
pub fn supported(ext: &str) -> bool {
    matches!(ext, "docx" | "odt" | "epub" | "html" | "htm" | "srt" | "vtt" | "pdf")
}

/// Translates `src` into `dst` in the same format. `ask` sends one numbered batch and returns the answer.
/// `progress` reports (segments done, segments total). Nothing is written until every unit is done.
pub fn translate_file(
    src: &Path,
    dst: &Path,
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<()> {
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "docx" => translate_zip(src, dst, Fmt::Docx, is_docx_part, ask, progress, cancel),
        "odt" => translate_zip(src, dst, Fmt::Odt, |n| n == "content.xml", ask, progress, cancel),
        "epub" => translate_zip(src, dst, Fmt::Html, is_epub_part, ask, progress, cancel),
        "html" | "htm" => {
            let xml = decode(&read_bytes(src)?);
            let out = translate_xmls(Fmt::Html, &[xml], ask, progress, cancel)?;
            std::fs::write(dst, out.concat()).with_context(|| format!("Cannot write {}", dst.display()))
        }
        "srt" | "vtt" => translate_subtitles(src, dst, ask, progress, cancel),
        "pdf" => {
            crate::pdfkeep::translate_pdf(src, dst, ask, progress, cancel).map(|_| ())
        }
        other => bail!("Translating .{other} with its format is not supported"),
    }
}

// ------------------------------------------------------------------ parts of a container

fn is_docx_part(name: &str) -> bool {
    name == "word/document.xml"
        || (name.starts_with("word/")
            && name.ends_with(".xml")
            && (name.starts_with("word/header")
                || name.starts_with("word/footer")
                || name == "word/footnotes.xml"
                || name == "word/endnotes.xml"))
}

fn is_epub_part(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm")
}

/// DOCX, ODT and EPUB are ZIP files. Only the parts with text are rewritten; the rest is copied.
fn translate_zip(
    src: &Path,
    dst: &Path,
    fmt: Fmt,
    is_part: impl Fn(&str) -> bool,
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<()> {
    let file = std::fs::File::open(src).with_context(|| format!("Cannot open {}", src.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("Not a valid ZIP-based document")?;
    let mut entries: Vec<(String, bool, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        let name = f.name()?.into_owned();
        let is_dir = f.is_dir();
        let mut buf = Vec::new();
        if !is_dir {
            f.read_to_end(&mut buf)?;
        }
        entries.push((name, is_dir, buf));
    }
    let parts: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.1 && is_part(e.0.as_str()))
        .map(|(i, _)| i)
        .collect();
    let xmls: Vec<String> = parts.iter().map(|&i| decode(&entries[i].2)).collect();
    let out = translate_xmls(fmt, &xmls, ask, progress, cancel)?;
    for (k, &i) in parts.iter().enumerate() {
        entries[i].2 = out[k].clone().into_bytes();
    }

    let file = std::fs::File::create(dst).with_context(|| format!("Cannot write {}", dst.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    for (name, is_dir, data) in &entries {
        let mut opts = zip::write::SimpleFileOptions::default();
        if name == "mimetype" {
            // OpenDocument requires this entry uncompressed.
            opts = opts.compression_method(zip::CompressionMethod::Stored);
        }
        if *is_dir {
            zip.add_directory(name.clone(), opts)?;
        } else {
            zip.start_file(name.clone(), opts)?;
            zip.write_all(data)?;
        }
    }
    zip.finish()?;
    Ok(())
}

// ------------------------------------------------------------------ XML rewriting

#[derive(Clone, Copy, PartialEq)]
enum Fmt {
    Docx,
    Odt,
    Html,
}

const HTML_UNITS: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "dt", "dd", "td", "th", "caption", "figcaption",
    "blockquote", "pre", "div", "section", "article", "header", "footer", "nav", "aside", "address",
    "summary", "button", "label", "option", "body", "center",
];
const HTML_SKIP: &[&str] = &["script", "style", "head", "noscript", "svg", "math", "code", "kbd", "samp"];

fn is_unit(fmt: Fmt, name: &[u8]) -> bool {
    match fmt {
        Fmt::Docx => name == b"p",
        Fmt::Odt => name == b"p" || name == b"h",
        Fmt::Html => HTML_UNITS.iter().any(|u| u.as_bytes() == name),
    }
}

fn is_skip(fmt: Fmt, name: &[u8]) -> bool {
    fmt == Fmt::Html && HTML_SKIP.iter().any(|u| u.as_bytes() == name)
}

/// State shared by the two passes over the same files. Pass one collects the text of each unit;
/// pass two writes the translations in. Units get their numbers in the same order in both passes.
struct Pass<'a> {
    fmt: Fmt,
    /// Text of every unit, indexed by unit number.
    texts: Vec<String>,
    /// Translation of each unit, when there is one.
    tr: Option<&'a HashMap<usize, String>>,
}

/// Runs both passes and returns the rewritten XML of each part.
fn translate_xmls(
    fmt: Fmt,
    xmls: &[String],
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<Vec<String>> {
    let mut collect = Pass { fmt, texts: Vec::new(), tr: None };
    for x in xmls {
        rewrite(x, &mut collect)?;
    }
    let segs: Vec<(usize, String)> = collect
        .texts
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.trim().is_empty())
        .map(|(i, t)| (i, t.trim().to_string()))
        .collect();
    let tr = translate_segments(&segs, ask, progress, cancel)?;
    let mut apply = Pass { fmt, texts: Vec::new(), tr: Some(&tr) };
    xmls.iter().map(|x| rewrite(x, &mut apply)).collect()
}

/// Walks one XML part. Collects unit texts into `pass.texts`; when `pass.tr` is set, writes the
/// translations in and passes everything else through unchanged.
fn rewrite(xml: &str, pass: &mut Pass) -> Result<String> {
    let fmt = pass.fmt;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    reader.config_mut().trim_text(false);
    let mut w = Writer::new(Vec::new());
    // Open units: (element name, unit number).
    let mut units: Vec<(Vec<u8>, usize)> = Vec::new();
    let mut emitted: HashSet<usize> = HashSet::new();
    let mut t_depth = 0usize; // inside a DOCX w:t
    let mut skip = 0usize; // inside script, style, …

    loop {
        let ev = reader.read_event()?;
        match ev {
            Event::Eof => break,
            Event::Start(e) => {
                let name = e.local_name().as_ref().as_bytes().to_vec();
                if is_skip(fmt, &name) {
                    skip += 1;
                }
                if skip == 0 && is_unit(fmt, &name) {
                    let id = pass.texts.len();
                    pass.texts.push(String::new());
                    units.push((name.clone(), id));
                }
                if fmt == Fmt::Docx && name == b"t" {
                    t_depth += 1;
                }
                w.write_event(Event::Start(e))?;
            }
            Event::Empty(e) => {
                // In ODT the spaces, tabs and breaks of a unit are part of its translation.
                if fmt == Fmt::Odt && skip == 0 {
                    if let Some(&(_, id)) = units.last() {
                        let piece = match e.local_name().as_ref().as_bytes() {
                            b"s" | b"line-break" => Some(" "),
                            b"tab" => Some("\t"),
                            _ => None,
                        };
                        if let Some(piece) = piece {
                            pass.texts[id].push_str(piece);
                            if pass.tr.is_some_and(|m| m.contains_key(&id)) {
                                continue;
                            }
                        }
                    }
                }
                w.write_event(Event::Empty(e))?;
            }
            Event::End(e) => {
                let name = e.local_name().as_ref().as_bytes().to_vec();
                if fmt == Fmt::Docx && name == b"t" {
                    t_depth = t_depth.saturating_sub(1);
                }
                if is_skip(fmt, &name) {
                    skip = skip.saturating_sub(1);
                }
                if let Some(pos) = units.iter().rposition(|(n, _)| *n == name) {
                    // Close the units from the innermost one out, adding any translation not yet written.
                    for (_, id) in units.drain(pos..).rev() {
                        if let Some(tx) = pass.tr.and_then(|m| m.get(&id)) {
                            if emitted.insert(id) {
                                write_translation(&mut w, tx)?;
                            }
                        }
                    }
                }
                w.write_event(Event::End(e))?;
            }
            Event::Text(t) => {
                let counted = skip == 0 && !units.is_empty() && (fmt != Fmt::Docx || t_depth > 0);
                if !counted {
                    w.write_event(Event::Text(t))?;
                    continue;
                }
                let id = units.last().map(|(_, id)| *id).unwrap_or(0);
                let raw: &str = &t;
                let s = match unescape(raw) {
                    Ok(c) => c.into_owned(),
                    Err(_) => raw.to_string(),
                };
                pass.texts[id].push_str(&s);
                match pass.tr.and_then(|m| m.get(&id)) {
                    Some(tx) => {
                        if emitted.insert(id) {
                            write_translation(&mut w, tx)?;
                        }
                    }
                    None => w.write_event(Event::Text(t))?,
                }
            }
            Event::GeneralRef(r) => {
                let counted = skip == 0 && !units.is_empty() && (fmt != Fmt::Docx || t_depth > 0);
                if !counted {
                    w.write_event(Event::GeneralRef(r))?;
                    continue;
                }
                let id = units.last().map(|(_, id)| *id).unwrap_or(0);
                pass.texts[id].push_str(&general_ref(&r).unwrap_or_default());
                match pass.tr.and_then(|m| m.get(&id)) {
                    Some(tx) => {
                        if emitted.insert(id) {
                            write_translation(&mut w, tx)?;
                        }
                    }
                    None => w.write_event(Event::GeneralRef(r))?,
                }
            }
            Event::Decl(_) => {
                // The text is written out as UTF-8 whatever the original encoding was.
                w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;
            }
            other => w.write_event(other)?,
        }
    }
    Ok(String::from_utf8(w.into_inner())?)
}

/// Writes a translation as one text node. Line breaks become spaces, since a unit is one line.
fn write_translation(w: &mut Writer<Vec<u8>>, text: &str) -> Result<()> {
    let clean = text.replace(['\r', '\n'], " ");
    w.write_event(Event::Text(BytesText::from_escaped(escape(&clean))))?;
    Ok(())
}

// ------------------------------------------------------------------ subtitles

/// SRT and WebVTT: the timing lines and numbers stay, each cue's text is translated.
fn translate_subtitles(
    src: &Path,
    dst: &Path,
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<()> {
    let text = decode(&read_bytes(src)?);
    let lines: Vec<&str> = text.lines().collect();
    // Pieces: a kept line, or the number of a cue whose text is translated.
    enum Piece<'a> {
        Line(&'a str),
        Cue(usize),
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut cues: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        pieces.push(Piece::Line(line));
        if line.contains("-->") {
            let mut body: Vec<&str> = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                body.push(lines[i]);
                i += 1;
            }
            if !body.is_empty() {
                pieces.push(Piece::Cue(cues.len()));
                cues.push(body.join("\n"));
            }
        }
    }
    let segs: Vec<(usize, String)> = cues
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.trim().is_empty())
        .map(|(i, c)| (i, c.clone()))
        .collect();
    let tr = translate_segments(&segs, ask, progress, cancel)?;

    let mut out = String::new();
    for p in &pieces {
        match p {
            Piece::Line(l) => out.push_str(l),
            Piece::Cue(n) => match tr.get(n) {
                Some(t) => out.push_str(t),
                None => out.push_str(&cues[*n]),
            },
        }
        out.push('\n');
    }
    std::fs::write(dst, out).with_context(|| format!("Cannot write {}", dst.display()))
}

// ------------------------------------------------------------------ batches

/// Translates numbered segments in batches. `segs` holds (unit number, text); the result maps
/// unit numbers to translations. A segment whose answer cannot be matched is asked for alone.
pub fn translate_segments(
    segs: &[(usize, String)],
    ask: &mut dyn FnMut(&str) -> Result<String>,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool,
) -> Result<HashMap<usize, String>> {
    let mut out = HashMap::new();
    let total = segs.len();
    let mut i = 0;
    while i < total {
        let mut end = i;
        let mut chars = 0;
        while end < total {
            let len = segs[end].1.chars().count();
            if end > i && chars + len > BATCH_CHARS {
                break;
            }
            chars += len;
            end += 1;
        }
        let batch = &segs[i..end];
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        // Report before the first answer comes back, so the row shows "0 of N" from the start.
        progress(i, total);
        let prompt = batch
            .iter()
            .enumerate()
            .map(|(k, (_, t))| format!("[{}] {}", k + 1, t))
            .collect::<Vec<_>>()
            .join("\n\n");
        let answer = ask(prompt.as_str())?;
        let mut parsed = parse_batch(&answer, batch.len());
        if batch.len() == 1 && parsed[0].is_none() {
            parsed[0] = Some(strip_marker(&answer));
        }
        for (k, (id, source)) in batch.iter().enumerate() {
            let text = match parsed[k].take() {
                Some(t) if !t.trim().is_empty() => t,
                _ => {
                    if cancel.load(Ordering::Relaxed) {
                        bail!("cancelled");
                    }
                    strip_marker(&ask(source.as_str())?)
                }
            };
            let text = text.trim().to_string();
            if !text.is_empty() {
                out.insert(*id, text);
            }
        }
        i = end;
        progress(i, total);
    }
    Ok(out)
}

/// Splits an answer into its numbered parts. Lines before the first marker and unknown numbers are ignored.
fn parse_batch(answer: &str, n: usize) -> Vec<Option<String>> {
    let mut res: Vec<Option<String>> = vec![None; n];
    let mut cur: Option<usize> = None;
    let mut buf: Vec<String> = Vec::new();
    let flush = |cur: Option<usize>, buf: &mut Vec<String>, res: &mut Vec<Option<String>>| {
        if let Some(k) = cur {
            res[k] = Some(buf.join("\n").trim().to_string());
        }
        buf.clear();
    };
    for line in answer.lines() {
        match marker(line) {
            Some((k, rest)) if (1..=n).contains(&k) => {
                flush(cur, &mut buf, &mut res);
                cur = Some(k - 1);
                buf.push(rest.to_string());
            }
            _ => {
                if cur.is_some() {
                    buf.push(line.to_string());
                }
            }
        }
    }
    flush(cur, &mut buf, &mut res);
    res
}

/// `[12] text` → (12, "text").
fn marker(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix('[')?;
    let end = rest.find(']')?;
    let k: usize = rest[..end].trim().parse().ok()?;
    Some((k, rest[end + 1..].trim_start()))
}

/// Removes a leading `[n]` that the model added to a single answer.
fn strip_marker(answer: &str) -> String {
    let a = answer.trim();
    match marker(a) {
        Some((_, rest)) => rest.trim().to_string(),
        None => a.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for the model: answers each numbered line with the same marker and a prefix.
    fn fake(user: &str) -> Result<String> {
        Ok(user
            .lines()
            .map(|l| match marker(l) {
                Some((k, rest)) => format!("[{k}] cz:{rest}"),
                None if l.trim().is_empty() => String::new(),
                None => format!("cz:{l}"),
            })
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n"))
    }

    fn run(src: &Path, dst: &Path) -> Result<()> {
        let mut ask = |u: &str| fake(u);
        let mut progress = |_: usize, _: usize| {};
        let cancel = AtomicBool::new(false);
        translate_file(src, dst, &mut ask, &mut progress, &cancel)
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("txyne-keepfmt-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn parses_numbered_answers() {
        let got = parse_batch("[1] první\n[2] druhý\nřádek\n[3] třetí", 3);
        assert_eq!(got[0].as_deref(), Some("první"));
        assert_eq!(got[1].as_deref(), Some("druhý\nřádek"));
        assert_eq!(got[2].as_deref(), Some("třetí"));
    }

    #[test]
    fn docx_keeps_table_and_styles() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Hello</w:t></w:r><w:r><w:t xml:space="preserve"> &amp; world</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:instrText> PAGE </w:instrText></w:r></w:p>
</w:body></w:document>"#;
        let src = tmp("sample.docx");
        let dst = tmp("sample.translated.docx");
        {
            let f = std::fs::File::create(&src).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("word/document.xml", o).unwrap();
            z.write_all(xml.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        run(&src, &dst).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&dst).unwrap()).unwrap();
        let mut out = String::new();
        archive.by_name("word/document.xml").unwrap().read_to_string(&mut out).unwrap();
        assert!(out.contains("cz:Hello &amp; world"), "{out}");
        assert!(out.contains("<w:tbl>"));
        assert!(out.contains("Heading1"));
        assert!(out.contains("<w:b/>"));
        assert!(out.contains("cz:Cell"));
        assert!(out.contains("<w:instrText> PAGE </w:instrText>"));
    }

    #[test]
    fn srt_keeps_numbers_and_timings() {
        let src = tmp("sub.srt");
        let dst = tmp("sub.translated.srt");
        std::fs::write(&src, "1\n00:00:01,000 --> 00:00:02,000\nHello\nthere\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n").unwrap();
        run(&src, &dst).unwrap();
        let out = std::fs::read_to_string(&dst).unwrap();
        assert!(out.contains("1\n00:00:01,000 --> 00:00:02,000\ncz:Hello\ncz:there\n"), "{out}");
        assert!(out.contains("2\n00:00:03,000 --> 00:00:04,000\ncz:Bye"), "{out}");
    }

    #[test]
    fn odt_keeps_spans_and_styles() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><office:body><office:text>
<text:h text:style-name="Heading_20_1" text:outline-level="1">Intro</text:h>
<text:p text:style-name="P1"><text:span text:style-name="T1">Bold</text:span><text:s text:c="2"/>part and more</text:p>
</office:text></office:body></office:document-content>"#;
        let src = tmp("sample.odt");
        let dst = tmp("sample.translated.odt");
        {
            let f = std::fs::File::create(&src).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.start_file("mimetype", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            z.write_all(b"application/vnd.oasis.opendocument.text").unwrap();
            z.start_file("content.xml", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(xml.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        run(&src, &dst).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&dst).unwrap()).unwrap();
        let mut out = String::new();
        archive.by_name("content.xml").unwrap().read_to_string(&mut out).unwrap();
        assert!(out.contains(r#"text:style-name="Heading_20_1""#), "{out}");
        assert!(out.contains("cz:Intro"), "{out}");
        assert!(out.contains(r#"<text:span text:style-name="T1">cz:Bold part and more</text:span>"#), "{out}");
        assert!(!out.contains("<text:s "), "{out}");
        let mime = archive.by_name("mimetype").unwrap();
        assert_eq!(mime.compression(), zip::CompressionMethod::Stored);
    }

    #[test]
    fn html_translates_text_and_keeps_tags() {
        let src = tmp("page.html");
        let dst = tmp("page.translated.html");
        std::fs::write(&src, "<html><head><title>T</title></head><body><h1 class=\"x\">Title</h1><p>Hello <em>world</em> &amp; more</p><br><script>var a=1;</script></body></html>").unwrap();
        run(&src, &dst).unwrap();
        let out = std::fs::read_to_string(&dst).unwrap();
        assert!(out.contains("<h1 class=\"x\">cz:Title</h1>"), "{out}");
        assert!(out.contains("<p>cz:Hello"), "{out}");
        assert!(out.contains("<script>var a=1;</script>"), "{out}");
        assert!(out.contains("<title>T</title>"), "{out}");
    }
}
