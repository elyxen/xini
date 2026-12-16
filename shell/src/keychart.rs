// Cute Pink & White Sticker Keybind Chart (Mod + /)
// - Pure Pastel Pink & White die-cut sticker aesthetic (default) + Strawberry Dark toggle pill
// - Optional chibi sticker image slot in header (~/.config/yami/settings-home/{keychart,sticker,chibi}.{png,jpg,webp})
// - Reads live Niri / xini keybinds + custom binds, instant type-to-filter, 0% idle CPU once settled

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Field, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::cell::{Cell, RefCell};
use std::time::Instant;

pub const SIZE: (i32, i32) = (1140, 740);

pub fn size_for_output(ow: i32, oh: i32) -> (i32, i32) {
    if ow <= 0 || oh <= 0 {
        return SIZE;
    }
    let w = (ow * 72 / 100).clamp(840, 1260).min((ow - 36).max(640));
    let h = (oh * 82 / 100).clamp(560, 860).min((oh - 56).max(460));
    (w, h)
}

#[derive(Clone, Copy)]
struct Palette {
    sheet_bg: C,
    sheet_rim: C,
    sheet_bd: C,
    shadow: C,
    head_bg: C,
    card_bg: C,
    card_bd: C,
    tape_bg: C,
    tape_bd: C,
    key_bg: C,
    key_shadow: C,
    key_bd: C,
    key_fg: C,
    ink: C,
    ink_dim: C,
    ink_faint: C,
    accent: C,
    accent_soft: C,
    well_bg: C,
    well_bd: C,
    pill_bg: C,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            sheet_bg: C::hex(0x171115),
            sheet_rim: C::hex(0x2b1c25),
            sheet_bd: C::hex(0x6e3a52),
            shadow: C(0x52000000),
            head_bg: C::hex(0x22171e),
            card_bg: C::hex(0x20161c),
            card_bd: C::hex(0x4c2b3c),
            tape_bg: C::hex(0x321d28),
            tape_bd: C::hex(0x63354b),
            key_bg: C::hex(0x3c2130),
            key_shadow: C::hex(0x1e0f18),
            key_bd: C::hex(0xff8eb6).alpha(0.68),
            key_fg: C::hex(0xffdce9),
            ink: C::hex(0xfceef4),
            ink_dim: C::hex(0xd3b0c0),
            ink_faint: C::hex(0x9a7587),
            accent: C::hex(0xff8eb6),
            accent_soft: C::hex(0xff8eb6).alpha(0.18),
            well_bg: C::hex(0x130d11),
            well_bd: C::hex(0x522e40),
            pill_bg: C::hex(0x2c1b24),
        }
    } else {
        Palette {
            sheet_bg: C::hex(0xfffbfe),
            sheet_rim: C::hex(0xffffff),
            sheet_bd: C::hex(0xffb8d4),
            shadow: C(0x24b85680),
            head_bg: C::hex(0xfff0f6),
            card_bg: C::hex(0xffffff),
            card_bd: C::hex(0xffc9df),
            tape_bg: C::hex(0xffe4ef),
            tape_bd: C::hex(0xffb5d2),
            key_bg: C::hex(0xff8fb7),
            key_shadow: C::hex(0xe26895),
            key_bd: C::hex(0xff77a8),
            key_fg: C::hex(0xffffff),
            ink: C::hex(0x3a2230),
            ink_dim: C::hex(0x7c5368),
            ink_faint: C::hex(0xb0879c),
            accent: C::hex(0xff6b9f),
            accent_soft: C::hex(0xffe0ec),
            well_bg: C::hex(0xfff5f9),
            well_bd: C::hex(0xffc4dc),
            pill_bg: C::hex(0xffeaf2),
        }
    }
}

struct KState {
    dark: bool,
    dark_loaded: bool,
    filter: Field,
    scroll: i32,
    full_h: i32,
    opened_at: Option<Instant>,
    sticker: Option<crate::gfx::Img>,
    sticker_loaded: bool,
}

impl KState {
    const fn new() -> Self {
        Self {
            dark: false,
            dark_loaded: false,
            filter: Field { text: String::new(), cur: 0, all: false },
            scroll: 0,
            full_h: 0,
            opened_at: None,
            sticker: None,
            sticker_loaded: false,
        }
    }
}

thread_local! {
    static KC: RefCell<KState> = const { RefCell::new(KState::new()) };
    static KC_VIEW_H: Cell<i32> = const { Cell::new(520) };
}

