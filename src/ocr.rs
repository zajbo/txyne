//! Finds and reads the lines of text in a picture with the small OCR model built into Txyne.
//!
//! Two ONNX models (PP-OCRv3): `det` finds the text areas, `rec` reads each area. Both are
//! compiled into the program (`assets/ocr`) and run through the ONNX Runtime that the voice
//! feature installs. The detector works on axis-aligned boxes, so slanted text gets a box
//! around it.

use crate::imgtrans::Line;
use image::{GenericImageView, RgbImage};
use ort::session::Session;
use ort::value::Tensor;
use std::sync::{Mutex, OnceLock};

static DET: &[u8] = include_bytes!("../assets/ocr/det.onnx");
static REC: &[u8] = include_bytes!("../assets/ocr/rec.onnx");
static REC_DICT: &str = include_str!("../assets/ocr/rec_dict.txt");

/// Longest side the detector sees; larger pictures are scaled down to this.
const DET_MAX_SIDE: u32 = 960;
/// Probability above which a pixel is text in the detector map.
const DET_THRESH: f32 = 0.3;
/// Mean probability a box must reach to be kept.
const BOX_THRESH: f32 = 0.6;
/// How much a detected text area grows (DB "unclip" ratio).
const UNCLIP: f32 = 1.6;
/// Lowest average confidence of a read line that is kept.
const MIN_CONF: f32 = 0.6;
/// Height every line is read at.
const REC_H: u32 = 48;

struct Models {
    det: Mutex<Session>,
    rec: Mutex<Session>,
    chars: Vec<String>,
}

