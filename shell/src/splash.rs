// Instant-map, background-decoded calligraphic XINI splash screen for yami-shell (Niri).
// Commits a solid #09090d fullscreen overlay in <5ms so Wayland maps SKind::Splash and hides
// the hardware cursor immediately, decodes ~/.config/yami/splash/frame*.png in parallel off the
// UI thread, plays the smooth X -> XI -> XIN -> XINI brush reveal, fades onto the live desktop,
// and frees all frame memory + destroys its surface (0% idle CPU/RAM).

use crate::app::{App, SKind, State};
use crate::font::{self, PX};
use crate::gfx::{C, R};
use crate::theme::CLEAR;
use crate::ui::Ui;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

#[derive(Clone, Copy)]
struct SplashState {
    boot_triggered: bool,
    started: Option<Instant>,
    anim_started: Option<Instant>,
    done: bool,
}

impl SplashState {
    const fn new() -> Self {
        Self {
            boot_triggered: false,
            started: None,
            anim_started: None,
            done: false,
        }
    }
}

struct SpriteCache {
    w: i32,
    h: i32,
    /// Pre-scaled RGB frames (3 bytes/px: R, G, B) matching exact output `(w, h)`.
    frames: Vec<Vec<u8>>,
}

enum SpriteState {
    Idle,
    Loading {
        w: i32,
        h: i32,
        rx: Receiver<Vec<Vec<u8>>>,
    },
    Ready(SpriteCache),
}

enum PollStatus {
    Loading,
    ReadySprites,
    FallbackVector,
}

thread_local! {
    static SPLASH: Cell<SplashState> = const { Cell::new(SplashState::new()) };
    static SPRITES: RefCell<SpriteState> = const { RefCell::new(SpriteState::Idle) };
}

pub fn take_done() -> bool {
    SPLASH.with(|c| {
        let mut s = c.get();
        let d = s.done;
        s.done = false;
        c.set(s);
        if d {
            SPRITES.with(|sp| *sp.borrow_mut() = SpriteState::Idle);
        }
        d
    })
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[inline]
fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

fn splash_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join(".config")
        });
    base.join("yami").join("splash")
}

fn list_frame_paths() -> Vec<PathBuf> {
    let dir = splash_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
        })
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    paths
}