fn theme_pref_path() -> std::path::PathBuf {
    crate::config::config_dir().join("yami").join("keychart-theme")
}

fn ensure_theme_loaded(ks: &mut KState) {
    if ks.dark_loaded {
        return;
    }
    ks.dark_loaded = true;
    if let Ok(s) = std::fs::read_to_string(theme_pref_path()) {
        ks.dark = s.trim() == "strawberry";
    }
}

fn load_sticker_img() -> Option<crate::gfx::Img> {
    let dir = crate::settings::settings_home_dir();
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && crate::wall::decodable(p))
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

    let picked = paths.iter().find(|p| {
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        matches!(stem.as_str(), "keychart" | "sticker" | "chibi" | "keys")
    })?;

    let src = image::open(picked).ok()?.to_rgba8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let scale = (96.0 / sw as f32).min(96.0 / sh as f32).min(1.0);
    let nw = ((sw as f32 * scale).round() as u32).clamp(1, 96);
    let nh = ((sh as f32 * scale).round() as u32).clamp(1, 96);
    let out = image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
    Some(crate::icons::from_rgba(&out))
}

pub fn on_open() {
    KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        ensure_theme_loaded(&mut ks);
        ks.filter.clear();
        ks.scroll = 0;
        ks.opened_at = Some(Instant::now());
        if !ks.sticker_loaded {
            ks.sticker = load_sticker_img();
            ks.sticker_loaded = true;
            yami_px::trim_heap();
        }
    });
}

pub fn on_close() {
    KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        ks.filter.clear();
        ks.scroll = 0;
        ks.opened_at = None;
        ks.sticker = None;
        ks.sticker_loaded = false;
        yami_px::trim_heap();
    });
}

pub fn toggle_theme() {
    KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        ensure_theme_loaded(&mut ks);
        ks.dark = !ks.dark;
        let p = theme_pref_path();
        if let Some(par) = p.parent() {
            let _ = std::fs::create_dir_all(par);
        }
        let _ = std::fs::write(p, if ks.dark { "strawberry\n" } else { "pastel\n" });
    });
}

pub fn clear_filter() {
    KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        ks.filter.clear();
        ks.scroll = 0;
    });
}

pub fn scroll_by(delta: i32) {
    let view = KC_VIEW_H.with(|c| c.get()).max(120);
    KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        let max_sc = (ks.full_h - view).max(0);
        ks.scroll = (ks.scroll + delta * 44).clamp(0, max_sc);
    });
}

fn pretty_token(tok: &str) -> &str {
    match tok {
        "Mod" => "Mod",
        "Shift" => "Shift",
        "Ctrl" | "Control" => "Ctrl",
        "Alt" => "Alt",
        "Slash" => "/",
        "Space" => "Space",
        "Escape" => "Esc",
        "Return" => "Enter",
        "BackSpace" => "Bksp",
        "Minus" => "-",
        "Equal" => "+",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Comma" => ",",
        "Period" => ".",
        "Print" => "PrtSc",
        "WheelScrollDown" => "Wheel↓",
        "WheelScrollUp" => "Wheel↑",
        "XF86AudioRaiseVolume" => "Vol+",
        "XF86AudioLowerVolume" => "Vol-",
        "XF86AudioMute" => "Mute",
        "XF86AudioMicMute" => "MicMute",
        "XF86AudioPlay" => "Play",
        "XF86AudioNext" => "Next",
        "XF86AudioPrev" => "Prev",
        "XF86MonBrightnessUp" => "Bri+",
        "XF86MonBrightnessDown" => "Bri-",
        other => other,
    }
}

struct GroupCard {
    title: &'static str,
    icon: &'static str,
    items: Vec<(String, String)>,
}

