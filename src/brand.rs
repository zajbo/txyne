//! Compile-time branding (name, accent colour, logo). See `branding/` and README.

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(default)]
struct Raw {
    name: String,
    tagline: String,
    accent: String,
    vendor: String,
    website: String,
}

impl Default for Raw {
    fn default() -> Self {
        Self {
            name: "Txyne".into(),
            tagline: "InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)"
                .into(),
            accent: "#7C5CFF".into(),
            vendor: String::new(),
            website: String::new(),
        }
    }
}

pub struct Brand {
    pub name: String,
    pub tagline: String,
    pub vendor: String,
    pub website: String,
    pub accent: [u8; 3],
    pub logo_rgba: Vec<u8>,
    pub logo_size: u32,
}

static TOML: &str = include_str!(concat!(env!("OUT_DIR"), "/brand.toml"));
static LOGO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logo.png"));
/// Txyne "T" – window, taskbar and tray icon for every branding.
static APP_ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app_icon.png"));

pub fn brand() -> &'static Brand {
    static B: OnceLock<Brand> = OnceLock::new();
    B.get_or_init(|| {
        let raw: Raw = toml::from_str(TOML).unwrap_or_default();
        let hex = raw.accent.trim_start_matches('#');
        let accent = u32::from_str_radix(hex, 16)
            .map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
            .unwrap_or([124, 92, 255]);
        let (logo_rgba, logo_size) = decode_png(LOGO).unwrap_or_else(|| (vec![0; 4], 1));
        Brand {
            name: raw.name,
            tagline: raw.tagline,
            vendor: raw.vendor,
            website: raw.website,
            accent,
            logo_rgba,
            logo_size,
        }
    })
}

/// Decode a PNG and make it square RGBA8.
fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let src = &buf[..info.buffer_size()];
    let mut rgba = Vec::with_capacity(w * h * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(src),
        png::ColorType::Rgb => src
            .chunks(3)
            .for_each(|p| rgba.extend_from_slice(&[p[0], p[1], p[2], 255])),
        png::ColorType::GrayscaleAlpha => src
            .chunks(2)
            .for_each(|p| rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]])),
        png::ColorType::Grayscale => src
            .iter()
            .for_each(|&g| rgba.extend_from_slice(&[g, g, g, 255])),
        _ => return None,
    }
    // pad to square
    let s = w.max(h);
    if w == h {
        return Some((rgba, s as u32));
    }
    let mut sq = vec![0u8; s * s * 4];
    let (ox, oy) = ((s - w) / 2, (s - h) / 2);
    for y in 0..h {
        let d = ((y + oy) * s + ox) * 4;
        sq[d..d + w * 4].copy_from_slice(&rgba[y * w * 4..(y + 1) * w * 4]);
    }
    Some((sq, s as u32))
}

/// Box-filter downscale of the brand logo (top bar, About) to `size` px.
pub fn logo_scaled(size: u32) -> Vec<u8> {
    let b = brand();
    scale(&b.logo_rgba, b.logo_size, size)
}

/// The Txyne "T" icon at `size` px (window, taskbar, tray).
pub fn app_icon_scaled(size: u32) -> Vec<u8> {
    static ICON: OnceLock<(Vec<u8>, u32)> = OnceLock::new();
    let (rgba, s) = ICON.get_or_init(|| decode_png(APP_ICON).unwrap_or_else(|| (vec![0; 4], 1)));
    scale(rgba, *s, size)
}

/// Box-filter downscale of a square RGBA image.
fn scale(src: &[u8], src_size: u32, size: u32) -> Vec<u8> {
    let s = src_size as usize;
    let n = size as usize;
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (x0, x1) = (x * s / n, ((x + 1) * s / n).max(x * s / n + 1).min(s));
            let (y0, y1) = (y * s / n, ((y + 1) * s / n).max(y * s / n + 1).min(s));
            let mut acc = [0u32; 4];
            let mut cnt = 0;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = (yy * s + xx) * 4;
                    let a = src[i + 3] as u32;
                    acc[0] += src[i] as u32 * a;
                    acc[1] += src[i + 1] as u32 * a;
                    acc[2] += src[i + 2] as u32 * a;
                    acc[3] += a;
                    cnt += 1;
                }
            }
            let o = (y * n + x) * 4;
            if acc[3] > 0 {
                out[o] = (acc[0] / acc[3]) as u8;
                out[o + 1] = (acc[1] / acc[3]) as u8;
                out[o + 2] = (acc[2] / acc[3]) as u8;
                out[o + 3] = (acc[3] / cnt) as u8;
            }
        }
    }
    out
}
