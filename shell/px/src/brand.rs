// Glowing & moving-sheen X shell & app launcher brand sprite (`yami-px::brand`):
// - Keeps the full dry-brush X and cobalt ring 100% solid & recognizable on every frame.
// - Procedurally pre-bakes 24 crisp Lanczos3 sprite frames per pixel size with:
//   * 2-pass Gaussian-approximated optical bloom radiating around the white X strokes
//   * Diagonal luminous sheen wave sweeping smoothly across the white X (BL -> TR)
//   * Subtle internal white luminescence ripple & synchronized cobalt ring highlight chase
// - Frame 0 is a 100% pixel-exact match with the original artwork (0% idle CPU at rest).

use crate::gfx::{Img, R};
use crate::ui::{Action, Ui};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");
const FRAMES: usize = 24;

struct SpriteStore {
    raw_logo: Option<image::RgbaImage>,
    raw_app: Option<image::RgbaImage>,
    logo_strips: HashMap<i32, Vec<Img>>,
    app_strips: HashMap<i32, Vec<Img>>,
}

static STORE: OnceLock<Mutex<SpriteStore>> = OnceLock::new();

fn store() -> &'static Mutex<SpriteStore> {
    STORE.get_or_init(|| {
        let decode = |bytes: &[u8]| image::load_from_memory(bytes).ok().map(|im| im.to_rgba8());
        Mutex::new(SpriteStore {
            raw_logo: decode(LOGO_PNG),
            raw_app: decode(APP_ICON_PNG),
            logo_strips: HashMap::new(),
            app_strips: HashMap::new(),
        })
    })
}

/// Fast separable box blur used in 2 passes to create a smooth optical bloom around the white X.
fn box_blur_2d(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let r = radius.max(1);
    let mut tmp = vec![0.0_f32; w * h];
    let mut out = vec![0.0_f32; w * h];

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let mut sum = 0.0_f32;
            for xi in x0..=x1 {
                sum += src[row + xi];
            }
            tmp[row + x] = sum / (x1 - x0 + 1) as f32;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let denom = (y1 - y0 + 1) as f32;
        for x in 0..w {
            let mut sum = 0.0_f32;
            for yi in y0..=y1 {
                sum += tmp[yi * w + x];
            }
            out[y * w + x] = sum / denom;
        }
    }
    out
}