fn collect_groups(st: &State, q: &str) -> Vec<GroupCard> {
    let ql = q.trim().to_lowercase();
    let toks: Vec<&str> = ql.split_whitespace().collect();
    let matches_q = |cat: &str, key: &str, desc: &str| -> bool {
        if toks.is_empty() {
            return true;
        }
        let hay = format!("{} {} {}", cat, key, desc).to_lowercase();
        toks.iter().all(|t| hay.contains(t))
    };

    let mut shell = Vec::new();
    let mut windows = Vec::new();
    let mut focus = Vec::new();
    let mut workspaces = Vec::new();
    let mut media_shots = Vec::new();
    let mut custom = Vec::new();

    let mut has_ws = false;
    let mut has_to_ws = false;

    for b in crate::keys::BINDS {
        let k = crate::keys::key_of(&st.set, b);
        if k.trim().is_empty() {
            continue;
        }
        if b.id.starts_with("ws-") {
            if !has_ws {
                has_ws = true;
                if matches_q("workspaces", "Mod+1..9", "Focus workspace 1–9") {
                    workspaces.push(("Mod+1..9".to_string(), "Focus workspace 1–9".to_string()));
                }
            }
            continue;
        }
        if b.id.starts_with("to-ws-") {
            if !has_to_ws {
                has_to_ws = true;
                if matches_q("workspaces", "Mod+Shift+1..9", "Move column to workspace 1–9") {
                    workspaces.push(("Mod+Shift+1..9".to_string(), "Move column to workspace 1–9".to_string()));
                }
            }
            continue;
        }
        let desc = crate::keys::title_of(b).to_string();
        match b.cat {
            "shell" => {
                if matches_q("shell", &k, &desc) {
                    shell.push((k, desc));
                }
            }
            "windows" => {
                if matches_q("windows", &k, &desc) {
                    windows.push((k, desc));
                }
            }
            "focus" | "move" => {
                if matches_q("focus move navigation", &k, &desc) {
                    focus.push((k, desc));
                }
            }
            "ws" => {
                if matches_q("workspaces", &k, &desc) {
                    workspaces.push((k, desc));
                }
            }
            "shots" | "media" => {
                if matches_q("screenshots media system", &k, &desc) {
                    media_shots.push((k, desc));
                }
            }
            _ => {}
        }
    }

    for c in &st.set.custom_binds {
        if c.key.trim().is_empty() || c.cmd.trim().is_empty() {
            continue;
        }
        if matches_q("custom", &c.key, &c.cmd) {
            custom.push((c.key.clone(), c.cmd.clone()));
        }
    }

    let mut out = Vec::new();
    for (title, icon, items) in [
        ("Shell & Overlays", "home", shell),
        ("Windows & Layout", "window", windows),
        ("Focus & Move", "grid", focus),
        ("Workspaces", "tile", workspaces),
        ("Shots & Media", "camera", media_shots),
        ("Custom Binds", "bolt", custom),
    ] {
        if !items.is_empty() {
            out.push(GroupCard { title, icon, items });
        }
    }
    out
}

/// Draw cute pixel heart (7x6) using 2px blocks.
fn draw_pixel_heart(ui: &mut Ui, x: i32, y: i32, col: C) {
    const HEART: [&str; 6] = [
        ".##.##.",
        "#######",
        "#######",
        ".#####.",
        "..###..",
        "...#...",
    ];
    for (ry, row) in HEART.iter().enumerate() {
        for (rx, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                ui.cv.fill(R::new(x + rx as i32 * 2, y + ry as i32 * 2, 2, 2), col);
            }
        }
    }
}