fn load_frames_scaled(w: i32, h: i32) -> Vec<Vec<u8>> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let paths = list_frame_paths();
    if paths.is_empty() {
        return Vec::new();
    }
    let (tw, th) = (w as u32, h as u32);
    let results: Vec<Option<Vec<u8>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = paths
            .iter()
            .map(|p| {
                scope.spawn(move || {
                    let img = image::open(p).ok()?;
                    let rgb = img.to_rgb8();
                    let (sw, sh) = rgb.dimensions();
                    let resized = if sw == tw && sh == th {
                        rgb
                    } else {
                        let scale = (tw as f32 / sw as f32).max(th as f32 / sh as f32);
                        let nw = ((sw as f32 * scale).round() as u32).max(tw);
                        let nh = ((sh as f32 * scale).round() as u32).max(th);
                        let scaled = image::imageops::resize(
                            &rgb,
                            nw,
                            nh,
                            image::imageops::FilterType::CatmullRom,
                        );
                        let ox = (nw - tw) / 2;
                        let oy = (nh - th) / 2;
                        image::imageops::crop_imm(&scaled, ox, oy, tw, th).to_image()
                    };
                    Some(resized.into_raw())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    results.into_iter().flatten().collect()
}

fn kick_load(w: i32, h: i32) -> SpriteState {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(load_frames_scaled(w, h));
    });
    SpriteState::Loading { w, h, rx }
}

fn poll_sprites(w: i32, h: i32) -> PollStatus {
    SPRITES.with(|cell| {
        let mut guard = cell.borrow_mut();
        match &*guard {
            SpriteState::Ready(c) if c.w == w && c.h == h => {
                return if c.frames.is_empty() {
                    PollStatus::FallbackVector
                } else {
                    PollStatus::ReadySprites
                };
            }
            SpriteState::Loading { w: lw, h: lh, rx } if *lw == w && *lh == h => {
                match rx.try_recv() {
                    Ok(frames) => {
                        let has = !frames.is_empty();
                        *guard = SpriteState::Ready(SpriteCache { w, h, frames });
                        return if has {
                            PollStatus::ReadySprites
                        } else {
                            PollStatus::FallbackVector
                        };
                    }
                    Err(TryRecvError::Empty) => return PollStatus::Loading,
                    Err(TryRecvError::Disconnected) => {
                        *guard = SpriteState::Ready(SpriteCache {
                            w,
                            h,
                            frames: Vec::new(),
                        });
                        return PollStatus::FallbackVector;
                    }
                }
            }
            _ => {}
        }
        *guard = kick_load(w, h);
        PollStatus::Loading
    })
}

/// Blit frame0 with a smooth feathered brush-reveal wave from `#09090d` backdrop (entry for X).
fn blit_entry_wipe(dst: &mut [u32], frame: &[u8], w: usize, h: usize, reveal_p: f32, alpha: f32) {
    let a_u = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    let n = dst.len().min(frame.len() / 3).min(w * h);
    if a_u == 0 {
        dst[..n].fill(0);
        return;
    }
    let a_pack = a_u << 24;
    let rp_bg = (9 * a_u + 127) / 255;
    let gp_bg = (9 * a_u + 127) / 255;
    let bp_bg = (13 * a_u + 127) / 255;
    let bg_px = a_pack | (rp_bg << 16) | (gp_bg << 8) | bp_bg;

    let y_top = (h as f32) * 0.24;
    let y_span = ((h as f32) * 0.52).max(1.0);
    let band = 0.42_f32;
    let head = -band + reveal_p * (1.0 + band * 1.35);

    for y in 0..h {
        let row_off = y * w;
        if row_off >= n {
            break;
        }
        let yn = ((y as f32) - y_top) / y_span;
        let m_f = smoothstep((head - yn) / band);
        let m = (m_f * 256.0).round() as u32;
        let row_end = (row_off + w).min(n);
        if m == 0 {
            dst[row_off..row_end].fill(bg_px);
            continue;
        }
        let inv = 256 - m;
        for i in row_off..row_end {
            let idx = i * 3;
            let r = (9 * inv + frame[idx] as u32 * m) >> 8;
            let g = (9 * inv + frame[idx + 1] as u32 * m) >> 8;
            let bl = (13 * inv + frame[idx + 2] as u32 * m) >> 8;
            let rp = (r * a_u + 127) / 255;
            let gp = (g * a_u + 127) / 255;
            let bp = (bl * a_u + 127) / 255;
            dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
        }
    }
}

/// Blit `a -> b` with a silky calligraphic feathered brush-wipe (vertical or diagonal) across the
/// active letter band, keeping shared regions at zero shimmer and 144fps speed.
#[allow(clippy::too_many_arguments)]
fn blit_brush_wipe(
    dst: &mut [u32],
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    wipe_p: f32,
    diagonal: bool,
    x_start_frac: f32,
    x_span_frac: f32,
    alpha: f32,
) {
    let n = dst.len().min(a.len() / 3).min(b.len() / 3).min(w * h);
    let a_u = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    if a_u == 0 {
        dst[..n].fill(0);
        return;
    }
    let a_pack = a_u << 24;
    let y_top = (h as f32) * 0.25;
    let y_span = ((h as f32) * 0.48).max(1.0);
    let band = 0.34_f32;
    let head = -band + wipe_p * (1.0 + band * 1.25);

    if !diagonal {
        for y in 0..h {
            let row_off = y * w;
            if row_off >= n {
                break;
            }
            let row_end = (row_off + w).min(n);
            let yn = (((y as f32) - y_top) / y_span).clamp(0.0, 1.0);
            let m1 = (smoothstep((head - yn) / band) * 256.0).round() as u32;
            if m1 == 0 {
                for i in row_off..row_end {
                    let idx = i * 3;
                    let rp = (a[idx] as u32 * a_u + 127) / 255;
                    let gp = (a[idx + 1] as u32 * a_u + 127) / 255;
                    let bp = (a[idx + 2] as u32 * a_u + 127) / 255;
                    dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
                }
            } else if m1 >= 256 {
                for i in row_off..row_end {
                    let idx = i * 3;
                    let rp = (b[idx] as u32 * a_u + 127) / 255;
                    let gp = (b[idx + 1] as u32 * a_u + 127) / 255;
                    let bp = (b[idx + 2] as u32 * a_u + 127) / 255;
                    dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
                }
            } else {
                let m0 = 256 - m1;
                for i in row_off..row_end {
                    let idx = i * 3;
                    let r = (a[idx] as u32 * m0 + b[idx] as u32 * m1) >> 8;
                    let g = (a[idx + 1] as u32 * m0 + b[idx + 1] as u32 * m1) >> 8;
                    let bl = (a[idx + 2] as u32 * m0 + b[idx + 2] as u32 * m1) >> 8;
                    let rp = (r * a_u + 127) / 255;
                    let gp = (g * a_u + 127) / 255;
                    let bp = (bl * a_u + 127) / 255;
                    dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
                }
            }
        }
    } else {
        let x0 = ((w as f32) * x_start_frac) as usize;
        let x_span = ((w as f32) * x_span_frac).max(1.0);
        let x1 = ((w as f32) * (x_start_frac + x_span_frac)).ceil() as usize;
        for y in 0..h {
            let row_off = y * w;
            if row_off >= n {
                break;
            }
            let row_end = (row_off + w).min(n);
            let yn = (((y as f32) - y_top) / y_span).clamp(0.0, 1.0);
            let y_bias = yn * 0.28;
            for x in 0..w {
                let i = row_off + x;
                if i >= row_end {
                    break;
                }
                let idx = i * 3;
                let (r, g, bl) = if x < x0 || x > x1 {
                    (a[idx] as u32, a[idx + 1] as u32, a[idx + 2] as u32)
                } else {
                    let xn = ((x - x0) as f32) / x_span;
                    let coord = xn * 0.72 + y_bias;
                    let m1 = (smoothstep((head - coord) / band) * 256.0).round() as u32;
                    let m0 = 256 - m1;
                    (
                        (a[idx] as u32 * m0 + b[idx] as u32 * m1) >> 8,
                        (a[idx + 1] as u32 * m0 + b[idx + 1] as u32 * m1) >> 8,
                        (a[idx + 2] as u32 * m0 + b[idx + 2] as u32 * m1) >> 8,
                    )
                };
                let rp = (r * a_u + 127) / 255;
                let gp = (g * a_u + 127) / 255;
                let bp = (bl * a_u + 127) / 255;
                dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
            }
        }
    }
}

/// Blit the finished XINI frame with an ultra-subtle luminous ink sheen gliding across ONLY the
/// bright brush strokes (never washes out the obsidian background), plus smooth master alpha.
fn blit_final_with_sheen(dst: &mut [u32], frame: &[u8], w: usize, h: usize, sheen_p: f32, alpha: f32) {
    let n = dst.len().min(frame.len() / 3).min(w * h);
    let a_u = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    if a_u == 0 {
        dst[..n].fill(0);
        return;
    }
    let a_pack = a_u << 24;
    let sheen_active = sheen_p > 0.0 && sheen_p < 1.0;
    let sheen_cx = (w as f32) * (0.14 + 0.74 * sheen_p);
    let sheen_half = (w as f32) * 0.075;
    let y_min = (h * 24) / 100;
    let y_max = (h * 76) / 100;

    if !sheen_active {
        for i in 0..n {
            let idx = i * 3;
            let rp = (frame[idx] as u32 * a_u + 127) / 255;
            let gp = (frame[idx + 1] as u32 * a_u + 127) / 255;
            let bp = (frame[idx + 2] as u32 * a_u + 127) / 255;
            dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
        }
        return;
    }

    for y in 0..h {
        let row_off = y * w;
        if row_off >= n {
            break;
        }
        let row_end = (row_off + w).min(n);
        if y < y_min || y > y_max {
            for i in row_off..row_end {
                let idx = i * 3;
                let rp = (frame[idx] as u32 * a_u + 127) / 255;
                let gp = (frame[idx + 1] as u32 * a_u + 127) / 255;
                let bp = (frame[idx + 2] as u32 * a_u + 127) / 255;
                dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
            }
            continue;
        }
        let diag_cx = sheen_cx + ((y as f32) - (h as f32) * 0.5) * 0.35;
        let sx0 = ((diag_cx - sheen_half).max(0.0) as usize).min(w);
        let sx1 = ((diag_cx + sheen_half).ceil().max(0.0) as usize).min(w);
        for x in 0..w {
            let i = row_off + x;
            if i >= row_end {
                break;
            }
            let idx = i * 3;
            let mut r = frame[idx] as u32;
            let mut g = frame[idx + 1] as u32;
            let mut bl = frame[idx + 2] as u32;
            if x >= sx0 && x <= sx1 && (r + g + bl) > 220 {
                let d = ((x as f32) - diag_cx).abs() / sheen_half;
                let k = (1.0 - d).max(0.0);
                let boost = (k * k * 46.0) as u32;
                r = (r + boost).min(255);
                g = (g + boost + boost / 6).min(255);
                bl = (bl + boost + boost / 3).min(255);
            }
            let rp = (r * a_u + 127) / 255;
            let gp = (g * a_u + 127) / 255;
            let bp = (bl * a_u + 127) / 255;
            dst[i] = a_pack | (rp << 16) | (gp << 8) | bp;
        }
    }
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(t0) = SPLASH.with(|c| c.get().started) else {
        ui.cv.clear(CLEAR);
        return;
    };

    let status = poll_sprites(w, h);
    if matches!(status, PollStatus::Loading) && t0.elapsed().as_millis() < 2500 {
        // Commit solid #09090d immediately (<5ms) so Niri maps SKind::Splash right away
        // and hides the hardware cursor while the 4 PNGs finish decoding off-thread.
        ui.cv.clear(C::hex(0x09090d));
        ui.anim = true;
        return;
    }

    let has_sprites = matches!(status, PollStatus::ReadySprites);
    let anim_t0 = SPLASH.with(|c| {
        let mut s = c.get();
        let t = *s.anim_started.get_or_insert_with(Instant::now);
        c.set(s);
        t
    });

    let speed = st.set.anim_speed.clamp(0.45, 2.0);
    let total_ms = (if has_sprites { 1850.0 } else { 1350.0 } * speed).clamp(800.0, 3000.0);
    let elapsed_ms = anim_t0.elapsed().as_secs_f32() * 1000.0;
    let p = (elapsed_ms / total_ms).clamp(0.0, 1.0);

    if p >= 1.0 {
        ui.cv.clear(CLEAR);
        SPLASH.with(|c| {
            let mut s = c.get();
            s.started = None;
            s.anim_started = None;
            s.done = true;
            c.set(s);
        });
        SPRITES.with(|sp| *sp.borrow_mut() = SpriteState::Idle);
        return;
    }

    ui.anim = true;

    let fade_out = if p > 0.78 {
        1.0 - ease_in_out_cubic((p - 0.78) / 0.22)
    } else {
        1.0
    };

    if has_sprites {
        let (wu, hu) = (w.max(1) as usize, h.max(1) as usize);
        let master_alpha = fade_out.clamp(0.0, 1.0);

        SPRITES.with(|cell| {
            if let SpriteState::Ready(cache) = &*cell.borrow() {
                let count = cache.frames.len();
                let buf: &mut [u32] = &mut *ui.cv.buf;
                if count >= 4 {
                    if p < 0.16 {
                        let k = ease_out_cubic((p / 0.16).clamp(0.0, 1.0));
                        blit_entry_wipe(buf, &cache.frames[0], wu, hu, k, master_alpha);
                    } else if p < 0.34 {
                        let k = ease_in_out_cubic(((p - 0.16) / 0.18).clamp(0.0, 1.0));
                        blit_brush_wipe(buf, &cache.frames[0], &cache.frames[1], wu, hu, k, false, 0.44, 0.10, master_alpha);
                    } else if p < 0.54 {
                        let k = ease_in_out_cubic(((p - 0.34) / 0.20).clamp(0.0, 1.0));
                        blit_brush_wipe(buf, &cache.frames[1], &cache.frames[2], wu, hu, k, true, 0.51, 0.22, master_alpha);
                    } else if p < 0.68 {
                        let k = ease_in_out_cubic(((p - 0.54) / 0.14).clamp(0.0, 1.0));
                        blit_brush_wipe(buf, &cache.frames[2], &cache.frames[3], wu, hu, k, false, 0.70, 0.12, master_alpha);
                    } else {
                        let sheen_p = ((p - 0.68) / 0.16).clamp(0.0, 1.0);
                        blit_final_with_sheen(buf, &cache.frames[3], wu, hu, sheen_p, master_alpha);
                    }
                } else if count == 1 {
                    let k = ease_out_cubic((p / 0.22).clamp(0.0, 1.0));
                    blit_entry_wipe(buf, &cache.frames[0], wu, hu, k, master_alpha);
                } else {
                    let seq_p = ((p - 0.08) / 0.62).clamp(0.0, 1.0);
                    let pos = seq_p * (count - 1) as f32;
                    let i0 = (pos.floor() as usize).min(count - 1);
                    let i1 = (i0 + 1).min(count - 1);
                    let frac = ease_in_out_cubic(pos - i0 as f32);
                    blit_brush_wipe(buf, &cache.frames[i0], &cache.frames[i1], wu, hu, frac, false, 0.0, 1.0, master_alpha);
                }
            }
        });

        let t = ui.t;
        let ui_in = ease_out_cubic((p / 0.16).clamp(0.0, 1.0));
        let ui_a = (ui_in * master_alpha).clamp(0.0, 1.0);
        let bar_p = ease_in_out_cubic((p / 0.78).clamp(0.0, 1.0));
        let cx = w / 2;
        let bar_y = (h - 76).max(h / 2 + 128);
        let bar_w = 224;
        let bar_h = 3;
        let bar_r = R::new(cx - bar_w / 2, bar_y, bar_w, bar_h);
        ui.cv.rounded_fill(bar_r, 2, t.border.alpha(0.32 * ui_a));
        let fill_w = ((bar_w as f32) * bar_p).round() as i32;
        if fill_w > 0 {
            let fill_r = R::new(bar_r.x, bar_r.y, fill_w.clamp(4, bar_w), bar_h);
            ui.cv.rounded_fill(fill_r, 2, C::hex(0x2563eb).lerp(C::hex(0x60a5fa), 0.45).alpha(0.95 * ui_a));
            let tip_w = fill_r.w.min(26);
            let tip_r = R::new(fill_r.right() - tip_w, bar_r.y, tip_w, bar_h);
            ui.cv.rounded_fill(tip_r, 2, C::hex(0xe0f2fe).alpha(0.9 * ui_a));
        }
        let stage = if bar_p < 0.34 {
            "Starting Niri session..."
        } else if bar_p < 0.78 {
            "Loading shell & widgets..."
        } else {
            "Welcome back"
        };
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(cx - 180, bar_y + 12, 360, 18),
            stage,
            t.text_dim.alpha(0.84 * ui_a),
        );
        return;
    }

    let enter = ease_out_cubic((p / 0.24).clamp(0.0, 1.0));
    let elem_alpha = (enter * fade_out).clamp(0.0, 1.0);
    let lift_y = ((1.0 - enter) * 14.0).round() as i32;
    let t = ui.t;
    let bg_base = C::hex(0x09090d).lerp(t.bg, 0.25);
    ui.cv.clear(bg_base.alpha(0.98 * fade_out));

    let cx = w / 2;
    let cy = h / 2 - 22 + lift_y;
    let logo_sz = 56;
    crate::brand::draw_logo(ui, R::new(cx - logo_sz / 2, cy - logo_sz / 2, logo_sz, logo_sz), elem_alpha);
    ui.cv.text_center(ui.f, font::px(22), R::new(cx - 160, cy + 62, 320, 28), "XINI", t.text_hi.alpha(elem_alpha));
}

