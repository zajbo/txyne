//! Finds the text areas of a picture with the small detector built into Txyne.
//!
//! The detector (PP-OCRv3 `det`) only gives positions. The text itself is read and translated by
//! the OCR/Vision Model. The model is compiled into the program (`assets/ocr`) and runs through the
//! ONNX Runtime that the voice feature installs. It works on axis-aligned boxes, so slanted text
//! gets a box around it.

use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;
use std::sync::{Mutex, OnceLock};

static DET: &[u8] = include_bytes!("../assets/ocr/det.onnx");

/// Longest side the detector sees; larger pictures are scaled down to this.
const DET_MAX_SIDE: u32 = 960;
/// Probability above which a pixel is text in the detector map.
const DET_THRESH: f32 = 0.3;
/// Mean probability a box must reach to be kept.
const BOX_THRESH: f32 = 0.6;
/// How much a detected text area grows (DB "unclip" ratio).
const UNCLIP: f32 = 1.6;

struct Models {
    det: Mutex<Session>,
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
        Ok(Models { det: Mutex::new(det) })
    });
    match r {
        Ok(m) => Ok(m),
        Err(e) => anyhow::bail!("{e}"),
    }
}

/// Positions of the text areas of `img` as `[x0, y0, x1, y1]`, in the picture's pixels.
/// Areas cut by the picture edge are left out: they cannot be drawn over without showing a cut.
pub fn find_boxes(img: &RgbImage) -> anyhow::Result<Vec<[u32; 4]>> {
    let m = models()?;
    let boxes = detect(m, img)?;
    let mut kept = Vec::new();
    for b in boxes {
        if b[0] <= 1 || b[1] <= 1 || b[2] + 1 >= img.width() || b[3] + 1 >= img.height() {
            log::info!("OCR: skipped a text area cut by the picture edge at {b:?}");
            continue;
        }
        kept.push(b);
    }
    kept.sort_by(|a, b| (a[1] / 10).cmp(&(b[1] / 10)).then(a[0].cmp(&b[0])));
    Ok(kept)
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