/// Pre-bake 24 glowing + moving-sheen frames at exact size `sz x sz` from the original RGBA icon:
/// - Frame 0: 100% exact original artwork (used when idle)
/// - Frames 1..23: traveling diagonal light sheen + expanding optical white/icy-blue bloom around
///   the white X strokes + subtle synchronized cobalt ring light chase, returning seamlessly to Frame 0.
fn bake_strip(raw: &image::RgbaImage, sz: i32, is_app_icon: bool) -> Vec<Img> {
    let u = sz.max(1) as u32;
    let base = image::imageops::resize(raw, u, u, image::imageops::FilterType::Lanczos3);
    let w = base.width() as usize;
    let h = base.height() as usize;
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let inv_r = 1.0 / (w as f32 * 0.5).max(1.0);

    let mut white_mask = vec![0.0_f32; w * h];
    let mut blue_mask = vec![0.0_f32; w * h];
    let mut sq_mask = vec![false; w * h];

    for y in 0..h {
        let ny = (y as f32 - cy) * inv_r;
        for x in 0..w {
            let [r, g, b, a] = base.get_pixel(x as u32, y as u32).0;
            if a < 6 {
                continue;
            }
            let idx = y * w + x;
            let nx = (x as f32 - cx) * inv_r;
            let rad = nx.hypot(ny);
            let is_blue = (b as i32) > (r as i32 + 22) && (b as i32) > (g as i32 + 8);
            let af = a as f32 / 255.0;

            if is_app_icon {
                if a > 128 {
                    sq_mask[idx] = true;
                }
                if is_blue && rad < 0.78 {
                    blue_mask[idx] = af;
                } else if !is_blue && r > 55 && g > 55 && b > 55 {
                    let lum = (r as f32 + g as f32 + b as f32) / (3.0 * 255.0);
                    white_mask[idx] = lum * af;
                }
            } else if is_blue {
                blue_mask[idx] = af;
            } else {
                let lum = (r as f32 + g as f32 + b as f32) / (3.0 * 255.0);
                white_mask[idx] = lum * af;
            }
        }
    }

    let blur_r = ((w as f32 * 0.09).round() as usize).max(2);
    let pass1 = box_blur_2d(&white_mask, w, h, blur_r);
    let mut bloom = box_blur_2d(&pass1, w, h, blur_r);
    let max_b = bloom.iter().copied().fold(0.0_f32, f32::max);
    if max_b > 0.001 {
        let norm = max_b * 0.72;
        for v in &mut bloom {
            *v = (*v / norm).clamp(0.0, 1.0);
        }
    }

    let mut frames = Vec::with_capacity(FRAMES);
    frames.push(crate::icons::from_rgba(&base));

    for fi in 1..FRAMES {
        let p = fi as f32 / FRAMES as f32;
        // Seamless pulse envelope (0 at start/end, 1 at center)
        let env = (p * std::f32::consts::PI).sin();
        // Diagonal light wave sweeping bottom-left (-1.25) -> top-right (+1.25)
        let sweep_pos = -1.25 + p * 2.50;
        let phase = p * std::f32::consts::TAU;

        let mut frame = base.clone();
        for y in 0..h {
            let ny = (y as f32 - cy) * inv_r;
            for x in 0..w {
                let idx = y * w + x;
                let nx = (x as f32 - cx) * inv_r;
                let diag = (nx - ny) * std::f32::consts::FRAC_1_SQRT_2;
                let d_sweep = diag - sweep_pos;
                let band = (-(d_sweep * d_sweep) / 0.14).exp();
                let shimmer = 0.5 + 0.5 * (diag * 5.2 - phase * 2.0).sin();

                let wm = white_mask[idx];
                let bm = blue_mask[idx];
                let bl = bloom[idx];

                let px = frame.get_pixel_mut(x as u32, y as u32);
                let mut r = px.0[0] as f32;
                let mut g = px.0[1] as f32;
                let mut b = px.0[2] as f32;
                let mut a = px.0[3] as f32;

                // 1) Optical glow bloom hugging the white X strokes (intensifies where sheen passes)
                let halo = bl * (0.30 * env + 0.70 * band * env);
                if halo > 0.01 && wm < 0.88 {
                    if is_app_icon {
                        if sq_mask[idx] {
                            let ga = (halo * 0.68).min(0.72);
                            r += (212.0 - r) * ga;
                            g += (234.0 - g) * ga;
                            b += (255.0 - b) * ga;
                        }
                    } else {
                        let ga = (halo * 0.74).min(0.76);
                        if a < 250.0 {
                            let new_a = (a + (255.0 - a) * ga).min(255.0);
                            if new_a > 1.0 {
                                let w_old = a / new_a;
                                let w_new = 1.0 - w_old;
                                r = r * w_old + 218.0 * w_new;
                                g = g * w_old + 238.0 * w_new;
                                b = b * w_old + 255.0 * w_new;
                                a = new_a;
                            }
                        } else {
                            r += (228.0 - r) * ga * 0.55;
                            g += (242.0 - g) * ga * 0.55;
                            b += (255.0 - b) * ga * 0.55;
                        }
                    }
                }

                // 2) Inside the white X strokes: moving silver-icy trough + radiant white moving crest
                if wm > 0.15 {
                    let cool = (1.0 - band) * 0.24 * env * (0.5 + 0.5 * (1.0 - shimmer));
                    r = r * (1.0 - cool * 0.78) + 148.0 * (cool * 0.78);
                    g = g * (1.0 - cool * 0.36) + 206.0 * (cool * 0.36);
                    b = (b + 24.0 * band * env).min(255.0);

                    let boost = band * env * 0.60;
                    r += (255.0 - r) * boost;
                    g += (255.0 - g) * boost;
                    b += (255.0 - b) * boost;
                }

                // 3) Subtle traveling electric highlight chasing around the cobalt ring
                if bm > 0.15 {
                    let ang = ny.atan2(nx);
                    let rw = (ang - phase).cos().max(0.0).powi(3);
                    let rb = (0.18 * env + 0.58 * rw * env).min(0.85);
                    r += (150.0 - r) * rb;
                    g += (210.0 - g) * rb;
                    b += (255.0 - b) * rb;
                }

                px.0 = [
                    r.clamp(0.0, 255.0).round() as u8,
                    g.clamp(0.0, 255.0).round() as u8,
                    b.clamp(0.0, 255.0).round() as u8,
                    a.clamp(0.0, 255.0).round() as u8,
                ];
            }
        }
        frames.push(crate::icons::from_rgba(&frame));
    }
    frames
}