impl App {
    /// Trigger the KDE-style splash screen once automatically when outputs come up on login.
    pub fn sync_splash(&mut self) {
        let already = SPLASH.with(|c| c.get().boot_triggered);
        if already {
            return;
        }
        if !self.st.set.splash_enabled || self.st.set.lite || self.st.locked {
            SPLASH.with(|c| {
                let mut s = c.get();
                s.boot_triggered = true;
                c.set(s);
            });
            return;
        }
        if self.output_names().is_empty() {
            return;
        }
        self.start_splash();
    }

    /// Start (or preview) the fullscreen splash overlay across all outputs.
    /// Keeps full pointer input region so Wayland hides the hardware cursor natively until done.
    pub fn start_splash(&mut self) {
        let outs = self.output_names();
        if outs.is_empty() {
            return;
        }
        SPRITES.with(|sp| *sp.borrow_mut() = SpriteState::Idle);
        SPLASH.with(|c| {
            c.set(SplashState {
                boot_triggered: true,
                started: Some(Instant::now()),
                anim_started: None,
                done: false,
            });
        });
        for out in outs {
            if let Some(sid) = self.find_on(&SKind::Splash, &out) {
                if let Some(s) = self.surfs.get_mut(&sid) {
                    s.dirty = true;
                }
            } else {
                let _id = self.mk(
                    SKind::Splash,
                    &out,
                    Layer::Overlay,
                    "yami-splash",
                    Anchor::all(),
                    (0, 0),
                    (0, 0, 0, 0),
                    -1,
                    KeyboardInteractivity::None,
                );
            }
        }
    }
}
