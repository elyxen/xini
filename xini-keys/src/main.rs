// xini-keys: Full-Desktop White Sketched Notebook Chart with Mouse-Drag Page Turn
// - Pure Rust + yami_px + smithay-client-toolkit (zero GTK, zero Python, 0 MB closed RAM, 0% idle CPU)
// - No Prev/Next buttons: drag left/right anywhere on the notebook with mouse to turn pages smoothly
//   (live drag tracking + velocity/threshold snap-complete or spring-back + realistic page-turn shadow)
// - Hand-sketched notebook aesthetic: organic wobbled ink lines, sketched note borders & underlines
//   that animate being drawn on startup (~760ms, then 0% idle CPU)
// - Double-click paper -> Arrange Mode: drag any bind to any note or across pages via left Pages popup
// - Smart Niri KDL parser (keeps Zen Browser & real apps in Page 1 Apps, separates rare Niri ops to Page 2)

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::wlr_layer::{
        Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
        LayerSurfaceConfigure,
    },
    shell::WaylandSurface,
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};
use yami_px::font::{Fonts, PX};
use yami_px::gfx::{Canvas, Img, C, R};
use yami_px::ui::Field;

const EDGE_L: u8 = 1;
const EDGE_R: u8 = 2;
const EDGE_T: u8 = 4;
const EDGE_B: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Close,
    Paper,
    Note(usize),
    NoteTitle(usize),
    NoteTape(usize),
    NoteResize(usize, u8),
    NoteRemove(usize),
    AddNote,
    BindRow(usize, usize),
    ClearFilter,
    PageDrop(usize),
    ResetLayout,
    SettingsBtn,
    SettingsPanel,
    SetThemeLight,
    SetThemeDark,
    SetSizeFull,
    SetSizeMinimal,
    ToggleAccentSync,
}

#[derive(Clone, Copy)]
struct Zone {
    r: R,
    hit: Hit,
}

#[derive(Clone, Copy)]
struct NotebookPalette {
    dim: C,
    outline: C,
    frame_face: C,
    frame_wall_mid: C,
    frame_wall_bot: C,
    frame_bevel_bot: C,
    frame_bevel_right: C,
    frame_rim_hi: C,
    sheet_bg: C,
    sheet_edge: C,
    sheet_edge_dark: C,
    rule_line: C,
    margin_line: C,
    shadow: C,
    note_bg: C,
    note_fold: C,
    note_rule: C,
    tape_bg: C,
    tape_hov: C,
    tape_drag: C,
    tape_hi: C,
    key_top: C,
    key_side: C,
    key_fg: C,
    key_mod: C,
    ink: C,
    ink_dim: C,
    ink_faint: C,
    accent: C,
    accent_soft: C,
}

fn rgb_luma(rgb: u32) -> f32 {
    let r = ((rgb >> 16) & 0xff) as f32;
    let g = ((rgb >> 8) & 0xff) as f32;
    let b = (rgb & 0xff) as f32;
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

fn notebook_palette(dark: bool, synced_accent: Option<u32>) -> NotebookPalette {
    let mut p = if dark {
        NotebookPalette {
            dim: C::hex(0x000000).alpha(0.64),
            outline: C::hex(0x4a5160),
            frame_face: C::hex(0x191c22),
            frame_wall_mid: C::hex(0x111318),
            frame_wall_bot: C::hex(0x08090c),
            frame_bevel_bot: C::hex(0x12151a),
            frame_bevel_right: C::hex(0x14171d),
            frame_rim_hi: C::hex(0x2d323e),
            sheet_bg: C::hex(0x0d0e12),
            sheet_edge: C::hex(0x1b1f27),
            sheet_edge_dark: C::hex(0x2c323f),
            rule_line: C::hex(0x191d26),
            margin_line: C::hex(0x3a242b),
            shadow: C(0x66000000),
            note_bg: C::hex(0x14171d),
            note_fold: C::hex(0x1f242e),
            note_rule: C::hex(0x262c38),
            tape_bg: C::hex(0x3a996a),
            tape_hov: C::hex(0x4bb37e),
            tape_drag: C::hex(0x2d7d55),
            tape_hi: C::hex(0x7be0ad),
            key_top: C::hex(0x20252f),
            key_side: C::hex(0x0b0d11),
            key_fg: C::hex(0xf2f5fa),
            key_mod: C::hex(0x9ca7bd),
            ink: C::hex(0xf0f3f8),
            ink_dim: C::hex(0x9aa3b5),
            ink_faint: C::hex(0x646e82),
            accent: C::hex(0x6ea8fe),
            accent_soft: C::hex(0x1d2b45),
        }
    } else {
        NotebookPalette {
            dim: C::hex(0x0b0c0e).alpha(0.42),
            outline: C::hex(0x262930),
            frame_face: C::hex(0xffffff),
            frame_wall_mid: C::hex(0xe5eaf2),
            frame_wall_bot: C::hex(0xcbd3df),
            frame_bevel_bot: C::hex(0xedf1f7),
            frame_bevel_right: C::hex(0xf0f3f8),
            frame_rim_hi: C::hex(0xffffff),
            sheet_bg: C::hex(0xfcfcfd),
            sheet_edge: C::hex(0xe2e6ec),
            sheet_edge_dark: C::hex(0xc5ccd6),
            rule_line: C::hex(0xdde5f0),
            margin_line: C::hex(0xe3cfd4),
            shadow: C(0x28141824),
            note_bg: C::hex(0xffffff),
            note_fold: C::hex(0xebeff5),
            note_rule: C::hex(0xe2e8f0),
            tape_bg: C::hex(0x78d6a3),
            tape_hov: C::hex(0x8de2b3),
            tape_drag: C::hex(0x5ec990),
            tape_hi: C::hex(0xb8f0d0),
            key_top: C::hex(0xffffff),
            key_side: C::hex(0xd2d8e2),
            key_fg: C::hex(0x1f2328),
            key_mod: C::hex(0x4b5563),
            ink: C::hex(0x1f2328),
            ink_dim: C::hex(0x636b78),
            ink_faint: C::hex(0x98a1ae),
            accent: C::hex(0x2b59c3),
            accent_soft: C::hex(0xe8effc),
        }
    };

    if let Some(rgb) = synced_accent {
        let raw = C::hex(rgb);
        let lum = rgb_luma(rgb);
        if dark {
            let acc = if lum < 0.48 {
                raw.lerp(C::hex(0xffffff), 0.38)
            } else {
                raw
            };
            p.accent = acc;
            p.accent_soft = p.note_bg.lerp(acc, 0.28);
            p.tape_bg = acc.lerp(p.note_bg, 0.20);
            p.tape_hov = acc.lerp(C::hex(0xffffff), 0.18);
            p.tape_drag = acc.lerp(C::hex(0x000000), 0.20);
            p.tape_hi = acc.lerp(C::hex(0xffffff), 0.50);
            p.margin_line = p.sheet_bg.lerp(acc, 0.42);
            p.outline = p.outline.lerp(acc, 0.42);
            // Tint text & keycap text with the synced accent so it never stays flat white!
            p.ink = acc.lerp(C::hex(0xffffff), 0.46);
            p.ink_dim = acc.lerp(C::hex(0x9aa3b5), 0.42);
            p.ink_faint = acc.lerp(C::hex(0x646e82), 0.55);
            p.key_fg = acc.lerp(C::hex(0xffffff), 0.32);
            p.key_mod = acc;
        } else {
            let acc = if lum > 0.64 {
                raw.lerp(C::hex(0x161920), 0.38)
            } else {
                raw
            };
            p.accent = acc;
            p.accent_soft = p.note_bg.lerp(raw, 0.18);
            p.tape_bg = raw.lerp(C::hex(0xffffff), 0.26);
            p.tape_hov = raw.lerp(C::hex(0xffffff), 0.38);
            p.tape_drag = raw.lerp(C::hex(0x000000), 0.12);
            p.tape_hi = raw.lerp(C::hex(0xffffff), 0.70);
            p.margin_line = p.sheet_bg.lerp(raw, 0.42);
            p.outline = p.outline.lerp(acc, 0.34);
            // Rich deep accent-tinted ink & keycap labels in Light mode
            p.ink = acc.lerp(C::hex(0x161820), 0.52);
            p.ink_dim = acc.lerp(C::hex(0x525a66), 0.48);
            p.ink_faint = acc.lerp(C::hex(0x8c95a3), 0.55);
            p.key_fg = acc.lerp(C::hex(0x161820), 0.38);
            p.key_mod = acc;
        }
    }

    p
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
}

fn layout_path() -> PathBuf {
    config_dir().join("yami").join("keychart-layout.txt")
}

fn load_layout_overrides() -> HashMap<String, usize> {
    let mut map = HashMap::new();
    let Ok(txt) = std::fs::read_to_string(layout_path()) else {
        return map;
    };
    for line in txt.lines() {
        if let Some((k, v)) = line.split_once('\t') {
            if let Ok(id) = v.trim().parse::<usize>() {
                if id < MAX_NOTE_ID {
                    map.insert(k.to_string(), id);
                }
            }
        }
    }
    map
}

fn save_layout_overrides(map: &HashMap<String, usize>) {
    let p = layout_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for k in keys {
        if let Some(v) = map.get(k) {
            out.push_str(k);
            out.push('\t');
            out.push_str(&v.to_string());
            out.push('\n');
        }
    }
    let _ = std::fs::write(p, out);
}


fn theme_path() -> PathBuf {
    config_dir().join("yami").join("keychart-theme.txt")
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
        })
}

fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local")
                .join("state")
        })
}

fn load_theme_prefs() -> (bool, bool, bool) {
    let mut dark = false;
    let mut accent_sync = true;
    let mut minimal = false;
    let Ok(txt) = std::fs::read_to_string(theme_path()) else {
        return (dark, accent_sync, minimal);
    };
    for line in txt.lines() {
        let t = line.trim();
        if t.eq_ignore_ascii_case("dark") {
            dark = true;
        } else if t.eq_ignore_ascii_case("light") {
            dark = false;
        } else if let Some((k, v)) = t.split_once('=') {
            match k.trim() {
                "theme" => dark = v.trim().eq_ignore_ascii_case("dark"),
                "accent_sync" => accent_sync = v.trim() != "0" && !v.trim().eq_ignore_ascii_case("false"),
                "size" => minimal = v.trim().eq_ignore_ascii_case("minimal") || v.trim() == "1",
                _ => {}
            }
        }
    }
    (dark, accent_sync, minimal)
}

fn save_theme_prefs(dark: bool, accent_sync: bool, minimal: bool) {
    let p = theme_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let body = format!(
        "theme={}\naccent_sync={}\nsize={}\n",
        if dark { "dark" } else { "light" },
        if accent_sync { 1 } else { 0 },
        if minimal { "minimal" } else { "full" }
    );
    let _ = std::fs::write(p, body);
}

fn is_vivid_rgb(rgb: u32) -> bool {
    let r = ((rgb >> 16) & 0xff) as i32;
    let g = ((rgb >> 8) & 0xff) as i32;
    let b = (rgb & 0xff) as i32;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    (mx - mn) >= 18 && mx >= 36 && mn <= 242
}

fn find_hex_in_slice(s: &str, require_vivid: bool) -> Option<u32> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = if bytes[i] == b'#' {
            Some(i + 1)
        } else if bytes[i] == b'0' && i + 1 < bytes.len() && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            Some(i + 2)
        } else {
            None
        };
        if let Some(st) = start {
            if st + 6 <= bytes.len() && bytes[st..st + 6].iter().all(|b| b.is_ascii_hexdigit()) {
                let end_ok = st + 6 == bytes.len()
                    || !bytes[st + 6].is_ascii_hexdigit()
                    || (st + 8 <= bytes.len()
                        && bytes[st + 6..st + 8].iter().all(|b| b.is_ascii_hexdigit())
                        && (st + 8 == bytes.len() || !bytes[st + 8].is_ascii_hexdigit()));
                if end_ok {
                    if let Ok(rgb) = u32::from_str_radix(&s[st..st + 6], 16) {
                        if !require_vivid || is_vivid_rgb(rgb) {
                            return Some(rgb);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn named_yami_palette_rgb(name: &str) -> Option<u32> {
    match name.trim().to_ascii_lowercase().as_str() {
        "blood" => Some(0xe5484d),
        "sakura" => Some(0xf279a6),
        "amber" => Some(0xf5a623),
        "venom" => Some(0x52d681),
        "ice" => Some(0x66c2ff),
        "dusk" => Some(0xa78bfa),
        "ash" => Some(0xa1a8b8),
        _ => None,
    }
}

fn extract_named_palette_accent(raw: &str) -> Option<u32> {
    let low = raw.to_lowercase();
    for key in ["\"palette\"", "\"accent\""] {
        if let Some(idx) = low.find(key) {
            let tail = &raw[idx + key.len()..];
            if let Some(colon) = tail.find(':') {
                if let Some(val) = extract_quoted(&tail[colon + 1..]).into_iter().next() {
                    if let Some(rgb) = named_yami_palette_rgb(&val) {
                        return Some(rgb);
                    }
                }
            }
        }
    }
    None
}

/// Extract a vivid accent color directly from a wallpaper image (fast 48x48 downscale).
fn extract_accent_from_image(path: &Path) -> Option<u32> {
    if !path.is_file() {
        return None;
    }
    let img = image::open(path).ok()?.to_rgb8();
    let small = image::imageops::resize(&img, 48, 48, image::imageops::FilterType::Nearest);
    // Bucket vivid hues into 12 hue sectors so dominant vibrant color wins cleanly over random noise pixels
    let mut bins: [(u64, u64, u64, u64); 12] = [(0, 0, 0, 0); 12];
    for px in small.pixels() {
        let [r, g, b] = px.0;
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        let delta = mx - mn;
        if delta < 0.14 || mx < 0.22 || mn > 0.88 {
            continue;
        }
        let sat = delta / mx.max(0.001);
        let hue = if (mx - rf).abs() < 1e-5 {
            ((gf - bf) / delta).rem_euclid(6.0) * 60.0
        } else if (mx - gf).abs() < 1e-5 {
            (((bf - rf) / delta) + 2.0) * 60.0
        } else {
            (((rf - gf) / delta) + 4.0) * 60.0
        };
        let bi = ((hue / 30.0) as usize).min(11);
        let w = ((sat * sat * 100.0) as u64).max(1);
        bins[bi].0 += r as u64 * w;
        bins[bi].1 += g as u64 * w;
        bins[bi].2 += b as u64 * w;
        bins[bi].3 += w;
    }
    let best = bins.iter().max_by_key(|b| b.3)?;
    if best.3 == 0 {
        return None;
    }
    let r = (best.0 / best.3).min(255) as u32;
    let g = (best.1 / best.3).min(255) as u32;
    let b = (best.2 / best.3).min(255) as u32;
    Some((r << 16) | (g << 8) | b)
}

fn extract_wallpaper_path_from_text(raw: &str) -> Option<PathBuf> {
    for q in extract_quoted(raw) {
        let p = expand_tilde(q.trim());
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp") {
                    return Some(p);
                }
            }
        }
    }
    for line in raw.lines() {
        let t = line.trim().trim_matches('"');
        if t.starts_with('/') || t.starts_with("~/") {
            let p = expand_tilde(t);
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    if matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp") {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn extract_accent_from_text(raw: &str, allow_any_vivid: bool) -> Option<u32> {
    let txt = strip_line_comments(raw);
    let low = txt.to_lowercase();
    const KEYS: [&str; 17] = [
        "\"accent\"",
        "\"accent_color\"",
        "\"accentcolor\"",
        "\"wall_accent\"",
        "\"primary\"",
        "\"primary_fixed\"",
        "\"source_color\"",
        "\"highlight\"",
        "\"secondary\"",
        "\"tertiary\"",
        "active-color",
        "active-gradient",
        "\"active\"",
        "\"color5\"",
        "\"color4\"",
        "\"color2\"",
        "\"color1\"",
    ];
    for key in KEYS {
        let mut from = 0;
        while let Some(rel) = low[from..].find(key) {
            let pos = from + rel + key.len();
            let end = (pos + 120).min(txt.len());
            if let Some(rgb) = find_hex_in_slice(&txt[pos..end], true) {
                return Some(rgb);
            }
            from = pos;
        }
    }
    if let Some(rgb) = extract_named_palette_accent(&txt) {
        return Some(rgb);
    }
    if allow_any_vivid {
        return find_hex_in_slice(&txt, true);
    }
    None
}

/// Detect the active skwd-wall / yami-shell / matugen / Niri accent color.
/// Checks skwd-wall-v2 & yami style/shell configs first, then falls back to sampling the active wallpaper image.
fn detect_system_accent() -> Option<u32> {
    let cfg = config_dir();
    let cache = cache_dir();
    let state = state_dir();
    let candidates: [(PathBuf, bool); 20] = [
        // skwd-wall v2 & v1 synced palettes
        (cache.join("skwd-wall-v2/colors.json"), true),
        (cache.join("skwd-wall/colors.json"), true),
        (cfg.join("skwd-wall-v2/colors.json"), true),
        (cfg.join("skwd-wall/colors.json"), true),
        (cache.join("skwd/colors.json"), true),
        (cache.join("skwd/accent"), true),
        (cfg.join("skwd/colors.json"), true),
        // yami-shell live style & shell configs (Trendorin/yami v3 writes ~/.config/yami/style.json & shell.json)
        (cfg.join("yami/style.json"), true),
        (cfg.join("yami/shell.json"), false),
        (cfg.join("yami/accent"), true),
        (state.join("yami/accent"), true),
        (cache.join("yami/accent"), true),
        (cfg.join("yami/colors.json"), true),
        (cfg.join("yami/palette.json"), true),
        (cfg.join("yami/theme.json"), true),
        (cache.join("yami/colors.json"), true),
        (cache.join("matugen/colors.json"), true),
        (cache.join("wal/colors.json"), true),
        (cfg.join("yami/niri/theme.kdl"), false),
        (cfg.join("niri/config.kdl"), false),
    ];
    for (path, allow_any) in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Some(rgb) = extract_accent_from_text(&raw, allow_any) {
                return Some(rgb);
            }
        }
    }

    // Fallback: sample the active skwd-wall / yami wallpaper image directly!
    let wall_files: [PathBuf; 6] = [
        cache.join("skwd-wall-v2/last-wallpaper.json"),
        cache.join("skwd-wall/last-wallpaper.json"),
        cache.join("skwd/last-wallpaper.json"),
        cfg.join("skwd-wall-v2/last-wallpaper.json"),
        cfg.join("yami/shell.json"),
        cache.join("yami/wallpaper"),
    ];
    for wf in wall_files {
        if let Ok(raw) = std::fs::read_to_string(&wf) {
            if let Some(img_path) = extract_wallpaper_path_from_text(&raw) {
                if let Some(rgb) = extract_accent_from_image(&img_path) {
                    return Some(rgb);
                }
            }
        }
    }
    None
}

fn runtime_pid_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    dir.join("xini-keys.pid")
}

fn toggle_existing_instance() -> bool {
    let p = runtime_pid_path();
    if let Ok(txt) = std::fs::read_to_string(&p) {
        if let Ok(pid) = txt.trim().parse::<libc::pid_t>() {
            if pid > 1 && unsafe { libc::kill(pid, 0) } == 0 {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                let _ = std::fs::remove_file(&p);
                return true;
            }
        }
    }
    let _ = std::fs::write(&p, format!("{}\n", std::process::id()));
    false
}

// ── Smart Niri KDL Keybind Parser ───────────────────────────────────────────

fn strip_line_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut in_str = false;
        let mut esc = false;
        let bytes = line.as_bytes();
        let mut cut = bytes.len();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
            } else if b == b'"' {
                in_str = true;
            } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                cut = i;
                break;
            }
            i += 1;
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