/// Draw tactile 3D pink keycap chips for a combo like "Mod+Shift+Slash" and return total width used.
fn draw_keycaps(ui: &mut Ui, x: i32, cy: i32, max_w: i32, combo: &str, p: &Palette) -> i32 {
    let mut cx = x;
    let kh = 20;
    let ky = cy - kh / 2;
    let parts: Vec<&str> = combo.split('+').filter(|s| !s.is_empty()).collect();
    for (i, raw) in parts.iter().enumerate() {
        if i > 0 {
            if cx + 8 > x + max_w {
                break;
            }
            ui.cv.rounded_fill(R::new(cx + 2, cy - 1, 3, 3), 1, p.ink_faint);
            cx += 7;
        }
        let lbl = pretty_token(raw);
        let tw = ui.f.width(PX, lbl);
        let kw = (tw + 12).clamp(20, (x + max_w - cx).max(20));
        if cx + kw > x + max_w {
            break;
        }
        let kr = R::new(cx, ky, kw, kh);
        // 3D bottom lip shadow
        ui.cv.rounded_fill(R::new(kr.x, kr.y + 2, kr.w, kr.h), 4, p.key_shadow);
        // Keycap face + crisp border
        ui.cv.rounded_fill(kr, 4, p.key_bg);
        ui.cv.rounded_outline(kr, 4, 1, p.key_bd);
        ui.cv.text_center(ui.f, PX, kr, lbl, p.key_fg);
        cx += kw + 3;
    }
    cx - x
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let (dark, filter_text, filter_cur, filter_all, scroll, opened_at, has_sticker) = KC.with(|cell| {
        let mut ks = cell.borrow_mut();
        ensure_theme_loaded(&mut ks);
        (
            ks.dark,
            ks.filter.text.clone(),
            ks.filter.cur,
            ks.filter.all,
            ks.scroll,
            ks.opened_at,
            ks.sticker.is_some(),
        )
    });

    let p = palette(dark);
    let anim_on = st.set.anim();
    let speed = st.set.anim_speed.max(0.1);
    let dur_ms = 220.0 * speed;
    let e = if anim_on {
        if let Some(at) = opened_at {
            let el = at.elapsed().as_secs_f32() * 1000.0;
            if el < dur_ms {
                ui.anim = true;
                let t = (el / dur_ms).clamp(0.0, 1.0);
                1.0 - (1.0 - t).powi(3)
            } else {
                1.0
            }
        } else {
            1.0
        }
    } else {
        1.0
    };

    let lift_y = ((1.0 - e) * 14.0).round() as i32;
    let prev_op = ui.cv.opacity;
    ui.cv.opacity *= 0.25 + 0.75 * e;

    // Click outside sheet closes modal
    ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);

    // Outer die-cut sticker sheet
    let fr = R::new(6, 4 + lift_y, (w - 14).max(320), (h - 14).max(260));
    ui.cv.rounded_fill(R::new(fr.x + 2, fr.y + 5, fr.w, fr.h), 6, p.shadow);
    // Thick white die-cut sticker rim
    ui.cv.rounded_fill(fr, 6, p.sheet_rim);
    ui.cv.rounded_fill(fr.inset(3), 4, p.sheet_bg);
    ui.cv.rounded_outline(fr, 6, 2, p.sheet_bd);
    ui.zone(fr, Act::Block, Cur::Default);

    // ── Header Ribbon ────────────────────────────────────────────────────────
    let head = R::new(fr.x + 4, fr.y + 4, fr.w - 8, 64);
    ui.cv.rounded_fill(head, 4, p.head_bg);
    ui.cv.fill(R::new(head.x + 8, head.bottom() - 1, head.w - 16, 1), p.card_bd);

    // Optional Chibi Sticker Badge on left of header
    let st_box = R::new(head.x + 12, head.y + 7, 50, 50);
    ui.cv.rounded_fill(st_box, 6, p.card_bg);
    ui.cv.rounded_outline(st_box, 6, 2, p.sheet_bd);
    if has_sticker {
        KC.with(|cell| {
            let ks = cell.borrow();
            if let Some(im) = ks.sticker.as_ref() {
                let inner = st_box.inset(3);
                ui.cv.push_clip(inner);
                let k = (inner.w as f32 / im.w.max(1) as f32).min(inner.h as f32 / im.h.max(1) as f32);
                let dw = ((im.w as f32 * k).round() as i32).clamp(1, inner.w);
                let dh = ((im.h as f32 * k).round() as i32).clamp(1, inner.h);
                let dx = inner.x + (inner.w - dw) / 2;
                let dy = inner.y + (inner.h - dh) / 2;
                ui.cv.image_scaled(im, R::new(dx, dy, dw, dh), 1.0);
                ui.cv.pop_clip();
            }
        });
    } else {
        draw_pixel_heart(ui, st_box.x + 18, st_box.y + 19, p.accent);
    }

    // Title & cute subtitle
    let tx0 = st_box.right() + 14;
    draw_pixel_heart(ui, tx0, head.y + 16, p.accent);
    ui.cv.text_in(ui.f, PX, R::new(tx0 + 20, head.y + 10, 260, 22), "KEYBIND STICKER CHART", p.ink);
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(tx0, head.y + 34, 340, 20),
        "Mod+/ toggle  ·  type to filter  ·  Tab switch theme",
        p.ink_dim,
    );

    // Right controls: Close button + Pastel / Strawberry Theme Pill + Search Input
    let close_r = R::new(head.right() - 38, head.cy() - 13, 26, 26);
    let cl_hov = ui.hover(close_r);
    ui.cv.rounded_fill(close_r, 4, if cl_hov { p.accent } else { p.pill_bg });
    ui.cv.rounded_outline(close_r, 4, 1, p.card_bd);
    ui.cv.icon_in("close", close_r, 2, if cl_hov { C::hex(0xffffff) } else { p.ink });
    ui.zone(close_r, Act::CloseModal, Cur::Pointer);

    let pill_lbl = if dark { "Strawberry" } else { "Pastel Pink" };
    let pill_w = (ui.f.width(PX, pill_lbl) + 36).clamp(112, 148);
    let pill_r = R::new(close_r.x - 10 - pill_w, head.cy() - 14, pill_w, 28);
    let pl_hov = ui.hover(pill_r);
    ui.cv.rounded_fill(pill_r, 4, if pl_hov { p.accent_soft } else { p.pill_bg });
    ui.cv.rounded_outline(pill_r, 4, 1, if pl_hov { p.accent } else { p.card_bd });
    ui.cv.icon(if dark { "moon" } else { "sun" }, pill_r.x + 9, pill_r.cy() - 7, 2, p.accent);
    ui.cv.text_in(ui.f, PX, R::new(pill_r.x + 28, pill_r.y, pill_r.w - 34, pill_r.h), pill_lbl, p.ink);
    ui.zone(pill_r, Act::SCycle("keychart_theme"), Cur::Pointer);

    // Search Filter Well
    let sr_w = (pill_r.x - (tx0 + 280) - 18).clamp(160, 260);
    let sr_r = R::new(pill_r.x - 12 - sr_w, head.cy() - 14, sr_w, 28);
    ui.cv.rounded_fill(sr_r, 4, p.well_bg);
    ui.cv.rounded_outline(sr_r, 4, 1, if filter_text.is_empty() { p.well_bd } else { p.accent });
    ui.cv.icon("search", sr_r.x + 8, sr_r.cy() - 7, 2, p.accent);
    let clr_w = if filter_text.is_empty() { 0 } else { 22 };
    let in_r = R::new(sr_r.x + 26, sr_r.y, (sr_r.w - 30 - clr_w).max(40), sr_r.h);
    if filter_text.is_empty() {
        ui.cv.text_in(ui.f, PX, in_r, "Filter keys…", p.ink_faint);
    } else {
        let before: String = filter_text.chars().take(filter_cur).collect();
        let bw = ui.f.width(PX, &before);
        let shift = (bw - (in_r.w - 8)).max(0);
        ui.cv.push_clip(in_r);
        let ty = in_r.y + (in_r.h - ui.f.line(PX)) / 2;
        if filter_all {
            let sw = ui.f.width(PX, &filter_text).min(in_r.w);
            ui.cv.rounded_fill(R::new(in_r.x, ty - 1, sw, ui.f.line(PX) + 2), 2, p.accent_soft);
        }
        ui.cv.text(ui.f, PX, in_r.x - shift, ty, &filter_text, p.ink);
        if ui.blink {
            let cx = (in_r.x + bw - shift).clamp(in_r.x, in_r.right() - 2);
            ui.cv.fill(R::new(cx, ty - 1, 2, ui.f.line(PX) + 2), p.accent);
        }
        ui.cv.pop_clip();

        let clr_r = R::new(sr_r.right() - 22, sr_r.cy() - 9, 18, 18);
        ui.cv.icon_in("close", clr_r, 2, p.ink_dim);
        ui.zone(clr_r, Act::SCycle("keychart_clear"), Cur::Pointer);
    }

    // ── Body: 3-Column Masonry of Die-Cut Sticker Cards ──────────────────────
    let body = R::new(fr.x + 16, head.bottom() + 12, fr.w - 32, fr.bottom() - head.bottom() - 24);
    KC_VIEW_H.with(|c| c.set(body.h));

    let groups = collect_groups(st, &filter_text);
    ui.cv.push_clip(body);

    if groups.is_empty() {
        let msg = format!("No shortcuts matching \"{}\"", filter_text.trim());
        ui.cv.text_center(ui.f, PX, body, &msg, p.ink_dim);
        KC.with(|cell| cell.borrow_mut().full_h = body.h);
    } else {
        let cols: usize = if body.w >= 900 { 3 } else { 2 };
        let col_gap = 14;
        let row_gap = 14;
        let col_w = (body.w - col_gap * (cols as i32 - 1)) / cols as i32;
        let mut col_y = vec![0i32; cols];

        for card in &groups {
            let ci = (0..cols).min_by_key(|&c| col_y[c]).unwrap_or(0);
            let cx = body.x + ci as i32 * (col_w + col_gap);
            let card_h = 34 + 10 + card.items.len() as i32 * 28 + 8;
            let cy = body.y + col_y[ci] - scroll;
            let cr = R::new(cx, cy, col_w, card_h);

            // Die-cut sticker card shadow + white body + sakura border
            ui.cv.rounded_fill(R::new(cr.x + 1, cr.y + 3, cr.w, cr.h), 5, p.shadow);
            ui.cv.rounded_fill(cr, 5, p.card_bg);
            ui.cv.rounded_outline(cr, 5, 1, p.card_bd);

            // Pastel pink tape header
            let tape = R::new(cr.x + 1, cr.y + 1, cr.w - 2, 30);
            ui.cv.rounded_fill(tape, 4, p.tape_bg);
            ui.cv.fill(R::new(tape.x, tape.bottom() - 1, tape.w, 1), p.tape_bd);
            ui.cv.icon(card.icon, tape.x + 10, tape.cy() - 7, 2, p.accent);
            ui.cv.text_in(ui.f, PX, R::new(tape.x + 30, tape.y, tape.w - 64, tape.h), card.title, p.ink);
            let cnt = format!("{}", card.items.len());
            ui.cv.text_right(ui.f, PX, R::new(tape.right() - 34, tape.y, 24, tape.h), &cnt, p.ink_dim);

            // Keybind rows
            let mut ry = tape.bottom() + 8;
            let key_col_w = (cr.w * 46 / 100).clamp(112, 168);
            for (k, desc) in &card.items {
                let row_r = R::new(cr.x + 10, ry, cr.w - 20, 26);
                let used = draw_keycaps(ui, row_r.x, row_r.cy(), key_col_w, k, &p);
                let dx = row_r.x + used.max(key_col_w.min(118)) + 8;
                let dw = (row_r.right() - dx).max(40);
                ui.cv.text_in(ui.f, PX, R::new(dx, row_r.y, dw, row_r.h), desc, p.ink);
                ry += 28;
            }

            col_y[ci] += card_h + row_gap;
        }

        let full_h = col_y.into_iter().max().unwrap_or(body.h);
        KC.with(|cell| {
            let mut ks = cell.borrow_mut();
            ks.full_h = full_h;
            let max_sc = (full_h - body.h).max(0);
            if ks.scroll > max_sc {
                ks.scroll = max_sc;
            }
        });
    }

    ui.cv.pop_clip();

    // Subtle pink scrollbar when content overflows
    let (full_h, sc) = KC.with(|cell| {
        let ks = cell.borrow();
        (ks.full_h, ks.scroll)
    });
    if full_h > body.h {
        let sb = R::new(fr.right() - 10, body.y, 4, body.h);
        ui.cv.fill(R::new(sb.x + 1, sb.y, 2, sb.h), p.card_bd);
        let th = (sb.h * body.h / full_h).max(24);
        let ty = sb.y + (sb.h - th) * sc / (full_h - body.h).max(1);
        ui.cv.rounded_fill(R::new(sb.x, ty, 4, th), 2, p.accent);
    }

    ui.cv.opacity = prev_op;
}