static MODELS: OnceLock<Result<Models, String>> = OnceLock::new();
static NOTE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// What the OCR is doing right now, shown on the row (for example a download of ONNX Runtime).
pub fn note() -> String {
    NOTE.lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn set_note(s: &str) {
    if let Ok(mut n) = NOTE.lock() {
        *n = s.to_string();
    }
}

static CLOCK: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Starts the clock of the picture job on the row.
pub fn start_clock() {
    if let Ok(mut c) = CLOCK.lock() {
        *c = Some(std::time::Instant::now());
    }
}

/// Stops the clock and clears the note when the job ends.
pub fn stop_clock() {
    if let Ok(mut c) = CLOCK.lock() {
        *c = None;
    }
    set_note("");
}

/// Time since `start_clock`, or None when no job is running.
pub fn elapsed() -> Option<std::time::Duration> {
    CLOCK.lock().ok().and_then(|c| c.map(|t| t.elapsed()))
}

/// `m:ss` for the row, for example `3:25`.
pub fn clock_text(d: std::time::Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

fn models() -> anyhow::Result<&'static Models> {
    if MODELS.get().is_none() && !crate::voice::ort_present() {
        // A new user has no ONNX Runtime yet: fetch it first, with progress, instead of hanging on a missing library.
        let p = crate::download::Progress::new("Downloading ONNX Runtime…");
        set_note("Downloading ONNX Runtime…");
        let watch = p.clone();
        let poller = std::thread::spawn(move || {
            use std::sync::atomic::Ordering;
            while !watch.finished.load(Ordering::Relaxed) {
                let (done, total) = (watch.done.load(Ordering::Relaxed), watch.total.load(Ordering::Relaxed));
                if total > 0 {
                    set_note(&format!("Downloading ONNX Runtime… {}%", done * 100 / total));
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        });
        let r = crate::voice::ensure_ort(&p);
        p.finished.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = poller.join();
        set_note("");
        r.map_err(|e| anyhow::anyhow!("The built-in OCR needs ONNX Runtime, and it is missing. {e:#}"))?;
    }
    let r = MODELS.get_or_init(|| {
        crate::voice::init_ort().map_err(|e| e.to_string())?;
        let det = Session::builder()
            .and_then(|mut b| b.commit_from_memory(DET))
            .map_err(|e| format!("OCR detector: {e}"))?;
        let rec = Session::builder()
            .and_then(|mut b| b.commit_from_memory(REC))
            .map_err(|e| format!("OCR reader: {e}"))?;
        // Index 0 of the output is the CTC blank; the dictionary follows; the last index is a space.
        let mut chars = vec![String::new()];
        chars.extend(REC_DICT.lines().map(str::to_string));
        chars.push(" ".into());
        Ok(Models { det: Mutex::new(det), rec: Mutex::new(rec), chars })
    });
    match r {
        Ok(m) => Ok(m),
        Err(e) => anyhow::bail!("{e}"),
    }
}

/// Positions of the text areas of `img` as `[x0, y0, x1, y1]`, from the detector only (no reading).
/// Areas cut by the picture edge are left out.
pub fn find_boxes(img: &RgbImage) -> anyhow::Result<Vec<[u32; 4]>> {
    let m = models()?;
    let boxes = detect(m, img)?;
    let mut kept: Vec<[u32; 4]> = boxes
        .into_iter()
        .filter(|b| !(b[0] <= 1 || b[1] <= 1 || b[2] + 1 >= img.width() || b[3] + 1 >= img.height()))
        .collect();
    kept.sort_by(|a, b| (a[1] / 10).cmp(&(b[1] / 10)).then(a[0].cmp(&b[0])));
    Ok(kept)
}

/// Finds the lines of text in `img` and reads them, in reading order (top to bottom, left to right).
pub fn read_lines(img: &RgbImage) -> anyhow::Result<Vec<Line>> {
    let m = models()?;
    let boxes = detect(m, img)?;
    log::info!("OCR: {} text areas found", boxes.len());
    let mut lines = Vec::new();
    for b in boxes {
        // A line touching the picture edge is cut off: it is left as it is.
        if b[0] <= 1 || b[1] <= 1 || b[2] + 1 >= img.width() || b[3] + 1 >= img.height() {
            log::info!("OCR: skipped a line cut by the picture edge at {b:?}");
            continue;
        }
        let crop = img.view(b[0], b[1], b[2] - b[0], b[3] - b[1]).to_image();
        let (text, conf) = recognise(m, &crop)?;
        let text = text.trim().to_string();
        // Icons and graphics come out as a stray character or with low confidence: keep real text only.
        let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
        if conf < MIN_CONF || letters < 2 {
            log::info!("OCR: skipped {text:?} (confidence {conf:.2})");
            continue;
        }
        if !text.is_empty() {
            lines.push(Line { text, bbox: [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32] });
        }
    }
    lines.sort_by(|a, b| {
        let ay = a.bbox[1] as i64 / 10;
        let by = b.bbox[1] as i64 / 10;
        ay.cmp(&by).then(a.bbox[0].partial_cmp(&b.bbox[0]).unwrap_or(std::cmp::Ordering::Equal))
    });
    Ok(lines)
}

/// Text areas as `[x0, y0, x1, y1]` in the picture's pixels.
fn detect(m: &Models, img: &RgbImage) -> anyhow::Result<Vec<[u32; 4]>> {
    let (w, h) = img.dimensions();
    let scale = (DET_MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
    let rw = (((w as f32 * scale) / 32.0).round().max(1.0) as u32) * 32;
    let rh = (((h as f32 * scale) / 32.0).round().max(1.0) as u32) * 32;
    let resized = image::imageops::resize(img, rw, rh, image::imageops::FilterType::Triangle);
    let mean = [0.485f32, 0.456, 0.406];
    let std = [0.229f32, 0.224, 0.225];
    let mut data = vec![0f32; (3 * rw * rh) as usize];
    for y in 0..rh {
        for x in 0..rw {
            let p = resized.get_pixel(x, y).0;
            for c in 0..3usize {
                data[c * (rh * rw) as usize + (y * rw + x) as usize] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
            }
        }
    }
    let input = Tensor::from_array(([1usize, 3, rh as usize, rw as usize], data))?;
    let mut det = m.det.lock().map_err(|_| anyhow::anyhow!("OCR detector busy"))?;
    let out = det.run(ort::inputs![input])?;
    let (_, prob) = out[0].try_extract_tensor::<f32>()?;
    if prob.len() < (rw * rh) as usize {
        anyhow::bail!("OCR detector returned {} values for a {rw}x{rh} map", prob.len());
    }
    let prob = &prob[..(rw * rh) as usize];
    let fx = w as f32 / rw as f32;
    let fy = h as f32 / rh as f32;
    let mut boxes = Vec::new();
    for comp in components(prob, rw as usize, rh as usize) {
        if comp.area < 9 || comp.score < BOX_THRESH {
            continue;
        }
        // Unclip: grow the box by distance = area * ratio / perimeter, as DB does.
        let bw = (comp.x1 - comp.x0 + 1) as f32;
        let bh = (comp.y1 - comp.y0 + 1) as f32;
        let d = (comp.area as f32 * UNCLIP / (2.0 * (bw + bh))).round();
        let x0 = ((comp.x0 as f32 - d) * fx).max(0.0) as u32;
        let y0 = ((comp.y0 as f32 - d) * fy).max(0.0) as u32;
        let x1 = (((comp.x1 as f32 + 1.0 + d) * fx) as u32).min(w);
        let y1 = (((comp.y1 as f32 + 1.0 + d) * fy) as u32).min(h);
        if x1 > x0 + 2 && y1 > y0 + 2 {
            boxes.push([x0, y0, x1, y1]);
        }
    }
    Ok(boxes)
}

struct Component {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    area: usize,
    score: f32,
}

/// Connected pixels above the threshold, each as its bounding box with the mean probability.
fn components(prob: &[f32], w: usize, h: usize) -> Vec<Component> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] <= DET_THRESH {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let (mut area, mut sum) = (0usize, 0f32);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            area += 1;
            sum += prob[i];
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            let mut push = |nx: usize, ny: usize| {
                let j = ny * w + nx;
                if !seen[j] && prob[j] > DET_THRESH {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(x - 1, y);
            }
            if x + 1 < w {
                push(x + 1, y);
            }
            if y > 0 {
                push(x, y - 1);
            }
            if y + 1 < h {
                push(x, y + 1);
            }
        }
        out.push(Component { x0, y0, x1, y1, area, score: sum / area as f32 });
    }
    out
}

/// Reads one cropped line: resized to a fixed height, then CTC greedy decoding.
/// Returns the text and the average confidence of its characters.
fn recognise(m: &Models, crop: &RgbImage) -> anyhow::Result<(String, f32)> {
    let (cw, ch) = crop.dimensions();
    if cw == 0 || ch == 0 {
        return Ok((String::new(), 0.0));
    }
    let w = ((cw as f32 * REC_H as f32 / ch as f32).round().max(8.0) as u32).min(960);
    let resized = image::imageops::resize(crop, w, REC_H, image::imageops::FilterType::Triangle);
    let mut data = vec![0f32; (3 * REC_H * w) as usize];
    for y in 0..REC_H {
        for x in 0..w {
            let p = resized.get_pixel(x, y).0;
            for c in 0..3usize {
                data[c * (REC_H * w) as usize + (y * w + x) as usize] = (p[c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
    }
    let input = Tensor::from_array(([1usize, 3, REC_H as usize, w as usize], data))?;
    let mut rec = m.rec.lock().map_err(|_| anyhow::anyhow!("OCR reader busy"))?;
    let out = rec.run(ort::inputs![input])?;
    let (shape, probs) = out[0].try_extract_tensor::<f32>()?;
    if shape.len() != 3 || shape[1] <= 0 || shape[2] <= 0 {
        anyhow::bail!("OCR reader returned an unexpected shape {shape:?}");
    }
    let steps = shape[1] as usize;
    let classes = shape[2] as usize;
    if probs.len() < steps * classes {
        anyhow::bail!("OCR reader returned {} values for {steps}x{classes}", probs.len());
    }
    let mut text = String::new();
    let mut prev = 0usize;
    let (mut conf_sum, mut conf_n) = (0f32, 0u32);
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let (best, best_p) = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, p)| (i, *p))
            .unwrap_or((0, 0.0));
        if best != prev && best != 0 {
            if let Some(c) = m.chars.get(best) {
                text.push_str(c);
                conf_sum += best_p;
                conf_n += 1;
            }
        }
        prev = best;
    }
    let conf = if conf_n == 0 { 0.0 } else { conf_sum / conf_n as f32 };
    Ok((text, conf))
}


