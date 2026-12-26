//! Reads the text out of documents so it can be translated.
//!
//! Everything here is pure Rust and built into the program: no downloads, no
//! external tools. Supported: PDF (text layer; scanned pages go to the vision model), DOCX, ODT, EPUB, RTF,
//! HTML, SRT/VTT subtitles, and plain text files (TXT, MD, CSV, JSON).

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use encoding_rs::{WINDOWS_1250, WINDOWS_1252};
use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};

/// Formats accepted by [`read_text`], shown to the user in the hint and in About.
pub const FORMATS: &str = "PDF, DOCX, ODT, EPUB, RTF, TXT, MD, HTML, CSV, JSON, SRT, VTT";

/// Image formats read with a vision model (see `llm::read_image`).
pub const IMAGE_FORMATS: &str = "PNG, JPG, WEBP, GIF, BMP";

/// Largest image sent to the model. Bigger files are refused with a readable message.
pub const MAX_IMAGE_BYTES: u64 = 15 * 1024 * 1024;

/// True for files that are read by OCR (a vision model) instead of `read_text`.
pub fn is_image(path: &Path) -> bool {
    image_mime(path).is_some()
}

/// MIME type of a supported image, from its extension.
pub fn image_mime(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// Reads the text of a document. Returns an error with a readable message when the
/// format is unknown, the file cannot be parsed, or it holds no text (for example a scan).
pub fn read_text(path: &Path) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let raw = match ext.as_str() {
        "pdf" => pdf_text(path)?,
        "docx" => docx_text(path)?,
        "odt" => odt_text(path)?,
        "epub" => epub_text(path)?,
        "rtf" => rtf_text(&read_bytes(path)?),
        "html" | "htm" => html_text(&decode(&read_bytes(path)?)),
        "srt" | "vtt" => subtitle_text(&decode(&read_bytes(path)?)),
        "txt" | "md" | "csv" | "json" => decode(&read_bytes(path)?),
        other => bail!("Unsupported file type: .{other}"),
    };
    let text = tidy(&raw);
    if text.is_empty() {
        // The caller reads a PDF without text as scanned pages (see `pdf_page_images`).
        bail!("The file contains no readable text.");
    }
    Ok(text)
}

pub(crate) fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("Cannot read {}", path.display()))
}

/// UTF-8 when valid, otherwise Windows-1250 (common for Czech and Slovak files).
pub(crate) fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => WINDOWS_1250.decode(bytes).0.into_owned(),
    }
}