fn blit_frame<A: Action>(ui: &mut Ui<A>, r: R, alpha: f32, is_app_icon: bool, frame_idx: usize) {
    let sz = r.w.min(r.h).clamp(12, 256);
    let mut g = store().lock().unwrap();
    let SpriteStore {
        raw_logo,
        raw_app,
        logo_strips,
        app_strips,
    } = &mut *g;
    let (raw, cache) = if is_app_icon {
        (raw_app, app_strips)
    } else {
        (raw_logo, logo_strips)
    };
    if !cache.contains_key(&sz) {
        if let Some(src) = raw.as_ref() {
            cache.insert(sz, bake_strip(src, sz, is_app_icon));
        }
    }
    if let Some(strip) = cache.get(&sz) {
        let idx = frame_idx.min(strip.len().saturating_sub(1));
        let dst = R::new(r.x + (r.w - sz) / 2, r.y + (r.h - sz) / 2, sz, sz);
        ui.cv.image_scaled(&strip[idx], dst, alpha);
    }
}

#[derive(Clone, Copy)]
struct GlowAnim {
    started_at: Option<Instant>,
    stopping: bool,
}

impl GlowAnim {
    const fn initial() -> Self {
        Self {
            started_at: None,
            stopping: false,
        }
    }
}

#[derive(Clone, Copy)]
struct RevealAnim {
    started_at: Option<Instant>,
    last_drawn: Option<Instant>,
}

impl RevealAnim {
    const fn initial() -> Self {
        Self {
            started_at: None,
            last_drawn: None,
        }
    }
}

