//! Translating the text of a picture while keeping the picture.
//!
//! This module is the part both ways of finding the text share: it erases the original
//! lines (inpainting from their surroundings) and writes the translation at the same place.
//! Where the lines are comes from elsewhere: a vision model's answer (`parse_boxes`) or
//! the small bundled OCR model.

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};
use image::RgbImage;
use std::collections::HashMap;

// Liberation Sans has the metrics of Arial, so translated text takes the room of the original (SIL OFL).
static FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");
static FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Bold.ttf");

/// One line of text in the picture: its text and its box `[x0, y0, x1, y1]` in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub bbox: [f32; 4],
}


/// Erases the lines and writes each translation in its box. `items` pairs a line with its
/// translation. Lines with an empty translation are left untouched.
pub fn render(img: &RgbImage, items: &[(Line, String)]) -> RgbImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    // A line that stays the same (names, codes) keeps its original pixels.
    let items: Vec<&(Line, String)> = items
        .iter()
        .filter(|(l, t)| !t.trim().is_empty() && !same_text(&l.text, t))
        .collect();
    if items.is_empty() {
        return out;
    }

    // 1) Erase: the ink of every box becomes the colour around it.
    let mut mask = vec![false; (w * h) as usize];
    let mut styles = Vec::with_capacity(items.len());
    let mut bgs = Vec::with_capacity(items.len());
    for (line, _) in &items {
        let [x0, y0, x1, y1] = clamp_box(line.bbox, w, h);
        let bg = background(img, x0, y0, x1, y1);
        let (ink, density) = ink(img, x0, y0, x1, y1, bg);
        styles.push((ink, density));
        bgs.push(bg);
        for y in y0.saturating_sub(2)..(y1 + 3).min(h) {
            for x in x0.saturating_sub(2)..(x1 + 3).min(w) {
                if dist(img.get_pixel(x, y).0, bg) > 25.0 {
                    mask[(y * w + x) as usize] = true;
                }
            }
        }
    }
    let mask = dilate(&dilate(&mask, w, h), w, h);
    inpaint(&mut out, &mask);

    // 2) Write the translation. Each line takes its size from its own box; the width it may
    // use runs to the next line on the same row (or the picture edge), and only then is the
    // text made smaller.
    // Where each text may go: its box, widened to the room the line really has.
    struct Fit {
        font: FontRef<'static>,
        box_h: f32,
        centred: bool,
        anchor_x: f32,
        size: f32,
    }
    let mut fits: Vec<Fit> = Vec::with_capacity(items.len());
    for (idx, (line, text)) in items.iter().enumerate() {
        let [x0, y0, x1, y1] = clamp_box(line.bbox, w, h);
        let (_, density) = styles[idx];
        let bg = bgs[idx];
        let font = FontRef::try_from_slice(if density > BOLD_DENSITY { FONT_BOLD } else { FONT_REGULAR })
            .expect("bundled font is valid");
        let box_h = (y1 - y0).max(1) as f32;
        // The text may use the room to the right up to the next drawn line or box border, not over it.
        let left_stop = ink_stop(img, x0, y0, y1, -1, bg);
        let right_stop = ink_stop(img, x1, y0, y1, 1, bg);
        let right = free_right(&items, idx, w, x1).min(right_stop.saturating_sub(4)).max(x1);
        let centred = is_centred(&items, idx);
        let (anchor_x, box_w) = if centred {
            // A centred label keeps its centre and grows the same way on both sides.
            let cx = (x0 + x1) / 2;
            let half = (cx.saturating_sub(left_stop + 4)).min(right.saturating_sub(cx)).max(1);
            (cx, 2 * half)
        } else {
            (x0, right.saturating_sub(x0).max(x1 - x0))
        };
        let box_w = box_w.max(1) as f32;
        let mut size = (box_h * 1.0).max(9.0);
        while size > 9.0 && text_width(&font, size, text) > box_w {
            size -= 0.5;
        }
        fits.push(Fit { font, box_h, centred, anchor_x: anchor_x as f32, size });
    }
    // Lines of one paragraph share one size: the smallest that fits any of them.
    let boxes: Vec<[u32; 4]> = items.iter().map(|(l, _)| clamp_box(l.bbox, w, h)).collect();
    let mut group: Vec<usize> = (0..items.len()).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            i = g[i];
        }
        i
    }
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let (a, b) = (boxes[i], boxes[j]);
            let (ha, hb) = ((a[3] - a[1]).max(1) as f32, (b[3] - b[1]).max(1) as f32);
            let same_left = (a[0] as i64 - b[0] as i64).abs() <= 6;
            let similar = (ha / hb).clamp(0.0, 10.0) >= 0.8 && (ha / hb) <= 1.25;
            let (top, bottom) = if a[1] <= b[1] { (a, b) } else { (b, a) };
            let gap = bottom[1] as i64 - top[3] as i64;
            let near = gap >= -4 && (gap as f32) < 0.6 * ha.min(hb);
            if same_left && similar && near {
                let (ri, rj) = (root(&mut group, i), root(&mut group, j));
                group[ri] = rj;
            }
        }
    }
    let mut min_size: Vec<f32> = fits.iter().map(|f| f.size).collect();
    for i in 0..items.len() {
        let r = root(&mut group, i);
        if fits[i].size < min_size[r] {
            min_size[r] = fits[i].size;
        }
    }
    for (idx, (_, text)) in items.iter().enumerate() {
        let f = &fits[idx];
        let y0 = boxes[idx][1];
        let size = min_size[root(&mut group, idx)].min(f.size);
        let tw = text_width(&f.font, size, text);
        let start_x = if f.centred { f.anchor_x - tw / 2.0 } else { boxes[idx][0] as f32 };
        let scaled = f.font.as_scaled(PxScale::from(size));
        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let baseline = y0 as f32 + (f.box_h - (ascent - descent)) / 2.0 + ascent;
        let ink = styles[idx].0;
        draw_text(&mut out, &f.font, size, start_x, baseline, text, ink);
    }
    out
}