/// Normalises line endings, trims each line and keeps at most one empty line in a row.
fn tidy(s: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in s.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank == 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank = 0;
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

// ------------------------------------------------------------------ PDF

fn pdf_text(path: &Path) -> Result<String> {
    pdf_extract::extract_text(path).map_err(|e| anyhow::anyhow!("PDF could not be read: {e}"))
}

/// One picture per PDF page, in page order, for scanned pages with no text layer. Returns (bytes, MIME type).
/// All pictures of a page are placed at their position on the page and the page is composed as one PNG,
/// so a page built from several strips stays one page of the original size. Pages without any picture are skipped.
/// Pictures in other encodings (CCITT fax, JPEG 2000, indexed colour, transparency masks) are skipped too.
/// Text drawn as vector shapes is not a picture, so it is not returned.
pub fn pdf_page_images(path: &Path) -> Result<Vec<(Vec<u8>, &'static str)>> {
    let doc = lopdf::Document::load(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for (_, page_id) in doc.get_pages() {
        let pictures = doc.get_page_images(page_id).unwrap_or_default();
        let mut encoded: Vec<(lopdf::ObjectId, image::RgbImage)> = Vec::new();
        for img in &pictures {
            match encode_picture(&doc, img) {
                Some(bytes) => match image::load_from_memory(&bytes) {
                    Ok(dyn_img) => encoded.push((img.id, dyn_img.to_rgb8())),
                    Err(_) => skipped += 1,
                },
                None => skipped += 1,
            }
        }
        if encoded.is_empty() {
            continue;
        }
        match compose_page(&doc, page_id, &encoded) {
            Some(page) => {
                let mut png = Vec::new();
                image::DynamicImage::ImageRgb8(page)
                    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                    .context("PNG encoding failed")?;
                if png.len() as u64 <= MAX_IMAGE_BYTES {
                    out.push((png, "image/png"));
                } else {
                    skipped += 1;
                }
            }
            None => skipped += 1,
        }
    }
    if out.is_empty() {
        bail!(
            "The PDF has no text layer and no readable pictures ({skipped} skipped). Scanned pages in CCITT or JPEG 2000 format are not supported."
        );
    }
    Ok(out)
}

/// The picture as a JPEG or PNG file, or None when its encoding is not supported.
fn encode_picture(doc: &lopdf::Document, img: &lopdf::xobject::PdfImage) -> Option<Vec<u8>> {
    let filters = img.filters.clone().unwrap_or_default();
    let size_ok = |n: usize| n as u64 <= MAX_IMAGE_BYTES;
    if filters.len() == 1 && filters[0] == "DCTDecode" {
        return (size_ok(img.content.len())).then(|| img.content.to_vec());
    }
    let plain = filters.is_empty() || (filters.len() == 1 && filters[0] == "FlateDecode");
    let channels = color_channels(doc, img.origin_dict.get(b"ColorSpace").ok());
    if !plain || channels == 0 || img.bits_per_component.unwrap_or(8) != 8 {
        return None;
    }
    let data = doc
        .get_object(img.id)
        .and_then(|o| o.as_stream())
        .and_then(|st| st.decompressed_content())
        .ok()?;
    let (w, h) = (img.width.max(0) as u32, img.height.max(0) as u32);
    if w == 0 || h == 0 || data.len() != (w as usize) * (h as usize) * channels {
        return None;
    }
    let color = if channels == 3 { png::ColorType::Rgb } else { png::ColorType::Grayscale };
    let png = encode_png(w, h, color, &data).ok()?;
    size_ok(png.len()).then_some(png)
}

fn resolve<'a>(doc: &'a lopdf::Document, o: &'a lopdf::Object) -> Option<&'a lopdf::Object> {
    match o {
        lopdf::Object::Reference(id) => doc.get_object(*id).ok(),
        other => Some(other),
    }
}

/// Places each picture of a page at its drawn position and returns the page as one picture.
/// The scale keeps the resolution of the sharpest picture. Returns None when the page has no usable size.
fn compose_page(doc: &lopdf::Document, page_id: lopdf::ObjectId, pictures: &[(lopdf::ObjectId, image::RgbImage)]) -> Option<image::RgbImage> {
    use image::imageops::{self, FilterType};
    // Page box (points), from the page's own MediaBox.
    let mut mbox = [0f32, 0.0, 612.0, 792.0];
    if let Ok(dict) = doc.get_object(page_id).and_then(|o| o.as_dict()) {
        if let Some(arr) = dict.get(b"MediaBox").ok().and_then(|o| resolve(doc, o)).and_then(|o| o.as_array().ok()) {
            let v: Vec<f32> = arr.iter().filter_map(|o| resolve(doc, o).and_then(|o| o.as_float().ok())).collect();
            if v.len() == 4 && v[2] > v[0] && v[3] > v[1] {
                mbox = [v[0], v[1], v[2], v[3]];
            }
        }
    }
    // Names of the page's picture resources.
    let mut names: Vec<(String, lopdf::ObjectId)> = Vec::new();
    if let Ok((Some(res), _)) = doc.get_page_resources(page_id) {
        let xobjects = res.get(b"XObject").ok().and_then(|o| resolve(doc, o)).and_then(|o| o.as_dict().ok());
        if let Some(xo) = xobjects {
            for (name, val) in xo.iter() {
                if let Ok(id) = val.as_reference() {
                    names.push((String::from_utf8_lossy(name).into_owned(), id));
                }
            }
        }
    }
    // Where each picture is drawn: the current transform (cm) at each `Do`, in points.
    let mut placed: Vec<(lopdf::ObjectId, [f32; 4])> = Vec::new();
    if let Ok(bytes) = doc.get_page_content(page_id) {
        if let Ok(content) = lopdf::content::Content::decode(&bytes) {
            let mut ctm = [1f32, 0.0, 0.0, 1.0, 0.0, 0.0];
            let mut stack: Vec<[f32; 6]> = Vec::new();
            for op in &content.operations {
                match op.operator.as_str() {
                    "q" => stack.push(ctm),
                    "Q" => ctm = stack.pop().unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
                    "cm" if op.operands.len() == 6 => {
                        let m: Vec<f32> = op.operands.iter().filter_map(|o| o.as_float().ok()).collect();
                        if m.len() == 6 {
                            let (a1, b1, c1, d1, e1, f1) = (m[0], m[1], m[2], m[3], m[4], m[5]);
                            let (a2, b2, c2, d2, e2, f2) = (ctm[0], ctm[1], ctm[2], ctm[3], ctm[4], ctm[5]);
                            ctm = [
                                a1 * a2 + b1 * c2,
                                a1 * b2 + b1 * d2,
                                c1 * a2 + d1 * c2,
                                c1 * b2 + d1 * d2,
                                e1 * a2 + f1 * c2 + e2,
                                e1 * b2 + f1 * d2 + f2,
                            ];
                        }
                    }
                    "Do" => {
                        let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) else { continue };
                        let name = String::from_utf8_lossy(name).into_owned();
                        let Some(id) = names.iter().find(|(n, _)| *n == name).map(|(_, id)| *id) else { continue };
                        let xs = [ctm[4], ctm[0] + ctm[4], ctm[2] + ctm[4], ctm[0] + ctm[2] + ctm[4]];
                        let ys = [ctm[5], ctm[1] + ctm[5], ctm[3] + ctm[5], ctm[1] + ctm[3] + ctm[5]];
                        let x0 = xs.iter().cloned().fold(f32::MAX, f32::min);
                        let x1 = xs.iter().cloned().fold(f32::MIN, f32::max);
                        let y0 = ys.iter().cloned().fold(f32::MAX, f32::min);
                        let y1 = ys.iter().cloned().fold(f32::MIN, f32::max);
                        if x1 - x0 > 0.0 && y1 - y0 > 0.0 {
                            placed.push((id, [x0, y0, x1, y1]));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let page_w = mbox[2] - mbox[0];
    let page_h = mbox[3] - mbox[1];
    // Pictures that were not placed (drawn inside a form, for instance) go on the page in order.
    if placed.is_empty() {
        let (w, h) = (pictures[0].1.width(), pictures[0].1.height());
        let mut canvas = image::RgbImage::from_pixel(w, h * pictures.len() as u32, image::Rgb([255, 255, 255]));
        for (k, (_, pic)) in pictures.iter().enumerate() {
            imageops::replace(&mut canvas, pic, 0, (k as u32 * h) as i64);
        }
        return Some(canvas);
    }
    // Scale: the sharpest picture keeps its own resolution.
    let mut scale = 0f32;
    for (id, r) in &placed {
        if let Some((_, pic)) = pictures.iter().find(|(p, _)| p == id) {
            scale = scale.max(pic.width() as f32 / (r[2] - r[0]));
        }
    }
    if scale <= 0.0 {
        return None;
    }
    let cw = (page_w * scale).round().max(1.0) as u32;
    let ch = (page_h * scale).round().max(1.0) as u32;
    if cw as u64 * ch as u64 > 40_000_000 {
        return None;
    }
    let mut canvas = image::RgbImage::from_pixel(cw, ch, image::Rgb([255, 255, 255]));
    for (id, r) in &placed {
        let Some((_, pic)) = pictures.iter().find(|(p, _)| p == id) else { continue };
        let w = ((r[2] - r[0]) * scale).round().max(1.0) as u32;
        let h = ((r[3] - r[1]) * scale).round().max(1.0) as u32;
        let resized = if pic.width() == w && pic.height() == h { pic.clone() } else { imageops::resize(pic, w, h, FilterType::Triangle) };
        let x = ((r[0] - mbox[0]) * scale).round() as i64;
        let y = ((mbox[3] - r[3]) * scale).round() as i64;
        imageops::replace(&mut canvas, &resized, x, y);
    }
    Some(canvas)
}

/// Colour channels of an image's colour space: DeviceRGB/DeviceGray, or an ICC profile's /N.
/// Anything else (indexed, separation, lab) gives 0 and the picture is skipped.
fn color_channels(doc: &lopdf::Document, space: Option<&lopdf::Object>) -> usize {
    let Some(space) = space else { return 0 };
    let (_, space) = doc.dereference(space).unwrap_or((None, space));
    match space {
        lopdf::Object::Name(n) => match n.as_slice() {
            b"DeviceRGB" => 3,
            b"DeviceGray" => 1,
            _ => 0,
        },
        lopdf::Object::Array(items) => {
            let is_icc = items.first().and_then(|o| o.as_name().ok()) == Some(b"ICCBased".as_slice());
            if !is_icc {
                return 0;
            }
            let profile = items.get(1).and_then(|o| doc.dereference(o).ok().map(|(_, o)| o));
            let n = profile
                .and_then(|o| o.as_stream().ok())
                .and_then(|st| st.dict.get(b"N").ok())
                .and_then(|o| o.as_i64().ok());
            match n {
                Some(3) => 3,
                Some(1) => 1,
                _ => 0,
            }
        }
        _ => 0,
    }
}

fn encode_png(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(data)?;
    drop(writer);
    Ok(buf)
}

// ------------------------------------------------------------------ ZIP helpers

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    zip::ZipArchive::new(f).context("Not a valid ZIP-based document")
}

fn zip_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut entry = archive
        .by_name(name)
        .with_context(|| format!("Missing {name} in the document"))?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf)?;
    Ok(decode(&buf))
}

/// Entity references such as `&amp;` or `&#353;` arrive as their own events.
pub(crate) fn general_ref(r: &quick_xml::events::BytesRef) -> Result<String> {
    if let Some(c) = r.resolve_char_ref()? {
        return Ok(c.to_string());
    }
    Ok(unescape(&format!("&{};", &**r))?.into_owned())
}

fn local_name(e: &BytesStart) -> String {
    e.local_name().as_ref().to_string()
}

fn attr(e: &BytesStart, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find_map(|a| (a.key.local_name().as_ref() == key).then(|| a.value.to_string()))
}

// ------------------------------------------------------------------ DOCX

/// Word: text lives in `w:t`; paragraphs `w:p` end lines; `w:tab` and `w:br` are tab and line break.
fn docx_text(path: &Path) -> Result<String> {
    let mut zip = open_zip(path)?;
    let xml = zip_entry(&mut zip, "word/document.xml")?;
    let mut reader = Reader::from_str(&xml);
    let mut out = String::new();
    let mut in_text = false;
    loop {
        match reader.read_event()? {
            Event::Start(e) => match local_name(&e).as_str() {
                "t" => in_text = true,
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Event::Empty(e) => match local_name(&e).as_str() {
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => out.push('\n'),
                _ => {}
            },
            Event::Text(t) if in_text => out.push_str(&unescape(&t)?.into_owned()),
            Event::GeneralRef(r) if in_text => out.push_str(&general_ref(&r)?),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ ODT

/// OpenDocument: text in `content.xml`; `text:p` and `text:h` end lines, `text:s` is a space.
fn odt_text(path: &Path) -> Result<String> {
    let mut zip = open_zip(path)?;
    let xml = zip_entry(&mut zip, "content.xml")?;
    let mut reader = Reader::from_str(&xml);
    let mut out = String::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) => match local_name(&e).as_str() {
                "s" => {
                    let n: usize = attr(&e, "c").and_then(|c| c.parse().ok()).unwrap_or(1);
                    out.extend(std::iter::repeat_n(' ', n));
                }
                "tab" => out.push('\t'),
                "line-break" => out.push('\n'),
                _ => {}
            },
            Event::End(e) => {
                if matches!(e.local_name().as_ref(), "p" | "h") {
                    out.push('\n');
                }
            }
            Event::Text(t) => {
                let s = unescape(&t)?.into_owned();
                // Layout whitespace between elements is not content; ODT encodes real spaces as text:s.
                if !s.trim().is_empty() {
                    out.push_str(&s);
                }
            }
            Event::GeneralRef(r) => out.push_str(&general_ref(&r)?),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ EPUB

/// EPUB: the reading order comes from the package file (OPF); each chapter is XHTML.
fn epub_text(path: &Path) -> Result<String> {
    let mut zip = open_zip(path)?;
    let container = zip_entry(&mut zip, "META-INF/container.xml")?;
    let opf_path = find_rootfile(&container).context("EPUB has no package file")?;
    let opf = zip_entry(&mut zip, &opf_path)?;
    let dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();

    let (manifest, spine) = read_opf(&opf)?;
    let mut out = String::new();
    for idref in spine {
        let Some(href) = manifest.iter().find(|(id, _)| *id == idref).map(|(_, h)| h) else {
            continue;
        };
        let Ok(xhtml) = zip_entry(&mut zip, &format!("{dir}{href}")) else {
            continue;
        };
        out.push_str(&html_text(&xhtml));
        out.push_str("\n\n");
    }
    Ok(out)
}

fn find_rootfile(container: &str) -> Option<String> {
    let mut reader = Reader::from_str(container);
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if local_name(&e) == "rootfile" => {
                return attr(&e, "full-path");
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Returns the manifest (id, href) pairs and the spine (reading order of ids).
fn read_opf(opf: &str) -> Result<(Vec<(String, String)>, Vec<String>)> {
    let mut reader = Reader::from_str(opf);
    let mut manifest = Vec::new();
    let mut spine = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) => match local_name(&e).as_str() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(&e, "id"), attr(&e, "href")) {
                        manifest.push((id, href));
                    }
                }
                "itemref" => {
                    if let Some(idref) = attr(&e, "idref") {
                        spine.push(idref);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((manifest, spine))
}

// ------------------------------------------------------------------ HTML

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "tr",
    "table",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "header",
    "footer",
    "blockquote",
    "pre",
    "hr",
    "dt",
    "dd",
    "figure",
    "figcaption",
    "nav",
    "aside",
    "body",
];
const SKIP_TAGS: &[&str] = &["script", "style", "head", "noscript", "svg"];

/// Strips tags and decodes entities. Scripts, styles and the head are dropped; block tags become line breaks.
pub fn html_text(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut skip_until: Option<String> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            // Comment
            if chars[i..].starts_with(&['<', '!', '-', '-']) {
                i = find_seq(&chars, i, &['-', '-', '>'])
                    .map(|p| p + 3)
                    .unwrap_or(chars.len());
                continue;
            }
            let Some(end) = chars[i..].iter().position(|&x| x == '>').map(|p| p + i) else {
                break;
            };
            let inner: String = chars[i + 1..end].iter().collect();
            i = end + 1;
            let closing = inner.starts_with('/');
            let name: String = inner
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            if let Some(s) = &skip_until {
                if closing && *s == name {
                    skip_until = None;
                }
                continue;
            }
            if name.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
                continue;
            }
            if SKIP_TAGS.contains(&name.as_str()) && !closing && !inner.ends_with('/') {
                skip_until = Some(name);
            } else if BLOCK_TAGS.contains(&name.as_str()) {
                push_break(&mut out);
            } else if matches!(name.as_str(), "td" | "th") {
                if !out.ends_with(['\t', '\n']) {
                    out.push('\t');
                }
            }
            continue;
        }
        if skip_until.is_some() {
            i += 1;
            continue;
        }
        if c == '&' {
            if let Some((ch, len)) = decode_entity(&chars[i..]) {
                out.push(ch);
                i += len;
                continue;
            }
        }
        if c.is_whitespace() {
            if !out.ends_with(|x: char| x.is_whitespace()) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    tidy(&out)
}

fn push_break(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn find_seq(chars: &[char], from: usize, pat: &[char]) -> Option<usize> {
    (from..chars.len().saturating_sub(pat.len() - 1)).find(|&p| chars[p..].starts_with(pat))
}

/// Decodes `&name;`, `&#123;` or `&#x7B;` at the start of `s`. Returns the char and how many chars it used.
fn decode_entity(s: &[char]) -> Option<(char, usize)> {
    let end = s.iter().take(12).position(|&c| c == ';')?;
    let body: String = s[1..end].iter().collect();
    let ch = if let Some(num) = body.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        char::from_u32(code)?
    } else {
        match body.as_str() {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => ' ',
            "ndash" => '–',
            "mdash" => '—',
            "hellip" => '…',
            "lsquo" => '‘',
            "rsquo" => '’',
            "ldquo" => '“',
            "rdquo" => '”',
            _ => return None,
        }
    };
    Some((ch, end + 1))
}

/// Writes the translated HTML to a temporary file, with scripts and embedded content removed,
/// and opens it in the default browser. A Content-Security-Policy also blocks scripts and network loads.
pub fn open_html_preview(html: &str) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("txyne-preview-{}.html", std::process::id()));
    std::fs::write(&path, safe_html(html)).map_err(|e| format!("Cannot write preview: {e}"))?;
    open_file(&path)
}

/// Opens a file with the program that is registered for its type (browser, Word, PDF viewer...).
pub fn open_file(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let launched = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let launched = std::process::Command::new("xdg-open").arg(path).spawn();
    launched.map(|_| ()).map_err(|e| format!("Cannot open {}: {e}", path.display()))
}

/// Removes script, iframe, object, embed and style-free active content and adds a strict policy.
pub fn safe_html(src: &str) -> String {
    let mut body = src.to_string();
    for tag in ["script", "iframe", "object", "embed", "frame", "frameset", "link", "meta", "base"] {
        body = strip_element(&body, tag);
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data: file:; style-src 'unsafe-inline'; font-src data: file:\">\
         </head><body>{body}</body></html>"
    )
}

/// Removes every `<tag ...>...</tag>` (or a lone opening `<tag ...>`), ignoring case.
fn strip_element(src: &str, tag: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    loop {
        let lower = rest.to_ascii_lowercase();
        let open = format!("<{tag}");
        let Some(start) = lower.find(&open) else {
            out.push_str(rest);
            break;
        };
        // Make sure it is the whole tag name (not e.g. <metadata>).
        let after = lower[start + open.len()..].chars().next();
        if matches!(after, Some(c) if c.is_ascii_alphanumeric() || c == '-') {
            out.push_str(&rest[..start + open.len()]);
            rest = &rest[start + open.len()..];
            continue;
        }
        out.push_str(&rest[..start]);
        let close = format!("</{tag}");
        let end = match lower[start..].find(&close) {
            Some(c) => {
                let c = start + c;
                lower[c..].find('>').map(|g| c + g + 1).unwrap_or(rest.len())
            }
            // Void tags (meta, link, base, embed) end with their own '>'; an unclosed container
            // (such as a script) would run on to the end, so everything after it is dropped.
            None if matches!(tag, "meta" | "link" | "base" | "embed") => {
                lower[start..].find('>').map(|g| start + g + 1).unwrap_or(rest.len())
            }
            None => rest.len(),
        };
        rest = &rest[end..];
    }
    out
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn scripts_and_frames_are_removed() {
        let html = "<p>Ahoj</p><SCRIPT type=x>alert(1)</SCRIPT><iframe src='x'></iframe><p onclick=y>Svět</p>";
        let out = safe_html(html);
        assert!(!out.to_ascii_lowercase().contains("<script"));
        assert!(!out.to_ascii_lowercase().contains("alert"));
        assert!(!out.to_ascii_lowercase().contains("<iframe"));
        assert!(out.contains("<p>Ahoj</p>"));
        assert!(out.contains("Content-Security-Policy"));
    }

    #[test]
    fn unclosed_script_is_cut_to_the_end() {
        let out = strip_element("<p>a</p><script>evil()", "script");
        assert_eq!(out, "<p>a</p>");
    }
}

// ------------------------------------------------------------------ RTF

/// Destinations whose text is not part of the document body.
const RTF_SKIP: &[&[u8]] = &[
    b"fonttbl",
    b"colortbl",
    b"stylesheet",
    b"info",
    b"pict",
    b"object",
    b"header",
    b"footer",
    b"headerl",
    b"headerr",
    b"footerl",
    b"footerr",
    b"listtable",
    b"listoverridetable",
    b"rsidtbl",
    b"generator",
    b"themedata",
    b"colorschememapping",
    b"latentstyles",
    b"datastore",
    b"xmlnstbl",
    b"filetbl",
];

/// Minimal RTF reader: keeps text, paragraph and tab breaks, decodes `\'hh` and `\uN`.
fn rtf_text(b: &[u8]) -> String {
    let cp = if b.windows(12).any(|w| w == b"\\ansicpg1250") {
        WINDOWS_1250
    } else {
        WINDOWS_1252
    };
    let byte_char = |x: u8| {
        cp.decode_without_bom_handling(&[x])
            .0
            .chars()
            .next()
            .unwrap_or('?')
    };
    let hex = |x: u8| (x as char).to_digit(16);

    let mut out = String::new();
    let mut stack: Vec<bool> = Vec::new();
    let mut skip = false;
    let mut group_start = false;
    let mut uc: usize = 1;
    let mut fallback: usize = 0; // characters to drop after \uN
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'{' => {
                stack.push(skip);
                group_start = true;
                i += 1;
            }
            b'}' => {
                skip = stack.pop().unwrap_or(false);
                group_start = false;
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&d) = b.get(i) else { break };
                if d.is_ascii_alphabetic() {
                    let ws = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &b[ws..i];
                    let mut num: Option<i64> = None;
                    let ns = i;
                    if i < b.len() && b[i] == b'-' {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i > ns && !(i == ns + 1 && b[ns] == b'-') {
                        num = std::str::from_utf8(&b[ns..i])
                            .ok()
                            .and_then(|x| x.parse().ok());
                    } else {
                        i = ns;
                    }
                    if b.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    if group_start && RTF_SKIP.contains(&word) {
                        skip = true;
                    }
                    group_start = false;
                    if skip {
                        continue;
                    }
                    match word {
                        b"par" | b"line" => out.push('\n'),
                        b"tab" => out.push('\t'),
                        b"emdash" => out.push('—'),
                        b"endash" => out.push('–'),
                        b"lquote" => out.push('‘'),
                        b"rquote" => out.push('’'),
                        b"ldblquote" => out.push('“'),
                        b"rdblquote" => out.push('”'),
                        b"bullet" => out.push('•'),
                        b"uc" => uc = num.unwrap_or(1).max(0) as usize,
                        b"u" => {
                            if let Some(n) = num {
                                let n = if n < 0 { n + 65536 } else { n } as u32;
                                out.push(char::from_u32(n).unwrap_or('?'));
                                fallback = uc;
                            }
                        }
                        _ => {}
                    }
                } else {
                    i += 1;
                    group_start = false;
                    match d {
                        b'\'' => {
                            if let (Some(&h), Some(&l)) = (b.get(i), b.get(i + 1)) {
                                if let (Some(h), Some(l)) = (hex(h), hex(l)) {
                                    let byte = (h * 16 + l) as u8;
                                    i += 2;
                                    if fallback > 0 {
                                        fallback -= 1;
                                    } else if !skip {
                                        out.push(byte_char(byte));
                                    }
                                }
                            }
                        }
                        b'*' => {
                            // Ignorable destination: skip the whole group.
                            if group_start || out.is_empty() {
                                skip = true;
                            }
                        }
                        b'\\' | b'{' | b'}' if !skip => out.push(d as char),
                        b'~' if !skip => out.push('\u{a0}'),
                        b'\n' | b'\r' if !skip => out.push('\n'),
                        _ => {}
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                group_start = false;
                if !skip {
                    if fallback > 0 {
                        fallback -= 1;
                    } else {
                        out.push(byte_char(c));
                    }
                }
                i += 1;
            }
        }
    }
    out
}

// ------------------------------------------------------------------ Subtitles

/// SRT and WebVTT: keeps only the spoken text, without numbers, timestamps and headers.
fn subtitle_text(src: &str) -> String {
    let mut out = String::new();
    let mut in_note = false;
    for line in src.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.is_empty() {
            in_note = false;
            continue;
        }
        if in_note {
            continue;
        }
        if t.contains("-->")
            || t.starts_with("WEBVTT")
            || t.starts_with("Kind:")
            || t.starts_with("Language:")
        {
            continue;
        }
        if t.starts_with("NOTE") {
            in_note = true;
            continue;
        }
        if t.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        out.push_str(&html_text(t));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_strips_tags_and_scripts() {
        let s = "<html><head><title>T</title></head><body><script>x()</script><p>Ahoj &amp; svět</p><p>Dva</p></body></html>";
        assert_eq!(html_text(s), "Ahoj & svět\nDva");
    }

    #[test]
    fn rtf_plain_text_and_hex() {
        let s = br"{\rtf1\ansi\ansicpg1250{\fonttbl{\f0 Arial;}}\f0 Zlut\'fd k\'f9\par Druh\'e1 \tab radka}";
        assert_eq!(rtf_text(s), "Zlutý ků\nDruhá \tradka");
    }

    #[test]
    fn png_encoding_round_trips_pixels() {
        let data = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9];
        let png = encode_png(2, 2, png::ColorType::Rgb, &data).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut out).unwrap();
        assert_eq!(&out[..12], &data);
    }

    #[test]
    fn pdf_without_pictures_or_text_is_an_error() {
        let mut doc = lopdf::Document::with_version("1.5");
        let pages = doc.new_object_id();
        let page = doc.add_object(lopdf::dictionary! { "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()] });
        doc.objects.insert(pages, lopdf::dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
        let catalog = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join("txyne_empty_test.pdf");
        doc.save(&path).unwrap();
        let err = pdf_page_images(&path).unwrap_err().to_string();
        let _ = std::fs::remove_file(&path);
        assert!(err.contains("no text layer"), "{err}");
    }

    #[test]
    fn images_are_recognised_by_extension() {
        assert_eq!(image_mime(Path::new("scan.JPG")), Some("image/jpeg"));
        assert_eq!(image_mime(Path::new("page.png")), Some("image/png"));
        assert!(is_image(Path::new("a.webp")));
        assert!(!is_image(Path::new("a.pdf")));
        assert!(!is_image(Path::new("a.tiff")));
    }

    #[test]
    fn subtitles_drop_timing() {
        let s = "1\n00:00:01,000 --> 00:00:02,000\nAhoj\n\n2\n00:00:03,000 --> 00:00:04,000\n<i>Svět</i>\n";
        assert_eq!(tidy(&subtitle_text(s)), "Ahoj\nSvět");
    }

    #[test]
    fn decode_falls_back_to_cp1250() {
        assert_eq!(decode(&[0x9E, 0x6C, 0x75, 0x74, 0xFD]), "žlutý");
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use std::io::Write;

    /// Writes a ZIP-based document (docx, odt, epub) with the given entries into a temp file.
    fn make_zip(name: &str, entries: &[(&str, &str)]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("txyne-test-{}-{name}", std::process::id()));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (entry, body) in entries {
            zip.start_file(*entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn docx_paragraphs_and_tabs() {
        let xml = r#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>První </w:t></w:r><w:r><w:t>odstavec &amp; text</w:t></w:r></w:p>
            <w:p><w:r><w:t>A</w:t></w:r><w:r><w:tab/><w:t>B</w:t></w:r></w:p>
            </w:body></w:document>"#;
        let p = make_zip("a.docx", &[("word/document.xml", xml)]);
        let text = read_text(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(text, "První odstavec & text\nA\tB");
    }

    #[test]
    fn odt_paragraphs_and_spaces() {
        let xml = r#"<?xml version="1.0"?><office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text>
            <text:h>Nadpis</text:h>
            <text:p>Ahoj<text:s text:c="2"/>světe</text:p>
            </office:text></office:body></office:document-content>"#;
        let p = make_zip("a.odt", &[("content.xml", xml)]);
        let text = read_text(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(text, "Nadpis\nAhoj  světe");
    }

    #[test]
    fn epub_follows_spine_order() {
        let container = r#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="x"/></rootfiles></container>"#;
        let opf = r#"<?xml version="1.0"?><package><manifest>
            <item id="c2" href="two.xhtml" media-type="application/xhtml+xml"/>
            <item id="c1" href="one.xhtml" media-type="application/xhtml+xml"/>
            </manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#;
        let one = "<html><head><title>x</title></head><body><h1>Kapitola 1</h1><p>Jedna</p></body></html>";
        let two = "<html><body><p>Dvě</p></body></html>";
        let p = make_zip(
            "a.epub",
            &[
                ("META-INF/container.xml", container),
                ("OEBPS/content.opf", opf),
                ("OEBPS/one.xhtml", one),
                ("OEBPS/two.xhtml", two),
            ],
        );
        let text = read_text(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(text, "Kapitola 1\nJedna\n\nDvě");
    }

    #[test]
    fn plain_text_file_in_cp1250() {
        let path = std::env::temp_dir().join(format!("txyne-test-{}-b.txt", std::process::id()));
        std::fs::write(
            &path,
            [
                0x9E, 0x6C, 0x75, 0x74, 0xFD, b'\r', b'\n', b'\r', b'\n', b'\r', b'\n', b'k',
            ],
        )
        .unwrap();
        let text = read_text(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(text, "žlutý\n\nk");
    }

    #[test]
    fn unsupported_and_empty_are_errors() {
        let p = std::env::temp_dir().join(format!("txyne-test-{}-c.png", std::process::id()));
        std::fs::write(&p, b"x").unwrap();
        assert!(
            read_text(&p)
                .unwrap_err()
                .to_string()
                .contains("Unsupported")
        );
        std::fs::write(&p, b"  \n ").unwrap();
        let p2 = std::env::temp_dir().join(format!("txyne-test-{}-d.txt", std::process::id()));
        std::fs::rename(&p, &p2).unwrap();
        assert!(
            read_text(&p2)
                .unwrap_err()
                .to_string()
                .contains("no readable text")
        );
        let _ = std::fs::remove_file(&p2);
    }
}

#[cfg(test)]
mod live_pdf {
    #[test]
    #[ignore = "set TXYNE_TEST_PDF to a PDF path"]
    fn pictures_of_a_real_pdf() {
        let Ok(p) = std::env::var("TXYNE_TEST_PDF") else { return };
        let pics = super::pdf_page_images(std::path::Path::new(&p)).unwrap();
        for (i, (b, m)) in pics.iter().enumerate() {
            println!("picture {i}: {m} {} bytes", b.len());
            if let Ok(out) = std::env::var("TXYNE_TEST_OUT") {
                let _ = std::fs::write(format!("{out}-{i}.png"), b);
            }
        }
        println!("count {}", pics.len());
    }
}
