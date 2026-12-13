// Monochrome Zenith-style Media Player + 1:1 Analytical SDF Clock & Profile Rail
// + Full-Width Synced Glowing Lyrics Mode + Compact Scrollable Sonora Search Mode
// rendered directly in yami-px (wl_shm) at native monitor refresh rate while open.

use crate::app::State;
use crate::audio;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, C, Img, R};
use crate::ui::{Act, Cur, Field, Ui};
use serde_json::Value;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Player,
    Lyrics,
    Search,
}

#[derive(Clone, Debug)]
struct SearchTrack {
    title: String,
    artist: String,
    album: String,
    duration: String,
    /// URI / URL / ID returned by `sonora search --json` (if any)
    play_ref: Option<String>,
    /// Cover/thumbnail URL from Sonora JSON (falls back to online cover lookup if absent)
    art_url: Option<String>,
    /// Fallback query for `sonora play -s`
    search_query: String,
    kind: String,
}

struct UiState {
    mode: ViewMode,
    /// 0 = visualizer, 1 = devices, 2 = app mixer
    panel: u8,
    /// 0 = Blocks, 1 = Wave, 2 = Mirror, 3 = Bars
    viz_mode: u8,
    /// Frame-smoothed display bars & peak-hold markers
    smooth_bars: [f32; audio::BANDS],
    side_bars: [f32; audio::BANDS],
    peaks: [f32; audio::BANDS],
    /// Smooth 0..1 transition between paused and playing
    play_p: f32,
    shuffle: bool,
    /// 0 = None, 1 = Playlist, 2 = Track
    loop_idx: u8,
    /// Player instance revealed for closing via right-click (shows small red X button)
    quit_target: Option<String>,
    last_frame: Instant,
    /// Cached analytical SDF clock dial image + timestamp
    dial_img: Option<Img>,
    dial_at: Instant,
    /// Smooth lyrics scroll + progressive line-glow tracking
    lyrics_scroll_y: f32,
    lyrics_track_key: String,
    lyrics_last_idx: Option<usize>,
    lyrics_line_start: f64,
    lyrics_line_dur: f64,
    lyrics_prog_smooth: f32,
    /// Auto-translate non-English lyrics to English (cached per song)
    lyrics_translate: bool,
    tr_key: String,
    tr_lang: String,
    tr_loading: bool,
    tr_lines: Vec<String>,
    /// Independent animation state for the 900x300 Live Lyrics Desktop Widget
    w_last_frame: Instant,
    w_track_key: String,
    w_scroll_y: f32,
    w_last_idx: Option<usize>,
    w_line_start: f64,
    w_line_dur: f64,
    w_prog_smooth: f32,
    w_vis: f32,
    /// 0 = Dance + Lyrics, 1 = Dance only when no lyrics, 2 = Off
    w_dancer_mode: u8,
    w_dancer_t: f32,
    p_dancer_t: f32,
    /// Smooth album perimeter progress & track-switch / seek transition state
    album_track_key: String,
    album_prog: f32,
    album_old_prog: f32,
    album_old_alpha: f32,
    album_new_alpha: f32,
    album_changed_at: Option<Instant>,
    last_seek_frac: Option<f32>,
    seek_hold: Option<(f32, Instant)>,
    /// Cached blurred ambient backdrop generated once per track from album art
    ambient_art_url: String,
    ambient_bg: Option<Img>,
    /// Sonora Search Mode state
    search_field: Field,
    search_last_query: String,
    search_dirty_at: Option<Instant>,
    search_seq: u64,
    search_loading: bool,
    search_results: Vec<SearchTrack>,
    search_status: String,
    search_sel: usize,
    search_scroll: f32,
    search_scroll_target: f32,
    search_playing_idx: Option<usize>,
    search_toast: Option<(String, Instant)>,
    /// Cached 46x46 album cover thumbnails for Search Music rows (key -> None while fetching, Some(Img) when ready)
    search_thumbs: std::collections::HashMap<String, Option<Img>>,
}

impl Default for UiState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            mode: ViewMode::Player,
            panel: 0,
            viz_mode: 0,
            smooth_bars: [0.0; audio::BANDS],
            side_bars: [0.0; audio::BANDS],
            peaks: [0.0; audio::BANDS],
            play_p: 0.0,
            shuffle: false,
            loop_idx: 0,
            quit_target: None,
            last_frame: now,
            dial_img: None,
            dial_at: now,
            lyrics_scroll_y: 0.0,
            lyrics_track_key: String::new(),
            lyrics_last_idx: None,
            lyrics_line_start: 0.0,
            lyrics_line_dur: 3.5,
            lyrics_prog_smooth: 0.0,
            lyrics_translate: true,
            tr_key: String::new(),
            tr_lang: String::new(),
            tr_loading: false,
            tr_lines: Vec::new(),
            w_last_frame: now,
            w_track_key: String::new(),
            w_scroll_y: 0.0,
            w_last_idx: None,
            w_line_start: 0.0,
            w_line_dur: 3.5,
            w_prog_smooth: 0.0,
            w_vis: 0.0,
            w_dancer_mode: load_dancer_mode(),
            w_dancer_t: 0.0,
            p_dancer_t: 0.0,
            album_track_key: String::new(),
            album_prog: 0.0,
            album_old_prog: 0.0,
            album_old_alpha: 0.0,
            album_new_alpha: 1.0,
            album_changed_at: None,
            last_seek_frac: None,
            seek_hold: None,
            ambient_art_url: String::new(),
            ambient_bg: None,
            search_field: Field::default(),
            search_last_query: String::new(),
            search_dirty_at: None,
            search_seq: 0,
            search_loading: false,
            search_results: Vec::new(),
            search_status: String::new(),
            search_sel: 0,
            search_scroll: 0.0,
            search_scroll_target: 0.0,
            search_playing_idx: None,
            search_toast: None,
            search_thumbs: std::collections::HashMap::new(),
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
    let sz = 88u32;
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

/// Build a tiny pre-blurred ambient backdrop once per album cover (near-zero CPU at 60fps).
fn build_ambient_bg(src: &Img) -> Option<Img> {
    if src.w <= 0 || src.h <= 0 || src.px.is_empty() {
        return None;
    }
    let (bw, bh) = (44usize, 24usize);
    let mut r = vec![0.0f32; bw * bh];
    let mut g = vec![0.0f32; bw * bh];
    let mut b = vec![0.0f32; bw * bh];

    for y in 0..bh {
        let sy = ((y as f32 + 0.5) / bh as f32 * src.h as f32) as i32;
        let sy = sy.clamp(0, src.h - 1);
        for x in 0..bw {
            let sx = ((x as f32 + 0.5) / bw as f32 * src.w as f32) as i32;
            let sx = sx.clamp(0, src.w - 1);
            let p = src.px[(sy * src.w + sx) as usize];
            let i = y * bw + x;
            r[i] = ((p >> 16) & 255) as f32;
            g[i] = ((p >> 8) & 255) as f32;
            b[i] = (p & 255) as f32;
        }
    }

    let mut tmp = vec![0.0f32; bw * bh];
    for chan in [&mut r, &mut g, &mut b] {
        for _ in 0..3 {
            for y in 0..bh {
                for x in 0..bw {
                    let mut sum = 0.0;
                    let mut cnt = 0.0;
                    let x0 = x.saturating_sub(3);
                    let x1 = (x + 3).min(bw - 1);
                    for k in x0..=x1 {
                        sum += chan[y * bw + k];
                        cnt += 1.0;
                    }
                    tmp[y * bw + x] = sum / cnt;
                }
            }
            for y in 0..bh {
                for x in 0..bw {
                    let mut sum = 0.0;
                    let mut cnt = 0.0;
                    let y0 = y.saturating_sub(2);
                    let y1 = (y + 2).min(bh - 1);
                    for k in y0..=y1 {
                        sum += tmp[k * bw + x];
                        cnt += 1.0;
                    }
                    chan[y * bw + x] = sum / cnt;
                }
            }
        }
    }

    let mut out = vec![0u8; bw * bh * 4];
    for y in 0..bh {
        let ny = (y as f32 / (bh - 1) as f32) * 2.0 - 1.0;
        for x in 0..bw {
            let nx = (x as f32 / (bw - 1) as f32) * 2.0 - 1.0;
            let vig = (1.0 - 0.38 * (nx * nx * 0.55 + ny * ny * 0.45)).clamp(0.42, 1.0);
            let side_dim = if nx > 0.0 { 0.80 } else { 0.94 };
            let gain = 0.46 * vig * side_dim;
            let i = y * bw + x;
            let o = i * 4;
            out[o] = (r[i] * gain).round().clamp(0.0, 255.0) as u8;
            out[o + 1] = (g[i] * gain).round().clamp(0.0, 255.0) as u8;
            out[o + 2] = (b[i] * gain).round().clamp(0.0, 255.0) as u8;
            out[o + 3] = 255;
        }
    }
    let rgba = image::RgbaImage::from_raw(bw as u32, bh as u32, out)?;
    Some(crate::icons::from_rgba(&rgba))
}

// ── Sonora CLI Discovery, Search Parser & Direct Playback ───────────────────

#[derive(Clone)]
enum SonoraBin {
    Direct(String),
    Flatpak(String),
}

fn find_sonora() -> Option<SonoraBin> {
    if crate::doctor::which("sonora") {
        return Some(SonoraBin::Direct("sonora".into()));
    }
    if let Ok(home) = std::env::var("HOME") {
        let paths = [
            format!("{home}/.local/bin/sonora"),
            format!("{home}/.cargo/bin/sonora"),
            "/usr/bin/sonora".into(),
            "/usr/local/bin/sonora".into(),
            format!("{home}/.local/share/flatpak/exports/bin/org.sonorahq.Sonora"),
            "/var/lib/flatpak/exports/bin/org.sonorahq.Sonora".into(),
        ];
        for p in paths {
            if std::path::Path::new(&p).is_file() {
                return Some(SonoraBin::Direct(p));
            }
        }
    }
    // Check running sonora process executable (catches AppImage / extracted installs)
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let p = e.path();
            let comm = std::fs::read_to_string(p.join("comm")).unwrap_or_default();
            if comm.trim().eq_ignore_ascii_case("sonora") {
                if let Ok(exe) = std::fs::read_link(p.join("exe")) {
                    let s = exe.to_string_lossy().to_string();
                    if !s.is_empty() && !s.contains(" (deleted)") {
                        return Some(SonoraBin::Direct(s));
                    }
                }
            }
        }
    }
    // Check Flatpak installation
    if crate::doctor::which("flatpak") {
        if let Ok(o) = Command::new("flatpak")
            .args(["list", "--app", "--columns=application"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let id = line.trim();
                if id.to_ascii_lowercase().contains("sonora") {
                    return Some(SonoraBin::Flatpak(id.to_string()));
                }
            }
        }
    }
    None
}

fn sonora_command(bin: &SonoraBin) -> Command {
    match bin {
        SonoraBin::Direct(path) => Command::new(path),
        SonoraBin::Flatpak(app_id) => {
            let mut c = Command::new("flatpak");
            c.args(["run", app_id]);
            c
        }
    }
}

fn fmt_dur_val(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        let s = s.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    if let Some(n) = v.as_f64() {
        let secs = if n > 10_000.0 { (n / 1000.0).round() as u64 } else { n.round() as u64 };
        if secs > 0 {
            return format!("{}:{:02}", secs / 60, secs % 60);
        }
    }
    String::new()
}

