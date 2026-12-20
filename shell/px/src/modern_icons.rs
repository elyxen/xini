// Modern anti-aliased vector UI icons (Lucide/Material style) rendered via analytical SDF.
// Zero external dependencies; each (name, cell) glyph is rasterized once and cached in TLS.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;

thread_local! {
    static CACHE: RefCell<HashMap<(String, i32), Option<Vec<u8>>>> = RefCell::new(HashMap::new());
}

/// Return cached alpha coverage (size × size, where size = 7 * cell) for a modern vector icon.
/// Returns `None` if `name` has no dedicated vector glyph (caller falls back to smooth bitmap).
pub fn with_glyph<F: FnOnce(&[u8])>(name: &str, cell: i32, f: F) -> bool {
    let cell = cell.max(1);
    CACHE.with(|m| {
        let mut map = m.borrow_mut();
        let entry = map
            .entry((name.to_string(), cell))
            .or_insert_with(|| render(name, 7 * cell));
        if let Some(buf) = entry.as_deref() {
            f(buf);
            true
        } else {
            false
        }
    })
}

struct Sdf {
    size: i32,
    buf: Vec<u8>,
}

impl Sdf {
    fn new(size: i32) -> Self {
        Self {
            size,
            buf: vec![0u8; (size * size) as usize],
        }
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, cov: f32) {
        if x < 0 || y < 0 || x >= self.size || y >= self.size || cov <= 0.002 {
            return;
        }
        let idx = (y * self.size + x) as usize;
        let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a > self.buf[idx] {
            self.buf[idx] = a;
        }
    }