impl App {
    pub fn keychart_key(&mut self, e: &KeyEvent) {
        match e.keysym {
            Keysym::Escape => {
                let had_q = KC.with(|cell| !cell.borrow().filter.text.is_empty());
                if had_q {
                    clear_filter();
                    self.dirty(&SKind::Modal);
                } else {
                    self.close_modal();
                }
                return;
            }
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                toggle_theme();
                self.dirty(&SKind::Modal);
                return;
            }
            Keysym::Down | Keysym::Page_Down => {
                scroll_by(if e.keysym == Keysym::Page_Down { 6 } else { 2 });
                self.dirty(&SKind::Modal);
                return;
            }
            Keysym::Up | Keysym::Page_Up => {
                scroll_by(if e.keysym == Keysym::Page_Up { -6 } else { -2 });
                self.dirty(&SKind::Modal);
                return;
            }
            _ => {}
        }

        let mods = self.mods;
        let changed = KC.with(|cell| {
            let mut ks = cell.borrow_mut();
            let before = ks.filter.text.clone();
            App::edit_field(&mut ks.filter, e, &mods);
            if ks.filter.text != before {
                ks.scroll = 0;
                true
            } else {
                false
            }
        });
        if changed {
            self.dirty(&SKind::Modal);
        }
    }
}