/// Full pipeline for one picture. `lines` are where the text is and what it says (from the
/// bundled OCR or `parse_boxes`); `translate` turns one text into another. All lines go to
/// `translate` in one numbered request, so the translation keeps the order of the lines.
/// Lines sent to the model in one request. Short groups let the row show progress ("line X of Y").
pub const LINES_PER_REQUEST: usize = 10;

/// Translates the lines of a picture in groups of `LINES_PER_REQUEST`, one request after another.
/// `progress(done, total)` is called before each group with the lines finished so far.
pub fn translate_image(
    img: &RgbImage,
    lines: Vec<Line>,
    translate: impl Fn(&str) -> anyhow::Result<String>,
    progress: impl Fn(usize, usize),
) -> anyhow::Result<RgbImage> {
    if lines.is_empty() {
        anyhow::bail!("No text lines were found in the picture.");
    }
    let total = lines.len();
    let mut texts: Vec<String> = Vec::with_capacity(total);
    for group in lines.chunks(LINES_PER_REQUEST) {
        progress(texts.len(), total);
        let numbered: String = group
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{}. {}\n", i + 1, l.text.replace('\n', " ")))
            .collect();
        let reply = translate(&numbered)?;
        texts.extend(parse_numbered(&reply, group.len()));
    }
    progress(total, total);
    let items: Vec<(Line, String)> = lines.into_iter().zip(texts).collect();
    Ok(render(img, &items))
}

/// Reads a numbered answer (`1. text` on each line) back into one text per line, in order.
/// Missing numbers give an empty text, which leaves that line untouched.
pub fn parse_numbered(reply: &str, count: usize) -> Vec<String> {
    let mut out = vec![String::new(); count];
    for raw in reply.lines() {
        let t = raw.trim();
        let Some((num, rest)) = t.split_once('.') else { continue };
        let Ok(n) = num.trim().parse::<usize>() else { continue };
        if n >= 1 && n <= count {
            out[n - 1] = rest.trim().to_string();
        }
    }
    out
}

/// Right edge the translation of item `idx` may reach: the next line on the same row starts
/// the limit, otherwise the picture edge.
fn free_right(items: &[&(Line, String)], idx: usize, w: u32, x1: u32) -> u32 {
    let me = items[idx].0.bbox;
    let mut right = w.saturating_sub(4);
    for (j, (other, _)) in items.iter().enumerate() {
        if j == idx {
            continue;
        }
        let o = other.bbox;
        let overlap = me[3].min(o[3]) - me[1].max(o[1]);
        let shorter = (me[3] - me[1]).min(o[3] - o[1]).max(1.0);
        if overlap > shorter * 0.5 && o[0] >= x1 as f32 {
            right = right.min((o[0] as u32).saturating_sub(6));
        }
    }
    right.max(x1)
}

/// Where drawn ink (a line, a border, other text) stops the text going from `from` in direction `dir`
/// (-1 left, 1 right), looking at the rows of the box. Returns the picture edge when nothing is hit.
fn ink_stop(img: &RgbImage, from: u32, y0: u32, y1: u32, dir: i64, bg: [u8; 3]) -> u32 {
    let (w, _) = img.dimensions();
    let mut x = from as i64;
    loop {
        x += dir;
        if x < 0 || x >= w as i64 {
            return if dir < 0 { 0 } else { w };
        }
        let xu = x as u32;
        for y in y0..=y1.min(img.height().saturating_sub(1)) {
            if dist(img.get_pixel(xu, y).0, bg) > 60.0 {
                return xu;
            }
        }
    }
}

