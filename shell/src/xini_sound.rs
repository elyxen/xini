// Monochrome Zenith-style Sound & Media menu + 1:1 Analytical SDF Clock & Profile Rail
// rendered directly in yami-px (wl_shm) at native monitor refresh rate while open.

use crate::app::State;
use crate::audio;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, C, Img, R};
use crate::ui::{Act, Cur, Ui};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct UiState {
    /// 0 = visualizer, 1 = devices, 2 = app mixer
    panel: u8,
    /// 0 = Blocks, 1 = Wave, 2 = Mirror, 3 = Bars
    viz_mode: u8,
    /// Frame-smoothed display bars & peak-hold markers
    smooth_bars: [f32; audio::BANDS],
    peaks: [f32; audio::BANDS],
    /// Smooth 0..1 transition between paused and playing
    play_p: f32,
    shuffle: bool,
    /// 0 = None, 1 = Playlist, 2 = Track
    loop_idx: u8,
    last_frame: Instant,
    /// Cached analytical SDF clock dial image + timestamp
    dial_img: Option<Img>,
    dial_at: Instant,
}

impl Default for UiState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            panel: 0,
            viz_mode: 0,
            smooth_bars: [0.0; audio::BANDS],
            peaks: [0.0; audio::BANDS],
            play_p: 0.0,
            shuffle: false,
            loop_idx: 0,
            last_frame: now,
            dial_img: None,
            dial_at: now,
        }
    }
}

fn state() -> &'static Mutex<UiState> {
    static ST: OnceLock<Mutex<UiState>> = OnceLock::new();
    ST.get_or_init(|| Mutex::new(UiState::default()))
}

struct HostMeta {
    user_host: String,
    initial: String,
    compositor: String,
    avatar: Option<Img>,
}

fn host_meta() -> &'static HostMeta {
    static META: OnceLock<HostMeta> = OnceLock::new();
    META.get_or_init(|| {
        let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
        let initial = user
            .chars()
            .next()
            .unwrap_or('Z')
            .to_ascii_uppercase()
            .to_string();
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .or_else(|_| std::fs::read_to_string("/etc/hostname"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "linux".into());
        let compositor = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_else(|_| "niri".into())
            .to_ascii_lowercase();
        let avatar = load_diamond_avatar();
        HostMeta {
            user_host: format!("{user}@{host}"),
            initial,
            compositor,
            avatar,
        }
    })
}

fn load_diamond_avatar() -> Option<Img> {
    let home = std::env::var("HOME").ok()?;
    let candidates = [
        format!("{home}/.face"),
        format!("{home}/.face.icon"),
        format!("{home}/.config/yami/avatar.png"),
    ];
    let data = candidates
        .iter()
        .find_map(|p| yami_px::paths::read_capped(std::path::Path::new(p), crate::icons::MAX_FILE))?;
    let dec = crate::icons::decode(&data, crate::icons::MAX_DECODE)?;
    let rgba = dec.to_rgba8();
    let side = rgba.width().min(rgba.height()).max(1);
    let cropped = image::imageops::crop_imm(
        &rgba,
        (rgba.width() - side) / 2,
        (rgba.height() - side) / 2,
        side,
        side,
    )
    .to_image();
    let sz = 84u32;
    let mut art = image::imageops::resize(&cropped, sz, sz, image::imageops::FilterType::Triangle);
    let c = (sz as f32 - 1.0) * 0.5;
    let rad = c - 1.5;
    for y in 0..sz {
        for x in 0..sz {
            let d = (x as f32 - c).abs() + (y as f32 - c).abs();
            if d > rad {
                let edge = (rad + 1.2 - d).clamp(0.0, 1.0);
                let px = art.get_pixel_mut(x, y);
                px[3] = ((px[3] as f32) * edge).round() as u8;
            }
        }
    }
    Some(crate::icons::from_rgba(&art))
}

pub fn toggle_panel(p: u8) {
    let mut s = state().lock().unwrap();
    s.panel = if s.panel == p { 0 } else { p };
}

pub fn set_viz_mode(m: u8) {
    state().lock().unwrap().viz_mode = m.min(3);
}

pub fn toggle_shuffle() {
    let mut s = state().lock().unwrap();
    s.shuffle = !s.shuffle;
}

pub fn cycle_loop() -> &'static str {
    let mut s = state().lock().unwrap();
    s.loop_idx = (s.loop_idx + 1) % 3;
    match s.loop_idx {
        1 => "Playlist",
        2 => "Track",
        _ => "None",
    }
}

/// Unified popup size: Sound & Media workspace on left + 1:1 Zenith Clock Rail on right.
pub fn size() -> (i32, i32) {
    (980, 540)
}

#[derive(Clone, Copy)]
struct Pal {
    is_light: bool,
    card: C,
    hero: C,
    well: C,
    side_bg: C,
    border: C,
    accent: C,
    accent_dim: C,
    accent_rim: C,
    inv_bg: C,
    inv_fg: C,
    text: C,
    text_dim: C,
    text_mut: C,
    ok: C,
    danger: C,
    hov: C,
    press: C,
}

fn palette(ui: &Ui) -> Pal {
    let t = ui.t;
    let dark = !t.light;
    let card = if dark { t.code_bg.lerp(t.surface, 0.35) } else { t.surface };
    let hero = if dark { t.code_bg.lerp(t.surface, 0.22) } else { t.surface };
    let well = if dark { C::hex(0x060608) } else { t.code_bg };
    let side_bg = if dark { C::hex(0x090a0d).lerp(t.code_bg, 0.35) } else { t.surface };
    let accent = t.ember;
    let accent_dim = t.red;
    let inv_bg = if dark { t.text_hi } else { C::hex(0x14161c) };
    let inv_fg = if dark { C::hex(0x08080a) } else { C::hex(0xf8fafc) };
    Pal {
        is_light: t.light,
        card,
        hero,
        well,
        side_bg,
        border: t.border,
        accent,
        accent_dim,
        accent_rim: accent.alpha(0.32),
        inv_bg,
        inv_fg,
        text: t.text_hi,
        text_dim: t.text_dim,
        text_mut: t.text_faint,
        ok: t.ok,
        danger: t.red,
        hov: accent.alpha(0.12),
        press: accent.alpha(0.22),
    }
}

