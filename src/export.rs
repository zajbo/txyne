//! Writes a translation as a real file in the format of the source document, so Preview can show
//! it in the program that opens that format. Only the standard library, `zip`, `encoding_rs` and
//! `printpdf` are used; nothing is downloaded.

use std::io::{Cursor, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use encoding_rs::WINDOWS_1250;
use printpdf::{Mm, Op, PdfDocument, PdfFontHandle, PdfPage, PdfSaveOptions, Point, ParsedFont, Pt, TextItem};

/// Formats that Preview writes as a file of the same kind.
pub fn can_export(ext: &str) -> bool {
    matches!(ext, "docx" | "odt" | "rtf" | "pdf")
}

/// Writes `text` as a `.ext` file in a temporary folder and returns its path.
pub fn write_preview(ext: &str, stem: &str, text: &str) -> Result<PathBuf> {
    let bytes = match ext {
        "docx" => docx_bytes(text)?,
        "odt" => odt_bytes(text)?,
        "rtf" => rtf_bytes(text),
        "pdf" => pdf_bytes(text)?,
        other => bail!("Preview as .{other} is not supported"),
    };
    let dir = std::env::temp_dir().join(format!("txyne-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).context("Cannot create the preview folder")?;
    let path = dir.join(format!("{stem}.translated.{ext}"));
    std::fs::write(&path, bytes).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(path)
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn zip_bytes(entries: &[(&str, &[u8], bool)]) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, stored) in entries {
        let mut opts = zip::write::SimpleFileOptions::default();
        if *stored {
            opts = opts.compression_method(zip::CompressionMethod::Stored);
        }
        zip.start_file(*name, opts)?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Word: one paragraph per line of the translation.
fn docx_bytes(text: &str) -> Result<Vec<u8>> {
    let mut body = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            body.push_str("<w:p/>");
        } else {
            body.push_str(&format!(
                "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                escape_xml(line)
            ));
        }
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
        </Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
        </Relationships>";
    zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes(), false),
        ("_rels/.rels", rels.as_bytes(), false),
        ("word/document.xml", document.as_bytes(), false),
    ])
}

/// OpenDocument text: the `mimetype` entry must come first and be stored without compression.
fn odt_bytes(text: &str) -> Result<Vec<u8>> {
    let mut body = String::new();
    for line in text.lines() {
        body.push_str(&format!("<text:p>{}</text:p>", escape_xml(line)));
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\">\
         <office:body><office:text>{body}</office:text></office:body></office:document-content>"
    );
    let manifest = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">\
        <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>\
        <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
        </manifest:manifest>";
    zip_bytes(&[
        ("mimetype", b"application/vnd.oasis.opendocument.text", true),
        ("META-INF/manifest.xml", manifest.as_bytes(), false),
        ("content.xml", content.as_bytes(), false),
    ])
}

/// RTF in Windows-1250, so Czech letters survive. Characters outside it use `\u` escapes.
fn rtf_bytes(text: &str) -> Vec<u8> {
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1250\\deff0{\\fonttbl{\\f0\\fswiss Arial;}}\\f0\\fs24\n");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\par\n"),
            '\r' => {}
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let owned = c.to_string();
                let (bytes, _, had_errors) = WINDOWS_1250.encode(&owned);
                if !had_errors && bytes.len() == 1 {
                    out.push_str(&format!("\\'{:02x}", bytes[0]));
                } else {
                    let code = c as u32 as i32;
                    let code = if code > 32767 { code - 65536 } else { code };
                    out.push_str(&format!("\\u{code}?"));
                }
            }
        }
    }
    out.push('}');
    out.into_bytes()
}

/// A TrueType font that has Czech letters: Arial on Windows, DejaVu Sans on Linux and macOS.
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