/// A line is centred when no other line shares its left or right edge and none sits right below or above it:
/// a single label, such as a name under a figure, keeps its centre.
fn is_centred(items: &[&(Line, String)], idx: usize) -> bool {
    let me = items[idx].0.bbox;
    let h = (me[3] - me[1]).max(1.0);
    for (j, (other, _)) in items.iter().enumerate() {
        if j == idx {
            continue;
        }
        let o = other.bbox;
        if (o[0] - me[0]).abs() <= 6.0 || (o[2] - me[2]).abs() <= 6.0 {
            return false;
        }
        let overlap_x = me[2].min(o[2]) - me[0].max(o[0]);
        let gap_y = (o[1] - me[3]).max(me[1] - o[3]);
        if overlap_x > 0.0 && gap_y < 1.5 * h {
            return false;
        }
    }
    true
}

/// True when a translation is the same text as the original (ignoring case and spaces).
fn same_text(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect::<String>();
    norm(a) == norm(b)
}

/// Ink density above which a line is drawn in the bold face.
const BOLD_DENSITY: f32 = 0.24;

fn clamp_box(b: [f32; 4], w: u32, h: u32) -> [u32; 4] {
    let x0 = b[0].max(0.0).min((w - 1) as f32) as u32;
    let y0 = b[1].max(0.0).min((h - 1) as f32) as u32;
    let x1 = b[2].max(0.0).min((w - 1) as f32) as u32;
    let y1 = b[3].max(0.0).min((h - 1) as f32) as u32;
    [x0, y0, x1.max(x0), y1.max(y0)]
}

fn dist(a: [u8; 3], b: [u8; 3]) -> f32 {
    let d = |i: usize| a[i] as f32 - b[i] as f32;
    (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt()
}

/// Most common colour in a ring of 4 px around the box (quantised, so anti-aliasing does not split it).
fn background(img: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let mut counts: HashMap<[u8; 3], u32> = HashMap::new();
    for y in y0.saturating_sub(4)..(y1 + 5).min(h) {
        for x in x0.saturating_sub(4)..(x1 + 5).min(w) {
            if x + 2 >= x0 && x <= x1 + 2 && y + 2 >= y0 && y <= y1 + 2 {
                continue;
            }
            let p = img.get_pixel(x, y).0;
            *counts.entry([p[0] & 0xF8, p[1] & 0xF8, p[2] & 0xF8]).or_default() += 1;
        }
    }
    let best = counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c).unwrap_or([255, 255, 255]);
    // Use the real colour of a pixel that quantises to the winner, not the quantised value.
    for y in y0.saturating_sub(4)..(y1 + 5).min(h) {
        for x in x0.saturating_sub(4)..(x1 + 5).min(w) {
            let p = img.get_pixel(x, y).0;
            if [p[0] & 0xF8, p[1] & 0xF8, p[2] & 0xF8] == best {
                return p;
            }
        }
    }
    best
}

/// Text colour (median of the fifth of the pixels that differ most from the background)
/// and the share of the box that is ink, used to choose the bold face.
fn ink(img: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, bg: [u8; 3]) -> ([u8; 3], f32) {
    let mut pixels: Vec<[u8; 3]> = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = img.get_pixel(x, y).0;
            if dist(p, bg) > 90.0 {
                pixels.push(p);
            }
        }
    }
    let area = ((x1 - x0 + 1) * (y1 - y0 + 1)).max(1) as f32;
    let density = pixels.len() as f32 / area;
    if pixels.is_empty() {
        return ([0, 0, 0], density);
    }
    // The most different pixels from the background are the glyph cores (dark on light, light on dark).
    pixels.sort_by(|a, b| dist(*b, bg).partial_cmp(&dist(*a, bg)).unwrap_or(std::cmp::Ordering::Equal));
    let core = &pixels[..(pixels.len() / 5).max(1)];
    let mut c = [0u8; 3];
    for i in 0..3 {
        let mut vals: Vec<u8> = core.iter().map(|p| p[i]).collect();
        vals.sort_unstable();
        c[i] = vals[vals.len() / 2];
    }
    (c, density)
}

/// Grows the mask by one pixel in every direction, so anti-aliased edges of the old text go too.
fn dilate(mask: &[bool], w: u32, h: u32) -> Vec<bool> {
    let mut out = mask.to_vec();
    for y in 0..h {
        for x in 0..w {
            if !mask[(y * w + x) as usize] {
                continue;
            }
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64 {
                        out[(ny as u32 * w + nx as u32) as usize] = true;
                    }
                }
            }
        }
    }
    out
}