fn c_rgb(c: C) -> (u8, u8, u8) {
    let (r, g, b) = c.rgbf();
    (
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    // Request vsync-locked Wayland frame callbacks while popup is visible (0% CPU once closed)
    ui.anim = true;

    let p = palette(ui);
    let m = &st.media;
    let a = &st.audio;
    let is_playing = m.playing();
    let audio_live = is_playing && !st.viz.is_empty();

    // Time for both animations and the SDF clock
    let elapsed = st.started.elapsed().as_secs_f32();
    let lt = crate::clock::local_now();
    let (yr, mo, dy, hr, mn) = (lt.year as i32, lt.mon as i32, lt.day as i32, lt.hour as i32, lt.min as i32);
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let sec = ((unix_ms / 1000) % 60) as i32;
    let sec_f = (unix_ms % 60_000) as f32 / 1000.0;

    // Frame-rate-independent smoothing + cached analytical SDF dial
    let (panel, viz_mode, shuffle, loop_idx, bars, peaks, play_p, dial_img) = {
        let mut s = state().lock().unwrap();
        let now = Instant::now();
        let dt = now.duration_since(s.last_frame).as_secs_f32().clamp(0.001, 0.05);
        s.last_frame = now;

        let target_play = if is_playing { 1.0 } else { 0.0 };
        let play_k = 1.0 - (-14.0 * dt).exp();
        s.play_p += (target_play - s.play_p) * play_k;
        if (target_play - s.play_p).abs() < 0.002 {
            s.play_p = target_play;
        }

        let atk_k = 1.0 - (-34.0 * dt).exp();
        let dec_k = 1.0 - (-12.0 * dt).exp();
        let peak_fall = 0.65 * dt;

        for i in 0..audio::BANDS {
            let target = if audio_live {
                st.viz.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cur = s.smooth_bars[i];
            let k = if target > cur { atk_k } else { dec_k };
            let next = (cur + (target - cur) * k).clamp(0.0, 1.0);
            s.smooth_bars[i] = if next < 0.003 { 0.0 } else { next };

            if next >= s.peaks[i] {
                s.peaks[i] = next;
            } else {
                s.peaks[i] = (s.peaks[i] - peak_fall).max(next).max(0.0);
            }
        }

        // Re-render SDF dial at up to ~60Hz while popup is open
        if s.dial_img.is_none() || now.duration_since(s.dial_at).as_millis() >= 16 {
            let min_f = mn as f32 + sec_f / 60.0;
            let hr_f = (hr % 12) as f32 + min_f / 60.0;
            let sq_deg = (12.0 + elapsed * 7.5) % 360.0;
            s.dial_img = Some(render_sdf_dial(
                hr_f,
                min_f,
                sec_f,
                sq_deg,
                p.is_light,
                c_rgb(p.accent_dim),
                c_rgb(p.accent),
            ));
            s.dial_at = now;
        }

        (
            s.panel,
            s.viz_mode,
            s.shuffle,
            s.loop_idx,
            s.smooth_bars,
            s.peaks,
            s.play_p,
            s.dial_img.clone(),
        )
    };

    let live_blend = play_p.max(if audio_live { 1.0 } else { 0.0 });
    let f_sm = font::px(12);
    let f_title = font::px(22);

    // Split body into Left Sound Pane + Vertical Divider + Right Zenith Side Panel (264px)
    let rail_w = 264;
    let left_w = (b.w - rail_w - 14).max(520);
    let left = R::new(b.x, b.y, left_w, b.h);
    let div_x = left.right() + 7;
    ui.cv.fill(R::new(div_x, b.y, 1, b.h), p.border);
    let rail = R::new(div_x + 1, b.y, b.right() - (div_x + 1), b.h);

    draw_right_rail(ui, rail, f_sm, yr, mo, dy, hr, mn, sec, sec_f, dial_img.as_ref(), p);

    // ── Header (Left Sound Pane) ────────────────────────────────────────────
    let mut y = left.y;
    diamond(ui, left.x + 8, y + 9, 6, p.border);
    diamond(ui, left.x + 8, y + 9, 4, p.card);
    ui.cv.text_in(ui.f, f_sm, R::new(left.x + 22, y, 160, 18), "SOUND", p.text);
    ui.cv.text_right(
        ui.f,
        f_sm,
        R::new(left.x, y, left.w, 18),
        if panel == 1 {
            "DEVICES  ·  ESC"
        } else if panel == 2 {
            "APP MIXER  ·  ESC"
        } else {
            "VISUALIZER  ·  ESC"
        },
        p.text_mut,
    );
    ui.cv.fill(R::new(left.x, y + 23, left.w, 1), p.border);
    y += 30;

    // ── 1. Hero Card ────────────────────────────────────────────────────────
    let hero_h = if panel == 0 { 256 } else { 212 };
    let hero = R::new(left.x, y, left.w, hero_h);
    ui.cv.fill(hero, p.hero);
    let rail_c = p.accent.alpha(0.35 + 0.65 * play_p);
    ui.cv.fill(R::new(hero.x, hero.y, hero.w, if play_p > 0.5 { 2 } else { 1 }), rail_c);
    let side_c = p.border.alpha(0.45 + 0.55 * play_p);
    ui.cv.fill(R::new(hero.x, hero.y + 1, 1, hero.h - 1), side_c);
    ui.cv.fill(R::new(hero.right() - 1, hero.y + 1, 1, hero.h - 1), side_c);
    ui.cv.fill(R::new(hero.x, hero.bottom() - 1, hero.w, 1), side_c);

    let pad = 12;
    let inner = R::new(hero.x + pad, hero.y + pad, hero.w - pad * 2, hero.h - pad * 2);

    // Live position & progress
    let live_pos = st
        .seek
        .map(|f| f as f64 * m.length)
        .unwrap_or_else(|| m.now_pos());
    let prog = if m.length > 0.5 {
        (live_pos / m.length).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let prog_pct = (prog * 100.0).round() as u8;

    // 1A. Album box with clockwise perimeter progress + pulsing diamond spark
    let box_sz = (inner.h - 4).clamp(152, 178);
    let art_r = R::new(inner.x, inner.y + (inner.h - box_sz) / 2, box_sz, box_sz);
    draw_album_box(ui, st, art_r, prog, prog_pct, play_p, audio_live, elapsed, p);

    // 1C. Right spectrum column geometry
    let spec_w = 166;
    let spec_r = R::new(inner.right() - spec_w, inner.y, spec_w, inner.h);
    let sink_name = a
        .sinks
        .iter()
        .find(|s| s.name == a.sink)
        .map(|s| audio::label(&st.set, s))
        .unwrap_or_else(|| "Default Output".into());
    draw_spectrum_col(ui, spec_r, &bars, live_blend, audio_live, &sink_name, a, p);

    // Vertical divider
    let vsep_x = spec_r.x - 12;
    ui.cv.fill(R::new(vsep_x, inner.y + 4, 1, inner.h - 8), p.border);

    // 1B. Middle metadata, transport & draggable timeline
    let mid_x = art_r.right() + 14;
    let mid_w = (vsep_x - 12 - mid_x).max(160);
    let mid_r = R::new(mid_x, inner.y + 4, mid_w, inner.h - 8);
    draw_mid_controls(ui, st, mid_r, f_sm, f_title, live_pos, prog, is_playing, play_p, shuffle, loop_idx > 0, p);

    y = hero.bottom() + 10;

    // ── 2. PipeWire Output Row ──────────────────────────────────────────────
    let out_h = 36;
    let mute_r = R::new(left.x, y, 36, out_h);
    flat_btn(
        ui,
        mute_r,
        "",
        if a.muted { "mute" } else { "speaker" },
        false,
        a.muted,
        Act::VolMute,
        p,
    );

    let sl_x = mute_r.right() + 12;
    let sl_w = left.right() - sl_x;
    let out_lbl = format!("PIPEWIRE OUTPUT  ·  {}", trunc(&sink_name, 34).to_ascii_uppercase());
    ui.cv.text_in(ui.f, f_sm, R::new(sl_x, y, sl_w - 64, 16), &out_lbl, p.text_mut);
    let vol_pct = (a.volume * 100.0).round() as i32;
    let vol_txt = if a.muted { "MUTED".to_string() } else { format!("{vol_pct}%") };
    ui.cv.text_right(
        ui.f,
        PX,
        R::new(sl_x, y - 1, sl_w, 16),
        &vol_txt,
        if a.muted { p.danger } else { p.text },
    );

    let vol_bar = R::new(sl_x, y + 17, sl_w, 19);
    draw_orb_slider(
        ui,
        vol_bar,
        if a.muted { 0.0 } else { (a.volume as f32).clamp(0.0, 1.0) },
        Act::VolSlider,
        p,
    );

    y += out_h + 10;

    // ── 3. Players & Drawer Toggle Row ──────────────────────────────────────
    let row_h = 26;
    draw_players_row(ui, st, R::new(left.x, y, left.w, row_h), f_sm, panel, p);
    y += row_h + 10;

    // ── 4. Bottom Swappable Panel (0 = Viz, 1 = Devices, 2 = App Mixer) ─────
    let bot = R::new(left.x, y, left.w, (left.bottom() - y).max(76));
    ui.cv.pxbox(bot, &BoxStyle::new(p.card, p.accent_rim));
    match panel {
        1 => draw_devices_panel(ui, st, bot.inset(8), f_sm, p),
        2 => draw_mixer_panel(ui, st, bot.inset(8), f_sm, p),
        _ => draw_viz_panel(ui, bot.inset(6), f_sm, viz_mode, &bars, &peaks, live_blend, audio_live, elapsed, p),
    }
}

// ── 1:1 Zenith Right Side Panel (Corner Slashes + Diamond Avatar + SDF Dial + Dual Bars) ─

#[allow(clippy::too_many_arguments)]
fn draw_right_rail(
    ui: &mut Ui,
    r: R,
    f_sm: crate::font::Face,
    yr: i32,
    mo: i32,
    dy: i32,
    hr: i32,
    mn: i32,
    sec: i32,
    sec_f: f32,
    dial_img: Option<&Img>,
    p: Pal,
) {
    let meta = host_meta();
    ui.cv.fill(r, p.side_bg);

    // Top-left & bottom-right diagonal corner slashes (matching HubSidePanel)
    let slash_c = p.accent.alpha(0.55);
    for i in 0..=22 {
        ui.cv.fill(R::new(r.x + 12 + i, r.y + 34 - i, 1, 1), slash_c);
        ui.cv.fill(R::new(r.right() - 34 + i, r.bottom() - 12 - i, 1, 1), slash_c);
    }

    let cx = r.x + r.w / 2;
    let bar_w = (r.w - 36).clamp(160, 224);
    let mut y = r.y + 18;

    // Diamond Avatar (or Zenith double-outlined initial emblem)
    let av_sz = 84;
    let av_cy = y + av_sz / 2;
    if let Some(img) = &meta.avatar {
        diamond(ui, cx, av_cy, 43, p.accent.alpha(0.85));
        diamond(ui, cx, av_cy, 41, p.well);
        ui.cv.image(img, cx - av_sz / 2, av_cy - av_sz / 2, 1.0);
        diamond_outline(ui, cx, av_cy, 42, p.accent.alpha(0.85));
    } else {
        diamond(ui, cx, av_cy, 41, p.well);
        diamond_outline(ui, cx, av_cy, 41, p.accent.alpha(0.85));
        diamond_outline(ui, cx, av_cy, 35, p.text.alpha(0.20));
        diamond(ui, cx, av_cy + 39, 3, p.accent);
        ui.cv.text_center(
            ui.f,
            font::px(28),
            R::new(cx - 24, av_cy - 16, 48, 32),
            &meta.initial,
            p.text,
        );
    }
    y += av_sz + 12;

    // user@host + compositor · uptime
    ui.cv.text_center(ui.f, PX, R::new(r.x, y, r.w, 18), &meta.user_host, p.text);
    y += 18;
    let up_secs = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0) as u64;
    let sub_txt = format!("{} · up {}h {}m", meta.compositor, up_secs / 3600, (up_secs / 60) % 60);
    ui.cv.text_center(ui.f, f_sm, R::new(r.x, y, r.w, 16), &sub_txt, p.text_mut);
    y += 22;

    // Divider
    ui.cv.fill(R::new(cx - bar_w / 2, y, bar_w, 1), p.border);
    y += 14;

    // 1:1 Analytical SDF Analog Clock Dial (158x158)
    let dial_sz = DIAL_SZ as i32;
    if let Some(img) = dial_img {
        ui.cv.image(img, cx - dial_sz / 2, y, 1.0);
    }
    y += dial_sz + 14;

    // Digital Clock: "6:34" (32px) + ":31" (14px muted) + "PM" (12px secondary)
    let ampm = if hr >= 12 { "PM" } else { "AM" };
    let h12 = match hr % 12 {
        0 => 12,
        v => v,
    };
    let hm_txt = format!("{h12}:{mn:02}");
    let sec_txt = format!(":{sec:02}");
    let f_big = font::px(32);
    let f_sec = font::px(14);
    let hm_w = ui.f.width(f_big, &hm_txt);
    let sec_w = ui.f.width(f_sec, &sec_txt);
    let am_w = ui.f.width(f_sm, ampm);
    let tot_w = hm_w + 5 + sec_w + 5 + am_w;
    let tx = cx - tot_w / 2;
    ui.cv.text_in(ui.f, f_big, R::new(tx, y, hm_w + 4, 36), &hm_txt, p.text);
    ui.cv.text_in(ui.f, f_sec, R::new(tx + hm_w + 5, y + 13, sec_w + 4, 20), &sec_txt, p.text_mut);
    ui.cv.text_in(ui.f, f_sm, R::new(tx + hm_w + 5 + sec_w + 5, y + 15, am_w + 4, 18), ampm, p.text_dim);
    y += 38;

    // Date line: "Saturday · Dec 12, 2026"
    let wday = weekday_sun0(yr, mo, dy);
    let wname = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][wday];
    let mname = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(mo - 1).clamp(0, 11) as usize];
    let date_txt = format!("{wname} · {mname} {dy}, {yr}");
    ui.cv.text_center(ui.f, PX, R::new(r.x, y, r.w, 18), &date_txt, p.accent);
    y += 20;

    // Week, Day-of-Year, % of Day
    let doy = day_of_year(yr, mo, dy);
    let week = ((doy + 6) / 7).clamp(1, 53);
    let day_prog = ((hr * 3600 + mn * 60 + sec) as f32 / 86_400.0).clamp(0.0, 1.0);
    let min_prog = (sec_f / 60.0).clamp(0.0, 1.0);
    let meta_txt = format!("W{week:02} · D{doy:03} · {}% OF DAY", (day_prog * 100.0) as u8);
    ui.cv.text_center(ui.f, f_sm, R::new(r.x, y, r.w, 16), &meta_txt, p.text_mut);
    y += 22;

    // Dual Progress Bars (Day Bar + Minute Sweep Bar)
    let bx = cx - bar_w / 2;
    let day_fill = ((bar_w as f32 * day_prog).round() as i32).clamp(4, bar_w);
    ui.cv.fill(R::new(bx, y, bar_w, 3), p.border);
    ui.cv.fill(R::new(bx, y, day_fill, 3), p.accent);
    y += 6;
    let min_fill = ((bar_w as f32 * min_prog).round() as i32).clamp(3, bar_w);
    ui.cv.fill(R::new(bx, y, min_fill, 2), p.text);
}