fn expand_tilde(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest)
    } else {
        PathBuf::from(p)
    }
}

fn collect_kdl_files(entry: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    if !entry.is_file() {
        return;
    }
    let real = std::fs::canonicalize(entry).unwrap_or_else(|_| entry.to_path_buf());
    if !seen.insert(real.clone()) {
        return;
    }
    out.push(real.clone());
    let Ok(raw) = std::fs::read_to_string(&real) else { return };
    let clean = strip_line_comments(&raw);
    for line in clean.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("include") {
            if rest.starts_with(char::is_whitespace) {
                if let Some(q1) = rest.find('"') {
                    let after = &rest[q1 + 1..];
                    if let Some(q2) = after.find('"') {
                        let inc_raw = &after[..q2];
                        let mut inc = expand_tilde(inc_raw);
                        if !inc.is_absolute() {
                            if let Some(par) = real.parent() {
                                inc = par.join(inc);
                            }
                        }
                        collect_kdl_files(&inc, seen, out);
                    }
                }
            }
        }
    }
}

fn extract_quoted(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut cur = String::new();
            let mut esc = false;
            for ch in chars.by_ref() {
                if esc {
                    cur.push(ch);
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    break;
                } else {
                    cur.push(ch);
                }
            }
            out.push(cur);
        }
    }
    out
}

fn extract_overlay_title(opts: &str) -> Option<String> {
    let idx = opts.find("hotkey-overlay-title")?;
    let rest = &opts[idx..];
    let eq = rest.find('=')?;
    extract_quoted(&rest[eq + 1..]).into_iter().next()
}

fn clean_action_label(action: &str) -> String {
    let act = action.trim().trim_end_matches(';').trim();
    let low = act.to_lowercase();

    if low.contains("wpctl") {
        if low.contains("source") && low.contains("mute") {
            return "Mute microphone".into();
        }
        if low.contains("sink") && low.contains("mute") {
            return "Mute audio".into();
        }
        if low.contains("+") {
            return "Volume up".into();
        }
        if low.contains("-") {
            return "Volume down".into();
        }
    }
    if low.contains("playerctl") {
        if low.contains("play-pause") {
            return "Play / pause".into();
        }
        if low.contains("stop") {
            return "Stop media".into();
        }
        if low.contains("next") {
            return "Next track".into();
        }
        if low.contains("prev") {
            return "Previous track".into();
        }
    }
    if low.contains("orca") {
        return "Screen reader (Orca)".into();
    }

    if act.starts_with("spawn") {
        let parts = extract_quoted(act);
        if !parts.is_empty() {
            if parts.len() >= 3 && parts[0].ends_with("yami-shell") && parts[1] == "msg" {
                return match parts[2].as_str() {
                    "launcher" => "App launcher".into(),
                    "clipboard" => "Clipboard history".into(),
                    "settings" => "Shell settings".into(),
                    "power" => "Power menu".into(),
                    "lock" => "Lock screen".into(),
                    "bar" => "Toggle bar".into(),
                    "stacking" => "Desk / tiling mode".into(),
                    "minimize" => "Minimize window".into(),
                    "restore" => "Restore minimized".into(),
                    "screenshot" => {
                        if parts.get(3).map(String::as_str) == Some("screen") {
                            "Screenshot monitor".into()
                        } else if parts.get(3).map(String::as_str) == Some("window") {
                            "Screenshot window".into()
                        } else {
                            "Screenshot area".into()
                        }
                    }
                    "curtain" => "Hide screen (stream)".into(),
                    "keychart" => "Keybind chart".into(),
                    other => format!("Shell: {other}"),
                };
            }
            return parts.join(" ");
        }
    }
    let nice = act.replace('-', " ");
    let mut cs = nice.chars();
    match cs.next() {
        Some(first) => first.to_uppercase().collect::<String>() + cs.as_str(),
        None => nice,
    }
}

const MAX_NOTE_ID: usize = 64;

const BUILTIN_META: [(&str, &str); 8] = [
    ("Apps", "launch & tools"),
    ("System", "shell, audio & shots"),
    ("Niri", "core windows & ws"),
    ("Useful Binds", "everyday layout"),
    ("Niri Extra", "rare window & col ops"),
    ("Niri More", "extra layout & focus"),
    ("System Extra", "power, stream & misc"),
    ("More Binds", "additional shortcuts"),
];

fn default_note_title(id: usize) -> String {
    if id < BUILTIN_META.len() {
        BUILTIN_META[id].0.to_string()
    } else {
        format!("Note {}", id - BUILTIN_META.len() + 1)
    }
}

fn default_note_subtitle(id: usize) -> &'static str {
    if id < BUILTIN_META.len() {
        BUILTIN_META[id].1
    } else {
        "custom note"
    }
}

fn route_bucket(combo: &str, action: &str, title: &str) -> usize {
    let act = action.to_lowercase();
    let low = format!("{} {}", act, title.to_lowercase());

    if low.contains("inhibit")
        || low.contains("power-off-monitors")
        || low.contains("power off monitors")
        || act == "quit"
        || act == "quit;"
        || low.contains("quit niri")
        || low.contains("show-hotkey-overlay")
        || low.contains("show hotkeys")
        || low.contains("curtain")
        || low.contains("orca")
        || low.contains("mic-mute")
        || low.contains("mute microphone")
        || low.contains("audio_source")
    {
        return 6;
    }

    if act.starts_with("center-column")
        || act.starts_with("switch-preset-column-width")
        || low.contains("minimize")
        || low.contains("restore")
        || low.contains("stacking")
        || low.contains("desk / tiling")
    {
        return 3;
    }

    if low.contains("settings")
        || low.contains("power")
        || low.contains("lock")
        || low.contains("screenshot")
        || low.contains("volume")
        || low.contains("wpctl")
        || low.contains("mute")
        || low.contains("brightness")
        || low.contains("media")
        || low.contains("playerctl")
        || low.contains("toggle bar")
        || low.contains("\"bar\"")
        || combo.starts_with("XF86")
        || combo.contains("Print")
    {
        return 1;
    }

    if act.starts_with("spawn")
        || low.contains("zen")
        || low.contains("browser")
        || low.contains("helium")
        || low.contains("firefox")
        || low.contains("chromium")
        || low.contains("brave")
        || low.contains("terminal")
        || low.contains("ghostty")
        || low.contains("kitty")
        || low.contains("alacritty")
        || low.contains("launcher")
        || low.contains("files")
        || low.contains("nautilus")
        || low.contains("dolphin")
        || low.contains("clipboard")
        || low.contains("xini-keys")
        || low.contains("keychart")
        || low.contains("skwd")
        || low.contains("discord")
        || low.contains("spotify")
        || low.contains("steam")
        || low.contains("code")
    {
        return 0;
    }

    if low.contains("close-window")
        || act.starts_with("fullscreen-window")
        || act.starts_with("maximize-column")
        || act.starts_with("maximize-window-to-edges")
        || act.starts_with("toggle-window-floating")
        || act.starts_with("toggle-overview")
    {
        return 2;
    }

    4
}

fn is_ws_digit(combo: &str, shifted: bool) -> bool {
    let prefixes: &[&str] = if shifted {
        &["Mod+Shift+", "Super+Shift+"]
    } else {
        &["Mod+", "Super+"]
    };
    prefixes.iter().any(|p| {
        combo
            .strip_prefix(p)
            .is_some_and(|r| r.len() == 1 && matches!(r.as_bytes()[0], b'1'..=b'9'))
    })
}

fn is_dir_key(combo: &str, prefix: &str) -> bool {
    combo
        .strip_prefix(prefix)
        .is_some_and(|k| matches!(k, "H" | "J" | "K" | "L" | "Left" | "Right" | "Up" | "Down"))
}

#[derive(Clone)]
struct SmallNote {
    id: usize,
    title: String,
    subtitle: &'static str,
    items: Vec<(String, String)>,
}