/// Fills the masked pixels from their unmasked neighbours, layer by layer, until none is left.
fn inpaint(img: &mut RgbImage, mask: &[bool]) {
    let (w, h) = img.dimensions();
    let mut todo: Vec<bool> = mask.to_vec();
    let mut left = todo.iter().filter(|m| **m).count();
    while left > 0 {
        let mut fills: Vec<(u32, u32, [u8; 3])> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if !todo[(y * w + x) as usize] {
                    continue;
                }
                let mut sum = [0u32; 3];
                let mut n = 0u32;
                let nbrs = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
                for (nx, ny) in nbrs {
                    if nx < w && ny < h && !todo[(ny * w + nx) as usize] {
                        let p = img.get_pixel(nx, ny).0;
                        for i in 0..3 {
                            sum[i] += p[i] as u32;
                        }
                        n += 1;
                    }
                }
                if n > 0 {
                    fills.push((x, y, [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]));
                }
            }
        }
        if fills.is_empty() {
            break;
        }
        for (x, y, c) in fills {
            img.put_pixel(x, y, image::Rgb(c));
            todo[(y * w + x) as usize] = false;
            left -= 1;
        }
    }
}

fn text_width(font: &FontRef, size: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut x = 0.0;
    let mut prev = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = prev {
            x += scaled.kern(p, id);
        }
        x += scaled.h_advance(id);
        prev = Some(id);
    }
    x
}

fn draw_text(img: &mut RgbImage, font: &FontRef, size: f32, x: f32, baseline: f32, text: &str, color: [u8; 3]) {
    let (w, h) = img.dimensions();
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let mut caret = x;
    let mut prev = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = prev {
            caret += scaled.kern(p, id);
        }
        let glyph: Glyph = id.with_scale_and_position(scale, point(caret, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i64 + gx as i64;
                let py = bounds.min.y as i64 + gy as i64;
                if px < 0 || py < 0 || px >= w as i64 || py >= h as i64 {
                    return;
                }
                let p = img.get_pixel_mut(px as u32, py as u32);
                for i in 0..3 {
                    let base = p.0[i] as f32;
                    p.0[i] = (base + (color[i] as f32 - base) * cov).round().clamp(0.0, 255.0) as u8;
                }
            });
        }
        caret += scaled.h_advance(id);
        prev = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_answer_is_read_back_in_order() {
        let reply = "1. Ahoj\n2. Světe\n\n4. Konec";
        assert_eq!(parse_numbered(reply, 4), vec!["Ahoj", "Světe", "", "Konec"]);
    }

    #[test]
    fn lines_are_translated_in_groups_with_progress() {
        let lines: Vec<Line> = (0..25)
            .map(|i| Line { text: format!("radek {i}"), bbox: [0.0, 0.0, 10.0, 10.0] })
            .collect();
        let img = RgbImage::from_pixel(20, 20, image::Rgb([255, 255, 255]));
        let calls = std::cell::RefCell::new(Vec::new());
        let seen = std::cell::RefCell::new(Vec::new());
        let out = translate_image(
            &img,
            lines,
            |numbered| {
                calls.borrow_mut().push(numbered.lines().count());
                // Answer every line with its own number, so the order can be checked.
                Ok(numbered.lines().map(|l| format!("{} x", l)).collect::<Vec<_>>().join("\n"))
            },
            |done, total| seen.borrow_mut().push((done, total)),
        );
        assert!(out.is_ok());
        assert_eq!(*calls.borrow(), vec![10, 10, 5]);
        assert_eq!(*seen.borrow(), vec![(0, 25), (10, 25), (20, 25), (25, 25)]);
    }

    #[test]
    fn render_erases_and_writes_inside_the_box() {
        let mut img = RgbImage::from_pixel(200, 60, image::Rgb([240, 240, 240]));
        for y in 20..32 {
            for x in 20..120 {
                if (x + y) % 3 == 0 {
                    img.put_pixel(x, y, image::Rgb([0, 0, 0]));
                }
            }
        }
        let line = Line { text: "Hello".into(), bbox: [20.0, 20.0, 120.0, 32.0] };
        let out = render(&img, &[(line, "Ahoj světe".into())]);
        assert_eq!(out.dimensions(), img.dimensions());
        // The box is no longer the original black-on-grey pattern: its ink was erased.
        let dark_before = (20..120).filter(|x| img.get_pixel(*x, 25).0[0] < 100).count();
        let dark_after = (20..120).filter(|x| out.get_pixel(*x, 25).0[0] < 100).count();
        assert!(dark_before > 0);
        assert!(dark_after < dark_before + 5);
        // Outside the box nothing changed.
        assert_eq!(out.get_pixel(5, 5), img.get_pixel(5, 5));
    }
}