/// Splits each line into pieces of at most `max` characters, breaking at spaces where possible.
fn wrap_line(line: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in line.split(' ') {
        let mut word = word.to_string();
        while word.chars().count() > max {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let head: String = word.chars().take(max).collect();
            word = word.chars().skip(max).collect();
            out.push(head);
        }
        let need = cur.chars().count() + word.chars().count() + usize::from(!cur.is_empty());
        if need > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    out.push(cur);
    out
}

/// A4 pages with the translation in Arial/DejaVu, 11 pt, wrapped to the page width.
fn pdf_bytes(text: &str) -> Result<Vec<u8>> {
    let font_bytes = system_font().context("No TrueType font found (Arial or DejaVu Sans), so no PDF preview")?;
    let mut font_warnings = Vec::new();
    let font = ParsedFont::from_bytes(&font_bytes, 0, &mut font_warnings).context("The font could not be read")?;
    let mut doc = PdfDocument::new("Translation");
    let font_id = doc.add_font(&font);

    let lines: Vec<String> = text.lines().flat_map(|l| wrap_line(l, 95)).collect();
    const PER_PAGE: usize = 48;
    let pages: Vec<PdfPage> = lines
        .chunks(PER_PAGE)
        .map(|chunk| {
            let mut ops = vec![
                Op::StartTextSection,
                Op::SetFont { font: PdfFontHandle::External(font_id.clone()), size: Pt(11.0) },
                Op::SetLineHeight { lh: Pt(15.0) },
                Op::SetTextCursor { pos: Point::new(Mm(20.0), Mm(278.0)) },
            ];
            for line in chunk {
                ops.push(Op::ShowText { items: vec![TextItem::Text(line.clone())] });
                ops.push(Op::AddLineBreak);
            }
            ops.push(Op::EndTextSection);
            PdfPage::new(Mm(210.0), Mm(297.0), ops)
        })
        .collect();
    let pages = if pages.is_empty() { vec![PdfPage::new(Mm(210.0), Mm(297.0), vec![])] } else { pages };
    let mut warnings = Vec::new();
    Ok(doc.with_pages(pages).save(&PdfSaveOptions::default(), &mut warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtf_keeps_czech_letters_as_cp1250() {
        let s = String::from_utf8(rtf_bytes("žluťoučký {kůň}\nkonec")).unwrap();
        assert!(s.contains("\\'9e"));
        assert!(s.contains("\\{k\\'f9\\'f2\\}"));
        assert!(s.contains("\\par"));
        assert!(s.ends_with('}'));
    }

    #[test]
    fn wrap_breaks_long_lines() {
        let parts = wrap_line(&"slovo ".repeat(40), 30);
        assert!(parts.iter().all(|p| p.chars().count() <= 30));
        assert!(parts.len() > 5);
    }

    #[test]
    fn docx_and_odt_text_can_be_read_back() {
        for ext in ["docx", "odt"] {
            let path = write_preview(ext, "roundtrip", "Ahoj & světe\n\nDruhý odstavec").unwrap();
            let text = crate::docs::read_text(&path).unwrap();
            assert!(text.contains("Ahoj & světe"), "{ext}: {text:?}");
            assert!(text.contains("Druhý odstavec"), "{ext}: {text:?}");
        }
    }

    #[test]
    fn pdf_text_can_be_read_back() {
        if system_font().is_none() {
            return; // no font on this machine
        }
        let bytes = pdf_bytes("Žluťoučký kůň\nDruhý řádek s textem.").unwrap();
        let path = std::env::temp_dir().join(format!("txyne-export-test-{}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let text = crate::docs::read_text(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("Žluťoučký kůň"), "got: {text:?}");
        assert!(text.contains("Druhý řádek"), "got: {text:?}");
    }

    #[test]
    fn docx_and_odt_are_valid_zip_files() {
        for bytes in [docx_bytes("Ahoj & svět\n\nDruhý").unwrap(), odt_bytes("Ahoj").unwrap()] {
            let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            assert!(z.len() >= 2);
            let _ = z.by_index(0).unwrap();
        }
    }
}