fn parse_niri_pages(
    overrides: &HashMap<String, usize>,
    note_titles: &HashMap<usize, String>,
    note_pages: &HashMap<usize, usize>,
    custom_notes: &[usize],
    hidden_notes: &HashSet<usize>,
    minimal: bool,
) -> Vec<Vec<SmallNote>> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let cfg = config_dir();
    collect_kdl_files(&cfg.join("niri/config.kdl"), &mut seen, &mut files);
    collect_kdl_files(&cfg.join("yami/niri/binds.kdl"), &mut seen, &mut files);

    let mut by_key: HashMap<String, (String, String)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for f in files {
        let Ok(raw) = std::fs::read_to_string(&f) else { continue };
        let txt = strip_line_comments(&raw);
        let bytes = txt.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if let Some(rel) = txt[i..].find("binds") {
                let pos = i + rel;
                let prev_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
                let after = pos + 5;
                let mut p = after;
                while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                if prev_ok && p < bytes.len() && bytes[p] == b'{' {
                    p += 1;
                    let block_start = p;
                    let mut depth = 1i32;
                    while p < bytes.len() && depth > 0 {
                        match bytes[p] {
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                        p += 1;
                    }
                    let block = &txt[block_start..p.saturating_sub(1)];
                    parse_binds_block(block, &mut by_key, &mut order);
                    i = p;
                    continue;
                }
                i = after;
            } else {
                break;
            }
        }
    }

    let mut buckets: HashMap<usize, Vec<(String, String)>> = HashMap::new();
    let mut seen_acts: HashMap<usize, HashSet<String>> = HashMap::new();
    let mut has_ws = false;
    let mut has_to_ws = false;
    let mut has_focus_dir = false;
    let mut has_move_dir = false;
    let mut has_mon_focus = false;
    let mut has_mon_move = false;
    let mut has_width_step = false;
    let mut has_height_step = false;
    let mut has_vol = false;
    let mut has_bright = false;
    let mut has_media = false;
    let mut has_ws_ud = false;
    let mut has_to_ws_ud = false;

    let push_item = |buckets: &mut HashMap<usize, Vec<(String, String)>>, default_b: usize, combo: String, desc: String| {
        let target = overrides.get(&combo).copied().filter(|&id| id < MAX_NOTE_ID).unwrap_or(default_b);
        buckets.entry(target).or_default().push((combo, desc));
    };

    for combo in order {
        let Some((act, title)) = by_key.get(&combo) else { continue };
        let act_l = act.trim().trim_end_matches(';').to_lowercase();

        if is_ws_digit(&combo, false) {
            if !has_ws {
                has_ws = true;
                push_item(&mut buckets, 2, "Mod+1..9".into(), "Focus workspace 1–9".into());
            }
            continue;
        }
        if is_ws_digit(&combo, true) {
            if !has_to_ws {
                has_to_ws = true;
                push_item(&mut buckets, 2, "Mod+Shift+1..9".into(), "Move to workspace".into());
            }
            continue;
        }
        if is_dir_key(&combo, "Mod+") || is_dir_key(&combo, "Super+") {
            if !has_focus_dir {
                has_focus_dir = true;
                push_item(&mut buckets, 2, "Mod+HJKL".into(), "Focus window / col".into());
            }
            continue;
        }
        if is_dir_key(&combo, "Mod+Ctrl+") || is_dir_key(&combo, "Super+Ctrl+") {
            if !has_move_dir {
                has_move_dir = true;
                push_item(&mut buckets, 2, "Mod+Ctrl+HJKL".into(), "Move window / col".into());
            }
            continue;
        }
        if (is_dir_key(&combo, "Mod+Shift+") || is_dir_key(&combo, "Super+Shift+")) && act_l.contains("monitor") {
            if !has_mon_focus {
                has_mon_focus = true;
                push_item(&mut buckets, 5, "Mod+Shift+HJKL".into(), "Focus monitor".into());
            }
            continue;
        }
        if (is_dir_key(&combo, "Mod+Shift+Ctrl+") || is_dir_key(&combo, "Mod+Ctrl+Shift+")) && act_l.contains("monitor") {
            if !has_mon_move {
                has_mon_move = true;
                push_item(&mut buckets, 5, "Mod+Ctrl+Shift+HJKL".into(), "Move to monitor".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "Mod+Page_Up" | "Mod+Page_Down" | "Mod+U" | "Mod+I") && act_l.contains("workspace") {
            if !has_ws_ud {
                has_ws_ud = true;
                push_item(&mut buckets, 5, "Mod+PgUp / PgDn".into(), "Workspace up / down".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "Mod+Shift+Page_Up" | "Mod+Shift+Page_Down" | "Mod+Ctrl+Page_Up" | "Mod+Ctrl+Page_Down") && act_l.contains("workspace") {
            if !has_to_ws_ud {
                has_to_ws_ud = true;
                push_item(&mut buckets, 5, "Mod+Shift+PgUp/Dn".into(), "Move col up / down".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "Mod+Minus" | "Mod+Equal") {
            if !has_width_step {
                has_width_step = true;
                push_item(&mut buckets, 3, "Mod+- / +".into(), "Column width ±10%".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "Mod+Shift+Minus" | "Mod+Shift+Equal") {
            if !has_height_step {
                has_height_step = true;
                push_item(&mut buckets, 3, "Mod+Shift+- / +".into(), "Window height ±10%".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "XF86AudioRaiseVolume" | "XF86AudioLowerVolume") {
            if !has_vol {
                has_vol = true;
                push_item(&mut buckets, 1, "Vol+ / Vol-".into(), "Volume up / down".into());
            }
            continue;
        }
        if matches!(combo.as_str(), "XF86MonBrightnessUp" | "XF86MonBrightnessDown") {
            if !has_bright {
                has_bright = true;
                push_item(&mut buckets, 1, "Bri+ / Bri-".into(), "Brightness up / down".into());
            }
            continue;
        }
        if matches!(
            combo.as_str(),
            "XF86AudioPlay" | "XF86AudioNext" | "XF86AudioPrev" | "XF86AudioPause" | "XF86AudioStop"
        ) {
            if !has_media {
                has_media = true;
                push_item(&mut buckets, 1, "Play / Next".into(), "Media playback".into());
            }
            continue;
        }
        if combo.contains("Wheel") || combo == "Alt+F4" || combo == "Ctrl+Alt+Delete" || combo == "Mod+D" {
            continue;
        }

        let default_b = route_bucket(&combo, act, title);
        let b_idx = overrides.get(&combo).copied().filter(|&id| id < MAX_NOTE_ID).unwrap_or(default_b);
        if !overrides.contains_key(&combo) && !seen_acts.entry(b_idx).or_default().insert(act_l) {
            continue;
        }
        buckets.entry(b_idx).or_default().push((combo, title.clone()));
    }

    if let Some(b4) = buckets.get_mut(&4) {
        if b4.len() > 8 {
            let extra: Vec<(String, String)> = b4.drain(8..).collect();
            buckets.entry(5).or_default().extend(extra);
        }
    }

    let cap_p1 = 9usize;
    for bi in 0..4 {
        if let Some(items) = buckets.get_mut(&bi) {
            if items.len() > cap_p1 {
                let mut kept = Vec::new();
                let mut moved = Vec::new();
                for (k, d) in items.drain(..) {
                    if kept.len() < cap_p1 || overrides.get(&k) == Some(&bi) {
                        kept.push((k, d));
                    } else {
                        moved.push((k, d));
                    }
                }
                *items = kept;
                buckets.entry(7).or_default().extend(moved);
            }
        }
    }

    let make_note = |id: usize, items: Vec<(String, String)>| SmallNote {
        id,
        title: note_titles
            .get(&id)
            .cloned()
            .unwrap_or_else(|| default_note_title(id)),
        subtitle: default_note_subtitle(id),
        items,
    };

    let mut pages: Vec<Vec<SmallNote>> = vec![Vec::new(), Vec::new(), Vec::new()];

    // 1. Place built-in notes (0..8) unless hidden by user
    for id in 0..8usize {
        if hidden_notes.contains(&id) {
            continue;
        }
        let default_pg = id / 4;
        let mut pg = note_pages.get(&id).copied().unwrap_or(default_pg).min(2);
        if !minimal && pg >= 2 {
            pg = default_pg.min(1);
        }
        let items = buckets.remove(&id).unwrap_or_default();
        pages[pg].push(make_note(id, items));
    }

    // 2. Place user-created custom notes (id >= 8)
    let mut added_custom: HashSet<usize> = HashSet::new();
    for &id in custom_notes {
        if id < 8 || id >= MAX_NOTE_ID || !added_custom.insert(id) {
            continue;
        }
        let mut pg = note_pages.get(&id).copied().unwrap_or(2).min(2);
        if !minimal && pg >= 2 {
            pg = 1;
        }
        let items = buckets.remove(&id).unwrap_or_default();
        pages[pg].push(make_note(id, items));
    }

    // 3. Also keep any custom note IDs referenced by bind overrides or titles if not yet listed
    let mut extra_ids: Vec<usize> = buckets.keys().copied().filter(|&id| id >= 8 && id < MAX_NOTE_ID && !added_custom.contains(&id)).collect();
    extra_ids.sort();
    for id in extra_ids {
        let mut pg = note_pages.get(&id).copied().unwrap_or(2).min(2);
        if !minimal && pg >= 2 {
            pg = 1;
        }
        let items = buckets.remove(&id).unwrap_or_default();
        pages[pg].push(make_note(id, items));
    }

    pages
}

fn parse_binds_block(
    block: &str,
    by_key: &mut HashMap<String, (String, String)>,
    order: &mut Vec<String>,
) {
    let bytes = block.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b';') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let line_start = i;
        let Some(rel_brace) = block[i..].find('{') else { break };
        let brace_pos = i + rel_brace;
        let header = block[line_start..brace_pos].trim();

        let mut p = brace_pos + 1;
        let mut depth = 1i32;
        while p < bytes.len() && depth > 0 {
            match bytes[p] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            p += 1;
        }
        let act = block[brace_pos + 1..p.saturating_sub(1)].trim();
        i = p;

        let mut parts = header.splitn(2, char::is_whitespace);
        let combo = parts.next().unwrap_or("").trim();
        let opts = parts.next().unwrap_or("");
        if combo.is_empty() || !combo.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '_') {
            continue;
        }
        let title = extract_overlay_title(opts).unwrap_or_else(|| clean_action_label(act));
        if !by_key.contains_key(combo) {
            order.push(combo.to_string());
        }
        by_key.insert(combo.to_string(), (act.to_string(), title));
    }
}

fn pretty_token(tok: &str) -> &str {
    match tok {
        "Mod" | "Super" => "Mod",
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
        "Page_Up" => "PgUp",
        "Page_Down" => "PgDn",
        "XF86AudioMute" => "Mute",
        "XF86AudioMicMute" => "MicMute",
        "XF86AudioStop" => "Stop",
        "XF86AudioPause" => "Pause",
        other => other,
    }
}

// ── Crisp Smooth-Animating Line & Notebook Drawing Helpers ──────────────────

/// Draw a perfectly straight horizontal line that sweeps smoothly from left to right (0..=1).
fn draw_sketched_hline(
    cv: &mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    thick: i32,
    col: C,
    _seed: i32,
    progress: f32,
    nib_col: Option<C>,
) {
    let draw_w = ((w as f32 * progress.clamp(0.0, 1.0)).round() as i32).clamp(0, w);
    if draw_w <= 0 {
        return;
    }
    cv.fill(R::new(x, y, draw_w, thick), col);
    if progress > 0.02 && progress < 0.98 {
        if let Some(nc) = nib_col {
            cv.rounded_fill(R::new(x + draw_w - 2, y - 1, 4, 4), 2, nc);
        }
    }
}

/// Draw a perfectly straight vertical line that sweeps smoothly from top to bottom (0..=1).
fn draw_sketched_vline(cv: &mut Canvas, x: i32, y: i32, h: i32, thick: i32, col: C, _seed: i32, progress: f32) {
    let draw_h = ((h as f32 * progress.clamp(0.0, 1.0)).round() as i32).clamp(0, h);
    if draw_h <= 0 {
        return;
    }
    cv.fill(R::new(x, y, thick, draw_h), col);
}

/// Draw a crisp straight rectangular border around a note that traces smoothly clockwise.
fn draw_sketched_rect(cv: &mut Canvas, r: R, col: C, _seed: i32, progress: f32) {
    let p = progress.clamp(0.0, 1.0);
    if p >= 0.999 {
        cv.outline(r, col, 2);
        return;
    }
    let p_top = (p * 4.0).clamp(0.0, 1.0);
    let p_right = (p * 4.0 - 1.0).clamp(0.0, 1.0);
    let p_bot = (p * 4.0 - 2.0).clamp(0.0, 1.0);
    let p_left = (p * 4.0 - 3.0).clamp(0.0, 1.0);

    // Top: left -> right
    draw_sketched_hline(cv, r.x, r.y, r.w, 2, col, 0, p_top, None);
    // Right: top -> bottom
    draw_sketched_vline(cv, r.right() - 2, r.y, r.h, 2, col, 0, p_right);
    // Bottom: right -> left
    let bw = ((r.w as f32 * p_bot).round() as i32).clamp(0, r.w);
    if bw > 0 {
        cv.fill(R::new(r.right() - bw, r.bottom() - 2, bw, 2), col);
    }
    // Left: bottom -> top
    let lh = ((r.h as f32 * p_left).round() as i32).clamp(0, r.h);
    if lh > 0 {
        cv.fill(R::new(r.x, r.bottom() - lh, 2, lh), col);
    }
}


fn note_images_dir() -> PathBuf {
    config_dir().join("yami").join("xini-keys-notes")
}

fn decode_note_img(path: &Path) -> Option<Img> {
    let src = image::open(path).ok()?.to_rgba8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let scale = (620.0 / sw as f32).min(420.0 / sh as f32).min(1.0);
    let nw = ((sw as f32 * scale).round() as u32).clamp(1, 620);
    let nh = ((sh as f32 * scale).round() as u32).clamp(1, 420);
    let resized = image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
    let mut px = Vec::with_capacity((nw * nh) as usize);
    for p in resized.pixels() {
        let [r, g, b, a] = p.0;
        let af = a as u32;
        let pr = (r as u32 * af + 127) / 255;
        let pg = (g as u32 * af + 127) / 255;
        let pb = (b as u32 * af + 127) / 255;
        px.push((af << 24) | (pr << 16) | (pg << 8) | pb);
    }
    Some(Img { w: nw as i32, h: nh as i32, px })
}

/// Load custom sticky-note PNG/JPG/WebP images from ~/.config/yami/xini-keys-notes/.
/// Supports `note.png` (applies to all notes) or per-note files (`apps.png`, `system.png`, `niri.png`, `useful.png`)
/// or any PNGs dropped into the folder.
fn load_note_images() -> Vec<Img> {
    let dir = note_images_dir();
    let _ = std::fs::create_dir_all(&dir);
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
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
                    .unwrap_or(false)
        })
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    paths.iter().filter_map(|p| decode_note_img(p)).collect()
}

/// Draw a crisp horizontal dashed line (`- - - - -`) that sweeps smoothly from left to right (0..=1).
fn draw_dashed_hline(cv: &mut Canvas, x: i32, y: i32, w: i32, thick: i32, col: C, progress: f32) {
    let draw_w = ((w as f32 * progress.clamp(0.0, 1.0)).round() as i32).clamp(0, w);
    if draw_w <= 0 {
        return;
    }
    let dash = 8;
    let gap = 6;
    let mut cx = 0;
    while cx < draw_w {
        let dw = (draw_w - cx).min(dash);
        cv.fill(R::new(x + cx, y, dw, thick), col);
        cx += dash + gap;
    }
}

/// Draw the mint-green top-center tape strip (interactive drag handle for the note).
fn draw_top_mint_tape(cv: &mut Canvas, cx: i32, cy: i32, p: &NotebookPalette, active: bool, dragging: bool) {
    let tape_col = if dragging {
        p.tape_drag
    } else if active {
        p.tape_hov
    } else {
        p.tape_bg
    };
    let tr = R::new(cx - 36, cy - 8, 72, 16);
    cv.fill(R::new(tr.x + 2, tr.y + if dragging { 5 } else { 3 }, tr.w, tr.h), p.shadow.alpha(0.55));
    cv.fill(tr, tape_col);
    cv.fill(R::new(tr.x + 2, tr.y + 2, tr.w - 4, 3), p.tape_hi.alpha(0.55));
    cv.outline(tr, p.outline, 2);
    if active || dragging {
        for dx in [-10, 0, 10] {
            cv.fill(R::new(cx + dx - 1, cy - 1, 2, 2), p.outline.alpha(0.75));
        }
    }
}

/// Draw a vertical column of hollow black-outlined binder/memo rings down the left side of the note.
fn draw_left_ring_holes(cv: &mut Canvas, x: i32, y_start: i32, y_end: i32, step: i32, bg: C, outline: C, progress: f32) {
    let mut y = y_start;
    let mut idx = 0;
    let total = ((y_end - y_start) / step).max(1);
    while y < y_end {
        let thresh = idx as f32 / total as f32;
        if progress >= thresh {
            let hr = R::new(x, y - 5, 10, 10);
            cv.rounded_fill(hr, 5, bg);
            cv.rounded_outline(hr, 5, 2, outline);
        }
        y += step;
        idx += 1;
    }
}


/// Draw subtle bottom-right resize grip + crisp accent edge/corner highlight for 8-way resizing.
fn draw_resize_grip(cv: &mut Canvas, r: R, base_col: C, acc_col: C, active_edges: u8) {
    let br_active = (active_edges & (EDGE_R | EDGE_B)) == (EDGE_R | EDGE_B);
    let c = if br_active { acc_col } else { base_col.alpha(0.40) };
    let x1 = r.right() - 5;
    let y1 = r.bottom() - 5;
    for i in 0..5 {
        cv.fill(R::new(x1 - i, y1 - (4 - i), 2, 2), c);
    }
    let x2 = r.right() - 5;
    let y2 = r.bottom() - 10;
    for i in 0..10 {
        cv.fill(R::new(x2 - i, y2 + i - 1, 2, 2), c);
    }

    if active_edges == 0 {
        return;
    }
    // Highlight whichever side(s) or corner is currently hovered/dragged
    if (active_edges & EDGE_L) != 0 {
        cv.fill(R::new(r.x - 1, r.y + 4, 3, (r.h - 8).max(4)), acc_col);
    }
    if (active_edges & EDGE_R) != 0 {
        cv.fill(R::new(r.right() - 2, r.y + 4, 3, (r.h - 8).max(4)), acc_col);
    }
    if (active_edges & EDGE_T) != 0 {
        cv.fill(R::new(r.x + 4, r.y - 1, (r.w - 8).max(4), 3), acc_col);
    }
    if (active_edges & EDGE_B) != 0 {
        cv.fill(R::new(r.x + 4, r.bottom() - 2, (r.w - 8).max(4), 3), acc_col);
    }
    // Crisp corner caps when hovering a corner
    if (active_edges & (EDGE_L | EDGE_T)) == (EDGE_L | EDGE_T) {
        cv.fill(R::new(r.x - 1, r.y - 1, 14, 3), acc_col);
        cv.fill(R::new(r.x - 1, r.y - 1, 3, 14), acc_col);
    }
    if (active_edges & (EDGE_R | EDGE_T)) == (EDGE_R | EDGE_T) {
        cv.fill(R::new(r.right() - 13, r.y - 1, 14, 3), acc_col);
        cv.fill(R::new(r.right() - 2, r.y - 1, 3, 14), acc_col);
    }
    if (active_edges & (EDGE_L | EDGE_B)) == (EDGE_L | EDGE_B) {
        cv.fill(R::new(r.x - 1, r.bottom() - 2, 14, 3), acc_col);
        cv.fill(R::new(r.x - 1, r.bottom() - 13, 3, 14), acc_col);
    }
    if br_active {
        cv.fill(R::new(r.right() - 13, r.bottom() - 2, 14, 3), acc_col);
        cv.fill(R::new(r.right() - 2, r.bottom() - 13, 3, 14), acc_col);
    }
}

fn draw_white_3d_keycaps(
    cv: &mut Canvas,
    fonts: &mut Fonts,
    x: i32,
    cy: i32,
    max_w: i32,
    combo: &str,
    p: &NotebookPalette,
) -> i32 {
    let mut cx = x;
    let kh = 21;
    let ky = cy - kh / 2 - 2;
    let parts: Vec<&str> = combo.split('+').filter(|s| !s.is_empty()).collect();
    for (i, raw) in parts.iter().enumerate() {
        if i > 0 {
            if cx + 9 > x + max_w {
                break;
            }
            cv.fill(R::new(cx + 1, cy - 1, 5, 2), p.ink_dim);
            cv.fill(R::new(cx + 3, cy - 3, 2, 5), p.ink_dim);
            cx += 8;
        }
        let lbl = pretty_token(raw);
        let tw = fonts.width(PX, lbl);
        let kw = (tw + 12).clamp(22, (x + max_w - cx).max(22));
        if cx + kw > x + max_w {
            break;
        }
        let kr = R::new(cx, ky, kw, kh);

        let slab = R::new(kr.x, kr.y + 3, kr.w, kr.h);
        cv.rounded_fill(slab, 5, p.key_side);
        cv.rounded_outline(slab, 5, 2, p.outline);
        cv.rounded_fill(kr, 5, p.key_top);
        cv.rounded_outline(kr, 5, 2, p.outline);

        let fg = if i == 0 && parts.len() > 1 { p.key_mod } else { p.key_fg };
        cv.text_center(fonts, PX, kr, lbl, fg);
        cx += kw + 3;
    }
    cx - x
}

fn note_pos_path() -> PathBuf {
    config_dir().join("yami").join("keychart-note-pos.txt")
}

fn load_note_offsets() -> HashMap<usize, (i32, i32)> {
    let mut map = HashMap::new();
    let Ok(txt) = std::fs::read_to_string(note_pos_path()) else {
        return map;
    };
    for line in txt.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 3 {
            if let (Ok(id), Ok(dx), Ok(dy)) = (
                parts[0].trim().parse::<usize>(),
                parts[1].trim().parse::<i32>(),
                parts[2].trim().parse::<i32>(),
            ) {
                if id < MAX_NOTE_ID {
                    map.insert(id, (dx, dy));
                }
            }
        }
    }
    map
}

fn save_note_offsets(map: &HashMap<usize, (i32, i32)>) {
    let p = note_pos_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&usize> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for &id in keys {
        if let Some((dx, dy)) = map.get(&id) {
            out.push_str(&format!("{id}\t{dx}\t{dy}\n"));
        }
    }
    let _ = std::fs::write(p, out);
}

fn note_pages_path() -> PathBuf {
    config_dir().join("yami").join("keychart-note-pages.txt")
}

fn load_note_pages() -> HashMap<usize, usize> {
    let mut map = HashMap::new();
    let Ok(txt) = std::fs::read_to_string(note_pages_path()) else {
        return map;
    };
    for line in txt.lines() {
        if let Some((k, v)) = line.split_once('\t') {
            if let (Ok(id), Ok(pg)) = (k.trim().parse::<usize>(), v.trim().parse::<usize>()) {
                if id < MAX_NOTE_ID && pg < 3 {
                    map.insert(id, pg);
                }
            }
        }
    }
    map
}

fn save_note_pages(map: &HashMap<usize, usize>) {
    let p = note_pages_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&usize> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for &id in keys {
        if let Some(&pg) = map.get(&id) {
            out.push_str(&format!("{id}\t{pg}\n"));
        }
    }
    let _ = std::fs::write(p, out);
}

struct NoteMove {
    id: usize,
    from_tape: bool,
    press_x: f64,
    press_y: f64,
    orig_dx: i32,
    orig_dy: i32,
    moved: bool,
    moved_at: Option<Instant>,
}

fn note_size_path() -> PathBuf {
    config_dir().join("yami").join("keychart-note-size.txt")
}

fn load_note_sizes() -> HashMap<usize, (i32, i32)> {
    let mut map = HashMap::new();
    let Ok(txt) = std::fs::read_to_string(note_size_path()) else {
        return map;
    };
    for line in txt.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 3 {
            if let (Ok(id), Ok(w), Ok(h)) = (
                parts[0].trim().parse::<usize>(),
                parts[1].trim().parse::<i32>(),
                parts[2].trim().parse::<i32>(),
            ) {
                if id < MAX_NOTE_ID {
                    map.insert(id, (w.clamp(240, 1400), h.clamp(120, 900)));
                }
            }
        }
    }
    map
}

fn save_note_sizes(map: &HashMap<usize, (i32, i32)>) {
    let p = note_size_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&usize> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for &id in keys {
        if let Some((w, h)) = map.get(&id) {
            out.push_str(&format!("{id}\t{w}\t{h}\n"));
        }
    }
    let _ = std::fs::write(p, out);
}


fn note_titles_path() -> PathBuf {
    config_dir().join("yami").join("keychart-note-titles.txt")
}

fn load_note_titles() -> HashMap<usize, String> {
    let mut map = HashMap::new();
    let Ok(txt) = std::fs::read_to_string(note_titles_path()) else {
        return map;
    };
    for line in txt.lines() {
        if let Some((k, v)) = line.split_once('\t') {
            if let Ok(id) = k.trim().parse::<usize>() {
                let name = v.trim();
                if id < MAX_NOTE_ID && !name.is_empty() {
                    map.insert(id, name.to_string());
                }
            }
        }
    }
    map
}

fn save_note_titles(map: &HashMap<usize, String>) {
    let p = note_titles_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&usize> = map.keys().collect();
    keys.sort();
    let mut out = String::new();
    for &id in keys {
        if let Some(name) = map.get(&id) {
            let clean: String = name.chars().filter(|c| *c != '\t' && *c != '\n' && *c != '\r').collect();
            if !clean.trim().is_empty() {
                out.push_str(&format!("{id}\t{}\n", clean.trim()));
            }
        }
    }
    let _ = std::fs::write(p, out);
}

fn custom_notes_path() -> PathBuf {
    config_dir().join("yami").join("keychart-custom-notes.txt")
}

fn load_custom_notes() -> Vec<usize> {
    let mut out = Vec::new();
    let Ok(txt) = std::fs::read_to_string(custom_notes_path()) else {
        return out;
    };
    for line in txt.lines() {
        if let Ok(id) = line.trim().parse::<usize>() {
            if id >= 8 && id < MAX_NOTE_ID && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

fn save_custom_notes(ids: &[usize]) {
    let p = custom_notes_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut out = String::new();
    for &id in ids {
        if id >= 8 && id < MAX_NOTE_ID {
            out.push_str(&format!("{id}\n"));
        }
    }
    let _ = std::fs::write(p, out);
}

fn hidden_notes_path() -> PathBuf {
    config_dir().join("yami").join("keychart-hidden-notes.txt")
}

fn load_hidden_notes() -> HashSet<usize> {
    let mut set = HashSet::new();
    let Ok(txt) = std::fs::read_to_string(hidden_notes_path()) else {
        return set;
    };
    for line in txt.lines() {
        if let Ok(id) = line.trim().parse::<usize>() {
            if id < 8 {
                set.insert(id);
            }
        }
    }
    set
}

fn save_hidden_notes(set: &HashSet<usize>) {
    let p = hidden_notes_path();
    if let Some(par) = p.parent() {
        let _ = std::fs::create_dir_all(par);
    }
    let mut keys: Vec<&usize> = set.iter().collect();
    keys.sort();
    let mut out = String::new();
    for &id in keys {
        out.push_str(&format!("{id}\n"));
    }
    let _ = std::fs::write(p, out);
}

struct NoteResize {
    id: usize,
    edges: u8,
    press_x: f64,
    press_y: f64,
    base_x: i32,
    base_y: i32,
    orig_x: i32,
    orig_y: i32,
    orig_w: i32,
    orig_h: i32,
    orig_off: Option<(i32, i32)>,
    had_custom: bool,
    moved: bool,
}


struct DragItem {
    combo: String,
    desc: String,
    from_note: usize,
    x: f64,
    y: f64,
    started_at: Instant,
}

/// Interactive mouse-drag page turn state (outside Arrange Mode).
struct PageDrag {
    start_x: f64,
    cur_x: f64,
    started_at: Instant,
    active: bool,
}

/// Smooth animated page turn (completing a turn or springing back).
struct PageAnim {
    from_pg: usize,
    to_pg: usize,
    dir: i32,
    start_frac: f32,
    end_frac: f32,
    started_at: Instant,
    dur_s: f32,
}

#[allow(clippy::too_many_arguments)]
fn draw_notes_page(
    cv: &mut Canvas,
    fonts: &mut Fonts,
    body: R,
    clip_bounds: R,
    notes: &[SmallNote],
    note_imgs: &[Img],
    note_offsets: &HashMap<usize, (i32, i32)>,
    note_sizes: &HashMap<usize, (i32, i32)>,
    moving_note_id: Option<usize>,
    resizing_note: Option<(usize, u8)>,
    renaming: Option<(usize, &Field)>,
    accent_active: bool,
    minimal: bool,
    p: &NotebookPalette,
    ink_el_ms: Option<f32>,
    edit_mode: bool,
    ptr: Option<(f64, f64)>,
    drag: Option<&DragItem>,
    moving_over_page_drop: bool,
    mut zones_out: Option<&mut Vec<Zone>>,
    mut base_rects_out: Option<&mut HashMap<usize, R>>,
    mut live_rects_out: Option<&mut HashMap<usize, R>>,
) {
    if notes.is_empty() {
        let bw = 166;
        let bh = 36;
        let br = R::new(body.x + (body.w - bw) / 2, body.y + (body.h - bh) / 2, bw, bh);
        let bhov = ptr.is_some_and(|(px, py)| br.contains(px, py));
        let slab = R::new(br.x, br.y + 3, br.w, br.h);
        cv.rounded_fill(slab, 6, p.key_side);
        cv.rounded_outline(slab, 6, 2, if bhov { p.accent } else { p.outline });
        cv.rounded_fill(br, 6, if bhov { p.accent_soft } else { p.note_bg });
        cv.rounded_outline(br, 6, 2, if bhov { p.accent } else { p.outline });
        cv.text_center(fonts, PX, br, "+ Add Sticky Note", if bhov { p.accent } else { p.ink });
        if let Some(zs) = zones_out.as_deref_mut() {
            zs.push(Zone { r: br, hit: Hit::AddNote });
        }
        return;
    }

    let col_gap = if minimal { 22 } else { 28 };
    let row_gap = if minimal { 22 } else { 28 };
    let max_note_w = 560;
    let note_w = ((body.w - col_gap) / 2).min(max_note_w).max(260);
    let cols_used = if notes.len() == 1 { 1 } else { 2 };
    let grid_w = if cols_used == 1 { note_w } else { note_w * 2 + col_gap };
    let grid_x0 = body.x + ((body.w - grid_w) / 2).max(0);
    let row_h_px = 30;

    let total_rows = notes.len().div_ceil(2).max(1);
    let max_note_h = ((body.h - row_gap * (total_rows as i32 - 1) - 14) / total_rows as i32).max(144);
    let max_items_fit = ((max_note_h - 62) / row_h_px).max(1) as usize;

    let heights: Vec<i32> = notes
        .iter()
        .map(|n| {
            let shown = n.items.len().min(max_items_fit).max(1) as i32;
            (54 + shown * row_h_px + 18).clamp(144, max_note_h)
        })
        .collect();

    let mut row_hs: Vec<i32> = vec![144; total_rows];
    for (i, &hh) in heights.iter().enumerate() {
        let r = i / 2;
        if hh > row_hs[r] {
            row_hs[r] = hh;
        }
    }
    let total_h: i32 = row_hs.iter().sum::<i32>() + row_gap * (total_rows as i32 - 1) + 10;
    let start_y = body.y + ((body.h - total_h) / 2).max(4);
    const STAGGER_Y: [i32; 4] = [0, 8, 2, 10];

    let mut row_y0: Vec<i32> = Vec::with_capacity(total_rows);
    let mut acc_y = start_y;
    for &rh in &row_hs {
        row_y0.push(acc_y);
        acc_y += rh + row_gap;
    }

    // Draw order: non-active notes first, currently dragged/resized note LAST so it floats cleanly on top
    let resizing_note_id = resizing_note.map(|(id, _)| id);
    let top_note_id = moving_note_id.or(resizing_note_id);
    let mut draw_order: Vec<usize> = (0..notes.len()).collect();
    if let Some(tid) = top_note_id {
        draw_order.sort_by_key(|&i| if notes[i].id == tid { 1u8 } else { 0u8 });
    }

    for pos in draw_order {
        let n = &notes[pos];
        let col = (pos % 2) as i32;
        let row = pos / 2;
        let base_x = grid_x0 + col * (note_w + col_gap);
        let base_y = row_y0[row] + STAGGER_Y[pos % 4];
        let def_w = note_w;
        let def_h = heights[pos];
        let (cw, ch) = note_sizes.get(&n.id).copied().unwrap_or((def_w, def_h));
        let max_page_w = (clip_bounds.w - 12).max(240);
        let max_page_h = (clip_bounds.h - 20).max(120);
        let cur_w = cw.clamp(240, max_page_w);
        let cur_h = ch.clamp(120, max_page_h);

        let base_r = R::new(base_x, base_y, cur_w, cur_h);
        if let Some(br) = base_rects_out.as_deref_mut() {
            br.insert(n.id, base_r);
        }

        let (odx, ody) = note_offsets.get(&n.id).copied().unwrap_or((0, 0));
        let min_x = clip_bounds.x + 6;
        let max_x = (clip_bounds.right() - cur_w - 6).max(min_x);
        let min_y = clip_bounds.y + 12;
        let max_y = (clip_bounds.bottom() - cur_h - 6).max(min_y);
        let nx = (base_x + odx).clamp(min_x, max_x);
        let ny = (base_y + ody).clamp(min_y, max_y);
        let nr = R::new(nx, ny, cur_w, cur_h);
        if let Some(lr) = live_rects_out.as_deref_mut() {
            lr.insert(n.id, nr);
        }

        let is_moving = moving_note_id == Some(n.id);
        let is_resizing = resizing_note_id == Some(n.id);
        let is_active = is_moving || is_resizing;
        let drop_hov = drag.is_some() && ptr.is_some_and(|(px, py)| nr.contains(px, py));
        let tape_hit_r = R::new(nr.x + nr.w / 2 - 44, nr.y - 12, 88, 26);
        let tape_hov = is_moving
            || (drag.is_none()
                && resizing_note_id.is_none()
                && ptr.is_some_and(|(px, py)| tape_hit_r.contains(px, py)));

        // 8-way resize hit zones (4 edges + 4 corners)
        let corner_sz = 16;
        let edge_t = 9;
        let r_tl = R::new(nr.x - 4, nr.y - 4, corner_sz, corner_sz);
        let r_tr = R::new(nr.right() - corner_sz + 4, nr.y - 4, corner_sz, corner_sz);
        let r_bl = R::new(nr.x - 4, nr.bottom() - corner_sz + 4, corner_sz, corner_sz);
        let r_br = R::new(nr.right() - corner_sz + 4, nr.bottom() - corner_sz + 4, corner_sz, corner_sz);
        let r_l = R::new(nr.x - 4, nr.y + corner_sz - 4, edge_t, (nr.h - corner_sz * 2 + 8).max(4));
        let r_r = R::new(nr.right() - edge_t + 4, nr.y + corner_sz - 4, edge_t, (nr.h - corner_sz * 2 + 8).max(4));
        let r_t = R::new(nr.x + corner_sz - 4, nr.y - 4, (nr.w - corner_sz * 2 + 8).max(4), edge_t);
        let r_b = R::new(nr.x + corner_sz - 4, nr.bottom() - edge_t + 4, (nr.w - corner_sz * 2 + 8).max(4), edge_t);

        let hovered_edges: u8 = if let Some((rid, edges)) = resizing_note {
            if rid == n.id { edges } else { 0 }
        } else if drag.is_none() && moving_note_id.is_none() {
            if let Some((px, py)) = ptr {
                if tape_hit_r.contains(px, py) {
                    0
                } else if r_tl.contains(px, py) {
                    EDGE_L | EDGE_T
                } else if r_tr.contains(px, py) {
                    EDGE_R | EDGE_T
                } else if r_bl.contains(px, py) {
                    EDGE_L | EDGE_B
                } else if r_br.contains(px, py) {
                    EDGE_R | EDGE_B
                } else if r_l.contains(px, py) {
                    EDGE_L
                } else if r_r.contains(px, py) {
                    EDGE_R
                } else if r_t.contains(px, py) {
                    EDGE_T
                } else if r_b.contains(px, py) {
                    EDGE_B
                } else {
                    0
                }
            } else {
                0
            }
        } else {
            0
        };

        // Top-right hover action buttons (`+` Add Note & `×` Remove Note)
        let rem_r = R::new(nr.right() - 28, nr.y + 15, 20, 20);
        let add_r = R::new(rem_r.x - 24, nr.y + 15, 20, 20);
        let note_hov = drag.is_none()
            && moving_note_id.is_none()
            && resizing_note_id.is_none()
            && renaming.is_none()
            && ptr.is_some_and(|(px, py)| nr.contains(px, py) || tape_hit_r.contains(px, py));

        let saved_note_op = cv.opacity;
        if is_moving && moving_over_page_drop {
            cv.opacity *= 0.52;
        }

        if !note_imgs.is_empty() {
            let im = &note_imgs[n.id % note_imgs.len()];
            let img_r = R::new(nr.x - 16, nr.y - 16, nr.w + 32, nr.h + 32);
            cv.image_scaled(im, img_r, 1.0);
            if drop_hov || is_active {
                cv.rounded_outline(nr, 4, 2, p.accent);
            }
            draw_resize_grip(cv, nr, p.outline, p.accent, hovered_edges);
        } else {
            let (sh_dx, sh_dy, sh_a) = if is_active { (7, 9, 0.58) } else { (3, 4, 0.45) };
            cv.fill(R::new(nr.x + sh_dx, nr.y + sh_dy, nr.w, nr.h), p.shadow.alpha(sh_a));
            cv.fill(nr, if drop_hov { p.accent_soft } else { p.note_bg });
            let border_prog = ink_el_ms.map_or(1.0, |el| {
                let start = 35.0 + pos as f32 * 35.0;
                let t = ((el - start) / 210.0).clamp(0.0, 1.0);
                1.0 - (1.0 - t).powi(3)
            });
            draw_sketched_rect(cv, nr, if drop_hov || is_active { p.accent } else { p.outline }, 0, border_prog);
            draw_top_mint_tape(cv, nr.x + nr.w / 2, nr.y + 2, p, tape_hov, is_moving);
            draw_left_ring_holes(cv, nr.x + 12, nr.y + 28, nr.bottom() - 12, row_h_px, p.note_bg, p.outline, border_prog);
            draw_resize_grip(cv, nr, p.outline, p.accent, hovered_edges);
        }

        if let Some(zs) = zones_out.as_deref_mut() {
            zs.push(Zone { r: nr, hit: Hit::Note(n.id) });
        }

        let content_x = nr.x + 32;
        let content_w = (nr.w - 46).max(120);

        // Phase 1: Dashed horizontal lines inside the memo note draw smoothly first
        let mut rly = nr.y + 44;
        let mut li = 0i32;
        while rly < nr.bottom() - 12 {
            let line_prog = ink_el_ms.map_or(1.0, |el| {
                let start = 65.0 + pos as f32 * 30.0 + li as f32 * 16.0;
                let t = ((el - start) / 170.0).clamp(0.0, 1.0);
                1.0 - (1.0 - t).powi(3)
            });
            draw_dashed_hline(cv, content_x, rly, content_w, 1, p.outline.alpha(0.42), line_prog);
            rly += row_h_px;
            li += 1;
        }

        // Clickable title area (cleanly below the green top tape bar)
        let title_w = (content_w * 56 / 100).clamp(96, (content_w - 56).max(96));
        let title_hit_r = R::new(content_x - 4, nr.y + 14, title_w, 24);
        let is_renaming = renaming.is_some_and(|(rid, _)| rid == n.id);
        let title_hov = !is_renaming
            && drag.is_none()
            && moving_note_id.is_none()
            && resizing_note_id.is_none()
            && hovered_edges == 0
            && ptr.is_some_and(|(px, py)| title_hit_r.contains(px, py) && !tape_hit_r.contains(px, py));

        // Phase 2: Note heading or inline rename input box
        if let Some((_, rf)) = renaming.filter(|(rid, _)| *rid == n.id) {
            let inp = R::new(content_x - 4, nr.y + 15, title_w, 23);
            cv.rounded_fill(inp, 4, p.note_bg);
            cv.rounded_outline(inp, 4, 2, p.accent);
            let inner = R::new(inp.x + 6, inp.y, (inp.w - 12).max(20), inp.h);
            let before: String = rf.text.chars().take(rf.cur).collect();
            let bw = fonts.width(PX, &before);
            let shift = (bw - (inner.w - 6)).max(0);
            cv.push_clip(inner);
            let ty = inner.y + (inner.h - fonts.line(PX)) / 2;
            if rf.all && !rf.text.is_empty() {
                let sw = fonts.width(PX, &rf.text).min(inner.w);
                cv.rounded_fill(R::new(inner.x, ty - 1, sw, fonts.line(PX) + 2), 2, p.accent_soft);
            }
            if rf.text.is_empty() {
                cv.text(fonts, PX, inner.x, ty, "Name…", p.ink_faint);
            } else {
                cv.text(fonts, PX, inner.x - shift, ty, &rf.text, p.ink);
            }
            let cx = (inner.x + bw - shift).clamp(inner.x, inner.right() - 2);
            cv.fill(R::new(cx, ty - 1, 2, fonts.line(PX) + 2), p.accent);
            cv.pop_clip();

            let sub_x = inp.right() + 6;
            let sub_w = (content_x + content_w - sub_x).max(0);
            if sub_w > 54 {
                cv.text_right(fonts, PX, R::new(sub_x, nr.y + 17, sub_w, 20), "Enter ↵", p.accent);
            }
        } else {
            let hdr_txt_prog = ink_el_ms.map_or(1.0, |el| {
                let start = 240.0 + pos as f32 * 45.0;
                let t = ((el - start) / 190.0).clamp(0.0, 1.0);
                1.0 - (1.0 - t).powi(3)
            });
            if hdr_txt_prog > 0.01 {
                if title_hov {
                    cv.rounded_fill(title_hit_r, 4, p.accent_soft);
                    cv.fill(R::new(content_x, title_hit_r.bottom() - 2, fonts.width(PX, &n.title).min(title_w - 8), 1), p.accent);
                }
                let hdr_w = (content_w as f32 * hdr_txt_prog).round() as i32;
                let lift = ((1.0 - hdr_txt_prog) * 4.0).round() as i32;
                let saved_op = cv.opacity;
                cv.opacity *= hdr_txt_prog;
                cv.push_clip(R::new(content_x, nr.y + 12, hdr_w.max(1), 28));
                cv.text_in(fonts, PX, R::new(content_x, nr.y + 16 + lift, title_w - 6, 22), &n.title, if title_hov || accent_active { p.accent } else { p.ink });
                if !note_hov {
                    let sub_x = content_x + title_w;
                    let sub_w = (content_x + content_w - sub_x).max(0);
                    if sub_w > 40 {
                        cv.text_right(fonts, PX, R::new(sub_x, nr.y + 17 + lift, sub_w, 20), n.subtitle, p.ink_dim);
                    }
                }
                cv.pop_clip();
                cv.opacity = saved_op;
            }

            // On note hover: show crisp `+` (Add note) and `×` (Remove note) pills in top-right!
            if note_hov {
                let add_hov = ptr.is_some_and(|(px, py)| add_r.contains(px, py));
                let rem_hov = ptr.is_some_and(|(px, py)| rem_r.contains(px, py));

                cv.rounded_fill(R::new(add_r.x, add_r.y + 2, add_r.w, add_r.h), 4, p.key_side);
                cv.rounded_fill(add_r, 4, if add_hov { p.accent_soft } else { p.key_top });
                cv.rounded_outline(add_r, 4, 1, if add_hov { p.accent } else { p.outline });
                cv.text_center(fonts, PX, add_r, "+", if add_hov { p.accent } else { p.ink });

                let danger = C::hex(0xd94848);
                cv.rounded_fill(R::new(rem_r.x, rem_r.y + 2, rem_r.w, rem_r.h), 4, p.key_side);
                cv.rounded_fill(rem_r, 4, if rem_hov { danger.alpha(0.18) } else { p.key_top });
                cv.rounded_outline(rem_r, 4, 1, if rem_hov { danger } else { p.outline });
                cv.icon_in("close", rem_r, 2, if rem_hov { danger } else { p.ink });
            }
        }

        if n.items.is_empty() {
            let empty_txt = if drag.is_some() {
                "Drop keybind here…"
            } else {
                "(no binds)"
            };
            cv.text_in(fonts, PX, R::new(content_x, nr.y + 52, content_w, 22), empty_txt, p.ink_faint);
        } else {
            let note_items_fit = ((nr.h - 56) / row_h_px).max(1) as usize;
            let mut ry = nr.y + 48;
            let key_w = (content_w * 44 / 100).clamp(108, 220);
            cv.push_clip(R::new(nr.x + 2, nr.y + 44, (nr.w - 4).max(1), (nr.h - 48).max(1)));
            for (ridx, (k, desc)) in n.items.iter().take(note_items_fit).enumerate() {
                let rr = R::new(content_x, ry, content_w, row_h_px - 3);
                let is_dragged = drag.is_some_and(|d| d.from_note == n.id && d.combo == *k);
                let row_hov = edit_mode && drag.is_none() && ptr.is_some_and(|(px, py)| rr.contains(px, py));

                if row_hov {
                    cv.rounded_fill(R::new(rr.x - 4, rr.y - 1, rr.w + 8, rr.h + 2), 4, p.accent_soft);
                }

                let row_prog = ink_el_ms.map_or(1.0, |el| {
                    let start = 290.0 + pos as f32 * 45.0 + ridx as f32 * 34.0;
                    let t = ((el - start) / 220.0).clamp(0.0, 1.0);
                    1.0 - (1.0 - t).powi(3)
                });

                if row_prog > 0.01 {
                    let vis_w = ((rr.w + 8) as f32 * row_prog).round() as i32;
                    let lift = ((1.0 - row_prog) * 5.0).round() as i32;
                    let saved_op = cv.opacity;
                    cv.opacity *= if is_dragged { 0.30 } else { 0.15 + 0.85 * row_prog };
                    cv.push_clip(R::new(rr.x - 4, rr.y - 4, vis_w.max(1), rr.h + 10));
                    let lead_x = if edit_mode {
                        let gx = rr.x;
                        let gy = rr.cy() - 4 + lift;
                        for dy in [0, 4, 8] {
                            cv.fill(R::new(gx, gy + dy, 2, 2), if row_hov { p.accent } else { p.ink_faint });
                            cv.fill(R::new(gx + 4, gy + dy, 2, 2), if row_hov { p.accent } else { p.ink_faint });
                        }
                        rr.x + 12
                    } else {
                        rr.x
                    };
                    let used = draw_white_3d_keycaps(cv, fonts, lead_x, rr.cy() + lift, key_w, k, p);
                    let dx = lead_x + used.max(key_w.min(138)) + 10;
                    let dw = (rr.right() - dx).max(40);
                    cv.text_in(fonts, PX, R::new(dx, rr.y + lift, dw, rr.h), desc, p.ink);
                    cv.pop_clip();
                    cv.opacity = saved_op;
                }

                if edit_mode && drag.is_none() {
                    if let Some(zs) = zones_out.as_deref_mut() {
                        zs.push(Zone { r: rr, hit: Hit::BindRow(n.id, ridx) });
                    }
                }
                ry += row_h_px;
            }
            cv.pop_clip();
        }

        cv.opacity = saved_note_op;

        // Zone stacking (bottom -> top priority):
        //   Title -> 4 edges -> 4 corners -> hover Add/Remove buttons -> Green Tape (topmost!)
        if let Some(zs) = zones_out.as_deref_mut() {
            zs.push(Zone { r: title_hit_r, hit: Hit::NoteTitle(n.id) });
            zs.push(Zone { r: r_l, hit: Hit::NoteResize(n.id, EDGE_L) });
            zs.push(Zone { r: r_r, hit: Hit::NoteResize(n.id, EDGE_R) });
            zs.push(Zone { r: r_t, hit: Hit::NoteResize(n.id, EDGE_T) });
            zs.push(Zone { r: r_b, hit: Hit::NoteResize(n.id, EDGE_B) });
            zs.push(Zone { r: r_tl, hit: Hit::NoteResize(n.id, EDGE_L | EDGE_T) });
            zs.push(Zone { r: r_tr, hit: Hit::NoteResize(n.id, EDGE_R | EDGE_T) });
            zs.push(Zone { r: r_bl, hit: Hit::NoteResize(n.id, EDGE_L | EDGE_B) });
            zs.push(Zone { r: r_br, hit: Hit::NoteResize(n.id, EDGE_R | EDGE_B) });
            if note_hov {
                zs.push(Zone { r: add_r, hit: Hit::AddNote });
                zs.push(Zone { r: rem_r, hit: Hit::NoteRemove(n.id) });
            }
            zs.push(Zone { r: tape_hit_r, hit: Hit::NoteTape(n.id) });
        }
    }
}

struct KeysApp {
    registry: RegistryState,
    seat: SeatState,
    outputs: OutputState,
    shm: Shm,
    layer: LayerSurface,
    pool: Option<SlotPool>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    fonts: Fonts,
    w: i32,
    h: i32,
    configured: bool,
    dirty: bool,
    frame_pending: bool,
    redraw_queued: bool,
    quit: bool,
    filter: Field,
    mods: Modifiers,
    ptr: Option<(f64, f64)>,
    zones: Vec<Zone>,
    overrides: HashMap<String, usize>,
    pages: Vec<Vec<SmallNote>>,
    note_imgs: Vec<Img>,
    note_offsets: HashMap<usize, (i32, i32)>,
    note_sizes: HashMap<usize, (i32, i32)>,
    note_titles: HashMap<usize, String>,
    note_pages: HashMap<usize, usize>,
    custom_notes: Vec<usize>,
    hidden_notes: HashSet<usize>,
    note_move: Option<NoteMove>,
    note_resize: Option<NoteResize>,
    renaming: Option<(usize, Field)>,
    last_clip: R,
    last_base_rects: HashMap<usize, R>,
    last_live_rects: HashMap<usize, R>,
    last_tape_click: Option<(usize, Instant)>,
    last_resize_click: Option<(usize, Instant)>,
    page: usize,
    page_anim: Option<PageAnim>,
    page_drag: Option<PageDrag>,
    ink_anim: Option<Instant>,
    dark: bool,
    accent_sync: bool,
    minimal: bool,
    synced_accent: Option<u32>,
    settings_open: bool,
    edit_mode: bool,
    last_paper_click: Option<Instant>,
    drag: Option<DragItem>,
    hover_page_at: Option<(usize, Instant)>,
}

impl KeysApp {
    fn hover(&self, r: R) -> bool {
        self.ptr.is_some_and(|(x, y)| r.contains(x, y))
    }

    fn hit_at(&self, x: f64, y: f64) -> Option<Hit> {
        self.zones.iter().rev().find(|z| z.r.contains(x, y)).map(|z| z.hit)
    }

    fn reload_pages(&mut self) {
        self.pages = parse_niri_pages(
            &self.overrides,
            &self.note_titles,
            &self.note_pages,
            &self.custom_notes,
            &self.hidden_notes,
            self.minimal,
        );
    }

    fn add_note_on_current_page(&mut self) {
        let cur_pg = self.page.min(if self.minimal { 2 } else { 1 });
        if self.pages.get(cur_pg).map_or(0, Vec::len) >= 6 {
            return;
        }
        let mut new_id = 8usize;
        while new_id < MAX_NOTE_ID && self.custom_notes.contains(&new_id) {
            new_id += 1;
        }
        if new_id >= MAX_NOTE_ID {
            return;
        }
        self.custom_notes.push(new_id);
        self.note_pages.insert(new_id, cur_pg);
        save_custom_notes(&self.custom_notes);
        save_note_pages(&self.note_pages);
        self.reload_pages();

        // Immediately focus inline rename on the newly created sticky note
        let mut f = Field::default();
        f.set(&default_note_title(new_id));
        f.select_all();
        self.renaming = Some((new_id, f));
        self.ink_anim = None;
        self.dirty = true;
    }

    fn remove_note(&mut self, note_id: usize) {
        if self.renaming.as_ref().is_some_and(|(rid, _)| *rid == note_id) {
            self.renaming = None;
        }
        if note_id < 8 {
            self.hidden_notes.insert(note_id);
            save_hidden_notes(&self.hidden_notes);
        } else {
            self.custom_notes.retain(|&id| id != note_id);
            self.note_pages.remove(&note_id);
            self.note_titles.remove(&note_id);
            self.note_offsets.remove(&note_id);
            self.note_sizes.remove(&note_id);
            self.overrides.retain(|_, v| *v != note_id);
            save_custom_notes(&self.custom_notes);
            save_note_pages(&self.note_pages);
            save_note_titles(&self.note_titles);
            save_note_offsets(&self.note_offsets);
            save_note_sizes(&self.note_sizes);
            save_layout_overrides(&self.overrides);
        }
        self.reload_pages();
        self.dirty = true;
    }

    fn move_note_to_page(&mut self, note_id: usize, target_pg: usize) {
        let max_pg = if self.minimal { 2 } else { 1 };
        let target_pg = target_pg.min(max_pg);
        let cur_pg = self
            .pages
            .iter()
            .position(|pg| pg.iter().any(|n| n.id == note_id))
            .unwrap_or(self.page.min(max_pg));
        if cur_pg == target_pg {
            return;
        }

        if self.pages.get(target_pg).map_or(0, Vec::len) >= 6 {
            if let Some(last) = self.pages[target_pg].last() {
                let swap_id = last.id;
                if swap_id != note_id {
                    self.note_pages.insert(swap_id, cur_pg);
                    self.note_offsets.remove(&swap_id);
                }
            }
        }

        if note_id < 8 && target_pg == note_id / 4 {
            self.note_pages.remove(&note_id);
        } else {
            self.note_pages.insert(note_id, target_pg);
        }
        self.note_offsets.remove(&note_id);
        save_note_pages(&self.note_pages);
        save_note_offsets(&self.note_offsets);
        self.reload_pages();
        self.jump_page(target_pg);
        self.dirty = true;
    }

    fn commit_rename(&mut self) {
        if let Some((id, field)) = self.renaming.take() {
            let trimmed = field.text.trim();
            if trimmed.is_empty() || trimmed == default_note_title(id) {
                self.note_titles.remove(&id);
            } else {
                self.note_titles.insert(id, trimmed.to_string());
            }
            save_note_titles(&self.note_titles);
            self.reload_pages();
            self.dirty = true;
        }
    }

    fn active_pages(&self) -> Vec<Vec<SmallNote>> {
        let max_pgs = if self.minimal { self.pages.len() } else { self.pages.len().min(2) };
        let base = &self.pages[..max_pgs];
        let ql = self.filter.text.trim().to_lowercase();
        if ql.is_empty() {
            return base.to_vec();
        }
        let toks: Vec<&str> = ql.split_whitespace().collect();
        let mut matched_notes = Vec::new();
        for pg in base {
            for n in pg {
                let items: Vec<(String, String)> = n
                    .items
                    .iter()
                    .filter(|(k, d)| {
                        let hay = format!("{} {} {} {}", n.title, n.subtitle, k, d).to_lowercase();
                        toks.iter().all(|t| hay.contains(t))
                    })
                    .cloned()
                    .collect();
                if !items.is_empty() {
                    matched_notes.push(SmallNote {
                        id: n.id,
                        title: n.title.clone(),
                        subtitle: n.subtitle,
                        items,
                    });
                }
            }
        }
        if matched_notes.is_empty() {
            vec![vec![]]
        } else {
            matched_notes.chunks(4).map(|c| c.to_vec()).collect()
        }
    }

    fn turn_page(&mut self, dir: i32) {
        let total = self.active_pages().len().max(1);
        if total <= 1 {
            return;
        }
        let from = self.page.min(total - 1);
        let next = (from as i32 + dir).clamp(0, total as i32 - 1) as usize;
        if next != from {
            self.page = next;
            self.page_anim = Some(PageAnim {
                from_pg: from,
                to_pg: next,
                dir: dir.signum(),
                start_frac: 0.0,
                end_frac: 1.0,
                started_at: Instant::now(),
                dur_s: 0.28,
            });
            self.ink_anim = None;
            self.dirty = true;
        }
    }

    fn jump_page(&mut self, target: usize) {
        let total = self.active_pages().len().max(1);
        let target = target.min(total - 1);
        if target != self.page {
            let dir = if target > self.page { 1 } else { -1 };
            let from = self.page;
            self.page = target;
            self.page_anim = Some(PageAnim {
                from_pg: from,
                to_pg: target,
                dir,
                start_frac: 0.0,
                end_frac: 1.0,
                started_at: Instant::now(),
                dur_s: 0.28,
            });
            self.ink_anim = None;
            self.dirty = true;
        }
    }

    fn move_bind_to_note(&mut self, combo: &str, target_note_id: usize) {
        self.overrides.insert(combo.to_string(), target_note_id.min(MAX_NOTE_ID - 1));
        save_layout_overrides(&self.overrides);
        self.reload_pages();
        self.dirty = true;
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured || !self.dirty || self.w <= 0 || self.h <= 0 {
            return;
        }
        if self.frame_pending {
            self.redraw_queued = true;
            return;
        }
        self.dirty = false;
        self.redraw_queued = false;
        let (w, h) = (self.w, self.h);
        let need = (w * h * 4) as usize;
        if self.pool.as_ref().map(|p| p.len() < need).unwrap_or(true) {
            self.pool = SlotPool::new(need * 2, &self.shm).ok();
        }
        let Some(pool) = self.pool.as_mut() else { return };
        let Ok((buffer, bytes)) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else {
            return;
        };
        let buf = unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr() as *mut u32, bytes.len() / 4) };
        let active_accent = if self.accent_sync { self.synced_accent } else { None };
        let p = notebook_palette(self.dark, active_accent);

        let pages = self.active_pages();
        let total_pages = pages.len().max(1);
        if self.page >= total_pages {
            self.page = total_pages.saturating_sub(1);
            self.page_anim = None;
        }

        let mut animating = false;

        // 1. Bounded ink + sketch startup animation (~780ms total, then stops -> 0% idle CPU)
        let ink_el_ms = if let Some(at) = self.ink_anim {
            let el = at.elapsed().as_secs_f32() * 1000.0;
            if el < 880.0 {
                animating = true;
                Some(el)
            } else {
                self.ink_anim = None;
                None
            }
        } else {
            None
        };

        // Window geometry:
        //   Full    = current full-desktop size (2 pages)
        //   Minimal = roomier centered notebook (3 pages, keeps all 4 sticky notes full-size with steady height)
        let frame = if self.minimal {
            let fw = (w * 82 / 100).max(1340).min((w - 76).max(340));
            let fh = (h * 86 / 100).max(810).min((h - 64).max(280));
            R::new((w - fw) / 2, ((h - fh) / 2 - 4).max(14), fw, fh)
        } else {
            let gap_x = 24;
            let gap_y = 20;
            R::new(gap_x, gap_y, (w - gap_x * 2).max(340), (h - gap_y * 2 - 10).max(280))
        };
        let sheet = frame.inset(if self.minimal { 10 } else { 12 });

        // 2. Active page transition (either live mouse drag OR smooth ease-out completion/spring-back)
        //    Respects real Page 1 / Last Page boundaries (no infinite loop; gentle rubber-band at edges)
        let sheet_w_est = sheet.w.max(320) as f32;
        let mut edge_bounce_ox: i32 = 0;
        let transition: Option<(usize, usize, i32, f32)> = if let Some(pd) = self.page_drag.as_ref().filter(|d| d.active) {
            let dx = pd.cur_x - pd.start_x;
            if dx.abs() >= 1.0 && total_pages > 1 {
                let dir = if dx < 0.0 { 1 } else { -1 };
                let target_i = self.page as i32 + dir;
                if target_i >= 0 && (target_i as usize) < total_pages {
                    let frac = (dx.abs() as f32 / (sheet_w_est * 0.62)).clamp(0.0, 1.0);
                    Some((self.page, target_i as usize, dir, frac))
                } else {
                    // Past first or last page -> damped rubber-band pull (max ~34px), no wrap!
                    let pull = (dx.abs() as f32 / (dx.abs() as f32 + 180.0)) * 38.0;
                    edge_bounce_ox = if dx < 0.0 { -pull.round() as i32 } else { pull.round() as i32 };
                    None
                }
            } else {
                None
            }
        } else if let Some(pa) = self.page_anim.as_ref() {
            let u = (pa.started_at.elapsed().as_secs_f32() / pa.dur_s).clamp(0.0, 1.0);
            if u < 1.0 && pa.from_pg < total_pages && pa.to_pg < total_pages {
                animating = true;
                // Smooth cubic ease-out for silky page turn
                let ease = 1.0 - (1.0 - u).powi(3);
                let frac = pa.start_frac + (pa.end_frac - pa.start_frac) * ease;
                Some((pa.from_pg, pa.to_pg, pa.dir, frac))
            } else {
                self.page_anim = None;
                None
            }
        } else {
            None
        };

        // 3. Left-side Pages Popup slide-in while dragging a bind OR moving a whole sticky note
        let popup_started = self
            .drag
            .as_ref()
            .map(|d| d.started_at)
            .or_else(|| self.note_move.as_ref().and_then(|m| m.moved_at));
        let show_pages_popup = popup_started.is_some();
        let drag_popup_e = if let Some(st) = popup_started {
            let t = (st.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
            if t < 1.0 {
                animating = true;
            }
            1.0 - (1.0 - t).powi(3)
        } else {
            0.0
        };

        if let Some((hp, at)) = self.hover_page_at {
            if self.drag.is_some() && hp != self.page {
                if at.elapsed() >= Duration::from_millis(240) {
                    self.hover_page_at = None;
                    self.jump_page(hp);
                    animating = true;
                } else {
                    animating = true;
                }
            }
        }

        let mut zones = Vec::with_capacity(48);
        let mut cv = Canvas::new(buf, w, h);
        cv.clear(p.dim);
        zones.push(Zone { r: R::new(0, 0, w, h), hit: Hit::Close });

        // Soft cast desk drop shadow beneath the 3D white frame
        cv.rounded_fill(R::new(frame.x + 8, frame.y + 15, frame.w, frame.h), 12, p.shadow.alpha(0.75));
        cv.rounded_fill(R::new(frame.x + 4, frame.y + 10, frame.w, frame.h), 12, p.shadow.alpha(0.55));

        // 3D extruded bottom/right side wall (sculpted white in Light mode, matte dark in Dark mode)
        let wall_bot = R::new(frame.x + 2, frame.y + 9, frame.w, frame.h);
        cv.rounded_fill(wall_bot, 11, p.frame_wall_bot);
        cv.rounded_outline(wall_bot, 11, 2, p.outline);
        let wall_mid = R::new(frame.x + 1, frame.y + 5, frame.w, frame.h);
        cv.rounded_fill(wall_mid, 11, p.frame_wall_mid);
        cv.rounded_outline(wall_mid, 11, 2, p.outline);

        // Raised 3D bezel face + sculpted inner highlight/shadow bevels
        cv.rounded_fill(frame, 11, p.frame_face);
        cv.fill(R::new(frame.x + 10, frame.bottom() - 6, frame.w - 20, 4), p.frame_bevel_bot);
        cv.fill(R::new(frame.right() - 6, frame.y + 10, 4, frame.h - 20), p.frame_bevel_right);
        cv.fill(R::new(frame.x + 12, frame.y + 3, frame.w - 24, 2), p.frame_rim_hi);
        cv.rounded_outline(frame, 11, 2, if self.edit_mode { p.accent } else { p.outline });
        zones.push(Zone { r: frame, hit: Hit::Paper });

        // Recessed inner white ruled notebook sheet inside the 3D white border
        cv.rounded_fill(sheet, 5, p.sheet_bg);
        // Subtle inner recess shadow along top & left so the 3D white frame visibly rises above the paper
        cv.fill(R::new(sheet.x + 2, sheet.y + 2, sheet.w - 4, 3), p.shadow.alpha(0.22));
        cv.fill(R::new(sheet.x + 2, sheet.y + 2, 3, sheet.h - 4), p.shadow.alpha(0.18));
        cv.rounded_outline(sheet, 5, 2, p.outline.alpha(0.85));

        // Hand-sketched ruled notebook lines across the white chart + sketched left margin
        let inner_sheet = sheet.inset(3);
        cv.push_clip(inner_sheet);
        let mut ly = sheet.y + 34;
        let mut row_i = 0i32;
        while ly < sheet.bottom() - 8 {
            let line_p = ink_el_ms.map_or(1.0, |el| {
                let start = (row_i as f32 * 10.0).min(240.0);
                ((el - start) / 220.0).clamp(0.0, 1.0)
            });
            draw_sketched_hline(
                &mut cv,
                sheet.x + 4,
                ly,
                sheet.w - 8,
                1,
                p.rule_line,
                row_i * 53 + 7,
                line_p,
                None,
            );
            ly += 28;
            row_i += 1;
        }
        let margin_x = sheet.x + if self.minimal { 34 } else { 42 };
        let margin_p = ink_el_ms.map_or(1.0, |el| (el / 260.0).clamp(0.0, 1.0));
        draw_sketched_vline(&mut cv, margin_x, sheet.y + 4, sheet.h - 8, 2, p.margin_line, 991, margin_p);
        let hole_sz = if self.minimal { 10 } else { 14 };
        let hole_x = sheet.x + ((margin_x - sheet.x) - hole_sz) / 2;
        for frac in [20, 50, 80] {
            let hy = sheet.y + sheet.h * frac / 100;
            cv.rounded_fill(R::new(hole_x, hy - hole_sz / 2, hole_sz, hole_sz), hole_sz / 2, p.sheet_edge);
            cv.rounded_outline(R::new(hole_x, hy - hole_sz / 2, hole_sz, hole_sz), hole_sz / 2, 1, p.outline.alpha(0.35));
        }
        cv.pop_clip();

        // ── Paginated Notes Area (Silky Drag / Flip Page Transition) ────────
        let foot_h = 38;
        let pad_side = if self.minimal { 18 } else { 24 };
        let pad_top = if self.minimal { 14 } else { 18 };
        let body = R::new(
            margin_x + pad_side,
            sheet.y + pad_top,
            (sheet.right() - (margin_x + pad_side) - pad_side).max(280),
            (sheet.h - pad_top - 6 - foot_h).max(200),
        );
        let clip_page = R::new(margin_x + 4, sheet.y + 4, (sheet.right() - margin_x - 8).max(40), sheet.h - foot_h - 4);
        self.last_clip = clip_page;
        let moving_id = self.note_move.as_ref().map(|m| m.id);
        let resizing_note = self.note_resize.as_ref().map(|r| (r.id, r.edges));
        let moving_over_page_drop = self.note_move.as_ref().is_some_and(|m| m.moved)
            && self
                .ptr
                .and_then(|(px, py)| self.hit_at(px, py))
                .is_some_and(|h| matches!(h, Hit::PageDrop(pi) if pi != self.page));

        cv.push_clip(clip_page);
        if let Some((from_pg, to_pg, dir, frac)) = transition {
            let travel = body.w + 48;
            let lift_y = -((frac * std::f32::consts::PI).sin() * 6.0).round() as i32;
            let saved_ox = cv.ox;
            let saved_oy = cv.oy;
            let saved_op = cv.opacity;

            // Outgoing page slides smoothly away with gentle paper lift
            cv.ox = saved_ox - (dir as f32 * travel as f32 * frac).round() as i32;
            cv.oy = saved_oy + lift_y / 2;
            cv.opacity = saved_op * (1.0 - frac * 0.65);
            draw_notes_page(&mut cv, &mut self.fonts, body, clip_page, &pages[from_pg], &self.note_imgs, &self.note_offsets, &self.note_sizes, None, None, None, active_accent.is_some(), self.minimal, &p, None, false, None, None, false, None, None, None);

            // Incoming page slides smoothly in from the opposite side
            cv.ox = saved_ox + (dir as f32 * travel as f32 * (1.0 - frac)).round() as i32;
            cv.oy = saved_oy + lift_y;
            cv.opacity = saved_op * (0.28 + 0.72 * frac);
            draw_notes_page(
                &mut cv,
                &mut self.fonts,
                body,
                clip_page,
                &pages[to_pg],
                &self.note_imgs,
                &self.note_offsets,
                &self.note_sizes,
                None,
                None,
                None,
                active_accent.is_some(),
                self.minimal,
                &p,
                None,
                self.edit_mode,
                self.ptr,
                self.drag.as_ref(),
                false,
                None,
                None,
                None,
            );

            cv.ox = saved_ox;
            cv.oy = saved_oy;
            cv.opacity = saved_op;

            // Realistic multi-band notebook page-turn curl shadow sweeping across the sheet
            let sweep = if dir > 0 { 1.0 - frac } else { frac };
            let crease_x = clip_page.x + (sweep * clip_page.w as f32).round() as i32;
            let k = (frac * std::f32::consts::PI).sin().max(0.25);
            let ch = clip_page.h;
            let cy = clip_page.y;
            cv.fill(R::new(crease_x - 26, cy, 12, ch), p.shadow.alpha(0.08 * k));
            cv.fill(R::new(crease_x - 14, cy, 10, ch), p.shadow.alpha(0.16 * k));
            cv.fill(R::new(crease_x - 4, cy, 4, ch), p.shadow.alpha(0.26 * k));
            cv.fill(R::new(crease_x, cy, 3, ch), p.sheet_bg.alpha(0.92 * k));
            cv.fill(R::new(crease_x + 3, cy, 2, ch), p.sheet_edge_dark.alpha(0.85 * k));
            cv.fill(R::new(crease_x + 5, cy, 12, ch), p.shadow.alpha(0.12 * k));
        } else if pages[self.page].is_empty() && !self.filter.text.trim().is_empty() {
            let msg = format!("No binds matching \"{}\"", self.filter.text.trim());
            cv.text_center(&mut self.fonts, PX, body, &msg, p.ink_dim);
        } else {
            let saved_ox = cv.ox;
            cv.ox = saved_ox + edge_bounce_ox;
            self.last_base_rects.clear();
            self.last_live_rects.clear();
            draw_notes_page(
                &mut cv,
                &mut self.fonts,
                body,
                clip_page,
                &pages[self.page],
                &self.note_imgs,
                &self.note_offsets,
                &self.note_sizes,
                moving_id,
                resizing_note,
                self.renaming.as_ref().map(|(id, f)| (*id, f)),
                active_accent.is_some(),
                self.minimal,
                &p,
                ink_el_ms,
                self.edit_mode,
                self.ptr,
                self.drag.as_ref(),
                moving_over_page_drop,
                Some(&mut zones),
                Some(&mut self.last_base_rects),
                Some(&mut self.last_live_rects),
            );
            cv.ox = saved_ox;
        }
        cv.pop_clip();

        // ── Clean Minimal Bottom Strip (No Prev/Next buttons — just status + page dots) ──
        let foot_y = sheet.bottom() - foot_h + 4;
        let status_txt = if self.renaming.is_some() {
            "Renaming sticky note — type name and press Enter to save  (Esc to cancel)".to_string()
        } else if self.note_resize.is_some() {
            "Resizing note — release to save size  (double-click corner to reset)".to_string()
        } else if self.note_move.is_some() {
            "Moving sticky note — drop on page, or drop onto left PAGES popup to move to another page".to_string()
        } else if self.drag.is_some() {
            "Drop on any note, or hover left Pages popup to switch page".to_string()
        } else if self.edit_mode {
            "Arrange Mode — drag a bind row OR drag a sticky note (green tape / card) onto left PAGES popup".to_string()
        } else if !self.filter.text.trim().is_empty() {
            format!("Filter results  ·  Page {} / {}", self.page + 1, total_pages)
        } else if self.page == 0 {
            format!("Page 1 / {}  ·  Everyday Essentials  ·  Drag left for next page  ·  Double-click to arrange", total_pages)
        } else if self.minimal && self.page == 2 {
            format!("Page 3 / {} (End)  ·  Minimal Extra Page  ·  Drag right to go back", total_pages)
        } else if self.page + 1 >= total_pages {
            format!("Page {} / {} (End)  ·  Extra & Rare Niri Binds  ·  Drag right to go back", self.page + 1, total_pages)
        } else {
            format!("Page {} / {}  ·  Extra & Rare Niri Binds  ·  Drag left/right to turn page", self.page + 1, total_pages)
        };
        cv.text_in(
            &mut self.fonts,
            PX,
            R::new(body.x, foot_y + 3, (body.w - 340).max(120), 22),
            &status_txt,
            if self.edit_mode { p.accent } else { p.ink_dim },
        );

        let mut right_x = sheet.right() - 20;

        // Settings 3D button in bottom-right of key menu (opens Theme Light / Dark popover)
        let set_w = 96;
        let set_r = R::new(right_x - set_w, foot_y + 1, set_w, 24);
        let set_hov = self.hover(set_r) || self.settings_open;
        let set_slab = R::new(set_r.x, set_r.y + 3, set_r.w, set_r.h);
        cv.rounded_fill(set_slab, 5, p.key_side);
        cv.rounded_outline(set_slab, 5, 2, if self.settings_open { p.accent } else { p.outline });
        cv.rounded_fill(set_r, 5, if set_hov { p.accent_soft } else { p.key_top });
        cv.rounded_outline(set_r, 5, 2, if self.settings_open { p.accent } else { p.outline });
        cv.icon(if self.dark { "moon" } else { "sun" }, set_r.x + 8, set_r.cy() - 7, 2, if self.settings_open { p.accent } else { p.ink });
        cv.text_in(&mut self.fonts, PX, R::new(set_r.x + 26, set_r.y, set_r.w - 30, set_r.h), "Settings", if self.settings_open { p.accent } else { p.ink });
        zones.push(Zone { r: set_r, hit: Hit::SettingsBtn });
        right_x = set_r.x - 10;

        // "+ Note" 3D button right beside Settings to add a new sticky note on the current page
        if pages[self.page].len() < 6 && self.filter.text.trim().is_empty() {
            let add_w = 72;
            let add_r = R::new(right_x - add_w, foot_y + 1, add_w, 24);
            let add_hov = self.hover(add_r);
            let aslab = R::new(add_r.x, add_r.y + 3, add_r.w, add_r.h);
            cv.rounded_fill(aslab, 5, p.key_side);
            cv.rounded_outline(aslab, 5, 2, if add_hov { p.accent } else { p.outline });
            cv.rounded_fill(add_r, 5, if add_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(add_r, 5, 2, if add_hov { p.accent } else { p.outline });
            cv.text_center(&mut self.fonts, PX, add_r, "+ Note", if add_hov { p.accent } else { p.ink });
            zones.push(Zone { r: add_r, hit: Hit::AddNote });
            right_x = add_r.x - 12;
        } else {
            right_x -= 4;
        }

        // Clean page indicator pips next to Settings
        if total_pages > 1 {
            let mut total_w = 0;
            for pi in 0..total_pages {
                total_w += if pi == self.page { 18 } else { 7 };
                if pi + 1 < total_pages {
                    total_w += 7;
                }
            }
            let mut dx = right_x - total_w;
            let dy = foot_y + 11;
            for pi in 0..total_pages {
                let active = pi == self.page;
                let pw = if active { 18 } else { 7 };
                cv.rounded_fill(R::new(dx, dy, pw, 6), 3, if active { if self.accent_sync && self.synced_accent.is_some() { p.accent } else { p.ink } } else { p.sheet_edge_dark });
                dx += pw + 7;
            }
            right_x -= total_w + 14;
        }

        let has_custom_layout = !self.overrides.is_empty()
            || !self.note_offsets.is_empty()
            || !self.note_sizes.is_empty()
            || !self.note_titles.is_empty()
            || !self.note_pages.is_empty()
            || !self.custom_notes.is_empty()
            || !self.hidden_notes.is_empty();
        if self.edit_mode && has_custom_layout {
            let rw = 74;
            let rr = R::new(right_x - rw, foot_y + 1, rw, 24);
            let rhov = self.hover(rr);
            let rslab = R::new(rr.x, rr.y + 3, rr.w, rr.h);
            cv.rounded_fill(rslab, 5, p.key_side);
            cv.rounded_outline(rslab, 5, 2, p.outline);
            cv.rounded_fill(rr, 5, if rhov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(rr, 5, 2, p.outline);
            cv.text_center(&mut self.fonts, PX, rr, "Reset", p.ink);
            zones.push(Zone { r: rr, hit: Hit::ResetLayout });
        }

        // ── Settings Popover Card (Theme: Light/Dark + Size: Full/Minimal + Accent Sync + Reset) ──
        if self.settings_open {
            let pop_w = 248;
            let pop_h = if has_custom_layout { 248 } else { 210 };
            let pop_x = (set_r.right() - pop_w).max(sheet.x + 12);
            let pop_y = (set_r.y - 10 - pop_h).max(sheet.y + 12);
            let pop = R::new(pop_x, pop_y, pop_w, pop_h);

            cv.rounded_fill(R::new(pop.x + 5, pop.y + 8, pop.w, pop.h), 8, p.shadow);
            cv.rounded_fill(R::new(pop.x + 1, pop.y + 4, pop.w, pop.h), 7, p.key_side);
            cv.rounded_outline(R::new(pop.x + 1, pop.y + 4, pop.w, pop.h), 7, 2, p.outline);
            cv.rounded_fill(pop, 7, p.note_bg);
            cv.rounded_outline(pop, 7, 2, p.outline);
            zones.push(Zone { r: pop, hit: Hit::SettingsPanel });

            cv.text_in(&mut self.fonts, PX, R::new(pop.x + 14, pop.y + 8, 110, 22), "SETTINGS", p.ink_dim);
            cv.text_right(&mut self.fonts, PX, R::new(pop.x + 100, pop.y + 9, pop.w - 114, 20), "Ctrl+T / M", p.ink_faint);
            draw_sketched_hline(&mut cv, pop.x + 12, pop.y + 32, pop.w - 24, 1, p.note_rule, 777, 1.0, None);

            cv.text_in(&mut self.fonts, PX, R::new(pop.x + 14, pop.y + 38, pop.w - 28, 18), "Theme", p.ink_dim);

            let btn_w = (pop.w - 28 - 10) / 2;
            let btn_y = pop.y + 58;
            let btn_h = 26;

            // Light theme button
            let light_r = R::new(pop.x + 14, btn_y, btn_w, btn_h);
            let light_act = !self.dark;
            let light_hov = self.hover(light_r);
            let lslab = R::new(light_r.x, light_r.y + 3, light_r.w, light_r.h);
            cv.rounded_fill(lslab, 5, p.key_side);
            cv.rounded_outline(lslab, 5, 2, if light_act { p.accent } else { p.outline });
            cv.rounded_fill(light_r, 5, if light_act || light_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(light_r, 5, 2, if light_act { p.accent } else { p.outline });
            cv.icon("sun", light_r.x + 10, light_r.cy() - 7, 2, if light_act { p.accent } else { p.ink });
            cv.text_in(&mut self.fonts, PX, R::new(light_r.x + 30, light_r.y, light_r.w - 34, light_r.h), "Light", if light_act { p.accent } else { p.ink });
            zones.push(Zone { r: light_r, hit: Hit::SetThemeLight });

            // Dark theme button
            let dark_r = R::new(light_r.right() + 10, btn_y, btn_w, btn_h);
            let dark_act = self.dark;
            let dark_hov = self.hover(dark_r);
            let dslab = R::new(dark_r.x, dark_r.y + 3, dark_r.w, dark_r.h);
            cv.rounded_fill(dslab, 5, p.key_side);
            cv.rounded_outline(dslab, 5, 2, if dark_act { p.accent } else { p.outline });
            cv.rounded_fill(dark_r, 5, if dark_act || dark_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(dark_r, 5, 2, if dark_act { p.accent } else { p.outline });
            cv.icon("moon", dark_r.x + 10, dark_r.cy() - 7, 2, if dark_act { p.accent } else { p.ink });
            cv.text_in(&mut self.fonts, PX, R::new(dark_r.x + 30, dark_r.y, dark_r.w - 34, dark_r.h), "Dark", if dark_act { p.accent } else { p.ink });
            zones.push(Zone { r: dark_r, hit: Hit::SetThemeDark });

            // Window Size section (Full | Minimal)
            let sz_lbl_y = btn_y + 36;
            cv.text_in(&mut self.fonts, PX, R::new(pop.x + 14, sz_lbl_y, pop.w - 28, 18), "Window Size", p.ink_dim);
            let sz_y = sz_lbl_y + 20;

            let full_r = R::new(pop.x + 14, sz_y, btn_w, btn_h);
            let full_act = !self.minimal;
            let full_hov = self.hover(full_r);
            let fslab = R::new(full_r.x, full_r.y + 3, full_r.w, full_r.h);
            cv.rounded_fill(fslab, 5, p.key_side);
            cv.rounded_outline(fslab, 5, 2, if full_act { p.accent } else { p.outline });
            cv.rounded_fill(full_r, 5, if full_act || full_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(full_r, 5, 2, if full_act { p.accent } else { p.outline });
            cv.text_center(&mut self.fonts, PX, full_r, "Full", if full_act { p.accent } else { p.ink });
            zones.push(Zone { r: full_r, hit: Hit::SetSizeFull });

            let min_r = R::new(full_r.right() + 10, sz_y, btn_w, btn_h);
            let min_act = self.minimal;
            let min_hov = self.hover(min_r);
            let mslab = R::new(min_r.x, min_r.y + 3, min_r.w, min_r.h);
            cv.rounded_fill(mslab, 5, p.key_side);
            cv.rounded_outline(mslab, 5, 2, if min_act { p.accent } else { p.outline });
            cv.rounded_fill(min_r, 5, if min_act || min_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(min_r, 5, 2, if min_act { p.accent } else { p.outline });
            cv.text_center(&mut self.fonts, PX, min_r, "Minimal", if min_act { p.accent } else { p.ink });
            zones.push(Zone { r: min_r, hit: Hit::SetSizeMinimal });

            // Accent Sync section
            let acc_lbl_y = sz_y + 36;
            cv.text_in(&mut self.fonts, PX, R::new(pop.x + 14, acc_lbl_y, pop.w - 28, 18), "Accent", p.ink_dim);
            let acc_r = R::new(pop.x + 14, acc_lbl_y + 20, pop.w - 28, 26);
            let acc_hov = self.hover(acc_r);
            let aslab = R::new(acc_r.x, acc_r.y + 3, acc_r.w, acc_r.h);
            cv.rounded_fill(aslab, 5, p.key_side);
            cv.rounded_outline(aslab, 5, 2, if self.accent_sync { p.accent } else { p.outline });
            cv.rounded_fill(acc_r, 5, if self.accent_sync || acc_hov { p.accent_soft } else { p.key_top });
            cv.rounded_outline(acc_r, 5, 2, if self.accent_sync { p.accent } else { p.outline });

            // Live accent color swatch
            let sw = R::new(acc_r.x + 9, acc_r.cy() - 6, 12, 12);
            let sw_col = if self.accent_sync { p.accent } else { p.tape_bg };
            cv.rounded_fill(sw, 3, sw_col);
            cv.rounded_outline(sw, 3, 1, p.outline);

            cv.text_in(
                &mut self.fonts,
                PX,
                R::new(acc_r.x + 28, acc_r.y, acc_r.w - 102, acc_r.h),
                "Accent Sync",
                if self.accent_sync { p.accent } else { p.ink },
            );
            let state_lbl = if !self.accent_sync {
                "OFF".to_string()
            } else if let Some(rgb) = self.synced_accent {
                format!("#{:06X}", rgb)
            } else {
                "ON".to_string()
            };
            cv.text_right(
                &mut self.fonts,
                PX,
                R::new(acc_r.right() - 78, acc_r.y, 68, acc_r.h),
                &state_lbl,
                if self.accent_sync { p.accent } else { p.ink_dim },
            );
            zones.push(Zone { r: acc_r, hit: Hit::ToggleAccentSync });

            if has_custom_layout {
                let rst_r = R::new(pop.x + 14, acc_r.bottom() + 12, pop.w - 28, 26);
                let rst_hov = self.hover(rst_r);
                let rslab = R::new(rst_r.x, rst_r.y + 3, rst_r.w, rst_r.h);
                cv.rounded_fill(rslab, 5, p.key_side);
                cv.rounded_outline(rslab, 5, 2, p.outline);
                cv.rounded_fill(rst_r, 5, if rst_hov { p.accent_soft } else { p.key_top });
                cv.rounded_outline(rst_r, 5, 2, p.outline);
                cv.text_center(&mut self.fonts, PX, rst_r, "Reset Layout & Names", p.ink);
                zones.push(Zone { r: rst_r, hit: Hit::ResetLayout });
            }
        }

        // ── Left-Side Pages Popup Drawer (Slides Out While Dragging a Bind or Whole Sticky Note!) ──
        if show_pages_popup {
            let pop_w = 152;
            let item_h = 54;
            let item_gap = 10;
            let pop_h = 38 + total_pages as i32 * item_h + (total_pages.saturating_sub(1) as i32) * item_gap + 14;
            let slide_x = ((1.0 - drag_popup_e) * -(pop_w as f32 + 20.0)).round() as i32;
            let pop_x = sheet.x + 12 + slide_x;
            let pop_y = sheet.y + (sheet.h - pop_h) / 2;
            let pop = R::new(pop_x, pop_y, pop_w, pop_h);

            cv.rounded_fill(R::new(pop.x + 4, pop.y + 6, pop.w, pop.h), 7, p.shadow);
            cv.rounded_fill(R::new(pop.x + 1, pop.y + 4, pop.w, pop.h), 6, p.key_side);
            cv.rounded_outline(R::new(pop.x + 1, pop.y + 4, pop.w, pop.h), 6, 2, p.outline);
            cv.rounded_fill(pop, 6, p.note_bg);
            cv.rounded_outline(pop, 6, 2, p.outline);

            cv.text_in(&mut self.fonts, PX, R::new(pop.x + 12, pop.y + 8, pop.w - 24, 22), "PAGES", p.ink_dim);
            draw_sketched_hline(&mut cv, pop.x + 10, pop.y + 31, pop.w - 20, 1, p.note_rule, 555, 1.0, None);

            for pi in 0..total_pages {
                let pr = R::new(pop.x + 10, pop.y + 38 + pi as i32 * (item_h + item_gap), pop.w - 20, item_h);
                let is_cur = pi == self.page;
                let phov = self.hover(pr);
                let pbg = if phov {
                    p.accent_soft
                } else if is_cur {
                    p.note_fold
                } else {
                    p.note_bg
                };
                cv.rounded_fill(R::new(pr.x, pr.y + 2, pr.w, pr.h), 5, p.key_side);
                cv.rounded_fill(pr, 5, pbg);
                cv.rounded_outline(pr, 5, 2, if phov || is_cur { p.accent } else { p.outline });

                let lbl = format!("Page {}", pi + 1);
                let sub = if self.note_move.is_some() && phov && !is_cur {
                    "Drop note here"
                } else {
                    match pi {
                        0 => "Everyday",
                        1 => "Extra Niri",
                        _ => "Minimal Extra",
                    }
                };
                cv.text_in(&mut self.fonts, PX, R::new(pr.x + 10, pr.y + 7, pr.w - 20, 20), &lbl, p.ink);
                cv.text_in(&mut self.fonts, PX, R::new(pr.x + 10, pr.y + 27, pr.w - 20, 18), sub, p.ink_dim);
                zones.push(Zone { r: pr, hit: Hit::PageDrop(pi) });
            }
        }

        // ── Floating Dragged Keybind Slip Under Cursor ───────────────────────
        if let Some(d) = self.drag.as_ref() {
            let dw = 290;
            let dh = 36;
            let dx = (d.x as i32 - dw / 2).clamp(8, (w - dw - 8).max(8));
            let dy = (d.y as i32 - dh / 2).clamp(8, (h - dh - 8).max(8));
            let dr = R::new(dx, dy, dw, dh);
            cv.rounded_fill(R::new(dr.x + 4, dr.y + 6, dr.w, dr.h), 6, p.shadow);
            cv.rounded_fill(R::new(dr.x, dr.y + 3, dr.w, dr.h), 5, p.key_side);
            cv.rounded_fill(dr, 5, p.note_bg);
            cv.rounded_outline(dr, 5, 2, p.accent);
            let used = draw_white_3d_keycaps(&mut cv, &mut self.fonts, dr.x + 10, dr.cy(), 132, &d.combo, &p);
            let tx = dr.x + 10 + used + 8;
            cv.text_in(&mut self.fonts, PX, R::new(tx, dr.y, (dr.right() - tx - 8).max(30), dr.h), &d.desc, p.ink);
        }

        // Tiny floating search strip ONLY while actively typing
        if !self.filter.text.is_empty() {
            let sw = 280;
            let sr = R::new((w - sw) / 2, sheet.y - 14, sw, 28);
            cv.rounded_fill(R::new(sr.x, sr.y + 3, sr.w, sr.h), 6, p.key_side);
            cv.rounded_fill(sr, 6, p.note_bg);
            cv.rounded_outline(sr, 6, 2, p.outline);
            cv.icon("search", sr.x + 8, sr.cy() - 7, 2, p.ink);
            let in_r = R::new(sr.x + 28, sr.y, sr.w - 52, sr.h);
            cv.push_clip(in_r);
            let ty = in_r.y + (in_r.h - self.fonts.line(PX)) / 2;
            cv.text(&mut self.fonts, PX, in_r.x, ty, &self.filter.text, p.ink);
            cv.pop_clip();
            let clr_r = R::new(sr.right() - 22, sr.cy() - 9, 18, 18);
            cv.icon_in("close", clr_r, 2, p.ink_dim);
            zones.push(Zone { r: sr, hit: Hit::Paper });
            zones.push(Zone { r: clr_r, hit: Hit::ClearFilter });
        }

        self.zones = zones;
        let surf = self.layer.wl_surface().clone();
        let active_drag = self.note_move.is_some()
            || self.note_resize.is_some()
            || self.drag.is_some()
            || self.page_drag.as_ref().is_some_and(|pd| pd.active);
        if animating || active_drag {
            surf.frame(qh, surf.clone());
            self.frame_pending = true;
        }
        surf.damage_buffer(0, 0, w, h);
        let _ = buffer.attach_to(&surf);
        self.layer.commit();
    }
}

impl CompositorHandler for KeysApp {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        let popup_animating = self
            .drag
            .as_ref()
            .is_some_and(|d| d.started_at.elapsed() < Duration::from_millis(160))
            || self
                .note_move
                .as_ref()
                .and_then(|m| m.moved_at)
                .is_some_and(|t| t.elapsed() < Duration::from_millis(160));
        if self.redraw_queued
            || self.page_anim.is_some()
            || self.ink_anim.is_some()
            || self.hover_page_at.is_some()
            || popup_animating
        {
            self.redraw_queued = false;
            self.dirty = true;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for KeysApp {
    fn output_state(&mut self) -> &mut OutputState { &mut self.outputs }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for KeysApp {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.quit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if c.new_size.0 > 0 {
            self.w = c.new_size.0 as i32;
        }
        if c.new_size.1 > 0 {
            self.h = c.new_size.1 as i32;
        }
        self.configured = true;
        self.dirty = true;
    }
}

impl SeatHandler for KeysApp {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.seat }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat.get_keyboard(qh, &seat, None).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() { k.release(); }
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() { p.release(); }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for KeysApp {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, m: Modifiers, _: RawModifiers, _: u32) {
        self.mods = m;
    }
    fn repeat_key(&mut self, c: &Connection, qh: &QueueHandle<Self>, kb: &wl_keyboard::WlKeyboard, s: u32, e: KeyEvent) {
        self.press_key(c, qh, kb, s, e);
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, e: KeyEvent) {
        if self.renaming.is_some() {
            match e.keysym {
                Keysym::Return | Keysym::KP_Enter => {
                    self.commit_rename();
                    return;
                }
                Keysym::Escape => {
                    self.renaming = None;
                    self.dirty = true;
                    return;
                }
                Keysym::BackSpace => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.backspace(self.mods.ctrl);
                    }
                    self.dirty = true;
                    return;
                }
                Keysym::Delete => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.delete();
                    }
                    self.dirty = true;
                    return;
                }
                Keysym::Left => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.all = false;
                        f.left();
                    }
                    self.dirty = true;
                    return;
                }
                Keysym::Right => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.all = false;
                        f.right();
                    }
                    self.dirty = true;
                    return;
                }
                Keysym::Home => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.all = false;
                        f.home();
                    }
                    self.dirty = true;
                    return;
                }
                Keysym::End => {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.all = false;
                        f.end();
                    }
                    self.dirty = true;
                    return;
                }
                _ => {}
            }
            if self.mods.ctrl {
                if matches!(e.keysym, Keysym::a | Keysym::A) {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.select_all();
                    }
                    self.dirty = true;
                } else if matches!(e.keysym, Keysym::u | Keysym::U) {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        f.clear();
                    }
                    self.dirty = true;
                }
                return;
            }
            if let Some(s) = &e.utf8 {
                if !s.is_empty() && !s.chars().any(|c| c.is_control()) {
                    if let Some((_, f)) = self.renaming.as_mut() {
                        if f.text.chars().count() < 28 || f.all {
                            f.insert(s);
                        }
                    }
                    self.dirty = true;
                }
            }
            return;
        }

        match e.keysym {
            Keysym::Escape => {
                if let Some(nr) = self.note_resize.take() {
                    if nr.had_custom {
                        self.note_sizes.insert(nr.id, (nr.orig_w, nr.orig_h));
                    } else {
                        self.note_sizes.remove(&nr.id);
                    }
                    if let Some(off) = nr.orig_off {
                        self.note_offsets.insert(nr.id, off);
                    } else {
                        self.note_offsets.remove(&nr.id);
                    }
                    self.dirty = true;
                } else if let Some(nm) = self.note_move.take() {
                    if nm.orig_dx == 0 && nm.orig_dy == 0 {
                        self.note_offsets.remove(&nm.id);
                    } else {
                        self.note_offsets.insert(nm.id, (nm.orig_dx, nm.orig_dy));
                    }
                    self.dirty = true;
                } else if self.settings_open {
                    self.settings_open = false;
                    self.dirty = true;
                } else if self.drag.is_some() {
                    self.drag = None;
                    self.hover_page_at = None;
                    self.dirty = true;
                } else if self.edit_mode {
                    self.edit_mode = false;
                    self.dirty = true;
                } else if !self.filter.text.is_empty() {
                    self.filter.clear();
                    self.page = 0;
                    self.page_anim = None;
                    self.dirty = true;
                } else {
                    self.quit = true;
                }
                return;
            }
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let back = e.keysym == Keysym::ISO_Left_Tab || self.mods.shift;
                self.turn_page(if back { -1 } else { 1 });
                return;
            }
            Keysym::Page_Down => {
                self.turn_page(1);
                return;
            }
            Keysym::Page_Up => {
                self.turn_page(-1);
                return;
            }
            Keysym::Right => {
                if self.filter.text.is_empty() {
                    self.turn_page(1);
                } else {
                    self.filter.right();
                    self.dirty = true;
                }
                return;
            }
            Keysym::Left => {
                if self.filter.text.is_empty() {
                    self.turn_page(-1);
                } else {
                    self.filter.left();
                    self.dirty = true;
                }
                return;
            }
            Keysym::BackSpace => {
                self.filter.backspace(self.mods.ctrl);
                self.page = 0;
                self.page_anim = None;
                self.dirty = true;
                return;
            }
            Keysym::Delete => {
                self.filter.delete();
                self.page = 0;
                self.page_anim = None;
                self.dirty = true;
                return;
            }
            Keysym::Home => {
                self.filter.home();
                self.dirty = true;
                return;
            }
            Keysym::End => {
                self.filter.end();
                self.dirty = true;
                return;
            }
            _ => {}
        }

        if self.mods.ctrl {
            if matches!(e.keysym, Keysym::a | Keysym::A) {
                self.filter.select_all();
                self.dirty = true;
            } else if matches!(e.keysym, Keysym::u | Keysym::U) {
                self.filter.clear();
                self.page = 0;
                self.page_anim = None;
                self.dirty = true;
            } else if matches!(e.keysym, Keysym::t | Keysym::T) {
                self.dark = !self.dark;
                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                self.dirty = true;
            } else if matches!(e.keysym, Keysym::m | Keysym::M) {
                self.minimal = !self.minimal;
                self.reload_pages();
                if !self.minimal && self.page >= 2 {
                    self.page = 1;
                    self.page_anim = None;
                }
                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                self.dirty = true;
            }
            return;
        }
        if let Some(s) = &e.utf8 {
            if s == " " && self.filter.text.is_empty() {
                self.turn_page(1);
                return;
            }
            if !s.is_empty() && !s.chars().any(|c| c.is_control()) {
                self.filter.insert(s);
                self.page = 0;
                self.page_anim = None;
                self.ink_anim = None;
                self.dirty = true;
            }
        }
    }
}