fn str_field(obj: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

fn extract_artist(obj: &Value) -> String {
    let direct = str_field(obj, &["by", "artist", "artist_name", "artistName", "author", "subtitle", "channel"]);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(a) = obj.get("artist").and_then(|v| v.as_object()) {
        if let Some(n) = a.get("name").or_else(|| a.get("title")).and_then(|v| v.as_str()) {
            if !n.trim().is_empty() {
                return n.trim().to_string();
            }
        }
    }
    if let Some(arr) = obj.get("artists").and_then(|v| v.as_array()) {
        let names: Vec<String> = arr
            .iter()
            .filter_map(|it| {
                it.as_str()
                    .map(|s| s.trim().to_string())
                    .or_else(|| {
                        it.get("name")
                            .or_else(|| it.get("title"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_string())
                    })
            })
            .filter(|s| !s.is_empty())
            .collect();
        if !names.is_empty() {
            return names.join(", ");
        }
    }
    String::new()
}

fn extract_album(obj: &Value) -> String {
    let direct = str_field(obj, &["album", "album_title", "albumTitle", "album_name"]);
    if !direct.is_empty() {
        return direct;
    }
    if let Some(a) = obj.get("album").and_then(|v| v.as_object()) {
        if let Some(n) = a.get("title").or_else(|| a.get("name")).and_then(|v| v.as_str()) {
            if !n.trim().is_empty() {
                return n.trim().to_string();
            }
        }
    }
    String::new()
}

fn is_yt_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !s.bytes().all(|b| b.is_ascii_digit())
        && s.bytes().any(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn extract_yt_id_from_str(s: &str) -> Option<String> {
    let t = s.trim();
    for needle in ["v=", "youtu.be/", "/shorts/", "/embed/", "/vi/"] {
        if let Some(pos) = t.find(needle) {
            let cand: String = t[pos + needle.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if cand.len() == 11 && cand.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                return Some(cand);
            }
        }
    }
    // Handles Sonora colon-delimited URIs like:
    // `youtube:track:<11id>`, `ytmusic:track:<11id>`, `youtube_music:song:<11id>`, `yt:<11id>`
    let lo = t.to_ascii_lowercase();
    if t.contains(':') && (lo.contains("yt") || lo.contains("youtube")) {
        if let Some(last) = t.rsplit(':').next() {
            let cand: String = last
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if is_yt_id(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

fn find_nested_yt_id(v: &Value, depth: u8) -> Option<String> {
    if depth > 4 {
        return None;
    }
    match v {
        Value::String(s) => extract_yt_id_from_str(s),
        Value::Array(arr) => arr.iter().find_map(|x| find_nested_yt_id(x, depth + 1)),
        Value::Object(map) => {
            for (k, val) in map {
                let kl = k.to_ascii_lowercase();
                if kl == "videoid" || kl == "video_id" || kl == "youtube_id" || kl == "yt_id" || kl == "source_id" || kl == "provider_id" || kl == "id" || kl == "track_id" || kl == "trackid" {
                    if let Some(s) = val.as_str().map(str::trim) {
                        if is_yt_id(s) {
                            return Some(s.to_string());
                        }
                        if let Some(id) = extract_yt_id_from_str(s) {
                            return Some(id);
                        }
                    }
                }
            }
            for val in map.values() {
                if let Some(id) = find_nested_yt_id(val, depth + 1) {
                    return Some(id);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_art_url(obj: &Value, item: &Value) -> Option<String> {
    let pick_str = |v: &Value| -> Option<String> {
        v.as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| s.starts_with("http://") || s.starts_with("https://") || s.starts_with("file://") || s.starts_with('/'))
    };
    let keys = [
        "cover", "cover_url", "coverUrl", "cover_art", "coverArt",
        "artwork", "artwork_url", "artworkUrl", "album_art", "albumArt",
        "thumbnail", "thumbnail_url", "thumbnailUrl", "thumb", "thumb_url",
        "image", "image_url", "imageUrl", "art", "art_url", "artUrl", "picture",
    ];
    for src in [obj, item] {
        for k in keys {
            if let Some(v) = src.get(k) {
                if let Some(u) = pick_str(v).or_else(|| v.get("url").or_else(|| v.get("src")).and_then(pick_str)) {
                    return Some(u);
                }
            }
        }
        if let Some(alb) = src.get("album").and_then(|v| v.as_object()) {
            for k in keys {
                if let Some(v) = alb.get(k) {
                    if let Some(u) = pick_str(v).or_else(|| v.get("url").or_else(|| v.get("src")).and_then(pick_str)) {
                        return Some(u);
                    }
                }
            }
            for ak in ["thumbnails", "images", "covers"] {
                if let Some(arr) = alb.get(ak).and_then(|v| v.as_array()) {
                    for entry in arr.iter().rev() {
                        if let Some(u) = pick_str(entry).or_else(|| entry.get("url").or_else(|| entry.get("src")).and_then(pick_str)) {
                            return Some(u);
                        }
                    }
                }
            }
        }
        for ak in ["thumbnails", "images", "covers"] {
            if let Some(arr) = src.get(ak).and_then(|v| v.as_array()) {
                for entry in arr.iter().rev() {
                    if let Some(u) = pick_str(entry).or_else(|| entry.get("url").or_else(|| entry.get("src")).and_then(pick_str)) {
                        return Some(u);
                    }
                }
            }
        }
    }
    // 1. Prefer any nested native image URL returned by Sonora (e.g. lh3.googleusercontent.com)
    for src in [obj, item] {
        if let Some(u) = find_nested_image_url(src, 0) {
            return Some(u);
        }
    }
    // 2. Otherwise derive exact unique YouTube Music video thumbnail from any nested videoId / URI
    for src in [obj, item] {
        if let Some(vid) = find_nested_yt_id(src, 0) {
            return Some(format!("https://i.ytimg.com/vi/{vid}/mqdefault.jpg"));
        }
    }
    None
}

fn looks_like_image_url(u: &str) -> bool {
    let lo = u.to_ascii_lowercase();
    if !(lo.starts_with("https://") || lo.starts_with("http://") || lo.starts_with("file://")) {
        return false;
    }
    if lo.contains("youtube.com/watch") || lo.contains("music.youtube.com/watch") || lo.contains("open.spotify.com/track") {
        return false;
    }
    lo.contains("ytimg.com")
        || lo.contains("googleusercontent.com")
        || lo.contains("ggpht.com")
        || lo.contains("scdn.co")
        || lo.contains("mzstatic.com")
        || lo.contains("tidal.com")
        || lo.contains("dzcdn.net")
        || lo.contains("sndcdn.com")
        || lo.contains("cover")
        || lo.contains("thumb")
        || lo.contains("artwork")
        || lo.ends_with(".jpg")
        || lo.ends_with(".jpeg")
        || lo.ends_with(".png")
        || lo.ends_with(".webp")
}

fn find_nested_image_url(v: &Value, depth: u8) -> Option<String> {
    if depth > 4 {
        return None;
    }
    match v {
        Value::String(s) => {
            let t = s.trim();
            looks_like_image_url(t).then(|| t.to_string())
        }
        Value::Array(arr) => arr.iter().rev().find_map(|x| find_nested_image_url(x, depth + 1)),
        Value::Object(map) => {
            for (k, val) in map {
                let kl = k.to_ascii_lowercase();
                if kl.contains("thumb") || kl.contains("cover") || kl.contains("art") || kl.contains("img") || kl.contains("image") || kl.contains("pic") {
                    if let Some(u) = find_nested_image_url(val, depth + 1) {
                        return Some(u);
                    }
                }
            }
            for val in map.values() {
                if let Some(u) = find_nested_image_url(val, depth + 1) {
                    return Some(u);
                }
            }
            None
        }
        _ => None,
    }
}

fn norm_match(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_thumb_bytes(bytes: &[u8]) -> Option<Img> {
    let dec = crate::icons::decode(bytes, crate::icons::MAX_DECODE)?;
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
    let art = image::imageops::resize(&cropped, 48, 48, image::imageops::FilterType::Triangle);
    Some(crate::icons::from_rgba(&art))
}

fn fetch_thumb_url(url: &str) -> Option<Vec<u8>> {
    if url.starts_with("file://") || url.starts_with('/') {
        let p = crate::icons::uri_path(url).unwrap_or_else(|| std::path::PathBuf::from(url));
        return yami_px::paths::read_capped(&p, crate::icons::MAX_FILE);
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        let max = crate::icons::MAX_FILE.to_string();
        return Command::new("curl")
            .args([
                "-q", "-sfL", "--max-time", "6", "--max-redirs", "3",
                "--proto", "=http,https", "--proto-redir", "=https",
                "--max-filesize", &max, "--", url,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
            .filter(|d| !d.is_empty() && d.len() as u64 <= crate::icons::MAX_FILE);
    }
    None
}

fn ensure_search_thumb(
    key: String,
    art_url: Option<String>,
    title: String,
    artist: String,
    album: String,
    kind: String,
) -> Option<Img> {
    let need_fetch = {
        let mut s = state().lock().unwrap();
        if let Some(cached) = s.search_thumbs.get(&key) {
            return cached.clone();
        }
        if s.search_thumbs.len() >= 96 {
            s.search_thumbs.clear();
        }
        s.search_thumbs.insert(key.clone(), None);
        true
    };
    if need_fetch {
        std::thread::spawn(move || {
            let mut img = art_url
                .as_deref()
                .and_then(fetch_thumb_url)
                .and_then(|b| decode_thumb_bytes(&b));
            // Fallback: only query iTunes when we have an artist (prevents duplicate generic covers on playlists/untagged rows)
            let is_album = kind.contains("album");
            let is_playlist = kind.contains("playlist");
            if img.is_none() && !is_playlist && !title.trim().is_empty() && !artist.trim().is_empty() {
                let entity = if is_album { "album" } else { "song" };
                let term = if !album.is_empty() {
                    format!("{title} {artist} {album}")
                } else {
                    format!("{title} {artist}")
                };
                if let Ok(o) = crate::proc::curl_get(
                    6,
                    384_000,
                    "https://itunes.apple.com/search",
                    &[
                        ("media", "music".into()),
                        ("entity", entity.into()),
                        ("limit", "10".into()),
                        ("term", term),
                    ],
                )
                .stderr(Stdio::null())
                .output()
                {
                    if o.status.success() {
                        if let Ok(v) = serde_json::from_slice::<Value>(&o.stdout) {
                            if let Some(arr) = v["results"].as_array() {
                                let nt = norm_match(&title);
                                let na = norm_match(&artist);
                                let nalb = norm_match(&album);
                                let best = arr
                                    .iter()
                                    .filter_map(|x| {
                                        let u = x["artworkUrl100"].as_str().or(x["artworkUrl60"].as_str())?;
                                        let xt = norm_match(
                                            x["trackName"]
                                                .as_str()
                                                .or_else(|| x["collectionName"].as_str())
                                                .unwrap_or(""),
                                        );
                                        let xa = norm_match(x["artistName"].as_str().unwrap_or(""));
                                        let xalb = norm_match(x["collectionName"].as_str().unwrap_or(""));
                                        // Artist MUST match so different artists never steal the #1 hit cover
                                        let artist_score = if xa == na {
                                            14
                                        } else if xa.contains(&na) || na.contains(&xa) {
                                            8
                                        } else {
                                            return None;
                                        };
                                        let mut score = artist_score;
                                        if xt == nt {
                                            score += 12;
                                        } else if !nt.is_empty() && (xt.contains(&nt) || nt.contains(&xt)) {
                                            score += 6;
                                        }
                                        if !nalb.is_empty() {
                                            if xalb == nalb {
                                                score += 8;
                                            } else if xalb.contains(&nalb) || nalb.contains(&xalb) {
                                                score += 4;
                                            }
                                        }
                                        Some((score, u))
                                    })
                                    .filter(|(sc, _)| *sc >= 14)
                                    .max_by_key(|(sc, _)| *sc)
                                    .map(|(_, u)| u);
                                if let Some(u) = best {
                                    img = fetch_thumb_url(u).and_then(|b| decode_thumb_bytes(&b));
                                }
                            }
                        }
                    }
                }
            }
            if let Some(decoded) = img {
                let mut s = state().lock().unwrap();
                s.search_thumbs.insert(key, Some(decoded));
            }
        });
    }
    None
}

// ── Batched English Auto-Translation for Synced Lyrics (Cached on Disk) ─────

fn tr_cache_file(key: &str) -> std::path::PathBuf {
    let h = yami_px::fnv(yami_px::FNV0, key.as_bytes());
    yami_px::paths::cache_dir().join("yami/lyrics_en").join(format!("{h:016x}.json"))
}

fn tr_load_cache(key: &str) -> Option<(String, Vec<String>)> {
    let bytes = yami_px::paths::read_capped(&tr_cache_file(key), 256 << 10)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    // Cache v2: tagged line alignment + full Spanglish/mixed-language coverage
    if v["v"].as_u64() != Some(2) {
        return None;
    }
    let lang = v["lang"].as_str().unwrap_or("").to_string();
    let lines: Vec<String> = v["lines"]
        .as_array()?
        .iter()
        .map(|x| x.as_str().unwrap_or("").to_string())
        .collect();
    Some((lang, lines))
}

fn tr_save_cache(key: &str, lang: &str, lines: &[String]) {
    static TIDY: std::sync::Once = std::sync::Once::new();
    let dir = yami_px::paths::cache_dir().join("yami/lyrics_en");
    TIDY.call_once(|| yami_px::paths::tidy(&dir, 365, 8 << 20));
    let payload = serde_json::json!({ "v": 2, "lang": lang, "lines": lines });
    if let Ok(s) = serde_json::to_string(&payload) {
        let _ = yami_px::paths::write_atomic(&tr_cache_file(key), &s);
    }
}

fn translate_chunk_en(chunk: &str) -> Option<(String, String)> {
    let o = crate::proc::curl_get(
        8,
        512_000,
        "https://translate.googleapis.com/translate_a/single",
        &[
            ("client", "gtx".into()),
            ("sl", "auto".into()),
            ("tl", "en".into()),
            ("dt", "t".into()),
            ("q", chunk.to_string()),
        ],
    )
    .stderr(Stdio::null())
    .output()
    .ok()?;
    if !o.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&o.stdout).ok()?;
    let lang = val.get(2).and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
    let segs = val.get(0)?.as_array()?;
    let mut joined = String::new();
    for seg in segs {
        if let Some(part) = seg.get(0).and_then(|v| v.as_str()) {
            joined.push_str(part);
        }
    }
    Some((lang, joined))
}

/// Match a numeric anchor tag `[0]`, `[ 12 ]`, or full-width `【3】` at the start of `s`.
/// Returns `(parsed_index, bytes_consumed)` if matched.
fn match_line_tag(s: &str, max_count: usize) -> Option<(usize, usize)> {
    let mut it = s.char_indices();
    let (_, open) = it.next()?;
    let close_ch = match open {
        '[' => ']',
        '【' => '】',
        _ => return None,
    };
    let mut digits = String::new();
    let mut saw_digit = false;
    for (idx, ch) in it {
        if ch.is_ascii_digit() {
            if digits.len() >= 3 {
                return None;
            }
            digits.push(ch);
            saw_digit = true;
        } else if ch.is_whitespace() {
            continue;
        } else if ch == close_ch && saw_digit {
            let n = digits.parse::<usize>().ok()?;
            if n < max_count {
                return Some((n, idx + ch.len_utf8()));
            }
            return None;
        } else {
            return None;
        }
    }
    None
}

fn strip_leading_tag(s: &str, max_count: usize) -> &str {
    let t = s.trim_start();
    if let Some((_, len)) = match_line_tag(t, max_count) {
        t[len..].trim()
    } else {
        t.trim()
    }
}

/// Parse `[k]`-anchored translated output so merged or split lines never cause alignment drift.
fn parse_tagged_translations(translated: &str, count: usize) -> Vec<Option<String>> {
    let mut hits: Vec<(usize, usize, usize)> = Vec::new();
    let mut byte_pos = 0usize;
    while byte_pos < translated.len() {
        let rest = &translated[byte_pos..];
        if let Some((idx, consumed)) = match_line_tag(rest, count) {
            hits.push((idx, byte_pos, byte_pos + consumed));
            byte_pos += consumed;
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            byte_pos += ch.len_utf8();
        } else {
            break;
        }
    }

    let mut out: Vec<Option<String>> = vec![None; count];
    if hits.len() * 2 >= count.max(1) {
        for i in 0..hits.len() {
            let (tag_idx, _, content_start) = hits[i];
            let content_end = if i + 1 < hits.len() { hits[i + 1].1 } else { translated.len() };
            let piece = translated[content_start..content_end]
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let clean = piece.trim();
            if !clean.is_empty() && out[tag_idx].is_none() {
                out[tag_idx] = Some(clean.to_string());
            }
        }
        return out;
    }

    // Fallback if translator stripped markers on an unusual script
    for (k, line) in translated.lines().take(count).enumerate() {
        let clean = strip_leading_tag(line, count);
        if !clean.is_empty() {
            out[k] = Some(clean.to_string());
        }
    }
    out
}

fn ensure_lyrics_translation(key: &str, lines: &[crate::lyrics::Line]) {
    let raw_lines: Vec<String> = {
        let mut s = state().lock().unwrap();
        if !s.lyrics_translate || key.is_empty() || lines.is_empty() {
            return;
        }
        if s.tr_key == key {
            return;
        }
        s.tr_key = key.to_string();
        s.tr_lang.clear();
        s.tr_lines.clear();
        s.tr_loading = true;
        lines.iter().map(|l| l.text.trim().to_string()).collect()
    };

    let key_owned = key.to_string();
    std::thread::spawn(move || {
        // 1. Instant v2 disk cache hit
        if let Some((lang, cached_lines)) = tr_load_cache(&key_owned) {
            if cached_lines.len() == raw_lines.len() || (lang == "en" && cached_lines.is_empty()) {
                let mut s = state().lock().unwrap();
                if s.tr_key == key_owned {
                    s.tr_lang = lang;
                    s.tr_lines = cached_lines;
                    s.tr_loading = false;
                }
                return;
            }
        }

        // 2. Batch all non-empty lines into ~1250-byte `[k]`-tagged chunks (fixes Spanglish & drift)
        let mut out = vec![String::new(); raw_lines.len()];
        let mut detected_lang = String::new();
        let non_empty: Vec<(usize, &str)> = raw_lines
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!s.is_empty()).then_some((i, s.as_str())))
            .collect();

        let mut pos = 0usize;
        let mut ok_any = false;
        while pos < non_empty.len() {
            let start = pos;
            let mut bytes = 0usize;
            while pos < non_empty.len() {
                let add = non_empty[pos].1.len() + 8;
                if pos > start && bytes + add > 1250 {
                    break;
                }
                bytes += add;
                pos += 1;
            }
            let slice = &non_empty[start..pos];
            let chunk: String = slice
                .iter()
                .enumerate()
                .map(|(k, (_, s))| format!("[{k}] {s}"))
                .collect::<Vec<_>>()
                .join("\n");
            let Some((lang, translated)) = translate_chunk_en(&chunk) else {
                break;
            };
            ok_any = true;
            // Record the first non-English language encountered across any verse (supports Spanglish!)
            if !lang.is_empty() && lang != "en" && (detected_lang.is_empty() || detected_lang == "en") {
                detected_lang = lang;
            } else if detected_lang.is_empty() && !lang.is_empty() {
                detected_lang = lang;
            }

            let parsed = parse_tagged_translations(&translated, slice.len());
            for (k, (orig_idx, orig_str)) in slice.iter().enumerate() {
                if let Some(clean_tr) = parsed.get(k).and_then(|o| o.as_deref()) {
                    if !clean_tr.is_empty() && norm_match(clean_tr) != norm_match(orig_str) {
                        out[*orig_idx] = clean_tr.to_string();
                    }
                }
            }
        }

        let any_changed = out.iter().any(|s| !s.is_empty());
        if !any_changed {
            detected_lang = "en".into();
            out.clear();
        } else if detected_lang.is_empty() || detected_lang == "en" {
            detected_lang = "mix".into();
        }

        if ok_any {
            tr_save_cache(&key_owned, &detected_lang, &out);
        }
        let mut s = state().lock().unwrap();
        if s.tr_key == key_owned {
            s.tr_lang = detected_lang;
            s.tr_lines = out;
            s.tr_loading = false;
        }
    });
}

fn parse_track_obj(item: &Value) -> Option<SearchTrack> {
    let obj = item.get("track").filter(|v| v.is_object()).unwrap_or(item);
    let title = str_field(obj, &["title", "name", "track_title", "label"]);
    if title.is_empty() {
        return None;
    }
    let artist = extract_artist(obj);
    let album = extract_album(obj);
    let duration = ["duration", "duration_ms", "duration_secs", "duration_seconds", "length", "length_ms"]
        .iter()
        .find_map(|k| obj.get(*k).map(fmt_dur_val).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let play_ref = ["uri", "url", "permalink", "link", "track_uri", "id"]
        .iter()
        .find_map(|k| {
            obj.get(*k)
                .or_else(|| item.get(*k))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
    let kind = str_field(obj, &["kind", "type", "item_type", "category"])
        .or_else(|| str_field(item, &["kind", "type"]))
        .to_ascii_lowercase();
    let art_url = extract_art_url(obj, item);
    let search_query = if artist.is_empty() {
        title.clone()
    } else {
        format!("{title} {artist}")
    };
    Some(SearchTrack {
        title,
        artist,
        album,
        duration,
        play_ref,
        art_url,
        search_query,
        kind,
    })
}

trait StrOrElse {
    fn or_else<F: FnOnce() -> String>(self, f: F) -> String;
}
impl StrOrElse for String {
    fn or_else<F: FnOnce() -> String>(self, f: F) -> String {
        if self.is_empty() { f() } else { self }
    }
}

fn parse_sonora_search_output(raw: &str) -> Vec<SearchTrack> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return vec![];
    }

    // 1. Try JSON output from `sonora search <query> --json`
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        let mut out = Vec::new();
        let push_arr = |arr: &[Value], out: &mut Vec<SearchTrack>| {
            for item in arr {
                if let Some(t) = parse_track_obj(item) {
                    out.push(t);
                }
            }
        };
        if let Some(arr) = val.as_array() {
            push_arr(arr, &mut out);
        } else if let Some(map) = val.as_object() {
            for key in ["tracks", "songs", "results", "items", "data", "top_results"] {
                if let Some(arr) = map.get(key).and_then(|v| v.as_array()) {
                    push_arr(arr, &mut out);
                }
            }
            if out.is_empty() {
                for v in map.values() {
                    if let Some(arr) = v.as_array() {
                        push_arr(arr, &mut out);
                    }
                }
            }
        }
        if !out.is_empty() {
            // Put tracks/songs ahead of albums/playlists if Sonora returned mixed types
            out.sort_by_key(|t| {
                if t.kind.is_empty() || t.kind.contains("track") || t.kind.contains("song") {
                    0u8
                } else {
                    1u8
                }
            });
            // If 3+ tracks with different titles/albums share one identical URL (e.g. a shared
            // artist/playlist placeholder), clear it so each row resolves its own unique cover.
            let mut url_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for t in &out {
                if let Some(u) = &t.art_url {
                    *url_counts.entry(u.clone()).or_insert(0) += 1;
                }
            }
            for t in &mut out {
                if let Some(u) = &t.art_url {
                    if url_counts.get(u).copied().unwrap_or(0) >= 3 {
                        t.art_url = None;
                    }
                }
            }
            return out;
        }
    }

    // 2. Fallback: NDJSON or plain text lines ("Title - Artist" or tab-separated)
    let mut out = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if l.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                if let Some(t) = parse_track_obj(&v) {
                    out.push(t);
                    continue;
                }
            }
        }
        let parts: Vec<&str> = if l.contains('\t') {
            l.split('\t').collect()
        } else if l.contains(" — ") {
            l.split(" — ").collect()
        } else if l.contains(" - ") {
            l.split(" - ").collect()
        } else {
            vec![l]
        };
        let title = parts.first().copied().unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let artist = parts.get(1).copied().unwrap_or("").trim().to_string();
        let album = parts.get(2).copied().unwrap_or("").trim().to_string();
        let search_query = if artist.is_empty() {
            title.clone()
        } else {
            format!("{title} {artist}")
        };
        out.push(SearchTrack {
            title,
            artist,
            album,
            duration: String::new(),
            play_ref: None,
            art_url: None,
            search_query,
            kind: String::new(),
        });
    }
    out
}

fn spawn_sonora_search(query: String, seq: u64) {
    std::thread::spawn(move || {
        let Some(bin) = find_sonora() else {
            let mut s = state().lock().unwrap();
            if s.search_seq == seq {
                s.search_loading = false;
                s.search_results.clear();
                s.search_status = "Sonora CLI not found in PATH — open Sonora or install `sonora`.".into();
            }
            return;
        };

        // Run `sonora search <query> --json`
        let out = sonora_command(&bin)
            .args(["search", &query, "--json"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();

        let (tracks, status) = match out {
            Ok(o) => {
                let stdout = String::from_utf8_lossy(&o.stdout).to_string();
                let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                let parsed = parse_sonora_search_output(&stdout);
                if !parsed.is_empty() {
                    (parsed, String::new())
                } else if !o.status.success() {
                    // Retry without `--json` in case an older Sonora CLI build lacks that flag
                    let fb = sonora_command(&bin)
                        .args(["search", &query])
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .output();
                    if let Ok(o2) = fb {
                        let parsed2 = parse_sonora_search_output(&String::from_utf8_lossy(&o2.stdout));
                        if !parsed2.is_empty() {
                            (parsed2, String::new())
                        } else {
                            let err = if !stderr.is_empty() {
                                trunc(&stderr, 72)
                            } else {
                                "Sonora search failed — make sure Sonora is open.".into()
                            };
                            (vec![], err)
                        }
                    } else {
                        (vec![], "Could not run Sonora search — make sure Sonora is open.".into())
                    }
                } else {
                    (vec![], format!("No tracks found in Sonora for \"{query}\"."))
                }
            }
            Err(_) => (vec![], "Failed to launch `sonora search`.".into()),
        };

        let mut s = state().lock().unwrap();
        if s.search_seq == seq {
            s.search_loading = false;
            s.search_results = tracks;
            s.search_status = status;
            s.search_sel = 0;
            s.search_scroll = 0.0;
            s.search_scroll_target = 0.0;
            s.search_playing_idx = None;
        }
    });
}

fn spawn_sonora_play(track: SearchTrack, queue_only: bool) {
    std::thread::spawn(move || {
        let Some(bin) = find_sonora() else {
            let mut s = state().lock().unwrap();
            s.search_toast = Some(("Sonora CLI not found".into(), Instant::now()));
            return;
        };

        let sub = if queue_only { "add" } else { "play" };
        let mut played = false;

        // 1. Prefer direct URI/URL/ID when Sonora returned a valid URI or URL
        if let Some(ref r) = track.play_ref {
            if r.contains("://") || r.contains(':') {
                let st = sonora_command(&bin)
                    .args([sub, r])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if st.is_ok_and(|c| c.success()) {
                    played = true;
                }
            }
        }

        // 2. Reliable search-play in Sonora: `sonora play -s "<title> <artist>"`
        if !played {
            let st = sonora_command(&bin)
                .args([sub, "-s", &track.search_query])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if st.is_ok_and(|c| c.success()) {
                played = true;
            }
        }

        // 3. Fallback with raw ID if `play -s` failed
        if !played {
            if let Some(ref r) = track.play_ref {
                let _ = sonora_command(&bin)
                    .args([sub, r])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    });
}

// ── Public Hooks Called From popups.rs / click.rs / media.rs ────────────────


pub fn play_yt_in_sonora(id: &str, title: &str, channel: &str, music: bool) {
    let url = if music {
        format!("https://music.youtube.com/watch?v={id}")
    } else {
        format!("https://www.youtube.com/watch?v={id}")
    };
    let q = if channel.is_empty() { title.to_string() } else { format!("{title} {channel}") };
    spawn_sonora_play(
        SearchTrack {
            title: title.to_string(),
            artist: channel.to_string(),
            album: String::new(),
            duration: String::new(),
            play_ref: Some(url),
            art_url: None,
            search_query: q,
            kind: if music { "song".into() } else { "video".into() },
        },
        false,
    );
}


fn draw_manga_sfx(ui: &mut Ui, face: crate::font::Face, x: i32, y: i32, txt: &str, fill: C, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.03 || txt.is_empty() {
        return;
    }
    let border = C::hex(0x1A0E16).alpha(0.95 * a);
    let shd = C::hex(0x0D070B).alpha(0.45 * a);

    // Soft drop shadow + crisp 2px dark plum manga outline
    ui.cv.text(ui.f, face, x + 2, y + 3, txt, shd);
    for oy in -2..=2 {
        for ox in -2..=2 {
            if ox * ox + oy * oy <= 5 && (ox != 0 || oy != 0) {
                ui.cv.text(ui.f, face, x + ox, y + oy, txt, border);
            }
        }
    }
    // Chunky pastel manga fill (1px double-strike for bold cute weight)
    let col = fill.alpha(a);
    ui.cv.text(ui.f, face, x + 1, y, txt, col);
    ui.cv.text(ui.f, face, x, y, txt, col);
}

/// Returns (words, elapsed_in_line, line_duration, line_seed)
fn launcher_sfx_source(st: &State, preview_title: Option<&str>, t: f32) -> (Vec<String>, f32, f32, usize) {
    let split_clean = |s: &str| -> Vec<String> {
        s.split_whitespace()
            .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '(' | ')' | '[' | ']' | ',')))
            .filter(|w| !w.is_empty())
            .map(|w| w.to_uppercase())
            .collect()
    };

    // 1. Live synced lyrics from Sonora (highest priority when playing & not previewing another track)
    if preview_title.is_none() && st.media.playing() {
        let ly = &st.lyrics;
        if ly.synced && !ly.lines.is_empty() {
            ensure_lyrics_translation(&ly.key, &ly.lines);
            let pos = st.media.now_pos();
            if let Some(idx) = ly.now(pos) {
                let tr = {
                    let s = state().lock().unwrap();
                    if s.lyrics_translate && s.tr_key == ly.key {
                        s.tr_lines.get(idx).filter(|x| !x.trim().is_empty()).cloned()
                    } else {
                        None
                    }
                };
                let raw = tr.unwrap_or_else(|| ly.lines[idx].text.clone());
                let words = split_clean(&raw);
                if !words.is_empty() {
                    let start_at = ly.lines[idx].at;
                    let end_at = ly.lines.get(idx + 1).map(|l| l.at).unwrap_or(start_at + 4.2);
                    let dur = (end_at - start_at).clamp(1.2, 7.5) as f32;
                    let local_t = (pos - start_at).max(0.0) as f32;
                    return (words, local_t.min(dur), dur, idx * 13);
                }
            }
        }
    }

    // 2. Cute thoughts during audio preview
    if preview_title.is_some() {
        const PREV_THOUGHTS: &[&str] = &[
            "OOH THIS HITS",
            "LOVE THIS VIBE",
            "PLAY IT IN SONORA",
            "SO GOOD ♪",
            "DANCING ALREADY ♫",
        ];
        let dur = 3.8f32;
        let seq = (t / dur) as usize;
        return (split_clean(PREV_THOUGHTS[seq % PREV_THOUGHTS.len()]), t % dur, dur, seq * 7);
    }

    // 3. Her own thoughts while Sonora is playing a song without synced lyrics
    if st.media.playing() {
        const PLAY_THOUGHTS: &[&str] = &[
            "DANCING WITH YOU",
            "SUCH A GOOD VIBE",
            "FEEL THE BEAT ♪",
            "RIGHT HERE ♫",
            "LOVE THIS TRACK",
        ];
        let dur = 4.2f32;
        let seq = (t / dur) as usize;
        return (split_clean(PLAY_THOUGHTS[seq % PLAY_THOUGHTS.len()]), t % dur, dur, seq * 11);
    }

    // 4. Cozy time-of-day thoughts while browsing
    let hr = crate::clock::local_now().hour;
    let pool: &[&str] = if hr >= 22 || hr < 5 {
        &["LATE NIGHT VIBES", "RIGHT HERE WITH YOU", "PLAY SOMETHING SOFT", "QUIET NIGHTS ♪"]
    } else if hr < 12 {
        &["GOOD MORNING ♪", "FIRST SONG TODAY", "PICK A TRACK", "LETS WAKE UP ♫"]
    } else if hr < 17 {
        &["HEY THERE ♪", "PICK A SONG", "LETS DANCE ♫", "WHAT ARE WE PLAYING"]
    } else {
        &["COZY EVENING ♪", "PLAY A SONG", "HERE WITH YOU ♫", "CHILL TIME"]
    };
    let dur = 4.4f32;
    let seq = (t / dur) as usize;
    (split_clean(pool[seq % pool.len()]), t % dur, dur, seq * 5)
}

fn group_manga_phrases(words: &[String], max_chars: usize, max_chunks: usize) -> Vec<String> {
    if words.is_empty() {
        return Vec::new();
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in words {
        if cur.is_empty() {
            cur.push_str(w);
        } else if cur.chars().count() + 1 + w.chars().count() <= max_chars {
            cur.push_str(" ");
            cur.push_str(w);
        } else if chunks.len() + 1 < max_chunks {
            chunks.push(std::mem::take(&mut cur));
            cur.push_str(w);
        } else if cur.chars().count() + 1 + w.chars().count() <= max_chars + 8 {
            cur.push_str(" ");
            cur.push_str(w);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TalkReact {
    Next,
    Prev,
    Pause,
    Resume,
    Marathon,
}

struct PopupTalkState {
    initialized: bool,
    last_key: String,
    prev_stack: Vec<String>,
    was_playing: bool,
    react: Option<(TalkReact, Instant, usize)>,
    react_seq: usize,
    session_start: Option<Instant>,
    last_play_at: Option<Instant>,
    tracks_in_session: usize,
    last_marathon_mark: u64,
}

impl Default for PopupTalkState {
    fn default() -> Self {
        Self {
            initialized: false,
            last_key: String::new(),
            prev_stack: Vec::new(),
            was_playing: false,
            react: None,
            react_seq: 0,
            session_start: None,
            last_play_at: None,
            tracks_in_session: 0,
            last_marathon_mark: 0,
        }
    }
}

fn draw_popup_chibi_talk(ui: &mut Ui, st: &State, slot: R, dancer_t: f32, accent: C) {
    draw_chibi_stage(ui, st, slot, 0.96, dancer_t, accent, false, true);
    if slot.w < 140 || slot.h < 140 {
        return;
    }

    let playing = st.media.playing();
    let hr = crate::clock::local_now().hour;
    let is_late_night = hr >= 23 || hr < 5;
    let is_deep_night = hr >= 1 && hr < 5;
    let track_key = if st.media.title.is_empty() {
        String::new()
    } else {
        format!("{}|{}", st.media.title, st.media.art)
    };
    let now = Instant::now();

    static TALK_STATE: OnceLock<Mutex<PopupTalkState>> = OnceLock::new();
    let (active_react, session_mins, tracks_count) = {
        let mut s = TALK_STATE
            .get_or_init(|| Mutex::new(PopupTalkState::default()))
            .lock()
            .unwrap();

        if !s.initialized {
            s.initialized = true;
            s.last_key = track_key.clone();
            s.was_playing = playing;
            if playing {
                s.session_start = Some(now);
                s.last_play_at = Some(now);
                if !track_key.is_empty() {
                    s.tracks_in_session = 1;
                }
            }
        } else {
            if !playing {
                if let Some(lp) = s.last_play_at {
                    if now.duration_since(lp).as_secs() > 20 * 60 {
                        s.session_start = None;
                        s.tracks_in_session = 0;
                        s.last_marathon_mark = 0;
                    }
                }
            } else {
                if s.session_start.is_none() {
                    s.session_start = Some(now);
                    s.tracks_in_session = if track_key.is_empty() { 0 } else { 1 };
                    s.last_marathon_mark = 0;
                }
                s.last_play_at = Some(now);
            }

            let mut track_changed = false;
            if !track_key.is_empty() && !s.last_key.is_empty() && track_key != s.last_key {
                track_changed = true;
                let kind = if s.prev_stack.last().map(|k| k == &track_key).unwrap_or(false) {
                    s.prev_stack.pop();
                    TalkReact::Prev
                } else {
                    let old = s.last_key.clone();
                    s.prev_stack.push(old);
                    if s.prev_stack.len() > 24 {
                        s.prev_stack.remove(0);
                    }
                    TalkReact::Next
                };
                s.last_key = track_key.clone();
                s.tracks_in_session = s.tracks_in_session.saturating_add(1);
                s.react_seq = s.react_seq.wrapping_add(1);
                s.react = Some((kind, now, s.react_seq));
            } else if !track_key.is_empty() && s.last_key.is_empty() {
                s.last_key = track_key.clone();
                if playing {
                    s.tracks_in_session = s.tracks_in_session.max(1);
                }
            }

            if !track_changed && playing != s.was_playing {
                let kind = if playing {
                    TalkReact::Resume
                } else {
                    TalkReact::Pause
                };
                s.react_seq = s.react_seq.wrapping_add(1);
                s.react = Some((kind, now, s.react_seq));
            }
            s.was_playing = playing;

            if playing && is_late_night {
                if let Some(start) = s.session_start {
                    let mins = now.duration_since(start).as_secs() / 60;
                    let mark = mins / 30;
                    if mark >= 1 && mark > s.last_marathon_mark && s.react.is_none() {
                        s.last_marathon_mark = mark;
                        s.react_seq = s.react_seq.wrapping_add(1);
                        s.react = Some((TalkReact::Marathon, now, s.react_seq));
                    }
                }
            }
        }

        let active = match s.react {
            Some((kind, at, seq)) => {
                let dur = match kind {
                    TalkReact::Next | TalkReact::Prev => 2.8f32,
                    TalkReact::Resume => 2.6f32,
                    TalkReact::Pause => 3.4f32,
                    TalkReact::Marathon => 4.2f32,
                };
                let elapsed = now.duration_since(at).as_secs_f32();
                if elapsed < dur {
                    Some((kind, elapsed, dur, seq))
                } else {
                    s.react = None;
                    None
                }
            }
            None => None,
        };

        let mins = s
            .session_start
            .map(|st0| now.duration_since(st0).as_secs() / 60)
            .unwrap_or(0);
        (active, mins, s.tracks_in_session)
    };

    let (line, dur, local_t, active_color) = if let Some((kind, elapsed, rdur, rseq)) = active_react {
        ui.anim = true;
        let (rpool, col): (&[&str], C) = match kind {
            TalkReact::Next => (
                &[
                    "OOOH NEXT TRACK! ♪",
                    "FRESH BEAT INCOMING ♫",
                    "SKIPPING AHEAD ~",
                    "NEW VIBE UNLOCKED ♪",
                    "WHAT IS NEXT?! ♫",
                ],
                C::hex(0x7CE8FF),
            ),
            TalkReact::Prev => (
                &[
                    "RUN THAT BACK! ♪",
                    "ONE MORE TIME ~",
                    "LOVED THAT ONE TOO ♫",
                    "REWINDING THE VIBE ♪",
                    "BACK TO A FAVORITE ~",
                ],
                C::hex(0xFFD27D),
            ),
            TalkReact::Pause => (
                &[
                    "BREATHER TIME ~",
                    "PAUSED... WAITING HERE ♪",
                    "HOLDING THE BEAT ~",
                    "QUIET MOMENT ♫",
                    "READY WHEN YOU ARE ~",
                ],
                C::hex(0xC9B6FF),
            ),
            TalkReact::Resume => (
                &[
                    "AND WE ARE BACK! ♪",
                    "RESUME THE GROOVE ♫",
                    "DANCE MODE ON ~",
                    "HERE WE GO AGAIN! ♪",
                ],
                C::hex(0x98F5B1),
            ),
            TalkReact::Marathon => (
                &[
                    "MIDNIGHT MARATHON! ♪",
                    "STILL GOING STRONG ~",
                    "NIGHT OWL SESSION ♫",
                    "HYDRATE A LITTLE OKAY? ♪",
                    "NO SLEEP JUST MUSIC ~",
                ],
                C::hex(0xFFB6D9),
            ),
        };
        (rpool[rseq % rpool.len()], rdur, elapsed, col)
    } else {
        let deep_marathon = is_late_night
            && (session_mins >= 45
                || tracks_count >= 10
                || (is_deep_night && (session_mins >= 15 || tracks_count >= 4)));
        let pool: &[&str] = if playing {
            if deep_marathon {
                &[
                    "SLEEPY BUT STILL DANCING ~",
                    "DEEP NIGHT MARATHON ♫",
                    "STILL VIBING THIS LATE? ♪",
                    "REST SOON OKAY? ~",
                    "LATE NIGHT SOUL SESH ♫",
                    "SIP SOME WATER ~",
                    "EYES GETTING HEAVY ♪",
                    "BEST NIGHT COMPANION ♫",
                ]
            } else if is_late_night {
                &[
                    "MIDNIGHT VIBES ♪",
                    "LATE NIGHT GROOVE ~",
                    "JUST US & THE BEAT ♫",
                    "STILL UP WITH YOU ~",
                    "AFTER HOURS PLAYLIST ♪",
                    "NIGHT OWL JAM ♫",
                    "COZY LATE SESSION ~",
                    "ONE MORE TRACK? ♪",
                ]
            } else {
                &[
                    "LOVE THIS SONG ♪",
                    "DANCING WITH YOU ~",
                    "SUCH A GOOD VIBE",
                    "THIS PART HITS ♪",
                    "FEEL THE BEAT ♫",
                    "RIGHT HERE WITH YOU",
                    "STAY A LITTLE LONGER ~",
                    "BEST PLAYLIST EVER ♫",
                ]
            }
        } else if is_late_night && (session_mins >= 25 || tracks_count >= 6) {
            &[
                "GOOD MARATHON TONIGHT ♪",
                "REST YOUR EARS A BIT ~",
                "SLEEPY VIBES NOW ♫",
            ]
        } else if hr >= 22 || hr < 5 {
            &["LATE NIGHT CHILL ♪", "QUIET NIGHTS ~", "RIGHT HERE WITH YOU ♫"]
        } else if hr < 12 {
            &["GOOD MORNING ♪", "READY FOR MUSIC? ~", "PLAY SOMETHING FRESH ♫"]
        } else if hr < 17 {
            &["HEY THERE ♪", "HIT PLAY & WATCH ME DANCE ~", "CHILL BREAK ♫"]
        } else {
            &["COZY EVENING ♪", "PLAY SOMETHING WARM ~", "RIGHT HERE WITH YOU ♫"]
        };

        let pdur = 4.6f32;
        let (seq, lt) = if playing {
            ui.anim = true;
            ((dancer_t / pdur) as usize, dancer_t % pdur)
        } else {
            (0usize, pdur * 0.55)
        };
        let col = if deep_marathon {
            C::hex(0xC9B6FF)
        } else {
            lyrics_color(st, accent)
        };
        (pool[seq % pool.len()], pdur, lt, col)
    };

    let words: Vec<String> = line.split_whitespace().map(|w| w.to_string()).collect();
    let phrases = group_manga_phrases(&words, 12, 3);
    let n = phrases.len();
    if n == 0 {
        return;
    }

    let reveal_frac = if active_react.is_some() { 0.42 } else { 0.62 };
    let reveal_span = (dur * reveal_frac).max(0.4);
    let step = (reveal_span / n as f32).clamp(0.18, 0.90);
    let line_fade_out = ((dur - local_t) / 0.35).clamp(0.0, 1.0);
    let active_idx = ((local_t / step).floor() as usize).min(n - 1);
    let max_side_w = (slot.w * 64 / 100).max(110);

    ui.cv.push_clip(slot);
    for (i, phrase) in phrases.iter().enumerate() {
        let born = i as f32 * step;
        let age = local_t - born;
        if age < 0.0 {
            continue;
        }
        let fade_in = (age / 0.16).clamp(0.0, 1.0);
        let is_active = i == active_idx;
        let a = (fade_in * line_fade_out).clamp(0.0, 1.0);
        let alpha = a * a * (3.0 - 2.0 * a) * if is_active { 1.0 } else { 0.76 };

        let face = if ui.f.width(font::px(22), phrase) <= max_side_w {
            font::px(22)
        } else {
            font::px(16)
        };
        let lw = ui.f.width(face, phrase);
        let pop_y = ((1.0 - fade_in) * 6.0).round() as i32;

        // Frame the top & bottom corners so her face stays completely clear
        let (x, y) = match i % 3 {
            0 => (slot.x + 6, slot.y + 8 + pop_y),
            1 => ((slot.right() - lw - 6).max(slot.x + 6), slot.y + 42 + pop_y),
            _ => (slot.x + 6, (slot.bottom() - 40 + pop_y).max(slot.y + 76)),
        };

        let fill = if is_active { active_color } else { C::hex(0xFFF3E8) };
        draw_manga_sfx(ui, face, x, y, phrase, fill, alpha);
    }
    ui.cv.pop_clip();
}

pub fn draw_launcher_chibi(ui: &mut Ui, st: &State, slot: R, preview_title: Option<&str>) {
    if !dancer_has_frames() || slot.h < 96 || slot.w < 96 {
        return;
    }
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let t = T0.get_or_init(std::time::Instant::now).elapsed().as_secs_f32();
    let stage_col = if st.set.lyrics_accent { ui.t.ember } else { C::hex(DEFAULT_CHIBI_PINK) };
    let active_lyr = lyrics_color(st, ui.t.ember);

    draw_chibi_stage(ui, st, slot, 0.98, t, stage_col, false, false);

    let (words, local_t, dur, _seed) = launcher_sfx_source(st, preview_title, t);
    if words.is_empty() {
        return;
    }

    let wide = slot.w >= 480;
    let phrases = group_manga_phrases(&words, if wide { 16 } else { 12 }, if wide { 6 } else { 4 });
    let n = phrases.len();
    if n == 0 {
        return;
    }

    let reveal_span = (dur * 0.72).max(0.4);
    let step = (reveal_span / n as f32).clamp(0.18, 0.85);
    let line_fade_out = ((dur - local_t) / 0.28).clamp(0.0, 1.0);
    let active_idx = ((local_t / step).floor() as usize).min(n - 1);

    let cx = slot.x + slot.w / 2;
    let chibi_half = (slot.h * 36 / 100).clamp(64, 118);

    ui.cv.push_clip(slot);
    if wide {
        let left_n = n.div_ceil(2);
        let right_n = n - left_n;
        let left_edge = cx - chibi_half - 12;
        let right_edge = cx + chibi_half + 12;
        let side_w = (left_edge - (slot.x + 12)).max(110);

        for (i, phrase) in phrases.iter().enumerate() {
            let born = i as f32 * step;
            let age = local_t - born;
            if age < 0.0 {
                continue;
            }
            let fade_in = (age / 0.14).clamp(0.0, 1.0);
            let is_active = i == active_idx;
            let a = (fade_in * line_fade_out).clamp(0.0, 1.0);
            let alpha = a * a * (3.0 - 2.0 * a) * if is_active { 1.0 } else { 0.72 };

            let face = if ui.f.width(font::px(24), phrase) <= side_w {
                font::px(24)
            } else if ui.f.width(font::px(20), phrase) <= side_w {
                font::px(20)
            } else {
                font::px(16)
            };
            let lw = ui.f.width(face, phrase);

            let (is_right, col_idx, col_len) = if i < left_n {
                (false, i, left_n)
            } else {
                (true, i - left_n, right_n.max(1))
            };

            let row_h = 46;
            let total_h = col_len as i32 * row_h;
            let start_y = slot.y + ((slot.h - total_h) / 2).max(12);
            let pop_y = ((1.0 - fade_in) * 8.0).round() as i32;
            let y = (start_y + col_idx as i32 * row_h + pop_y).clamp(slot.y + 8, slot.bottom() - 32);

            let x = if is_right {
                right_edge.min(slot.right() - lw - 10)
            } else {
                (left_edge - lw).max(slot.x + 10)
            };

            let fill = if is_active { active_lyr } else { C::hex(0xFFF3E8) };
            draw_manga_sfx(ui, face, x, y, phrase, fill, alpha);
        }
    } else {
        let max_side_w = (slot.w * 48 / 100).max(90);
        let row_h = (slot.h / (n as i32 + 1)).clamp(28, 52);
        for (i, phrase) in phrases.iter().enumerate() {
            let born = i as f32 * step;
            let age = local_t - born;
            if age < 0.0 {
                continue;
            }
            let fade_in = (age / 0.14).clamp(0.0, 1.0);
            let is_active = i == active_idx;
            let a = (fade_in * line_fade_out).clamp(0.0, 1.0);
            let alpha = a * a * (3.0 - 2.0 * a) * if is_active { 1.0 } else { 0.72 };

            let face = if ui.f.width(font::px(22), phrase) <= max_side_w {
                font::px(22)
            } else {
                font::px(16)
            };
            let lw = ui.f.width(face, phrase);
            let is_right = i % 2 == 1;
            let pop_y = ((1.0 - fade_in) * 6.0).round() as i32;
            let x = if is_right {
                (slot.right() - lw - 6).max(slot.x + 6)
            } else {
                (slot.x + 6).min(slot.right() - lw - 6)
            };
            let y = (slot.y + 10 + i as i32 * row_h + pop_y).clamp(slot.y + 4, slot.bottom() - 28);
            let fill = if is_active { active_lyr } else { C::hex(0xFFF3E8) };
            draw_manga_sfx(ui, face, x, y, phrase, fill, alpha);
        }
    }
    ui.cv.pop_clip();
}

const DEFAULT_LYRICS_PINK: u32 = 0xFF94B8;
const DEFAULT_CHIBI_PINK: u32 = 0xF4A7BE;

fn lyrics_color(st: &State, accent: C) -> C {
    if st.set.lyrics_accent {
        accent
    } else {
        C::hex(DEFAULT_LYRICS_PINK)
    }
}

pub fn lyrics_mode() -> bool {
    state().lock().unwrap().mode == ViewMode::Lyrics
}

pub fn search_mode() -> bool {
    state().lock().unwrap().mode == ViewMode::Search
}

pub fn toggle_lyrics_mode() {
    let mut s = state().lock().unwrap();
    s.mode = if s.mode == ViewMode::Lyrics {
        ViewMode::Player
    } else {
        ViewMode::Lyrics
    };
    s.quit_target = None;
}

pub fn toggle_lyrics_translate() {
    let mut s = state().lock().unwrap();
    s.lyrics_translate = !s.lyrics_translate;
    if s.lyrics_translate {
        s.tr_key.clear();
    }
}

pub fn cycle_lyrics_dancer() {
    let mut s = state().lock().unwrap();
    s.w_dancer_mode = (s.w_dancer_mode + 1) % 5;
    save_dancer_mode(s.w_dancer_mode);
}

pub fn on_lyrics_seek(idx: usize, at: f64) {
    let mut s = state().lock().unwrap();
    s.lyrics_last_idx = Some(idx);
    s.lyrics_line_start = at;
    s.lyrics_prog_smooth = 0.0;
    s.w_last_idx = Some(idx);
    s.w_line_start = at;
    s.w_prog_smooth = 0.0;
}

pub fn toggle_search_mode() {
    let mut s = state().lock().unwrap();
    s.mode = if s.mode == ViewMode::Search {
        ViewMode::Player
    } else {
        ViewMode::Search
    };
    s.quit_target = None;
}

pub fn trigger_search_now() {
    let (q, seq) = {
        let mut s = state().lock().unwrap();
        let q = s.search_field.text.trim().to_string();
        s.search_dirty_at = None;
        if q.is_empty() {
            s.search_loading = false;
            s.search_results.clear();
            s.search_status.clear();
            return;
        }
        s.search_last_query = q.clone();
        s.search_seq += 1;
        s.search_loading = true;
        s.search_status.clear();
        (q, s.search_seq)
    };
    spawn_sonora_search(q, seq);
}

pub fn clear_search() {
    let mut s = state().lock().unwrap();
    s.search_field.clear();
    s.search_last_query.clear();
    s.search_dirty_at = None;
    s.search_seq += 1;
    s.search_loading = false;
    s.search_results.clear();
    s.search_status.clear();
    s.search_sel = 0;
    s.search_scroll = 0.0;
    s.search_scroll_target = 0.0;
    s.search_playing_idx = None;
}

pub fn play_result(idx: usize) {
    let track = {
        let mut s = state().lock().unwrap();
        let Some(t) = s.search_results.get(idx).cloned() else { return };
        s.search_sel = idx;
        s.search_playing_idx = Some(idx);
        s.search_toast = Some((format!("Playing in Sonora: {}", trunc(&t.title, 28)), Instant::now()));
        t
    };
    spawn_sonora_play(track, false);
}

pub fn queue_result(idx: usize) {
    let track = {
        let mut s = state().lock().unwrap();
        let Some(t) = s.search_results.get(idx).cloned() else { return };
        s.search_sel = idx;
        s.search_toast = Some((format!("Added to Sonora queue: {}", trunc(&t.title, 24)), Instant::now()));
        t
    };
    spawn_sonora_play(track, true);
}

const SEARCH_ROW_H: f32 = 58.0;

pub fn search_wheel(d: i32) {
    let mut s = state().lock().unwrap();
    let total_h = s.search_results.len() as f32 * SEARCH_ROW_H;
    let max_scroll = (total_h - 380.0).max(0.0);
    s.search_scroll_target = (s.search_scroll_target + d as f32 * (SEARCH_ROW_H * 2.2)).clamp(0.0, max_scroll);
}

/// Handle keyboard typing, navigation, Enter-to-search/play, and Escape inside Search Mode.
pub fn on_key(e: &KeyEvent, mods: &Modifiers) -> bool {
    match e.keysym {
        Keysym::Escape => {
            let mut s = state().lock().unwrap();
            s.mode = ViewMode::Player;
            true
        }
        Keysym::Down => {
            let mut s = state().lock().unwrap();
            if !s.search_results.is_empty() {
                s.search_sel = (s.search_sel + 1).min(s.search_results.len() - 1);
                ensure_sel_visible(&mut s);
            }
            true
        }
        Keysym::Up => {
            let mut s = state().lock().unwrap();
            if !s.search_results.is_empty() {
                s.search_sel = s.search_sel.saturating_sub(1);
                ensure_sel_visible(&mut s);
            }
            true
        }
        Keysym::Return | Keysym::KP_Enter => {
            let action = {
                let s = state().lock().unwrap();
                let q = s.search_field.text.trim().to_string();
                if q.is_empty() {
                    None
                } else if q != s.search_last_query || (s.search_results.is_empty() && !s.search_loading) {
                    Some(Err(q))
                } else if !s.search_results.is_empty() {
                    Some(Ok(s.search_sel.min(s.search_results.len() - 1)))
                } else {
                    None
                }
            };
            match action {
                Some(Err(_)) => trigger_search_now(),
                Some(Ok(idx)) => play_result(idx),
                None => {}
            }
            true
        }
        _ => {
            let mut s = state().lock().unwrap();
            if crate::app::App::edit_field(&mut s.search_field, e, mods) {
                let q = s.search_field.text.trim().to_string();
                if q.is_empty() {
                    s.search_dirty_at = None;
                    s.search_results.clear();
                    s.search_status.clear();
                    s.search_last_query.clear();
                } else {
                    s.search_dirty_at = Some(Instant::now());
                }
                true
            } else {
                false
            }
        }
    }
}

fn ensure_sel_visible(s: &mut UiState) {
    let view_h = 380.0;
    let top = s.search_sel as f32 * SEARCH_ROW_H;
    let bot = top + SEARCH_ROW_H;
    if top < s.search_scroll_target {
        s.search_scroll_target = top;
    } else if bot > s.search_scroll_target + view_h {
        s.search_scroll_target = (bot - view_h).max(0.0);
    }
}

pub fn toggle_panel(p: u8) {
    let mut s = state().lock().unwrap();
    s.panel = if s.panel == p { 0 } else { p };
    s.quit_target = None;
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

pub fn toggle_quit_target(inst: &str) {
    let mut s = state().lock().unwrap();
    if s.quit_target.as_deref() == Some(inst) {
        s.quit_target = None;
    } else if !inst.is_empty() {
        s.quit_target = Some(inst.to_string());
    }
}

pub fn clear_quit_target() {
    state().lock().unwrap().quit_target = None;
}

/// Exact Zenith 1:1 proportions (~58% width x ~54.5% height on 1080p)
pub fn size() -> (i32, i32) {
    (1116, 588)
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
    let card = if dark {
        t.code_bg.lerp(t.surface, 0.35).alpha(0.68)
    } else {
        t.surface.alpha(0.76)
    };
    let hero = if dark {
        t.code_bg.lerp(t.surface, 0.22).alpha(0.72)
    } else {
        t.surface.alpha(0.80)
    };
    let well = if dark {
        C::hex(0x060608).alpha(0.80)
    } else {
        t.code_bg.alpha(0.82)
    };
    let side_bg = if dark {
        C::hex(0x050609).alpha(0.20)
    } else {
        C::hex(0xffffff).alpha(0.18)
    };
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
        danger: C::hex(0xe5484d),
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

    let elapsed = st.started.elapsed().as_secs_f32();
    let lt = crate::clock::local_now();
    let (yr, mo, dy, hr, mn) = (lt.year as i32, lt.mon as i32, lt.day as i32, lt.hour as i32, lt.min as i32);
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let sec = ((unix_ms / 1000) % 60) as i32;
    let sec_f = (unix_ms % 60_000) as f32 / 1000.0;

    let raw_pos = st
        .seek
        .map(|f| f as f64 * m.length)
        .unwrap_or_else(|| m.now_pos());
    let raw_prog = if m.length > 0.5 {
        (raw_pos / m.length).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let track_key = format!("{}\t{}\t{}\t{}", m.inst, m.title, m.artist, m.art);

    // Debounced auto-search check + frame-rate-independent smoothing
    let mut pending_search: Option<(String, u64)> = None;
    let (
        dt,
        view_mode,
        panel,
        viz_mode,
        shuffle,
        loop_idx,
        quit_target,
        bars,
        side_bars,
        peaks,
        play_p,
        dial_img,
        ambient_bg,
        prog,
        live_pos,
    ) = {
        let mut s = state().lock().unwrap();
        let now = Instant::now();
        let dt = now.duration_since(s.last_frame).as_secs_f32().clamp(0.001, 0.05);
        s.last_frame = now;

        // Track-change & seek-release smoothing so the album progress bar never snaps back abruptly
        if s.album_track_key != track_key {
            let had_prev = !s.album_track_key.is_empty();
            s.album_track_key = track_key;
            s.last_seek_frac = None;
            s.seek_hold = None;
            if had_prev && s.album_prog > 0.015 {
                s.album_old_prog = s.album_prog;
                s.album_old_alpha = 1.0;
                s.album_prog = 0.0;
                s.album_new_alpha = 0.0;
                s.album_changed_at = Some(now);
            } else {
                s.album_old_alpha = 0.0;
                s.album_prog = if had_prev { 0.0 } else { raw_prog };
                s.album_new_alpha = 1.0;
                s.album_changed_at = had_prev.then_some(now);
            }
        }

        // Latch released seek target briefly while `playerctl position` updates MPRIS
        if let Some(f) = st.seek {
            let fc = f.clamp(0.0, 1.0);
            s.last_seek_frac = Some(fc);
            s.seek_hold = None;
            s.album_changed_at = None;
        } else if let Some(prev_f) = s.last_seek_frac.take() {
            s.seek_hold = Some((prev_f, now));
        }

        let mut target_prog = raw_prog;
        let mut disp_pos = raw_pos;

        if let Some((held_f, at)) = s.seek_hold {
            if at.elapsed().as_millis() < 950 && (raw_prog - held_f).abs() > 0.035 {
                target_prog = held_f;
                if m.length > 0.5 {
                    disp_pos = held_f as f64 * m.length;
                }
            } else {
                s.seek_hold = None;
            }
        } else if let Some(at) = s.album_changed_at {
            // Suppress stale MPRIS position from the previous song right after switching tracks
            if at.elapsed().as_millis() < 750 && raw_prog > 0.15 {
                target_prog = 0.0;
                disp_pos = 0.0;
            } else {
                s.album_changed_at = None;
            }
        }

        // Smoothly glide album perimeter progress (fast while dragging, silky ease on seeks/playback)
        let prog_rate = if st.seek.is_some() { 28.0 } else { 14.0 };
        let pk = 1.0 - (-prog_rate * dt).exp();
        s.album_prog += (target_prog - s.album_prog) * pk;
        if (target_prog - s.album_prog).abs() < 0.0006 {
            s.album_prog = target_prog;
        }

        // Dissolve outgoing track's perimeter bar in place while bringing in the new track cleanly
        if s.album_old_alpha > 0.0 {
            let ok = 1.0 - (-10.0 * dt).exp();
            s.album_old_alpha *= 1.0 - ok;
            if s.album_old_alpha < 0.008 {
                s.album_old_alpha = 0.0;
            }
        }
        if s.album_new_alpha < 1.0 {
            let nk = 1.0 - (-9.0 * dt).exp();
            s.album_new_alpha += (1.0 - s.album_new_alpha) * nk;
            if 1.0 - s.album_new_alpha < 0.008 {
                s.album_new_alpha = 1.0;
            }
        }

        if let Some(qt) = &s.quit_target {
            let alive = st.players.iter().any(|pl| pl.inst == *qt) || st.media.inst == *qt;
            if !alive {
                s.quit_target = None;
            }
        }

        // Smooth scroll for Search Mode
        if s.mode == ViewMode::Search {
            let sk = 1.0 - (-18.0 * dt).exp();
            s.search_scroll += (s.search_scroll_target - s.search_scroll) * sk;
            if (s.search_scroll_target - s.search_scroll).abs() < 0.3 {
                s.search_scroll = s.search_scroll_target;
            }
            if let Some((_, at)) = &s.search_toast {
                if at.elapsed().as_secs_f32() > 3.2 {
                    s.search_toast = None;
                }
            }
            // Auto-trigger debounced search 450ms after user stops typing (>= 2 chars)
            if let Some(dirty_at) = s.search_dirty_at {
                if dirty_at.elapsed().as_millis() >= 450 {
                    s.search_dirty_at = None;
                    let q = s.search_field.text.trim().to_string();
                    if q.chars().count() >= 2 && q != s.search_last_query {
                        s.search_last_query = q.clone();
                        s.search_seq += 1;
                        s.search_loading = true;
                        s.search_status.clear();
                        pending_search = Some((q, s.search_seq));
                    }
                }
            }
        }

        let target_play = if is_playing { 1.0 } else { 0.0 };
        let play_k = 1.0 - (-14.0 * dt).exp();
        s.play_p += (target_play - s.play_p) * play_k;
        if (target_play - s.play_p).abs() < 0.002 {
            s.play_p = target_play;
        }

        // Calm, fluid time constants matching the desktop widget across 60/120/144/180Hz
        let atk_k = 1.0 - (-16.0 * dt).exp();
        let dec_k = 1.0 - (-6.0 * dt).exp();
        let peak_fall = 0.42 * dt;

        for i in 0..audio::BANDS {
            let target = if audio_live {
                let c = st.viz.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let l = st.viz.get(i.saturating_sub(1)).copied().unwrap_or(c).clamp(0.0, 1.0);
                let rt = st.viz.get((i + 1).min(audio::BANDS - 1)).copied().unwrap_or(c).clamp(0.0, 1.0);
                let blended = (l * 0.16 + c * 0.68 + rt * 0.16).clamp(0.0, 1.0);
                if blended < 0.015 { 0.0 } else { blended }
            } else {
                0.0
            };
            let cur = s.smooth_bars[i];
            let diff = target - cur;
            let next = if audio_live && diff.abs() < 0.008 && target > 0.0 {
                cur
            } else {
                let k = if target > cur { atk_k } else { dec_k };
                let v = (cur + diff * k).clamp(0.0, 1.0);
                if v < 0.004 { 0.0 } else { v }
            };
            s.smooth_bars[i] = next;

            if next >= s.peaks[i] {
                s.peaks[i] = next;
            } else {
                s.peaks[i] = (s.peaks[i] - peak_fall).max(next).max(0.0);
            }
        }

        mark_viz_fast(); // popup
        // Dedicated slower, silky-smooth envelope for the small side SPECTRUM box
        let side_atk = 1.0 - (-6.5 * dt).exp();
        let side_dec = 1.0 - (-3.2 * dt).exp();
        for i in 0..audio::BANDS {
            let target = if audio_live {
                let c = s.smooth_bars[i];
                let l1 = s.smooth_bars[i.saturating_sub(1)];
                let l2 = s.smooth_bars[i.saturating_sub(2)];
                let r1 = s.smooth_bars[(i + 1).min(audio::BANDS - 1)];
                let r2 = s.smooth_bars[(i + 2).min(audio::BANDS - 1)];
                let wave = (l2 * 0.10 + l1 * 0.20 + c * 0.40 + r1 * 0.20 + r2 * 0.10).clamp(0.0, 1.0);
                if wave < 0.018 { 0.0 } else { (wave.powf(0.92) * 0.86).clamp(0.0, 1.0) }
            } else {
                0.0
            };
            let cur = s.side_bars[i];
            let diff = target - cur;
            if audio_live && diff.abs() < 0.012 && target > 0.0 {
                continue;
            }
            let k = if target > cur { side_atk } else { side_dec };
            let next = (cur + diff * k).clamp(0.0, 1.0);
            s.side_bars[i] = if next < 0.004 { 0.0 } else { next };
        }

        if s.mode == ViewMode::Lyrics {
            if s.ambient_art_url != m.art {
                s.ambient_art_url = m.art.clone();
                s.ambient_bg = None;
            }
            if s.ambient_bg.is_none() && !m.art.is_empty() {
                if let Some(Some(art_img)) = st.art.get(&m.art) {
                    s.ambient_bg = build_ambient_bg(art_img);
                }
            }
        } else if s.mode == ViewMode::Player
            && (s.dial_img.is_none() || now.duration_since(s.dial_at).as_millis() >= 16)
        {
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
            dt,
            s.mode,
            s.panel,
            s.viz_mode,
            s.shuffle,
            s.loop_idx,
            s.quit_target.clone(),
            s.smooth_bars,
            s.side_bars,
            s.peaks,
            s.play_p,
            s.dial_img.clone(),
            s.ambient_bg.clone(),
            s.album_prog,
            disp_pos,
        )
    };

    if let Some((q, seq)) = pending_search {
        spawn_sonora_search(q, seq);
    }

    match view_mode {
        ViewMode::Lyrics => {
            draw_lyrics_mode(
                ui,
                st,
                b,
                dt,
                live_pos,
                prog,
                is_playing,
                audio_live,
                play_p,
                shuffle,
                loop_idx > 0,
                elapsed,
                ambient_bg.as_ref(),
                p,
            );
            return;
        }
        ViewMode::Search => {
            draw_search_mode(
                ui,
                st,
                b,
                live_pos,
                prog,
                is_playing,
                audio_live,
                play_p,
                elapsed,
                p,
            );
            return;
        }
        ViewMode::Player => {}
    }

    let live_blend = play_p.max(if audio_live { 1.0 } else { 0.0 });
    let f_sm = font::px(12);
    let f_title = font::px(23);

    // Split body into Left Media Player Pane + Vertical Divider + Right Zenith Side Panel (300px)
    let rail_w = 300;
    let left_w = (b.w - rail_w - 16).max(560);
    let left = R::new(b.x, b.y, left_w, b.h);
    let div_x = left.right() + 15;
    ui.cv.fill(R::new(div_x, b.y, 1, b.h), p.border);
    let rail = R::new(div_x + 1, b.y, b.right() - (div_x + 1), b.h);

    draw_right_rail(ui, rail, f_sm, yr, mo, dy, hr, mn, sec, sec_f, dial_img.as_ref(), p);

    // ── Header (Left Media Player Pane) ─────────────────────────────────────
    let mut y = left.y;
    diamond(ui, left.x + 8, y + 9, 6, p.border);
    diamond(ui, left.x + 8, y + 9, 4, p.card);
    ui.cv.text_in(ui.f, f_sm, R::new(left.x + 22, y, 220, 18), "MEDIA PLAYER", p.text);

    let esc_txt = if panel == 1 {
        "DEVICES · ESC"
    } else if panel == 2 {
        "APP MIXER · ESC"
    } else {
        "ESC"
    };
    let esc_w = ui.f.width(f_sm, esc_txt) + 6;
    ui.cv.text_right(ui.f, f_sm, R::new(left.x, y, left.w, 18), esc_txt, p.text_mut);

    // Mode toggle pills: [SEARCH] [LYRICS]
    let lyr_w = ui.f.width(f_sm, "LYRICS") + 28;
    let lyr_r = R::new(left.right() - esc_w - 8 - lyr_w, y - 2, lyr_w, 21);
    let lfg = flat_btn_frame(ui, lyr_r, false, false, Act::XiniLyrics, p);
    ui.cv.icon("music", lyr_r.x + 6, lyr_r.cy() - 5, 1, p.accent);
    ui.cv.text_in(ui.f, f_sm, R::new(lyr_r.x + 18, lyr_r.y, lyr_r.w - 20, lyr_r.h), "LYRICS", lfg);

    let srch_w = ui.f.width(f_sm, "SEARCH") + 28;
    let srch_r = R::new(lyr_r.x - 6 - srch_w, y - 2, srch_w, 21);
    let sfg = flat_btn_frame(ui, srch_r, false, false, Act::XiniSearch, p);
    ui.cv.icon("search", srch_r.x + 6, srch_r.cy() - 5, 1, p.accent);
    ui.cv.text_in(ui.f, f_sm, R::new(srch_r.x + 18, srch_r.y, srch_r.w - 20, srch_r.h), "SEARCH", sfg);

    ui.cv.fill(R::new(left.x, y + 23, left.w, 1), p.border);
    y += 30;

    // ── 1. Hero Card ────────────────────────────────────────────────────────
    let hero_h = if panel == 0 { 300 } else { 236 };
    let hero = R::new(left.x, y, left.w, hero_h);
    ui.cv.fill(hero, p.hero);
    let rail_c = p.accent.alpha(0.35 + 0.65 * play_p);
    ui.cv.fill(R::new(hero.x, hero.y, hero.w, if play_p > 0.5 { 2 } else { 1 }), rail_c);
    let side_c = p.border.alpha(0.45 + 0.55 * play_p);
    ui.cv.fill(R::new(hero.x, hero.y + 1, 1, hero.h - 1), side_c);
    ui.cv.fill(R::new(hero.right() - 1, hero.y + 1, 1, hero.h - 1), side_c);
    ui.cv.fill(R::new(hero.x, hero.bottom() - 1, hero.w, 1), side_c);

    let pad = 14;
    let inner = R::new(hero.x + pad, hero.y + pad, hero.w - pad * 2, hero.h - pad * 2);
    let prog_pct = (prog * 100.0).round() as u8;

    // 1A. Album box with perimeter progress loader & art-fetch loader
    let box_sz = if panel == 0 { 186 } else { 178 };
    let art_r = R::new(inner.x, inner.y + (inner.h - box_sz) / 2, box_sz, box_sz);
    draw_album_box(ui, st, art_r, prog, prog_pct, play_p, audio_live, elapsed, p);

    // 1C. Right spectrum column
    let spec_w = 176;
    let spec_h = inner.h.min(218);
    let spec_r = R::new(inner.right() - spec_w, inner.y + (inner.h - spec_h) / 2, spec_w, spec_h);
    let sink_name = a
        .sinks
        .iter()
        .find(|s| s.name == a.sink)
        .map(|s| audio::label(&st.set, s))
        .unwrap_or_else(|| "Default Output".into());
    draw_spectrum_col(ui, spec_r, &side_bars, live_blend, audio_live, &sink_name, a, p);

    let vsep_x = spec_r.x - 14;
    let vsep_h = inner.h.min(224);
    ui.cv.fill(R::new(vsep_x, inner.y + (inner.h - vsep_h) / 2, 1, vsep_h), p.border);

    // 1B. Middle metadata, transport & draggable timeline
    let mid_x = art_r.right() + 14;
    let mid_w = (vsep_x - 14 - mid_x).max(200);
    let mid_h = inner.h.min(186);
    let mid_r = R::new(mid_x, inner.y + (inner.h - mid_h) / 2, mid_w, mid_h);
    draw_mid_controls(ui, st, mid_r, f_sm, f_title, live_pos, prog, is_playing, play_p, shuffle, loop_idx > 0, p);

    y = hero.bottom() + 12;

    // ── 2. PipeWire Output Row ──────────────────────────────────────────────
    let out_h = 38;
    let mute_r = R::new(left.x, y, 38, out_h);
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
    let out_lbl = format!("PIPEWIRE OUTPUT  ·  {}", trunc(&sink_name, 40).to_ascii_uppercase());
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

    let vol_bar = R::new(sl_x, y + 18, sl_w, 20);
    draw_orb_slider(
        ui,
        vol_bar,
        if a.muted { 0.0 } else { (a.volume as f32).clamp(0.0, 1.0) },
        Act::VolSlider,
        p,
    );

    y += out_h + 12;

    // ── 3. Players & Drawer Toggle Row ──────────────────────────────────────
    let row_h = 28;
    draw_players_row(ui, st, R::new(left.x, y, left.w, row_h), f_sm, panel, quit_target.as_deref(), p);
    y += row_h + 12;

    // ── 4. Bottom Swappable Panel ───────────────────────────────────────────
    let bot = R::new(left.x, y, left.w, (left.bottom() - y).max(88));
    ui.cv.pxbox(bot, &BoxStyle::new(p.card, p.accent_rim));
    match panel {
        1 => draw_devices_panel(ui, st, bot.inset(8), f_sm, p),
        2 => draw_mixer_panel(ui, st, bot.inset(8), f_sm, p),
        _ => draw_viz_panel(ui, bot.inset(7), f_sm, viz_mode, &bars, &peaks, live_blend, audio_live, elapsed, p),
    }
}

// ── FULL-WIDTH SEARCH MUSIC MODE (Compact Scrollable Sonora List) ───────────

#[allow(clippy::too_many_arguments)]
fn draw_search_mode(
    ui: &mut Ui,
    st: &State,
    b: R,
    live_pos: f64,
    prog: f32,
    is_playing: bool,
    audio_live: bool,
    play_p: f32,
    elapsed: f32,
    p: Pal,
) {
    let m = &st.media;
    let f_sm = font::px(12);

    // Snapshot search state cleanly before drawing
    let (field, loading, results, status, sel, scroll_px, playing_idx, toast) = {
        let s = state().lock().unwrap();
        (
            s.search_field.clone(),
            s.search_loading,
            s.search_results.clone(),
            s.search_status.clone(),
            s.search_sel,
            s.search_scroll,
            s.search_playing_idx,
            s.search_toast.as_ref().map(|(t, _)| t.clone()),
        )
    };

    // ── Top Bar ─────────────────────────────────────────────────────────────
    let mut y = b.y;
    diamond(ui, b.x + 8, y + 9, 6, p.border);
    diamond(ui, b.x + 8, y + 9, 4, p.accent);
    ui.cv.text_in(ui.f, f_sm, R::new(b.x + 22, y, 300, 18), "SEARCH MUSIC  ·  SONORA", p.text);

    let esc_w = ui.f.width(f_sm, "ESC") + 6;
    ui.cv.text_right(ui.f, f_sm, R::new(b.x, y, b.w, 18), "ESC", p.text_mut);

    let lyr_w = ui.f.width(f_sm, "LYRICS") + 26;
    let lyr_r = R::new(b.right() - esc_w - 8 - lyr_w, y - 2, lyr_w, 21);
    let lfg = flat_btn_frame(ui, lyr_r, false, false, Act::XiniLyrics, p);
    ui.cv.text_center(ui.f, f_sm, lyr_r, "LYRICS", lfg);

    let back_w = ui.f.width(f_sm, "PLAYER") + 26;
    let back_r = R::new(lyr_r.x - 6 - back_w, y - 2, back_w, 21);
    let bfg = flat_btn_frame(ui, back_r, true, false, Act::XiniSearch, p);
    ui.cv.text_center(ui.f, f_sm, back_r, "PLAYER", bfg);

    ui.cv.fill(R::new(b.x, y + 23, b.w, 1), p.border);
    y += 30;

    let stage = R::new(b.x, y, b.w, (b.bottom() - y).max(200));

    // ── LEFT NOW-PLAYING COLUMN (330px) with Album Progress Loader ──────────
    let left_w = 330;
    let left = R::new(stage.x, stage.y, left_w, stage.h);
    ui.cv.fill(left, p.hero);
    ui.cv.outline(left, p.border.alpha(0.75), 1);

    let lcx = left.x + left.w / 2;
    let box_sz = 224;
    let block_h = box_sz + 16 + 24 + 20 + 22 + 28 + 38;
    let mut ly = left.y + ((left.h - block_h) / 2).max(12);
    let prog_pct = (prog * 100.0).round() as u8;

    let art_r = R::new(lcx - box_sz / 2, ly, box_sz, box_sz);
    draw_album_box(ui, st, art_r, prog, prog_pct, play_p, audio_live, elapsed, p);
    ly += box_sz + 16;

    let title = if m.title.is_empty() {
        "Nothing Playing".to_string()
    } else {
        trunc(&m.title, 26)
    };
    ui.cv.text_center(ui.f, font::px(19), R::new(left.x + 12, ly, left.w - 24, 24), &title, p.text);
    ly += 24;

    let artist = if m.artist.is_empty() {
        "SEARCH & CLICK TO PLAY IN SONORA".to_string()
    } else {
        trunc(&m.artist, 32)
    };
    ui.cv.text_center(ui.f, f_sm, R::new(left.x + 12, ly, left.w - 24, 18), &artist, p.accent);
    ly += 26;

    // Compact draggable progress bar + timestamps
    let bar_w = left.w - 36;
    let bx = lcx - bar_w / 2;
    let cur_t = yami_px::clock(live_pos);
    let tot_t = if m.length > 0.5 { yami_px::clock(m.length) } else { "--:--".into() };
    ui.cv.text_in(ui.f, f_sm, R::new(bx, ly, 44, 14), &cur_t, p.text_dim);
    ui.cv.text_right(ui.f, f_sm, R::new(bx, ly, bar_w, 14), &tot_t, p.text_mut);
    ly += 15;

    let tl_r = R::new(bx, ly, bar_w, 18);
    let hov = ui.hover(tl_r) || st.seek.is_some();
    let pad_x = 5;
    let usable = (tl_r.w - pad_x * 2).max(1);
    let cy = tl_r.cy();
    let head_x = tl_r.x + pad_x + (usable as f32 * prog).round() as i32;
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, usable, 2), if hov { p.text_dim } else { p.border });
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, (head_x - (tl_r.x + pad_x)).max(0), 2), p.accent);
    diamond(ui, head_x, cy + 1, if hov { 6 } else { 4 }, p.accent.alpha(0.35));
    diamond(ui, head_x, cy + 1, 3, C::hex(0xffffff));
    ui.zone(tl_r, Act::MediaSeek, Cur::Pointer);
    ly += 26;

    // Transport buttons
    let bh = 32;
    let grp_w = 34 + 8 + 94 + 8 + 34;
    let mut tx = lcx - grp_w / 2;
    flat_btn(ui, R::new(tx, ly, 34, bh), "", "prev", false, false, Act::MediaPrev, p);
    tx += 42;
    flat_btn_blend(
        ui,
        R::new(tx, ly, 94, bh),
        if is_playing { "Pause" } else { "Play" },
        if is_playing { "pause" } else { "play" },
        play_p,
        Act::MediaPlay,
        p,
    );
    tx += 102;
    flat_btn(ui, R::new(tx, ly, 34, bh), "", "next", false, false, Act::MediaNext, p);

    // ── RIGHT FULL-SPACE STAGE: Search Input + Compact Scrollable Track List ─
    let right_x = left.right() + 14;
    let right = R::new(right_x, stage.y, (stage.right() - right_x).max(320), stage.h);

    // Search Bar Row (height 34px)
    let go_w = 78;
    let clr_w = if field.text.is_empty() { 0 } else { 30 };
    let inp_w = right.w - go_w - 6 - if clr_w > 0 { clr_w + 6 } else { 0 };
    let inp_r = R::new(right.x, right.y, inp_w, 34);
    draw_monochrome_input(ui, inp_r, &field, "Type a song or artist to search in Sonora...", elapsed, p);

    let mut rx_btn = inp_r.right() + 6;
    if clr_w > 0 {
        let cr = R::new(rx_btn, right.y, clr_w, 34);
        let cfg = flat_btn_frame(ui, cr, false, false, Act::XiniSearchClear, p);
        glyph_cross(ui, cr, cfg);
        rx_btn += clr_w + 6;
    }
    let go_r = R::new(rx_btn, right.y, go_w, 34);
    let go_fg = flat_btn_frame(ui, go_r, !loading && !field.text.trim().is_empty(), false, Act::XiniSearchGo, p);
    ui.cv.text_center(ui.f, f_sm, go_r, if loading { "..." } else { "SEARCH" }, go_fg);

    // Animated slim loading progress bar directly under search input while querying Sonora
    let bar_y = inp_r.bottom() + 4;
    ui.cv.fill(R::new(right.x, bar_y, right.w, 2), p.border.alpha(0.45));
    if loading {
        let seg_w = (right.w as f32 * 0.28) as i32;
        let phase = (elapsed * 1.45) % 1.0;
        let sx = right.x + ((right.w + seg_w) as f32 * phase) as i32 - seg_w;
        let clip_bar = R::new(right.x, bar_y, right.w, 2);
        let lit = R::new(sx, bar_y, seg_w, 2).inter(&clip_bar);
        if lit.w > 0 {
            ui.cv.fill(lit, p.accent);
        }
    }

    // Compact Scrollable List Container
    let foot_h = 22;
    let list_y = bar_y + 8;
    let list_h = (right.bottom() - list_y - foot_h - 6).max(120);
    let list_r = R::new(right.x, list_y, right.w, list_h);
    ui.cv.pxbox(list_r, &BoxStyle::new(p.card, p.accent_rim));
    ui.zone(list_r, Act::XiniSearchScroll, Cur::Default);

    let inner_list = list_r.inset(6);
    let row_h = SEARCH_ROW_H as i32;
    let total_h = results.len() as i32 * row_h;
    let max_scroll = (total_h - inner_list.h).max(0) as f32;
    let scroll_y = scroll_px.clamp(0.0, max_scroll).round() as i32;

    ui.cv.push_clip(inner_list);
    if loading && results.is_empty() {
        ui.cv.text_center(ui.f, PX, inner_list, "Searching Sonora catalogue…", p.text_dim);
    } else if !status.is_empty() && results.is_empty() {
        ui.cv.text_center(ui.f, PX, inner_list, &status, p.text_dim);
    } else if results.is_empty() {
        let cy = inner_list.cy() - 16;
        ui.cv.text_center(
            ui.f,
            font::px(16),
            R::new(inner_list.x, cy, inner_list.w, 22),
            "Search tracks directly in Sonora",
            p.text_dim,
        );
        ui.cv.text_center(
            ui.f,
            f_sm,
            R::new(inner_list.x, cy + 24, inner_list.w, 18),
            "Type above · Enter to search · Scroll for more · Click to play",
            p.text_mut,
        );
    } else {
        let sb_space = if total_h > inner_list.h { 10 } else { 0 };
        let row_w = inner_list.w - sb_space;

        let f_row_title = font::px(15);
        for (i, tr) in results.iter().enumerate() {
            let ry = inner_list.y + i as i32 * row_h - scroll_y;
            if ry + row_h < inner_list.y || ry > inner_list.bottom() {
                continue;
            }
            let rr = R::new(inner_list.x, ry, row_w, row_h - 4);
            let is_sel = i == sel;
            let is_now = playing_idx == Some(i);
            let hov = ui.hover(rr);

            let bg = if is_now {
                p.accent.alpha(0.20)
            } else if hov {
                p.hov
            } else if is_sel {
                p.well
            } else {
                p.well.alpha(0.65)
            };
            let bc = if is_now || hov {
                p.accent
            } else if is_sel {
                p.accent_rim
            } else {
                p.border.alpha(0.65)
            };
            ui.cv.pxbox(rr, &BoxStyle::new(bg, bc));

            // Queue (+) button on right
            let q_btn = R::new(rr.right() - 32, rr.cy() - 13, 26, 26);
            let q_hov = ui.hover(q_btn);
            ui.cv.pxbox(
                q_btn,
                &BoxStyle::new(
                    if q_hov { p.accent.alpha(0.25) } else { p.card },
                    if q_hov { p.accent } else { p.border },
                ),
            );
            ui.cv.text_center(ui.f, PX, q_btn, "+", if q_hov { p.text } else { p.text_dim });

            // Play zone covers everything left of the `+` button
            let play_zone = R::new(rr.x, rr.y, q_btn.x - rr.x - 4, rr.h);
            ui.zone(play_zone, Act::XiniSearchPlay(i), Cur::Pointer);
            ui.zone(q_btn, Act::XiniSearchQueue(i), Cur::Pointer);

            // 46x46 Album Cover Thumbnail (lazy async fetch for visible rows)
            let thumb_sz = 46;
            let thumb_r = R::new(rr.x + 5, rr.cy() - thumb_sz / 2, thumb_sz, thumb_sz);
            let thumb_key = format!(
                "tr:{}\t{}\t{}\t{}",
                tr.play_ref.as_deref().unwrap_or(""),
                tr.title,
                tr.artist,
                tr.art_url.as_deref().unwrap_or("")
            );
            let thumb_img = ensure_search_thumb(
                thumb_key,
                tr.art_url.clone(),
                tr.title.clone(),
                tr.artist.clone(),
                tr.album.clone(),
                tr.kind.clone(),
            );
            match &thumb_img {
                Some(img) => {
                    ui.cv.image_scaled(img, thumb_r, 1.0);
                    ui.cv.outline(thumb_r, if is_now || hov { p.accent } else { p.border }, 1);
                }
                None => {
                    ui.cv.pxbox(thumb_r, &BoxStyle::new(p.card, p.border));
                    ui.cv.icon_in("music", thumb_r, 2, p.accent.alpha(0.70));
                }
            }
            if is_now || hov {
                ui.cv.fill(thumb_r, C::hex(0x050508).alpha(0.48));
                ui.cv.icon_in("play", thumb_r, 2, C::hex(0xffffff));
            }

            // Duration or type badge (ALBUM / PLAYLIST / ARTIST) on right (left of `+` button)
            let right_tag = if !tr.duration.is_empty() {
                tr.duration.clone()
            } else if !tr.kind.is_empty() && !tr.kind.contains("song") && !tr.kind.contains("track") {
                tr.kind.to_ascii_uppercase()
            } else {
                String::new()
            };
            let dur_w = if right_tag.is_empty() { 0 } else { ui.f.width(f_sm, &right_tag).max(44) + 4 };
            if dur_w > 0 {
                ui.cv.text_right(
                    ui.f,
                    f_sm,
                    R::new(q_btn.x - dur_w - 8, rr.y, dur_w, rr.h),
                    &right_tag,
                    p.text_mut,
                );
            }

            // Spacious two-line title + artist/album beside the 46x46 album cover
            let tx = thumb_r.right() + 12;
            let tw = (q_btn.x - dur_w - 14 - tx).max(90);
            let title_s = trunc(&tr.title, 42);
            ui.cv.text_in(
                ui.f,
                f_row_title,
                R::new(tx, rr.y + 8, tw, 20),
                &title_s,
                if is_now || hov { p.text } else { p.text.alpha(0.94) },
            );
            let sub = if !tr.artist.is_empty() && !tr.album.is_empty() {
                trunc(&format!("{}  ·  {}", tr.artist, tr.album), 54)
            } else if !tr.artist.is_empty() {
                trunc(&tr.artist, 54)
            } else if !tr.album.is_empty() {
                trunc(&tr.album, 54)
            } else {
                "Sonora".to_string()
            };
            ui.cv.text_in(
                ui.f,
                f_sm,
                R::new(tx, rr.y + 30, tw, 16),
                &sub,
                if is_now { p.accent } else { p.text_dim },
            );
        }

        // Right-side vertical scrollbar thumb when scrollable
        if total_h > inner_list.h {
            let track = R::new(inner_list.right() - 4, inner_list.y + 2, 4, inner_list.h - 4);
            ui.cv.fill(track, p.border.alpha(0.45));
            let thumb_h = ((inner_list.h as f32 / total_h as f32) * track.h as f32).round().max(24.0) as i32;
            let frac = if max_scroll > 0.0 { scroll_y as f32 / max_scroll } else { 0.0 };
            let thumb_y = track.y + ((track.h - thumb_h) as f32 * frac).round() as i32;
            ui.cv.fill(R::new(track.x, thumb_y, track.w, thumb_h), p.accent.alpha(0.85));
        }
    }
    ui.cv.pop_clip();

    // Footer status / scroll-for-more indicator
    let foot_r = R::new(right.x, list_r.bottom() + 6, right.w, foot_h);
    let left_foot = if let Some(msg) = toast {
        msg
    } else if !results.is_empty() {
        let vis_start = ((scroll_y / row_h) as usize + 1).min(results.len());
        let vis_end = (((scroll_y + inner_list.h) / row_h) as usize).clamp(vis_start, results.len());
        let more = results.len().saturating_sub(vis_end);
        if more > 0 {
            format!("Showing {vis_start}–{vis_end} of {}  ·  ↓ Scroll for {more} more", results.len())
        } else {
            format!("Showing {vis_start}–{vis_end} of {} tracks", results.len())
        }
    } else {
        "Plays directly via Sonora CLI".to_string()
    };
    ui.cv.text_in(ui.f, f_sm, R::new(foot_r.x, foot_r.y, foot_r.w - 190, foot_h), &left_foot, p.text_dim);
    ui.cv.text_right(
        ui.f,
        f_sm,
        foot_r,
        "CLICK PLAY · + QUEUE · ↑↓",
        p.text_mut,
    );
}

fn draw_monochrome_input(ui: &mut Ui, r: R, field: &Field, placeholder: &str, elapsed: f32, p: Pal) {
    let hov = ui.hover(r);
    ui.cv.pxbox(r, &BoxStyle::new(p.well, if hov { p.accent } else { p.accent_rim }));
    ui.cv.icon("search", r.x + 10, r.cy() - 7, 2, p.accent);

    let inner = R::new(r.x + 30, r.y, (r.w - 40).max(20), r.h);
    let face = PX;
    let before: String = field.text.chars().take(field.cur).collect();
    let bw = ui.f.width(face, &before);
    let shift = (bw - (inner.w - 10)).max(0);
    let blink = ((elapsed * 2.0) as i32) % 2 == 0;

    ui.cv.push_clip(inner);
    if field.text.is_empty() {
        let off = if blink { 10 } else { 0 };
        ui.cv.text_in(ui.f, face, R::new(inner.x + off, inner.y, (inner.w - off).max(0), inner.h), placeholder, p.text_mut);
    } else {
        let lh = ui.f.line(face);
        let ty = inner.y + (inner.h - lh) / 2;
        if field.all {
            let tw = ui.f.width(face, &field.text);
            ui.cv.fill(R::new(inner.x - shift - 1, ty - 1, tw + 2, lh + 2), p.accent.alpha(0.32));
        }
        ui.cv.text(ui.f, face, inner.x - shift, ty, &field.text, p.text);
    }
    if blink {
        let lh = ui.f.line(face).min(inner.h - 10);
        ui.cv.fill(R::new(inner.x - shift + bw, r.y + (r.h - lh) / 2, 2, lh), p.accent);
    }
    ui.cv.pop_clip();
    ui.zone(r, Act::XiniSearchField, Cur::Text);
}

// ── FULL-WIDTH LYRICS MODE (Album WITH Progress Loader + Glowing Synced Lyrics) ─

#[allow(clippy::too_many_arguments)]
fn draw_lyrics_mode(
    ui: &mut Ui,
    st: &State,
    b: R,
    dt: f32,
    live_pos: f64,
    prog: f32,
    is_playing: bool,
    audio_live: bool,
    play_p: f32,
    shuffle: bool,
    loop_on: bool,
    elapsed: f32,
    ambient_bg: Option<&Img>,
    p: Pal,
) {
    let m = &st.media;
    let a = &st.audio;
    let f_sm = font::px(12);

    let full_bg = R::new(b.x - 10, b.y - 6, b.w + 20, b.h + 12);
    if let Some(bg) = ambient_bg {
        ui.cv.image_scaled(bg, full_bg, if p.is_light { 0.16 } else { 0.42 });
    } else {
        ui.cv.fill(full_bg, p.side_bg);
    }

    // ── Top Bar ─────────────────────────────────────────────────────────────
    let mut y = b.y;
    diamond(ui, b.x + 8, y + 9, 6, p.border);
    diamond(ui, b.x + 8, y + 9, 4, p.accent);
    let hdr_lbl = if m.player.is_empty() {
        "LYRICS MODE".to_string()
    } else {
        format!("LYRICS MODE  ·  {}", m.player.to_ascii_uppercase())
    };
    ui.cv.text_in(ui.f, f_sm, R::new(b.x + 22, y, 320, 18), &hdr_lbl, p.text);

    let esc_w = ui.f.width(f_sm, "ESC") + 6;
    ui.cv.text_right(ui.f, f_sm, R::new(b.x, y, b.w, 18), "ESC", p.text_mut);

    let back_w = ui.f.width(f_sm, "PLAYER") + 26;
    let back_r = R::new(b.right() - esc_w - 8 - back_w, y - 2, back_w, 21);
    let bfg = flat_btn_frame(ui, back_r, true, false, Act::XiniLyrics, p);
    ui.cv.text_center(ui.f, f_sm, back_r, "PLAYER", bfg);

    let srch_w = ui.f.width(f_sm, "SEARCH") + 28;
    let srch_r = R::new(back_r.x - 6 - srch_w, y - 2, srch_w, 21);
    let sfg = flat_btn_frame(ui, srch_r, false, false, Act::XiniSearch, p);
    ui.cv.icon("search", srch_r.x + 6, srch_r.cy() - 5, 1, p.accent);
    ui.cv.text_in(ui.f, f_sm, R::new(srch_r.x + 18, srch_r.y, srch_r.w - 20, srch_r.h), "SEARCH", sfg);

    // Compact English translation toggle pill: [EN] / [EN · ES] / [EN …]
    let (tr_on, tr_loading, tr_lang) = {
        let s = state().lock().unwrap();
        (s.lyrics_translate, s.tr_loading, s.tr_lang.clone())
    };
    let tr_lbl = if !tr_on {
        "EN OFF".to_string()
    } else if tr_loading {
        "EN …".to_string()
    } else if !tr_lang.is_empty() && tr_lang != "en" {
        format!("{} → EN", tr_lang.to_ascii_uppercase())
    } else {
        "EN".to_string()
    };
    let tr_w = ui.f.width(f_sm, &tr_lbl) + 20;
    let tr_r = R::new(srch_r.x - 6 - tr_w, y - 2, tr_w, 21);
    let tfg = flat_btn_frame(ui, tr_r, tr_on, false, Act::XiniLyricsTranslate, p);
    ui.cv.text_center(ui.f, f_sm, tr_r, &tr_lbl, tfg);

    // Chibi dancer toggle pill inside Media Player Lyrics Mode
    let (p_dmode, p_dt) = {
        let mut s = state().lock().unwrap();
        if is_playing {
            s.p_dancer_t += dt;
        }
        (s.w_dancer_mode, s.p_dancer_t)
    };
    let ch_lbl = match p_dmode {
        0 => "CHIBI · WALK",
        1 => "CHIBI · SIDE",
        2 => "CHIBI · AUTO",
        3 => "CHIBI · MANGA",
        _ => "CHIBI · OFF",
    };
    let ch_on = p_dmode != 4;
    let ch_w = ui.f.width(f_sm, ch_lbl) + 20;
    let ch_r = R::new(tr_r.x - 6 - ch_w, y - 2, ch_w, 21);
    let ch_fg = flat_btn_frame(ui, ch_r, ch_on, false, Act::XiniLyricsDancer, p);
    ui.cv.text_center(ui.f, f_sm, ch_r, ch_lbl, ch_fg);

    ui.cv.fill(R::new(b.x, y + 23, b.w, 1), p.border.alpha(0.55));
    y += 30;

    let stage = R::new(b.x, y, b.w, (b.bottom() - y).max(200));

    // ── LEFT COLUMN (380px): Album Box WITH Progress Loader + Title + Bar + Controls ──
    let left_w = 380;
    let left = R::new(stage.x, stage.y, left_w, stage.h);
    let box_sz = 286; // 260x260 crisp cover + clockwise perimeter progress loader & spark!
    let block_h = box_sz + 16 + 26 + 20 + 24 + 28 + 34;
    let mut ly = left.y + ((left.h - block_h) / 2).max(4);
    let lcx = left.x + left.w / 2;
    let prog_pct = (prog * 100.0).round() as u8;

    let art_r = R::new(lcx - box_sz / 2, ly, box_sz, box_sz);
    draw_album_box(ui, st, art_r, prog, prog_pct, play_p, audio_live, elapsed, p);
    ly += box_sz + 16;

    let title = if m.title.is_empty() {
        "No Media Playing".to_string()
    } else {
        trunc(&m.title, 28)
    };
    ui.cv.text_center(ui.f, font::px(22), R::new(left.x + 12, ly, left.w - 24, 26), &title, p.text);
    ly += 26;

    let artist = if m.artist.is_empty() {
        "PLAY AUDIO IN ANY MPRIS APP".to_string()
    } else {
        trunc(&m.artist, 36)
    };
    ui.cv.text_center(ui.f, PX, R::new(left.x + 12, ly, left.w - 24, 18), &artist, p.text_dim);
    ly += 26;

    // Progress Bar with left elapsed / right total timestamps
    let bar_full_w = 312;
    let bx = lcx - bar_full_w / 2;
    let cur_t = yami_px::clock(live_pos);
    let tot_t = if m.length > 0.5 {
        yami_px::clock(m.length)
    } else {
        "--:--".into()
    };
    let time_w = 42;
    ui.cv.text_in(
        ui.f,
        f_sm,
        R::new(bx, ly + 2, time_w, 16),
        &cur_t,
        if st.seek.is_some() { p.accent } else { p.text_dim },
    );
    ui.cv.text_right(
        ui.f,
        f_sm,
        R::new(bx + bar_full_w - time_w, ly + 2, time_w, 16),
        &tot_t,
        p.text_mut,
    );

    let tl_r = R::new(bx + time_w + 6, ly, bar_full_w - (time_w + 6) * 2, 20);
    let hov = ui.hover(tl_r) || st.seek.is_some();
    let pad_x = 5;
    let usable = (tl_r.w - pad_x * 2).max(1);
    let cy = tl_r.cy();
    let head_x = tl_r.x + pad_x + (usable as f32 * prog).round() as i32;
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, usable, 3), if hov { p.text_dim } else { p.border });
    ui.cv.fill(R::new(tl_r.x + pad_x, cy, (head_x - (tl_r.x + pad_x)).max(0), 3), p.accent);
    diamond(ui, head_x, cy + 1, if hov { 7 } else { 5 }, p.accent.alpha(0.35));
    diamond(ui, head_x, cy + 1, if hov { 5 } else { 4 }, C::hex(0xffffff));
    ui.zone(tl_r, Act::MediaSeek, Cur::Pointer);
    ly += 28;

    // Transport Controls Row: [Lyrics]   [shuffle] [prev] [pause/play] [next] [repeat]   [mute]
    let btn_h = 30;
    let lyr_icon_r = R::new(bx, ly, 30, btn_h);
    flat_btn(ui, lyr_icon_r, "", "music", true, false, Act::XiniLyrics, p);

    let vol_icon_r = R::new(bx + bar_full_w - 30, ly, 30, btn_h);
    flat_btn(
        ui,
        vol_icon_r,
        "",
        if a.muted { "mute" } else { "speaker" },
        false,
        a.muted,
        Act::VolMute,
        p,
    );

    let grp_w = 30 + 6 + 30 + 6 + 38 + 6 + 30 + 6 + 30;
    let mut tx = lcx - grp_w / 2;
    let sh_r = R::new(tx, ly, 30, btn_h);
    let sh_fg = flat_btn_frame(ui, sh_r, shuffle, false, Act::XiniShuffle, p);
    glyph_shuffle(ui, sh_r, sh_fg);
    tx += 36;

    flat_btn(ui, R::new(tx, ly, 30, btn_h), "", "prev", false, false, Act::MediaPrev, p);
    tx += 36;

    flat_btn_blend(
        ui,
        R::new(tx, ly, 38, btn_h),
        "",
        if is_playing { "pause" } else { "play" },
        play_p,
        Act::MediaPlay,
        p,
    );
    tx += 44;

    flat_btn(ui, R::new(tx, ly, 30, btn_h), "", "next", false, false, Act::MediaNext, p);
    tx += 36;

    let lp_r = R::new(tx, ly, 30, btn_h);
    let lp_fg = flat_btn_frame(ui, lp_r, loop_on, false, Act::XiniLoop, p);
    glyph_repeat(ui, lp_r, lp_fg);

    // ── RIGHT STAGE (~670px): Synced Glowing Lyrics + Side Chibi Dancer ─────
    let lyr_x = left.right() + 26;
    let avail_w = (stage.right() - lyr_x - 10).max(240);
    let popup_has_chibi = p_dmode != 4 && dancer_has_frames() && avail_w >= 500;
    let lyr_w = if popup_has_chibi {
        let chibi_w = (avail_w * 44 / 100).clamp(270, 320);
        let chibi_r = R::new(stage.right() - chibi_w - 4, stage.y + 4, chibi_w, (stage.h - 8).max(200));
        if p_dmode == 3 {
            draw_popup_chibi_talk(ui, st, chibi_r, p_dt, p.accent);
        } else {
            draw_chibi_stage(ui, st, chibi_r, 0.96, p_dt, p.accent, false, true);
        }
        (avail_w - chibi_w - 12).max(260)
    } else {
        avail_w
    };
    let lyr_r = R::new(lyr_x, stage.y + 8, lyr_w, stage.h - 16);
    draw_lyrics_stage(ui, st, lyr_r, dt, live_pos, is_playing, p);
}

fn draw_lyrics_stage(
    ui: &mut Ui,
    st: &State,
    r: R,
    dt: f32,
    live_pos: f64,
    is_playing: bool,
    p: Pal,
) {
    let m = &st.media;
    let ly = &st.lyrics;
    let f_sm = font::px(12);

    if m.title.is_empty() {
        ui.cv.text_center(ui.f, font::px(20), r, "Play a track to see live lyrics", p.text_mut);
        return;
    }

    if !ly.done {
        ui.cv.text_center(ui.f, font::px(20), r, "Searching for synced lyrics…", p.text_dim);
        return;
    }

    if ly.lines.is_empty() {
        let mid_y = r.cy() - 20;
        ui.cv.text_in(ui.f, font::px(22), R::new(r.x, mid_y, r.w, 28), "No lyrics found for this track", p.text_dim);
        let hint = if !st.set.lyrics_net {
            "Enable 'Lyrics from network' in Settings → Agents to fetch online synced lyrics."
        } else {
            "No local .lrc file or online match was returned."
        };
        ui.cv.text_in(ui.f, PX, R::new(r.x, mid_y + 34, r.w, 22), hint, p.text_mut);
        return;
    }

    // Trigger batched English translation once per track when enabled
    ensure_lyrics_translation(&ly.key, &ly.lines);

    let f_act = font::px(28);
    let f_near = font::px(24);
    let f_tr_act = font::px(16);
    let f_tr_near = font::px(14);
    let lh_act = ui.f.line(f_act) + 7;
    let lh_near = ui.f.line(f_near) + 7;
    let lh_tr_act = ui.f.line(f_tr_act) + 4;
    let lh_tr_near = ui.f.line(f_tr_near) + 4;
    let gap_block = 18;
    let cur = ly.now(live_pos);

    let (scroll_y_prev, line_prog, tr_on, tr_lang, tr_lines) = {
        let mut s = state().lock().unwrap();
        if s.lyrics_track_key != ly.key {
            s.lyrics_track_key = ly.key.clone();
            s.lyrics_scroll_y = 0.0;
            s.lyrics_last_idx = None;
            s.lyrics_prog_smooth = 0.0;
        }
        if ly.synced {
            if cur != s.lyrics_last_idx || live_pos + 0.35 < s.lyrics_line_start {
                s.lyrics_last_idx = cur;
                s.lyrics_line_start = live_pos;
                s.lyrics_prog_smooth = 0.0;
                s.lyrics_line_dur = match ly.next_in(live_pos) {
                    Some(rem) if rem > 0.15 => rem.clamp(0.45, 14.0),
                    _ => {
                        let tail = if m.length > live_pos { m.length - live_pos } else { 4.0 };
                        tail.clamp(1.5, 8.0)
                    }
                };
            }
            let target_prog = if cur.is_some() {
                let raw = ((live_pos - s.lyrics_line_start) / s.lyrics_line_dur.max(0.3)).clamp(0.0, 1.0) as f32;
                (raw * 1.06).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let k = 1.0 - (-18.0 * dt).exp();
            if is_playing || st.seek.is_some() {
                s.lyrics_prog_smooth += (target_prog - s.lyrics_prog_smooth) * k;
            }
            let show_tr = s.lyrics_translate && s.tr_key == ly.key && !s.tr_lines.is_empty();
            (
                s.lyrics_scroll_y,
                s.lyrics_prog_smooth,
                show_tr,
                s.tr_lang.clone(),
                if show_tr { s.tr_lines.clone() } else { Vec::new() },
            )
        } else {
            let show_tr = s.lyrics_translate && s.tr_key == ly.key && !s.tr_lines.is_empty();
            (
                s.lyrics_scroll_y,
                1.0,
                show_tr,
                s.tr_lang.clone(),
                if show_tr { s.tr_lines.clone() } else { Vec::new() },
            )
        }
    };

    struct Block {
        idx: usize,
        at: f64,
        y: i32,
        h: i32,
        main_h: i32,
        lines: Vec<String>,
        tr_wrapped: Vec<String>,
        is_cur: bool,
    }

    let max_text_w = (r.w - 64).max(160);
    let mut blocks: Vec<Block> = Vec::with_capacity(ly.lines.len());
    let mut cursor_y = 0i32;
    let mut cur_center_y: Option<i32> = None;

    for (i, l) in ly.lines.iter().enumerate() {
        let is_cur = ly.synced && cur == Some(i);
        let face = if is_cur { f_act } else { f_near };
        let lh = if is_cur { lh_act } else { lh_near };
        let raw_txt = l.text.trim();
        let en_txt = if tr_on {
            tr_lines.get(i).map(|s| s.trim()).filter(|s| !s.is_empty())
        } else {
            None
        };
        // When EN translation is ON for a non-English line: English is the MAIN glowing line
        // and the original language sits softly below it.
        let (primary_txt, sub_txt): (&str, Option<&str>) = match en_txt {
            Some(en) if !raw_txt.is_empty() => (en, Some(raw_txt)),
            _ => {
                let d = if raw_txt.is_empty() {
                    if is_cur { "• • •" } else { "" }
                } else {
                    raw_txt
                };
                (d, None)
            }
        };
        let wrapped: Vec<String> = if primary_txt.is_empty() {
            vec![String::new()]
        } else {
            ui.f.wrap(face, primary_txt, max_text_w, 3)
        };
        let main_h = (wrapped.len() as i32 * lh).max(lh);
        let tr_wrapped: Vec<String> = match sub_txt {
            Some(sub) => ui.f.wrap(if is_cur { f_tr_act } else { f_tr_near }, sub, max_text_w, 2),
            None => Vec::new(),
        };
        let tr_h = if tr_wrapped.is_empty() {
            0
        } else {
            2 + tr_wrapped.len() as i32 * if is_cur { lh_tr_act } else { lh_tr_near }
        };
        let bh = main_h + tr_h;
        if is_cur {
            cur_center_y = Some(cursor_y + bh / 2);
        }
        blocks.push(Block {
            idx: i,
            at: l.at,
            y: cursor_y,
            h: bh,
            main_h,
            lines: wrapped,
            tr_wrapped,
            is_cur,
        });
        cursor_y += bh + gap_block;
    }
    let total_h = cursor_y.max(1);

    let focal_offset = (r.h as f32 * 0.44) as i32;
    let target_scroll = if ly.synced {
        match cur_center_y {
            Some(cy) => (cy - focal_offset) as f32,
            None => -40.0,
        }
    } else {
        let k = if m.length > 0.5 {
            (live_pos / m.length).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        (total_h - r.h).max(0) as f32 * k
    };

    let scroll_y = {
        let mut s = state().lock().unwrap();
        let k = 1.0 - (-8.5 * dt).exp();
        s.lyrics_scroll_y = scroll_y_prev + (target_scroll - scroll_y_prev) * k;
        if (target_scroll - s.lyrics_scroll_y).abs() < 0.35 {
            s.lyrics_scroll_y = target_scroll;
        }
        s.lyrics_scroll_y.round() as i32
    };

    let lyr_col = lyrics_color(st, p.accent);
    let base_ink = if p.is_light { C::hex(0x12151c) } else { C::hex(0xffffff) };
    let active_ink = if p.is_light { lyr_col } else { C::hex(0xffffff).lerp(lyr_col, 0.62) };
    let glow_col = lyr_col;
    let tr_ink = base_ink.lerp(lyr_col, 0.55);

    ui.cv.push_clip(r);

    for blk in &blocks {
        let draw_y = r.y + blk.y - scroll_y;
        if draw_y + blk.h < r.y - 40 || draw_y > r.bottom() + 40 {
            continue;
        }

        let mid_y = draw_y + blk.h / 2;
        let top_fade = ((mid_y - r.y) as f32 / 78.0).clamp(0.0, 1.0);
        let bot_fade = ((r.bottom() - mid_y) as f32 / 78.0).clamp(0.0, 1.0);
        let edge_fade = top_fade.min(bot_fade);

        // Click-to-seek zone + subtle hover highlight & timestamp readout for synced lines
        let row_r = R::new(r.x, draw_y - 4, r.w - 4, blk.h + 8);
        let can_seek = ly.synced && blk.at >= 0.0;
        let hov = can_seek && ui.hover(row_r);
        if can_seek {
            if hov {
                ui.cv.fill(row_r, lyr_col.alpha(0.10 * edge_fade));
                let ts = yami_px::clock(blk.at);
                ui.cv.text_right(
                    ui.f,
                    f_sm,
                    R::new(r.x, draw_y + 4, r.w - 10, 16),
                    &ts,
                    lyr_col.alpha(0.92 * edge_fade),
                );
            }
            ui.zone(row_r, Act::XiniLyricsSeek(blk.idx), Cur::Pointer);
        }

        if blk.is_cur {
            let widths: Vec<i32> = blk.lines.iter().map(|s| ui.f.width(f_act, s)).collect();
            let total_w: i32 = widths.iter().sum::<i32>().max(1);
            let mut lit_px = (total_w as f32 * line_prog).round() as i32;

            for (li, (line_str, lw)) in blk.lines.iter().zip(widths.iter()).enumerate() {
                if line_str.is_empty() {
                    continue;
                }
                let ly_pos = draw_y + li as i32 * lh_act;
                let lx_pos = r.x + 6;

                ui.cv.text(ui.f, f_act, lx_pos, ly_pos, line_str, base_ink.alpha(0.34 * edge_fade));

                let sung_w = lit_px.clamp(0, *lw + 8);
                lit_px = (lit_px - *lw).max(0);
                if sung_w > 0 {
                    let clip_r = R::new(lx_pos - 4, ly_pos - 4, sung_w + 6, lh_act + 8).inter(&r);
                    if clip_r.w > 0 && clip_r.h > 0 {
                        ui.cv.push_clip(clip_r);
                        let h2 = glow_col.alpha(0.12 * edge_fade);
                        ui.cv.text(ui.f, f_act, lx_pos - 2, ly_pos, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos + 2, ly_pos, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos - 2, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos + 2, line_str, h2);
                        let h1 = glow_col.alpha(0.30 * edge_fade);
                        ui.cv.text(ui.f, f_act, lx_pos - 1, ly_pos, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos + 1, ly_pos, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos - 1, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos + 1, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos, line_str, active_ink.alpha(0.98 * edge_fade));
                        ui.cv.pop_clip();
                    }
                }
            }
            // English translation softly glowing directly beneath active line
            for (ti, tr_str) in blk.tr_wrapped.iter().enumerate() {
                let ty_pos = draw_y + blk.main_h + 2 + ti as i32 * lh_tr_act;
                ui.cv.text(ui.f, f_tr_act, r.x + 8, ty_pos, tr_str, tr_ink.alpha(0.84 * edge_fade));
            }
        } else {
            let alpha_base = if hov {
                0.78
            } else if let Some(c) = cur {
                let dist = blk.idx.abs_diff(c);
                let is_past = blk.idx < c;
                match (dist, is_past) {
                    (1, false) => 0.46,
                    (1, true) => 0.28,
                    (2, false) => 0.26,
                    (2, true) => 0.17,
                    (3, _) => 0.12,
                    _ => 0.08,
                }
            } else {
                0.55
            };
            let a_fin = (alpha_base * edge_fade).clamp(0.0, 1.0);
            if a_fin > 0.02 {
                let soft_blur = !hov && cur.is_some_and(|c| blk.idx.abs_diff(c) >= 2);
                for (li, line_str) in blk.lines.iter().enumerate() {
                    if line_str.is_empty() {
                        continue;
                    }
                    let ly_pos = draw_y + li as i32 * lh_near;
                    let lx_pos = r.x + 6;
                    if soft_blur {
                        let bcol = base_ink.alpha(a_fin * 0.42);
                        ui.cv.text(ui.f, f_near, lx_pos - 1, ly_pos, line_str, bcol);
                        ui.cv.text(ui.f, f_near, lx_pos + 1, ly_pos, line_str, bcol);
                    }
                    ui.cv.text(ui.f, f_near, lx_pos, ly_pos, line_str, base_ink.alpha(a_fin));
                }
                for (ti, tr_str) in blk.tr_wrapped.iter().enumerate() {
                    let ty_pos = draw_y + blk.main_h + 2 + ti as i32 * lh_tr_near;
                    ui.cv.text(ui.f, f_tr_near, r.x + 8, ty_pos, tr_str, tr_ink.alpha(a_fin * 0.72));
                }
            }
        }
    }

    let foot_y = r.y + total_h - scroll_y + 4;
    if foot_y >= r.y && foot_y < r.bottom() - 16 {
        let foot = if ly.synced && tr_on && !tr_lang.is_empty() && tr_lang != "en" {
            format!("Synced lyrics · Click any line to seek · {} → EN", tr_lang.to_ascii_uppercase())
        } else if ly.synced {
            "Synced lyrics · Click any line to seek".to_string()
        } else {
            "Plain lyrics".to_string()
        };
        ui.cv.text_in(ui.f, f_sm, R::new(r.x + 6, foot_y, r.w - 12, 16), &foot, p.text_mut.alpha(0.70));
    }

    ui.cv.pop_clip();
}

// ── 900x300 LIVE GLOWING LYRICS DESKTOP WIDGET (Smooth Fade + Zero Idle CPU) ──

fn dancer_mode_path() -> std::path::PathBuf {
    crate::config::state_dir().join("dancer_mode")
}

fn load_dancer_mode() -> u8 {
    std::fs::read_to_string(dancer_mode_path())
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
        .filter(|m| *m <= 4)
        .unwrap_or(0)
}

fn save_dancer_mode(m: u8) {
    let _ = crate::config::write_atomic(&dancer_mode_path(), &format!("{m}\n"));
}

fn flip_img_x(src: &Img) -> Img {
    let w = src.w.max(0) as usize;
    let h = src.h.max(0) as usize;
    let mut px = vec![0u32; src.px.len()];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            px[row + (w - 1 - x)] = src.px[row + x];
        }
    }
    Img { w: src.w, h: src.h, px }
}

struct DancerStore {
    frames: Vec<std::sync::Arc<Img>>,
    frames_flip: Vec<std::sync::Arc<Img>>,
    delays: Vec<f32>,
    heart_frames: Vec<usize>,
    total_s: f32,
    mtime: Option<SystemTime>,
    checked: Instant,
}

fn dancer_store() -> &'static Mutex<DancerStore> {
    static ST: OnceLock<Mutex<DancerStore>> = OnceLock::new();
    ST.get_or_init(|| {
        let mut ds = DancerStore {
            frames: Vec::new(),
            frames_flip: Vec::new(),
            delays: Vec::new(),
            heart_frames: Vec::new(),
            total_s: 0.0,
            mtime: None,
            checked: Instant::now() - std::time::Duration::from_secs(10),
        };
        reload_dancer(&mut ds);
        Mutex::new(ds)
    })
}

fn reload_dancer(ds: &mut DancerStore) {
    ds.checked = Instant::now();
    let dir = crate::config::config_dir().join("yami/dancer");
    let meta_p = dir.join("meta.json");
    let mt = std::fs::metadata(&meta_p).and_then(|m| m.modified()).ok();
    if mt == ds.mtime && !ds.frames.is_empty() {
        return;
    }
    ds.mtime = mt;
    ds.frames.clear();
    ds.frames_flip.clear();
    ds.delays.clear();
    ds.heart_frames.clear();
    ds.total_s = 0.0;
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut pngs: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .collect();
    pngs.sort();
    let meta_val = std::fs::read_to_string(&meta_p)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let meta_delays: Vec<f32> = meta_val
        .as_ref()
        .and_then(|v| {
            v["delays_ms"].as_array().map(|a| {
                a.iter()
                    .map(|x| (x.as_f64().unwrap_or(170.0) as f32 / 1000.0).clamp(0.03, 1.0))
                    .collect()
            })
        })
        .unwrap_or_default();
    ds.heart_frames = meta_val
        .as_ref()
        .and_then(|v| {
            v["heart_frames"].as_array().map(|a| {
                a.iter()
                    .filter_map(|x| x.as_u64().map(|u| u as usize))
                    .collect()
            })
        })
        .unwrap_or_else(|| vec![5, 6, 7, 8, 9]);
    for (i, p) in pngs.into_iter().take(64).enumerate() {
        let Some(bytes) = yami_px::paths::read_capped(&p, crate::icons::MAX_FILE) else { continue };
        let Some(dec) = crate::icons::decode(&bytes, crate::icons::MAX_DECODE) else { continue };
        let img = crate::icons::from_rgba(&dec.to_rgba8());
        let flipped = flip_img_x(&img);
        ds.frames.push(std::sync::Arc::new(img));
        ds.frames_flip.push(std::sync::Arc::new(flipped));
        let d = meta_delays.get(i).copied().unwrap_or(0.17);
        ds.delays.push(d);
        ds.total_s += d;
    }
}

fn dancer_has_frames() -> bool {
    let mut ds = dancer_store().lock().unwrap();
    if ds.checked.elapsed().as_secs() >= 2 {
        reload_dancer(&mut ds);
    }
    !ds.frames.is_empty()
}

fn dancer_frame_at(t: f32, flip_x: bool) -> Option<(std::sync::Arc<Img>, bool)> {
    let mut ds = dancer_store().lock().unwrap();
    if ds.checked.elapsed().as_secs() >= 2 {
        reload_dancer(&mut ds);
    }
    if ds.frames.is_empty() {
        return None;
    }
    let total = ds.total_s.max(0.05);
    let mut rem = t.rem_euclid(total);
    let list = if flip_x { &ds.frames_flip } else { &ds.frames };
    for (i, &d) in ds.delays.iter().enumerate() {
        if rem <= d || i + 1 == list.len() {
            let is_heart = ds.heart_frames.contains(&i);
            return list.get(i).cloned().map(|im| (im, is_heart));
        }
        rem -= d;
    }
    list.first().cloned().map(|im| (im, false))
}

fn draw_pixel_heart(ui: &mut Ui, cx: i32, cy: i32, px: i32, col: C) {
    const ROWS: [u8; 5] = [
        0b01010,
        0b11111,
        0b11111,
        0b01110,
        0b00100,
    ];
    let ox = cx - (5 * px) / 2;
    let oy = cy - (5 * px) / 2;
    for (ry, &mask) in ROWS.iter().enumerate() {
        for rx in 0..5 {
            if (mask & (1 << (4 - rx))) != 0 {
                ui.cv.fill(
                    R::new(ox + rx as i32 * px, oy + ry as i32 * px, px, px),
                    col,
                );
            }
        }
    }
}

/// Draw the chibi dancer with 360° rotation, bass bounce, and floating cute pastel hearts.
/// When `walk` is true, she dances & rotates while strolling left->right->left across `slot`.
#[allow(clippy::too_many_arguments)]
fn draw_chibi_stage(
    ui: &mut Ui,
    st: &State,
    slot: R,
    alpha: f32,
    dancer_t: f32,
    accent: C,
    walk: bool,
    flip_override: bool,
) {
    let bass = if st.media.playing() && !st.viz.is_empty() {
        let n = st.viz.len().min(4);
        st.viz[..n].iter().copied().sum::<f32>() / n as f32
    } else {
        0.0
    };

    // Ping-pong walk cycle: 14s left->right, 14s right->left (with smooth ease at edges)
    let cycle_s = 28.0f32;
    let phase = (dancer_t.rem_euclid(cycle_s)) / cycle_s;
    let going_left = if walk { phase >= 0.5 } else { flip_override };
    let leg = if phase < 0.5 { phase * 2.0 } else { (1.0 - phase) * 2.0 };
    let u = leg * leg * (3.0 - 2.0 * leg);

    let Some((img, is_heart)) = dancer_frame_at(dancer_t, going_left) else { return };
    if img.w <= 0 || img.h <= 0 {
        return;
    }

    let max_h = (slot.h - 22).max(64) as f32;
    let max_w = if walk {
        max_h.min((slot.w / 3).max(80) as f32)
    } else {
        (slot.w - 10).max(64) as f32
    };
    let k = (max_w / img.w as f32).min(max_h / img.h as f32);
    let dw = (img.w as f32 * k).round().max(1.0) as i32;
    let dh = (img.h as f32 * k).round().max(1.0) as i32;

    let step_bob = if st.media.playing() {
        ((dancer_t * if walk { 6.2 } else { 5.4 }).sin().abs() * if walk { 4.5 } else { 3.5 }).round() as i32
    } else {
        0
    };
    let bounce = (bass * 5.0).round() as i32 + step_bob;

    let dx = if walk {
        let pad_x = 14;
        let travel = (slot.w - dw - pad_x * 2).max(0);
        slot.x + pad_x + (travel as f32 * u).round() as i32
    } else {
        slot.x + (slot.w - dw) / 2
    };
    let base_y = slot.y + (slot.h - dh) / 2;
    let dy = base_y - bounce;

    // Grounded soft shadow pill beneath her feet
    let sh_w = (dw * 56 / 100).max(28);
    let sh_x = dx + (dw - sh_w) / 2;
    let sh_y = base_y + dh - 5;
    ui.cv.fill(
        R::new(sh_x, sh_y, sh_w, 4),
        accent.alpha(0.20 * alpha),
    );
    ui.cv.image_scaled(&img, R::new(dx, dy, dw, dh), alpha);

    // Cute floating Sakura Pink pixel hearts & cream sparkles during heart poses
    if is_heart && st.media.playing() {
        let pink = if st.set.lyrics_accent { accent } else { C::hex(DEFAULT_CHIBI_PINK) };
        let cream = C::hex(0xFFF2EE);
        for h_idx in 0..3 {
            let p = ((dancer_t * 1.35 + h_idx as f32 * 0.33).fract()).clamp(0.0, 1.0);
            let fade = (1.0 - (p - 0.5).abs() * 2.0).clamp(0.0, 1.0);
            let side = match h_idx {
                0 => -1.0f32,
                1 => 1.0f32,
                _ => 0.15f32,
            };
            let hx = dx + dw / 2 + (side * (dw as f32 * 0.34) + (dancer_t * 4.0 + h_idx as f32 * 2.1).sin() * 6.0).round() as i32;
            let hy = dy + (dh as f32 * 0.24).round() as i32 - (p * 30.0).round() as i32;
            draw_pixel_heart(ui, hx, hy, if h_idx == 2 { 2 } else { 3 }, pink.alpha(0.92 * fade * alpha));
            ui.cv.fill(R::new(hx + 6, hy - 4, 2, 2), cream.alpha(0.85 * fade * alpha));
        }
    }
}

pub fn desktop_lyrics_dirty(st: &State) -> bool {
    let (mode, vis) = {
        let s = state().lock().unwrap();
        (s.w_dancer_mode, s.w_vis)
    };
    let has_dancer = mode != 4 && dancer_has_frames();
    let want = st.media.playing()
        && !st.media.title.is_empty()
        && (has_dancer || !st.lyrics.done || !st.lyrics.lines.is_empty());
    (want && vis < 0.996) || (!want && vis > 0.004)
}

pub fn draw_desktop_lyrics(ui: &mut Ui, st: &State, outer_r: R, accent: C, framed: bool, show_label: bool) {
    let m = &st.media;
    let ly = &st.lyrics;
    let is_playing = m.playing();
    let mode_now = state().lock().unwrap().w_dancer_mode;
    let has_dancer = mode_now != 4 && dancer_has_frames();
    let no_lyrics = ly.done && ly.lines.is_empty();
    let want_show = is_playing && !m.title.is_empty() && (has_dancer || !no_lyrics);

    let (dt, vis, vis_moving, dancer_mode, dancer_t) = {
        let mut s = state().lock().unwrap();
        let now = Instant::now();
        let raw_dt = now.duration_since(s.w_last_frame).as_secs_f32();
        s.w_last_frame = now;
        let dt = if s.w_vis <= 0.002 && want_show {
            0.016
        } else {
            raw_dt.clamp(0.001, 0.05)
        };
        if is_playing {
            s.w_dancer_t += dt;
        }
        let target = if want_show { 1.0 } else { 0.0 };
        let rate = if want_show { 9.5 } else { 7.5 };
        let vk = 1.0 - (-rate * dt).exp();
        s.w_vis += (target - s.w_vis) * vk;
        let moving = (target - s.w_vis).abs() >= 0.004;
        if !moving {
            s.w_vis = target;
        }
        (dt, s.w_vis, moving, s.w_dancer_mode, s.w_dancer_t)
    };

    if vis <= 0.002 && !want_show {
        return;
    }
    if vis_moving {
        ui.anim = true;
    }

    if framed {
        ui.cv.pxbox(
            outer_r,
            &BoxStyle::new(ui.t.surface.alpha(0.76 * vis), ui.t.border.alpha(0.78 * vis)),
        );
    }
    let r = outer_r.inset(if framed { 16 } else { 8 });

    let live_pos = st
        .seek
        .map(|f| f as f64 * m.length)
        .unwrap_or_else(|| m.now_pos());

    let f_sm = font::px(12);
    let compact = r.h < 250;
    let f_act = font::px(if compact { 26 } else { 32 });
    let f_near = font::px(if compact { 19 } else { 22 });
    let f_sub_act = font::px(if compact { 14 } else { 16 });
    let f_sub_near = font::px(if compact { 12 } else { 14 });
    let lh_act = ui.f.line(f_act) + 6;
    let lh_near = ui.f.line(f_near) + 6;
    let lh_sub_act = ui.f.line(f_sub_act) + 4;
    let lh_sub_near = ui.f.line(f_sub_near) + 4;
    let gap_block = if compact { 12 } else { 16 };

    let lyr_col = lyrics_color(st, accent);
    let base_ink = if ui.t.light { C::hex(0x111318) } else { C::hex(0xffffff) };
    let active_ink = if ui.t.light { lyr_col } else { C::hex(0xffffff).lerp(lyr_col, 0.62) };
    let glow_col = lyr_col;
    let sub_ink = base_ink.lerp(lyr_col, 0.55);
    let hov_widget = vis > 0.25 && ui.hover(r);

    let mut stage = r;
    if show_label || hov_widget {
        let (tr_on, tr_loading, tr_lang) = {
            let s = state().lock().unwrap();
            (s.lyrics_translate, s.tr_loading, s.tr_lang.clone())
        };
        let p_tmp = palette(ui);

        let tr_lbl = if !tr_on {
            "EN OFF".to_string()
        } else if tr_loading {
            "EN …".to_string()
        } else if !tr_lang.is_empty() && tr_lang != "en" {
            format!("{} → EN", tr_lang.to_ascii_uppercase())
        } else {
            "EN".to_string()
        };
        let tr_w = ui.f.width(f_sm, &tr_lbl) + 18;
        let tr_r = R::new(r.right() - tr_w, r.y, tr_w, 20);
        let tr_hov = vis > 0.25 && ui.hover(tr_r);
        let bg = if tr_on {
            p_tmp.inv_bg.alpha(vis)
        } else if tr_hov {
            p_tmp.hov.alpha(vis)
        } else {
            p_tmp.card.alpha(0.68 * vis)
        };
        let bc = if tr_on {
            p_tmp.inv_bg.alpha(vis)
        } else if tr_hov {
            p_tmp.accent.alpha(vis)
        } else {
            p_tmp.accent_rim.alpha(vis)
        };
        let tfg = if tr_on { p_tmp.inv_fg.alpha(vis) } else { p_tmp.text.alpha(vis) };
        ui.cv.pxbox(tr_r, &BoxStyle::new(bg, bc));
        ui.cv.text_center(ui.f, f_sm, tr_r, &tr_lbl, tfg);
        if vis > 0.25 {
            ui.zone(tr_r, Act::XiniLyricsTranslate, Cur::Pointer);
        }

        // Chibi mode pill: WALK -> SIDE -> AUTO -> OFF
        let ch_lbl = match dancer_mode {
            0 => "CHIBI · WALK",
            1 => "CHIBI · SIDE",
            2 => "CHIBI · AUTO",
            3 => "CHIBI · MANGA",
            _ => "CHIBI · OFF",
        };
        let ch_on = dancer_mode != 4;
        let ch_w = ui.f.width(f_sm, ch_lbl) + 18;
        let ch_r = R::new(tr_r.x - 6 - ch_w, r.y, ch_w, 20);
        let ch_hov = vis > 0.25 && ui.hover(ch_r);
        let cbg = if ch_on {
            p_tmp.inv_bg.alpha(vis)
        } else if ch_hov {
            p_tmp.hov.alpha(vis)
        } else {
            p_tmp.card.alpha(0.68 * vis)
        };
        let cbc = if ch_on {
            p_tmp.inv_bg.alpha(vis)
        } else if ch_hov {
            p_tmp.accent.alpha(vis)
        } else {
            p_tmp.accent_rim.alpha(vis)
        };
        let cfg = if ch_on { p_tmp.inv_fg.alpha(vis) } else { p_tmp.text.alpha(vis) };
        ui.cv.pxbox(ch_r, &BoxStyle::new(cbg, cbc));
        ui.cv.text_center(ui.f, f_sm, ch_r, ch_lbl, cfg);
        if vis > 0.25 {
            ui.zone(ch_r, Act::XiniLyricsDancer, Cur::Pointer);
        }

        if !m.title.is_empty() {
            let hdr = if m.artist.is_empty() {
                trunc(&m.title, 44)
            } else {
                trunc(&format!("{}  ·  {}", m.title, m.artist), 52)
            };
            ui.cv.text_in(
                ui.f,
                f_sm,
                R::new(r.x + 2, r.y + 2, (ch_r.x - r.x - 10).max(60), 18),
                &hdr,
                base_ink.alpha((if framed { 0.58 } else { 0.70 }) * vis),
            );
        }
        stage = R::new(r.x, r.y + 26, r.w, (r.h - 26).max(80));
    }

    if dancer_mode == 3 && has_dancer {
        if is_playing || vis_moving {
            ui.anim = true;
        }
        draw_launcher_chibi(ui, st, stage, None);
        return;
    }

    // No lyrics for the current track:
    // - Mode 1 (CHIBI · SIDE): dances on BOTH sides (left & right) framing the track title
    // - Mode 0 / 2 (CHIBI · WALK / AUTO): dances, rotates 360° & walks across the full 900x300 box
    if no_lyrics {
        if has_dancer {
            if is_playing || vis_moving {
                ui.anim = true;
            }
            let title_s = if m.artist.is_empty() {
                trunc(&m.title, 44)
            } else {
                trunc(&format!("{}  ·  {}", m.title, m.artist), 50)
            };
            if dancer_mode == 1 && stage.w >= 540 {
                let dw = (stage.h - 8).clamp(148, 192);
                let left_slot = R::new(stage.x, stage.y, dw, stage.h);
                let right_slot = R::new(stage.right() - dw, stage.y, dw, stage.h);
                draw_chibi_stage(ui, st, left_slot, vis, dancer_t, accent, false, false);
                draw_chibi_stage(ui, st, right_slot, vis, dancer_t + 1.20, accent, false, true);
                let mid = R::new(left_slot.right() + 8, stage.y, (stage.w - dw * 2 - 16).max(160), stage.h);
                ui.cv.text_center(ui.f, font::px(16), mid, &title_s, base_ink.alpha(0.86 * vis));
            } else {
                let cap_h = 30;
                let dance_r = R::new(stage.x, stage.y, stage.w, (stage.h - cap_h).max(100));
                draw_chibi_stage(ui, st, dance_r, vis, dancer_t, accent, true, false);
                ui.cv.text_center(
                    ui.f,
                    font::px(15),
                    R::new(stage.x + 12, dance_r.bottom() + 2, stage.w - 24, 24),
                    &title_s,
                    base_ink.alpha(0.82 * vis),
                );
            }
        }
        return;
    }

    // With lyrics:
    // - Mode 0 (CHIBI · WALK): dances, rotates 360° & walks across the full 900x300 box behind lyrics
    // - Mode 1 (CHIBI · SIDE): dances on BOTH sides (left & right) framing centered synced lyrics
    // - Mode 2 (CHIBI · AUTO): lyrics only when lyrics exist
    if has_dancer && dancer_mode == 0 {
        draw_chibi_stage(ui, st, stage, vis * 0.85, dancer_t, accent, true, false);
        if is_playing {
            ui.anim = true;
        }
    } else if has_dancer && dancer_mode == 1 && stage.w >= 540 {
        let dw = (stage.h - 10).clamp(146, 188);
        let left_slot = R::new(stage.x, stage.y, dw, stage.h);
        let right_slot = R::new(stage.right() - dw, stage.y, dw, stage.h);
        draw_chibi_stage(ui, st, left_slot, vis, dancer_t, accent, false, false);
        draw_chibi_stage(ui, st, right_slot, vis, dancer_t + 1.20, accent, false, true);
        stage = R::new(left_slot.right() + 8, stage.y, (stage.w - dw * 2 - 16).max(200), stage.h);
        if is_playing {
            ui.anim = true;
        }
    } else if has_dancer && dancer_mode == 1 && stage.w >= 420 {
        let dw = (stage.h - 10).clamp(136, 180);
        let left_slot = R::new(stage.x, stage.y, dw, stage.h);
        draw_chibi_stage(ui, st, left_slot, vis, dancer_t, accent, false, false);
        stage = R::new(left_slot.right() + 8, stage.y, (stage.w - dw - 8).max(200), stage.h);
        if is_playing {
            ui.anim = true;
        }
    }

    if !ly.done {
        if want_show {
            ui.anim = true;
            ui.cv.text_center(ui.f, font::px(18), stage, "Loading synced lyrics…", base_ink.alpha(0.55 * vis));
        }
        return;
    }

    if want_show {
        ensure_lyrics_translation(&ly.key, &ly.lines);
    }
    let cur = ly.now(live_pos);

    let (scroll_prev, line_prog, tr_on, tr_loading, tr_lines) = {
        let mut s = state().lock().unwrap();

        if s.w_track_key != ly.key {
            s.w_track_key = ly.key.clone();
            s.w_scroll_y = 0.0;
            s.w_last_idx = None;
            s.w_prog_smooth = 0.0;
        }
        if ly.synced {
            if cur != s.w_last_idx || live_pos + 0.35 < s.w_line_start {
                s.w_last_idx = cur;
                s.w_line_start = live_pos;
                s.w_prog_smooth = 0.0;
                s.w_line_dur = match ly.next_in(live_pos) {
                    Some(rem) if rem > 0.15 => rem.clamp(0.45, 14.0),
                    _ => {
                        let tail = if m.length > live_pos { m.length - live_pos } else { 4.0 };
                        tail.clamp(1.5, 8.0)
                    }
                };
            }
            let target_prog = if cur.is_some() {
                let raw = ((live_pos - s.w_line_start) / s.w_line_dur.max(0.3)).clamp(0.0, 1.0) as f32;
                (raw * 1.06).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let k = 1.0 - (-18.0 * dt).exp();
            if is_playing || st.seek.is_some() {
                s.w_prog_smooth += (target_prog - s.w_prog_smooth) * k;
            }
        } else {
            s.w_prog_smooth = 1.0;
        }
        let show_tr = s.lyrics_translate && s.tr_key == ly.key && !s.tr_lines.is_empty();
        (
            s.w_scroll_y,
            s.w_prog_smooth,
            show_tr,
            s.tr_loading,
            if show_tr { s.tr_lines.clone() } else { Vec::new() },
        )
    };

    struct WBlock {
        idx: usize,
        at: f64,
        y: i32,
        h: i32,
        main_h: i32,
        lines: Vec<String>,
        widths: Vec<i32>,
        sub_lines: Vec<String>,
        sub_widths: Vec<i32>,
        is_cur: bool,
    }
    #[derive(PartialEq, Eq)]
    struct WLyrKey {
        track_key: String,
        cur: Option<usize>,
        stage_w: i32,
        compact: bool,
        tr_on: bool,
        tr_len: usize,
        lines_len: usize,
    }
    struct WLyrCache {
        key: Option<WLyrKey>,
        blocks: Vec<WBlock>,
        total_h: i32,
        cur_center_y: Option<i32>,
    }
    static W_LYR_CACHE: OnceLock<Mutex<WLyrCache>> = OnceLock::new();
    let cache_mtx = W_LYR_CACHE.get_or_init(|| {
        Mutex::new(WLyrCache {
            key: None,
            blocks: Vec::new(),
            total_h: 1,
            cur_center_y: None,
        })
    });

    let layout_key = WLyrKey {
        track_key: ly.key.clone(),
        cur: if ly.synced { cur } else { None },
        stage_w: stage.w,
        compact,
        tr_on,
        tr_len: tr_lines.len(),
        lines_len: ly.lines.len(),
    };

    let mut cache = cache_mtx.lock().unwrap();
    if cache.key.as_ref() != Some(&layout_key) {
        let max_text_w = (stage.w - 32).max(200);
        let mut blocks: Vec<WBlock> = Vec::with_capacity(ly.lines.len());
        let mut cursor_y = 0i32;
        let mut cur_center_y: Option<i32> = None;

        for (i, l) in ly.lines.iter().enumerate() {
            let is_cur = ly.synced && cur == Some(i);
            let face = if is_cur { f_act } else { f_near };
            let lh = if is_cur { lh_act } else { lh_near };
            let sub_face = if is_cur { f_sub_act } else { f_sub_near };
            let raw_txt = l.text.trim();
            let en_txt = if tr_on {
                tr_lines.get(i).map(|s| s.trim()).filter(|s| !s.is_empty())
            } else {
                None
            };
            let (primary_txt, sub_txt): (&str, Option<&str>) = match en_txt {
                Some(en) if !raw_txt.is_empty() => (en, Some(raw_txt)),
                _ => {
                    let d = if raw_txt.is_empty() {
                        if is_cur { "• • •" } else { "" }
                    } else {
                        raw_txt
                    };
                    (d, None)
                }
            };
            let wrapped: Vec<String> = if primary_txt.is_empty() {
                vec![String::new()]
            } else {
                ui.f.wrap(face, primary_txt, max_text_w, 2)
            };
            let widths: Vec<i32> = wrapped.iter().map(|s| ui.f.width(face, s)).collect();
            let main_h = (wrapped.len() as i32 * lh).max(lh);
            let sub_lines: Vec<String> = match sub_txt {
                Some(sub) => ui.f.wrap(sub_face, sub, max_text_w, 2),
                None => Vec::new(),
            };
            let sub_widths: Vec<i32> = sub_lines.iter().map(|s| ui.f.width(sub_face, s)).collect();
            let sub_h = if sub_lines.is_empty() {
                0
            } else {
                2 + sub_lines.len() as i32 * if is_cur { lh_sub_act } else { lh_sub_near }
            };
            let bh = main_h + sub_h;
            if is_cur {
                cur_center_y = Some(cursor_y + bh / 2);
            }
            blocks.push(WBlock {
                idx: i,
                at: l.at,
                y: cursor_y,
                h: bh,
                main_h,
                lines: wrapped,
                widths,
                sub_lines,
                sub_widths,
                is_cur,
            });
            cursor_y += bh + gap_block;
        }
        cache.total_h = cursor_y.max(1);
        cache.cur_center_y = cur_center_y;
        cache.blocks = blocks;
        cache.key = Some(layout_key);
    }

    let total_h = cache.total_h;
    let cur_center_y = cache.cur_center_y;

    let focal_offset = stage.h / 2;
    let target_scroll = if ly.synced {
        match cur_center_y {
            Some(cy) => (cy - focal_offset) as f32,
            None => -(stage.h as f32 * 0.15),
        }
    } else {
        let k = if m.length > 0.5 {
            (live_pos / m.length).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        (total_h - stage.h).max(0) as f32 * k
    };

    let (scroll_y, scroll_moving) = {
        let mut s = state().lock().unwrap();
        let k = 1.0 - (-9.0 * dt).exp();
        s.w_scroll_y = scroll_prev + (target_scroll - scroll_prev) * k;
        let moving = (target_scroll - s.w_scroll_y).abs() >= 0.4;
        if !moving {
            s.w_scroll_y = target_scroll;
        }
        (s.w_scroll_y.round() as i32, moving)
    };

    if is_playing || vis_moving || scroll_moving || (want_show && tr_loading) {
        ui.anim = true;
    }

    ui.cv.push_clip(stage);
    for blk in &cache.blocks {
        let draw_y = stage.y + blk.y - scroll_y;
        if draw_y + blk.h < stage.y - 24 || draw_y > stage.bottom() + 24 {
            continue;
        }
        let mid_y = draw_y + blk.h / 2;
        let top_fade = ((mid_y - stage.y) as f32 / 56.0).clamp(0.0, 1.0);
        let bot_fade = ((stage.bottom() - mid_y) as f32 / 56.0).clamp(0.0, 1.0);
        let edge_fade = top_fade.min(bot_fade) * vis;

        let row_r = R::new(stage.x + 8, draw_y - 3, stage.w - 16, blk.h + 6);
        let can_seek = vis > 0.25 && ly.synced && blk.at >= 0.0;
        let hov = can_seek && ui.hover(row_r);
        if can_seek {
            if hov {
                ui.cv.fill(row_r, lyr_col.alpha(0.10 * edge_fade));
            }
            ui.zone(row_r, Act::XiniLyricsSeek(blk.idx), Cur::Pointer);
        }

        if blk.is_cur {
            let total_w: i32 = blk.widths.iter().sum::<i32>().max(1);
            let mut lit_px = (total_w as f32 * line_prog).round() as i32;

            for (li, (line_str, lw)) in blk.lines.iter().zip(blk.widths.iter()).enumerate() {
                if line_str.is_empty() {
                    continue;
                }
                let ly_pos = draw_y + li as i32 * lh_act;
                let lx_pos = stage.x + (stage.w - *lw) / 2;

                ui.cv.text(ui.f, f_act, lx_pos, ly_pos, line_str, base_ink.alpha(0.34 * edge_fade));

                let sung_w = lit_px.clamp(0, *lw + 8);
                lit_px = (lit_px - *lw).max(0);
                if sung_w > 0 {
                    let clip_r = R::new(lx_pos - 4, ly_pos - 4, sung_w + 6, lh_act + 8).inter(&stage);
                    if clip_r.w > 0 && clip_r.h > 0 {
                        ui.cv.push_clip(clip_r);
                        let h2 = glow_col.alpha(0.14 * edge_fade);
                        ui.cv.text(ui.f, f_act, lx_pos - 2, ly_pos, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos + 2, ly_pos, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos - 2, line_str, h2);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos + 2, line_str, h2);
                        let h1 = glow_col.alpha(0.32 * edge_fade);
                        ui.cv.text(ui.f, f_act, lx_pos - 1, ly_pos, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos + 1, ly_pos, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos - 1, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos + 1, line_str, h1);
                        ui.cv.text(ui.f, f_act, lx_pos, ly_pos, line_str, active_ink.alpha(0.98 * edge_fade));
                        ui.cv.pop_clip();
                    }
                }
            }
            for (si, (sub_str, sw)) in blk.sub_lines.iter().zip(blk.sub_widths.iter()).enumerate() {
                let sx = stage.x + (stage.w - *sw) / 2;
                let sy = draw_y + blk.main_h + 2 + si as i32 * lh_sub_act;
                ui.cv.text(ui.f, f_sub_act, sx, sy, sub_str, sub_ink.alpha(0.76 * edge_fade));
            }
        } else {
            let alpha_base = if hov {
                0.78
            } else if let Some(c) = cur {
                let dist = blk.idx.abs_diff(c);
                let is_past = blk.idx < c;
                match (dist, is_past) {
                    (1, false) => 0.44,
                    (1, true) => 0.28,
                    (2, _) => 0.16,
                    _ => 0.08,
                }
            } else {
                0.55
            };
            let a_fin = (alpha_base * edge_fade).clamp(0.0, 1.0);
            if a_fin > 0.015 {
                for (li, (line_str, lw)) in blk.lines.iter().zip(blk.widths.iter()).enumerate() {
                    if line_str.is_empty() {
                        continue;
                    }
                    let lx_pos = stage.x + (stage.w - *lw) / 2;
                    let ly_pos = draw_y + li as i32 * lh_near;
                    ui.cv.text(ui.f, f_near, lx_pos, ly_pos, line_str, base_ink.alpha(a_fin));
                }
                for (si, (sub_str, sw)) in blk.sub_lines.iter().zip(blk.sub_widths.iter()).enumerate() {
                    let sx = stage.x + (stage.w - *sw) / 2;
                    let sy = draw_y + blk.main_h + 2 + si as i32 * lh_sub_near;
                    ui.cv.text(ui.f, f_sub_near, sx, sy, sub_str, sub_ink.alpha(a_fin * 0.68));
                }
            }
        }
    }
    ui.cv.pop_clip();
}

// ── 1:1 Zenith Right Side Panel (300px wide, Translucent Glass Blur Preserved) ─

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

    let slash_c = p.accent.alpha(0.55);
    for i in 0..=24 {
        ui.cv.fill(R::new(r.x + 12 + i, r.y + 36 - i, 1, 1), slash_c);
        ui.cv.fill(R::new(r.right() - 36 + i, r.bottom() - 12 - i, 1, 1), slash_c);
    }

    let cx = r.x + r.w / 2;
    let bar_w = (r.w - 60).clamp(180, 240);

    let content_h = 446;
    let mut y = r.y + ((r.h - content_h) / 2).max(20);

    let av_sz = 88;
    let av_cy = y + av_sz / 2;
    if let Some(img) = &meta.avatar {
        diamond(ui, cx, av_cy, 45, p.accent.alpha(0.85));
        diamond(ui, cx, av_cy, 43, p.well);
        ui.cv.image(img, cx - av_sz / 2, av_cy - av_sz / 2, 1.0);
        diamond_outline(ui, cx, av_cy, 44, p.accent.alpha(0.85));
    } else {
        diamond(ui, cx, av_cy, 43, p.well);
        diamond_outline(ui, cx, av_cy, 43, p.accent.alpha(0.85));
        diamond_outline(ui, cx, av_cy, 37, p.text.alpha(0.20));
        diamond(ui, cx, av_cy + 41, 3, p.accent);
        ui.cv.text_center(
            ui.f,
            font::px(28),
            R::new(cx - 24, av_cy - 16, 48, 32),
            &meta.initial,
            p.text,
        );
    }
    y += av_sz + 12;

    ui.cv.text_center(ui.f, PX, R::new(r.x, y, r.w, 18), &meta.user_host, p.text);
    y += 18;
    let up_secs = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0) as u64;
    let sub_txt = format!("{} · up {}h {}m", meta.compositor, up_secs / 3600, (up_secs / 60) % 60);
    ui.cv.text_center(ui.f, f_sm, R::new(r.x, y, r.w, 16), &sub_txt, p.text_mut);
    y += 22;

    ui.cv.fill(R::new(cx - bar_w / 2, y, bar_w, 1), p.border);
    y += 16;

    let dial_sz = DIAL_SZ as i32;
    if let Some(img) = dial_img {
        ui.cv.image(img, cx - dial_sz / 2, y, 1.0);
    }
    y += dial_sz + 16;

    let ampm = if hr >= 12 { "PM" } else { "AM" };
    let h12 = match hr % 12 {
        0 => 12,
        v => v,
    };
    let hm_txt = format!("{h12}:{mn:02}");
    let sec_txt = format!(":{sec:02}");
    let f_big = font::px(34);
    let f_sec = font::px(15);
    let f_am = font::px(13);
    let hm_w = ui.f.width(f_big, &hm_txt);
    let sec_w = ui.f.width(f_sec, &sec_txt);
    let am_w = ui.f.width(f_am, ampm);
    let tot_w = hm_w + 6 + sec_w + 6 + am_w;
    let tx = cx - tot_w / 2;
    ui.cv.text_in(ui.f, f_big, R::new(tx, y, hm_w + 4, 38), &hm_txt, p.text);
    ui.cv.text_in(ui.f, f_sec, R::new(tx + hm_w + 6, y + 14, sec_w + 4, 20), &sec_txt, p.text_mut);
    ui.cv.text_in(ui.f, f_am, R::new(tx + hm_w + 6 + sec_w + 6, y + 16, am_w + 4, 18), ampm, p.text_dim);
    y += 40;

    let wday = weekday_sun0(yr, mo, dy);
    let wname = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][wday];
    let mname = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(mo - 1).clamp(0, 11) as usize];
    let date_txt = format!("{wname} · {mname} {dy}, {yr}");
    ui.cv.text_center(ui.f, PX, R::new(r.x, y, r.w, 18), &date_txt, p.accent);
    y += 20;

    let doy = day_of_year(yr, mo, dy);
    let week = ((doy + 6) / 7).clamp(1, 53);
    let day_prog = ((hr * 3600 + mn * 60 + sec) as f32 / 86_400.0).clamp(0.0, 1.0);
    let min_prog = (sec_f / 60.0).clamp(0.0, 1.0);
    let meta_txt = format!("W{week:02} · D{doy:03} · {}% OF DAY", (day_prog * 100.0) as u8);
    ui.cv.text_center(ui.f, f_sm, R::new(r.x, y, r.w, 16), &meta_txt, p.text_mut);
    y += 22;

    let bx = cx - bar_w / 2;
    let day_fill = ((bar_w as f32 * day_prog).round() as i32).clamp(4, bar_w);
    ui.cv.fill(R::new(bx, y, bar_w, 3), p.border);
    ui.cv.fill(R::new(bx, y, day_fill, 3), p.accent);
    y += 6;
    let min_fill = ((bar_w as f32 * min_prog).round() as i32).clamp(3, bar_w);
    ui.cv.fill(R::new(bx, y, min_fill, 2), p.text);
}

// ── Analytical SDF Anti-Aliased Clock Dial ──────────────────────────────────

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

    if !is_light {
        sdf_disc(&mut buf, DIAL_C, DIAL_C, 75.0 * DIAL_S, (0, 0, 0), 0.45);
    }
    sdf_ring(&mut buf, DIAL_C, DIAL_C, 75.0 * DIAL_S, 0.72 * DIAL_S, ac_rgb, 0.54);
    sdf_ring(&mut buf, DIAL_C, DIAL_C, 55.0 * DIAL_S, 0.52 * DIAL_S, hand_pri, 0.16);
    sdf_rotated_square(&mut buf, DIAL_C, DIAL_C, 39.0 * DIAL_S, sq_deg, 0.55 * DIAL_S, ac_b_rgb, 0.24);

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

    let card_r = 66.8 * DIAL_S;
    let d_sz = 3.8 * DIAL_S;
    sdf_diamond(&mut buf, DIAL_C, DIAL_C - card_r, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C + card_r, DIAL_C, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C, DIAL_C + card_r, d_sz, ac_b_rgb, 0.96);
    sdf_diamond(&mut buf, DIAL_C - card_r, DIAL_C, d_sz, ac_b_rgb, 0.96);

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

// ── Shared Album Box WITH Clockwise Progress Loader + Artwork Fetch Loader ──

fn perim_pt(tr: R, dist: i32) -> (i32, i32) {
    let side = tr.w.max(1);
    let perim = side * 4;
    let d = dist.rem_euclid(perim);
    if d <= side {
        (tr.x + d, tr.y)
    } else if d <= side * 2 {
        (tr.right() - 1, tr.y + (d - side))
    } else if d <= side * 3 {
        (tr.right() - (d - side * 2), tr.bottom() - 1)
    } else {
        (tr.x, tr.bottom() - (d - side * 3))
    }
}

fn draw_perim_arc(ui: &mut Ui, tr: R, start: i32, len: i32, c: C) {
    let side = tr.w.max(1);
    let perim = side * 4;
    let steps = (len / 2).max(1);
    for k in 0..=steps {
        let d = (start + (k * len) / steps).rem_euclid(perim);
        let (x, y) = perim_pt(tr, d);
        ui.cv.fill(R::new(x - 1, y - 1, 2, 2), c);
    }
}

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
    let tr = r.inset(6);
    ui.cv.outline(tr, p.border, 1);

    let art = st.art.get(&st.media.art).cloned().flatten();
    let art_loading = !st.media.art.is_empty() && art.is_none();

    let side = tr.w.max(1);
    let perim = side * 4;
    let lit = (perim as f32 * prog).round() as i32;
    let (old_prog, old_alpha, new_alpha) = {
        let s = state().lock().unwrap();
        (s.album_old_prog, s.album_old_alpha, s.album_new_alpha)
    };

    // Helper to stroke `lit_px` clockwise around `tr`
    let draw_track_edges = |ui: &mut Ui, lit_px: i32, col: C| {
        let top_w = lit_px.min(side);
        if top_w > 0 {
            ui.cv.fill(R::new(tr.x, tr.y, top_w, 2), col);
        }
        let right_h = (lit_px - side).clamp(0, side);
        if right_h > 0 {
            ui.cv.fill(R::new(tr.right() - 2, tr.y, 2, right_h), col);
        }
        let bot_w = (lit_px - side * 2).clamp(0, side);
        if bot_w > 0 {
            ui.cv.fill(R::new(tr.right() - bot_w, tr.bottom() - 2, bot_w, 2), col);
        }
        let left_h = (lit_px - side * 3).clamp(0, side);
        if left_h > 0 {
            ui.cv.fill(R::new(tr.x, tr.bottom() - left_h, 2, left_h), col);
        }
    };

    // Dissolve outgoing track's progress bar softly in place on track switch (never snaps backward)
    if old_alpha > 0.01 && old_prog > 0.005 {
        let old_lit = (perim as f32 * old_prog).round() as i32;
        let old_col = p.accent.alpha((0.68 + 0.25 * play_p) * old_alpha);
        draw_track_edges(ui, old_lit, old_col);
    }

    if art_loading {
        // Active orbiting perimeter progress loader while artwork downloads/decodes
        let head = ((elapsed * 0.85).fract() * perim as f32).round() as i32;
        let arc_len = (perim / 4).max(24);
        draw_perim_arc(ui, tr, head - arc_len, arc_len, p.accent.alpha(0.85));
        let (tx, ty) = perim_pt(tr, head);
        diamond(ui, tx, ty, 5, p.accent.alpha(0.32));
        diamond(ui, tx, ty, 3, p.accent);
        diamond(ui, tx, ty, 1, C::hex(0xffffff));
    } else if (lit > 0 || play_p > 0.04) && new_alpha > 0.01 {
        // Clockwise track progress loader around all 4 edges + pulsing diamond spark tip
        let col = p.accent.alpha((0.75 + 0.25 * play_p) * new_alpha);
        draw_track_edges(ui, lit, col);
        let (tx, ty) = perim_pt(tr, lit);
        let pulse = 0.85 + 0.15 * play_p * (0.5 + 0.5 * (elapsed * 4.8).sin());
        diamond(ui, tx, ty, (5.8 * pulse).round() as i32, col.alpha(0.28));
        diamond(ui, tx, ty, (3.8 * pulse).round() as i32, col);
        diamond(ui, tx, ty, 2, C::hex(0xffffff).alpha(new_alpha));
    }

    let art_r = r.inset(13);
    match &art {
        Some(img) => {
            ui.cv.image_scaled(img, art_r, 1.0);
        }
        None => {
            ui.cv.fill(art_r, p.card);
            let cx = art_r.x + art_r.w / 2;
            let cy = art_r.cy();
            diamond(ui, cx, cy, (art_r.w / 5).clamp(24, 42), p.accent.alpha(0.14));
            ui.cv.icon_in("music", R::new(art_r.x, art_r.y - 10, art_r.w, art_r.h), 3, p.accent);
            if art_loading {
                // Indeterminate slim progress loader bar inside cover while fetching
                let lw = (art_r.w - 40).max(50);
                let lx = cx - lw / 2;
                let ly = cy + 20;
                ui.cv.fill(R::new(lx, ly, lw, 3), p.border);
                let seg = (lw / 3).max(16);
                let ph = (elapsed * 1.4).fract();
                let sx = lx + ((lw + seg) as f32 * ph) as i32 - seg;
                let lit_r = R::new(sx, ly, seg, 3).inter(&R::new(lx, ly, lw, 3));
                if lit_r.w > 0 {
                    ui.cv.fill(lit_r, p.accent);
                }
                ui.cv.text_center(ui.f, font::px(11), R::new(art_r.x, ly + 8, art_r.w, 14), "LOADING", p.text_mut);
            } else {
                ui.cv.text_center(
                    ui.f,
                    font::px(12),
                    R::new(art_r.x, cy + 16, art_r.w, 16),
                    if audio_live || play_p > 0.2 { "LIVE" } else { "IDLE" },
                    p.text_mut,
                );
            }
        }
    }

    // Bottom-right percentage progress badge
    let badge = R::new(art_r.right() - 42, art_r.bottom() - 22, 37, 17);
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
    y += 22;

    let title = if m.title.is_empty() {
        "No Media Playing".to_string()
    } else {
        trunc(&m.title, 34)
    };
    ui.cv.text_in(ui.f, f_title, R::new(r.x, y, r.w, 28), &title, p.text);
    y += 32;

    let artist = if m.artist.is_empty() {
        "PLAY AUDIO IN ANY MPRIS APP".to_string()
    } else {
        trunc(&m.artist, 40)
    };
    ui.cv.text_in(ui.f, PX, R::new(r.x, y, r.w, 18), &artist, p.accent);
    y += 28;

    let bh = 34;
    let mut bx = r.x;
    flat_btn(ui, R::new(bx, y, 34, bh), "", "prev", false, false, Act::MediaPrev, p);
    bx += 40;
    flat_btn_blend(
        ui,
        R::new(bx, y, 100, bh),
        if is_playing { "Pause" } else { "Play" },
        if is_playing { "pause" } else { "play" },
        play_p,
        Act::MediaPlay,
        p,
    );
    bx += 106;
    flat_btn(ui, R::new(bx, y, 34, bh), "", "next", false, false, Act::MediaNext, p);
    bx += 40;

    let sh_r = R::new(bx, y, 34, bh);
    let sh_fg = flat_btn_frame(ui, sh_r, shuffle, false, Act::XiniShuffle, p);
    glyph_shuffle(ui, sh_r, sh_fg);
    bx += 40;

    let lp_r = R::new(bx, y, 34, bh);
    let lp_fg = flat_btn_frame(ui, lp_r, loop_on, false, Act::XiniLoop, p);
    glyph_repeat(ui, lp_r, lp_fg);

    let ty = (r.bottom() - 38).max(y + bh + 14);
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

    let tl_r = R::new(r.x, ty + 18, r.w, 20);
    let hov = ui.hover(tl_r) || st.seek.is_some();
    let pad_x = 8;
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

    let well_h = (r.h - 46).clamp(90, 166);
    let well = R::new(r.x, r.y + 22, r.w, well_h);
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

    let foot_y = well.bottom() + 8;
    let sink_s = trunc(sink_name, 16);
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

#[allow(clippy::too_many_arguments)]
fn draw_players_row(
    ui: &mut Ui,
    st: &State,
    r: R,
    f_sm: crate::font::Face,
    panel: u8,
    quit_target: Option<&str>,
    p: Pal,
) {
    let m = &st.media;
    let a = &st.audio;

    let mix_lbl = if a.streams.is_empty() {
        "App Mixer".to_string()
    } else {
        format!("App Mixer ({})", a.streams.len())
    };
    let mix_w = ui.f.width(f_sm, &mix_lbl) + 46;
    let dev_w = ui.f.width(f_sm, "Devices") + 46;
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
        let disp = cap_first(&trunc(&pname, 14));
        let pw = ui.f.width(f_sm, &disp) + 22;
        if x + pw > limit_x {
            break;
        }
        let active = inst == m.inst;
        let show_x = quit_target == Some(inst.as_str());
        let pr = R::new(x, r.y, pw, r.h);
        let fg = flat_btn_frame(ui, pr, active, false, Act::XiniPlayer(inst.clone()), p);
        ui.cv.text_center(ui.f, f_sm, pr, &disp, fg);
        x += pw;

        if show_x {
            let xw = 24;
            if x + 2 + xw <= limit_x {
                let xr = R::new(x + 2, r.y, xw, r.h);
                let hov = ui.hover(xr);
                let prs = hov && ui.down;
                let bg = if prs {
                    p.danger.alpha(0.95)
                } else if hov {
                    p.danger.alpha(0.32)
                } else {
                    p.danger.alpha(0.16)
                };
                ui.cv.pxbox(xr, &BoxStyle::new(bg, p.danger));
                glyph_cross(ui, xr, if prs { C::hex(0xffffff) } else { p.danger });
                ui.zone(xr, Act::XiniQuit(inst), Cur::Pointer);
                x += 2 + xw;
            }
        }
        x += 6;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_drawer_chip(ui: &mut Ui, r: R, lbl: &str, icon: &str, active: bool, act: Act, f_sm: crate::font::Face, p: Pal) {
    let fg = flat_btn_frame(ui, r, active, false, act, p);
    ui.cv.icon(icon, r.x + 7, r.cy() - 7, 2, if active { fg } else { p.accent });
    ui.cv.text_in(ui.f, f_sm, R::new(r.x + 24, r.y, (r.w - 36).max(8), r.h), lbl, fg);
    let chv = if active { "v" } else { "^" };
    ui.cv.text_right(ui.f, f_sm, R::new(r.x, r.y, r.w - 7, r.h), chv, if active { fg } else { p.text_mut });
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
    let widths: Vec<i32> = labels.iter().map(|l| ui.f.width(f_sm, l) + 16).collect();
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

    let vr = R::new(r.x, r.y + hdr_h + 6, r.w, (r.h - hdr_h - 6).max(32));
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
        for d in list.iter().take(5) {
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
            let lbl = trunc(&audio::label(&st.set, d), 32);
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
    let back_w = ui.f.width(f_sm, "BACK TO VISUALIZER") + 18;
    let back_r = R::new(r.right() - back_w, r.y - 1, back_w, 20);
    let bfg = flat_btn_frame(ui, back_r, false, false, Act::XiniPanel(0), p);
    ui.cv.text_center(ui.f, f_sm, back_r, "BACK TO VISUALIZER", bfg);

    let mut y = r.y + 24;
    ui.cv.push_clip(R::new(r.x, y, r.w, (r.bottom() - y).max(0)));
    if a.streams.is_empty() {
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(r.x, y + 24, r.w, 24),
            "No active app audio streams playing right now.",
            p.text_mut,
        );
    } else {
        for s in a.streams.iter().take(5) {
            if y + 32 > r.bottom() {
                break;
            }
            let rr = R::new(r.x, y, r.w, 30);
            ui.cv.pxbox(rr, &BoxStyle::new(p.well, p.border));

            let mr = R::new(rr.x + 4, rr.y + 3, 24, 24);
            flat_btn(ui, mr, "", if s.muted { "mute" } else { "speaker" }, false, s.muted, Act::AppMute(s.idx), p);

            let name = if s.title.is_empty() || s.title == s.app {
                trunc(&s.app, 20)
            } else {
                trunc(&format!("{} · {}", s.app, s.title), 22)
            };
            ui.cv.text_in(ui.f, PX, R::new(mr.right() + 8, rr.y, 175, rr.h), &name, p.text);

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

            let minus_x = mr.right() + 190;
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

fn glyph_cross(ui: &mut Ui, r: R, c: C) {
    let cx = r.x + r.w / 2;
    let cy = r.cy();
    for d in -4..=4 {
        ui.cv.fill(R::new(cx + d - 1, cy + d, 2, 2), c);
        ui.cv.fill(R::new(cx + d - 1, cy - d, 2, 2), c);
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
// ── Refresh-Rate-Independent Desktop Visualizer Smoother (60/120/144/180Hz) ─

struct DesktopViz {
    bars: Vec<f32>,
    last: Instant,
}

fn dviz_map() -> &'static Mutex<std::collections::HashMap<(i32, i32), DesktopViz>> {
    static MAP: OnceLock<Mutex<std::collections::HashMap<(i32, i32), DesktopViz>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// Smooth raw FFT bars with true wall-clock `dt` attack/decay + neighbor diffusion so desktop
/// visualizers glide identically on 60Hz, 120Hz, 144Hz, and 180Hz screens, and drop to 0% CPU at rest.
pub fn smooth_desktop_viz(ui: &mut Ui, r: R, raw: &[f32], active: bool) -> Option<Vec<f32>> {
    if active { mark_viz_fast(); }
    let mut map = dviz_map().lock().unwrap();
    if map.len() > 16 {
        map.clear();
    }
    let now = Instant::now();
    let key = (r.w, r.h);
    let entry = map.entry(key).or_insert_with(|| DesktopViz {
        bars: Vec::new(),
        last: now,
    });

    if active && !raw.is_empty() && entry.bars.len() != raw.len() {
        entry.bars.resize(raw.len(), 0.0);
    }
    if entry.bars.is_empty() {
        return None;
    }

    let raw_dt = now.duration_since(entry.last).as_secs_f32();
    // Skip duplicate sub-0.5ms updates when two displays paint nearly simultaneously
    if raw_dt >= 0.0005 {
        let dt = raw_dt.min(0.05);
        entry.last = now;

        // Calm, fluid time constants (even gentler for tiny bar-pill visualizers)
        let tiny = r.h <= 28 || r.w <= 64;
        let atk_k = 1.0 - (-(if tiny { 6.5 } else { 16.0 }) * dt).exp();
        let dec_k = 1.0 - (-(if tiny { 3.2 } else { 6.0 }) * dt).exp();
        let n = entry.bars.len();

        for i in 0..n {
            let target = if active && !raw.is_empty() {
                let c = raw.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let l = raw.get(i.saturating_sub(1)).copied().unwrap_or(c).clamp(0.0, 1.0);
                let rt = raw.get((i + 1).min(n - 1)).copied().unwrap_or(c).clamp(0.0, 1.0);
                let blended = (l * 0.16 + c * 0.68 + rt * 0.16).clamp(0.0, 1.0);
                if blended < 0.015 { 0.0 } else { blended }
            } else {
                0.0
            };

            let cur = entry.bars[i];
            let diff = target - cur;
            // Ignore tiny micro-oscillations so bars never tremble
            if active && diff.abs() < 0.008 && target > 0.0 {
                continue;
            }
            let k = if target > cur { atk_k } else { dec_k };
            let next = (cur + diff * k).clamp(0.0, 1.0);
            entry.bars[i] = if next < 0.004 { 0.0 } else { next };
        }
    }

    let any_lit = entry.bars.iter().any(|&v| v > 0.004);
    if active || any_lit {
        // Only request vsync frames while gliding down after pause; while playing,
        // `Msg::Viz` (~60Hz) drives smooth updates without 144Hz/180Hz software blits.
        if !active {
            ui.anim = true;
        }
        Some(entry.bars.clone())
    } else {
        entry.bars.clear();
        None
    }
}
// ── Refresh-Rate-Independent 5-Bar Top/Side Bar Mini Visualizer ─────────────

struct BarViz {
    bars: [f32; 5],
    last: Instant,
}

fn bar_viz_state() -> &'static Mutex<BarViz> {
    static ST: OnceLock<Mutex<BarViz>> = OnceLock::new();
    ST.get_or_init(|| {
        Mutex::new(BarViz {
            bars: [0.0; 5],
            last: Instant::now(),
        })
    })
}

/// Smooth the 5-bar mini visualizer in `bar.rs` with bucket averaging and calm wall-clock `dt`
/// attack/decay so tiny bars glide smoothly across 60/120/144/180Hz and drop to 0% CPU when idle.
pub fn smooth_bar_viz(ui: &mut Ui, raw: &[f32], active: bool) -> [f32; 5] {
    let mut s = bar_viz_state().lock().unwrap();
    let now = Instant::now();
    let raw_dt = now.duration_since(s.last).as_secs_f32();

    // Skip duplicate sub-0.5ms updates when two displays paint bars nearly simultaneously
    if raw_dt >= 0.0005 {
        let dt = raw_dt.min(0.05);
        s.last = now;

        // Peak-biased buckets + progressive treble tilt so all 5 bars rise evenly to full height
        const WEIGHTS: [f32; 5] = [0.95, 1.12, 1.32, 1.54, 1.75];
        let mut buckets = [0.0f32; 5];
        if active && !raw.is_empty() {
            let n = raw.len();
            for (i, b) in buckets.iter_mut().enumerate() {
                let lo = (i * n) / 5;
                let hi = (((i + 1) * n) / 5).max(lo + 1).min(n);
                let mut sum = 0.0f32;
                let mut peak = 0.0f32;
                let mut cnt = 0usize;
                for &v in &raw[lo..hi] {
                    let vc = v.clamp(0.0, 1.0);
                    sum += vc;
                    if vc > peak {
                        peak = vc;
                    }
                    cnt += 1;
                }
                let avg = if cnt > 0 { sum / cnt as f32 } else { 0.0 };
                let mixed = peak * 0.60 + avg * 0.40;
                *b = (mixed * WEIGHTS[i]).clamp(0.0, 1.0);
            }
        }

        let atk_k = 1.0 - (-10.5 * dt).exp();
        let dec_k = 1.0 - (-3.8 * dt).exp();

        for i in 0..5 {
            let target = if active && !raw.is_empty() {
                let c = buckets[i];
                let l = buckets[i.saturating_sub(1)];
                let r = buckets[(i + 1).min(4)];
                let blended = (l * 0.14 + c * 0.72 + r * 0.14).clamp(0.0, 1.0);
                if blended < 0.018 { 0.0 } else { blended.powf(0.75).clamp(0.0, 1.0) }
            } else {
                0.0
            };

            let cur = s.bars[i];
            let diff = target - cur;
            if active && diff.abs() < 0.014 && target > 0.0 {
                continue;
            }
            let k = if target > cur { atk_k } else { dec_k };
            let next = (cur + diff * k).clamp(0.0, 1.0);
            s.bars[i] = if next < 0.005 { 0.0 } else { next };
        }
    }

    let any_lit = s.bars.iter().any(|&v| v > 0.005);
    // Only request vsync frames while gliding down after pause; while playing,
    // `Msg::Viz` (~60Hz) drives bar updates and re-enables `render.rs` `frame_hash` dedup.
    if !active && any_lit {
        ui.anim = true;
    }
    s.bars
}
// ── Adaptive Visualizer Rate (36Hz bar-only / 60Hz popup & empty workspace) ─

static VIZ_FAST_UNTIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn viz_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Request full ~60Hz FFT updates while the Media Player popup or a desktop visualizer is visible.
pub fn mark_viz_fast() {
    VIZ_FAST_UNTIL_MS.store(
        viz_now_ms().saturating_add(300),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Target `audio.rs` FFT send interval in microseconds:
/// - 16_000 µs (~60Hz) when Media Player popup or desktop visualizer is active
/// - 27_500 µs (~36Hz, clean 4-frame cadence on 144Hz / 5-frame on 180Hz) for top-bar-only mode
pub fn viz_interval_us() -> u128 {
    if viz_now_ms() <= VIZ_FAST_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed) {
        16_000
    } else {
        27_500
    }
}