    fn paint<F: Fn(f32, f32) -> f32>(&mut self, dist_fn: F) {
        let s = self.size as f32;
        let aa = 1.05 / s;
        for y in 0..self.size {
            let py = (y as f32 + 0.5) / s;
            for x in 0..self.size {
                let px = (x as f32 + 0.5) / s;
                let d = dist_fn(px, py);
                if d < aa {
                    let cov = (0.5 - d / aa).clamp(0.0, 1.0);
                    self.blend(x, y, cov);
                }
            }
        }
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, r: f32) {
        let vx = x2 - x1;
        let vy = y2 - y1;
        let l2 = vx * vx + vy * vy;
        self.paint(|px, py| {
            let t = if l2 > 1e-6 {
                (((px - x1) * vx + (py - y1) * vy) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (px - (x1 + vx * t)).hypot(py - (y1 + vy * t)) - r
        });
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32) {
        self.paint(|px, py| (px - cx).hypot(py - cy) - r);
    }

    fn ring(&mut self, cx: f32, cy: f32, rad: f32, hw: f32) {
        self.paint(|px, py| ((px - cx).hypot(py - cy) - rad).abs() - hw);
    }

    /// Circular arc centered at (cx, cy), radius `rad`, stroke half-width `hw`,
    /// spanning `a0..=a1` in radians (0 = +X right, -PI/2 = up, +PI/2 = down).
    fn arc(&mut self, cx: f32, cy: f32, rad: f32, hw: f32, a0: f32, a1: f32) {
        let mid = 0.5 * (a0 + a1);
        let half = 0.5 * (a1 - a0).abs();
        let ex0 = cx + rad * a0.cos();
        let ey0 = cy + rad * a0.sin();
        let ex1 = cx + rad * a1.cos();
        let ey1 = cy + rad * a1.sin();
        self.paint(|px, py| {
            let dx = px - cx;
            let dy = py - cy;
            let ang = dy.atan2(dx);
            let mut diff = ang - mid;
            while diff > PI {
                diff -= 2.0 * PI;
            }
            while diff < -PI {
                diff += 2.0 * PI;
            }
            let d = if diff.abs() <= half {
                (dx.hypot(dy) - rad).abs()
            } else {
                (px - ex0).hypot(py - ey0).min((px - ex1).hypot(py - ey1))
            };
            d - hw
        });
    }

    fn rrect(&mut self, cx: f32, cy: f32, hx: f32, hy: f32, rad: f32) {
        self.paint(|px, py| sd_rrect(px - cx, py - cy, hx, hy, rad));
    }

    fn rrect_stroke(&mut self, cx: f32, cy: f32, hx: f32, hy: f32, rad: f32, hw: f32) {
        self.paint(|px, py| sd_rrect(px - cx, py - cy, hx, hy, rad).abs() - hw);
    }

    fn tri(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), rad: f32) {
        self.paint(|px, py| sd_tri((px, py), a, b, c) - rad);
    }
}

#[inline]
fn sd_rrect(px: f32, py: f32, hx: f32, hy: f32, rad: f32) -> f32 {
    let qx = px.abs() - (hx - rad).max(0.0);
    let qy = py.abs() - (hy - rad).max(0.0);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

#[inline]
fn sd_tri(p: (f32, f32), p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) -> f32 {
    let e0 = (p1.0 - p0.0, p1.1 - p0.1);
    let e1 = (p2.0 - p1.0, p2.1 - p1.1);
    let e2 = (p0.0 - p2.0, p0.1 - p2.1);
    let v0 = (p.0 - p0.0, p.1 - p0.1);
    let v1 = (p.0 - p1.0, p.1 - p1.1);
    let v2 = (p.0 - p2.0, p.1 - p2.1);
    let dot = |a: (f32, f32), b: (f32, f32)| a.0 * b.0 + a.1 * b.1;
    let pq0 = (v0.0 - e0.0 * (dot(v0, e0) / dot(e0, e0)).clamp(0.0, 1.0), v0.1 - e0.1 * (dot(v0, e0) / dot(e0, e0)).clamp(0.0, 1.0));
    let pq1 = (v1.0 - e1.0 * (dot(v1, e1) / dot(e1, e1)).clamp(0.0, 1.0), v1.1 - e1.1 * (dot(v1, e1) / dot(e1, e1)).clamp(0.0, 1.0));
    let pq2 = (v2.0 - e2.0 * (dot(v2, e2) / dot(e2, e2)).clamp(0.0, 1.0), v2.1 - e2.1 * (dot(v2, e2) / dot(e2, e2)).clamp(0.0, 1.0));
    let s = (e0.0 * e2.1 - e0.1 * e2.0).signum();
    let d0 = (dot(pq0, pq0), s * (v0.0 * e0.1 - v0.1 * e0.0));
    let d1 = (dot(pq1, pq1), s * (v1.0 * e1.1 - v1.1 * e1.0));
    let d2 = (dot(pq2, pq2), s * (v2.0 * e2.1 - v2.1 * e2.0));
    let d = (d0.0.min(d1.0).min(d2.0), d0.1.min(d1.1).min(d2.1));
    -d.0.sqrt() * d.1.signum()
}

fn render(name: &str, size: i32) -> Option<Vec<u8>> {
    let mut g = Sdf::new(size);
    // Crisp stroke half-width (~1.55px at 14px bar icon size)
    let sw = (0.056f32).max(0.75 / size as f32);

    match name {
        // ── Network & Connectivity ──────────────────────────────────────────
        "wifi" => {
            g.arc(0.50, 0.80, 0.60, sw, -2.32, -0.82);
            g.arc(0.50, 0.80, 0.38, sw, -2.32, -0.82);
            g.arc(0.50, 0.80, 0.19, sw, -2.28, -0.86);
            g.disc(0.50, 0.80, 0.085);
        }
        "lan" | "net" => {
            g.rrect_stroke(0.50, 0.22, 0.16, 0.12, 0.04, sw * 0.9);
            g.rrect_stroke(0.24, 0.78, 0.15, 0.12, 0.04, sw * 0.9);
            g.rrect_stroke(0.76, 0.78, 0.15, 0.12, 0.04, sw * 0.9);
            g.line(0.50, 0.34, 0.50, 0.52, sw * 0.85);
            g.line(0.24, 0.52, 0.76, 0.52, sw * 0.85);
            g.line(0.24, 0.52, 0.24, 0.66, sw * 0.85);
            g.line(0.76, 0.52, 0.76, 0.66, sw * 0.85);
        }
        "bt" => {
            g.line(0.50, 0.12, 0.50, 0.88, sw);
            g.line(0.50, 0.12, 0.75, 0.32, sw);
            g.line(0.75, 0.32, 0.28, 0.68, sw);
            g.line(0.28, 0.32, 0.75, 0.68, sw);
            g.line(0.75, 0.68, 0.50, 0.88, sw);
        }

        // ── Audio & Media ───────────────────────────────────────────────────
        "speaker" => {
            g.rrect(0.20, 0.50, 0.11, 0.15, 0.04);
            g.tri((0.24, 0.38), (0.50, 0.18), (0.50, 0.82), 0.02);
            g.tri((0.24, 0.38), (0.24, 0.62), (0.50, 0.82), 0.02);
            g.arc(0.52, 0.50, 0.21, sw * 0.95, -0.78, 0.78);
            g.arc(0.52, 0.50, 0.36, sw * 0.95, -0.82, 0.82);
        }
        "mute" => {
            g.rrect(0.18, 0.50, 0.10, 0.14, 0.04);
            g.tri((0.22, 0.38), (0.46, 0.19), (0.46, 0.81), 0.02);
            g.tri((0.22, 0.38), (0.22, 0.62), (0.46, 0.81), 0.02);
            g.line(0.60, 0.36, 0.88, 0.64, sw);
            g.line(0.88, 0.36, 0.60, 0.64, sw);
        }
        "mic" => {
            g.rrect(0.50, 0.34, 0.13, 0.22, 0.12);
            g.arc(0.50, 0.44, 0.26, sw, 0.08, PI - 0.08);
            g.line(0.50, 0.70, 0.50, 0.86, sw);
            g.line(0.34, 0.86, 0.66, 0.86, sw);
        }
        "play" => {
            g.tri((0.26, 0.16), (0.84, 0.50), (0.26, 0.84), 0.04);
        }
        "pause" => {
            g.rrect(0.32, 0.50, 0.11, 0.32, 0.04);
            g.rrect(0.68, 0.50, 0.11, 0.32, 0.04);
        }
        "next" => {
            g.tri((0.18, 0.20), (0.64, 0.50), (0.18, 0.80), 0.03);
            g.rrect(0.76, 0.50, 0.07, 0.30, 0.03);
        }
        "prev" => {
            g.rrect(0.24, 0.50, 0.07, 0.30, 0.03);
            g.tri((0.82, 0.20), (0.36, 0.50), (0.82, 0.80), 0.03);
        }
        "music" => {
            g.line(0.38, 0.72, 0.38, 0.24, sw);
            g.line(0.78, 0.64, 0.78, 0.18, sw);
            g.line(0.38, 0.24, 0.78, 0.18, sw * 1.15);
            g.disc(0.30, 0.75, 0.12);
            g.disc(0.70, 0.67, 0.12);
        }

        // ── Power, System & Controls ────────────────────────────────────────
        "power" => {
            g.arc(0.50, 0.54, 0.33, sw * 1.05, -0.85, PI + 0.85);
            g.line(0.50, 0.14, 0.50, 0.48, sw * 1.05);
        }
        "reboot" => {
            g.arc(0.50, 0.52, 0.32, sw, -0.55, PI * 1.38);
            g.line(0.76, 0.20, 0.78, 0.38, sw);
            g.line(0.60, 0.36, 0.78, 0.38, sw);
        }
        "lock" => {
            g.rrect_stroke(0.50, 0.66, 0.30, 0.22, 0.07, sw);
            g.arc(0.50, 0.42, 0.18, sw, PI, 2.0 * PI);
            g.line(0.32, 0.42, 0.32, 0.46, sw);
            g.line(0.68, 0.42, 0.68, 0.46, sw);
            g.disc(0.50, 0.66, 0.065);
        }
        "exit" => {
            g.line(0.46, 0.16, 0.18, 0.16, sw);
            g.line(0.18, 0.16, 0.18, 0.84, sw);
            g.line(0.18, 0.84, 0.46, 0.84, sw);
            g.line(0.40, 0.50, 0.84, 0.50, sw);
            g.line(0.66, 0.32, 0.84, 0.50, sw);
            g.line(0.66, 0.68, 0.84, 0.50, sw);
        }
        "gear" => {
            g.ring(0.50, 0.50, 0.25, sw * 1.05);
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                g.line(
                    0.50 + 0.30 * a.cos(),
                    0.50 + 0.30 * a.sin(),
                    0.50 + 0.41 * a.cos(),
                    0.50 + 0.41 * a.sin(),
                    sw * 1.0,
                );
            }
        }
        "bell" | "bellx" => {
            g.arc(0.50, 0.44, 0.24, sw, PI, 2.0 * PI);
            g.line(0.26, 0.44, 0.22, 0.68, sw);
            g.line(0.74, 0.44, 0.78, 0.68, sw);
            g.line(0.16, 0.70, 0.84, 0.70, sw);
            g.disc(0.50, 0.83, 0.075);
            if name == "bellx" {
                g.line(0.16, 0.16, 0.84, 0.84, sw * 1.05);
            }
        }
        "bolt" => {
            g.tri((0.58, 0.10), (0.24, 0.54), (0.52, 0.54), 0.02);
            g.tri((0.42, 0.90), (0.76, 0.46), (0.48, 0.46), 0.02);
        }
        "leaf" => {
            g.arc(0.54, 0.48, 0.34, sw, -1.8, 0.9);
            g.arc(0.46, 0.52, 0.34, sw, 1.3, 4.0);
            g.line(0.20, 0.82, 0.74, 0.26, sw * 0.9);
        }
        "gauge" => {
            g.arc(0.50, 0.64, 0.36, sw, PI * 1.05, PI * 1.95);
            g.line(0.50, 0.64, 0.72, 0.40, sw);
            g.disc(0.50, 0.64, 0.08);
        }

        // ── Weather & Time ──────────────────────────────────────────────────
        "moon" => {
            g.paint(|px, py| {
                let d1 = (px - 0.52).hypot(py - 0.50) - 0.34;
                let d2 = (px - 0.66).hypot(py - 0.38) - 0.28;
                d1.max(-d2)
            });
        }
        "sun" => {
            g.disc(0.50, 0.50, 0.20);
            for i in 0..8 {
                let a = i as f32 * PI * 0.25;
                g.line(
                    0.50 + 0.30 * a.cos(),
                    0.50 + 0.30 * a.sin(),
                    0.50 + 0.42 * a.cos(),
                    0.50 + 0.42 * a.sin(),
                    sw * 0.9,
                );
            }
        }
        "cloud" | "cloudsun" | "rain" | "snow" | "storm" | "fog" => {
            let cy = if matches!(name, "rain" | "snow" | "storm") { 0.42 } else { 0.56 };
            if name == "cloudsun" {
                g.disc(0.30, 0.34, 0.16);
            }
            if name == "fog" {
                g.line(0.16, 0.30, 0.84, 0.30, sw);
                g.line(0.24, 0.52, 0.76, 0.52, sw);
                g.line(0.16, 0.74, 0.84, 0.74, sw);
            } else {
                g.disc(0.36, cy, 0.18);
                g.disc(0.54, cy - 0.07, 0.20);
                g.disc(0.70, cy + 0.02, 0.15);
                g.rrect(0.52, cy + 0.07, 0.26, 0.11, 0.09);
            }
            match name {
                "rain" => {
                    g.line(0.34, 0.68, 0.28, 0.86, sw * 0.85);
                    g.line(0.54, 0.68, 0.48, 0.86, sw * 0.85);
                    g.line(0.72, 0.68, 0.66, 0.86, sw * 0.85);
                }
                "snow" => {
                    g.disc(0.32, 0.78, 0.06);
                    g.disc(0.52, 0.84, 0.06);
                    g.disc(0.72, 0.78, 0.06);
                }
                "storm" => {
                    g.line(0.54, 0.62, 0.42, 0.78, sw * 0.9);
                    g.line(0.42, 0.78, 0.58, 0.78, sw * 0.9);
                    g.line(0.58, 0.78, 0.46, 0.92, sw * 0.9);
                }
                _ => {}
            }
        }
        "clock" => {
            g.ring(0.50, 0.50, 0.36, sw);
            g.line(0.50, 0.50, 0.50, 0.28, sw);
            g.line(0.50, 0.50, 0.68, 0.56, sw);
        }
        "cal" => {
            g.rrect_stroke(0.50, 0.56, 0.34, 0.28, 0.08, sw);
            g.line(0.18, 0.42, 0.82, 0.42, sw * 0.9);
            g.line(0.34, 0.18, 0.34, 0.32, sw);
            g.line(0.66, 0.18, 0.66, 0.32, sw);
        }

        // ── Files, Actions & Navigation ─────────────────────────────────────
        "trash" => {
            g.line(0.18, 0.26, 0.82, 0.26, sw);
            g.line(0.38, 0.16, 0.62, 0.16, sw);
            g.rrect_stroke(0.50, 0.58, 0.24, 0.28, 0.06, sw);
            g.line(0.42, 0.42, 0.42, 0.72, sw * 0.8);
            g.line(0.58, 0.42, 0.58, 0.72, sw * 0.8);
        }
        "folder" => {
            g.rrect_stroke(0.50, 0.58, 0.36, 0.25, 0.07, sw);
            g.line(0.14, 0.36, 0.14, 0.24, sw);
            g.line(0.14, 0.24, 0.42, 0.24, sw);
            g.line(0.42, 0.24, 0.50, 0.33, sw);
        }
        "search" => {
            g.ring(0.43, 0.43, 0.26, sw);
            g.line(0.62, 0.62, 0.84, 0.84, sw * 1.15);
        }
        "close" => {
            g.line(0.22, 0.22, 0.78, 0.78, sw * 1.1);
            g.line(0.78, 0.22, 0.22, 0.78, sw * 1.1);
        }
        "check" => {
            g.line(0.18, 0.52, 0.40, 0.74, sw * 1.15);
            g.line(0.40, 0.74, 0.82, 0.26, sw * 1.15);
        }
        "plus" => {
            g.line(0.50, 0.18, 0.50, 0.82, sw * 1.1);
            g.line(0.18, 0.50, 0.82, 0.50, sw * 1.1);
        }
        "up" => {
            g.line(0.22, 0.62, 0.50, 0.34, sw * 1.1);
            g.line(0.50, 0.34, 0.78, 0.62, sw * 1.1);
        }
        "down" => {
            g.line(0.22, 0.38, 0.50, 0.66, sw * 1.1);
            g.line(0.50, 0.66, 0.78, 0.38, sw * 1.1);
        }
        "left" => {
            g.line(0.62, 0.22, 0.34, 0.50, sw * 1.1);
            g.line(0.34, 0.50, 0.62, 0.78, sw * 1.1);
        }
        "right" => {
            g.line(0.38, 0.22, 0.66, 0.50, sw * 1.1);
            g.line(0.66, 0.50, 0.38, 0.78, sw * 1.1);
        }
        "min" => {
            g.line(0.20, 0.78, 0.80, 0.78, sw * 1.15);
        }
        "max" | "window" => {
            g.rrect_stroke(0.50, 0.50, 0.34, 0.32, 0.08, sw);
            g.line(0.18, 0.32, 0.82, 0.32, sw * 0.9);
        }
        "restore" => {
            g.rrect_stroke(0.42, 0.58, 0.24, 0.22, 0.06, sw);
            g.line(0.34, 0.22, 0.78, 0.22, sw);
            g.line(0.78, 0.22, 0.78, 0.62, sw);
        }
        "tile" => {
            g.rrect_stroke(0.28, 0.50, 0.14, 0.32, 0.06, sw * 0.95);
            g.rrect_stroke(0.72, 0.50, 0.14, 0.32, 0.06, sw * 0.95);
        }
        "float" => {
            g.rrect_stroke(0.38, 0.40, 0.24, 0.20, 0.06, sw * 0.95);
            g.rrect_stroke(0.62, 0.62, 0.24, 0.20, 0.06, sw * 0.95);
        }
        "grid" => {
            g.rrect(0.24, 0.24, 0.21, 0.21, 0.07);
            g.rrect(0.76, 0.24, 0.21, 0.21, 0.07);
            g.rrect(0.24, 0.76, 0.21, 0.21, 0.07);
            g.rrect(0.76, 0.76, 0.21, 0.21, 0.07);
        }
        "launcher_tl" => {
            g.rrect(0.24, 0.24, 0.21, 0.21, 0.07);
        }
        "launcher_rest" => {
            g.rrect(0.76, 0.24, 0.21, 0.21, 0.07);
            g.rrect(0.24, 0.76, 0.21, 0.21, 0.07);
            g.rrect(0.76, 0.76, 0.21, 0.21, 0.07);
        }
        "menu" => {
            g.line(0.18, 0.26, 0.82, 0.26, sw * 1.05);
            g.line(0.18, 0.50, 0.82, 0.50, sw * 1.05);
            g.line(0.18, 0.74, 0.82, 0.74, sw * 1.05);
        }
        "dots" => {
            g.disc(0.22, 0.50, 0.085);
            g.disc(0.50, 0.50, 0.085);
            g.disc(0.78, 0.50, 0.085);
        }
        "camera" => {
            g.rrect_stroke(0.50, 0.56, 0.36, 0.24, 0.08, sw);
            g.line(0.34, 0.30, 0.40, 0.22, sw);
            g.line(0.40, 0.22, 0.60, 0.22, sw);
            g.line(0.60, 0.22, 0.66, 0.30, sw);
            g.ring(0.50, 0.56, 0.13, sw * 0.9);
        }
        "screen" => {
            g.rrect_stroke(0.50, 0.44, 0.36, 0.24, 0.07, sw);
            g.line(0.50, 0.68, 0.50, 0.82, sw);
            g.line(0.32, 0.82, 0.68, 0.82, sw);
        }
        "eye" => {
            g.arc(0.50, 0.78, 0.44, sw, -2.25, -0.89);
            g.arc(0.50, 0.22, 0.44, sw, 0.89, 2.25);
            g.disc(0.50, 0.50, 0.11);
        }
        "term" => {
            g.line(0.18, 0.28, 0.42, 0.50, sw * 1.05);
            g.line(0.42, 0.50, 0.18, 0.72, sw * 1.05);
            g.line(0.50, 0.74, 0.82, 0.74, sw * 1.05);
        }
        "user" => {
            g.disc(0.50, 0.30, 0.15);
            g.arc(0.50, 0.86, 0.32, sw * 1.1, PI * 1.10, PI * 1.90);
        }
        "about" => {
            g.ring(0.50, 0.50, 0.36, sw);
            g.disc(0.50, 0.32, 0.055);
            g.line(0.50, 0.46, 0.50, 0.70, sw);
        }
        "pin" => {
            g.line(0.34, 0.22, 0.66, 0.22, sw);
            g.line(0.40, 0.22, 0.36, 0.52, sw);
            g.line(0.60, 0.22, 0.64, 0.52, sw);
            g.line(0.26, 0.52, 0.74, 0.52, sw);
            g.line(0.50, 0.52, 0.50, 0.84, sw);
        }
        "copy" => {
            g.rrect_stroke(0.58, 0.58, 0.24, 0.26, 0.06, sw);
            g.line(0.22, 0.62, 0.22, 0.20, sw);
            g.line(0.22, 0.20, 0.62, 0.20, sw);
        }
        "coffee" => {
            g.line(0.18, 0.36, 0.66, 0.36, sw * 0.95);
            g.line(0.18, 0.36, 0.20, 0.72, sw * 0.95);
            g.line(0.66, 0.36, 0.64, 0.72, sw * 0.95);
            g.arc(0.42, 0.66, 0.22, sw * 0.95, 0.22, PI - 0.22);
            g.arc(0.67, 0.54, 0.14, sw * 0.90, -PI * 0.48, PI * 0.48);
            g.line(0.16, 0.90, 0.68, 0.90, sw * 0.90);
            g.line(0.32, 0.24, 0.35, 0.12, sw * 0.75);
            g.line(0.50, 0.24, 0.53, 0.12, sw * 0.75);
        }
        "gamepad" => {
            g.rrect_stroke(0.50, 0.52, 0.39, 0.25, 0.20, sw * 0.95);
            g.line(0.24, 0.52, 0.40, 0.52, sw * 0.75);
            g.line(0.32, 0.44, 0.32, 0.60, sw * 0.75);
            g.disc(0.64, 0.46, sw * 0.95);
            g.disc(0.73, 0.57, sw * 0.95);
        }
        _ => return None,
    }
    Some(g.buf)
}