impl PointerHandler for KeysApp {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            let (x, y) = e.position;
            match e.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    let prev_hit = self.ptr.and_then(|(px, py)| self.hit_at(px, py));
                    self.ptr = Some((x, y));
                    let next_hit = self.hit_at(x, y);

                    if let Some(d) = self.drag.as_mut() {
                        d.x = x;
                        d.y = y;
                        if let Some(Hit::PageDrop(pi)) = next_hit {
                            if !matches!(self.hover_page_at, Some((cur, _)) if cur == pi) {
                                self.hover_page_at = Some((pi, Instant::now()));
                            }
                        } else {
                            self.hover_page_at = None;
                        }
                        self.dirty = true;
                    } else if let Some(nr) = self.note_resize.as_mut() {
                        let dx = (x - nr.press_x).round() as i32;
                        let dy = (y - nr.press_y).round() as i32;
                        if !nr.moved && dx.abs() + dy.abs() > 2 {
                            nr.moved = true;
                            self.ink_anim = None;
                            self.page_anim = None;
                        }
                        if nr.moved {
                            let min_x = self.last_clip.x + 6;
                            let max_right = self.last_clip.right() - 6;
                            let min_y = self.last_clip.y + 12;
                            let max_bottom = self.last_clip.bottom() - 6;

                            let orig_right = nr.orig_x + nr.orig_w;
                            let orig_bottom = nr.orig_y + nr.orig_h;

                            let mut new_x = nr.orig_x;
                            let mut new_w = nr.orig_w;
                            let mut new_y = nr.orig_y;
                            let mut new_h = nr.orig_h;

                            if (nr.edges & EDGE_R) != 0 {
                                let max_w = (max_right - nr.orig_x).max(240);
                                new_w = (nr.orig_w + dx).clamp(240, max_w);
                            }
                            if (nr.edges & EDGE_L) != 0 {
                                let clamped_x = (nr.orig_x + dx).clamp(min_x, (orig_right - 240).max(min_x));
                                new_x = clamped_x;
                                new_w = (orig_right - clamped_x).max(240);
                            }
                            if (nr.edges & EDGE_B) != 0 {
                                let max_h = (max_bottom - nr.orig_y).max(120);
                                new_h = (nr.orig_h + dy).clamp(120, max_h);
                            }
                            if (nr.edges & EDGE_T) != 0 {
                                let clamped_y = (nr.orig_y + dy).clamp(min_y, (orig_bottom - 120).max(min_y));
                                new_y = clamped_y;
                                new_h = (orig_bottom - clamped_y).max(120);
                            }

                            self.note_sizes.insert(nr.id, (new_w, new_h));
                            if (nr.edges & (EDGE_L | EDGE_T)) != 0 {
                                self.note_offsets.insert(nr.id, (new_x - nr.base_x, new_y - nr.base_y));
                            }
                            self.dirty = true;
                        }
                    } else if let Some(nm) = self.note_move.as_mut() {
                        let dx = (x - nm.press_x).round() as i32;
                        let dy = (y - nm.press_y).round() as i32;
                        if !nm.moved && dx.abs() + dy.abs() > 3 {
                            nm.moved = true;
                            nm.moved_at = Some(Instant::now());
                            self.ink_anim = None;
                            self.page_anim = None;
                        }
                        if nm.moved {
                            let mut ndx = nm.orig_dx + dx;
                            let mut ndy = nm.orig_dy + dy;
                            if let Some(&br) = self.last_base_rects.get(&nm.id) {
                                let min_x = self.last_clip.x + 6;
                                let max_x = (self.last_clip.right() - br.w - 6).max(min_x);
                                let min_y = self.last_clip.y + 12;
                                let max_y = (self.last_clip.bottom() - br.h - 6).max(min_y);
                                ndx = (br.x + ndx).clamp(min_x, max_x) - br.x;
                                ndy = (br.y + ndy).clamp(min_y, max_y) - br.y;
                            }
                            self.note_offsets.insert(nm.id, (ndx, ndy));
                            self.dirty = true;
                        }
                    } else if let Some(pd) = self.page_drag.as_mut() {
                        pd.cur_x = x;
                        if !pd.active && (x - pd.start_x).abs() >= 8.0 {
                            pd.active = true;
                            self.ink_anim = None;
                            self.page_anim = None;
                        }
                        if pd.active {
                            self.dirty = true;
                        }
                    } else if prev_hit != next_hit {
                        self.dirty = true;
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.ptr = None;
                    self.hover_page_at = None;
                    self.dirty = true;
                }
                PointerEventKind::Press { button: 0x110, .. } => {
                    let hit = self.hit_at(x, y);
                    // Clicking outside the active title input commits & saves the rename cleanly
                    if let Some((rid, _)) = self.renaming.as_ref() {
                        if hit != Some(Hit::NoteTitle(*rid)) {
                            self.commit_rename();
                        }
                    }
                    // Clicking outside Settings popover closes it cleanly without dismissing the chart
                    if self.settings_open
                        && !matches!(
                            hit,
                            Some(Hit::SettingsBtn)
                                | Some(Hit::SettingsPanel)
                                | Some(Hit::SetThemeLight)
                                | Some(Hit::SetThemeDark)
                                | Some(Hit::SetSizeFull)
                                | Some(Hit::SetSizeMinimal)
                                | Some(Hit::ToggleAccentSync)
                                | Some(Hit::ResetLayout)
                        )
                    {
                        self.settings_open = false;
                        self.dirty = true;
                        return;
                    }
                    match hit {
                        Some(Hit::Close) => self.quit = true,
                        Some(Hit::SettingsBtn) => {
                            self.settings_open = !self.settings_open;
                            if self.settings_open && self.accent_sync {
                                self.synced_accent = detect_system_accent();
                            }
                            self.page_drag = None;
                            self.dirty = true;
                        }
                        Some(Hit::SettingsPanel) => {}
                        Some(Hit::SetThemeLight) => {
                            if self.dark {
                                self.dark = false;
                                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                                self.dirty = true;
                            }
                        }
                        Some(Hit::SetThemeDark) => {
                            if !self.dark {
                                self.dark = true;
                                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                                self.dirty = true;
                            }
                        }
                        Some(Hit::SetSizeFull) => {
                            if self.minimal {
                                self.minimal = false;
                                self.reload_pages();
                                if self.page >= 2 {
                                    self.page = 1;
                                    self.page_anim = None;
                                }
                                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                                self.dirty = true;
                            }
                        }
                        Some(Hit::SetSizeMinimal) => {
                            if !self.minimal {
                                self.minimal = true;
                                self.reload_pages();
                                save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                                self.dirty = true;
                            }
                        }
                        Some(Hit::ToggleAccentSync) => {
                            self.accent_sync = !self.accent_sync;
                            if self.accent_sync {
                                self.synced_accent = detect_system_accent();
                            }
                            save_theme_prefs(self.dark, self.accent_sync, self.minimal);
                            self.dirty = true;
                        }
                        Some(Hit::ResetLayout) => {
                            self.overrides.clear();
                            self.note_offsets.clear();
                            self.note_sizes.clear();
                            self.note_titles.clear();
                            self.note_pages.clear();
                            self.custom_notes.clear();
                            self.hidden_notes.clear();
                            self.renaming = None;
                            let _ = std::fs::remove_file(layout_path());
                            let _ = std::fs::remove_file(note_pos_path());
                            let _ = std::fs::remove_file(note_size_path());
                            let _ = std::fs::remove_file(note_titles_path());
                            let _ = std::fs::remove_file(note_pages_path());
                            let _ = std::fs::remove_file(custom_notes_path());
                            let _ = std::fs::remove_file(hidden_notes_path());
                            self.reload_pages();
                            self.dirty = true;
                        }
                        Some(Hit::AddNote) => {
                            self.add_note_on_current_page();
                        }
                        Some(Hit::NoteRemove(note_id)) => {
                            self.remove_note(note_id);
                        }
                        Some(Hit::NoteTitle(note_id)) => {
                            if self.renaming.as_ref().is_some_and(|(rid, _)| *rid == note_id) {
                                // Already editing this title — keep editing
                            } else {
                                let cur_title = self
                                    .note_titles
                                    .get(&note_id)
                                    .cloned()
                                    .unwrap_or_else(|| default_note_title(note_id));
                                let mut f = Field::default();
                                f.set(&cur_title);
                                f.select_all();
                                self.renaming = Some((note_id, f));
                                self.page_drag = None;
                                self.note_move = None;
                                self.note_resize = None;
                                self.ink_anim = None;
                                self.dirty = true;
                            }
                        }
                        Some(Hit::NoteResize(note_id, edges)) => {
                            let had_custom = self.note_sizes.contains_key(&note_id);
                            let lr = self.last_live_rects.get(&note_id).copied().unwrap_or(R::new(100, 100, 480, 260));
                            let br = self.last_base_rects.get(&note_id).copied().unwrap_or(lr);
                            self.note_resize = Some(NoteResize {
                                id: note_id,
                                edges,
                                press_x: x,
                                press_y: y,
                                base_x: br.x,
                                base_y: br.y,
                                orig_x: lr.x,
                                orig_y: lr.y,
                                orig_w: lr.w,
                                orig_h: lr.h,
                                orig_off: self.note_offsets.get(&note_id).copied(),
                                had_custom,
                                moved: false,
                            });
                            self.note_move = None;
                            self.page_drag = None;
                            self.ink_anim = None;
                            self.page_anim = None;
                            self.dirty = true;
                        }
                        Some(Hit::NoteTape(note_id)) => {
                            // Use live_rect - base_rect so clamped notes NEVER jump when grabbed!
                            let (odx, ody) = match (self.last_live_rects.get(&note_id), self.last_base_rects.get(&note_id)) {
                                (Some(lr), Some(br)) => (lr.x - br.x, lr.y - br.y),
                                _ => self.note_offsets.get(&note_id).copied().unwrap_or((0, 0)),
                            };
                            self.note_move = Some(NoteMove {
                                id: note_id,
                                from_tape: true,
                                press_x: x,
                                press_y: y,
                                orig_dx: odx,
                                orig_dy: ody,
                                moved: false,
                                moved_at: None,
                            });
                            self.page_drag = None;
                            self.ink_anim = None;
                            self.page_anim = None;
                            self.dirty = true;
                        }
                        Some(Hit::ClearFilter) => {
                            self.filter.clear();
                            self.page = 0;
                            self.page_anim = None;
                            self.dirty = true;
                        }
                        Some(Hit::BindRow(note_id, row_idx)) if self.edit_mode => {
                            let pages = self.active_pages();
                            if let Some(pg) = pages.get(self.page) {
                                if let Some(n) = pg.iter().find(|n| n.id == note_id) {
                                    if let Some((combo, desc)) = n.items.get(row_idx) {
                                        self.drag = Some(DragItem {
                                            combo: combo.clone(),
                                            desc: desc.clone(),
                                            from_note: note_id,
                                            x,
                                            y,
                                            started_at: Instant::now(),
                                        });
                                        self.ink_anim = None;
                                        self.dirty = true;
                                    }
                                }
                            }
                        }
                        Some(Hit::Note(note_id)) if self.edit_mode => {
                            // In Arrange Mode, dragging anywhere on the sticky note card moves the whole note (zero jump!)
                            let (odx, ody) = match (self.last_live_rects.get(&note_id), self.last_base_rects.get(&note_id)) {
                                (Some(lr), Some(br)) => (lr.x - br.x, lr.y - br.y),
                                _ => self.note_offsets.get(&note_id).copied().unwrap_or((0, 0)),
                            };
                            self.note_move = Some(NoteMove {
                                id: note_id,
                                from_tape: false,
                                press_x: x,
                                press_y: y,
                                orig_dx: odx,
                                orig_dy: ody,
                                moved: false,
                                moved_at: None,
                            });
                            self.page_drag = None;
                            self.ink_anim = None;
                            self.page_anim = None;
                            self.dirty = true;
                        }
                        Some(Hit::Paper) | Some(Hit::Note(_)) => {
                            // Begin potential left/right page-drag (also supports double-click to toggle Arrange Mode)
                            self.page_drag = Some(PageDrag {
                                start_x: x,
                                cur_x: x,
                                started_at: Instant::now(),
                                active: false,
                            });
                        }
                        _ => {}
                    }
                }
                PointerEventKind::Release { button: 0x110, .. } => {
                    if let Some(d) = self.drag.take() {
                        self.hover_page_at = None;
                        match self.hit_at(x, y) {
                            Some(Hit::Note(target_id)) | Some(Hit::BindRow(target_id, _)) => {
                                if target_id != d.from_note {
                                    self.move_bind_to_note(&d.combo, target_id);
                                }
                            }
                            Some(Hit::PageDrop(target_pg)) => {
                                let target_note = self
                                    .pages
                                    .get(target_pg)
                                    .and_then(|pg| pg.first())
                                    .map(|n| n.id)
                                    .unwrap_or_else(|| {
                                        let mut nid = 8usize;
                                        while nid < MAX_NOTE_ID && self.custom_notes.contains(&nid) {
                                            nid += 1;
                                        }
                                        if nid < MAX_NOTE_ID {
                                            self.custom_notes.push(nid);
                                            self.note_pages.insert(nid, target_pg);
                                            save_custom_notes(&self.custom_notes);
                                            save_note_pages(&self.note_pages);
                                            nid
                                        } else {
                                            0
                                        }
                                    });
                                self.move_bind_to_note(&d.combo, target_note);
                                self.jump_page(target_pg);
                            }
                            _ => {}
                        }
                        self.dirty = true;
                    } else if let Some(nr) = self.note_resize.take() {
                        if nr.moved {
                            save_note_sizes(&self.note_sizes);
                            if (nr.edges & (EDGE_L | EDGE_T)) != 0 {
                                save_note_offsets(&self.note_offsets);
                            }
                        } else {
                            // Double-click corner grip -> reset this note back to default size
                            let now = Instant::now();
                            if self
                                .last_resize_click
                                .is_some_and(|(id, t)| id == nr.id && now.duration_since(t) <= Duration::from_millis(360))
                            {
                                self.last_resize_click = None;
                                self.note_sizes.remove(&nr.id);
                                save_note_sizes(&self.note_sizes);
                            } else {
                                self.last_resize_click = Some((nr.id, now));
                            }
                        }
                        self.dirty = true;
                    } else if let Some(nm) = self.note_move.take() {
                        if nm.moved {
                            if let Some(Hit::PageDrop(target_pg)) = self.hit_at(x, y) {
                                if target_pg != self.page {
                                    self.move_note_to_page(nm.id, target_pg);
                                } else {
                                    // Dropped onto current page tab -> snap back to pre-drag spot cleanly
                                    if nm.orig_dx == 0 && nm.orig_dy == 0 {
                                        self.note_offsets.remove(&nm.id);
                                    } else {
                                        self.note_offsets.insert(nm.id, (nm.orig_dx, nm.orig_dy));
                                    }
                                }
                            } else {
                                save_note_offsets(&self.note_offsets);
                            }
                        } else if nm.from_tape {
                            // Double-click green tape -> reset this note back to default position
                            let now = Instant::now();
                            if self
                                .last_tape_click
                                .is_some_and(|(id, t)| id == nm.id && now.duration_since(t) <= Duration::from_millis(360))
                            {
                                self.last_tape_click = None;
                                self.note_offsets.remove(&nm.id);
                                save_note_offsets(&self.note_offsets);
                            } else {
                                self.last_tape_click = Some((nm.id, now));
                            }
                        } else {
                            // Double-click note card in Arrange Mode without dragging -> exit Arrange Mode
                            let now = Instant::now();
                            if self.last_paper_click.is_some_and(|t| now.duration_since(t) <= Duration::from_millis(360)) {
                                self.last_paper_click = None;
                                self.edit_mode = !self.edit_mode;
                                self.drag = None;
                                self.hover_page_at = None;
                                self.ink_anim = None;
                            } else {
                                self.last_paper_click = Some(now);
                            }
                        }
                        self.dirty = true;
                    } else if let Some(pd) = self.page_drag.take() {
                        if pd.active {
                            let total = self.active_pages().len().max(1);
                            let dx = x - pd.start_x;
                            if total > 1 && dx.abs() >= 1.0 {
                                let dir = if dx < 0.0 { 1 } else { -1 };
                                let target_i = self.page as i32 + dir;
                                if target_i < 0 || (target_i as usize) >= total {
                                    // At first/last page edge -> snap cleanly back to rest (no loop!)
                                    self.dirty = true;
                                    return;
                                }
                                let sheet_w = self.last_clip.w.max(320) as f32;
                                let frac = (dx.abs() as f32 / (sheet_w * 0.62)).clamp(0.0, 1.0);
                                let dt = pd.started_at.elapsed().as_secs_f32().max(0.02);
                                let vel = dx.abs() as f32 / dt; // px/s
                                let to_pg = target_i as usize;

                                if frac >= 0.16 || vel >= 480.0 {
                                    // Smoothly finish the page turn from current drag fraction to 1.0
                                    let from_pg = self.page;
                                    self.page = to_pg;
                                    self.page_anim = Some(PageAnim {
                                        from_pg,
                                        to_pg,
                                        dir,
                                        start_frac: frac,
                                        end_frac: 1.0,
                                        started_at: Instant::now(),
                                        dur_s: (0.26 * (1.0 - frac)).clamp(0.10, 0.26),
                                    });
                                } else {
                                    // Spring smoothly back to the current page
                                    self.page_anim = Some(PageAnim {
                                        from_pg: self.page,
                                        to_pg,
                                        dir,
                                        start_frac: frac,
                                        end_frac: 0.0,
                                        started_at: Instant::now(),
                                        dur_s: 0.18,
                                    });
                                }
                                self.dirty = true;
                            }
                        } else {
                            // No drag -> treat as normal click; double-click toggles Arrange Mode
                            let now = Instant::now();
                            if self.last_paper_click.is_some_and(|t| now.duration_since(t) <= Duration::from_millis(360)) {
                                self.last_paper_click = None;
                                self.edit_mode = !self.edit_mode;
                                self.drag = None;
                                self.hover_page_at = None;
                                self.ink_anim = None;
                                self.dirty = true;
                            } else {
                                self.last_paper_click = Some(now);
                            }
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let d = if vertical.discrete != 0 {
                        vertical.discrete as f64
                    } else if vertical.value120 != 0 {
                        vertical.value120 as f64 / 120.0
                    } else {
                        vertical.absolute / 15.0
                    };
                    if d.abs() >= 0.01 && self.page_anim.is_none() && self.page_drag.is_none() {
                        self.turn_page(if d > 0.0 { 1 } else { -1 });
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for KeysApp {
    fn shm_state(&mut self) -> &mut Shm { &mut self.shm }
}

impl ProvidesRegistryState for KeysApp {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(KeysApp);
delegate_output!(KeysApp);
delegate_shm!(KeysApp);
delegate_seat!(KeysApp);
delegate_keyboard!(KeysApp);
delegate_pointer!(KeysApp);
delegate_layer!(KeysApp);
delegate_registry!(KeysApp);

fn main() {
    if toggle_existing_instance() {
        return;
    }

    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("xini-keys: no Wayland display");
        let _ = std::fs::remove_file(runtime_pid_path());
        std::process::exit(1);
    };
    let (globals, mut queue) = registry_queue_init::<KeysApp>(&conn).expect("wayland registry");
    let qh = queue.handle();

    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("layer-shell");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("xini-keys"), None);
    layer.set_anchor(Anchor::all());
    layer.set_size(0, 0);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();

    let overrides = load_layout_overrides();
    let note_titles = load_note_titles();
    let note_pages = load_note_pages();
    let custom_notes = load_custom_notes();
    let hidden_notes = load_hidden_notes();
    let (dark, accent_sync, minimal) = load_theme_prefs();
    let pages = parse_niri_pages(&overrides, &note_titles, &note_pages, &custom_notes, &hidden_notes, minimal);

    let mut app = KeysApp {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm,
        layer,
        pool: None,
        keyboard: None,
        pointer: None,
        fonts: Fonts::with(""),
        w: 0,
        h: 0,
        configured: false,
        dirty: true,
        frame_pending: false,
        redraw_queued: false,
        quit: false,
        filter: Field::default(),
        mods: Modifiers::default(),
        ptr: None,
        zones: Vec::new(),
        overrides,
        pages,
        note_imgs: load_note_images(),
        note_offsets: load_note_offsets(),
        note_sizes: load_note_sizes(),
        note_titles,
        note_pages,
        custom_notes,
        hidden_notes,
        note_move: None,
        note_resize: None,
        renaming: None,
        last_clip: R::new(0, 0, 1280, 720),
        last_base_rects: HashMap::new(),
        last_live_rects: HashMap::new(),
        last_tape_click: None,
        last_resize_click: None,
        page: 0,
        page_anim: None,
        page_drag: None,
        ink_anim: Some(Instant::now()),
        dark,
        accent_sync,
        minimal,
        synced_accent: detect_system_accent(),
        settings_open: false,
        edit_mode: false,
        last_paper_click: None,
        drag: None,
        hover_page_at: None,
    };

    let _ = queue.roundtrip(&mut app);
    app.draw(&qh);
    let _ = conn.flush();

    while !app.quit {
        if queue.blocking_dispatch(&mut app).is_err() {
            break;
        }
        app.draw(&qh);
        let _ = conn.flush();
    }

    let _ = std::fs::remove_file(runtime_pid_path());
}