// ── Analytical SDF Anti-Aliased Clock Dial (1:1 port of zenith-ui/src/dial.rs) ─

const DIAL_SZ: usize = 158;
const DIAL_S: f32 = DIAL_SZ as f32 / 164.0;
const DIAL_C: f32 = DIAL_SZ as f32 * 0.5;
const DIAL_AA: f32 = 1.15;
const INV_SQRT2: f32 = 0.70710678;

#[inline]
fn sdf_blend(buf: &mut [u8], x: i32, y: i32, rgb: (u8, u8, u8), sa: f32) {
    if x < 0 || y < 0 || x >= DIAL_SZ as i32 || y >= DIAL_SZ as i32 || sa <= 0.002 {
        return;
    }
    let sa = sa.clamp(0.0, 1.0);
    let idx = ((y as usize) * DIAL_SZ + (x as usize)) * 4;
    let da = (buf[idx + 3] as f32) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0001 {
        return;
    }
    let inv = da * (1.0 - sa);
    buf[idx] = ((rgb.0 as f32 * sa + buf[idx] as f32 * inv) / out_a).round().clamp(0.0, 255.0) as u8;
    buf[idx + 1] = ((rgb.1 as f32 * sa + buf[idx + 1] as f32 * inv) / out_a).round().clamp(0.0, 255.0) as u8;
    buf[idx + 2] = ((rgb.2 as f32 * sa + buf[idx + 2] as f32 * inv) / out_a).round().clamp(0.0, 255.0) as u8;
    buf[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn sdf_disc(buf: &mut [u8], cx: f32, cy: f32, r: f32, rgb: (u8, u8, u8), alpha: f32) {
    if alpha <= 0.002 {
        return;
    }
    let pad = r + DIAL_AA + 1.0;
    let x0 = (cx - pad).floor().max(0.0) as i32;
    let x1 = (cx + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let y0 = (cy - pad).floor().max(0.0) as i32;
    let y1 = (cy + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let sd = dx.hypot(dy) - r;
            if sd < DIAL_AA {
                let cov = (0.5 - sd / DIAL_AA).clamp(0.0, 1.0);
                sdf_blend(buf, x, y, rgb, cov * alpha);
            }
        }
    }
}

fn sdf_ring(buf: &mut [u8], cx: f32, cy: f32, r: f32, half_w: f32, rgb: (u8, u8, u8), alpha: f32) {
    if alpha <= 0.002 {
        return;
    }
    let outer = r + half_w + DIAL_AA + 1.0;
    let inner_skip = (r - half_w - DIAL_AA - 1.0).max(0.0);
    let inner_skip2 = inner_skip * inner_skip;
    let outer2 = outer * outer;
    let x0 = (cx - outer).floor().max(0.0) as i32;
    let x1 = (cx + outer).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let y0 = (cy - outer).floor().max(0.0) as i32;
    let y1 = (cy + outer).ceil().min((DIAL_SZ - 1) as f32) as i32;
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        let dy2 = dy * dy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let d2 = dx * dx + dy2;
            if d2 < inner_skip2 || d2 > outer2 {
                continue;
            }
            let sd = (d2.sqrt() - r).abs() - half_w;
            if sd < DIAL_AA {
                let cov = (0.5 - sd / DIAL_AA).clamp(0.0, 1.0);
                sdf_blend(buf, x, y, rgb, cov * alpha);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sdf_rotated_square(
    buf: &mut [u8],
    cx: f32,
    cy: f32,
    half_side: f32,
    deg: f32,
    half_w: f32,
    rgb: (u8, u8, u8),
    alpha: f32,
) {
    if alpha <= 0.002 {
        return;
    }
    let rad = deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let bound = half_side * 1.4142136 + half_w + DIAL_AA + 2.0;
    let x0 = (cx - bound).floor().max(0.0) as i32;
    let x1 = (cx + bound).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let y0 = (cy - bound).floor().max(0.0) as i32;
    let y1 = (cy + bound).ceil().min((DIAL_SZ - 1) as f32) as i32;
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let lx = (dx * cos_a + dy * sin_a).abs() - half_side;
            let ly = (-dx * sin_a + dy * cos_a).abs() - half_side;
            let box_sd = lx.max(ly).min(0.0) + lx.max(0.0).hypot(ly.max(0.0));
            let sd = box_sd.abs() - half_w;
            if sd < DIAL_AA {
                let cov = (0.5 - sd / DIAL_AA).clamp(0.0, 1.0);
                sdf_blend(buf, x, y, rgb, cov * alpha);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sdf_segment(
    buf: &mut [u8],
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    half_w: f32,
    rgb: (u8, u8, u8),
    alpha: f32,
) {
    if alpha <= 0.002 {
        return;
    }
    let pad = half_w + DIAL_AA + 1.0;
    let min_x = (x1.min(x2) - pad).floor().max(0.0) as i32;
    let max_x = (x1.max(x2) + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let min_y = (y1.min(y2) - pad).floor().max(0.0) as i32;
    let max_y = (y1.max(y2) + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let vx = x2 - x1;
    let vy = y2 - y1;
    let len2 = vx * vx + vy * vy;
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let t = if len2 > 1e-6 {
                (((px - x1) * vx + (py - y1) * vy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let sd = (px - (x1 + vx * t)).hypot(py - (y1 + vy * t)) - half_w;
            if sd < DIAL_AA {
                let cov = (0.5 - sd / DIAL_AA).clamp(0.0, 1.0);
                sdf_blend(buf, x, y, rgb, cov * alpha);
            }
        }
    }
}

fn sdf_diamond(buf: &mut [u8], cx: f32, cy: f32, radius: f32, rgb: (u8, u8, u8), alpha: f32) {
    if alpha <= 0.002 {
        return;
    }
    let pad = radius + DIAL_AA + 2.0;
    let x0 = (cx - pad).floor().max(0.0) as i32;
    let x1 = (cx + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    let y0 = (cy - pad).floor().max(0.0) as i32;
    let y1 = (cy + pad).ceil().min((DIAL_SZ - 1) as f32) as i32;
    for y in y0..=y1 {
        let dy = ((y as f32 + 0.5) - cy).abs();
        for x in x0..=x1 {
            let dx = ((x as f32 + 0.5) - cx).abs();
            let sd = (dx + dy - radius) * INV_SQRT2;
            if sd < DIAL_AA {
                let cov = (0.5 - sd / DIAL_AA).clamp(0.0, 1.0);
                sdf_blend(buf, x, y, rgb, cov * alpha);
            }
        }
    }
}

fn render_sdf_dial(
    hr: f32,
    min: f32,
    sec: f32,
    sq_deg: f32,
    is_light: bool,
    ac_rgb: (u8, u8, u8),
    ac_b_rgb: (u8, u8, u8),
) -> Img {
    let mut buf = vec![0u8; DIAL_SZ * DIAL_SZ * 4];
    let hand_pri: (u8, u8, u8) = if is_light { (18, 22, 32) } else { (255, 255, 255) };

    // 1. Subtle dark backdrop + crisp outer & inner rings
    if !is_light {
        sdf_disc(&mut buf, DIAL_C, DIAL_C, 75.0 * DIAL_S, (0, 0, 0), 0.55);
    }
    sdf_ring(&mut buf, DIAL_C, DIAL_C, 75.0 * DIAL_S, 0.72 * DIAL_S, ac_rgb, 0.54);
    sdf_ring(&mut buf, DIAL_C, DIAL_C, 55.0 * DIAL_S, 0.52 * DIAL_S, hand_pri, 0.16);

    // 2. Smoothly rotating inner square
    sdf_rotated_square(&mut buf, DIAL_C, DIAL_C, 39.0 * DIAL_S, sq_deg, 0.55 * DIAL_S, ac_b_rgb, 0.24);

    // 3. 8 non-cardinal hour ticks
    for i in 0..12 {
        if i % 3 == 0 {
            continue;
        }
        let ang = (i as f32 * 30.0).to_radians();
        let (sa, ca) = (ang.sin(), ang.cos());
        sdf_segment(
            &mut buf,
            DIAL_C + 62.0 * DIAL_S * sa,
            DIAL_C - 62.0 * DIAL_S * ca,
            DIAL_C + 69.5 * DIAL_S * sa,
            DIAL_C - 69.5 * DIAL_S * ca,
            0.72 * DIAL_S,
            hand_pri,
            0.38,
        );
    }

    // 4. 4 Cardinal Accent Diamonds (12, 3, 6, 9)
    let card_r = 66.8 * DIAL_S;
    let d_sz = 3.8 * DIAL_S;
    sdf_diamond(&mut buf, DIAL_C, DIAL_C - card_r, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C + card_r, DIAL_C, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C, DIAL_C + card_r, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C - card_r, DIAL_C, d_sz, ac_b_rgb, 0.96);

    // 5. Hour Hand
    let hr_ang = (hr * 30.0).to_radians();
    sdf_segment(
        &mut buf,
        DIAL_C,
        DIAL_C,
        DIAL_C + 38.0 * DIAL_S * hr_ang.sin(),
        DIAL_C - 38.0 * DIAL_S * hr_ang.cos(),
        1.45 * DIAL_S,
        hand_pri,
        0.96,
    );

    // 6. Minute Hand
    let min_ang = (min * 6.0).to_radians();
    sdf_segment(
        &mut buf,
        DIAL_C,
        DIAL_C,
        DIAL_C + 52.0 * DIAL_S * min_ang.sin(),
        DIAL_C - 52.0 * DIAL_S * min_ang.cos(),
        1.02 * DIAL_S,
        ac_b_rgb,
        0.96,
    );

    // 7. Second Hand + Crisp Tip Dot
    let sec_ang = (sec * 6.0).to_radians();
    let (ss, sc) = (sec_ang.sin(), sec_ang.cos());
    sdf_segment(
        &mut buf,
        DIAL_C - 10.0 * DIAL_S * ss,
        DIAL_C + 10.0 * DIAL_S * sc,
        DIAL_C + 59.0 * DIAL_S * ss,
        DIAL_C - 59.0 * DIAL_S * sc,
        0.64 * DIAL_S,
        ac_b_rgb,
        0.90,
    );
    sdf_disc(
        &mut buf,
        DIAL_C + 59.5 * DIAL_S * ss,
        DIAL_C - 59.5 * DIAL_S * sc,
        2.25 * DIAL_S,
        hand_pri,
        0.98,
    );

    // 8. Center Diamond Pivot
    sdf_diamond(&mut buf, DIAL_C, DIAL_C, 5.5 * DIAL_S, ac_b_rgb, 0.98);
    sdf_diamond(&mut buf, DIAL_C, DIAL_C, 3.8 * DIAL_S, hand_pri, 0.98);

    let rgba = image::RgbaImage::from_raw(DIAL_SZ as u32, DIAL_SZ as u32, buf).unwrap();
    crate::icons::from_rgba(&rgba)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn day_of_year(y: i32, m: i32, d: i32) -> i32 {
    let mdays = [31, if is_leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut sum = d;
    for idx in 0..(m - 1).clamp(0, 11) as usize {
        sum += mdays[idx];
    }
    sum
}

/// Sakamoto's algorithm: returns 0 = Sunday .. 6 = Saturday
fn weekday_sun0(mut y: i32, m: i32, d: i32) -> usize {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if m < 3 {
        y -= 1;
    }
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1).clamp(0, 11) as usize] + d).rem_euclid(7)) as usize
}

// ── Left Sound Pane Sections ────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn draw_album_box(
    ui: &mut Ui,
    st: &State,
    r: R,
    prog: f32,
    prog_pct: u8,
    play_p: f32,
    audio_live: bool,
    elapsed: f32,
    p: Pal,
) {
    ui.cv.fill(r, p.well);
    let tr = r.inset(4);
    ui.cv.outline(tr, p.border, 1);

    let side = tr.w.max(1);
    let perim = side * 4;
    let lit = (perim as f32 * prog).round() as i32;
    if lit > 0 || play_p > 0.04 {
        let col = p.accent.alpha(0.75 + 0.25 * play_p);
        let top_w = lit.min(side);
        if top_w > 0 {
            ui.cv.fill(R::new(tr.x, tr.y, top_w, 2), col);
        }
        let right_h = (lit - side).clamp(0, side);
        if right_h > 0 {
            ui.cv.fill(R::new(tr.right() - 2, tr.y, 2, right_h), col);
        }
        let bot_w = (lit - side * 2).clamp(0, side);
        if bot_w > 0 {
            ui.cv.fill(R::new(tr.right() - bot_w, tr.bottom() - 2, bot_w, 2), col);
        }
        let left_h = (lit - side * 3).clamp(0, side);
        if left_h > 0 {
            ui.cv.fill(R::new(tr.x, tr.bottom() - left_h, 2, left_h), col);
        }
        let (tx, ty) = if lit <= side {
            (tr.x + lit, tr.y)
        } else if lit <= side * 2 {
            (tr.right() - 1, tr.y + (lit - side))
        } else if lit <= side * 3 {
            (tr.right() - (lit - side * 2), tr.bottom() - 1)
        } else {
            (tr.x, tr.bottom() - (lit - side * 3))
        };
        let pulse = 0.85 + 0.15 * play_p * (0.5 + 0.5 * (elapsed * 4.8).sin());
        diamond(ui, tx, ty, (5.5 * pulse).round() as i32, col.alpha(0.28));
        diamond(ui, tx, ty, (3.4 * pulse).round() as i32, col);
        diamond(ui, tx, ty, 1, C::hex(0xffffff));
    }

    let art_r = r.inset(11);
    let art = st.art.get(&st.media.art).cloned().flatten();
    match &art {
        Some(img) => {
            ui.cv.image_scaled(img, art_r, 1.0);
        }
        None => {
            ui.cv.fill(art_r, p.card);
            diamond(ui, art_r.x + art_r.w / 2, art_r.cy(), 30, p.accent.alpha(0.14));
            ui.cv.icon_in("music", R::new(art_r.x, art_r.y - 8, art_r.w, art_r.h), 3, p.accent);
            ui.cv.text_center(
                ui.f,
                font::px(12),
                R::new(art_r.x, art_r.cy() + 14, art_r.w, 16),
                if audio_live || play_p > 0.2 { "LIVE" } else { "IDLE" },
                p.text_mut,
            );
        }
    }

    let badge = R::new(art_r.right() - 40, art_r.bottom() - 21, 36, 17);
    ui.cv.pxbox(badge, &BoxStyle::new(p.well.alpha(0.90), p.accent_rim));
    let pct_s = format!("{prog_pct}%");
    ui.cv.text_center(ui.f, font::px(12), badge, &pct_s, p.text);
}

#[allow(clippy::too_many_arguments)]
fn draw_mid_controls(
    ui: &mut Ui,
    st: &State,
    r: R,
    f_sm: crate::font::Face,
    f_title: crate::font::Face,
    live_pos: f64,
    prog: f32,
    is_playing: bool,
    play_p: f32,
    shuffle: bool,
    loop_on: bool,
    p: Pal,
) {
    let m = &st.media;
    let mut y = r.y;

    let dot_c = p.text_mut.lerp(p.ok, play_p);
    ui.cv.fill(R::new(r.x, y + 5, 6, 6), dot_c);
    let player_up = if m.player.is_empty() {
        "MPRIS".to_string()
    } else {
        m.player.to_ascii_uppercase()
    };
    let status_lbl = format!("{}  ·  {}", if is_playing { "NOW PLAYING" } else { "PAUSED" }, player_up);
    ui.cv.text_in(ui.f, f_sm, R::new(r.x + 12, y, r.w - 12, 16), &status_lbl, p.text_mut);
    y += 20;

    let title = if m.title.is_empty() {
        "No Media Playing".to_string()
    } else {
        trunc(&m.title, 28)
    };
    ui.cv.text_in(ui.f, f_title, R::new(r.x, y, r.w, 28), &title, p.text);
    y += 30;

    let artist = if m.artist.is_empty() {
        "PLAY AUDIO IN ANY MPRIS APP".to_string()
    } else {
        trunc(&m.artist, 34)
    };
    ui.cv.text_in(ui.f, PX, R::new(r.x, y, r.w, 18), &artist, p.accent);
    y += 26;

    // Transport buttons
    let bh = 30;
    let mut bx = r.x;
    flat_btn(ui, R::new(bx, y, 30, bh), "", "prev", false, false, Act::MediaPrev, p);
    bx += 36;
    flat_btn_blend(
        ui,
        R::new(bx, y, 92, bh),
        if is_playing { "Pause" } else { "Play" },
        if is_playing { "pause" } else { "play" },
        play_p,
        Act::MediaPlay,
        p,
    );
    bx += 98;
    flat_btn(ui, R::new(bx, y, 30, bh), "", "next", false, false, Act::MediaNext, p);
    bx += 36;

    let sh_r = R::new(bx, y, 30, bh);
    let sh_fg = flat_btn_frame(ui, sh_r, shuffle, false, Act::XiniShuffle, p);
    glyph_shuffle(ui, sh_r, sh_fg);
    bx += 36;

    let lp_r = R::new(bx, y, 30, bh);
    let lp_fg = flat_btn_frame(ui, lp_r, loop_on, false, Act::XiniLoop, p);
    glyph_repeat(ui, lp_r, lp_fg);

    // Timeline
    let ty = (r.bottom() - 36).max(y + bh + 12);
    ui.cv.text_in(ui.f, f_sm, R::new(r.x, ty, 100, 15), "TIMELINE", p.text_mut);
    let total_s = if m.length > 0.5 {
        yami_px::clock(m.length)
    } else {
        "--:--".into()
    };
    let time_str = format!("{} / {}", yami_px::clock(live_pos), total_s);
    ui.cv.text_right(
        ui.f,
        f_sm,
        R::new(r.x, ty, r.w, 15),
        &time_str,
        if st.seek.is_some() { p.accent } else { p.text },
    );

    let tl_r = R::new(r.x, ty + 16, r.w, 18);
    let hov = ui.hover(tl_r) || st.seek.is_some();
    let pad_x = 6;
    let usable = (tl_r.w - pad_x * 2).max(1);
    let cy = tl_r.cy();
    let head_x = tl_r.x + pad_x + (usable as f32 * prog).round() as i32;
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, usable, 2), if hov { p.text_dim } else { p.border });
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, (head_x - (tl_r.x + pad_x)).max(0), 2), p.accent);
    diamond(ui, head_x, cy + 1, if hov { 6 } else { 5 }, p.accent.alpha(0.32));
    diamond(ui, head_x, cy + 1, if hov { 4 } else { 3 }, C::hex(0xffffff));
    ui.zone(tl_r, Act::MediaSeek, Cur::Pointer);
}

#[allow(clippy::too_many_arguments)]
fn draw_spectrum_col(
    ui: &mut Ui,
    r: R,
    bars: &[f32; audio::BANDS],
    live_blend: f32,
    audio_live: bool,
    sink_name: &str,
    a: &audio::AudioState,
    p: Pal,
) {
    let f_sm = font::px(12);
    ui.cv.text_in(ui.f, f_sm, R::new(r.x, r.y, 96, 16), "SPECTRUM", p.text_mut);
    ui.cv.text_right(
        ui.f,
        f_sm,
        R::new(r.x, r.y, r.w, 16),
        if audio_live { "SYNC" } else if live_blend > 0.05 { "LIVE" } else { "IDLE" },
        p.text_mut.lerp(p.accent, live_blend),
    );

    let well = R::new(r.x, r.y + 22, r.w, (r.h - 44).max(80));
    ui.cv.pxbox(well, &BoxStyle::new(p.well, p.border));
    let mid_y = well.cy();
    ui.cv.fill(R::new(well.x + 6, mid_y, well.w - 12, 1), p.border.alpha(0.6));

    let spec_n = 20usize;
    let inner_w = (well.w - 14).max(20) as f32;
    let step = inner_w / spec_n as f32;
    let max_h = (well.h - 14).max(12) as f32;
    for i in 0..spec_n {
        let src = (i * (audio::BANDS - 1)) / (spec_n - 1);
        let lvl = bars[src];
        let f = i as f32 / (spec_n - 1) as f32;
        let idle_h = 8.0 + 10.0 * (f * std::f32::consts::PI).sin();
        let live_h = (10.0 + lvl * (max_h - 14.0)).clamp(8.0, max_h);
        let h = (idle_h + (live_h - idle_h) * live_blend).round() as i32;
        let x = well.x + 8 + (i as f32 * step).round() as i32;
        let y = mid_y - h / 2;
        let alpha = (0.28 + (0.20 + 0.52 * lvl) * live_blend).clamp(0.25, 1.0);
        ui.cv.fill(R::new(x, y, 4, h.max(2)), p.accent.alpha(alpha));
    }

    let foot_y = well.bottom() + 6;
    let sink_s = trunc(sink_name, 14);
    ui.cv.text_in(ui.f, f_sm, R::new(r.x, foot_y, r.w - 48, 16), &sink_s, p.text_mut);
    let v_txt = if a.muted {
        "MUTE".to_string()
    } else {
        format!("{}%", (a.volume * 100.0).round() as i32)
    };
    ui.cv.text_right(
        ui.f,
        f_sm,
        R::new(r.x, foot_y, r.w, 16),
        &v_txt,
        if a.muted { p.danger } else { p.accent },
    );
}

fn draw_orb_slider(ui: &mut Ui, r: R, v: f32, act: Act, p: Pal) {
    let hov = ui.hover(r);
    let pad = 6;
    let usable = (r.w - pad * 2).max(1);
    let cy = r.cy();
    let filled = (usable as f32 * v.clamp(0.0, 1.0)).round() as i32;
    let hx = r.x + pad + filled;
    ui.cv.fill(R::new(r.x + pad, cy, usable, 2), if hov { p.text_dim } else { p.border });
    ui.cv.fill(R::new(r.x + pad, cy, filled, 2), p.accent);
    diamond(ui, hx, cy + 1, if hov { 6 } else { 5 }, p.accent.alpha(0.32));
    diamond(ui, hx, cy + 1, if hov { 4 } else { 3 }, C::hex(0xffffff));
    ui.zone(r, act, Cur::Pointer);
}

fn draw_players_row(ui: &mut Ui, st: &State, r: R, f_sm: crate::font::Face, panel: u8, p: Pal) {
    let m = &st.media;
    let a = &st.audio;

    let mix_lbl = if a.streams.is_empty() {
        "App Mixer".to_string()
    } else {
        format!("App Mixer ({})", a.streams.len())
    };
    let mix_w = ui.f.width(f_sm, &mix_lbl) + 34;
    let dev_w = ui.f.width(f_sm, "Devices") + 34;
    let mic_w = 28;

    let mix_r = R::new(r.right() - mix_w, r.y, mix_w, r.h);
    let dev_r = R::new(mix_r.x - 6 - dev_w, r.y, dev_w, r.h);
    let mic_r = R::new(dev_r.x - 6 - mic_w, r.y, mic_w, r.h);

    flat_btn(
        ui,
        mic_r,
        "",
        if a.mic_muted { "mute" } else { "mic" },
        false,
        a.mic_muted,
        Act::MicMute,
        p,
    );
    draw_drawer_chip(ui, dev_r, "Devices", "speaker", panel == 1, Act::XiniPanel(1), f_sm, p);
    draw_drawer_chip(ui, mix_r, &mix_lbl, "menu", panel == 2, Act::XiniPanel(2), f_sm, p);

    let limit_x = mic_r.x - 8;
    let mut x = r.x;
    let pl_lbl_w = ui.cv.text_in(ui.f, f_sm, R::new(x, r.y, 70, r.h), "PLAYERS:", p.text_mut);
    x += pl_lbl_w + 8;

    let list: Vec<(String, String)> = if st.players.is_empty() {
        if m.player.is_empty() {
            vec![]
        } else {
            vec![(m.inst.clone(), m.player.clone())]
        }
    } else {
        st.players
            .iter()
            .take(4)
            .map(|pl| (pl.inst.clone(), pl.player.clone()))
            .collect()
    };

    for (inst, pname) in list {
        let disp = cap_first(&trunc(&pname, 12));
        let pw = ui.f.width(f_sm, &disp) + 18;
        if x + pw > limit_x {
            break;
        }
        let active = inst == m.inst;
        let pr = R::new(x, r.y, pw, r.h);
        let fg = flat_btn_frame(ui, pr, active, false, Act::XiniPlayer(inst), p);
        ui.cv.text_center(ui.f, f_sm, pr, &disp, fg);
        x += pw + 6;
    }

    if !m.inst.is_empty() {
        let qlbl = format!("× Quit {}", trunc(&m.player, 10));
        let qw = ui.f.width(f_sm, &qlbl) + 16;
        if x + qw <= limit_x {
            let qr = R::new(x, r.y, qw, r.h);
            let hov = ui.hover(qr);
            ui.cv.pxbox(
                qr,
                &BoxStyle::new(
                    if hov { p.danger.alpha(0.18) } else { p.card },
                    if hov { p.danger } else { p.border },
                ),
            );
            ui.cv.text_center(ui.f, f_sm, qr, &qlbl, p.danger);
            ui.zone(qr, Act::XiniQuit(m.inst.clone()), Cur::Pointer);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_drawer_chip(ui: &mut Ui, r: R, lbl: &str, icon: &str, active: bool, act: Act, f_sm: crate::font::Face, p: Pal) {
    let fg = flat_btn_frame(ui, r, active, false, act, p);
    ui.cv.icon(icon, r.x + 6, r.cy() - 7, 2, if active { fg } else { p.accent });
    ui.cv.text_in(ui.f, f_sm, R::new(r.x + 23, r.y, r.w - 36, r.h), lbl, fg);
    let chv = if active { "v" } else { "^" };
    ui.cv.text_right(ui.f, f_sm, R::new(r.x, r.y, r.w - 6, r.h), chv, if active { fg } else { p.text_mut });
}

#[allow(clippy::too_many_arguments)]
fn draw_viz_panel(
    ui: &mut Ui,
    r: R,
    f_sm: crate::font::Face,
    mode: u8,
    bars: &[f32; audio::BANDS],
    peaks: &[f32; audio::BANDS],
    live_blend: f32,
    audio_live: bool,
    elapsed: f32,
    p: Pal,
) {
    let hdr_h = 22;
    diamond(ui, r.x + 6, r.y + hdr_h / 2, 3, p.accent);
    let mode_name = match mode {
        0 => "BLOCKY",
        1 => "WAVEFORM",
        2 => "MIRROR",
        _ => "SPECTRUM BARS",
    };
    let status = if audio_live { "SYNC" } else if live_blend > 0.05 { "LIVE" } else { "IDLE" };
    let hdr_txt = format!("{mode_name}  ·  {status}");
    ui.cv.text_in(
        ui.f,
        f_sm,
        R::new(r.x + 16, r.y, 240, hdr_h),
        &hdr_txt,
        p.text_mut.lerp(p.text_dim, live_blend),
    );

    let labels = ["Blocks", "Wave", "Mirror", "Bars"];
    let widths: Vec<i32> = labels.iter().map(|l| ui.f.width(f_sm, l) + 14).collect();
    let total_w: i32 = widths.iter().sum();
    let grp = R::new(r.right() - total_w, r.y, total_w, hdr_h);
    ui.cv.pxbox(grp, &BoxStyle::new(p.well, p.border));
    let mut mx = grp.x;
    for (idx, (lbl, bw)) in labels.iter().zip(widths.iter()).enumerate() {
        let br = R::new(mx, grp.y, *bw, grp.h);
        let active = mode == idx as u8;
        let hov = ui.hover(br);
        if active {
            ui.cv.fill(br.inset(1), p.inv_bg);
        } else if hov {
            ui.cv.fill(br.inset(1), p.hov);
        }
        ui.cv.text_center(ui.f, f_sm, br, lbl, if active { p.inv_fg } else { p.text_dim });
        ui.zone(br, Act::XiniVizMode(idx as u8), Cur::Pointer);
        mx += *bw;
    }

    let vr = R::new(r.x, r.y + hdr_h + 6, r.w, (r.h - hdr_h - 6).max(26));
    let n = audio::BANDS;
    let is_live = live_blend > 0.03;

    match mode {
        0 => {
            let rows = 5usize;
            let step_x = vr.w as f32 / n as f32;
            let step_y = vr.h as f32 / rows as f32;
            for col in 0..n {
                let raw = bars[col] * live_blend;
                let active_rows = if is_live && raw > 0.04 {
                    ((raw * rows as f32).ceil() as usize).clamp(1, rows)
                } else {
                    0
                };
                let pk_row = if is_live {
                    ((peaks[col] * live_blend * rows as f32).ceil() as usize).min(rows)
                } else {
                    0
                };
                for row in 0..rows {
                    let from_bot = rows - row;
                    let lit = from_bot <= active_rows;
                    let cap = is_live && (from_bot == active_rows && active_rows >= 4 || (pk_row > active_rows && from_bot == pk_row));
                    let x = vr.x + (col as f32 * step_x).round() as i32 + 1;
                    let y = vr.y + (row as f32 * step_y).round() as i32 + 1;
                    let bw = (step_x - 3.5).max(5.0) as i32;
                    let bh = (step_y - 2.5).max(3.0) as i32;
                    let col_c = if cap {
                        p.accent
                    } else if lit {
                        p.accent.alpha(0.55 + 0.35 * (from_bot as f32 / rows as f32))
                    } else if from_bot == 1 {
                        p.accent.alpha(0.26)
                    } else {
                        p.border.alpha(0.30)
                    };
                    ui.cv.fill(R::new(x, y, bw, bh), col_c);
                }
            }
        }
        1 => {
            let base_y = vr.bottom() - 2;
            ui.cv.fill(R::new(vr.x, base_y, vr.w, 1), p.border);
            let cols = (vr.w / 2).max(1);
            for cx in 0..cols {
                let frac = cx as f32 / (cols - 1).max(1) as f32;
                let env = (frac * std::f32::consts::PI).sin().powf(0.45);
                let fi = frac * (n - 1) as f32;
                let i0 = (fi.floor() as usize).min(n - 1);
                let i1 = (i0 + 1).min(n - 1);
                let t_lerp = fi - i0 as f32;
                let b = bars[i0] + (bars[i1] - bars[i0]) * t_lerp;
                let idle_v = 0.08 * env * (0.5 + 0.5 * (elapsed * 1.8 + frac * 6.0).sin());
                let ripple = 0.06 * (elapsed * 7.0 + frac * 14.0).sin() * (0.3 + b);
                let live_v = ((b * 0.94 + ripple) * env).clamp(0.0, 1.0);
                let v = idle_v + (live_v - idle_v) * live_blend;
                let h = ((v * (vr.h - 4) as f32).round() as i32).max(2);
                let x = vr.x + cx * 2;
                ui.cv.fill(R::new(x, base_y - h, 2, h), p.accent.alpha(0.14 + 0.14 * live_blend));
                ui.cv.fill(R::new(x, base_y - h, 2, 2), p.accent.alpha(0.45 + 0.55 * live_blend));
            }
        }
        2 => {
            let mid_y = vr.cy();
            ui.cv.fill(R::new(vr.x, mid_y, vr.w, 1), p.border);
            let step = vr.w as f32 / n as f32;
            for (i, &lvl) in bars.iter().enumerate() {
                let h = (4.0 + lvl * (vr.h - 6) as f32 * live_blend).round() as i32;
                let x = vr.x + (i as f32 * step).round() as i32 + 2;
                let w = (step - 5.0).max(4.0) as i32;
                let col = p.accent.alpha(0.24 + (0.20 + 0.56 * lvl) * live_blend);
                ui.cv.fill(R::new(x, mid_y - h / 2, w, h.max(2)), col);
            }
        }
        _ => {
            let step = vr.w as f32 / n as f32;
            let base_y = vr.bottom() - 1;
            for i in 0..n {
                let lvl = 0.07 + (bars[i] - 0.07) * live_blend;
                let h = ((lvl * (vr.h - 5) as f32).round() as i32).clamp(3, vr.h - 4);
                let x = vr.x + (i as f32 * step).round() as i32 + 2;
                let w = (step - 4.5).max(4.0) as i32;
                ui.cv.fill(
                    R::new(x, base_y - h, w, h),
                    p.accent.alpha(0.24 + (0.24 + 0.50 * lvl) * live_blend),
                );
                let pk = peaks[i] * live_blend;
                if is_live && pk > 0.08 {
                    let ph = ((pk * (vr.h - 5) as f32).round() as i32).clamp(3, vr.h - 4);
                    ui.cv.fill(R::new(x, (base_y - ph - 3).max(vr.y), w, 2), C::hex(0xffffff));
                }
            }
        }
    }
}

fn draw_devices_panel(ui: &mut Ui, st: &State, r: R, f_sm: crate::font::Face, p: Pal) {
    let a = &st.audio;
    let gap = 12;
    let col_w = (r.w - gap) / 2;
    let left = R::new(r.x, r.y, col_w, r.h);
    let right = R::new(r.x + col_w + gap, r.y, col_w, r.h);

    draw_dev_col(ui, st, left, "OUTPUT DEVICES", &a.sinks, &a.sink, "speaker", Act::Sink, f_sm, p);
    draw_dev_col(ui, st, right, "INPUT DEVICES", &a.sources, &a.source, "mic", Act::Source, f_sm, p);
}

#[allow(clippy::too_many_arguments)]
fn draw_dev_col(
    ui: &mut Ui,
    st: &State,
    r: R,
    title: &str,
    list: &[audio::Dev],
    cur: &str,
    icon: &str,
    act: fn(String) -> Act,
    f_sm: crate::font::Face,
    p: Pal,
) {
    ui.cv.text_in(ui.f, f_sm, R::new(r.x, r.y, r.w, 16), title, p.accent);
    let mut y = r.y + 22;
    ui.cv.push_clip(R::new(r.x, y, r.w, (r.bottom() - y).max(0)));
    if list.is_empty() {
        ui.cv.text_in(ui.f, PX, R::new(r.x, y + 6, r.w, 20), "No PipeWire devices found", p.text_mut);
    } else {
        for d in list.iter().take(4) {
            if y + 26 > r.bottom() {
                break;
            }
            let rr = R::new(r.x, y, r.w, 26);
            let active = d.name == cur;
            let hov = ui.hover(rr);
            ui.cv.pxbox(
                rr,
                &BoxStyle::new(
                    if active || hov { p.hov } else { p.well },
                    if active { p.ok } else if hov { p.accent } else { p.border },
                ),
            );
            ui.cv.icon(
                if active { "check" } else { icon },
                rr.x + 8,
                rr.cy() - 7,
                2,
                if active { p.ok } else { p.text_mut },
            );
            let lbl = trunc(&audio::label(&st.set, d), 28);
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(rr.x + 28, rr.y, rr.w - 34, rr.h),
                &lbl,
                if active { p.text } else { p.text_dim },
            );
            ui.zone(rr, act(d.name.clone()), Cur::Pointer);
            y += 30;
        }
    }
    ui.cv.pop_clip();
}

fn draw_mixer_panel(ui: &mut Ui, st: &State, r: R, f_sm: crate::font::Face, p: Pal) {
    let a = &st.audio;
    ui.cv.text_in(ui.f, f_sm, R::new(r.x, r.y, 260, 18), "APP MIXER  ·  ACTIVE STREAMS", p.accent);
    let back_w = ui.f.width(f_sm, "BACK TO VISUALIZER") + 16;
    let back_r = R::new(r.right() - back_w, r.y - 1, back_w, 20);
    let bfg = flat_btn_frame(ui, back_r, false, false, Act::XiniPanel(0), p);
    ui.cv.text_center(ui.f, f_sm, back_r, "BACK TO VISUALIZER", bfg);

    let mut y = r.y + 24;
    ui.cv.push_clip(R::new(r.x, y, r.w, (r.bottom() - y).max(0)));
    if a.streams.is_empty() {
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(r.x, y + 20, r.w, 24),
            "No active app audio streams playing right now.",
            p.text_mut,
        );
    } else {
        for s in a.streams.iter().take(4) {
            if y + 32 > r.bottom() {
                break;
            }
            let rr = R::new(r.x, y, r.w, 30);
            ui.cv.pxbox(rr, &BoxStyle::new(p.well, p.border));

            let mr = R::new(rr.x + 4, rr.y + 3, 24, 24);
            flat_btn(ui, mr, "", if s.muted { "mute" } else { "speaker" }, false, s.muted, Act::AppMute(s.idx), p);

            let name = if s.title.is_empty() || s.title == s.app {
                trunc(&s.app, 18)
            } else {
                trunc(&format!("{} · {}", s.app, s.title), 20)
            };
            ui.cv.text_in(ui.f, PX, R::new(mr.right() + 8, rr.y, 155, rr.h), &name, p.text);

            let pct_r = R::new(rr.right() - 44, rr.y, 40, rr.h);
            let pct = (s.vol * 100.0).round() as i32;
            let pct_txt = if s.muted { "MUTE".to_string() } else { format!("{pct}%") };
            ui.cv.text_right(
                ui.f,
                f_sm,
                pct_r,
                &pct_txt,
                if s.muted { p.danger } else { p.accent },
            );

            let plus_r = R::new(pct_r.x - 28, rr.y + 4, 24, 22);
            let pfg = flat_btn_frame(ui, plus_r, false, false, Act::XiniStreamStep(s.idx, 10), p);
            ui.cv.text_center(ui.f, PX, plus_r, "+", pfg);

            let minus_x = mr.right() + 170;
            let minus_r = R::new(minus_x, rr.y + 4, 24, 22);
            let mfg = flat_btn_frame(ui, minus_r, false, false, Act::XiniStreamStep(s.idx, -10), p);
            ui.cv.text_center(ui.f, PX, minus_r, "-", mfg);

            let bar_r = R::new(minus_r.right() + 8, rr.y + 6, (plus_r.x - 8 - (minus_r.right() + 8)).max(40), 18);
            draw_orb_slider(
                ui,
                bar_r,
                if s.muted { 0.0 } else { (s.vol as f32).clamp(0.0, 1.0) },
                Act::AppVol(s.idx),
                p,
            );

            y += 34;
        }
    }
    ui.cv.pop_clip();
}

// ── Minimal Flat Primitives ─────────────────────────────────────────────────

fn flat_btn_frame(ui: &mut Ui, r: R, active: bool, danger: bool, act: Act, p: Pal) -> C {
    let hov = ui.hover(r);
    let prs = hov && ui.down;
    let bg = if active {
        p.inv_bg
    } else if danger && hov {
        p.danger.alpha(0.18)
    } else if prs {
        p.press
    } else if hov {
        p.hov
    } else {
        p.card
    };
    let bc = if active {
        p.inv_bg
    } else if danger {
        p.danger
    } else if hov || prs {
        p.accent
    } else {
        p.accent_rim
    };
    ui.cv.pxbox(r, &BoxStyle::new(bg, bc));
    ui.zone(r, act, Cur::Pointer);
    if active {
        p.inv_fg
    } else if danger {
        p.danger
    } else {
        p.text
    }
}

#[allow(clippy::too_many_arguments)]
fn flat_btn(ui: &mut Ui, r: R, lbl: &str, icon: &str, active: bool, danger: bool, act: Act, p: Pal) {
    let fg = flat_btn_frame(ui, r, active, danger, act, p);
    let tw = if lbl.is_empty() { 0 } else { ui.f.width(PX, lbl) };
    let iw = if icon.is_empty() { 0 } else { 14 };
    let gap = if tw > 0 && iw > 0 { 6 } else { 0 };
    let mut x = r.x + (r.w - (tw + iw + gap)) / 2;
    if iw > 0 {
        ui.cv.icon(icon, x, r.cy() - 7, 2, fg);
        x += iw + gap;
    }
    if tw > 0 {
        ui.cv.text_in(ui.f, PX, R::new(x, r.y, r.right() - x, r.h), lbl, fg);
    }
}

#[allow(clippy::too_many_arguments)]
fn flat_btn_blend(ui: &mut Ui, r: R, lbl: &str, icon: &str, blend: f32, act: Act, p: Pal) {
    let hov = ui.hover(r);
    let prs = hov && ui.down;
    let base_bg = p.card.lerp(p.inv_bg, blend);
    let bg = if blend > 0.5 {
        base_bg
    } else if prs {
        p.press
    } else if hov {
        p.hov
    } else {
        base_bg
    };
    let bc = if hov || prs { p.accent } else { p.accent_rim.lerp(p.inv_bg, blend) };
    let fg = p.text.lerp(p.inv_fg, blend);
    ui.cv.pxbox(r, &BoxStyle::new(bg, bc));
    ui.zone(r, act, Cur::Pointer);

    let tw = if lbl.is_empty() { 0 } else { ui.f.width(PX, lbl) };
    let iw = if icon.is_empty() { 0 } else { 14 };
    let gap = if tw > 0 && iw > 0 { 6 } else { 0 };
    let mut x = r.x + (r.w - (tw + iw + gap)) / 2;
    if iw > 0 {
        ui.cv.icon(icon, x, r.cy() - 7, 2, fg);
        x += iw + gap;
    }
    if tw > 0 {
        ui.cv.text_in(ui.f, PX, R::new(x, r.y, r.right() - x, r.h), lbl, fg);
    }
}

fn diamond(ui: &mut Ui, cx: i32, cy: i32, rad: i32, c: C) {
    for dy in -rad..=rad {
        let span = rad - dy.abs();
        ui.cv.fill(R::new(cx - span, cy + dy, span * 2 + 1, 1), c);
    }
}

fn diamond_outline(ui: &mut Ui, cx: i32, cy: i32, rad: i32, c: C) {
    for dy in -rad..=rad {
        let span = rad - dy.abs();
        ui.cv.fill(R::new(cx - span, cy + dy, 1, 1), c);
        ui.cv.fill(R::new(cx + span, cy + dy, 1, 1), c);
    }
}

fn glyph_shuffle(ui: &mut Ui, r: R, c: C) {
    let (x, y) = (r.x + r.w / 2 - 5, r.cy() - 4);
    ui.cv.fill(R::new(x, y + 1, 4, 2), c);
    ui.cv.fill(R::new(x + 3, y + 3, 4, 2), c);
    ui.cv.fill(R::new(x + 6, y + 5, 4, 2), c);
    ui.cv.fill(R::new(x, y + 5, 4, 2), c);
    ui.cv.fill(R::new(x + 6, y + 1, 4, 2), c);
}

fn glyph_repeat(ui: &mut Ui, r: R, c: C) {
    let (x, y) = (r.x + r.w / 2 - 5, r.cy() - 4);
    ui.cv.fill(R::new(x + 1, y, 8, 2), c);
    ui.cv.fill(R::new(x + 9, y + 2, 2, 4), c);
    ui.cv.fill(R::new(x + 1, y + 6, 8, 2), c);
    ui.cv.fill(R::new(x, y + 2, 2, 4), c);
}

fn trunc(raw: &str, max_c: usize) -> String {
    if raw.chars().count() > max_c {
        let cut: String = raw.chars().take(max_c.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        raw.to_string()
    }
}

fn cap_first(s: &str) -> String {
    let mut ch = s.chars();
    match ch.next() {
        Some(f) => format!("{}{}", f.to_ascii_uppercase(), ch.as_str()),
        None => String::new(),
    }
}
