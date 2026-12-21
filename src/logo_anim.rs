//! Animated bracket logo: `]` flies in from the left, `[` from the right, they collide,
//! bounce apart and the brand word fades in between them: `]word[`.
//! Drawn with the egui painter (vector, any size, brand accent colour). Enabled by `intro = "word"` in brand.toml.

use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

/// Length of the whole animation in seconds.
pub const DURATION: f32 = 3.1;

fn ease_in(t: f32) -> f32 { t * t * t }
fn ease_out(t: f32) -> f32 { 1.0 - (1.0 - t).powi(3) }

/// Draw the animation `height` points tall at time `t` (seconds since start). Returns the response (clickable).
pub fn show(ui: &mut egui::Ui, height: f32, word: &str, color: Color32, t: f32) -> egui::Response {
    let h = height;
    let bar = h * 0.15;
    let tick = h * 0.30;
    let font = FontId::proportional(h * 0.70);
    let text_w = ui.painter().layout_no_wrap(word.to_owned(), font.clone(), color).size().x;
    let pad = h * 0.10;
    let final_off = text_w / 2.0 + pad + bar / 2.0;
    let margin = h * 0.9;
    let total_w = (final_off + tick + bar / 2.0) * 2.0 + margin * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::click());
    let p = ui.painter().with_clip_rect(rect);
    let c = rect.center();

    let touch = bar * 0.9;
    let start = final_off + margin + tick;
    let u = (t / DURATION).clamp(0.0, 1.0);
    let off = if u < 0.32 {
        let k = ease_in(u / 0.32);
        start * (1.0 - k) + touch * k
    } else if u < 0.62 {
        let k = ease_out((u - 0.32) / 0.30);
        let o = touch + (final_off - touch) * k;
        o * (1.0 + 0.06 * (k * std::f32::consts::PI).sin())
    } else {
        final_off
    };
    // slight squash when they hit
    let sq = if (0.30..0.40).contains(&u) { 1.0 - 0.10 * ((u - 0.30) / 0.10 * std::f32::consts::PI).sin() } else { 1.0 };
    let bh = h * sq;

    // flash at impact
    let f = (1.0 - (u - 0.32).abs() / 0.05).clamp(0.0, 1.0);
    if f > 0.0 {
        let a = (90.0 * f) as u8;
        p.circle_filled(c, h * (0.2 + 0.5 * f), Color32::from_rgba_unmultiplied(255, 190, 140, a));
    }

    let draw = |cx: f32, right: bool| {
        let top = c.y - bh / 2.0;
        let bx = cx - bar / 2.0;
        p.rect_filled(Rect::from_min_size(egui::pos2(bx, top), Vec2::new(bar, bh)), 0.0, color);
        let (x0, w) = if right { (bx - tick, tick + bar) } else { (bx, bar + tick) };
        p.rect_filled(Rect::from_min_size(egui::pos2(x0, top), Vec2::new(w, bar)), 0.0, color);
        p.rect_filled(Rect::from_min_size(egui::pos2(x0, top + bh - bar), Vec2::new(w, bar)), 0.0, color);
    };
    draw(c.x - off, true);
    draw(c.x + off, false);

    let a = ((u - 0.5) / 0.2).clamp(0.0, 1.0);
    if a > 0.0 {
        let col = color.gamma_multiply(ease_out(a));
        p.text(c, Align2::CENTER_CENTER, word, font, col);
    }
    let _ = Stroke::NONE;
    resp
}