thread_local! {
    static BAR_ANIM: std::cell::Cell<GlowAnim> = const { std::cell::Cell::new(GlowAnim::initial()) };
    static DOCK_ANIM: std::cell::Cell<GlowAnim> = const { std::cell::Cell::new(GlowAnim::initial()) };
    static REVEAL_ANIM: std::cell::Cell<RevealAnim> = const { std::cell::Cell::new(RevealAnim::initial()) };
    static LOCK_START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Smooth glowing + moving-sheen controller:
/// - Loops seamlessly every 1.35s while hovered / launcher open.
/// - When unhovered, finishes the current glow sweep cleanly back to Frame 0 and drops to 0% idle CPU.
fn step_glow(
    cell: &'static std::thread::LocalKey<std::cell::Cell<GlowAnim>>,
    active: bool,
    anim_on: bool,
) -> (usize, bool) {
    cell.with(|c| {
        let mut st = c.get();
        let now = Instant::now();
        const CYCLE_MS: f32 = 1350.0;

        if !anim_on {
            st.started_at = None;
            st.stopping = false;
            c.set(st);
            return (0, false);
        }

        if active {
            if st.started_at.is_none() {
                st.started_at = Some(now);
            }
            st.stopping = false;
        } else if st.started_at.is_some() && !st.stopping {
            // Re-anchor started_at to the start of the current cycle so we finish cleanly at 1.0
            if let Some(t0) = st.started_at {
                let rem_ms = t0.elapsed().as_secs_f32() * 1000.0 % CYCLE_MS;
                st.started_at = now.checked_sub(Duration::from_secs_f32(rem_ms / 1000.0));
            }
            st.stopping = true;
        }

        if let Some(t0) = st.started_at {
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            if st.stopping && ms >= CYCLE_MS {
                st.started_at = None;
                st.stopping = false;
                c.set(st);
                return (0, false);
            }
            let u = (ms % CYCLE_MS) / CYCLE_MS;
            let idx = (u * FRAMES as f32).floor() as usize % FRAMES;
            c.set(st);
            (idx, true)
        } else {
            c.set(st);
            (0, false)
        }
    })
}

/// Static full transparent X logo (0% idle CPU — used on Wallpaper corner).
pub fn draw_logo<A: Action>(ui: &mut Ui<A>, r: R, alpha: f32) {
    blit_frame(ui, r, alpha, false, 0);
}

/// Static full dark obsidian squircle X app icon.
pub fn draw_app_icon<A: Action>(ui: &mut Ui<A>, r: R, alpha: f32) {
    blit_frame(ui, r, alpha, true, 0);
}

/// Animated Bar App Launcher logo: 0% idle CPU at rest (Frame 0), glows and shimmers with moving
/// white light while hovered or while the launcher is open.
pub fn draw_bar_logo<A: Action>(ui: &mut Ui<A>, r: R, active: bool, anim_on: bool) {
    let t = ui.t;
    if active {
        ui.cv.rounded_fill(r.inset(-2), 6, t.selection.alpha(0.75));
        ui.cv.rounded_outline(r.inset(-2), 6, 1, t.red.alpha(0.70));
    }
    let (frame, running) = step_glow(&BAR_ANIM, active, anim_on);
    if running {
        ui.anim = true;
    }
    if t.light {
        blit_frame(ui, r, 1.0, true, frame);
    } else {
        blit_frame(ui, r, if active { 1.0 } else { 0.94 }, false, frame);
    }
}

/// Animated Dock App Launcher icon: solid obsidian squircle with glowing, moving white X sheen
/// while hovered or while launcher is open (0% idle CPU at rest).
pub fn draw_dock_logo<A: Action>(ui: &mut Ui<A>, r: R, active: bool, anim_on: bool) {
    let (frame, running) = step_glow(&DOCK_ANIM, active, anim_on);
    if running {
        ui.anim = true;
    }
    blit_frame(ui, r, 1.0, true, frame);
}

/// One-shot radiant sheen & glow sweep for Settings -> About and Welcome screens (0% idle CPU once settled).
pub fn draw_reveal_logo<A: Action>(ui: &mut Ui<A>, r: R, alpha: f32, is_app_icon: bool, anim_on: bool) {
    if !anim_on {
        blit_frame(ui, r, alpha, is_app_icon, 0);
        return;
    }
    let (frame, running) = REVEAL_ANIM.with(|c| {
        let mut st = c.get();
        let now = Instant::now();
        let reopened = st
            .last_drawn
            .map(|t| t.elapsed() > Duration::from_millis(450))
            .unwrap_or(true);
        if reopened {
            st.started_at = Some(now);
        }
        st.last_drawn = Some(now);

        if let Some(t0) = st.started_at {
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            const DUR_MS: f32 = 1250.0;
            if ms >= DUR_MS {
                st.started_at = None;
                c.set(st);
                return (0, false);
            }
            let u = (ms / DUR_MS).clamp(0.0, 1.0);
            let idx = (u * FRAMES as f32).floor() as usize % FRAMES;
            c.set(st);
            (idx, true)
        } else {
            c.set(st);
            (0, false)
        }
    });
    if running {
        ui.anim = true;
    }
    blit_frame(ui, r, alpha, is_app_icon, frame);
}

/// Continuous breathing white glow + moving diagonal sheen loop for Lock Screen & Login Screen (`yami-greet`).
pub fn draw_lock_logo<A: Action>(ui: &mut Ui<A>, r: R, alpha: f32) {
    let t0 = LOCK_START.with(|c| {
        let cur = c.get().unwrap_or_else(Instant::now);
        c.set(Some(cur));
        cur
    });
    let u = (t0.elapsed().as_secs_f32() % 2.8) / 2.8;
    let idx = (u * FRAMES as f32).floor() as usize % FRAMES;
    ui.anim = true;
    blit_frame(ui, r, alpha, false, idx);
}
