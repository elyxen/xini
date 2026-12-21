// Меню программ и буфер обмена: шапка, поиск, список, строка подсказок.
// Tab переключает режим. Частые программы — выше. В поиске ещё и действия системы
// («сон», «заблокировать», «настройки»…), открытые окна, места в настройках («vrr» → экраны)
// и калькулятор («2+2»). Префиксы: «=» считать, «>» команда в терминале, «/» файлы в домашней
// папке, «?» только настройки. В буфере: закреплённое сверху (хранится копией, переживает
// очистку и ротацию cliphist), Ctrl+P — закрепить, Del — удалить. Ctrl+A выделяет поиск,
// Ctrl+C копирует выделенное (или ответ калькулятора).

use crate::app::{App, Modal, Msg, SKind, State};
use crate::config;
use crate::font::PX;
use crate::gfx::{BoxStyle, Img, R};
use crate::icons::{exec_argv, App as DApp};
use crate::niri::Win;
use crate::ui::{Act, Cur, Field, Tone, Ui};
use calloop::channel::Sender;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub const SIZE: (i32, i32) = (648, 478);
pub const QUICK_SIZE: (i32, i32) = (1392, 508);
pub const GRID_SIZE: (i32, i32) = (780, 560);
pub const GRID_COLS: usize = 8;
pub const GRID_ROWS: usize = 4;
pub const GRID_PAGE: usize = GRID_COLS * GRID_ROWS;
pub const DRAWER_COLS: usize = 10;
pub const DRAWER_CARD_COLS: usize = 5;
const ROW: i32 = 30;
pub const ROWS: usize = 11;

pub fn size_for(set: &config::Settings, clip: bool) -> (i32, i32) {
    if !clip && matches!(set.launcher_layout.as_str(), "float" | "drawer") {
        GRID_SIZE
    } else {
        SIZE
    }
}

pub fn is_drawer(st: &State) -> bool {
    if st.launcher.quick || st.set.launcher_layout != "drawer" || st.launcher.clip {
        return false;
    }
    let q = st.launcher.field.text.trim();
    !matches!(q.chars().next(), Some('=' | '>' | '/' | '?'))
}

pub fn is_grid(st: &State) -> bool {
    if st.launcher.quick || !matches!(st.set.launcher_layout.as_str(), "float" | "drawer") || st.launcher.clip {
        return false;
    }
    let q = st.launcher.field.text.trim();
    !matches!(q.chars().next(), Some('=' | '>' | '/' | '?'))
}

pub fn drawer_cols(st: &State) -> usize {
    if st.set.drawer_cards { DRAWER_CARD_COLS } else { DRAWER_COLS }
}

pub fn grid_cols(st: &State) -> usize {
    if is_drawer(st) { drawer_cols(st) } else { GRID_COLS }
}

pub fn drawer_rows(st: &State) -> usize {
    st.set.drawer_rows.clamp(2, 4) as usize
}

pub fn page_size(st: &State) -> usize {
    if is_drawer(st) {
        if st.set.drawer_cards && st.set.drawer_layout == 1 {
            2
        } else {
            drawer_cols(st) * drawer_rows(st)
        }
    } else {
        GRID_PAGE
    }
}
/// миниатюра картинки из буфера в строке списка
const TW: i32 = 48;
const TH: i32 = 24;
const YT_TW: i32 = 40;
const YT_TH: i32 = 40;
const YT_ROW: i32 = 50;
/// больше картинок за одно открытие не декодируем
const MAX_THUMBS: usize = 60;

#[derive(Clone, Debug)]
pub enum Kind {
    App(usize),
    Clip(String),
    Pin(String),
    Sys(&'static str),
    /// ответ калькулятора (текст, который копируется)
    Calc(String),
    /// открытое окно niri
    Win(u64),
    /// вкладка настроек
    Setting(&'static str),
    /// команда в терминале
    Cmd(String),
    File(PathBuf),
    Web(String),
    Yt(String),
    Folder(usize),
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AppFolder {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LDrag {
    pub from_folder: bool,
    pub is_folder: bool,
    pub index: usize,
    pub icon: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RichPreview {
    pub title: String,
    pub subtitle: String,
    pub extract: String,
    #[allow(dead_code)]
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct WebHit {
    pub title: String,
    pub sub: String,
    pub url: String,
    pub icon: &'static str,
}

#[derive(Clone, Debug)]
pub struct YtHit {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub dur: String,
    pub music: bool,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub sub: String,
    pub icon: String,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Pin {
    pub id: String,
    pub file: String,
    pub mime: String,
    pub image: bool,
    pub name: String,
    pub ts: i64,
}

#[derive(Default)]
pub struct LState {
    pub field: Field,
    pub cur: usize,
    pub scroll: usize,
    pub clip: bool,
    pub quick: bool,
    pub quick_tab: usize,
    pub clip_lines: Vec<String>,
    pub pins: Vec<Pin>,
    pub confirm_wipe: Option<Instant>,
    pub items: Vec<Item>,
    pub counts: HashMap<String, u32>,
    /// найденные файлы для «/»: запрос, на который они найдены, и сами пути
    pub files: (String, Vec<PathBuf>),
    /// номер поиска файлов: старые нити видят, что их запрос устарел, и бросают обход
    pub fgen: Arc<AtomicU64>,
    pub yt: (String, Vec<YtHit>),
    pub ytgen: Arc<AtomicU64>,
    pub web: (String, Vec<WebHit>),
    pub webgen: Arc<AtomicU64>,
    pub previews: HashMap<String, RichPreview>,
    pub preview_gen: Arc<AtomicU64>,
    /// миниатюры картинок буфера (ключ — thumb_key; None — не картинка или не декодируется).
    /// Только в памяти и только пока лаунчер открыт: на диске картинка пережила бы `cliphist wipe`
    pub thumbs: HashMap<String, Option<Img>>,
    /// номер нити миниатюр: закрыли лаунчер — старая нить бросает работу
    pub tgen: Arc<AtomicU64>,
    /// папки приложений (только в режиме Floating)
    pub use_folders: bool,
    pub folders: Vec<AppFolder>,
    pub float_order: Vec<String>,
    pub open_folder: Option<String>,
    pub folder_cur: usize,
    pub folder_name: Field,
    pub editing_folder_name: bool,
    pub drag: Option<LDrag>,
    pub tile_rects: std::cell::RefCell<Vec<(usize, R)>>,
    pub folder_rect: std::cell::Cell<R>,
}

/// откуда взять картинку для миниатюры
enum Src {
    Line(String),
    File(PathBuf),
}

/// у картинки из cliphist в списке вместо текста «[[ binary data 23 KiB png 1920x1080 ]]»
fn is_binary(name: &str) -> bool {
    name.starts_with("[[ binary")
}

/// «[[ binary data 23 KiB png 1920x1080 ]]» → «png 1920x1080 · 23 KiB»
fn binary_label(name: &str) -> Option<String> {
    let inner = name.trim().strip_prefix("[[ binary data")?.strip_suffix("]]")?.trim();
    let mut it = inner.split_whitespace();
    let size = format!("{} {}", it.next()?, it.next()?);
    let rest = it.collect::<Vec<_>>().join(" ");
    Some(if rest.is_empty() { size } else { format!("{rest} · {size}") })
}

/// ключ миниатюры строки списка: у записи cliphist — её номер, у закреплённой — «p:» и id
pub fn thumb_key(l: &LState, k: &Kind) -> Option<String> {
    match k {
        Kind::Clip(line) if is_binary(line.split_once('\t').map(|x| x.1).unwrap_or(line)) => Some(line.split('\t').next().unwrap_or("").to_string()),
        Kind::Pin(id) if l.pins.iter().any(|p| p.id == *id && p.image) => Some(format!("p:{id}")),
        _ => None,
    }
}

const SYS: &[(&str, &str, &str)] = &[
    ("lock", "заблокировать", "lock"),
    ("sleep", "сон", "moon"),
    ("logout", "выйти из сеанса", "exit"),
    ("reboot", "перезагрузка", "reboot"),
    ("poweroff", "выключить", "power"),
    ("settings", "настройки шелла", "gear"),
    ("clipboard", "буфер обмена", "copy"),
    ("stacking", "режим стол / лента", "float"),
    ("edit", "расставить виджеты", "grid"),
];

fn clip_dir() -> std::path::PathBuf {
    config::data_dir().join("yami-clip")
}

fn folders_path() -> std::path::PathBuf {
    config::config_dir().join("yami/launcher-folders.json")
}

fn load_folders() -> Vec<AppFolder> {
    std::fs::read_to_string(folders_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_folders(folders: &[AppFolder]) {
    let _ = config::write_atomic(
        &folders_path(),
        &(serde_json::to_string_pretty(folders).unwrap_or_default() + "
"),
    );
}

fn order_path() -> std::path::PathBuf {
    config::config_dir().join("yami/launcher-order.json")
}

fn load_float_order() -> Vec<String> {
    std::fs::read_to_string(order_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_float_order(order: &[String]) {
    let _ = config::write_atomic(
        &order_path(),
        &(serde_json::to_string_pretty(order).unwrap_or_default() + "\n"),
    );
}

fn float_item_key(it: &Item, apps: &[DApp], folders: &[AppFolder]) -> Option<String> {
    match it.kind {
        Kind::Folder(fi) => folders.get(fi).map(|f| format!("f:{}", f.id)),
        Kind::App(ai) => apps.get(ai).map(|a| format!("a:{}", a.id)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FloatDropTarget {
    /// Insert before `insert_at` (0..=items.len()) with vertical visual indicator bar (surface coords)
    Insert { insert_at: usize, bar_x: i32, bar_y: i32, bar_h: i32 },
    /// Drop an App onto the center of another App or Folder at `slot`
    Group(usize),
}

thread_local! {
    static FOLDER_TILE_RECTS: std::cell::RefCell<Vec<(usize, R)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn resolve_slot_insert(rects: &[(usize, R)], src_idx: usize, dx: f64, dy: f64) -> Option<(usize, i32, i32, i32)> {
    if rects.is_empty() {
        return None;
    }
    // 1) Directly inside a tile
    for &(slot, r) in rects {
        if r.contains(dx, dy) {
            if slot == src_idx {
                return None;
            }
            let u = ((dx - r.x as f64) / r.w.max(1) as f64).clamp(0.0, 1.0);
            let (ins, bx) = if u < 0.5 {
                (slot, r.x - 6)
            } else {
                (slot + 1, r.right() + 2)
            };
            if ins == src_idx || ins == src_idx + 1 {
                return None;
            }
            return Some((ins, bx, r.y + 8, (r.h - 16).max(24)));
        }
    }
    // 2) Gap between tiles or empty area on the current page/folder: snap to nearest row, then nearest tile
    let min_top = rects.iter().map(|(_, r)| r.y).min().unwrap_or(0) as f64;
    let max_bot = rects.iter().map(|(_, r)| r.bottom()).max().unwrap_or(0) as f64;
    let avg_h = rects[0].1.h.max(40) as f64;
    if dy < min_top - avg_h * 0.65 || dy > max_bot + avg_h * 0.65 {
        return None;
    }
    let min_dy = rects
        .iter()
        .map(|(_, r)| (dy - (r.y as f64 + r.h as f64 * 0.5)).abs())
        .fold(f64::INFINITY, f64::min);
    let best = rects
        .iter()
        .filter(|(_, r)| (dy - (r.y as f64 + r.h as f64 * 0.5)).abs() <= min_dy + avg_h * 0.5)
        .min_by(|(_, a), (_, b)| {
            let da = (dx - (a.x as f64 + a.w as f64 * 0.5)).abs();
            let db = (dx - (b.x as f64 + b.w as f64 * 0.5)).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()?;
    let (slot, r) = best;
    let cx = r.x as f64 + r.w as f64 * 0.5;
    let (ins, bx) = if dx < cx {
        (slot, r.x - 6)
    } else {
        (slot + 1, r.right() + 2)
    };
    if ins == src_idx || ins == src_idx + 1 {
        return None;
    }
    Some((ins, bx, r.y + 8, (r.h - 16).max(24)))
}

/// Unified drop resolver for Floating grid: center 52% of a tile groups an App into a folder;
/// tile edges, gaps, empty areas, and all Folder drags insert/rearrange anywhere.
fn resolve_float_drop(l: &LState, d: &LDrag) -> Option<FloatDropTarget> {
    let rects = l.tile_rects.borrow();
    if rects.is_empty() {
        return None;
    }
    for &(slot, r) in rects.iter() {
        if r.contains(d.x, d.y) {
            if slot == d.index {
                return None;
            }
            let u = ((d.x - r.x as f64) / r.w.max(1) as f64).clamp(0.0, 1.0);
            if !d.is_folder
                && u >= 0.24
                && u <= 0.76
                && matches!(l.items.get(slot).map(|it| &it.kind), Some(Kind::App(_) | Kind::Folder(_)))
            {
                return Some(FloatDropTarget::Group(slot));
            }
            let (ins, bx) = if u < 0.5 {
                (slot, r.x - 6)
            } else {
                (slot + 1, r.right() + 2)
            };
            if ins == d.index || ins == d.index + 1 {
                return None;
            }
            return Some(FloatDropTarget::Insert {
                insert_at: ins,
                bar_x: bx,
                bar_y: r.y + 8,
                bar_h: (r.h - 16).max(24),
            });
        }
    }
    resolve_slot_insert(&rects, d.index, d.x, d.y).map(|(insert_at, bar_x, bar_y, bar_h)| {
        FloatDropTarget::Insert {
            insert_at,
            bar_x,
            bar_y,
            bar_h,
        }
    })
}

fn folder_app_indices(st: &State, fid: &str) -> Vec<usize> {
    let Some(f) = st.launcher.folders.iter().find(|f| f.id == fid) else { return vec![] };
    f.apps
        .iter()
        .filter_map(|id| st.apps.iter().position(|a| &a.id == id))
        .collect()
}

/// папка закреплённого: только своя (0700) — там бывают пароли и ключи; старая папка с правами
/// по умолчанию закрывается при первой записи
fn clip_dir_private() -> std::path::PathBuf {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let d = clip_dir();
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d);
    let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    d
}

fn score(hay: &str, q: &str) -> i32 {
    let hay = hay.to_lowercase();
    if q.is_empty() {
        return 1;
    }
    if hay == q {
        return 120;
    }
    if hay.starts_with(q) {
        return 100;
    }
    if let Some(i) = hay.find(q) {
        let prev = hay[..i].chars().last();
        if prev.is_some_and(|c| " -_.".contains(c)) {
            return 80;
        }
        return 60;
    }
    0
}

impl LState {
    pub fn open(&mut self, clip: bool, apps: &[DApp], wins: &[Win]) {
        self.field.clear();
        self.cur = 0;
        self.scroll = 0;
        self.clip = clip;
        self.quick_tab = 0;
        reset_quick_anim();
        reset_float_cam();
        self.confirm_wipe = None;
        self.counts = std::fs::read_to_string(config::state_dir().join("launch.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        self.folders = load_folders();
        self.float_order = load_float_order();
        self.open_folder = None;
        self.folder_cur = 0;
        self.editing_folder_name = false;
        self.drag = None;
        self.load_pins();
        self.files = (String::new(), vec![]);
        self.yt = (String::new(), vec![]);
        self.web = (String::new(), vec![]);
        self.previews.clear();
        self.refresh(apps, wins);
    }
    pub fn set_mode(&mut self, clip: bool, apps: &[DApp], wins: &[Win]) {
        self.clip = clip;
        reset_float_cam();
        self.cur = 0;
        self.scroll = 0;
        self.open_folder = None;
        self.editing_folder_name = false;
        self.drag = None;
        self.refresh(apps, wins);
    }
    /// выбранная строка всегда в видимой части списка
    pub fn is_yt_list(&self) -> bool {
        !self.clip && matches!(split_keyword(&self.field.text), Some(("yt" | "ytm" | "ms", _)))
    }
    pub fn toggle_cur_preview(&self) {
        if let Some(Item { kind: Kind::Yt(id), .. }) = self.items.get(self.cur) {
            let music = matches!(split_keyword(&self.field.text), Some(("ytm", _)));
            let _ = toggle_yt_audio_preview(id, music);
        }
    }
    pub fn is_web_list(&self) -> bool {
        !self.clip && split_keyword(&self.field.text).is_some()
    }
    pub fn sync_preview(&self, tx: Sender<Msg>) {
        if self.clip {
            return;
        }
        let Some((kw, _)) = split_keyword(&self.field.text) else {
            return;
        };
        if !matches!(kw, "wb" | "wk") {
            return;
        }
        let Some(it) = self.items.get(self.cur) else {
            return;
        };
        if let Kind::Web(url) = &it.kind {
            let key = format!("{kw}|{}|{url}", it.name);
            if !self.previews.contains_key(&key) {
                fetch_rich_preview(tx, self.preview_gen.clone(), key, kw, it.name.clone(), url.clone());
            }
        }
    }
    pub fn keep_visible(&mut self) {
        let vis = if self.quick { 6 } else if self.is_yt_list() { 7 } else { ROWS };
        if self.cur < self.scroll {
            self.scroll = self.cur;
        }
        if self.cur >= self.scroll + vis {
            self.scroll = self.cur + 1 - vis;
        }
    }
    /// миниатюры картинок, которых ещё нет: одна нить по очереди, сначала закреплённые
    pub fn thumbs_start(&mut self, tx: Sender<Msg>) {
        let pins = self.pins.iter().filter(|p| p.image).map(|p| (format!("p:{}", p.id), Src::File(clip_dir().join(&p.file))));
        let lines = self.clip_lines.iter().filter_map(|l| thumb_key(self, &Kind::Clip(l.clone())).map(|k| (k, Src::Line(l.clone()))));
        let jobs: Vec<(String, Src)> = pins.chain(lines).filter(|(k, _)| !self.thumbs.contains_key(k)).take(MAX_THUMBS).collect();
        if jobs.is_empty() {
            return;
        }
        let my = self.tgen.fetch_add(1, Ordering::Relaxed) + 1;
        let gen = self.tgen.clone();
        let _ = std::thread::Builder::new().name("clip-thumbs".into()).spawn(move || {
            for (k, src) in jobs {
                if gen.load(Ordering::Relaxed) != my {
                    break;
                }
                let data = match &src {
                    Src::Line(l) => cliphist(&["decode"], l),
                    Src::File(p) => yami_px::paths::read_capped(p, crate::icons::MAX_FILE).unwrap_or_default(),
                };
                let img = mime_of(&data).0.starts_with("image/").then(|| crate::icons::decode(&data, crate::icons::MAX_DECODE)).flatten().map(|d| {
                    // «как обложка»: середина картинки в пропорциях клетки
                    let (x, y, cw, ch) = crate::wall::cover_rect(d.width(), d.height(), TW as u32, TH as u32);
                    crate::icons::from_rgba(&d.crop_imm(x, y, cw, ch).thumbnail_exact(TW as u32, TH as u32).to_rgba8())
                });
                drop(data);
                if tx.send(Msg::ClipThumb(k, img)).is_err() {
                    break;
                }
            }
            yami_px::trim_heap();
        });
    }
    /// лаунчер закрыт: миниатюры — из памяти, нить — бросить
    pub fn thumbs_free(&mut self) {
        self.tgen.fetch_add(1, Ordering::Relaxed);
        self.ytgen.fetch_add(1, Ordering::Relaxed);
        self.webgen.fetch_add(1, Ordering::Relaxed);
        self.preview_gen.fetch_add(1, Ordering::Relaxed);
        self.thumbs = HashMap::new();
    }

    pub fn load_pins(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let d = clip_dir();
        // папка от старых версий (права по умолчанию) закрывается и без новой записи
        if std::fs::metadata(&d).is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
            let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        }
        self.pins = std::fs::read_to_string(d.join("index.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    }

    pub fn refresh(&mut self, apps: &[DApp], wins: &[Win]) {
        let q = self.field.text.trim().to_lowercase();
        let mut out: Vec<Item> = vec![];
        if !self.clip {
            if let Some(items) = self.prefixed(&q) {
                self.items = items;
                self.cur = self.cur.min(self.items.len().saturating_sub(1));
                return;
            }
        }
        if self.clip {
            for p in &self.pins {
                if q.is_empty() || p.name.to_lowercase().contains(&q) {
                    out.push(Item { kind: Kind::Pin(p.id.clone()), name: p.name.clone(), sub: if p.image { "картинка".into() } else { String::new() }, icon: "pin".into() });
                }
            }
            let same = |n: &str| self.pins.iter().any(|p| p.name == n || (n.chars().count() > 40 && p.name.starts_with(&n.chars().take(40).collect::<String>())));
            for l in &self.clip_lines {
                let name = l.split_once("	").map(|x| x.1).unwrap_or(l).split_whitespace().collect::<Vec<_>>().join(" ");
                if (!q.is_empty() && !name.to_lowercase().contains(&q)) || same(&name) {
                    continue;
                }
                let img = is_binary(&name);
                out.push(Item { kind: Kind::Clip(l.clone()), name, sub: if img { "картинка".into() } else { String::new() }, icon: String::new() });
                if out.len() > 120 {
                    break;
                }
            }
        } else {
            let mut in_folder = std::collections::HashSet::<&str>::new();
            let group_folders = self.use_folders && q.is_empty();
            if group_folders {
                for (fi, f) in self.folders.iter().enumerate() {
                    let has_any = f.apps.iter().any(|id| apps.iter().any(|a| &a.id == id));
                    if has_any {
                        for id in &f.apps {
                            in_folder.insert(id.as_str());
                        }
                        out.push(Item {
                            kind: Kind::Folder(fi),
                            name: f.name.clone(),
                            sub: String::new(),
                            icon: String::new(),
                        });
                    }
                }
            }
            let mut primary: Vec<(f32, usize)> = vec![];
            let mut generic_only: Vec<(f32, usize)> = vec![];
            for (i, a) in apps.iter().enumerate() {
                if group_folders && in_folder.contains(a.id.as_str()) {
                    continue;
                }
                let used = *self.counts.get(&a.id).unwrap_or(&0) as f32;
                if q.is_empty() {
                    primary.push((1.0 + used.min(40.0), i));
                    continue;
                }
                let name_s = score(&a.name, &q);
                let id_tail = a.id.rsplit(".").next().unwrap_or(&a.id);
                let id_s = score(id_tail, &q);
                let direct = (name_s as f32).max(if id_s >= 80 { id_s as f32 * 0.85 } else { 0.0 });
                if direct > 0.0 {
                    primary.push((direct + used.min(40.0) * 0.25, i));
                } else {
                    let gen_s = score(&a.generic, &q);
                    if gen_s >= 80 {
                        generic_only.push((gen_s as f32 * 0.6 + used.min(40.0) * 0.15, i));
                    }
                }
            }
            let cmp = |a: &(f32, usize), b: &(f32, usize)| {
                b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(apps[a.1].name.cmp(&apps[b.1].name))
            };
            primary.sort_by(cmp);
            generic_only.sort_by(cmp);

            if !q.is_empty() && crate::calc::looks_like(&q) {
                out.extend(calc_item(&q));
            }
            let push_app = |out: &mut Vec<Item>, i: usize| {
                let a = &apps[i];
                out.push(Item {
                    kind: Kind::App(i),
                    name: a.name.clone(),
                    sub: if a.comment.is_empty() { a.generic.clone() } else { a.comment.clone() },
                    icon: a.icon.clone(),
                });
            };
            for (_, i) in primary.into_iter().take(160) {
                push_app(&mut out, i);
            }
            if group_folders && !self.float_order.is_empty() {
                let mut pool: Vec<(Option<String>, Item)> = out
                    .into_iter()
                    .map(|it| (float_item_key(&it, apps, &self.folders), it))
                    .collect();
                let mut ordered: Vec<Item> = Vec::with_capacity(pool.len());
                for key in &self.float_order {
                    if let Some(idx) = pool.iter().position(|(k, _)| k.as_deref() == Some(key.as_str())) {
                        ordered.push(pool.remove(idx).1);
                    }
                }
                for (_, it) in pool {
                    ordered.push(it);
                }
                out = ordered;
            }
            if !q.is_empty() {
                for (id, name, icon) in SYS {
                    if name.to_lowercase().starts_with(&q) || crate::i18n::tr(name).to_lowercase().starts_with(&q) {
                        out.push(Item {
                            kind: Kind::Sys(id),
                            name: name.to_string(),
                            sub: "система".into(),
                            icon: icon.to_string(),
                        });
                    }
                }
                for (_, i) in generic_only.into_iter().take(24) {
                    push_app(&mut out, i);
                }
                for w in wins.iter().filter(|w| score(&w.title, &q) >= 60 || score(&w.app_id, &q) >= 60).take(8) {
                    out.push(Item {
                        kind: Kind::Win(w.id),
                        name: w.title.clone(),
                        sub: crate::tf!("окно · {}", "window · {}", "janela · {}", w.app_id),
                        icon: w.app_id.clone(),
                    });
                }
                if q.chars().count() >= 3 {
                    for item in settings_items(&q, 80).into_iter().filter(|it| it.name.to_lowercase().contains(&q)).take(2) {
                        out.push(item);
                    }
                }
            }
        }
        /* quick_tab_filter */
        if self.quick && !self.clip && self.quick_tab != 0 && !self.is_web_list() {
            let fidx = self.quick_tab.min(QUICK_PILL_COUNT - 1);
            out = out
                .into_iter()
                .enumerate()
                .filter(|(idx, it)| notch_matches_filter(it, *idx, fidx))
                .map(|(_, it)| it)
                .collect();
        }
        self.items = out;
        self.cur = self.cur.min(self.items.len().saturating_sub(1));
    }
}

impl LState {
    /// строки для запроса с префиксом (= > / ?); None — префикса нет, обычный поиск
    fn prefixed(&self, q: &str) -> Option<Vec<Item>> {
        let raw_t = self.field.text.trim();
        if let Some((kw, rest)) = split_keyword(raw_t) {
            match kw {
                "wb" => {
                    if rest.is_empty() {
                        return Some(vec![Item {
                            kind: Kind::Web("https://duckduckgo.com/".into()),
                            name: "Search DuckDuckGo…".into(),
                            sub: "wb <query>  ·  default browser".into(),
                            icon: "ddg".into(),
                        }]);
                    }
                    let enc = pct_encode(rest);
                    let key = format!("wb:{}", rest.to_lowercase());
                    let mut items = vec![
                        Item {
                            kind: Kind::Web(format!("https://duckduckgo.com/?q={enc}")),
                            name: format!("DuckDuckGo: {rest}"),
                            sub: "Enter — open in default browser".into(),
                            icon: "ddg".into(),
                        },
                    ];
                    if self.web.0 == key {
                        for h in &self.web.1 {
                            items.push(Item {
                                kind: Kind::Web(h.url.clone()),
                                name: h.title.clone(),
                                sub: h.sub.clone(),
                                icon: h.icon.into(),
                            });
                        }
                    }
                    items.push(Item {
                        kind: Kind::Web(format!("https://lite.duckduckgo.com/lite/?q={enc}")),
                        name: format!("DuckDuckGo Lite (No-JS): {rest}"),
                        sub: "privacy-first lightweight search".into(),
                        icon: "ddg".into(),
                    });
                    return Some(items);
                }
                "wk" => {
                    if rest.is_empty() {
                        return Some(vec![Item {
                            kind: Kind::Web("https://en.wikipedia.org/".into()),
                            name: "Search Wikipedia…".into(),
                            sub: "wk <query>  ·  live encyclopedia results".into(),
                            icon: "wk".into(),
                        }]);
                    }
                    let key = format!("wk:{}", rest.to_lowercase());
                    let mut items: Vec<Item> = Vec::new();
                    if self.web.0 == key {
                        for h in &self.web.1 {
                            items.push(Item {
                                kind: Kind::Web(h.url.clone()),
                                name: h.title.clone(),
                                sub: h.sub.clone(),
                                icon: "wk".into(),
                            });
                        }
                    }
                    let enc = pct_encode(rest);
                    items.push(Item {
                        kind: Kind::Web(format!("https://en.wikipedia.org/w/index.php?search={enc}")),
                        name: format!("Wikipedia search: {rest}"),
                        sub: if self.web.0 == key {
                            "en.wikipedia.org".into()
                        } else {
                            "Searching Wikipedia… (Enter opens browser)".into()
                        },
                        icon: "wk".into(),
                    });
                    return Some(items);
                }
                "yt" | "ytm" | "ms" => {
                    let music_only = kw == "ytm" || kw == "ms";
                    if rest.is_empty() {
                        return Some(vec![Item {
                            kind: Kind::Web(if music_only {
                                "https://music.youtube.com/".into()
                            } else {
                                "https://www.youtube.com/".into()
                            }),
                            name: if music_only {
                                "Search YouTube Music…".into()
                            } else {
                                "Search YouTube videos & music…".into()
                            },
                            sub: "yt <query>  ·  live thumbnails".into(),
                            icon: "yt".into(),
                        }]);
                    }
                    let key = if music_only {
                        format!("ytm:{}", rest.to_lowercase())
                    } else {
                        format!("yt:{}", rest.to_lowercase())
                    };
                    let mut items: Vec<Item> = Vec::new();
                    if self.yt.0 == key {
                        for h in &self.yt.1 {
                            let tag = if h.music { "Music" } else { "Video" };
                            let sub = if h.channel.is_empty() {
                                format!("{tag} · {}", h.dur)
                            } else {
                                format!("{} · {} · {}", h.channel, h.dur, tag)
                            };
                            items.push(Item {
                                kind: Kind::Yt(h.id.clone()),
                                name: h.title.clone(),
                                sub,
                                icon: "yt".into(),
                            });
                        }
                    }
                    let enc = pct_encode(rest);
                    items.push(Item {
                        kind: Kind::Web(format!("https://www.youtube.com/results?search_query={enc}")),
                        name: format!("Open YouTube search: {rest}"),
                        sub: if self.yt.0 == key {
                            "browser search".into()
                        } else {
                            "Searching YouTube… (Enter opens browser)".into()
                        },
                        icon: "yt".into(),
                    });
                    items.push(Item {
                        kind: Kind::Web(format!("https://music.youtube.com/search?q={enc}")),
                        name: format!("Open YouTube Music: {rest}"),
                        sub: "music.youtube.com".into(),
                        icon: "yt".into(),
                    });
                    return Some(items);
                }
                _ => {}
            }
        }
        let mut c = q.chars();
        let p = c.next()?;
        let rest = c.as_str().trim();
        Some(match p {
            '=' => calc_item(q).into_iter().collect(),
            '>' if !rest.is_empty() => {
                // команду показываем как набрана (без нижнего регистра)
                let cmd = self.field.text.trim().trim_start_matches('>').trim().to_string();
                vec![Item { kind: Kind::Cmd(cmd.clone()), name: cmd, sub: "выполнить в терминале".into(), icon: "term".into() }]
            }
            '>' => vec![],
            '?' => settings_items(rest, 20),
            '/' => {
                if self.files.0 != rest {
                    return Some(vec![]);
                }
                self.files.1.iter().map(|f| {
                    let shown = yami_px::paths::pretty(f);
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    Item { kind: Kind::File(f.clone()), name, sub: shown, icon: if f.is_dir() { "folder".into() } else { "copy".into() } }
                }).collect()
            }
            _ => return None,
        })
    }
}

fn calc_item(q: &str) -> Option<Item> {
    let v = crate::calc::eval(q)?;
    let s = crate::calc::format(v);
    Some(Item { kind: Kind::Calc(s.clone()), name: format!("= {s}"), sub: "Enter — скопировать".into(), icon: "calc".into() })
}

/// вкладки настроек, подходящие к запросу: по названию (на обоих языках) и словам вкладки
fn settings_items(q: &str, min: i32) -> Vec<Item> {
    let mut hits: Vec<(i32, Item)> = vec![];
    for tb in crate::settings::tabs() {
        let (id, name, icon, words) = (&tb.id, tb.name, tb.icon, tb.find);
        let s = if q.is_empty() {
            1
        } else {
            score(name, q).max(score(crate::i18n::tr(name), q)).max(words.split(' ').map(|w| score(w, q)).max().unwrap_or(0))
        };
        if s >= min {
            hits.push((s, Item { kind: Kind::Setting(id), name: crate::tf!("настройки → {}", "settings → {}", "configurações → {}", crate::i18n::tr(name)), sub: String::new(), icon: icon.to_string() }));
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().map(|h| h.1).collect()
}

/// поиск файлов по имени в домашней папке: обход без скрытых папок, не глубже 8 уровней и не
/// больше 60 тысяч записей; результат — Msg::LFiles. Новый запрос гасит старый обход.
pub fn find_files(tx: Sender<Msg>, gen: Arc<AtomicU64>, q: String) {
    let my = gen.fetch_add(1, Ordering::Relaxed) + 1;
    if q.is_empty() {
        let _ = tx.send(Msg::LFiles(q, vec![]));
        return;
    }
    std::thread::spawn(move || {
        // чуть подождать: пока набирают слово, обходить диск незачем
        std::thread::sleep(std::time::Duration::from_millis(120));
        let ql = q.to_lowercase();
        let mut found: Vec<(i32, PathBuf)> = vec![];
        let mut stack = vec![(config::home(), 0u32)];
        let mut seen = 0u32;
        while let Some((dir, depth)) = stack.pop() {
            if gen.load(Ordering::Relaxed) != my {
                return;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                seen += 1;
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let s = score(&name, &ql);
                if s >= 60 {
                    found.push((s, e.path()));
                }
                // ссылки на папки не обходим: петли и чужие диски
                if depth < 8 && e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    stack.push((e.path(), depth + 1));
                }
            }
            if seen > 60_000 || found.len() > 400 {
                break;
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.as_os_str().len().cmp(&b.1.as_os_str().len())));
        if gen.load(Ordering::Relaxed) == my {
            let _ = tx.send(Msg::LFiles(q, found.into_iter().take(60).map(|f| f.1).collect()));
        }
    });
}


/// Strictly validate a YouTube video ID: exactly 11 ASCII chars from [A-Za-z0-9_-].
fn is_valid_yt_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Strictly validate an outbound HTTPS URL before handing it to xdg-open.
fn is_safe_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() <= 2048
        && !url.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

/// RFC 3986 percent-encoding for URL query values.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Strip control characters and collapse whitespace from untrusted remote strings.
fn clean_remote_text(s: &str, max_chars: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

/// Detect launcher keyword prefixes (`wb`, `yt`, `ytm`).
fn split_keyword(q: &str) -> Option<(&'static str, &str)> {
    let t = q.trim();
    if let Some(rest) = t.strip_prefix("wb").or_else(|| t.strip_prefix("WB")).or_else(|| t.strip_prefix("Wb")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("wb", rest.trim()));
        }
    }
    if let Some(rest) = t.strip_prefix("ms").or_else(|| t.strip_prefix("MS")).or_else(|| t.strip_prefix("Ms")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("ms", rest.trim()));
        }
    }
    if let Some(rest) = t.strip_prefix("ytm").or_else(|| t.strip_prefix("YTM")).or_else(|| t.strip_prefix("Ytm")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("ytm", rest.trim()));
        }
    }
    if let Some(rest) = t.strip_prefix("yt").or_else(|| t.strip_prefix("YT")).or_else(|| t.strip_prefix("Yt")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("yt", rest.trim()));
        }
    }
    if let Some(rest) = t.strip_prefix("wiki").or_else(|| t.strip_prefix("WIKI")).or_else(|| t.strip_prefix("Wiki")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("wk", rest.trim()));
        }
    }
    if let Some(rest) = t.strip_prefix("wk").or_else(|| t.strip_prefix("WK")).or_else(|| t.strip_prefix("Wk")) {
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(("wk", rest.trim()));
        }
    }
    None
}

#[allow(dead_code)]
fn is_prefixed_query(q: &str) -> bool {
    let t = q.trim();
    matches!(t.chars().next(), Some('=' | '>' | '/' | '?')) || split_keyword(t).is_some()
}

fn push_yt_renderer(vr: &serde_json::Map<String, serde_json::Value>, out: &mut Vec<YtHit>, music_hint: bool) {
    let id = vr.get("videoId").and_then(|x| x.as_str()).unwrap_or("");
    if !is_valid_yt_id(id) || out.iter().any(|h| h.id == id) { return; }
    let title = vr.get("title").and_then(|t| t.get("runs")).and_then(|r| r.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.get("text").and_then(|s| s.as_str())).collect::<Vec<_>>().join(""))
        .or_else(|| vr.get("title").and_then(|t| t.get("simpleText")).and_then(|s| s.as_str()).map(String::from))
        .unwrap_or_default();
    let title = clean_remote_text(&title, 110);
    if title.is_empty() { return; }
    let channel = vr.get("ownerText").or_else(|| vr.get("longBylineText"))
        .and_then(|o| o.get("runs")).and_then(|r| r.as_array()).and_then(|a| a.first())
        .and_then(|x| x.get("text")).and_then(|s| s.as_str()).map(|s| clean_remote_text(s, 48)).unwrap_or_default();
    let dur = vr.get("lengthText").and_then(|l| l.get("simpleText")).and_then(|s| s.as_str())
        .map(|s| clean_remote_text(s, 16)).unwrap_or_else(|| "LIVE".into());
    let is_music = music_hint || channel.ends_with("- Topic") || title.to_lowercase().contains("official audio") || title.to_lowercase().contains("official music");
    out.push(YtHit { id: id.to_string(), title, channel, dur, music: is_music });
}

/// Strictly walk YouTube primary search results in top-to-bottom relevance order.
fn collect_top_yt_videos(v: &serde_json::Value, out: &mut Vec<YtHit>, music_hint: bool) {
    if let Some(sections) = v.pointer("/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents").and_then(|x| x.as_array()) {
        for sec in sections {
            if let Some(items) = sec.pointer("/itemSectionRenderer/contents").and_then(|x| x.as_array()) {
                for item in items {
                    if out.len() >= 18 { return; }
                    if let Some(vr) = item.get("videoRenderer").and_then(|x| x.as_object()) {
                        push_yt_renderer(vr, out, music_hint);
                    }
                }
            }
        }
    }
    if out.len() < 15 {
        collect_yt_videos(v, out, music_hint);
    }
}

/// Extract `videoRenderer` entries recursively from YouTube's youtubei search JSON.
fn collect_yt_videos(v: &serde_json::Value, out: &mut Vec<YtHit>, music_hint: bool) {
    if out.len() >= 18 {
        return;
    }
    match v {
        serde_json::Value::Object(map) => {
            if let Some(vr) = map.get("videoRenderer").and_then(|x| x.as_object()) {
                let id = vr.get("videoId").and_then(|x| x.as_str()).unwrap_or("");
                if is_valid_yt_id(id) && !out.iter().any(|h| h.id == id) {
                    let title = vr
                        .get("title")
                        .and_then(|t| t.get("runs"))
                        .and_then(|r| r.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.get("text").and_then(|s| s.as_str()))
                                .collect::<Vec<_>>()
                                .join("")
                        })
                        .or_else(|| vr.get("title").and_then(|t| t.get("simpleText")).and_then(|s| s.as_str()).map(String::from))
                        .unwrap_or_default();
                    let title = clean_remote_text(&title, 110);
                    if !title.is_empty() {
                        let channel = vr
                            .get("ownerText")
                            .or_else(|| vr.get("longBylineText"))
                            .and_then(|o| o.get("runs"))
                            .and_then(|r| r.as_array())
                            .and_then(|a| a.first())
                            .and_then(|x| x.get("text"))
                            .and_then(|s| s.as_str())
                            .map(|s| clean_remote_text(s, 48))
                            .unwrap_or_default();
                        let dur = vr
                            .get("lengthText")
                            .and_then(|l| l.get("simpleText"))
                            .and_then(|s| s.as_str())
                            .map(|s| clean_remote_text(s, 16))
                            .unwrap_or_else(|| "LIVE".into());
                        let is_music = music_hint
                            || channel.ends_with("- Topic")
                            || title.to_lowercase().contains("official audio")
                            || title.to_lowercase().contains("official music");
                        out.push(YtHit {
                            id: id.to_string(),
                            title,
                            channel,
                            dur,
                            music: is_music,
                        });
                    }
                }
            }
            for val in map.values() {
                if out.len() >= 18 {
                    break;
                }
                collect_yt_videos(val, out, music_hint);
            }
        }
        serde_json::Value::Array(arr) => {
            for val in arr {
                if out.len() >= 18 {
                    break;
                }
                collect_yt_videos(val, out, music_hint);
            }
        }
        _ => {}
    }
}

/// Strip solid near-black letterbox/pillarbox bars (e.g. YouTube `hqdefault.jpg` 4:3 padding)
/// before aspect-preserving scaling so thumbnails never show ugly black bars or cropped titles.
fn trim_letterbox_bars(d: &image::DynamicImage) -> image::DynamicImage {
    let rgba = d.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w < 32 || h < 32 {
        return d.clone();
    }
    let is_dark_row = |y: u32| -> bool {
        let mut dark = 0u32;
        let step = (w / 40).max(1);
        let mut cnt = 0u32;
        let mut x = 0u32;
        while x < w {
            let p = rgba.get_pixel(x, y).0;
            if p[0] <= 20 && p[1] <= 20 && p[2] <= 20 {
                dark += 1;
            }
            cnt += 1;
            x += step;
        }
        cnt > 0 && dark * 100 >= cnt * 94
    };
    let is_dark_col = |x: u32, y0: u32, y1: u32| -> bool {
        let mut dark = 0u32;
        let span = y1.saturating_sub(y0);
        let step = (span / 32).max(1);
        let mut cnt = 0u32;
        let mut y = y0;
        while y < y1 {
            let p = rgba.get_pixel(x, y).0;
            if p[0] <= 20 && p[1] <= 20 && p[2] <= 20 {
                dark += 1;
            }
            cnt += 1;
            y += step;
        }
        cnt > 0 && dark * 100 >= cnt * 94
    };

    let max_v = (h as f32 * 0.28) as u32;
    let mut top = 0u32;
    while top < max_v && is_dark_row(top) {
        top += 1;
    }
    let mut bot = h;
    while bot > h - max_v && is_dark_row(bot - 1) {
        bot -= 1;
    }
    if bot <= top + 24 {
        top = 0;
        bot = h;
    }

    let max_h = (w as f32 * 0.28) as u32;
    let mut left = 0u32;
    while left < max_h && is_dark_col(left, top, bot) {
        left += 1;
    }
    let mut right = w;
    while right > w - max_h && is_dark_col(right - 1, top, bot) {
        right -= 1;
    }
    if right <= left + 24 {
        left = 0;
        right = w;
    }

    // Trim 2px safety margin on detected bars to kill JPEG ringing at bar borders
    if top > 0 && top + 2 < bot { top += 2; }
    if bot < h && bot > top + 2 { bot -= 2; }
    if left > 0 && left + 2 < right { left += 2; }
    if right < w && right > left + 2 { right -= 2; }

    if top > 0 || bot < h || left > 0 || right < w {
        d.crop_imm(left, top, right - left, bot - top)
    } else {
        d.clone()
    }
}

/// Security-first YouTube search + RAM-only thumbnail loader.
pub fn search_youtube(tx: Sender<Msg>, gen: Arc<AtomicU64>, q: String, music_only: bool) {
    let my = gen.fetch_add(1, Ordering::Relaxed) + 1;
    let key = if music_only { format!("ytm:{q}") } else { format!("yt:{q}") };
    if q.is_empty() {
        let _ = tx.send(Msg::LYt(key, vec![]));
        return;
    }
    let _ = std::thread::Builder::new().name("yt-search".into()).spawn(move || {
        use std::io::Write;
        std::thread::sleep(std::time::Duration::from_millis(260));
        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let search_q = if music_only { format!("{q} music") } else { q.clone() };
        let body = serde_json::json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20261001.00.00",
                    "hl": "en",
                    "gl": "US"
                }
            },
            "query": search_q
        })
        .to_string();

        let mut cmd = crate::proc::curl(7, 2_500_000);
        cmd.args([
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            "https://www.youtube.com/youtubei/v1/search",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());

        let mut hits: Vec<YtHit> = Vec::new();
        if let Ok(mut child) = cmd.spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(body.as_bytes());
            }
            if let Ok(out) = child.wait_with_output() {
                if gen.load(Ordering::Relaxed) != my {
                    return;
                }
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    collect_top_yt_videos(&val, &mut hits, music_only);
                }
            }
        }
        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let thumb_ids: Vec<String> = hits.iter().map(|h| h.id.clone()).collect();
        if tx.send(Msg::LYt(key, hits)).is_err() {
            return;
        }
        for id in thumb_ids {
            if gen.load(Ordering::Relaxed) != my {
                break;
            }
            if !is_valid_yt_id(&id) {
                continue;
            }
            let url = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
            let data = crate::proc::curl(5, 262_144)
                .args(["-f", &url])
                .output()
                .map(|o| if o.status.success() { o.stdout } else { vec![] })
                .unwrap_or_default();
            if gen.load(Ordering::Relaxed) != my {
                break;
            }
            let img = (!data.is_empty() && mime_of(&data).0.starts_with("image/"))
                .then(|| crate::icons::decode(&data, crate::icons::MAX_DECODE))
                .flatten()
                .map(|d| {
                    let clean = trim_letterbox_bars(&d);
                    crate::icons::from_rgba(&clean.thumbnail(PREV_TW as u32, PREV_TH as u32).to_rgba8())
                });
            drop(data);
            if tx.send(Msg::ClipThumb(format!("yt:{id}"), img)).is_err() {
                break;
            }
        }
        yami_px::trim_heap();
    });
}

/// Crisp custom DuckDuckGo (`wb`) pixel badge icon (20x20).
fn draw_ddg_icon(ui: &mut Ui, x: i32, cy: i32) {
    use crate::gfx::C;
    let y = cy - 10;
    let orange = C::hex(0xDE5833);
    let rim = C::hex(0xB43D1D);
    let white = C::hex(0xFFFFFF);
    let bill = C::hex(0xF7C631);
    let green = C::hex(0x52A85A);
    let ink = C::hex(0x231F20);
    ui.cv.fill(R::new(x + 2, y, 16, 20), rim);
    ui.cv.fill(R::new(x, y + 2, 20, 16), rim);
    ui.cv.fill(R::new(x + 2, y + 1, 16, 18), orange);
    ui.cv.fill(R::new(x + 1, y + 2, 18, 16), orange);
    ui.cv.fill(R::new(x + 6, y + 4, 7, 7), white);
    ui.cv.fill(R::new(x + 5, y + 5, 9, 5), white);
    ui.cv.fill(R::new(x + 6, y + 11, 6, 5), white);
    ui.cv.fill(R::new(x + 5, y + 13, 8, 4), white);
    ui.cv.fill(R::new(x + 10, y + 6, 2, 2), ink);
    ui.cv.fill(R::new(x + 13, y + 8, 5, 2), bill);
    ui.cv.fill(R::new(x + 12, y + 9, 5, 2), bill);
    ui.cv.fill(R::new(x + 6, y + 14, 2, 3), green);
    ui.cv.fill(R::new(x + 8, y + 15, 2, 1), green);
    ui.cv.fill(R::new(x + 10, y + 14, 2, 3), green);
}

/// Crisp custom YouTube (`yt`) pixel badge icon (22x16).
fn draw_yt_icon(ui: &mut Ui, x: i32, cy: i32) {
    use crate::gfx::C;
    let y = cy - 8;
    let red = C::hex(0xFF0033);
    let rim = C::hex(0xB80024);
    let white = C::hex(0xFFFFFF);
    ui.cv.fill(R::new(x + 2, y, 18, 16), rim);
    ui.cv.fill(R::new(x, y + 2, 22, 12), rim);
    ui.cv.fill(R::new(x + 2, y + 1, 18, 14), red);
    ui.cv.fill(R::new(x + 1, y + 2, 20, 12), red);
    ui.cv.fill(R::new(x + 9, y + 4, 2, 8), white);
    ui.cv.fill(R::new(x + 11, y + 5, 2, 6), white);
    ui.cv.fill(R::new(x + 13, y + 6, 2, 4), white);
    ui.cv.fill(R::new(x + 15, y + 7, 1, 2), white);
}


/// Security-first DuckDuckGo autocomplete (`wb`) and Wikipedia OpenSearch (`wk`/`wiki`).
pub fn search_web_suggestions(tx: Sender<Msg>, gen: Arc<AtomicU64>, kw: &'static str, q: String) {
    let my = gen.fetch_add(1, Ordering::Relaxed) + 1;
    let key = format!("{kw}:{q}");
    if q.is_empty() {
        let _ = tx.send(Msg::LWeb(key, vec![]));
        return;
    }
    let _ = std::thread::Builder::new().name("web-suggest".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let mut hits: Vec<WebHit> = Vec::new();
        if kw == "wb" {
            let out = crate::proc::curl_get(
                4,
                131_072,
                "https://duckduckgo.com/ac/",
                &[("q", q.clone()), ("type", "list".into())],
            )
            .output();
            if gen.load(Ordering::Relaxed) != my {
                return;
            }
            if let Ok(o) = out {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                    if let Some(arr) = val.get(1).and_then(|v| v.as_array()) {
                        for item in arr.iter().take(8) {
                            if let Some(s) = item.as_str() {
                                let title = clean_remote_text(s, 100);
                                if !title.is_empty() && !title.eq_ignore_ascii_case(&q) {
                                    let enc = pct_encode(&title);
                                    hits.push(WebHit {
                                        title,
                                        sub: "DuckDuckGo suggestion".into(),
                                        url: format!("https://duckduckgo.com/?q={enc}"),
                                        icon: "ddg",
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if kw == "wk" {
            let out = crate::proc::curl_get(
                5,
                262_144,
                "https://en.wikipedia.org/w/api.php",
                &[
                    ("action", "opensearch".into()),
                    ("search", q.clone()),
                    ("limit", "8".into()),
                    ("namespace", "0".into()),
                    ("format", "json".into()),
                ],
            )
            .output();
            if gen.load(Ordering::Relaxed) != my {
                return;
            }
            if let Ok(o) = out {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                    let titles = val.get(1).and_then(|v| v.as_array());
                    let descs = val.get(2).and_then(|v| v.as_array());
                    let urls = val.get(3).and_then(|v| v.as_array());
                    if let (Some(ts), Some(us)) = (titles, urls) {
                        for (i, t) in ts.iter().enumerate().take(8) {
                            let title = t.as_str().map(|s| clean_remote_text(s, 96)).unwrap_or_default();
                            let url = us.get(i).and_then(|u| u.as_str()).unwrap_or("");
                            let desc = descs
                                .and_then(|d| d.get(i))
                                .and_then(|s| s.as_str())
                                .map(|s| clean_remote_text(s, 96))
                                .unwrap_or_default();
                            if !title.is_empty() && is_safe_https_url(url) && url.starts_with("https://en.wikipedia.org/") {
                                hits.push(WebHit {
                                    title,
                                    sub: if desc.is_empty() { "Wikipedia article".into() } else { desc },
                                    url: url.to_string(),
                                    icon: "wk",
                                });
                            }
                        }
                    }
                }
            }
        }
        if gen.load(Ordering::Relaxed) == my {
            let _ = tx.send(Msg::LWeb(key, hits));
        }
    });
}

/// Crisp custom Wikipedia (`wk`) pixel badge icon (20x20).
fn draw_wiki_icon(ui: &mut Ui, x: i32, cy: i32) {
    use crate::gfx::C;
    let y = cy - 10;
    let bg = C::hex(0xF5F5F5);
    let rim = C::hex(0xA2A9B1);
    let ink = C::hex(0x202122);
    ui.cv.fill(R::new(x + 2, y, 16, 20), rim);
    ui.cv.fill(R::new(x, y + 2, 20, 16), rim);
    ui.cv.fill(R::new(x + 2, y + 1, 16, 18), bg);
    ui.cv.fill(R::new(x + 1, y + 2, 18, 16), bg);
    // Crisp serif-style pixel 'W'
    ui.cv.fill(R::new(x + 3, y + 5, 2, 7), ink);
    ui.cv.fill(R::new(x + 5, y + 11, 2, 4), ink);
    ui.cv.fill(R::new(x + 7, y + 8, 2, 5), ink);
    ui.cv.fill(R::new(x + 9, y + 6, 2, 4), ink);
    ui.cv.fill(R::new(x + 11, y + 8, 2, 5), ink);
    ui.cv.fill(R::new(x + 13, y + 11, 2, 4), ink);
    ui.cv.fill(R::new(x + 15, y + 5, 2, 7), ink);
}

fn draw_kw_badge(ui: &mut Ui, kw: &str, badge: R) {
    let t = ui.t;
    ui.cv.pxbox(badge, &BoxStyle::new(t.surface_hi, t.border).bevel(true));
    match kw {
        "wb" => draw_ddg_icon(ui, badge.x + (badge.w - 20) / 2, badge.y + badge.h / 2),
        "wk" => draw_wiki_icon(ui, badge.x + (badge.w - 20) / 2, badge.y + badge.h / 2),
        "ms" => { ui.cv.text_center(ui.f, PX, badge, "♪", crate::gfx::C::hex(0xFF94B8)); }
        _ => draw_yt_icon(ui, badge.x + (badge.w - 22) / 2, badge.y + badge.h / 2),
    }
}

/// Shared results renderer for `wb`, `yt`, `ytm`, and `wk` inside Floating & Drawer layouts.
fn draw_keyword_results(ui: &mut Ui, st: &State, area: R, framed: bool) {
    let t = ui.t;
    let l = &st.launcher;
    if framed {
        ui.cv.pxbox(area, &BoxStyle::new(t.glass_bg(), t.border).bevel(true).shadow(6));
    }
    let inner = area.inset(if framed { 12 } else { 4 });
    if framed && l.is_yt_list() && inner.w >= 700 {
        draw_floating_yt_showcase(ui, st, inner);
        return;
    }
    let active_kw = split_keyword(&l.field.text).map(|(k, _)| k).unwrap_or("wb");
    let show_pane = inner.w >= 460;
    let pane_w = if show_pane { (inner.w * 36 / 100).clamp(240, 440) } else { 0 };
    let list_area = if show_pane {
        let la = R::new(inner.x, inner.y, (inner.w - pane_w - 10).max(180), inner.h);
        let pane_r = R::new(la.right() + 10, inner.y, pane_w, inner.h);
        draw_detail_pane(ui, st, pane_r, active_kw);
        la
    } else {
        inner
    };
    let yt_list = l.is_yt_list();
    let row_h = if yt_list { YT_ROW } else { 34 };
    let rows = (list_area.h / row_h).max(1) as usize;
    let scroll = l.scroll.min(l.items.len().saturating_sub(rows));

    ui.cv.push_clip(list_area);
    for (vi, it) in l.items.iter().enumerate().skip(scroll).take(rows + 1) {
        let r = R::new(list_area.x, list_area.y + (vi - scroll) as i32 * row_h, list_area.w, row_h);
        let cur = vi == l.cur;
        let hov = ui.hover(r);
        if cur || hov {
            ui.cv.pxbox(
                R::new(r.x, r.y, r.w, r.h - 2),
                &BoxStyle::new(if cur { t.selection.alpha(0.88) } else { t.glass_panel() }, if cur { t.red } else { t.border }).bevel(cur),
            );
        }
        if cur {
            ui.cv.fill(R::new(r.x, r.y + 2, 2, r.h - 6), t.ember);
        }
        ui.zone(r, Act::LRun(vi), Cur::Pointer);

        let mut x = r.x + 10;
        let cy = r.y + (r.h - 2) / 2;
        match &it.kind {
            Kind::Web(_) => {
                match it.icon.as_str() {
                    "ddg" => draw_ddg_icon(ui, x, cy),
                    "wk" => draw_wiki_icon(ui, x, cy),
                    _ => draw_yt_icon(ui, x, cy),
                }
                x += 30;
            }
            Kind::Yt(id) => {
                let b = R::new(x, cy - YT_TH / 2 - 1, YT_TW + 2, YT_TH + 2);
                ui.cv.fill(b, if cur { t.ember } else { t.border });
                let tk = format!("yt:{id}");
                match l.thumbs.get(&tk) {
                    Some(Some(img)) => ui.cv.image_scaled(img, R::new(b.x + 1, b.y + 1, YT_TW, YT_TH), 1.0),
                    _ => {
                        ui.cv.fill(R::new(b.x + 1, b.y + 1, YT_TW, YT_TH), t.surface);
                        draw_yt_icon(ui, b.x + (b.w - 22) / 2, b.y + b.h / 2);
                    }
                }
                x += YT_TW + 12;
            }
            _ => {}
        }

        let nc = if cur { t.text_hi } else { t.text };
        let sc = if cur { t.text } else { t.text_faint };
        let is_win = matches!(it.kind, Kind::Win(_));
        let win_pw = if is_win { ui.f.width(PX, "WINDOW") + 12 } else { 0 };
        if is_win {
            let pr = R::new(r.right() - win_pw - 10, r.y + (r.h - 18) / 2, win_pw, 18);
            ui.cv.rounded_fill(pr, 4, if cur { t.ember.alpha(0.22) } else { t.surface_hi });
            ui.cv.rounded_outline(pr, 4, 1, if cur { t.ember } else { t.border });
            ui.cv.text_center(ui.f, PX, pr, "WINDOW", if cur { t.text_hi } else { t.text });
        }
        let right_pad = if is_win { win_pw + 18 } else { 14 };
        let text_w = (r.right() - x - right_pad).max(60);
        if matches!(it.kind, Kind::Yt(_)) {
            ui.cv.text_in(ui.f, PX, R::new(x, r.y + 6, text_w, 18), &it.name, nc);
            if !it.sub.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(x, r.y + 24, text_w, 16), &it.sub, sc);
            }
        } else if show_pane {
            ui.cv.text_in(ui.f, PX, R::new(x, r.y + 2, text_w, 16), &it.name, nc);
            if !it.sub.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(x, r.y + 18, text_w, 14), &it.sub, sc);
            }
        } else {
            let nw = ui.f.width(PX, &it.name).min((text_w * 58 / 100).max(120));
            ui.cv.text_in(ui.f, PX, R::new(x, r.y, nw, r.h - 2), &it.name, nc);
            if !it.sub.is_empty() {
                let sx = x + nw + 12;
                let sw = (r.right() - sx - right_pad).max(20);
                ui.cv.text_in(ui.f, PX, R::new(sx, r.y, sw, r.h - 2), &it.sub, sc);
            }
        }
    }
    ui.cv.pop_clip();
}


const PREV_TW: i32 = 360;
const PREV_TH: i32 = 360;

struct PreviewAudioState {
    child: Option<std::process::Child>,
    playing_id: Option<String>,
}

fn preview_audio_mtx() -> &'static std::sync::Mutex<PreviewAudioState> {
    static ST: std::sync::OnceLock<std::sync::Mutex<PreviewAudioState>> = std::sync::OnceLock::new();
    ST.get_or_init(|| std::sync::Mutex::new(PreviewAudioState { child: None, playing_id: None }))
}

/// Stop any active `Space` audio preview immediately and reap the child process.
pub fn stop_yt_preview() {
    let mut st = preview_audio_mtx().lock().unwrap();
    if let Some(mut ch) = st.child.take() {
        let _ = ch.kill();
        let _ = ch.wait();
    }
    st.playing_id = None;
}

/// Toggle audio-only preview playback for a validated 11-char YouTube ID via Spacebar.
pub fn toggle_yt_audio_preview(id: &str, music_mode: bool) -> Option<String> {
    if !is_valid_yt_id(id) {
        return None;
    }
    let mut st = preview_audio_mtx().lock().unwrap();
    if let Some(mut ch) = st.child.take() {
        let _ = ch.kill();
        let _ = ch.wait();
    }
    if st.playing_id.as_deref() == Some(id) {
        st.playing_id = None;
        return None;
    }
    st.playing_id = None;
    let url = if music_mode {
        format!("https://music.youtube.com/watch?v={id}")
    } else {
        format!("https://www.youtube.com/watch?v={id}")
    };

    let mut cmd = if crate::proc::have("mpv") {
        let mut c = std::process::Command::new("mpv");
        c.args([
            "--no-video",
            "--really-quiet",
            "--ytdl-format=bestaudio[ext=m4a]/bestaudio/best",
            &url,
        ]);
        c
    } else if crate::proc::have("yt-dlp") && crate::proc::have("ffplay") {
        let mut c = std::process::Command::new("sh");
        c.args([
            "-c",
            "exec ffplay -nodisp -autoexit -loglevel quiet \"$(yt-dlp -f 'bestaudio[ext=m4a]/bestaudio/best' -g \"$1\")\"",
            "_",
            &url,
        ]);
        c
    } else {
        return None;
    };

    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::proc::owned(&mut cmd);

    if let Ok(child) = cmd.spawn() {
        st.child = Some(child);
        st.playing_id = Some(id.to_string());
        Some(id.to_string())
    } else {
        None
    }
}

/// Fetch rich summary + portrait/album thumbnail for the selected item (`wb` or `wk`).
pub fn fetch_rich_preview(
    tx: Sender<Msg>,
    gen: Arc<AtomicU64>,
    key: String,
    kind_tag: &'static str,
    title_or_q: String,
    url: String,
) {
    let my = gen.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = std::thread::Builder::new().name("rich-preview".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let mut detail = RichPreview {
            title: clean_remote_text(&title_or_q, 96),
            subtitle: if kind_tag == "wk" {
                "Wikipedia".into()
            } else {
                "DuckDuckGo".into()
            },
            extract: String::new(),
            url: url.clone(),
        };
        let mut thumb_url: Option<String> = None;

        if kind_tag == "wk" {
            let slug = url
                .split("/wiki/")
                .nth(1)
                .map(|s| s.split('#').next().unwrap_or(s).split('?').next().unwrap_or(s))
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| pct_encode(&title_or_q));
            let api_url = format!("https://en.wikipedia.org/api/rest_v1/page/summary/{slug}");
            if let Ok(o) = crate::proc::curl(5, 262_144).args(["-f", &api_url]).output() {
                if gen.load(Ordering::Relaxed) != my {
                    return;
                }
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                    if let Some(t) = v.get("title").and_then(|x| x.as_str()) {
                        let ct = clean_remote_text(t, 96);
                        if !ct.is_empty() {
                            detail.title = ct;
                        }
                    }
                    if let Some(desc) = v.get("description").and_then(|x| x.as_str()) {
                        let cd = clean_remote_text(desc, 64);
                        if !cd.is_empty() {
                            detail.subtitle = cd;
                        }
                    }
                    if let Some(ex) = v.get("extract").and_then(|x| x.as_str()) {
                        detail.extract = clean_remote_text(ex, 420);
                    }
                    if let Some(src) = v
                        .get("thumbnail")
                        .and_then(|t| t.get("source"))
                        .and_then(|s| s.as_str())
                    {
                        if is_safe_https_url(src) {
                            thumb_url = Some(src.to_string());
                        }
                    }
                }
            }
        } else if kind_tag == "wb" {
            let query = title_or_q
                .strip_prefix("DuckDuckGo: ")
                .or_else(|| title_or_q.strip_prefix("DuckDuckGo Lite (No-JS): "))
                .unwrap_or(&title_or_q)
                .to_string();
            if let Ok(o) = crate::proc::curl_get(
                5,
                262_144,
                "https://api.duckduckgo.com/",
                &[
                    ("q", query),
                    ("format", "json".into()),
                    ("no_redirect", "1".into()),
                    ("no_html", "1".into()),
                    ("skip_disambig", "1".into()),
                ],
            )
            .output()
            {
                if gen.load(Ordering::Relaxed) != my {
                    return;
                }
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                    if let Some(h) = v.get("Heading").and_then(|x| x.as_str()) {
                        let ch = clean_remote_text(h, 96);
                        if !ch.is_empty() {
                            detail.title = ch;
                        }
                    }
                    if let Some(ab) = v.get("AbstractText").and_then(|x| x.as_str()) {
                        detail.extract = clean_remote_text(ab, 400);
                    }
                    if let Some(img) = v.get("Image").and_then(|x| x.as_str()) {
                        let full = if img.starts_with("https://") {
                            Some(img.to_string())
                        } else if img.starts_with('/') {
                            Some(format!("https://duckduckgo.com{img}"))
                        } else {
                            None
                        };
                        if let Some(u) = full {
                            if is_safe_https_url(&u) {
                                thumb_url = Some(u);
                            }
                        }
                    }
                }
            }
        }

        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let _ = tx.send(Msg::LPreview(key.clone(), detail));

        if let Some(u) = thumb_url {
            if let Ok(o) = crate::proc::curl(5, 393_216).args(["-f", &u]).output() {
                if gen.load(Ordering::Relaxed) != my {
                    return;
                }
                let data = if o.status.success() { o.stdout } else { vec![] };
                let img = (!data.is_empty() && mime_of(&data).0.starts_with("image/"))
                    .then(|| crate::icons::decode(&data, crate::icons::MAX_DECODE))
                    .flatten()
                    .map(|d| {
                        let clean = trim_letterbox_bars(&d);
                        crate::icons::from_rgba(&clean.thumbnail(PREV_TW as u32, PREV_TH as u32).to_rgba8())
                    });
                drop(data);
                if gen.load(Ordering::Relaxed) == my {
                    let _ = tx.send(Msg::ClipThumb(format!("prev:{key}"), img));
                }
                yami_px::trim_heap();
            }
        }
    });
}

fn pthumb_k_has_img(l: &LState, k: &str) -> bool {
    matches!(l.thumbs.get(k), Some(Some(_)))
}


fn draw_marquee_centered(ui: &mut Ui, r: R, txt: &str, col: crate::gfx::C) {
    let tw = ui.f.width(PX, txt);
    if tw <= r.w {
        ui.cv.text_center(ui.f, PX, r, txt, col);
        return;
    }
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let gap = 40;
    let cycle = (tw + gap).max(1);
    let ms = T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as i32;
    let step = (ms / 28) % (cycle + 42);
    let off = (step - 42).max(0);
    ui.cv.push_clip(r);
    ui.cv.text_in(ui.f, PX, R::new(r.x - off, r.y, tw + 8, r.h), txt, col);
    ui.cv.text_in(ui.f, PX, R::new(r.x - off + cycle, r.y, tw + 8, r.h), txt, col);
    ui.cv.pop_clip();
}

fn draw_floating_yt_showcase(ui: &mut Ui, st: &State, inner: R) {
    let t = ui.t;
    let l = &st.launcher;
    let pane_w = (inner.w * 30 / 100).clamp(300, 460);
    let grid_r = R::new(inner.x, inner.y, (inner.w - pane_w - 14).max(300), inner.h);
    let pane_r = R::new(grid_r.right() + 14, inner.y, pane_w, inner.h);

    // Left: mouse-first album card grid
    let cols: i32 = if grid_r.w >= 1040 { 5 } else if grid_r.w >= 760 { 4 } else { 3 };
    let gap = 10;
    let card_w = (grid_r.w - gap * (cols - 1)) / cols;
    let thumb_s = (card_w - 16).clamp(96, 200);
    let card_h = thumb_s + 54;
    let vis_rows = ((grid_r.h + gap) / (card_h + gap)).max(1) as usize;
    let cur_row = l.cur / cols as usize;
    let start_row = cur_row.saturating_sub(vis_rows.saturating_sub(1));
    let start_idx = start_row * cols as usize;
    let max_cards = vis_rows * cols as usize;

    ui.cv.push_clip(grid_r);
    for (k, (vi, it)) in l.items.iter().enumerate().skip(start_idx).take(max_cards).enumerate() {
        let col = (k as i32) % cols;
        let row = (k as i32) / cols;
        let card = R::new(grid_r.x + col * (card_w + gap), grid_r.y + row * (card_h + gap), card_w, card_h);
        if card.y > grid_r.bottom() { break; }
        let cur = vi == l.cur;
        let hov = ui.hover(card);
        let bg = if cur { t.selection.alpha(0.88) } else if hov { t.glass_panel() } else { t.bg.alpha((t.glass * 0.72).clamp(0.32, 0.72)) };
        let bd = if cur { t.ember } else if hov { t.border } else { t.border.alpha(0.55) };
        ui.cv.pxbox(card, &BoxStyle::new(bg, bd).bevel(cur));
        ui.zone(card, Act::LSelect(vi), Cur::Pointer);

        let tr = R::new(card.x + (card.w - thumb_s) / 2, card.y + 8, thumb_s, thumb_s);
        ui.cv.pxbox(tr, &BoxStyle::new(t.surface, if cur { t.ember } else { t.border }).bevel(true));
        match &it.kind {
            Kind::Yt(id) => {
                let tk = format!("yt:{id}");
                if let Some(Some(img)) = l.thumbs.get(&tk) {
                    ui.cv.image_scaled(img, tr.inset(2), 1.0);
                } else {
                    draw_yt_icon(ui, tr.x + tr.w / 2 - 11, tr.cy());
                }
            }
            _ => draw_yt_icon(ui, tr.x + tr.w / 2 - 11, tr.cy()),
        }
        let nc = if cur { t.text_hi } else { t.text };
        let title_r = R::new(card.x + 8, tr.bottom() + 6, card.w - 16, 17);
        if cur {
            draw_marquee_centered(ui, title_r, &it.name, nc);
        } else {
            ui.cv.text_center(ui.f, PX, title_r, &it.name, nc);
        }
        if !it.sub.is_empty() {
            ui.cv.text_center(ui.f, PX, R::new(card.x + 8, tr.bottom() + 24, card.w - 16, 15), &it.sub, t.text_dim);
        }
    }
    ui.cv.pop_clip();

    // Cozy Companion Lounge Strip in the open space below the card rows
    let used_h = vis_rows as i32 * (card_h + gap) - gap;
    let rem_h = grid_r.h - used_h;
    if rem_h >= 58 {
        let bar_h = (rem_h - 10).clamp(52, 74);
        let bar_y = grid_r.bottom() - bar_h;
        let bar_r = R::new(grid_r.x, bar_y, grid_r.w, bar_h);
        let pink = crate::gfx::C::hex(0xF4A7BE);
        ui.cv.pxbox(bar_r, &BoxStyle::new(t.glass_panel(), t.border).bevel(true));
        let bi = bar_r.inset(10);

        // Mini cover art or sakura music badge
        let cov_s = (bi.h).clamp(32, 52);
        let cov_r = R::new(bi.x, bi.y + (bi.h - cov_s) / 2, cov_s, cov_s);
        ui.cv.pxbox(cov_r, &BoxStyle::new(t.bg.alpha(0.75), if st.media.playing() { pink } else { t.border }).bevel(true));
        if let Some(Some(img)) = st.art.get(&st.media.art) {
            ui.cv.image_scaled(img.as_ref(), cov_r.inset(2), 1.0);
        } else {
            ui.cv.text_center(ui.f, PX, cov_r, "♪", pink);
        }

        // Right-side clickable transport pills (Prev / Play-Pause / Next)
        let bw = 34;
        let bh = 28;
        let by = bi.y + (bi.h - bh) / 2;
        let b_next = R::new(bi.right() - bw, by, bw, bh);
        let b_play = R::new(b_next.x - bw - 6, by, bw, bh);
        let b_prev = R::new(b_play.x - bw - 6, by, bw, bh);
        for (br, ic, act) in [
            (b_prev, "prev", Act::MediaPrev),
            (b_play, if st.media.playing() { "pause" } else { "play" }, Act::MediaPlay),
            (b_next, "next", Act::MediaNext),
        ] {
            let hv = ui.hover(br);
            ui.cv.pxbox(br, &BoxStyle::new(if hv { t.selection } else { t.surface.alpha(0.85) }, if hv { pink } else { t.border }).bevel(hv));
            let col = if hv { t.text_hi } else { t.text };
            ui.cv.icon(ic, br.x + (br.w - 14) / 2, br.y + (br.h - 14) / 2, 2, col);
            ui.zone(br, act, Cur::Pointer);
        }

        // Subtle animated mini equalizer bars next to transport controls
        let eq_w = 108;
        let eq_r = R::new(b_prev.x - eq_w - 16, bi.y + 4, eq_w, (bi.h - 8).max(16));
        if eq_r.x > cov_r.right() + 140 {
            let bars = 14;
            let bw_eq = 4;
            let bgap = 3;
            let phase = st.started.elapsed().as_secs_f32();
            for i in 0..bars {
                let lvl = if st.media.playing() && !st.viz.is_empty() {
                    st.viz[i % st.viz.len()].clamp(0.12, 1.0)
                } else if st.media.playing() {
                    ((phase * 4.5 + i as f32 * 0.55).sin() * 0.35 + 0.52).clamp(0.15, 0.95)
                } else {
                    ((phase * 1.6 + i as f32 * 0.45).sin() * 0.12 + 0.22).clamp(0.12, 0.38)
                };
                let bh_eq = ((eq_r.h as f32 * lvl).round() as i32).max(3);
                let col = if i % 2 == 0 { pink.alpha(0.82) } else { t.ember.alpha(0.82) };
                ui.cv.fill(R::new(eq_r.x + i as i32 * (bw_eq + bgap), eq_r.bottom() - bh_eq, bw_eq, bh_eq), col);
            }
        }

        // Now Playing title/artist or friendly companion guide
        let tx = cov_r.right() + 12;
        let right_lim = if eq_r.x > cov_r.right() + 140 { eq_r.x - 12 } else { b_prev.x - 12 };
        let tw = (right_lim - tx).max(80);
        let pkey = crate::keys::preview_key(&st.set);
        let pkey_s = if pkey.is_empty() { "Preview" } else { pkey.as_str() };
        if !st.media.title.is_empty() {
            let status_dot = if st.media.playing() { "● NOW PLAYING" } else { "○ PAUSED" };
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 2, tw, 15), &format!("{status_dot}  ·  {}", st.media.title), t.text_hi);
            let sub = if st.media.artist.is_empty() { format!("Ctrl+Space: play selected in Sonora · {pkey_s}: preview") } else { format!("{}  ·  Ctrl+Space plays in Sonora", st.media.artist) };
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 20, tw, 15), &sub, t.text_dim);
        } else {
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 2, tw, 15), "♪ Your music companion is ready", t.text_hi);
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 20, tw, 15), &format!("Ctrl+Space — play in Sonora  ·  {pkey_s} — audio preview  ·  Scroll — browse more"), t.text_dim);
        }
    }

    // Right: exclusive centered showcase stage
    ui.cv.pxbox(pane_r, &BoxStyle::new(t.glass_panel(), t.border).bevel(true));
    let pi = pane_r.inset(16);
    let Some(it) = l.items.get(l.cur) else { return };

    let art_s = (pi.w - 24).min((pi.h - 290).max(150)).clamp(160, 300);
    let art_r = R::new(pi.x + (pi.w - art_s) / 2, pi.y + 6, art_s, art_s);
    ui.cv.pxbox(art_r, &BoxStyle::new(t.surface, t.ember).bevel(true));
    if let Kind::Yt(id) = &it.kind {
        let tk = format!("yt:{id}");
        if let Some(Some(img)) = l.thumbs.get(&tk) {
            ui.cv.image_scaled(img, art_r.inset(3), 1.0);
        } else {
            draw_yt_icon(ui, art_r.x + art_r.w / 2 - 11, art_r.cy());
        }
    } else {
        draw_yt_icon(ui, art_r.x + art_r.w / 2 - 11, art_r.cy());
    }

    let ty = art_r.bottom() + 14;
    draw_marquee_centered(ui, R::new(pi.x, ty, pi.w, 20), &it.name, t.text_hi);
    if !it.sub.is_empty() {
        draw_marquee_centered(ui, R::new(pi.x, ty + 22, pi.w, 16), &it.sub, t.text_dim);
    }

    // Bottom-center mouse action pills + chibi dancer in the showcase gap
    let btn_y = (pi.bottom() - 32).max(ty + 46);
    let prev_title = match &it.kind {
        Kind::Yt(id) if preview_audio_mtx().lock().unwrap().playing_id.as_deref() == Some(id.as_str()) => Some(it.name.as_str()),
        _ => None,
    };
    let chibi_y = ty + 40;
    if btn_y - chibi_y >= 78 {
        let chibi_r = R::new(pi.x, chibi_y, pi.w, btn_y - chibi_y - 2);
        crate::xini_sound::draw_launcher_chibi(ui, st, chibi_r, prev_title);
    }
    if let Kind::Yt(id) = &it.kind {
        let playing = preview_audio_mtx().lock().unwrap().playing_id.as_deref() == Some(id.as_str());
        let bw = ((pi.w - 10) / 2).clamp(96, 150);
        let bx = pi.x + (pi.w - (bw * 2 + 10)) / 2;
        let b1 = R::new(bx, btn_y, bw, 30);
        let b2 = R::new(bx + bw + 10, btn_y, bw, 30);
        let h1 = ui.hover(b1);
        let h2 = ui.hover(b2);
        ui.cv.pxbox(b1, &BoxStyle::new(if playing || h1 { t.selection } else { t.bg.alpha(0.65) }, if playing { t.ember } else { t.border }).bevel(playing || h1));
        ui.cv.text_center(ui.f, PX, b1, if playing { "■ Stop" } else { "▶ Preview" }, if playing { t.text_hi } else { t.text });
        ui.zone(b1, Act::LPrevPlay, Cur::Pointer);

        ui.cv.pxbox(b2, &BoxStyle::new(if h2 { t.selection } else { t.bg.alpha(0.65) }, if h2 { t.ember } else { t.border }).bevel(h2));
        let is_ms = matches!(split_keyword(&l.field.text), Some(("ms", _)));
        ui.cv.text_center(ui.f, PX, b2, if is_ms { "♪ Sonora" } else { "↗ Open" }, t.text_hi);
        ui.zone(b2, Act::LRun(l.cur), Cur::Pointer);
    } else {
        let bw = 132;
        let b = R::new(pi.x + (pi.w - bw) / 2, btn_y, bw, 30);
        let hov = ui.hover(b);
        ui.cv.pxbox(b, &BoxStyle::new(if hov { t.selection } else { t.surface }, if hov { t.ember } else { t.border }).bevel(hov));
        ui.cv.text_center(ui.f, PX, b, "↗ Open", t.text_hi);
        ui.zone(b, Act::LRun(l.cur), Cur::Pointer);
    }
}

/// Draw the right-hand rich info & preview pane for `wb`, `wk`, and `yt`/`ytm`.
fn draw_detail_pane(ui: &mut Ui, st: &State, pane: R, active_kw: &str) {
    let t = ui.t;
    let l = &st.launcher;
    ui.cv.pxbox(pane, &BoxStyle::new(t.glass_panel(), t.border).bevel(true));
    let inner = pane.inset(12);
    let Some(it) = l.items.get(l.cur) else { return };

    match &it.kind {
        Kind::Yt(id) => {
            let art_w = (inner.h - 62).min(inner.w - 4).clamp(112, 220);
            let art_h = art_w;
            let art_r = R::new(inner.x + (inner.w - art_w) / 2, inner.y, art_w, art_h);
            ui.cv.pxbox(art_r, &BoxStyle::new(t.surface, t.ember).bevel(true));

            let tk = format!("yt:{id}");
            if let Some(Some(img)) = l.thumbs.get(&tk) {
                ui.cv.image_scaled(img, art_r.inset(2), 1.0);
            } else {
                draw_yt_icon(ui, art_r.x + art_r.w / 2 - 11, art_r.cy());
            }

            let mut ty = art_r.bottom() + 10;
            for line in ui.f.wrap(PX, &it.name, inner.w, 2) {
                ui.cv.text_in(ui.f, PX, R::new(inner.x, ty, inner.w, 16), &line, t.text_hi);
                ty += 17;
            }
            if !it.sub.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(inner.x, ty + 2, inner.w, 15), &it.sub, t.text_dim);
                ty += 20;
            }

            let is_prev_playing = preview_audio_mtx().lock().unwrap().playing_id.as_deref() == Some(id.as_str());
            if is_prev_playing {
                let badge_r = R::new(inner.x, ty + 4, inner.w, 24);
                ui.cv.pxbox(badge_r, &BoxStyle::new(t.selection, t.ember).bevel(true));
                let pkey = crate::keys::preview_key(&st.set);
                let stop_lbl = if pkey.is_empty() { "■ PLAYING PREVIEW".to_string() } else { format!("■ PLAYING PREVIEW · {pkey} stop") };
                ui.cv.text_center(ui.f, PX, badge_r, &stop_lbl, t.text_hi);
            }
        }
        Kind::Web(url) => {
            let key = format!("{active_kw}|{}|{url}", it.name);
            let det = l.previews.get(&key);
            let mut ty = inner.y;

            let pthumb_k = format!("prev:{key}");
            if let Some(Some(img)) = l.thumbs.get(&pthumb_k) {
                let tw = (inner.h - 72).min(inner.w - 4).clamp(112, 200);
                let th = tw;
                let tr = R::new(inner.x + (inner.w - tw) / 2, ty, tw, th);
                ui.cv.pxbox(tr, &BoxStyle::new(t.surface, t.border).bevel(true));
                ui.cv.image_scaled(img, tr.inset(2), 1.0);
                ty = tr.bottom() + 10;
            } else {
                draw_kw_badge(ui, active_kw, R::new(inner.x, ty, 28, 24));
                let h_txt = det.map(|d| d.title.as_str()).unwrap_or(&it.name);
                ui.cv.text_in(ui.f, PX, R::new(inner.x + 36, ty + 4, (inner.w - 36).max(60), 18), h_txt, t.text_hi);
                ty += 28;
            }

            if let Some(d) = det {
                if pthumb_k_has_img(l, &pthumb_k) {
                    for line in ui.f.wrap(PX, &d.title, inner.w, 2) {
                        if ty + 16 > inner.bottom() { break; }
                        ui.cv.text_in(ui.f, PX, R::new(inner.x, ty, inner.w, 16), &line, t.text_hi);
                        ty += 17;
                    }
                }
                if !d.subtitle.is_empty() && ty + 16 <= inner.bottom() {
                    ui.cv.text_in(ui.f, PX, R::new(inner.x, ty, inner.w, 15), &d.subtitle, t.ember);
                    ty += 18;
                }
                if !d.extract.is_empty() {
                    let avail_h = (inner.bottom() - ty).max(0);
                    let max_l = (avail_h / 16).clamp(1, 8) as usize;
                    for line in ui.f.wrap(PX, &d.extract, inner.w, max_l) {
                        if ty + 15 > inner.bottom() { break; }
                        ui.cv.text_in(ui.f, PX, R::new(inner.x, ty, inner.w, 15), &line, t.text);
                        ty += 16;
                    }
                } else if ty + 16 <= inner.bottom() {
                    ui.text_in(PX, R::new(inner.x, ty, inner.w, 16), &it.sub, t.text_dim);
                }
            } else if ty + 18 <= inner.bottom() {
                ui.text_in(PX, R::new(inner.x, ty, inner.w, 18), "Loading preview…", t.text_faint);
            }
        }
        _ => {}
    }
}

/// команда в терминале (Terminal=true в .desktop и «>» в поиске)
pub fn in_term(argv: Vec<String>) -> Vec<String> {
    let t = term();
    let mut pre = vec![t.clone()];
    match t.as_str() {
        "kitty" => {}
        "wezterm" => pre.extend(["start".into(), "--".into()]),
        _ => pre.push("-e".into()),
    }
    pre.extend(argv);
    pre
}

pub fn load_clip(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let o = std::process::Command::new("cliphist").arg("list").output();
        let lines = o.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).map(String::from).collect()).unwrap_or_default();
        let _ = tx.send(Msg::Clip(lines));
    });
}

fn mime_of(d: &[u8]) -> (&'static str, &'static str) {
    if d.starts_with(b"\x89PNG") {
        ("image/png", "png")
    } else if d.starts_with(&[0xff, 0xd8, 0xff]) {
        ("image/jpeg", "jpg")
    } else if d.starts_with(b"GIF8") {
        ("image/gif", "gif")
    } else if d.len() > 12 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else {
        ("text/plain;charset=utf-8", "txt")
    }
}

fn cliphist(args: &[&str], input: &str) -> Vec<u8> {
    use std::io::Write;
    let Ok(mut c) = std::process::Command::new("cliphist").args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn() else { return vec![] };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(input.as_bytes());
    }
    c.wait_with_output().map(|o| o.stdout).unwrap_or_default()
}

fn save_pins(p: &[Pin]) {
    let _ = config::write_atomic(&clip_dir_private().join("index.json"), &serde_json::to_string_pretty(p).unwrap_or_default());
}

fn wl_copy(data: Vec<u8>, mime: &str) {
    use std::io::Write;
    if let Ok(mut c) = std::process::Command::new("setsid").args(["-f", "wl-copy", "--type", mime]).stdin(std::process::Stdio::piped()).spawn() {
        if let Some(mut i) = c.stdin.take() {
            let _ = i.write_all(&data);
        }
        let _ = c.wait();
    }
}

impl App {
    fn lrefresh(&mut self) {
        self.st.launcher.refresh(&self.st.apps, &self.st.niri.wins);
        self.dirty(&SKind::Modal);
    }

    pub fn launcher_run(&mut self, i: usize) {
        let Some(it) = self.st.launcher.items.get(i).cloned() else { return };
        match it.kind {
            Kind::App(ai) => {
                if let Some(a) = self.st.apps.get(ai).cloned() {
                    *self.st.launcher.counts.entry(a.id.clone()).or_insert(0) += 1;
                    let _ = config::write_atomic(&config::state_dir().join("launch.json"), &serde_json::to_string(&self.st.launcher.counts).unwrap_or_default());
                    let mut argv = exec_argv(&a.exec);
                    if a.terminal {
                        argv = in_term(argv);
                    }
                    App::spawn_app(&argv, a.is_game || a.prefers_dgpu);
                }
            }
            Kind::Clip(line) => {
                std::thread::spawn(move || {
                    let data = cliphist(&["decode"], &line);
                    let (mime, _) = mime_of(&data);
                    wl_copy(data, mime);
                });
            }
            Kind::Pin(id) => {
                if let Some(p) = self.st.launcher.pins.iter().find(|p| p.id == id) {
                    let path = clip_dir().join(&p.file);
                    let mime = p.mime.clone();
                    std::thread::spawn(move || {
                        if let Ok(d) = std::fs::read(path) {
                            wl_copy(d, &mime);
                        }
                    });
                }
            }
            Kind::Sys(a) => {
                self.close_modal();
                self.sys_action(a);
                return;
            }
            Kind::Calc(s) => {
                std::thread::spawn(move || wl_copy(s.into_bytes(), "text/plain;charset=utf-8"));
            }
            Kind::Win(id) => self.st.niri.act(serde_json::json!({"FocusWindow": {"id": id}})),
            Kind::Setting(tab) => {
                self.close_modal();
                self.toggle_modal(Modal::Settings, false);
                self.settings_click(&Act::STab(tab));
                self.dirty(&SKind::Modal);
                return;
            }
            Kind::Cmd(cmd) => {
                // окно не закрывается само: ответ команды виден, Enter закрывает
                let line = format!("{cmd}; printf '\\n[Enter]'; read _");
                App::spawn(&in_term(vec!["sh".into(), "-c".into(), line]));
            }
            Kind::File(p) => {
                App::spawn(&["xdg-open".into(), p.to_string_lossy().to_string()]);
            }
            Kind::Web(url) => {
                if is_safe_https_url(&url) {
                    App::spawn(&["xdg-open".into(), url]);
                }
            }
            Kind::Yt(id) => {
                if is_valid_yt_id(&id) {
                    let kw = split_keyword(&self.st.launcher.field.text).map(|(k, _)| k);
                    if kw == Some("ms") {
                        let ch = it.sub.split(" · ").next().unwrap_or("");
                        crate::xini_sound::play_yt_in_sonora(&id, &it.name, ch, true);
                    } else {
                        let url = if kw == Some("ytm") {
                            format!("https://music.youtube.com/watch?v={id}")
                        } else {
                            format!("https://www.youtube.com/watch?v={id}")
                        };
                        App::spawn(&["xdg-open".into(), url]);
                    }
                }
            }
            Kind::Folder(fi) => {
                if let Some(f) = self.st.launcher.folders.get(fi).cloned() {
                    self.st.launcher.open_folder = Some(f.id);
                    self.st.launcher.folder_cur = 0;
                    self.st.launcher.folder_name.set(&f.name);
                    self.st.launcher.editing_folder_name = false;
                    self.dirty(&SKind::Modal);
                }
                return;
            }
        }
        self.close_modal();
    }

    pub fn launch_app_index(&mut self, ai: usize) {
        if let Some(a) = self.st.apps.get(ai).cloned() {
            *self.st.launcher.counts.entry(a.id.clone()).or_insert(0) += 1;
            let _ = config::write_atomic(
                &config::state_dir().join("launch.json"),
                &serde_json::to_string(&self.st.launcher.counts).unwrap_or_default(),
            );
            let mut argv = exec_argv(&a.exec);
            if a.terminal {
                argv = in_term(argv);
            }
            App::spawn_app(&argv, a.is_game || a.prefers_dgpu);
        }
        self.close_modal();
    }

    pub fn launcher_float_rmb(&mut self, i: usize) {
        if let Some(Kind::Folder(fi)) = self.st.launcher.items.get(i).map(|it| &it.kind).cloned() {
            if let Some(f) = self.st.launcher.folders.get(fi).cloned() {
                self.st.launcher.open_folder = Some(f.id);
                self.st.launcher.folder_cur = 0;
                self.st.launcher.folder_name.set(&f.name);
                self.st.launcher.folder_name.select_all();
                self.st.launcher.editing_folder_name = true;
                self.dirty(&SKind::Modal);
            }
        }
    }

    fn commit_folder_name(&mut self) {
        let Some(fid) = self.st.launcher.open_folder.clone() else { return };
        let trimmed = self.st.launcher.folder_name.text.trim().to_string();
        let final_name = if trimmed.is_empty() { "Folder".to_string() } else { trimmed };
        if let Some(f) = self.st.launcher.folders.iter_mut().find(|f| f.id == fid) {
            if f.name != final_name {
                f.name = final_name.clone();
                save_folders(&self.st.launcher.folders);
                self.st.launcher.refresh(&self.st.apps, &self.st.niri.wins);
            }
        }
        self.st.launcher.folder_name.set(&final_name);
    }

    pub fn launcher_folder_close(&mut self) {
        if self.st.launcher.editing_folder_name {
            self.commit_folder_name();
            self.st.launcher.editing_folder_name = false;
        }
        self.st.launcher.open_folder = None;
        self.st.launcher.drag = None;
        self.dirty(&SKind::Modal);
    }

    pub fn launcher_folder_edit_name(&mut self) {
        if self.st.launcher.open_folder.is_some() {
            self.st.launcher.editing_folder_name = true;
            self.st.launcher.folder_name.select_all();
            self.dirty(&SKind::Modal);
        }
    }

    fn sync_float_order(&mut self) {
        let keys: Vec<String> = self
            .st
            .launcher
            .items
            .iter()
            .filter_map(|it| float_item_key(it, &self.st.apps, &self.st.launcher.folders))
            .collect();
        if !keys.is_empty() {
            self.st.launcher.float_order = keys;
        }
    }

    pub fn launcher_folder_ungroup(&mut self) {
        let Some(fid) = self.st.launcher.open_folder.take() else { return };
        self.sync_float_order();
        let app_keys: Vec<String> = self
            .st
            .launcher
            .folders
            .iter()
            .find(|f| f.id == fid)
            .map(|f| f.apps.iter().map(|id| format!("a:{id}")).collect())
            .unwrap_or_default();
        let fkey = format!("f:{fid}");
        if let Some(pos) = self.st.launcher.float_order.iter().position(|k| k == &fkey) {
            self.st.launcher.float_order.remove(pos);
            for (offset, ak) in app_keys.into_iter().enumerate() {
                if !self.st.launcher.float_order.contains(&ak) {
                    self.st.launcher.float_order.insert(pos + offset, ak);
                }
            }
            save_float_order(&self.st.launcher.float_order);
        }
        self.st.launcher.editing_folder_name = false;
        self.st.launcher.drag = None;
        self.st.launcher.folders.retain(|f| f.id != fid);
        save_folders(&self.st.launcher.folders);
        self.lrefresh();
    }

    pub fn launcher_folder_run(&mut self, idx: usize) {
        let Some(fid) = self.st.launcher.open_folder.clone() else { return };
        let list = folder_app_indices(&self.st, &fid);
        if let Some(&ai) = list.get(idx) {
            self.launch_app_index(ai);
        }
    }

    pub fn launcher_folder_remove(&mut self, idx: usize) {
        let Some(fid) = self.st.launcher.open_folder.clone() else { return };
        let list = folder_app_indices(&self.st, &fid);
        let Some(&ai) = list.get(idx) else { return };
        let app_id = self.st.apps[ai].id.clone();
        self.sync_float_order();
        let mut empty = false;
        if let Some(f) = self.st.launcher.folders.iter_mut().find(|f| f.id == fid) {
            f.apps.retain(|id| id != &app_id);
            empty = f.apps.is_empty();
        }
        let fkey = format!("f:{fid}");
        let akey = format!("a:{app_id}");
        self.st.launcher.float_order.retain(|k| k != &akey);
        if let Some(pos) = self.st.launcher.float_order.iter().position(|k| k == &fkey) {
            if empty {
                self.st.launcher.float_order[pos] = akey;
            } else {
                self.st.launcher.float_order.insert(pos + 1, akey);
            }
            save_float_order(&self.st.launcher.float_order);
        }
        if empty {
            self.st.launcher.folders.retain(|f| f.id != fid);
            self.st.launcher.open_folder = None;
            self.st.launcher.editing_folder_name = false;
        } else {
            let new_len = folder_app_indices(&self.st, &fid).len();
            self.st.launcher.folder_cur = self.st.launcher.folder_cur.min(new_len.saturating_sub(1));
        }
        save_folders(&self.st.launcher.folders);
        self.lrefresh();
    }

    pub fn launcher_drag(&mut self, from_folder: bool, index: usize, sx: f64, sy: f64, x: f64, y: f64) {
        if !self.st.launcher.use_folders || self.st.launcher.clip || !self.st.launcher.field.text.trim().is_empty() {
            return;
        }
        let dist = (x - sx).abs() + (y - sy).abs();
        let already = self.st.launcher.drag.as_ref().is_some_and(|d| d.active);
        if !already && dist < 8.0 {
            return;
        }
        if let Some(d) = self.st.launcher.drag.as_mut() {
            d.x = x;
            d.y = y;
            d.active = true;
            self.dirty(&SKind::Modal);
            return;
        }
        let meta = if from_folder {
            self.st.launcher.open_folder.as_deref().and_then(|fid| {
                let list = folder_app_indices(&self.st, fid);
                let &ai = list.get(index)?;
                let a = self.st.apps.get(ai)?;
                Some((a.icon.clone(), a.name.clone(), false))
            })
        } else {
            self.st.launcher.items.get(index).and_then(|it| match it.kind {
                Kind::App(_) => Some((it.icon.clone(), it.name.clone(), false)),
                Kind::Folder(_) => Some((String::new(), it.name.clone(), true)),
                _ => None,
            })
        };
        if let Some((icon, name, is_folder)) = meta {
            self.st.launcher.drag = Some(LDrag {
                from_folder,
                is_folder,
                index,
                icon,
                name,
                x,
                y,
                active: true,
            });
            self.dirty(&SKind::Modal);
        }
    }

    pub fn launcher_drag_end(&mut self, from_folder: bool, index: usize, moved: bool, button: u32, zone: R) {
        let drag = self.st.launcher.drag.take();
        FLOAT_CAM.with(|cell| {
            let mut s = cell.get();
            s.drag_edge_dir = 0;
            s.drag_edge_at = None;
            cell.set(s);
        });
        let Some(d) = drag.filter(|d| d.active) else {
            // Small micro-jiggle (<8px) during click: treat as a normal LMB click
            if moved && button == 0x110 {
                if self.ptr.is_some_and(|(_, px, py)| zone.contains(px, py)) {
                    if from_folder {
                        self.launcher_folder_run(index);
                    } else {
                        self.launcher_run(index);
                    }
                }
            }
            self.dirty(&SKind::Modal);
            return;
        };
        // 1) Dragging inside an open folder: drop outside removes app; drop inside reorders folder apps!
        if d.from_folder {
            let fr = self.st.launcher.folder_rect.get();
            if !fr.contains(d.x, d.y) {
                self.launcher_folder_remove(d.index);
            } else if let Some(fid) = self.st.launcher.open_folder.clone() {
                let ins_opt = FOLDER_TILE_RECTS.with(|r| resolve_slot_insert(&r.borrow(), d.index, d.x, d.y));
                if let Some((insert_at, ..)) = ins_opt {
                    let list = folder_app_indices(&self.st, &fid);
                    if let Some(&src_ai) = list.get(d.index) {
                        let src_id = self.st.apps[src_ai].id.clone();
                        let mut ordered_ids: Vec<String> = list
                            .iter()
                            .filter_map(|&ai| self.st.apps.get(ai).map(|a| a.id.clone()))
                            .collect();
                        if d.index < ordered_ids.len() {
                            ordered_ids.remove(d.index);
                            let dst = if d.index < insert_at {
                                insert_at.saturating_sub(1)
                            } else {
                                insert_at
                            }
                            .min(ordered_ids.len());
                            ordered_ids.insert(dst, src_id);
                            if let Some(f) = self.st.launcher.folders.iter_mut().find(|f| f.id == fid) {
                                // Preserve any temporarily uninstalled app IDs at the end
                                for id in &f.apps {
                                    if !ordered_ids.contains(id) {
                                        ordered_ids.push(id.clone());
                                    }
                                }
                                f.apps = ordered_ids;
                            }
                            self.st.launcher.folder_cur = dst;
                            save_folders(&self.st.launcher.folders);
                            self.lrefresh();
                            return;
                        }
                    }
                }
                self.dirty(&SKind::Modal);
            } else {
                self.dirty(&SKind::Modal);
            }
            return;
        }

        // 2) Dragging an App or Folder anywhere on the Floating grid (rearrange or create/add folder)
        let Some(drop_tgt) = resolve_float_drop(&self.st.launcher, &d) else {
            self.dirty(&SKind::Modal);
            return;
        };

        match drop_tgt {
            FloatDropTarget::Insert { insert_at, .. } => {
                self.sync_float_order();
                let src = d.index;
                let order = &mut self.st.launcher.float_order;
                if src < order.len() {
                    let key = order.remove(src);
                    let dst = if src < insert_at {
                        insert_at.saturating_sub(1)
                    } else {
                        insert_at
                    }
                    .min(order.len());
                    order.insert(dst, key);
                    save_float_order(order);
                    let new_page = dst / GRID_PAGE;
                    self.st.launcher.cur = dst;
                    FLOAT_CAM.with(|cell| {
                        let mut s = cell.get();
                        s.target = new_page as f32;
                        s.last_page = new_page;
                        cell.set(s);
                    });
                    self.lrefresh();
                } else {
                    self.dirty(&SKind::Modal);
                }
            }
            FloatDropTarget::Group(dst_slot) => {
                let src_app = match self.st.launcher.items.get(d.index).map(|it| &it.kind) {
                    Some(Kind::App(ai)) => self.st.apps.get(*ai).map(|a| a.id.clone()),
                    _ => None,
                };
                let Some(src_id) = src_app else {
                    self.dirty(&SKind::Modal);
                    return;
                };
                match self.st.launcher.items.get(dst_slot).map(|it| &it.kind).cloned() {
                    Some(Kind::Folder(fi)) => {
                        self.sync_float_order();
                        let src_key = format!("a:{src_id}");
                        if let Some(f) = self.st.launcher.folders.get_mut(fi) {
                            if !f.apps.contains(&src_id) {
                                f.apps.push(src_id);
                            }
                            self.st.launcher.float_order.retain(|k| k != &src_key);
                            save_float_order(&self.st.launcher.float_order);
                            save_folders(&self.st.launcher.folders);
                            self.lrefresh();
                        }
                    }
                    Some(Kind::App(bi)) => {
                        if let Some(dst_id) = self.st.apps.get(bi).map(|a| a.id.clone()) {
                            if dst_id != src_id {
                                self.sync_float_order();
                                let base_name = "Folder";
                                let mut name = base_name.to_string();
                                let mut k = 2usize;
                                while self.st.launcher.folders.iter().any(|f| f.name == name) {
                                    name = format!("{base_name} {k}");
                                    k += 1;
                                }
                                let mut fid = format!("f-{}-{}", crate::clock::unix_now(), self.st.launcher.folders.len());
                                while self.st.launcher.folders.iter().any(|f| f.id == fid) {
                                    fid.push_str("x");
                                }
                                self.st.launcher.folders.push(AppFolder {
                                    id: fid.clone(),
                                    name: name.clone(),
                                    apps: vec![dst_id.clone(), src_id.clone()],
                                });
                                let dst_key = format!("a:{dst_id}");
                                let src_key = format!("a:{src_id}");
                                let fkey = format!("f:{fid}");
                                if let Some(pos) = self.st.launcher.float_order.iter().position(|k| k == &dst_key) {
                                    self.st.launcher.float_order[pos] = fkey;
                                } else {
                                    self.st.launcher.float_order.push(fkey);
                                }
                                self.st.launcher.float_order.retain(|k| k != &src_key);
                                save_float_order(&self.st.launcher.float_order);
                                save_folders(&self.st.launcher.folders);
                                self.st.launcher.open_folder = Some(fid);
                                self.st.launcher.folder_cur = 0;
                                self.st.launcher.folder_name.set(&name);
                                self.st.launcher.folder_name.select_all();
                                self.st.launcher.editing_folder_name = true;
                                self.lrefresh();
                            }
                        }
                    }
                    _ => self.dirty(&SKind::Modal),
                }
            }
        }
    }

    pub fn sys_action(&mut self, a: &str) {
        match a {
            "lock" => self.lock_now(),
            "sleep" => {
                self.lock_now();
                App::sh("sleep 0.6; systemctl suspend");
            }
            "logout" => self.st.niri.act(serde_json::json!({"Quit": {"skip_confirmation": true}})),
            "reboot" => App::spawn(&["systemctl".into(), "reboot".into()]),
            "poweroff" => App::spawn(&["systemctl".into(), "poweroff".into()]),
            "settings" => self.toggle_modal(Modal::Settings, false),
            "clipboard" => self.toggle_modal(Modal::Launcher, true),
            "stacking" => self.ipc("stacking"),
            "edit" => self.set_editing(true),
            _ => {}
        }
    }

    pub fn launcher_pin(&mut self, i: usize) {
        let Some(it) = self.st.launcher.items.get(i).cloned() else { return };
        match it.kind {
            Kind::Pin(id) => {
                let mut pins = self.st.launcher.pins.clone();
                if let Some(p) = pins.iter().find(|p| p.id == id) {
                    let _ = std::fs::remove_file(clip_dir().join(&p.file));
                }
                pins.retain(|p| p.id != id);
                save_pins(&pins);
            }
            Kind::Clip(line) => {
                let data = cliphist(&["decode"], &line);
                if data.is_empty() {
                    return;
                }
                let id = format!("{:016x}", yami_px::fnv(yami_px::FNV0, &data));
                let mut pins = self.st.launcher.pins.clone();
                if pins.iter().any(|p| p.id == id) {
                    return;
                }
                let (mime, ext) = mime_of(&data);
                let file = format!("{id}.{ext}");
                let _ = std::fs::write(clip_dir_private().join(&file), &data);
                let name = if ext == "txt" {
                    String::from_utf8_lossy(&data).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
                } else {
                    line.split_once('\t').map(|x| x.1.trim().to_string()).unwrap_or_default()
                };
                let ts = unsafe { libc::time(std::ptr::null_mut()) };
                pins.insert(0, Pin { id, file, mime: mime.into(), image: ext != "txt", name, ts });
                save_pins(&pins);
            }
            _ => return,
        }
        self.st.launcher.load_pins();
        self.st.launcher.thumbs_start(self.tx.clone());
        self.lrefresh();
    }

    pub fn launcher_del(&mut self, i: usize) {
        let Some(it) = self.st.launcher.items.get(i).cloned() else { return };
        match it.kind {
            Kind::Pin(_) => self.launcher_pin(i),
            Kind::Clip(line) => {
                cliphist(&["delete"], &line);
                self.st.launcher.clip_lines.retain(|l| *l != line);
                self.lrefresh();
            }
            _ => {}
        }
    }

    pub fn launcher_wipe(&mut self) {
        match self.st.launcher.confirm_wipe {
            Some(t) if t.elapsed().as_secs() < 3 => {
                self.st.launcher.confirm_wipe = None;
                cliphist(&["wipe"], "");
                self.st.launcher.clip_lines.clear();
                self.lrefresh();
            }
            _ => {
                self.st.launcher.confirm_wipe = Some(Instant::now());
                self.dirty(&SKind::Modal);
            }
        }
    }

    pub fn launcher_key(&mut self, e: &KeyEvent) {
        if let Some(fid) = self.st.launcher.open_folder.clone() {
            if self.st.launcher.editing_folder_name {
                match e.keysym {
                    Keysym::Escape | Keysym::Return | Keysym::KP_Enter => {
                        self.commit_folder_name();
                        self.st.launcher.editing_folder_name = false;
                    }
                    _ => {
                        let mods = self.mods;
                        if App::edit_field(&mut self.st.launcher.folder_name, e, &mods) {
                            let live = self.st.launcher.folder_name.text.trim().to_string();
                            if !live.is_empty() {
                                if let Some(f) = self.st.launcher.folders.iter_mut().find(|f| f.id == fid) {
                                    f.name = live;
                                    save_folders(&self.st.launcher.folders);
                                    self.st.launcher.refresh(&self.st.apps, &self.st.niri.wins);
                                }
                            }
                        }
                    }
                }
                self.dirty(&SKind::Modal);
                return;
            }
            let n = folder_app_indices(&self.st, &fid).len();
            match e.keysym {
                Keysym::Escape => self.launcher_folder_close(),
                Keysym::Return | Keysym::KP_Enter => {
                    let c = self.st.launcher.folder_cur;
                    self.launcher_folder_run(c);
                }
                Keysym::F2 => self.launcher_folder_edit_name(),
                Keysym::Right => self.st.launcher.folder_cur = (self.st.launcher.folder_cur + 1).min(n.saturating_sub(1)),
                Keysym::Left => self.st.launcher.folder_cur = self.st.launcher.folder_cur.saturating_sub(1),
                Keysym::Down => {
                    if n > 0 {
                        let next = self.st.launcher.folder_cur + 4;
                        self.st.launcher.folder_cur = if next < n { next } else { n - 1 };
                    }
                }
                Keysym::Up => self.st.launcher.folder_cur = self.st.launcher.folder_cur.saturating_sub(4),
                _ => {}
            }
            self.dirty(&SKind::Modal);
            return;
        }
        if !self.st.launcher.clip && self.st.launcher.is_yt_list() {
            let pkey = crate::keys::preview_key(&self.st.set);
            if crate::keys::matches_event(e, &self.mods, &pkey) {
                if let Some(Item { kind: Kind::Yt(id), .. }) = self.st.launcher.items.get(self.st.launcher.cur).cloned() {
                    let music = matches!(split_keyword(&self.st.launcher.field.text), Some(("ytm", _)));
                    let _ = toggle_yt_audio_preview(&id, music);
                    self.dirty(&SKind::Modal);
                }
                return;
            }
        }
        let grid = is_grid(&self.st) && !self.st.launcher.is_web_list();
        let cols = grid_cols(&self.st);
        let per = page_size(&self.st);
        let l = &mut self.st.launcher;
        let n = l.items.len();
        match e.keysym {
            Keysym::Escape => self.close_modal(),
            Keysym::Return | Keysym::KP_Enter => {
                let c = l.cur;
                stop_yt_preview();
                self.launcher_run(c);
            }
            Keysym::space if self.mods.ctrl && !l.clip && l.is_yt_list() => {
                let pick = l.items.get(l.cur).and_then(|it| match &it.kind {
                    Kind::Yt(id) => Some((
                        id.clone(),
                        it.name.clone(),
                        it.sub.split(" · ").next().unwrap_or("").to_string(),
                        matches!(split_keyword(&l.field.text), Some(("ytm", _))),
                    )),
                    _ => None,
                });
                if let Some((id, name, ch, music)) = pick {
                    stop_yt_preview();
                    crate::xini_sound::play_yt_in_sonora(&id, &name, &ch, music);
                    self.close_modal();
                }
            }
            /* quick_tab_keys */
            Keysym::Right if l.quick && l.field.text.is_empty() => {
                if l.quick_tab + 1 < QUICK_PILL_COUNT {
                    l.quick_tab += 1;
                    l.cur = 0;
                    l.scroll = 0;
                    l.refresh(&self.st.apps, &self.st.niri.wins);
                    on_quick_tab_changed(l.quick_tab, 1.0);
                } else {
                    QUICK_ANIM.with(|cell| {
                        let mut qs = cell.get();
                        qs.pill_scroll_vel += 110.0;
                        qs.last_at = Some(Instant::now());
                        cell.set(qs);
                    });
                }
            }
            Keysym::Left if l.quick && l.field.text.is_empty() => {
                if l.quick_tab > 0 {
                    l.quick_tab -= 1;
                    l.cur = 0;
                    l.scroll = 0;
                    l.refresh(&self.st.apps, &self.st.niri.wins);
                    on_quick_tab_changed(l.quick_tab, -1.0);
                } else {
                    QUICK_ANIM.with(|cell| {
                        let mut qs = cell.get();
                        qs.pill_scroll_vel -= 110.0;
                        qs.last_at = Some(Instant::now());
                        cell.set(qs);
                    });
                }
            }
            Keysym::_1 if l.quick && self.mods.ctrl => {
                l.quick_tab = 0;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(0, -1.0);
            }
            Keysym::_2 if l.quick && self.mods.ctrl => {
                l.quick_tab = 1;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(1, 0.0);
            }
            Keysym::_3 if l.quick && self.mods.ctrl => {
                l.quick_tab = 2;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(2, 0.0);
            }
            Keysym::_4 if l.quick && self.mods.ctrl => {
                l.quick_tab = 3;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(3, 0.0);
            }
            Keysym::_5 if l.quick && self.mods.ctrl => {
                l.quick_tab = 4;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(4, 1.0);
            }
            Keysym::_6 if l.quick && self.mods.ctrl => {
                l.quick_tab = 5;
                l.cur = 0;
                l.scroll = 0;
                l.refresh(&self.st.apps, &self.st.niri.wins);
                on_quick_tab_changed(5, 1.0);
            }
            Keysym::Right if grid && l.field.text.is_empty() => {
                l.cur = (l.cur + 1).min(n.saturating_sub(1));
            }
            Keysym::Left if grid && l.field.text.is_empty() => {
                l.cur = l.cur.saturating_sub(1);
            }
            Keysym::Down => {
                if grid {
                    if n > 0 {
                        let next = l.cur + cols;
                        l.cur = if next < n { next } else { n - 1 };
                    }
                } else {
                    l.cur = (l.cur + 1).min(n.saturating_sub(1));
                }
            }
            Keysym::Up => {
                if grid {
                    l.cur = l.cur.saturating_sub(cols);
                } else {
                    l.cur = l.cur.saturating_sub(1);
                }
            }
            Keysym::Page_Down => {
                if grid {
                    if n > 0 {
                        let next = (l.cur / per + 1) * per;
                        l.cur = if next < n { next } else { n - 1 };
                    }
                } else {
                    l.cur = (l.cur + 10).min(n.saturating_sub(1));
                }
            }
            Keysym::Page_Up => {
                if grid {
                    let page = l.cur / per;
                    l.cur = page.saturating_sub(1) * per;
                } else {
                    l.cur = l.cur.saturating_sub(10);
                }
            }
            Keysym::Tab => {
                if l.quick {
                    if n > 0 {
                        l.cur = if self.mods.shift {
                            if l.cur == 0 { n - 1 } else { l.cur - 1 }
                        } else {
                            (l.cur + 1) % n
                        };
                    }
                } else {
                    let c = !l.clip;
                    l.set_mode(c, &self.st.apps, &self.st.niri.wins);
                    if c {
                        load_clip(self.tx.clone());
                    }
                }
            }
            Keysym::ISO_Left_Tab => {
                if l.quick {
                    if n > 0 {
                        l.cur = if l.cur == 0 { n - 1 } else { l.cur - 1 };
                    }
                } else {
                    let c = !l.clip;
                    l.set_mode(c, &self.st.apps, &self.st.niri.wins);
                    if c {
                        load_clip(self.tx.clone());
                    }
                }
            }
            _ if l.quick && self.mods.ctrl && matches!(crate::keys::latin_letter(e), Some('J' | 'N')) => {
                if n > 0 {
                    l.cur = (l.cur + 1).min(n - 1);
                }
            }
            _ if l.quick && self.mods.ctrl && matches!(crate::keys::latin_letter(e), Some('K' | 'P')) => {
                l.cur = l.cur.saturating_sub(1);
            }
            Keysym::Delete if l.clip && l.field.cur == l.field.text.chars().count() => {
                let c = l.cur;
                self.launcher_del(c);
            }
            // Ctrl+P и Ctrl+C — в любой раскладке (keys::latin_letter)
            _ if self.mods.ctrl && l.clip && crate::keys::latin_letter(e) == Some('P') => {
                let c = l.cur;
                self.launcher_pin(c);
            }
            // Ctrl+C: выделенный поиск или ответ калькулятора
            _ if self.mods.ctrl && crate::keys::latin_letter(e) == Some('C') => {
                let text = l.field.selected().map(String::from).or_else(|| match l.items.get(l.cur).map(|i| &i.kind) {
                    Some(Kind::Calc(s)) => Some(s.clone()),
                    _ => None,
                });
                if let Some(t) = text {
                    std::thread::spawn(move || wl_copy(t.into_bytes(), "text/plain;charset=utf-8"));
                }
            }
            _ => {
                let mods = self.mods;
                if App::edit_field(&mut self.st.launcher.field, e, &mods) {
                    self.launcher_typed();
                }
            }
        }
        self.st.launcher.keep_visible();
        self.st.launcher.sync_preview(self.tx.clone());
        self.dirty(&SKind::Modal);
    }

    /// запрос поменялся (набрали или пришёл `msg launcher ТЕКСТ`): список с начала, `/` ищет файлы
    pub fn launcher_typed(&mut self) {
        let l = &mut self.st.launcher;
        reset_float_cam();
        l.cur = 0;
        l.scroll = 0;
        l.open_folder = None;
        l.editing_folder_name = false;
        l.drag = None;
        let q = l.field.text.trim();
        if !l.clip && q.starts_with('/') {
            let rest = q[1..].trim().to_lowercase();
            if rest != l.files.0 {
                find_files(self.tx.clone(), l.fgen.clone(), rest);
            }
        } else if !l.clip {
            if let Some((kw, rest)) = split_keyword(q) {
                let norm = rest.to_lowercase();
                match kw {
                    "yt" | "ytm" | "ms" => {
                        let music_only = kw == "ytm" || kw == "ms";
                        let key = if music_only { format!("ytm:{norm}") } else { format!("yt:{norm}") };
                        if key != l.yt.0 {
                            search_youtube(self.tx.clone(), l.ytgen.clone(), norm, music_only);
                        }
                    }
                    "wb" | "wk" => {
                        let key = format!("{kw}:{norm}");
                        if key != l.web.0 {
                            search_web_suggestions(self.tx.clone(), l.webgen.clone(), kw, norm);
                        }
                    }
                    _ => {}
                }
            }
        }
        l.refresh(&self.st.apps, &self.st.niri.wins);
    }
}

pub fn term() -> String {
    for t in ["kitty", "foot", "alacritty", "wezterm", "ghostty", "konsole", "xterm"] {
        if std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(t).exists())).unwrap_or(false) {
            return t.into();
        }
    }
    "xterm".into()
}


pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    if st.launcher.quick {
        draw_quick_launcher(ui, st, w, h);
        return;
    }
    let t = ui.t;
    let l = &st.launcher;
    let fullscreen = w > SIZE.0 + 180 && h > SIZE.1 + 100;
    if fullscreen && is_drawer(st) {
        draw_bottom_drawer(ui, st, w, h);
        return;
    }
    if fullscreen && is_grid(st) {
        draw_fullscreen_grid(ui, st, w, h);
        return;
    }
    let (ox, oy, fw, fh) = if fullscreen {
        let fw = SIZE.0.min(w - 32);
        let fh = SIZE.1.min(h - 32);
        ((w - fw) / 2, (h - fh) / 2, fw, fh)
    } else {
        (0, 0, w, h)
    };
    if fullscreen {
        ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);
    }
    let fr = R::new(ox, oy, fw - 8, fh - 8);
    ui.frame(fr, true);
    // шапка
    let head = R::new(fr.x + 1, fr.y + 1, fr.w - 2, 30);
    ui.header(head, "", if l.clip { "буфер обмена" } else { "программы" }, &l.items.len().to_string());
    let mut bx = head.right() - 6;
    let mut btn = |ui: &mut Ui, label: &str, icon: &str, tone: Tone, sel: bool, act: Act| {
        let bw = if label.is_empty() { 22 } else { ui.w(PX, label) + 12 + if icon.is_empty() { 0 } else { 18 } };
        bx -= bw;
        ui.button(R::new(bx, head.y + 5, bw, 20), label, icon, tone, sel, true, act);
        bx -= 6;
    };
    btn(ui, "", "close", Tone::Danger, false, Act::CloseModal);
    btn(ui, "БУФЕР", "", Tone::Plain, l.clip, Act::LTab(true));
    btn(ui, "ПРОГРАММЫ", "", Tone::Plain, !l.clip, Act::LTab(false));
    if l.clip {
        let wiping = l.confirm_wipe.map(|t| t.elapsed().as_secs() < 3).unwrap_or(false);
        btn(ui, if wiping { "точно? ещё раз" } else { "очистить" }, "trash", Tone::Danger, false, Act::LWipe);
    }

    // поиск
    let fx = fr.x + 14;
    let search_kw = if !l.clip { split_keyword(&l.field.text).map(|(k, _)| k) } else { None };
    let field_y = head.bottom() + 13;
    let field = if let Some(kw) = search_kw {
        let badge = R::new(fx, field_y, 34, 32);
        draw_kw_badge(ui, kw, badge);
        R::new(fx + 40, field_y, fr.w - 28 - 40, 32)
    } else {
        R::new(fx, field_y, fr.w - 28, 32)
    };
    ui.field(field, &l.field, if l.clip { "ищи в буфере… Enter — скопировать" } else { "напиши… Enter — запустить" }, true, false, Act::Block);

    // сетка плиток (GNOME-style pixel boxes)
    let list = R::new(fx, field.bottom() + 8, fr.w - 28, fr.bottom() - field.bottom() - 8 - 34);
    if is_grid(st) {
        draw_grid(ui, st, list, fr, fx);
        return;
    }

    // список
    let yt_list = l.is_yt_list();
    let row_h = if yt_list { YT_ROW } else { ROW };
    let rows = (list.h / row_h).max(1) as usize;
    let scroll = l.scroll.min(l.items.len().saturating_sub(rows));
    ui.cv.push_clip(list);
    for (vi, it) in l.items.iter().enumerate().skip(scroll).take(rows + 1) {
        let r = R::new(list.x, list.y + (vi - scroll) as i32 * row_h, list.w, row_h);
        let cur = vi == l.cur;
        let hov = ui.hover(r);
        if cur || hov {
            ui.cv.pxbox(R::new(r.x, r.y, r.w, r.h - 2), &BoxStyle::new(if cur { t.selection.alpha(0.88) } else { t.glass_panel() }, if cur { t.red } else { t.border }).bevel(cur));
        }
        if cur {
            ui.cv.fill(R::new(r.x, r.y + 2, 2, r.h - 6), t.ember);
        }
        ui.zone(r, Act::LRun(vi), Cur::Pointer);
        let mut x = r.x + 10;
        let cy = r.y + (r.h - 2) / 2;
        match &it.kind {
            Kind::Pin(_) => {
                ui.cv.icon("pin", x, cy - 7, 2, t.red);
                x += 24;
            }
            Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Folder(_) => {
                ui.cv.icon(&it.icon, x, cy - 7, 2, t.red);
                x += 26;
            }
            Kind::App(_) | Kind::Win(_) => {
                ui.app_icon(&it.icon, x, cy - 8, 16, 1.0);
                x += 26;
            }
            Kind::Web(_) => {
                if it.icon == "ddg" {
                    draw_ddg_icon(ui, x, cy);
                } else {
                    draw_yt_icon(ui, x, cy);
                }
                x += 28;
            }
            Kind::Yt(id) => {
                let b = R::new(x, cy - YT_TH / 2 - 1, YT_TW + 2, YT_TH + 2);
                ui.cv.fill(b, if cur { t.ember } else { t.border });
                let tk = format!("yt:{id}");
                match l.thumbs.get(&tk) {
                    Some(Some(img)) => ui.cv.image_scaled(img, R::new(b.x + 1, b.y + 1, YT_TW, YT_TH), 1.0),
                    _ => {
                        ui.cv.fill(R::new(b.x + 1, b.y + 1, YT_TW, YT_TH), t.surface);
                        draw_yt_icon(ui, b.x + (b.w - 22) / 2, b.y + b.h / 2);
                    }
                }
                x += YT_TW + 12;
            }
            Kind::Clip(_) => {}
        }
        // картинка из буфера: миниатюра (пока не готова или не декодируется — значок)
        let thumb = l.clip.then(|| thumb_key(l, &it.kind)).flatten();
        if let Some(k) = &thumb {
            let b = R::new(x, cy - TH / 2 - 1, TW + 2, TH + 2);
            ui.cv.fill(b, t.border);
            match l.thumbs.get(k) {
                Some(Some(img)) => ui.cv.image_scaled(img, R::new(b.x + 1, b.y + 1, YT_TW, YT_TH), 1.0),
                _ => {
                    ui.cv.fill(R::new(b.x + 1, b.y + 1, TW, TH), t.surface);
                    ui.cv.icon("image", b.x + (b.w - 14) / 2, b.y + (b.h - 14) / 2, 2, t.text_faint);
                }
            }
            x += TW + 10;
        }
        let label = thumb.as_ref().and_then(|_| binary_label(&it.name));
        let name = label.as_deref().unwrap_or(&it.name);
        let nc = if cur { t.text_hi } else { t.text };
        if matches!(it.kind, Kind::Yt(_)) {
            let text_w = (r.right() - x - 14).max(60);
            ui.cv.text_in(ui.f, PX, R::new(x, r.y + 6, text_w, 18), name, nc);
            if !it.sub.is_empty() {
                let sc = if cur { t.text } else { t.text_faint };
                ui.cv.text_in(ui.f, PX, R::new(x, r.y + 24, text_w, 16), &it.sub, sc);
            }
        } else {
            let is_win = matches!(it.kind, Kind::Win(_));
            let win_pw = if is_win { ui.f.width(PX, "WINDOW") + 12 } else { 0 };
            if is_win {
                let pr = R::new(r.right() - win_pw - 10, r.y + (r.h - 18) / 2, win_pw, 18);
                ui.cv.rounded_fill(pr, 4, if cur { t.ember.alpha(0.22) } else { t.surface_hi });
                ui.cv.rounded_outline(pr, 4, 1, if cur { t.ember } else { t.border });
                ui.cv.text_center(ui.f, PX, pr, "WINDOW", if cur { t.text_hi } else { t.text });
            }
            let maxw = if l.clip {
                list.w - (x - r.x) - 70
            } else if matches!(it.kind, Kind::Web(_)) {
                list.w - (x - r.x) - 190
            } else if is_win {
                list.w - 230 - win_pw
            } else {
                list.w - 230
            };
            let raw = !matches!(it.kind, Kind::Sys(_));
            let nw = if raw { ui.f.width(PX, name) } else { ui.w(PX, name) }.min(maxw.max(80));
            if raw {
                ui.cv.text_in(ui.f, PX, R::new(x, r.y, nw, r.h - 2), name, nc);
            } else {
                ui.text_in(PX, R::new(x, r.y, nw, r.h - 2), name, nc);
            }
            if !it.sub.is_empty() {
                let sx = x + nw + 10;
                let right_pad = if is_win { win_pw + 18 } else { 16 };
                let sr = R::new(sx, r.y, (r.right() - sx - right_pad).max(20), r.h - 2);
                let sc = if cur { t.text } else { t.text_faint };
                if matches!(it.kind, Kind::App(_) | Kind::File(_) | Kind::Web(_)) {
                    ui.cv.text_in(ui.f, PX, sr, &it.sub, sc);
                } else {
                    ui.text_in(PX, sr, &it.sub, sc);
                }
            }
        }
        // в буфере: закрепить и удалить на выбранной строке
        if l.clip && (cur || hov) {
            let pinned = matches!(it.kind, Kind::Pin(_));
            ui.button(R::new(r.right() - 54, r.y + 3, 24, 22), "", "pin", Tone::Ghost, pinned, true, Act::LPin(vi));
            ui.button(R::new(r.right() - 28, r.y + 3, 24, 22), "", "trash", Tone::Ghost, false, true, Act::LDel(vi));
        }
    }
    ui.cv.pop_clip();
    if l.items.is_empty() {
        let q = l.field.text.trim();
        let msg = if l.clip {
            "буфер пуст"
        } else if q.starts_with('/') && q.len() > 1 && l.files.0 != q[1..].trim().to_lowercase() {
            "ищу файлы…"
        } else if q == "/" {
            "/имя — файлы в домашней папке"
        } else if q == ">" {
            ">команда — выполнить в терминале"
        } else {
            "ничего не нашлось"
        };
        ui.text_center(PX, R::new(list.x, list.y + 20, list.w, 20), msg, t.text_faint);
    }

    // строка подсказок внизу
    let hint = if l.clip { "Enter — скопировать · Ctrl+P — закрепить · Del — удалить · Tab — программы" } else { "Enter — launch · wb — DuckDuckGo · wk — Wikipedia · yt — YouTube (Ctrl+Space preview) · = calc · > cmd · / files · ? settings" };
    let _ = hint;
}
fn draw_grid(ui: &mut Ui, st: &State, area: R, _fr: R, _fx: i32) {
    let t = ui.t;
    let l = &st.launcher;
    let n = l.items.len();

    if n == 0 {
        ui.text_center(PX, R::new(area.x, area.y + 36, area.w, 20), "ничего не нашлось", t.text_faint);
        let hint = "Enter — launch · ←↑↓→ — select · = calc · > cmd · / files · ? settings · Tab — clip";
        let _ = hint;
        return;
    }

    let pages = n.div_ceil(GRID_PAGE);
    let page = (l.cur / GRID_PAGE).min(pages.saturating_sub(1));
    let start = page * GRID_PAGE;
    let pager_h = if pages > 1 { 24 } else { 0 };
    let grid_h = (area.h - pager_h).max(120);

    let gap_x = 10;
    let gap_y = 10;
    let cell_w = ((area.w - gap_x * (GRID_COLS as i32 - 1)) / GRID_COLS as i32).max(64);
    let cell_h = ((grid_h - gap_y * (GRID_ROWS as i32 - 1)) / GRID_ROWS as i32).max(74);
    let total_w = cell_w * GRID_COLS as i32 + gap_x * (GRID_COLS as i32 - 1);
    let ox = area.x + (area.w - total_w) / 2;
    let oy = area.y + 2;
    let icon_sz = if cell_h >= 88 { 40 } else { 32 };

    ui.cv.push_clip(area);
    for (slot, it) in l.items.iter().enumerate().skip(start).take(GRID_PAGE) {
        let local = slot - start;
        let col = (local % GRID_COLS) as i32;
        let row = (local / GRID_COLS) as i32;
        let r = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);

        let cur = slot == l.cur;
        let hov = ui.hover(r);
        let bg = if cur {
            t.selection
        } else if hov {
            t.surface_hi
        } else {
            t.surface
        };
        let bd = if cur {
            t.red
        } else if hov {
            t.text_faint
        } else {
            t.border
        };

        // Pixel app box tile
        ui.cv.pxbox(r, &BoxStyle::new(bg, bd).bevel(cur));
        if cur {
            ui.cv.fill(R::new(r.x + 2, r.y + 1, r.w - 4, 2), t.ember);
        }
        ui.zone(r, Act::LRun(slot), Cur::Pointer);

        // Centered icon
        let iy = r.y + ((cell_h - icon_sz - 28) / 2).clamp(8, 16);
        match &it.kind {
            Kind::App(_) | Kind::Win(_) => {
                let ix = r.x + (r.w - icon_sz) / 2;
                ui.app_icon(&it.icon, ix, iy, icon_sz, 1.0);
            }
            Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Pin(_) | Kind::Clip(_) | Kind::Folder(_) | Kind::Web(_) | Kind::Yt(_) => {
                let scale = if icon_sz >= 40 { 3 } else { 2 };
                let glyph_px = 7 * scale;
                let ix = r.x + (r.w - glyph_px) / 2;
                let ic_y = iy + (icon_sz - glyph_px) / 2;
                ui.cv.icon(if it.icon.is_empty() { "folder" } else { &it.icon }, ix, ic_y, scale, if cur { t.ember } else { t.red });
            }
        }

        // Centered 1-2 line wrapped app name
        let raw = !matches!(it.kind, Kind::Sys(_));
        let name: &str = if raw { &it.name } else { crate::i18n::tr(&it.name) };
        let pad_x = 6;
        let label_y = iy + icon_sz + 6;
        let label_h = (r.bottom() - label_y - 4).max(14);
        let label_w = (r.w - pad_x * 2).max(20);
        let nc = if cur { t.text_hi } else { t.text };

        let lines = ui.f.wrap(PX, name, label_w, 2);
        let lh = 13;
        let total_th = (lines.len() as i32 * lh).max(lh);
        let start_ty = label_y + ((label_h - total_th) / 2).max(0);
        for (li, line) in lines.iter().enumerate() {
            let lw = ui.f.width(PX, line);
            let ty = start_ty + li as i32 * lh;
            if lw <= label_w {
                let lx = r.x + (r.w - lw) / 2;
                ui.cv.text_in(ui.f, PX, R::new(lx, ty, lw + 2, lh), line, nc);
            } else {
                ui.cv.text_in(ui.f, PX, R::new(r.x + pad_x, ty, label_w, lh), line, nc);
            }
        }
    }
    ui.cv.pop_clip();

    // GNOME-style page dots (shown only when apps span more than 1 page)
    if pages > 1 {
        let dot_w = 14;
        let dot_gap = 6;
        let strip_w = pages as i32 * dot_w + (pages as i32 - 1) * dot_gap;
        let sx = area.x + (area.w - strip_w) / 2;
        let py = area.bottom() - 16;

        for p in 0..pages {
            let dr = R::new(sx + p as i32 * (dot_w + dot_gap), py, dot_w, 12);
            let active = p == page;
            let hov = ui.hover(dr);
            let bar_r = if active {
                R::new(dr.x, dr.y + 4, dot_w, 4)
            } else {
                R::new(dr.x + 3, dr.y + 4, dot_w - 6, 4)
            };
            let col = if active {
                t.red
            } else if hov {
                t.text
            } else {
                t.border
            };
            ui.cv.fill(bar_r, col);
            ui.zone(dr, Act::LPage(p), Cur::Pointer);
        }
    }

    let hint = if pages > 1 {
        "Enter — launch · ←↑↓→ — select · PgUp/PgDn or scroll — pages · Tab — clip"
    } else {
        "Enter — launch · ←↑↓→ — select · = calc · > cmd · / files · ? settings · Tab — clip"
    };
    let _ = hint;
}
/// True when the fullscreen Floating launcher grid is active (not Quick, not Clipboard,
/// not keyword search, and no folder overlay open).
pub fn is_float(st: &State) -> bool {
    st.modal == Some(crate::app::Modal::Launcher)
        && !st.launcher.quick
        && !st.launcher.clip
        && st.set.launcher_layout == "float"
        && st.launcher.open_folder.is_none()
        && !st.launcher.is_web_list()
}

#[derive(Clone, Copy)]
struct FloatCamState {
    pos: f32,
    target: f32,
    vel: f32,
    pages: usize,
    last_page: usize,
    stage_r: R,
    page_stride: f32,
    pressing: bool,
    on_app_tile: bool,
    dragging: bool,
    press_x: f32,
    press_y: f32,
    press_at: Option<Instant>,
    drag_start_pos: f32,
    last_drag_x: f32,
    last_drag_at: Option<Instant>,
    drag_vel: f32,
    wheel_accum: f32,
    last_wheel_at: Option<Instant>,
    wheel_cooldown_at: Option<Instant>,
    drag_edge_dir: i8,
    drag_edge_at: Option<Instant>,
    last_at: Option<Instant>,
    init: bool,
}

impl FloatCamState {
    const fn initial() -> Self {
        Self {
            pos: 0.0,
            target: 0.0,
            vel: 0.0,
            pages: 1,
            last_page: 0,
            stage_r: R::new(0, 0, 0, 0),
            page_stride: 1200.0,
            pressing: false,
            on_app_tile: false,
            dragging: false,
            press_x: 0.0,
            press_y: 0.0,
            press_at: None,
            drag_start_pos: 0.0,
            last_drag_x: 0.0,
            last_drag_at: None,
            drag_vel: 0.0,
            wheel_accum: 0.0,
            last_wheel_at: None,
            wheel_cooldown_at: None,
            drag_edge_dir: 0,
            drag_edge_at: None,
            last_at: None,
            init: false,
        }
    }
}

thread_local! {
    static FLOAT_CAM: std::cell::Cell<FloatCamState> =
        const { std::cell::Cell::new(FloatCamState::initial()) };
}

pub fn reset_float_cam() {
    FLOAT_CAM.with(|cell| cell.set(FloatCamState::initial()));
    reset_float_hover();
}

/// Begin tracking a potential left-click drag-to-slide gesture on the fullscreen Floating grid.
pub fn float_drag_press(st: &State, mx: f32, my: f32) -> bool {
    if !is_float(st) {
        return false;
    }
    FLOAT_CAM.with(|cell| {
        let mut s = cell.get();
        if s.stage_r.w <= 0 || s.stage_r.h <= 0 {
            return false;
        }
        let in_stage = mx >= s.stage_r.x as f32
            && mx <= s.stage_r.right() as f32
            && my >= s.stage_r.y as f32
            && my <= s.stage_r.bottom() as f32;
        if !in_stage {
            return false;
        }
        let can_folder = st.launcher.use_folders && !st.launcher.clip && st.launcher.field.text.trim().is_empty();
        let on_app_tile = can_folder
            && st.launcher.tile_rects.borrow().iter().any(|(slot, r)| {
                r.contains(mx as f64, my as f64)
                    && st.launcher.items.get(*slot).is_some_and(|it| matches!(it.kind, Kind::App(_) | Kind::Folder(_)))
            });
        // Pressing directly on an App or Folder tile: let tile drag rearrange / group immediately!
        // Dragging any empty space, gap, or margin slides pages 1:1.
        if on_app_tile {
            return false;
        }
        let now = Instant::now();
        s.pressing = true;
        s.on_app_tile = on_app_tile;
        s.dragging = false;
        s.press_x = mx;
        s.press_y = my;
        s.press_at = Some(now);
        s.drag_start_pos = s.pos;
        s.last_drag_x = mx;
        s.last_drag_at = Some(now);
        s.drag_vel = 0.0;
        s.vel = 0.0;
        cell.set(s);
        true
    })
}

/// Update 1:1 horizontal page slide while dragging on the fullscreen Floating grid.
/// Returns `true` once actively sliding pages (takes priority over folder drag / close-on-click).
pub fn float_drag_motion(st: &mut State, mx: f32, my: f32) -> bool {
    if !is_float(st) {
        FLOAT_CAM.with(|cell| {
            let mut s = cell.get();
            s.pressing = false;
            s.dragging = false;
            cell.set(s);
        });
        return false;
    }
    let mut clear_folder_drag = false;
    let active = FLOAT_CAM.with(|cell| {
        let mut s = cell.get();
        if !s.pressing {
            return false;
        }
        let dx_total = mx - s.press_x;
        let dy_total = my - s.press_y;
        if !s.dragging {
            if s.on_app_tile {
                let held_long = s.press_at.is_some_and(|t| t.elapsed().as_millis() >= 220);
                let vertical_drag = dy_total.abs() >= 7.0 && dy_total.abs() > dx_total.abs() * 1.15;
                let folder_active = st.launcher.drag.as_ref().is_some_and(|d| d.active);
                if held_long || vertical_drag || folder_active {
                    s.pressing = false;
                    cell.set(s);
                    return false;
                }
            }
            if dx_total.abs() >= 7.0 {
                s.dragging = true;
                clear_folder_drag = true;
            }
        }
        if s.dragging {
            let now = Instant::now();
            let dt = s
                .last_drag_at
                .map(|at| at.elapsed().as_secs_f32().clamp(0.002, 0.050))
                .unwrap_or(0.016);
            let stride = s.page_stride.max(320.0);
            let step_pages = -(mx - s.last_drag_x) / stride;
            let inst_vel = (step_pages / dt).clamp(-14.0, 14.0);
            s.drag_vel = s.drag_vel * 0.55 + inst_vel * 0.45;
            s.last_drag_x = mx;
            s.last_drag_at = Some(now);

            let max_p = s.pages.saturating_sub(1) as f32;
            let raw_pos = s.drag_start_pos - dx_total / stride;
            let new_pos = if raw_pos < 0.0 {
                raw_pos * 0.26
            } else if raw_pos > max_p {
                max_p + (raw_pos - max_p) * 0.26
            } else {
                raw_pos
            };
            s.pos = new_pos;
            s.target = new_pos.clamp(0.0, max_p);
            s.vel = 0.0;
            s.last_at = Some(now);
            cell.set(s);
            true
        } else {
            cell.set(s);
            false
        }
    });
    if clear_folder_drag {
        st.launcher.drag = None;
    }
    active
}

/// Finish left-click drag-to-slide with velocity-aware page snapping.
/// Returns `true` if a page slide occurred (suppressing accidental click-to-launch / click-to-close).
pub fn float_drag_release(st: &mut State) -> bool {
    if !is_float(st) {
        FLOAT_CAM.with(|cell| {
            let mut s = cell.get();
            s.pressing = false;
            s.dragging = false;
            cell.set(s);
        });
        return false;
    }
    let mut new_page: Option<usize> = None;
    let was_drag = FLOAT_CAM.with(|cell| {
        let mut s = cell.get();
        if !s.pressing {
            return false;
        }
        let was_dragging = s.dragging;
        s.pressing = false;
        s.dragging = false;
        if was_dragging {
            let max_p = s.pages.saturating_sub(1) as f32;
            let stale = s
                .last_drag_at
                .map(|at| at.elapsed().as_secs_f32() > 0.10)
                .unwrap_or(true);
            let v = if stale { 0.0 } else { s.drag_vel };
            let start_p = s.drag_start_pos.round().clamp(0.0, max_p);
            let disp = s.pos - start_p;
            let dest = if disp.abs() >= 0.85 {
                (s.pos + (v * 0.14).clamp(-1.0, 1.0)).round().clamp(0.0, max_p)
            } else if v.abs() >= 0.70 {
                (start_p + v.signum()).clamp(0.0, max_p)
            } else if disp.abs() >= 0.16 {
                (start_p + disp.signum()).clamp(0.0, max_p)
            } else {
                start_p
            };
            let dest_idx = dest.round() as usize;
            s.target = dest;
            s.last_page = dest_idx;
            s.vel = v.clamp(-9.0, 9.0);
            s.last_at = Some(Instant::now());
            new_page = Some(dest_idx);
        }
        cell.set(s);
        was_dragging
    });
    if let Some(p) = new_page {
        let n = st.launcher.items.len();
        if n > 0 {
            st.launcher.cur = (p * GRID_PAGE).min(n - 1);
        }
    }
    was_drag
}

/// Smooth vertical mouse-wheel or horizontal two-finger trackpad scroll anywhere on the Floating grid.
pub fn float_wheel_scroll(st: &mut State, mx: f32, my: f32, dv: f32, dh: f32, discrete: bool) -> bool {
    if !is_float(st) {
        return false;
    }
    let delta = if dh.abs() > dv.abs() * 1.15 { dh } else { dv };
    if delta.abs() < 0.01 {
        return false;
    }
    let mut target_page: Option<usize> = None;
    let handled = FLOAT_CAM.with(|cell| {
        let mut s = cell.get();
        if s.stage_r.w <= 0 || s.stage_r.h <= 0 {
            return false;
        }
        let in_stage = mx >= s.stage_r.x as f32
            && mx <= s.stage_r.right() as f32
            && my >= s.stage_r.y as f32
            && my <= s.stage_r.bottom() as f32;
        if !in_stage {
            return false;
        }
        let now = Instant::now();
        if s.pages <= 1 {
            s.vel = (s.vel + delta.signum() * 1.4).clamp(-4.0, 4.0);
            s.last_at = Some(now);
            cell.set(s);
            return true;
        }
        let step_dir: isize = if discrete {
            s.wheel_accum = 0.0;
            if delta > 0.0 { 1 } else { -1 }
        } else {
            // Smooth touchpad scroll: accumulate delta + short post-flip cooldown so 1 flick = 1 page
            if s.wheel_cooldown_at.is_some_and(|t| t.elapsed().as_millis() < 180) {
                s.last_wheel_at = Some(now);
                cell.set(s);
                return true;
            }
            if s.last_wheel_at.is_some_and(|t| t.elapsed().as_millis() > 240) {
                s.wheel_accum = 0.0;
            }
            s.last_wheel_at = Some(now);
            s.wheel_accum += delta;
            if s.wheel_accum.abs() >= 0.85 {
                let dir = if s.wheel_accum > 0.0 { 1 } else { -1 };
                s.wheel_accum = 0.0;
                s.wheel_cooldown_at = Some(now);
                dir
            } else {
                cell.set(s);
                return true;
            }
        };

        let cur_p = s.target.round().clamp(0.0, s.pages.saturating_sub(1) as f32) as isize;
        let next_p = (cur_p + step_dir).clamp(0, s.pages.saturating_sub(1) as isize) as usize;
        if next_p as isize != cur_p {
            s.target = next_p as f32;
            s.last_page = next_p;
            s.vel = (s.vel + step_dir as f32 * 3.2).clamp(-11.0, 11.0);
            target_page = Some(next_p);
        } else {
            // Tactile rubber-band bounce at first / last page
            s.vel = (s.vel + step_dir as f32 * 2.2).clamp(-6.0, 6.0);
        }
        s.last_at = Some(now);
        cell.set(s);
        true
    });
    if let Some(p) = target_page {
        let n = st.launcher.items.len();
        if n > 0 {
            st.launcher.cur = (p * GRID_PAGE).min(n - 1);
        }
    }
    handled
}

#[derive(Clone, Copy)]
struct FloatHoverState {
    cur_slot: Option<usize>,
    prev_slot: Option<usize>,
    changed_at: Option<Instant>,
}

impl FloatHoverState {
    const fn initial() -> Self {
        Self {
            cur_slot: None,
            prev_slot: None,
            changed_at: None,
        }
    }
}

thread_local! {
    static FLOAT_HOV: std::cell::Cell<FloatHoverState> =
        const { std::cell::Cell::new(FloatHoverState::initial()) };
}

fn reset_float_hover() {
    FLOAT_HOV.with(|c| c.set(FloatHoverState::initial()));
}

fn draw_fullscreen_grid(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let l = &st.launcher;
    let n = l.items.len();
    let folder_open = l.open_folder.is_some();
    let can_folder = l.use_folders && !l.clip && l.field.text.trim().is_empty();

    l.tile_rects.borrow_mut().clear();
    if !folder_open {
        ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);
    }

    // Centered search bar near the top (directly below top bar)
    let search_w = (w * 34 / 100).clamp(360, 560).min(w - 48);
    let search_h = 36;
    let search_x = (w - search_w) / 2;
    let search_y = (h * 3 / 100).clamp(18, 32);
    let kw_active = if !l.clip { split_keyword(&l.field.text).map(|(k, _)| k) } else { None };
    let field = if let Some(kw) = kw_active {
        let badge = R::new(search_x, search_y, 38, search_h);
        draw_kw_badge(ui, kw, badge);
        R::new(search_x + 44, search_y, (search_w - 44).max(160), search_h)
    } else {
        R::new(search_x, search_y, search_w, search_h)
    };
    ui.field(
        field,
        &l.field,
        "Type to search…",
        !folder_open,
        false,
        Act::Block,
    );
    let real_bottom_dock = st.set.dock && st.set.dock_hide == "never" && st.set.dock_side == "bottom";
    let embed_dock = !real_bottom_dock;
    let dock_clear = if embed_dock {
        (st.set.dock_size + 24 + crate::dock::MARGIN + 12).max(74)
    } else {
        14
    };

    if kw_active.is_some() {
        let pw = (w - 36).max(640);
        let top = field.bottom() + 20;
        let bot_pad = if embed_dock { dock_clear + 12 } else { 24 };
        let ph = (h - top - bot_pad).max(320);
        let panel = R::new((w - pw) / 2, top, pw, ph);
        ui.zone(panel, Act::Block, Cur::Default);
        draw_keyword_results(ui, st, panel, true);
        if embed_dock {
            crate::dock::draw_embedded_bottom(ui, st, w, h, true);
        }
        return;
    }

    if n == 0 {
        ui.text_center(PX, R::new(0, h / 2 - 12, w, 24), "ничего не нашлось", t.text_faint);
        if embed_dock {
            crate::dock::draw_embedded_bottom(ui, st, w, h, true);
        }
        return;
    }

    let pages = n.div_ceil(GRID_PAGE);
    let page = (l.cur / GRID_PAGE).min(pages.saturating_sub(1));

    let pager_h = if pages > 1 { 28 } else { 0 };
    let top_pad = (h * 2 / 100).clamp(18, 30);
    let stage_top = field.bottom() + top_pad;
    let stage_bot = h - dock_clear - pager_h - 14;
    let stage_h = (stage_bot - stage_top).max(200);

    let side_pad = (w * 5 / 100).clamp(28, 108);
    let avail_w = (w - side_pad * 2).min(1660).max(640);

    let gap_x = (avail_w / 76).clamp(14, 24);
    let gap_y = (stage_h / 28).clamp(16, 28);
    let cell_w = ((avail_w - gap_x * (GRID_COLS as i32 - 1)) / GRID_COLS as i32).clamp(110, 176);
    let cell_h = ((stage_h - gap_y * (GRID_ROWS as i32 - 1)) / GRID_ROWS as i32).clamp(106, 172);

    let page_stride = (avail_w as f32 + 120.0).max(w as f32 * 0.88);
    let stage_r = R::new(0, field.bottom() + 4, w, (h - dock_clear - 4 - (field.bottom() + 4)).max(40));
    let anim_on = st.set.animations && !st.set.lite;
    let speed = st.set.anim_speed.clamp(0.25, 2.5);

    let active_drag = l.drag.as_ref().filter(|d| d.active && !d.from_folder);
    // Step smooth spring camera for drag-to-slide, mouse-wheel, pager click, keyboard & drag edge-flip
    let (cam_pos, is_sliding, active_page, edge_hint) = FLOAT_CAM.with(|cell| {
        let mut s = cell.get();
        let now = Instant::now();
        s.pages = pages;
        s.stage_r = stage_r;
        s.page_stride = page_stride;

        let max_p = pages.saturating_sub(1) as f32;
        if !s.init || !anim_on {
            s.pos = page as f32;
            s.target = page as f32;
            s.vel = 0.0;
            s.last_page = page;
            s.drag_edge_dir = 0;
            s.drag_edge_at = None;
            s.last_at = Some(now);
            s.init = true;
            cell.set(s);
            return (s.pos, s.dragging, page, 0_i8);
        }

        // While holding a dragged App or Folder near left/right edge, auto-flip pages cleanly
        let mut edge_dir: i8 = 0;
        if let Some(d) = active_drag {
            if pages > 1 {
                let cur_tp = s.target.round().clamp(0.0, max_p) as usize;
                let dx_local = d.x - ui.cv.ox as f64;
                if dx_local < 76.0 && cur_tp > 0 {
                    edge_dir = -1;
                } else if dx_local > (w as f64 - 76.0) && cur_tp + 1 < pages {
                    edge_dir = 1;
                }
                if edge_dir != 0 {
                    if s.drag_edge_dir != edge_dir || s.drag_edge_at.is_none() {
                        s.drag_edge_dir = edge_dir;
                        s.drag_edge_at = Some(now);
                    } else if s.drag_edge_at.is_some_and(|t| t.elapsed().as_millis() >= 360) {
                        let next_tp = (cur_tp as isize + edge_dir as isize).clamp(0, pages.saturating_sub(1) as isize) as usize;
                        s.target = next_tp as f32;
                        s.vel = (s.vel + edge_dir as f32 * 3.0).clamp(-11.0, 11.0);
                        s.drag_edge_at = Some(now + std::time::Duration::from_millis(240));
                    }
                } else {
                    s.drag_edge_dir = 0;
                    s.drag_edge_at = None;
                }
            }
        } else {
            s.drag_edge_dir = 0;
            s.drag_edge_at = None;
        }

        if !s.dragging {
            if active_drag.is_none() && page != s.last_page {
                let dir = if page > s.last_page { 1.0_f32 } else { -1.0_f32 };
                s.target = page as f32;
                s.last_page = page;
                s.vel = (s.vel + dir * 2.4).clamp(-11.0, 11.0);
            } else {
                s.target = s.target.clamp(0.0, max_p);
            }
            let dt = s
                .last_at
                .map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045))
                .unwrap_or(0.016);
            let delta = s.target - s.pos;
            if delta.abs() < 0.0012 && s.vel.abs() < 0.006 {
                s.pos = s.target;
                s.vel = 0.0;
            } else {
                let k = 240.0 / (speed * speed);
                let damp = 26.0 / speed;
                let acc = k * delta - damp * s.vel;
                s.vel += acc * dt;
                s.pos = (s.pos + s.vel * dt).clamp(-0.35, max_p + 0.35);
            }
        }
        s.last_at = Some(now);
        let moving = s.dragging || edge_dir != 0 || (s.pos - s.target).abs() > 0.0012 || s.vel.abs() > 0.006;
        let ap = if active_drag.is_some() { s.target.round().clamp(0.0, max_p) as usize } else { page };
        cell.set(s);
        (s.pos, moving, ap, edge_dir)
    });
    if is_sliding {
        ui.anim = true;
    }

    let icon_sz = if cell_h >= 132 {
        56
    } else if cell_h >= 114 {
        52
    } else {
        44
    };

    let base_opacity = ui.cv.opacity;
    let p_lo = (cam_pos.floor() as isize).clamp(0, pages.saturating_sub(1) as isize) as usize;
    let p_hi = (cam_pos.ceil() as isize).clamp(0, pages.saturating_sub(1) as isize) as usize;

    let clip_stage = R::new(0, (stage_top - 8).max(field.bottom() + 2), w, (stage_bot - stage_top + 16).max(40));
    ui.cv.push_clip(clip_stage);

    let full_grid_h = cell_h * GRID_ROWS as i32 + gap_y * (GRID_ROWS as i32 - 1);
    let mut last_grid_bottom = stage_top + ((stage_h - full_grid_h) / 2).max(0) + full_grid_h;

    // Pre-scan which tile on the active page is hovered for smooth icon lift/settle (no gliding box/blur)
    let mut hovered_slot: Option<usize> = None;
    if !folder_open && !is_sliding && active_drag.is_none() {
        let start = active_page * GRID_PAGE;
        let on_page = n.saturating_sub(start).min(GRID_PAGE);
        if on_page > 0 {
            let used_cols = if pages == 1 && on_page < GRID_COLS { on_page } else { GRID_COLS };
            let used_rows = if pages == 1 { on_page.div_ceil(GRID_COLS).max(1) } else { GRID_ROWS };
            let grid_w = cell_w * used_cols as i32 + gap_x * (used_cols as i32 - 1).max(0);
            let grid_h = cell_h * used_rows as i32 + gap_y * (used_rows as i32 - 1).max(0);
            let rel = active_page as f32 - cam_pos;
            if rel.abs() < 0.15 {
                let page_dx = (rel * page_stride).round() as i32;
                let ox = (w - grid_w) / 2 + page_dx;
                let oy = stage_top + ((stage_h - grid_h) / 2).max(0);
                for local in 0..on_page {
                    let col = (local % GRID_COLS) as i32;
                    let row = (local / GRID_COLS) as i32;
                    let r = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);
                    if ui.hover(r) {
                        hovered_slot = Some(start + local);
                        break;
                    }
                }
            }
        }
    }

    let (hov_cur, hov_prev, hov_lift_ease, hov_anim) = FLOAT_HOV.with(|cell| {
        let mut hs = cell.get();
        if hovered_slot != hs.cur_slot {
            hs.prev_slot = hs.cur_slot;
            hs.cur_slot = hovered_slot;
            hs.changed_at = Some(Instant::now());
        }
        let mut anim = false;
        let lift_dur = if anim_on { 210.0 * speed } else { 0.0 };
        let lift_k = if lift_dur <= 0.0 {
            1.0_f32
        } else if let Some(at) = hs.changed_at {
            let u = (at.elapsed().as_secs_f32() * 1000.0 / lift_dur).clamp(0.0, 1.0);
            if u < 1.0 {
                anim = true;
            }
            1.0 - (1.0 - u).powi(3)
        } else {
            1.0
        };
        cell.set(hs);
        (hs.cur_slot, hs.prev_slot, lift_k, anim)
    });
    if hov_anim {
        ui.anim = true;
    }

    for p_idx in p_lo..=p_hi {
        let start = p_idx * GRID_PAGE;
        let on_page = n.saturating_sub(start).min(GRID_PAGE);
        if on_page == 0 {
            continue;
        }
        let used_cols = if pages == 1 && on_page < GRID_COLS { on_page } else { GRID_COLS };
        let used_rows = if pages == 1 { on_page.div_ceil(GRID_COLS).max(1) } else { GRID_ROWS };
        let grid_w = cell_w * used_cols as i32 + gap_x * (used_cols as i32 - 1).max(0);
        let grid_h = cell_h * used_rows as i32 + gap_y * (used_rows as i32 - 1).max(0);
        let rel = p_idx as f32 - cam_pos;
        let page_dx = (rel * page_stride).round() as i32;
        let ox = (w - grid_w) / 2 + page_dx;
        let oy = stage_top + ((stage_h - grid_h) / 2).max(0);
        if p_idx == page {
            last_grid_bottom = oy + grid_h;
        }

        let page_alpha = (1.0 - rel.abs() * 0.72).clamp(0.12, 1.0);
        ui.cv.opacity = (base_opacity * page_alpha).clamp(0.0, 1.0);
        let interactive_page = !folder_open && p_idx == active_page && rel.abs() < 0.15;

        for (slot, it) in l.items.iter().enumerate().skip(start).take(GRID_PAGE) {
            let local = slot - start;
            let col = (local % GRID_COLS) as i32;
            let row = (local / GRID_COLS) as i32;
            let r = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);
            if r.right() < 0 || r.x > w {
                continue;
            }
            let surf_r = R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h);
            if interactive_page {
                l.tile_rects.borrow_mut().push((slot, surf_r));
            }

            let is_drag_src = interactive_page && active_drag.is_some_and(|d| d.index == slot);
            let is_drop_target = interactive_page && active_drag.is_some_and(|d| {
                if d.is_folder || d.index == slot || !surf_r.contains(d.x, d.y) || !matches!(it.kind, Kind::App(_) | Kind::Folder(_)) {
                    return false;
                }
                let u = ((d.x - surf_r.x as f64) / surf_r.w.max(1) as f64).clamp(0.0, 1.0);
                u >= 0.24 && u <= 0.76
            });

            let cur = !folder_open && slot == l.cur;
            let hov = interactive_page && !is_sliding && hov_cur == Some(slot);
            let hov_k = if !interactive_page || is_drag_src || active_drag.is_some() {
                0.0_f32
            } else if hov_cur == Some(slot) {
                hov_lift_ease
            } else if hov_prev == Some(slot) {
                1.0 - hov_lift_ease
            } else {
                0.0
            };
            let lift_px = if is_drag_src || active_drag.is_some() {
                0
            } else if cur {
                (2.0 + hov_k * 5.0).round() as i32
            } else {
                (hov_k * 7.0).round() as i32
            };
            let iy_base = r.y + ((cell_h - icon_sz - 34) / 2).clamp(12, 28);
            let iy = iy_base - lift_px;

            if is_drop_target {
                ui.cv.rounded_fill(r, 14, t.selection.alpha(0.75));
                ui.cv.rounded_outline(r, 14, 2, t.ember);
                let badge = if matches!(it.kind, Kind::Folder(_)) { "+ add" } else { "+ folder" };
                ui.cv.text_center(ui.f, PX, R::new(r.x, r.y + 4, r.w, 14), badge, t.text_hi);
            } else if cur && !is_drag_src && active_drag.is_none() {
                // Clean subtle rounded keyboard-focus ring (keeps the gliding hover spotlight clear & distinct)
                let card_r = r.inset(4);
                ui.cv.rounded_fill(card_r, 14, t.surface.alpha(0.42));
                ui.cv.rounded_outline(card_r, 14, 1, t.red.alpha(0.78));
                let pill_w = 24_i32;
                ui.cv.rounded_fill(R::new(card_r.x + (card_r.w - pill_w) / 2, card_r.bottom() - 5, pill_w, 3), 2, t.ember);
            }
            if interactive_page {
                ui.zone(r, if can_folder { Act::LFloat(slot) } else { Act::LRun(slot) }, Cur::Pointer);
            }
            let alpha = if is_drag_src { 0.25 } else { 1.0 };
            match &it.kind {
                Kind::Folder(fi) => {
                    let box_sz = icon_sz + 8;
                    let fx = r.x + (r.w - box_sz) / 2;
                    let fy = iy - 4;
                    let fr = R::new(fx, fy, box_sz, box_sz);
                    let bd = if is_drop_target { t.ember } else if cur || hov { t.red } else { t.border };
                    ui.cv.pxbox(fr, &BoxStyle::new(t.surface.alpha(0.80), bd).bevel(cur || is_drop_target));
                    if let Some(folder) = l.folders.get(*fi) {
                        let pad = 5;
                        let mg = 4;
                        let mini = ((box_sz - pad * 2 - mg) / 2).max(16);
                        let mut drawn = 0usize;
                        for aid in &folder.apps {
                            if drawn >= 4 {
                                break;
                            }
                            if let Some(a) = st.apps.iter().find(|a| &a.id == aid) {
                                let mc = (drawn % 2) as i32;
                                let mr = (drawn / 2) as i32;
                                ui.app_icon(&a.icon, fr.x + pad + mc * (mini + mg), fr.y + pad + mr * (mini + mg), mini, alpha);
                                drawn += 1;
                            }
                        }
                    }
                }
                Kind::App(_) | Kind::Win(_) => {
                    let ix = r.x + (r.w - icon_sz) / 2;
                    ui.app_icon(&it.icon, ix, iy, icon_sz, alpha);
                }
                Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Pin(_) | Kind::Clip(_) | Kind::Web(_) | Kind::Yt(_) => {
                    let scale = if icon_sz >= 48 { 4 } else { 3 };
                    let glyph_px = 7 * scale;
                    let ix = r.x + (r.w - glyph_px) / 2;
                    let ic_y = iy + (icon_sz - glyph_px) / 2;
                    ui.cv.icon(&it.icon, ix, ic_y, scale, if cur { t.ember } else { t.red });
                }
            }

            let raw = !matches!(it.kind, Kind::Sys(_));
            let name: &str = if raw { &it.name } else { crate::i18n::tr(&it.name) };
            let pad_x = 10;
            let label_y = iy_base + icon_sz + 10;
            let label_h = (r.bottom() - label_y - 6).max(16);
            let label_w = (r.w - pad_x * 2).max(24);
            let nc = if is_drag_src { t.text_faint } else if cur || hov_k > 0.55 { t.text_hi } else { t.text };

            let lines = ui.f.wrap(PX, name, label_w, 2);
            let lh = 14;
            let total_th = (lines.len() as i32 * lh).max(lh);
            let start_ty = label_y + ((label_h - total_th) / 2).max(0);
            for (li, line) in lines.iter().enumerate() {
                let lw = ui.f.width(PX, line);
                let ty = start_ty + li as i32 * lh;
                if lw <= label_w {
                    let lx = r.x + (r.w - lw) / 2;
                    ui.cv.text_in(ui.f, PX, R::new(lx, ty, lw + 2, lh), line, nc);
                } else {
                    ui.cv.text_in(ui.f, PX, R::new(r.x + pad_x, ty, label_w, lh), line, nc);
                }
            }
        }
    }

    ui.cv.pop_clip();
    ui.cv.opacity = base_opacity;
    if let Some(d) = active_drag {
        if let Some(FloatDropTarget::Insert { bar_x, bar_y, bar_h, .. }) = resolve_float_drop(l, d) {
            let bx = bar_x - ui.cv.ox;
            let by = bar_y - ui.cv.oy;
            ui.cv.rounded_fill(R::new(bx - 1, by - 2, 6, bar_h + 4), 3, t.red.alpha(0.32));
            ui.cv.rounded_fill(R::new(bx, by, 4, bar_h), 2, t.ember);
        }
        if edge_hint != 0 {
            let ex = if edge_hint < 0 { 16 } else { w - 52 };
            let er = R::new(ex, stage_top + stage_h / 2 - 36, 36, 72);
            ui.cv.rounded_fill(er, 12, t.selection.alpha(0.82));
            ui.cv.rounded_outline(er, 12, 1, t.ember);
            ui.cv.text_center(ui.f, PX, er, if edge_hint < 0 { "<" } else { ">" }, t.text_hi);
        }
    }

    if pages > 1 {
        let dot_w = 24;
        let dot_gap = 10;
        let step_px = dot_w + dot_gap;
        let strip_w = pages as i32 * dot_w + (pages as i32 - 1) * dot_gap;
        let sx = (w - strip_w) / 2;
        let py = (last_grid_bottom + 16).min(h - dock_clear - 20);

        for p in 0..pages {
            let dr = R::new(sx + p as i32 * step_px, py, dot_w, 16);
            let hov = !folder_open && ui.hover(dr);
            let bar_r = R::new(dr.x + 5, dr.y + 5, dot_w - 10, 6);
            ui.cv.rounded_fill(bar_r, 3, if hov { t.text } else { t.border.alpha(0.85) });
            if !folder_open {
                ui.zone(dr, Act::LPage(p), Cur::Pointer);
            }
        }
        // Smoothly gliding active page pill interpolated at live `cam_pos`
        let act_x = sx + (cam_pos.clamp(0.0, (pages - 1) as f32) * step_px as f32).round() as i32;
        ui.cv.rounded_fill(R::new(act_x, py + 5, dot_w, 6), 3, t.red);
    }

    if embed_dock {
        crate::dock::draw_embedded_bottom(ui, st, w, h, !folder_open);
    }

    if let Some(fid) = &l.open_folder {
        draw_folder_overlay(ui, st, w, h, fid);
    }

    if let Some(d) = l.drag.as_ref().filter(|d| d.active) {
        yami_px::gfx::text_layer();
        let gx = d.x as i32 - ui.cv.ox;
        let gy = d.y as i32 - ui.cv.oy;
        let gw = 104;
        let gh = 92;
        let gr = R::new(gx - gw / 2, gy - gh / 2, gw, gh);
        let outside = d.from_folder && !l.folder_rect.get().contains(d.x, d.y);
        let bd = if outside { t.warn } else { t.ember };
        ui.cv.pxbox(gr, &BoxStyle::new(t.surface_hi.alpha(0.94), bd).bevel(true).shadow(4));
        if d.is_folder {
            let box_sz = 46;
            let fr = R::new(gr.x + (gw - box_sz) / 2, gr.y + 9, box_sz, box_sz);
            ui.cv.pxbox(fr, &BoxStyle::new(t.surface.alpha(0.88), t.ember).bevel(true));
            if let Some(Kind::Folder(fi)) = l.items.get(d.index).map(|it| &it.kind) {
                if let Some(folder) = l.folders.get(*fi) {
                    let pad = 4;
                    let mg = 3;
                    let mini = ((box_sz - pad * 2 - mg) / 2).max(14);
                    let mut drawn = 0usize;
                    for aid in &folder.apps {
                        if drawn >= 4 {
                            break;
                        }
                        if let Some(a) = st.apps.iter().find(|a| &a.id == aid) {
                            let mc = (drawn % 2) as i32;
                            let mr = (drawn / 2) as i32;
                            ui.app_icon(&a.icon, fr.x + pad + mc * (mini + mg), fr.y + pad + mr * (mini + mg), mini, 1.0);
                            drawn += 1;
                        }
                    }
                }
            }
        } else {
            ui.app_icon(&d.icon, gr.x + (gw - 44) / 2, gr.y + 10, 44, 1.0);
        }
        let lbl = if outside { "Remove" } else { &d.name };
        let lw = ui.f.width(PX, lbl).min(gw - 12);
        ui.cv.text_in(ui.f, PX, R::new(gr.x + (gw - lw) / 2, gr.y + 62, lw + 2, 16), lbl, t.text_hi);
    }
}

fn draw_folder_overlay(ui: &mut Ui, st: &State, w: i32, h: i32, fid: &str) {
    let t = ui.t;
    let l = &st.launcher;
    yami_px::gfx::text_layer();
    ui.cv.fill(R::new(0, 0, w, h), t.bg.alpha(0.55));
    ui.zone(R::new(0, 0, w, h), Act::LFolderClose, Cur::Default);

    let apps = folder_app_indices(st, fid);
    let cols = 4usize;
    let rows = apps.len().div_ceil(cols).clamp(1, 3);
    let cw = 600.min(w - 48);
    let cell_h = 110;
    let gap = 12;
    let ch = (76 + rows as i32 * cell_h + (rows as i32 - 1) * gap + 22).min(h - 96);
    let card = R::new((w - cw) / 2, (h - ch) / 2, cw, ch);
    l.folder_rect.set(R::new(card.x + ui.cv.ox, card.y + ui.cv.oy, card.w, card.h));

    ui.frame(card, true);
    ui.zone(card, Act::Block, Cur::Default);

    // Editable folder name + Ungroup & Close buttons
    let name_r = R::new(card.x + 16, card.y + 14, card.w - 152, 32);
    ui.field(name_r, &l.folder_name, "Folder name…", l.editing_folder_name, false, Act::LFolderName);
    ui.button(R::new(card.right() - 126, card.y + 16, 82, 28), "Ungroup", "", Tone::Plain, false, true, Act::LFolderUngroup);
    ui.button(R::new(card.right() - 40, card.y + 16, 26, 28), "", "close", Tone::Danger, false, true, Act::LFolderClose);
    ui.cv.fill(R::new(card.x + 14, card.y + 56, card.w - 28, 1), t.border);

    let pad_x = 18;
    let cell_w = (card.w - pad_x * 2 - (cols as i32 - 1) * gap) / cols as i32;
    let start_y = card.y + 68;
    let icon_sz = 48;
    FOLDER_TILE_RECTS.with(|v| v.borrow_mut().clear());
    let fdrag = l.drag.as_ref().filter(|d| d.active && d.from_folder);

    for (idx, &ai) in apps.iter().enumerate().take(12) {
        let Some(a) = st.apps.get(ai) else { continue };
        let col = (idx % cols) as i32;
        let row = (idx / cols) as i32;
        let r = R::new(card.x + pad_x + col * (cell_w + gap), start_y + row * (cell_h + gap), cell_w, cell_h);
        FOLDER_TILE_RECTS.with(|v| v.borrow_mut().push((idx, R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h))));

        let is_drag_src = fdrag.is_some_and(|d| d.index == idx);
        let cur = !l.editing_folder_name && idx == l.folder_cur;
        let hov = ui.hover(r);
        if (cur || hov) && !is_drag_src && fdrag.is_none() {
            let bg = if cur { t.selection.alpha(0.88) } else { t.glass_panel() };
            let bd = if cur { t.red } else { t.border };
            ui.cv.pxbox(r, &BoxStyle::new(bg, bd).bevel(cur));
            if cur {
                ui.cv.fill(R::new(r.x + 2, r.y + 1, r.w - 4, 2), t.ember);
            }
        }
        ui.zone(r, Act::LFolderApp(idx), Cur::Pointer);

        let iy = r.y + 12;
        ui.app_icon(&a.icon, r.x + (r.w - icon_sz) / 2, iy, icon_sz, if is_drag_src { 0.25 } else { 1.0 });

        let label_y = iy + icon_sz + 8;
        let label_w = (r.w - 12).max(24);
        let nc = if is_drag_src { t.text_faint } else if cur { t.text_hi } else { t.text };
        let lines = ui.f.wrap(PX, &a.name, label_w, 2);
        let lh = 14;
        for (li, line) in lines.iter().enumerate() {
            let lw = ui.f.width(PX, line);
            let ty = label_y + li as i32 * lh;
            if lw <= label_w {
                ui.cv.text_in(ui.f, PX, R::new(r.x + (r.w - lw) / 2, ty, lw + 2, lh), line, nc);
            } else {
                ui.cv.text_in(ui.f, PX, R::new(r.x + 6, ty, label_w, lh), line, nc);
            }
        }
    }
    if let Some(d) = fdrag {
        if l.folder_rect.get().contains(d.x, d.y) {
            if let Some((_, bar_x, bar_y, bar_h)) = FOLDER_TILE_RECTS.with(|v| resolve_slot_insert(&v.borrow(), d.index, d.x, d.y)) {
                let bx = bar_x - ui.cv.ox;
                let by = bar_y - ui.cv.oy;
                ui.cv.rounded_fill(R::new(bx - 1, by - 2, 6, bar_h + 4), 3, t.red.alpha(0.32));
                ui.cv.rounded_fill(R::new(bx, by, 4, bar_h), 2, t.ember);
            }
        }
    }
}
thread_local! {
    static DRAWER_ANIM: std::cell::Cell<(f32, bool)> = const { std::cell::Cell::new((1.0, false)) };
    static DRAWER_WAS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DRAWER_HOV: std::cell::Cell<(Option<usize>, Option<usize>, Option<Instant>)> =
        const { std::cell::Cell::new((None, None, None)) };
}

pub fn set_drawer_anim(t: f32, closing: bool) {
    DRAWER_ANIM.with(|c| c.set((t.clamp(0.0, 1.0), closing)));
}

pub fn set_was_drawer(on: bool) {
    DRAWER_WAS_OPEN.with(|c| c.set(on));
}

pub fn was_drawer() -> bool {
    DRAWER_WAS_OPEN.with(|c| c.get())
}

#[inline]
fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

#[inline]
fn ease_out_quart(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

#[inline]
fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Word-wrap short app description into up to 2 clean lines fitting within `max_w`.
fn wrap_cartridge_info(ui: &mut Ui, text: &str, max_w: i32) -> (String, String) {
    let s = text.trim();
    if s.is_empty() || max_w <= 16 {
        return (String::new(), String::new());
    }
    if ui.f.width(PX, s) <= max_w {
        return (s.to_string(), String::new());
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() {
        return (String::new(), String::new());
    }
    let mut l1 = String::new();
    let mut split_at = 0usize;
    for (i, w) in words.iter().enumerate() {
        let cand = if l1.is_empty() {
            (*w).to_string()
        } else {
            format!("{l1} {w}")
        };
        if !l1.is_empty() && ui.f.width(PX, &cand) > max_w {
            break;
        }
        l1 = cand;
        split_at = i + 1;
    }
    if ui.f.width(PX, &l1) > max_w {
        l1 = ui.f.elide(PX, &l1, max_w);
    }
    let l2 = if split_at < words.len() {
        let rest = words[split_at..].join(" ");
        ui.f.elide(PX, &rest, max_w)
    } else {
        String::new()
    };
    (l1, l2)
}

thread_local! {
    // Smooth horizontal page-slide camera shared by Cartridge Rack & Bento Grid:
    // (cam_page, vel, last_at, last_pages, init)
    static DECK_CAM: std::cell::Cell<(f32, f32, Option<Instant>, usize, bool)> =
        const { std::cell::Cell::new((0.0, 0.0, None, 0, false)) };
}

/// Classify an app item into 1..=5 category bucket (1=WEB, 2=MEDIA, 3=SYS, 4=GAME, 5=UTIL).
fn app_cat_bucket(it: &Item) -> usize {
    match &it.kind {
        Kind::Web(_) => return 1,
        Kind::Yt(_) => return 2,
        Kind::Sys(_) | Kind::Setting(_) | Kind::Cmd(_) => return 3,
        Kind::Calc(_) | Kind::File(_) | Kind::Folder(_) | Kind::Clip(_) | Kind::Pin(_) => {
            return 5
        }
        Kind::App(_) | Kind::Win(_) => {}
    }

    let hay = format!(
        "{} {} {}",
        it.name.to_ascii_lowercase(),
        it.sub.to_ascii_lowercase(),
        it.icon.to_ascii_lowercase()
    );
    let has = |keys: &[&str]| keys.iter().any(|k| hay.contains(k));

    if has(&[
        "game", "gaming", "steam", "lutris", "heroic", "irori", "lootdrop", "prism",
        "minecraft", "retroarch", "mangohud", "proton", "wine", "bottles", "itch",
        "gog", "epic", "ryujinx", "dolphin-emu", "pcsx", "rpcs", "ppsspp", "arcade",
    ]) {
        4
    } else if has(&[
        "browser", "internet", "helium", "zen browser", "firefox", "chrom", "brave",
        "vivaldi", "opera", "edge", "tor", "web", "discord", "vesktop", "telegram",
        "signal", "slack", "element", "matrix", "thunderbird", "mail", "email",
        "torrent", "qbittorrent", "transmission", "network", "vpn", "irc", "chat",
    ]) {
        1
    } else if has(&[
        "media", "music", "audio", "video", "sonora", "spotify", "vlc", "mpv",
        "celluloid", "recorder", "obs", "blender", "gimp", "krita", "inkscape",
        "kdenlive", "audacity", "easyeffects", "rhythmbox", "lollypop", "amberol",
        "stremio", "freetube", "camera", "cheese", "photo", "image", "viewer",
        "gallery", "3d", "modeler", "paint", "draw", "stream", "player", "sound",
    ]) {
        2
    } else if has(&[
        "system", "monitor", "btop", "nvtop", "htop", "terminal", "ghostty", "kitty",
        "alacritty", "foot", "wezterm", "konsole", "shell", "disk", "squirreldisk",
        "gparted", "baobab", "skwd", "wallpaper", "settings", "tweaks", "control",
        "process", "gpu", "cpu", "hardware", "power", "nvidia", "niri", "wayland",
        "bluetooth", "firewall", "update", "package", "dnf", "flatseal", "driver",
    ]) {
        3
    } else {
        5
    }
}

/// Compact uppercase category tag from `app_cat_bucket`.
fn cartridge_cat_tag(it: &Item) -> &'static str {
    match app_cat_bucket(it) {
        1 => "WEB",
        2 => "MEDIA",
        3 => "SYS",
        4 => "GAME",
        _ => "UTIL",
    }
}

/// Fill a rectangle with a crisp 45-deg top-right hardware bevel of `cut` pixels.
fn fill_cartridge_shape(ui: &mut Ui, r: R, cut: i32, c: crate::gfx::C) {
    if r.w <= 0 || r.h <= 0 || c.a() == 0 {
        return;
    }
    let cut = cut.clamp(0, (r.w / 4).min(r.h / 3));
    for dy in 0..cut {
        let trim = cut - dy;
        let w = (r.w - trim).max(0);
        if w > 0 {
            ui.cv.fill(R::new(r.x, r.y + dy, w, 1), c);
        }
    }
    if r.h > cut {
        ui.cv.fill(R::new(r.x, r.y + cut, r.w, r.h - cut), c);
    }
}

/// Stroke a crisp 1px architectural outline with a 45-deg top-right bevel of `cut` pixels.
fn outline_cartridge_shape(ui: &mut Ui, r: R, cut: i32, c: crate::gfx::C) {
    if r.w <= 2 || r.h <= 2 || c.a() == 0 {
        return;
    }
    let cut = cut.clamp(0, (r.w / 4).min(r.h / 3));
    ui.cv.fill(R::new(r.x, r.y, (r.w - cut).max(1), 1), c);
    ui.cv.fill(R::new(r.x, r.bottom() - 1, r.w, 1), c);
    ui.cv.fill(R::new(r.x, r.y, 1, r.h), c);
    ui.cv.fill(R::new(r.right() - 1, r.y + cut, 1, (r.h - cut).max(1)), c);
    for d in 0..=cut {
        ui.cv.fill(R::new(r.right() - 1 - cut + d, r.y + d, 1, 1), c);
    }
}

/// Draw a crisp 8x7 right-pointing launch arrow at (x, y).
fn draw_cartridge_arrow(ui: &mut Ui, x: i32, y: i32, c: crate::gfx::C) {
    ui.cv.fill(R::new(x, y + 3, 7, 1), c);
    ui.cv.fill(R::new(x + 4, y + 1, 1, 5), c);
    ui.cv.fill(R::new(x + 5, y + 2, 1, 3), c);
    ui.cv.fill(R::new(x + 3, y, 1, 1), c);
    ui.cv.fill(R::new(x + 3, y + 6, 1, 1), c);
}

/// Update shared smooth horizontal page-slide camera (`DECK_CAM`).
fn update_page_cam(
    ui: &mut Ui,
    st: &State,
    cur_page: usize,
    pages: usize,
    raw_t: f32,
    animating: bool,
    anim_closing: bool,
    jelly: bool,
) -> f32 {
    let smooth = st.set.smooth_anim();
    let target_page = cur_page as f32;
    DECK_CAM.with(|cell| {
        let (mut pos, mut vel, last_at, last_pages, init) = cell.get();
        let now = Instant::now();
        let reset_now = !init || last_pages != pages || (!anim_closing && animating && raw_t < 0.08);
        if anim_closing {
            if raw_t >= 0.94 {
                cell.set((target_page, 0.0, None, pages, false));
            }
            return pos.clamp(0.0, (pages.saturating_sub(1)) as f32);
        }
        if !smooth || reset_now {
            cell.set((target_page, 0.0, Some(now), pages, true));
            return target_page;
        }
        let dt = last_at
            .map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045))
            .unwrap_or(0.016);
        let speed = st.set.anim_speed.clamp(0.25, 2.5);
        let delta = target_page - pos;
        if delta.abs() < 0.0025 && vel.abs() < 0.01 {
            pos = target_page;
            vel = 0.0;
        } else {
            if jelly {
                let k = 185.0 / (speed * speed);
                let damp = 18.0 / speed;
                let acc = k * delta - damp * vel;
                vel += acc * dt;
                pos += vel * dt;
            } else {
                let rate = 14.5 / speed;
                let step = 1.0 - (-rate * dt).exp();
                pos += delta * step;
                vel = (delta * rate).clamp(-30.0, 30.0);
            }
            pos = pos.clamp(-0.25, (pages.saturating_sub(1)) as f32 + 0.25);
            ui.anim = true;
        }
        cell.set((pos, vel, Some(now), pages, true));
        pos
    })
}

/// Draw one tactile Horizontal Data-Cartridge Module (Layout #3: Cartridge Rack).
#[allow(clippy::too_many_arguments)]
fn draw_cartridge_module(
    ui: &mut Ui,
    it: &Item,
    bay: R,
    cur: bool,
    hov_amt: f32,
    hov_k: f32,
    smooth: bool,
    jelly: bool,
) {
    let t = ui.t;
    let white = crate::gfx::C::hex(0xffffff);
    let black = crate::gfx::C::hex(0x000000);
    let active_k = if cur { 1.0_f32 } else { hov_k };
    let cut = 10_i32;

    let bay_bg = if t.light {
        black.alpha(0.06 + 0.05 * active_k)
    } else {
        black.alpha(0.38 + 0.22 * active_k)
    };
    fill_cartridge_shape(ui, bay, cut, bay_bg);
    outline_cartridge_shape(ui, bay, cut, t.border.alpha(if t.light { 0.28 } else { 0.22 }));

    let pull_x = if smooth {
        (hov_amt * if jelly { 8.0_f32 } else { 6.0_f32 }).round().clamp(-2.0, 10.0) as i32
    } else if cur || hov_k > 0.5 {
        5
    } else {
        0
    };
    let pull_y = if smooth {
        (hov_amt * if jelly { 2.5_f32 } else { 1.5_f32 }).round().clamp(-1.0, 4.0) as i32
    } else if cur || hov_k > 0.5 {
        1
    } else {
        0
    };
    let cr = R::new(bay.x + pull_x, bay.y - pull_y, bay.w, bay.h);

    if pull_x > 1 {
        let exp_w = pull_x.min(bay.w);
        ui.cv.fill(R::new(bay.x + 1, bay.y + 1, (exp_w - 1).max(1), (bay.h - 2).max(1)), t.blood.alpha(0.45 * active_k));
        let hatch_c = t.ember.alpha(0.70 * active_k);
        for dy in 2..(bay.h - 2) {
            for dx in 1..exp_w {
                if (dx + dy) % 5 == 0 {
                    ui.cv.fill(R::new(bay.x + dx, bay.y + dy, 1, 1), hatch_c);
                }
            }
        }
    }

    let sh_a = if t.light { 0.07 + 0.07 * active_k } else { 0.28 + 0.22 * active_k };
    fill_cartridge_shape(ui, R::new(cr.x + 1, cr.y + 3 + pull_y, cr.w, cr.h), cut, black.alpha(sh_a));

    let body_bg = if t.light {
        white.lerp(crate::gfx::C::hex(0xf4f1ea), 0.25 * (1.0 - active_k)).alpha(0.94)
    } else {
        t.panel.lerp(t.surface_hi, 0.24 + 0.26 * active_k).alpha(0.84 + 0.12 * active_k)
    };
    fill_cartridge_shape(ui, cr, cut, body_bg);

    if active_k > 0.04 {
        let wash_w = (cr.w * 58 / 100).max(40);
        let segs = 12_i32;
        for i in 0..segs {
            let sx = cr.x + 5 + (wash_w * i) / segs;
            let ex = cr.x + 5 + (wash_w * (i + 1)) / segs;
            if ex <= sx {
                continue;
            }
            let f = 1.0 - (i as f32 / segs as f32);
            let a = f * f * (if t.light { 0.11 } else { 0.17 }) * active_k;
            ui.cv.fill(R::new(sx, cr.y + 1, ex - sx, (cr.h - 2).max(1)), t.red.alpha(a));
        }
    }

    let spine_w = 4_i32;
    let spine_c = if active_k > 0.10 {
        t.red.lerp(t.ember, 0.72 * active_k)
    } else {
        t.blood.lerp(t.red, 0.48).alpha(0.85)
    };
    ui.cv.fill(R::new(cr.x + 1, cr.y + 1, spine_w, (cr.h - 2).max(1)), spine_c);
    let mid_y = cr.y + cr.h / 2;
    let tick_c = if active_k > 0.40 {
        white.alpha(0.85)
    } else {
        black.alpha(if t.light { 0.25 } else { 0.55 })
    };
    for off in [-5_i32, 0, 5] {
        ui.cv.fill(R::new(cr.x + 2, mid_y + off, 2, 1), tick_c);
    }

    let icon_bay_w = (cr.h - 14).clamp(52, 76);
    let ibox = R::new(cr.x + spine_w + 8, cr.y + (cr.h - icon_bay_w) / 2, icon_bay_w, icon_bay_w);
    let ibox_bg = if t.light {
        crate::gfx::C::hex(0xf2efe8).lerp(white, 0.45 * active_k).alpha(0.95)
    } else {
        t.bg.lerp(t.code_bg, 0.55 + 0.25 * active_k).alpha(0.92)
    };
    ui.cv.fill(ibox, ibox_bg);

    if active_k > 0.08 {
        let ic_cx = ibox.x + ibox.w / 2;
        let ic_cy = ibox.y + ibox.h / 2;
        let max_r = (ibox.w / 2 - 4).max(12);
        for step in (1..=5_i32).rev() {
            let rad = (max_r * step) / 5;
            let a = (0.045 * (6 - step) as f32 * active_k).clamp(0.0, 0.22);
            ui.cv.rounded_fill(R::new(ic_cx - rad, ic_cy - rad, rad * 2, rad * 2), rad, t.red.alpha(a));
        }
    }

    let ibox_bd = if active_k > 0.10 {
        t.border.lerp(t.ember, 0.72 * active_k)
    } else {
        t.border.alpha(if t.light { 0.50 } else { 0.36 })
    };
    ui.cv.rounded_outline(ibox, 0, 1, ibox_bd);

    let base_ic = (ibox.w - 20).clamp(30, 48);
    let grow_px = if smooth {
        let gmax = if jelly { 6.0_f32 } else { 4.0_f32 };
        ((hov_amt.max(0.0) * gmax / 2.0).round() as i32) * 2
    } else {
        0
    };
    let draw_sz = (base_ic + grow_px).min(ibox.w - 8).max(24);
    let ix = ibox.x + (ibox.w - draw_sz) / 2;
    let iy = ibox.y + (ibox.h - draw_sz) / 2;
    match &it.kind {
        Kind::App(_) | Kind::Win(_) => {
            ui.app_icon(&it.icon, ix, iy, draw_sz, 1.0);
        }
        Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Pin(_) | Kind::Clip(_) | Kind::Folder(_) | Kind::Web(_) | Kind::Yt(_) => {
            let scale = if draw_sz >= 42 { 4 } else { 3 };
            let glyph_px = 7 * scale;
            ui.cv.icon(
                if it.icon.is_empty() { "folder" } else { &it.icon },
                ibox.x + (ibox.w - glyph_px) / 2,
                ibox.y + (ibox.h - glyph_px) / 2,
                scale,
                if active_k > 0.45 { t.ember } else { t.red },
            );
        }
    }

    let sep_x = ibox.right() + 8;
    ui.cv.fill(R::new(sep_x, cr.y + 10, 1, (cr.h - 20).max(16)), t.border.alpha(0.28 + 0.25 * active_k));

    let tx = sep_x + 10;
    let is_win = matches!(it.kind, Kind::Win(_));
    let cat = if is_win { "WINDOW" } else { cartridge_cat_tag(it) };
    let cat_w = ui.f.width(PX, cat) + if is_win { 12 } else { 0 };
    let cat_x = cr.right() - cat_w - 14;
    let cat_y = cr.y + 9;
    let cat_c = if active_k > 0.25 { t.ember } else { t.text_dim.fade(0.62) };
    if cat_x > tx + 40 {
        if is_win {
            let pr = R::new(cat_x, cr.y + 7, cat_w, 18);
            ui.cv.rounded_fill(pr, 4, if active_k > 0.25 { t.ember.alpha(0.22) } else { t.surface_hi });
            ui.cv.rounded_outline(pr, 4, 1, if active_k > 0.25 { t.ember } else { t.border });
            ui.cv.text_center(ui.f, PX, pr, cat, if active_k > 0.25 { t.text_hi } else { t.text });
        } else {
            ui.cv.text_in(ui.f, PX, R::new(cat_x, cat_y, cat_w + 2, 13), cat, cat_c);
        }
    }

    let raw = !matches!(it.kind, Kind::Sys(_));
    let name: &str = if raw { &it.name } else { crate::i18n::tr(&it.name) };
    let name_max_w = if is_win && cat_x > tx + 40 {
        (cat_x - 8 - tx).max(40)
    } else {
        ((cat_x - 6) - tx).max((cr.right() - tx - 14).max(40))
    };
    let full_w = (cr.right() - tx - 14).max(48);

    let info_raw = it.sub.trim();
    let (l1, l2) = if !info_raw.is_empty() {
        wrap_cartridge_info(ui, info_raw, (full_w - 12).max(40))
    } else {
        (String::new(), String::new())
    };
    let info_lines = (!l1.is_empty()) as i32 + (!l2.is_empty()) as i32;
    let content_h = 18 + if info_lines > 0 { 6 + info_lines * 14 } else { 0 };
    let y_name = cr.y + ((cr.h - content_h).max(16) / 2);

    let name_elided = ui.f.elide(PX, name, name_max_w);
    let name_c = if active_k > 0.25 {
        if t.light { t.text_hi } else { white }
    } else {
        t.text_hi.fade(0.92)
    };
    ui.cv.text_in(ui.f, PX, R::new(tx, y_name, name_max_w, 16), &name_elided, name_c);
    if active_k > 0.35 {
        ui.cv.text_in(ui.f, PX, R::new(tx + 1, y_name, name_max_w, 16), &name_elided, name_c.fade(0.55 * active_k));
    }

    let rule_base = (full_w * 24 / 100).max(18);
    let rule_w = (rule_base as f32 + (full_w - rule_base) as f32 * 0.72 * active_k).round() as i32;
    let rule_c = if active_k > 0.12 {
        t.red.lerp(t.ember, 0.55 * active_k).alpha(0.90)
    } else {
        t.border.alpha(0.38)
    };
    ui.cv.fill(R::new(tx, y_name + 17, rule_w.min(full_w), if active_k > 0.45 { 2 } else { 1 }), rule_c);

    if info_lines > 0 {
        let info_w = (full_w - 14).max(40);
        let info_c = t.text_dim.fade(0.78 + 0.22 * active_k);
        let y_l1 = y_name + 23;
        if !l1.is_empty() && y_l1 + 13 <= cr.bottom() - 6 {
            ui.cv.text_in(ui.f, PX, R::new(tx, y_l1, info_w, 14), &l1, info_c);
        }
        let y_l2 = y_l1 + 14;
        if !l2.is_empty() && y_l2 + 13 <= cr.bottom() - 6 {
            ui.cv.text_in(ui.f, PX, R::new(tx, y_l2, info_w, 14), &l2, info_c);
        }
    }

    if active_k > 0.08 {
        let arr_x = cr.right() - 17 + ((active_k * 3.0).round() as i32);
        let arr_y = cr.bottom() - 15;
        draw_cartridge_arrow(ui, arr_x, arr_y, t.ember.alpha(0.92 * active_k));
    }

    let outer_bd = if cur {
        t.ember
    } else if active_k > 0.08 {
        t.border.alpha(0.55).lerp(t.red, active_k)
    } else {
        t.border.alpha(if t.light { 0.62 } else { 0.46 })
    };
    outline_cartridge_shape(ui, cr, cut, outer_bd);

    if active_k > 0.05 {
        let top_span = (cr.w - cut - 4).max(16);
        let sw = ((top_span as f32) * active_k).round() as i32;
        if sw > 2 {
            ui.cv.fill(R::new(cr.x + 1, cr.y + 1, sw, 2), t.ember.alpha(0.92 * active_k));
        }
    }

    let tab_c = if active_k > 0.15 { t.ember.alpha(0.88 * active_k) } else { t.border.alpha(0.40) };
    for dy in 0..5_i32 {
        let w = 5 - dy;
        ui.cv.fill(R::new(cr.right() - w, cr.y + dy, w, 1), tab_c);
    }
}

/// Renders Layout #3: **Horizontal Cartridge Rack (15 modules/page on 3-row drawer)**.
#[allow(clippy::too_many_arguments)]
fn draw_cartridge_rack_stage(
    ui: &mut Ui,
    st: &State,
    drawer: R,
    inner_top: i32,
    frame_alpha: f32,
    raw_t: f32,
    animating: bool,
    anim_closing: bool,
    jelly: bool,
) {
    let t = ui.t;
    let l = &st.launcher;
    let n = l.items.len();
    if n == 0 {
        ui.cv.opacity = 1.0;
        return;
    }

    let smooth = st.set.smooth_anim();
    let cols = drawer_cols(st).max(1);
    let rows = drawer_rows(st).max(1);
    let per_page = (cols * rows).max(1);
    let pages = n.div_ceil(per_page).max(1);
    let cur_page = (l.cur / per_page).min(pages - 1);

    let cam_page = update_page_cam(ui, st, cur_page, pages, raw_t, animating, anim_closing, jelly);

    let pad_x = 14_i32;
    let top_y = (inner_top - 2).max(drawer.y + 18);
    let pager_h = if pages > 1 { 18 } else { 8 };
    let avail_w = (drawer.w - pad_x * 2 - 8).max(260);
    let avail_h = (drawer.bottom() - top_y - pager_h - 4).max(140);

    let gap_x = 14_i32;
    let gap_y = 12_i32;
    let cell_w = ((avail_w - gap_x * (cols as i32 - 1)) / cols as i32).max(132);
    let cell_h = ((avail_h - gap_y * (rows as i32 - 1)) / rows as i32).clamp(64, 114);
    let used_w = cell_w * cols as i32 + gap_x * (cols as i32 - 1);
    let used_h = cell_h * rows as i32 + gap_y * (rows as i32 - 1);
    let ox = drawer.x + pad_x + (avail_w - used_w) / 2;
    let oy = top_y + (avail_h - used_h) / 2;

    let start_cur = cur_page * per_page;
    let end_cur = (start_cur + per_page).min(n);
    let now_hov = if !anim_closing {
        let mut found = None;
        for slot in start_cur..end_cur {
            let idx = slot - start_cur;
            let col = (idx % cols) as i32;
            let row = (idx / cols) as i32;
            let hit = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);
            if ui.hover(hit) {
                found = Some(slot);
                break;
            }
        }
        found
    } else {
        None
    };

    let (hov_cur, hov_prev, hov_in, hov_out) = if !smooth || anim_closing {
        DRAWER_HOV.with(|c| c.set((None, None, None)));
        (now_hov, None, if now_hov.is_some() { 1.0_f32 } else { 0.0_f32 }, 0.0_f32)
    } else {
        let (mut hc, mut hp, mut hat) = DRAWER_HOV.with(|c| c.get());
        if now_hov != hc {
            hp = hc;
            hc = now_hov;
            hat = Some(Instant::now());
            DRAWER_HOV.with(|c| c.set((hc, hp, hat)));
        }
        let dur = (if jelly { 215.0_f32 } else { 135.0_f32 } * st.set.anim_speed.max(0.1)).max(36.0);
        let ht = hat
            .map(|at| (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0))
            .unwrap_or(1.0);
        if ht < 1.0 && (hc.is_some() || hp.is_some()) {
            ui.anim = true;
        }
        let ein = if jelly {
            crate::render::jelly_spring(ht)
        } else {
            ease_out_quart(ht)
        };
        let eout = 1.0 - ease_out_quart(ht);
        (hc, hp, ein, eout)
    };

    let clip_top = (top_y - 6).max(drawer.y + 4);
    ui.cv.push_clip(R::new(
        drawer.x + 4,
        clip_top,
        (drawer.w - 8).max(40),
        (drawer.bottom() - pager_h - clip_top + 4).max(40),
    ));

    let p_lo = (cam_page.floor() as isize).clamp(0, pages as isize - 1) as usize;
    let p_hi = (cam_page.ceil() as isize).clamp(0, pages as isize - 1) as usize;
    let page_stride = (drawer.w + 24) as f32;

    for page_idx in p_lo..=p_hi {
        let p_delta = page_idx as f32 - cam_page;
        let x_slide = (p_delta * page_stride).round() as i32;
        let p_alpha = (1.0 - p_delta.abs() * 0.85).clamp(0.0, 1.0);
        if p_alpha <= 0.02 {
            continue;
        }
        let p_start = page_idx * per_page;
        let p_end = (p_start + per_page).min(n);

        for slot in p_start..p_end {
            let Some(it) = l.items.get(slot) else { continue };
            let idx = slot - p_start;
            let col = (idx % cols) as i32;
            let row = (idx / cols) as i32;

            let mod_p = if !animating {
                1.0_f32
            } else if anim_closing {
                (1.0 - ease_in_cubic((raw_t * 1.15).min(1.0))).clamp(0.0, 1.0)
            } else {
                let delay = 0.03 + col as f32 * 0.026 + row as f32 * 0.034;
                let span = (1.0 - delay).max(0.28);
                let u = ((raw_t - delay) / span).clamp(0.0, 1.0);
                if jelly {
                    crate::render::jelly_spring(u)
                } else {
                    ease_out_quart(u)
                }
            };
            if mod_p <= 0.01 {
                continue;
            }

            let open_slide = ((1.0 - mod_p) * if jelly { 24.0 } else { 18.0 }).round() as i32;
            let bay = R::new(
                ox + col * (cell_w + gap_x) + x_slide - open_slide,
                oy + row * (cell_h + gap_y),
                cell_w,
                cell_h,
            );

            let hov_amt = if !anim_closing && page_idx == cur_page {
                if hov_cur == Some(slot) {
                    hov_in
                } else if hov_prev == Some(slot) {
                    hov_out
                } else {
                    0.0_f32
                }
            } else {
                0.0_f32
            };
            let hov_k = hov_amt.clamp(0.0, 1.0);
            let cur = slot == l.cur;

            ui.cv.opacity = (frame_alpha * p_alpha * mod_p.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            draw_cartridge_module(ui, it, bay, cur, hov_amt, hov_k, smooth, jelly);

            if !anim_closing && page_idx == cur_page && p_delta.abs() < 0.35 {
                ui.zone(bay, Act::LRun(slot), Cur::Pointer);
            }
        }
    }
    ui.cv.pop_clip();

    ui.cv.opacity = frame_alpha;
    if pages > 1 {
        let dot_gap = 8_i32;
        let act_w = 26_i32;
        let norm_w = 10_i32;
        let total_w = act_w + (pages as i32 - 1) * (norm_w + dot_gap);
        let mut px = drawer.x + (drawer.w - total_w) / 2;
        let py = drawer.bottom() - 14;
        for p in 0..pages {
            let w_p = if p == cur_page { act_w } else { norm_w };
            let col = if p == cur_page {
                t.ember
            } else if !anim_closing && ui.hover(R::new(px - 3, py - 5, w_p + 6, 14)) {
                t.red.alpha(0.75)
            } else {
                t.border.alpha(0.65)
            };
            ui.cv.rounded_fill(R::new(px, py, w_p, 4), 2, col);
            if !anim_closing {
                ui.zone(R::new(px - 3, py - 5, w_p + 6, 14), Act::LPage(p), Cur::Pointer);
            }
            px += w_p + dot_gap;
        }
    }
    ui.cv.opacity = 1.0;
}

const NOTCH_CARD_COLS: usize = 7;

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct CarouselState {
    pos: f32,
    target: f32,
    vel: f32,
    last_at: Option<Instant>,
    last_n: usize,
    last_lcur: usize,
    init: bool,
    stage_r: R,
    pitch: f32,
    max_cam: f32,
    pressing: bool,
    dragging: bool,
    press_x: f32,
    drag_start_pos: f32,
    last_drag_x: f32,
    last_drag_at: Option<Instant>,
    drag_vel: f32,
    track_r: R,
    scrubbing: bool,
}

impl CarouselState {
    const fn initial() -> Self {
        Self {
            pos: 0.0,
            target: 0.0,
            vel: 0.0,
            last_at: None,
            last_n: 0,
            last_lcur: 0,
            init: false,
            stage_r: R::new(0, 0, 0, 0),
            pitch: 200.0,
            max_cam: 0.0,
            pressing: false,
            dragging: false,
            press_x: 0.0,
            drag_start_pos: 0.0,
            last_drag_x: 0.0,
            last_drag_at: None,
            drag_vel: 0.0,
            track_r: R::new(0, 0, 0, 0),
            scrubbing: false,
        }
    }
}

thread_local! {
    static CAROUSEL_CAM: std::cell::Cell<CarouselState> =
        const { std::cell::Cell::new(CarouselState::initial()) };
}

/// Begin tracking a potential left-click drag on the portrait card carousel or bottom scrub bar.
pub fn carousel_drag_press(st: &State, mx: f32, my: f32) -> bool {
    if !is_drawer(st) || !st.set.drawer_cards || st.set.drawer_layout != 1 {
        return false;
    }
    CAROUSEL_CAM.with(|cell| {
        let mut s = cell.get();
        if s.max_cam <= 0.0 {
            return false;
        }
        let in_track = s.track_r.w > 0
            && mx >= s.track_r.x as f32
            && mx <= s.track_r.right() as f32
            && my >= s.track_r.y as f32
            && my <= s.track_r.bottom() as f32;
        if in_track {
            let u = ((mx - s.track_r.x as f32) / s.track_r.w.max(1) as f32).clamp(0.0, 1.0);
            s.pressing = true;
            s.scrubbing = true;
            s.dragging = true;
            s.pos = u * s.max_cam;
            s.target = s.pos;
            s.vel = 0.0;
            s.drag_vel = 0.0;
            s.last_at = Some(Instant::now());
            cell.set(s);
            return true;
        }
        let in_x = mx >= s.stage_r.x as f32 && mx <= s.stage_r.right() as f32;
        let in_y = my >= s.stage_r.y as f32 && my <= s.stage_r.bottom() as f32;
        if in_x && in_y {
            s.pressing = true;
            s.scrubbing = false;
            s.dragging = false;
            s.press_x = mx;
            s.drag_start_pos = s.pos;
            s.last_drag_x = mx;
            s.last_drag_at = Some(Instant::now());
            s.drag_vel = 0.0;
            s.vel = 0.0;
            cell.set(s);
            true
        } else {
            false
        }
    })
}

/// Update 1:1 horizontal drag offset while left mouse button is held; returns `true` when dragging.
pub fn carousel_drag_motion(st: &State, mx: f32) -> bool {
    if !is_drawer(st) || !st.set.drawer_cards || st.set.drawer_layout != 1 {
        return false;
    }
    CAROUSEL_CAM.with(|cell| {
        let mut s = cell.get();
        if !s.pressing {
            return false;
        }
        if s.scrubbing {
            let u = ((mx - s.track_r.x as f32) / s.track_r.w.max(1) as f32).clamp(0.0, 1.0);
            s.pos = u * s.max_cam;
            s.target = s.pos;
            s.vel = 0.0;
            cell.set(s);
            return true;
        }
        let dx_total = mx - s.press_x;
        if !s.dragging && dx_total.abs() >= 6.0 {
            s.dragging = true;
        }
        if s.dragging {
            let now = Instant::now();
            let dt = s
                .last_drag_at
                .map(|at| at.elapsed().as_secs_f32().clamp(0.002, 0.050))
                .unwrap_or(0.016);
            let step_cards = -(mx - s.last_drag_x) / s.pitch.max(1.0);
            let inst_vel = (step_cards / dt).clamp(-36.0, 36.0);
            s.drag_vel = s.drag_vel * 0.55 + inst_vel * 0.45;
            s.last_drag_x = mx;
            s.last_drag_at = Some(now);

            let raw_pos = s.drag_start_pos - dx_total / s.pitch.max(1.0);
            let new_pos = if raw_pos < 0.0 {
                raw_pos * 0.28
            } else if raw_pos > s.max_cam {
                s.max_cam + (raw_pos - s.max_cam) * 0.28
            } else {
                raw_pos
            };
            s.pos = new_pos;
            s.target = new_pos.clamp(0.0, s.max_cam);
            s.vel = 0.0;
            cell.set(s);
            true
        } else {
            cell.set(s);
            false
        }
    })
}

/// Finish left-click drag with natural throw inertia; returns `true` if a drag occurred (suppresses click launch).
pub fn carousel_drag_release(st: &State) -> bool {
    if !is_drawer(st) || !st.set.drawer_cards || st.set.drawer_layout != 1 {
        CAROUSEL_CAM.with(|cell| {
            let mut s = cell.get();
            s.pressing = false;
            s.scrubbing = false;
            s.dragging = false;
            cell.set(s);
        });
        return false;
    }
    CAROUSEL_CAM.with(|cell| {
        let mut s = cell.get();
        if !s.pressing {
            return false;
        }
        let was_scrub = s.scrubbing;
        let was_dragging = s.dragging;
        s.pressing = false;
        s.scrubbing = false;
        s.dragging = false;
        if was_scrub {
            s.target = s.pos.clamp(0.0, s.max_cam);
            s.vel = 0.0;
            s.last_at = Some(Instant::now());
            cell.set(s);
            return true;
        }
        if was_dragging {
            let stale = s
                .last_drag_at
                .map(|at| at.elapsed().as_secs_f32() > 0.09)
                .unwrap_or(true);
            let v = if stale { 0.0 } else { s.drag_vel };
            let throw_cards = (v * 0.16).clamp(-5.0, 5.0);
            s.target = (s.pos + throw_cards).round().clamp(0.0, s.max_cam);
            s.vel = v.clamp(-28.0, 28.0);
            s.last_at = Some(Instant::now());
        }
        cell.set(s);
        was_dragging
    })
}

/// Smooth mouse-wheel horizontal scroll directly on the portrait card stage
/// (completely decoupled from `l.cur` so mouse movement can NEVER slide the carousel).
pub fn carousel_wheel_scroll(st: &State, mx: f32, my: f32, dir: i32) -> bool {
    if !is_drawer(st) || !st.set.drawer_cards || st.set.drawer_layout != 1 || dir == 0 {
        return false;
    }
    CAROUSEL_CAM.with(|cell| {
        let mut s = cell.get();
        if s.stage_r.w <= 0 || s.stage_r.h <= 0 {
            return false;
        }
        let in_x = mx >= (s.stage_r.x - 12) as f32 && mx <= (s.stage_r.right() + 12) as f32;
        let in_y = my >= (s.stage_r.y - 12) as f32 && my <= (s.stage_r.bottom() + 28) as f32;
        if !in_x || !in_y {
            return false;
        }
        if s.max_cam <= 0.0 {
            return true;
        }
        let step = if dir > 0 { 1.35_f32 } else { -1.35_f32 };
        let next = (s.target + step).clamp(0.0, s.max_cam);
        if (next - s.target).abs() > 0.001 {
            s.target = next;
            s.vel = (s.vel + step * 3.8).clamp(-26.0, 26.0);
        } else {
            s.vel = (s.vel + step * 1.4).clamp(-8.0, 8.0);
        }
        s.last_at = Some(Instant::now());
        cell.set(s);
        true
    })
}

/// Build the 5 clockwise vertices of the inset core pentagon for exact uniform-radius SDF rounding.
#[inline]
fn build_core_pentagon(w: f32, h: f32, cut_x: f32, cut_y: f32, r: f32) -> [(f32, f32); 5] {
    let len = cut_x.hypot(cut_y).max(1.0);
    let nx = cut_y / len;
    let ny = cut_x / len;
    let d_in = cut_x * cut_y / len + r;
    [
        ((d_in - ny * r) / nx, r),
        (w - r, r),
        (w - r, h - r),
        (r, h - r),
        (r, (d_in - nx * r) / ny),
    ]
}

/// Exact signed distance to the rounded chamfered-TL pentagon (`<= 0` inside, `> 0` outside).
#[inline]
fn card_sdf(px: f32, py: f32, verts: &[(f32, f32); 5], r: f32) -> f32 {
    let mut min_d2 = f32::MAX;
    let mut max_edge_sd = f32::NEG_INFINITY;
    for i in 0..5usize {
        let (ax, ay) = verts[i];
        let (bx, by) = verts[(i + 1) % 5];
        let ex = bx - ax;
        let ey = by - ay;
        let el2 = (ex * ex + ey * ey).max(1e-6);
        let inv_l = 1.0 / el2.sqrt();
        let onx = ey * inv_l;
        let ony = -ex * inv_l;
        let dx = px - ax;
        let dy = py - ay;
        let edge_sd = dx * onx + dy * ony;
        if edge_sd > max_edge_sd {
            max_edge_sd = edge_sd;
        }
        let t = ((dx * ex + dy * ey) / el2).clamp(0.0, 1.0);
        let qx = dx - ex * t;
        let qy = dy - ey * t;
        let d2 = qx * qx + qy * qy;
        if d2 < min_d2 {
            min_d2 = d2;
        }
    }
    if max_edge_sd <= 0.0 {
        max_edge_sd - r
    } else {
        min_d2.sqrt() - r
    }
}

/// Fast outer horizontal span bound `(xl, xr)` used only to restrict SDF evaluation to the border band.
#[inline]
fn outer_span_bound(y: f32, w: f32, h: f32, cut_x: f32, cut_y: f32, r: f32) -> (f32, f32) {
    let len = cut_x.hypot(cut_y).max(1.0);
    let nx = cut_y / len;
    let ny = cut_x / len;
    let d_cham = cut_x * cut_y / len;
    let cx1 = (d_cham + r * (1.0 - ny)) / nx;
    let ty1 = r * (1.0 - ny);
    let cy2 = (d_cham + r * (1.0 - nx)) / ny;
    let ty2 = cy2 - r * ny;

    let xr = if y < r {
        (w - r) + (r * r - (r - y) * (r - y)).max(0.0).sqrt()
    } else if y > h - r {
        (w - r) + (r * r - (y - (h - r)) * (y - (h - r))).max(0.0).sqrt()
    } else {
        w
    };
    let xl = if y < ty1 {
        cx1 - (r * r - (r - y) * (r - y)).max(0.0).sqrt()
    } else if y <= ty2 {
        cut_x * (1.0 - y / cut_y)
    } else if y < cy2 {
        r - (r * r - (cy2 - y) * (cy2 - y)).max(0.0).sqrt()
    } else if y > h - r {
        r - (r * r - (y - (h - r)) * (y - (h - r))).max(0.0).sqrt()
    } else {
        0.0
    };
    (xl, xr)
}

/// Draw a crisp anti-aliased 5-point star centered at `(cx, cy)` with outer radius `r_out`.
fn draw_five_star_aa(ui: &mut Ui, cx: i32, cy: i32, r_out: f32, c: crate::gfx::C) {
    if c.a() == 0 || r_out < 2.0 {
        return;
    }
    let r_in = r_out * 0.42;
    let mut pts = [(0.0_f32, 0.0_f32); 10];
    for (i, pt) in pts.iter_mut().enumerate() {
        let ang = (-90.0_f32 + i as f32 * 36.0).to_radians();
        let rad = if i % 2 == 0 { r_out } else { r_in };
        *pt = (rad * ang.cos(), rad * ang.sin());
    }
    let inside = |px: f32, py: f32| -> bool {
        let mut hit = false;
        let mut j = 9usize;
        for i in 0..10usize {
            let (xi, yi) = pts[i];
            let (xj, yj) = pts[j];
            if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-6) + xi) {
                hit = !hit;
            }
            j = i;
        }
        hit
    };

    let bound = r_out.ceil() as i32;
    for dy in -bound..=bound {
        for dx in -bound..=bound {
            let mut cov = 0_u8;
            for sy in [-0.25_f32, 0.25_f32] {
                for sx in [-0.25_f32, 0.25_f32] {
                    if inside(dx as f32 + sx, dy as f32 + sy) {
                        cov += 1;
                    }
                }
            }
            if cov > 0 {
                ui.cv.fill(R::new(cx + dx, cy + dy, 1, 1), c.fade(cov as f32 * 0.25));
            }
        }
    }
}

#[derive(Default)]
struct StarStore {
    loaded: bool,
    ratings: std::collections::HashMap<String, u8>,
}

thread_local! {
    static STAR_STORE: std::cell::RefCell<StarStore> =
        std::cell::RefCell::new(StarStore::default());
}

fn star_store_path() -> Option<std::path::PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return Some(std::path::PathBuf::from(xdg).join("yami").join("drawer_stars.txt"));
        }
    }
    std::env::var_os("HOME").map(|h| {
        std::path::PathBuf::from(h)
            .join(".config")
            .join("yami")
            .join("drawer_stars.txt")
    })
}

fn star_item_key(it: &Item) -> String {
    let mut k = format!("{}|{}", it.name.trim(), it.icon.trim());
    k.retain(|c| c != '\n' && c != '\r' && c != '\t');
    k
}

fn ensure_stars_loaded(store: &mut StarStore) {
    if store.loaded {
        return;
    }
    store.loaded = true;
    let Some(path) = star_store_path() else { return };
    let Ok(txt) = std::fs::read_to_string(path) else { return };
    for line in txt.lines() {
        let Some((r_str, key)) = line.split_once('\t') else { continue };
        if let Ok(r) = r_str.trim().parse::<u8>() {
            let clamped = r.min(5);
            if clamped > 0 && !key.is_empty() {
                store.ratings.insert(key.to_string(), clamped);
            }
        }
    }
}

fn save_stars(store: &StarStore) {
    let Some(path) = star_store_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut entries: Vec<(&String, &u8)> = store
        .ratings
        .iter()
        .filter(|(_, &r)| r > 0)
        .collect();
    entries.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let mut out = String::new();
    for (k, r) in entries {
        out.push_str(&format!("{r}\t{k}\n"));
    }
    let tmp = path.with_extension("txt.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn card_star_rating(it: &Item) -> u8 {
    let key = star_item_key(it);
    STAR_STORE.with(|cell| {
        let mut s = cell.borrow_mut();
        ensure_stars_loaded(&mut s);
        s.ratings.get(&key).copied().unwrap_or(0).min(5)
    })
}

/// Set or toggle an app card's 1..=5 yellow star rating (clicking the active rating clears to 0),
/// persist it to `~/.config/yami/drawer_stars.txt`, and glide the ribbon smoothly if a newly
/// starred app moves up to the front!
pub fn toggle_card_star(st: &State, slot: usize, stars: u8) {
    let Some(it) = st.launcher.items.get(slot) else { return };
    let key = star_item_key(it);
    let target_r = stars.clamp(1, 5);
    let new_r = STAR_STORE.with(|cell| {
        let mut s = cell.borrow_mut();
        ensure_stars_loaded(&mut s);
        let cur = s.ratings.get(&key).copied().unwrap_or(0);
        let next = if cur == target_r { 0 } else { target_r };
        if next == 0 {
            s.ratings.remove(&key);
        } else {
            s.ratings.insert(key, next);
        }
        save_stars(&s);
        next
    });

    // If newly starred (> 0), check its new sorted display index and glide smoothly to keep it in view
    if new_r > 0 {
        let n = st.launcher.items.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| {
            card_star_rating(&st.launcher.items[b])
                .cmp(&card_star_rating(&st.launcher.items[a]))
                .then_with(|| a.cmp(&b))
        });
        if let Some(new_disp) = order.iter().position(|&idx| idx == slot) {
            CAROUSEL_CAM.with(|cell| {
                let mut cs = cell.get();
                if cs.max_cam > 0.0 {
                    let nf = new_disp as f32;
                    if nf < cs.target {
                        cs.target = nf.clamp(0.0, cs.max_cam);
                        cs.last_at = Some(Instant::now());
                        cell.set(cs);
                    }
                }
            });
        }
    }
}

/// Full uppercase category label for the cute rotated colored cartoon pill in the right rail:
/// `GAMES`, `SYS`, `UTIL`, `MEDIA`, `INTERNET`.
fn notch_rail_label(it: &Item) -> &'static str {
    match app_cat_bucket(it) {
        4 => "GAMES",
        3 => "SYS",
        2 => "MEDIA",
        1 => "INTERNET",
        _ => "UTIL",
    }
}

/// Vibrant cute cartoon pill colors per app category (paired with crisp dark ink rotated text):
/// GAMES = Emerald Green, MEDIA = Vivid Violet, INTERNET = Sky Cyan, SYS = Warm Amber, UTIL = Coral Rose.
fn notch_pill_color(it: &Item, active_k: f32) -> crate::gfx::C {
    let (rest, bright) = match app_cat_bucket(it) {
        4 => (crate::gfx::C::hex(0x10b981), crate::gfx::C::hex(0x34d399)), // GAMES    - Emerald Green
        2 => (crate::gfx::C::hex(0xb882ff), crate::gfx::C::hex(0xcfa6ff)), // MEDIA    - Vivid Violet
        1 => (crate::gfx::C::hex(0x22b8f5), crate::gfx::C::hex(0x52ccff)), // INTERNET - Sky Cyan
        3 => (crate::gfx::C::hex(0xf59e0b), crate::gfx::C::hex(0xfbbf24)), // SYS      - Warm Amber
        _ => (crate::gfx::C::hex(0xf96b85), crate::gfx::C::hex(0xff8ca1)), // UTIL     - Coral Rose
    };
    rest.lerp(bright, active_k).alpha(0.95 + 0.05 * active_k)
}

/// Crisp, bold 6x8 rounded uppercase glyph bitmap (8 rows of 6 bits, MSB = left col 0)
/// for true 90-deg counter-clockwise rotated text inside the cute colored cartoon pill box.
fn rotated_glyph_6x8(ch: char) -> [u8; 8] {
    match ch {
        'A' => [0b001100, 0b011110, 0b110011, 0b110011, 0b111111, 0b111111, 0b110011, 0b110011],
        'C' => [0b011110, 0b111111, 0b110000, 0b110000, 0b110000, 0b110000, 0b111111, 0b011110],
        'D' => [0b111100, 0b111110, 0b110011, 0b110011, 0b110011, 0b110011, 0b111110, 0b111100],
        'E' => [0b111111, 0b111111, 0b110000, 0b111110, 0b111110, 0b110000, 0b111111, 0b111111],
        'G' => [0b011110, 0b111111, 0b110000, 0b110111, 0b110111, 0b110011, 0b111111, 0b011110],
        'I' => [0b011110, 0b011110, 0b001100, 0b001100, 0b001100, 0b001100, 0b011110, 0b011110],
        'L' => [0b110000, 0b110000, 0b110000, 0b110000, 0b110000, 0b110000, 0b111111, 0b111111],
        'M' => [0b110011, 0b111111, 0b111111, 0b110011, 0b110011, 0b110011, 0b110011, 0b110011],
        'N' => [0b110011, 0b111011, 0b111111, 0b111111, 0b110111, 0b110011, 0b110011, 0b110011],
        'P' => [0b111110, 0b111111, 0b110011, 0b111111, 0b111110, 0b110000, 0b110000, 0b110000],
        'R' => [0b111110, 0b111111, 0b110011, 0b111110, 0b111110, 0b110011, 0b110011, 0b110011],
        'S' => [0b011110, 0b111111, 0b110000, 0b011110, 0b001111, 0b000011, 0b111111, 0b011110],
        'T' => [0b111111, 0b111111, 0b001100, 0b001100, 0b001100, 0b001100, 0b001100, 0b001100],
        'U' => [0b110011, 0b110011, 0b110011, 0b110011, 0b110011, 0b110011, 0b111111, 0b011110],
        'Y' => [0b110011, 0b110011, 0b111111, 0b011110, 0b001100, 0b001100, 0b001100, 0b001100],
        _ => [0; 8],
    }
}

/// Draw a cute plump category-colored rounded cartoon pill box at the bottom of the right rail
/// containing true 90-deg counter-clockwise rotated bold category text (`GAMES`, `SYS`, `UTIL`, `MEDIA`, `INTERNET`).
#[allow(clippy::too_many_arguments)]
fn draw_rail_cartoon_pill(
    ui: &mut Ui,
    it: &Item,
    rail_cx: i32,
    bottom_y: i32,
    rail_w: i32,
    active_k: f32,
    lift_px: i32,
) {
    let label = notch_rail_label(it);
    let count = label.chars().count() as i32;
    if count == 0 {
        return;
    }
    let gw = 6_i32;
    let gh = 8_i32;
    let gap = 2_i32;
    let text_h = count * gw + (count - 1) * gap;

    let box_w = (rail_w - 6).clamp(18, 22);
    let box_h = (text_h + 16).max(36);
    let rad = (box_w / 2).clamp(6, 9);
    let bx = rail_cx - box_w / 2 - 1;
    let by = bottom_y - box_h - lift_px;
    let pr = R::new(bx, by, box_w, box_h);

    let ink = crate::gfx::C::hex(0x090a0f);
    let pure_white = crate::gfx::C::hex(0xffffff);
    let fill_c = notch_pill_color(it, active_k);

    // 1. Solid hard offset cartoon drop shadow (+2px right, +2..3px down)
    let sh_off = 2 + if lift_px >= 4 { 1 } else { 0 };
    ui.cv.rounded_fill(R::new(pr.x + 2, pr.y + sh_off, pr.w, pr.h), rad, ink.alpha(0.92));

    // 2. Plump category-colored cartoon pill body + chunky 2px dark ink outline
    ui.cv.rounded_fill(pr, rad, fill_c);
    ui.cv.rounded_outline(pr, rad, 2, ink.alpha(0.96));

    // Crisp glossy sticker highlight along the left inner edge
    if pr.h > rad * 2 + 4 {
        ui.cv.fill(
            R::new(pr.x + 2, pr.y + rad, 1, pr.h - rad * 2),
            pure_white.alpha(0.45),
        );
    }

    // 3. True 90-deg counter-clockwise rotated bold dark-ink category text centered inside the pill
    let ox = pr.x + (pr.w - gh) / 2;
    let oy_bot = pr.y + (pr.h + text_h) / 2;
    let txt_c = ink.alpha(0.96);

    for (i, ch) in label.chars().enumerate() {
        let rows = rotated_glyph_6x8(ch);
        let ch_bot_y = oy_bot - 1 - (i as i32) * (gw + gap);
        for (gy, &bits) in rows.iter().enumerate() {
            for gx in 0..gw {
                if (bits >> (5 - gx)) & 1 != 0 {
                    let px = ox + gy as i32;
                    let py = ch_bot_y - gx;
                    ui.cv.fill(R::new(px, py, 1, 1), txt_c);
                }
            }
        }
    }
}

const FILTER_PILL_COUNT: usize = 6;
const FILTER_PILL_LABELS: [&str; FILTER_PILL_COUNT] = [
    "APPS",
    "RECENT",
    "GAMES",
    "MEDIA",
    "SYS",
    "UTIL",
];
const FILTER_PILL_H: i32 = 60;
const FILTER_PILL_GAP: i32 = 6;
const FILTER_PILL_STEP: i32 = FILTER_PILL_H + FILTER_PILL_GAP;

#[derive(Clone, Copy)]
struct FilterPillState {
    filter_idx: usize,
    pos: f32,
    vel: f32,
    scroll: f32,
    scroll_target: f32,
    scroll_vel: f32,
    max_scroll: f32,
    rail_r: R,
    last_at: Option<Instant>,
    last_n: usize,
    init: bool,
}

impl FilterPillState {
    const fn initial() -> Self {
        Self {
            filter_idx: 0,
            pos: 0.0,
            vel: 0.0,
            scroll: 0.0,
            scroll_target: 0.0,
            scroll_vel: 0.0,
            max_scroll: 0.0,
            rail_r: R::new(0, 0, 0, 0),
            last_at: None,
            last_n: 0,
            init: false,
        }
    }
}

thread_local! {
    static FILTER_PILL_STATE: std::cell::Cell<FilterPillState> =
        const { std::cell::Cell::new(FilterPillState::initial()) };
}

fn notch_matches_filter(it: &Item, idx: usize, filter_idx: usize) -> bool {
    match filter_idx {
        0 => true,
        1 => !matches!(it.kind, Kind::Sys(_)) && idx < 24,
        2 => app_cat_bucket(it) == 4,
        3 => app_cat_bucket(it) == 2,
        4 => app_cat_bucket(it) == 3,
        5 => !matches!(app_cat_bucket(it), 4 | 2 | 3),
        _ => true,
    }
}

fn filter_pill_accent(fi: usize) -> crate::gfx::C {
    match fi {
        0 => crate::gfx::C::hex(0xf4f4f6), // APPS   - Crisp White
        1 => crate::gfx::C::hex(0x38bdf8), // RECENT - Sky Cyan
        2 => crate::gfx::C::hex(0x10b981), // GAMES  - Emerald Green
        3 => crate::gfx::C::hex(0xb882ff), // MEDIA  - Vivid Violet
        4 => crate::gfx::C::hex(0xf59e0b), // SYS    - Warm Amber
        _ => crate::gfx::C::hex(0xf96b85), // UTIL   - Coral Rose
    }
}

fn filter_pill_blend_accent(pos: f32) -> crate::gfx::C {
    let clamped = pos.clamp(0.0, (FILTER_PILL_COUNT - 1) as f32);
    let i0 = clamped.floor() as usize;
    let i1 = (i0 + 1).min(FILTER_PILL_COUNT - 1);
    let frac = clamped - i0 as f32;
    filter_pill_accent(i0).lerp(filter_pill_accent(i1), frac)
}

fn filter_pill_center_scroll(fi: usize, rail_h: i32, max_scroll: f32) -> f32 {
    if max_scroll <= 0.0 || rail_h <= 0 {
        return 0.0;
    }
    let center_y = fi as f32 * FILTER_PILL_STEP as f32 + FILTER_PILL_H as f32 * 0.5;
    (center_y - rail_h as f32 * 0.5).clamp(0.0, max_scroll)
}

fn draw_pill_capsule_fill(ui: &mut Ui, r: R, c: crate::gfx::C) {
    if r.w <= 2 || r.h <= 2 || c.a() == 0 {
        return;
    }
    let rad = (r.h / 2).min(r.w / 2).max(1);
    ui.cv.rounded_fill(r, rad, c);
}

fn draw_pill_capsule_outline(ui: &mut Ui, r: R, thick: i32, c: crate::gfx::C) {
    if r.w <= 2 || r.h <= 2 || c.a() == 0 {
        return;
    }
    let rad = (r.h / 2).min(r.w / 2).max(1);
    ui.cv.rounded_outline(r, rad, thick.max(1), c);
}

/// Draw crisp 90-deg counter-clockwise rotated bold uppercase text centered inside a vertical pill.
fn draw_vertical_pill_rotated_text(ui: &mut Ui, pr: R, label: &str, c: crate::gfx::C) {
    let count = label.chars().count() as i32;
    if count == 0 || c.a() == 0 {
        return;
    }
    let gw = 6_i32;
    let gh = 8_i32;
    let gap = 2_i32;
    let text_h = count * gw + (count - 1) * gap;
    let ox = pr.x + (pr.w - gh) / 2;
    let oy_bot = pr.y + (pr.h + text_h) / 2;

    for (i, ch) in label.chars().enumerate() {
        let rows = rotated_glyph_6x8(ch);
        let ch_bot_y = oy_bot - 1 - (i as i32) * (gw + gap);
        for (gy, &bits) in rows.iter().enumerate() {
            for gx in 0..gw {
                if (bits >> (5 - gx)) & 1 != 0 {
                    let px = ox + gy as i32;
                    let py = ch_bot_y - gx;
                    ui.cv.fill(R::new(px, py, 1, 1), c);
                }
            }
        }
    }
}

pub fn select_carousel_filter(fidx: usize) {
    let clamped = fidx.min(FILTER_PILL_COUNT - 1);
    FILTER_PILL_STATE.with(|cell| {
        let mut fs = cell.get();
        fs.filter_idx = clamped;
        fs.scroll_target = filter_pill_center_scroll(clamped, fs.rail_r.h, fs.max_scroll);
        fs.last_at = Some(Instant::now());
        fs.init = true;
        cell.set(fs);
    });
    CAROUSEL_CAM.with(|cell| {
        let mut cs = cell.get();
        cs.pos = 0.0;
        cs.target = 0.0;
        cs.vel = 0.0;
        cs.last_lcur = 0;
        cs.last_at = Some(Instant::now());
        cell.set(cs);
    });
}

/// Handle mouse-wheel scrolling directly over the compact vertical filter pill rail.
/// Returns `true` when the pointer is over the pill rail so scrolling smoothly cycles & animates
/// the vertical pills without scrolling the app cards behind it.
pub fn filter_pill_scroll(st: &State, mx: f32, my: f32, dir: i32) -> bool {
    if !is_drawer(st) || !st.set.drawer_cards || st.set.drawer_layout != 1 || dir == 0 {
        return false;
    }
    let mut switched = false;
    let handled = FILTER_PILL_STATE.with(|cell| {
        let mut fs = cell.get();
        if fs.rail_r.w <= 0 || fs.rail_r.h <= 0 {
            return false;
        }
        let in_x = mx >= (fs.rail_r.x - 6) as f32 && mx <= (fs.rail_r.right() + 8) as f32;
        let in_y = my >= (fs.rail_r.y - 6) as f32 && my <= (fs.rail_r.bottom() + 6) as f32;
        if !in_x || !in_y {
            return false;
        }
        let step = if dir > 0 { 1_isize } else { -1_isize };
        let next = (fs.filter_idx as isize + step).clamp(0, (FILTER_PILL_COUNT - 1) as isize) as usize;
        if next != fs.filter_idx {
            fs.filter_idx = next;
            fs.scroll_target = filter_pill_center_scroll(next, fs.rail_r.h, fs.max_scroll);
            fs.vel += step as f32 * 4.5;
            fs.scroll_vel += step as f32 * 220.0;
            switched = true;
        } else {
            // Subtle tactile spring bounce when already at the top/bottom pill
            fs.scroll_vel += step as f32 * 110.0;
        }
        fs.last_at = Some(Instant::now());
        fs.init = true;
        cell.set(fs);
        true
    });
    if switched {
        CAROUSEL_CAM.with(|cell| {
            let mut cs = cell.get();
            cs.pos = 0.0;
            cs.target = 0.0;
            cs.vel = 0.0;
            cs.last_lcur = 0;
            cs.last_at = Some(Instant::now());
            cell.set(cs);
        });
    }
    handled
}

/// Draw one Crack-Free Exact-SDF Portrait Card matching `image_a43903.png` (W/H = 0.5806):
/// - Exact 5-edge rounded-pentagon SDF gives 100% crack-free, smooth outer & inner AA borders
/// - Simple, glow-free hover (clean upward lift, crisp rim brightening, subtle matte surface lift,
///   slight icon pop, and rising right-rail arrow)
#[allow(clippy::too_many_arguments)]
fn draw_notch_portrait_card(
    ui: &mut Ui,
    it: &Item,
    r: R,
    cur: bool,
    hov_amt: f32,
    hov_k: f32,
    smooth: bool,
    jelly: bool,
    star_rating: u8,
    star_hov: Option<u8>,
) {
    let t = ui.t;
    let white = crate::gfx::C::hex(0xffffff);
    let black = crate::gfx::C::hex(0x000000);
    let active_k = if cur { 1.0_f32 } else { hov_k };

    let lift = if smooth {
        let amt = if cur && hov_amt <= 0.01 { 0.80_f32 } else { hov_amt };
        (amt * if jelly { 8.0_f32 } else { 6.0_f32 }).round().clamp(-3.0, 10.0) as i32
    } else if cur || hov_k > 0.5 {
        4
    } else {
        0
    };
    let cr = R::new(r.x, r.y - lift, r.w, r.h);

    let wf = cr.w as f32;
    let hf = cr.h as f32;
    let cut_x = (wf * 0.246).clamp(24.0, 56.0);
    let cut_y = (hf * 0.169).clamp(28.0, 66.0);
    let rad = (wf * 0.082).clamp(10.0, 18.0);
    let bw = 1.5_f32 + 0.5_f32 * active_k;

    let strip_w = ((wf * 0.163).round() as i32).clamp(24, 36);
    let split_x_local = (cr.w - strip_w).max(cr.w / 2);
    let verts = build_core_pentagon(wf, hf, cut_x, cut_y, rad);

    // 1. Clean Subtle Silhouette Shadow
    let sh_dy = 3 + (lift / 2).max(0);
    let sh_a = if t.light { 0.06 + 0.05 * active_k } else { 0.28 + 0.14 * active_k };
    let sh_col = black.alpha(sh_a);
    let cap_rows = (rad.ceil() as i32) + 3;
    let band = (bw.ceil() as i32) + 5;

    for dy in 0..cr.h {
        let yf = dy as f32 + 0.5;
        let (xl, xr) = outer_span_bound(yf, wf, hf, cut_x, cut_y, rad);
        let lx = (xl.floor() as i32).max(0);
        let rx = (xr.ceil() as i32).min(cr.w);
        if rx > lx {
            ui.cv.fill(R::new(cr.x + lx, cr.y + dy + sh_dy, rx - lx, 1), sh_col);
        }
    }

    // 2. Clean Matte Colors (zero glow light)
    let border_col = if t.light {
        t.border.alpha(0.68).lerp(t.text_hi.alpha(0.88), active_k)
    } else {
        white.alpha(0.24).lerp(white.alpha(0.88), active_k)
    };

    let main_top = if t.light {
        white.lerp(crate::gfx::C::hex(0xf4f2ed), 0.25 * (1.0 - active_k))
    } else {
        t.panel.lerp(t.surface_hi, 0.14 + 0.18 * active_k)
    };
    let main_bot = if t.light {
        crate::gfx::C::hex(0xefede7).lerp(white, 0.25 * active_k)
    } else {
        crate::gfx::C::hex(0x0a0a0e).lerp(t.bg, 0.45).lerp(t.panel, 0.22 * active_k)
    };

    let strip_top = if t.light {
        crate::gfx::C::hex(0x23262e).lerp(crate::gfx::C::hex(0x2d313b), active_k)
    } else {
        crate::gfx::C::hex(0x07080b).lerp(t.panel, 0.18 + 0.16 * active_k)
    };
    let strip_bot = if t.light {
        crate::gfx::C::hex(0x1a1d24)
    } else {
        crate::gfx::C::hex(0x050608).lerp(t.bg, 0.25)
    };

    let div_col = if t.light {
        white.alpha(0.60 + 0.25 * active_k)
    } else {
        white.alpha(0.22 + 0.34 * active_k)
    };

    let div_y_local = (cr.h * 64 / 100).max(80);

    // 3. Hybrid Exact-SDF + Fast Flat-Span Rasterizer (0 cracks, smooth outer & inner AA)
    for dy in 0..cr.h {
        let py = dy as f32 + 0.5;
        let frac = dy as f32 / hf.max(1.0);
        let mut main_c = main_top.lerp(main_bot, frac.powf(0.90)).alpha(0.97);
        if dy >= div_y_local {
            main_c = if t.light {
                main_c.lerp(white, 0.45)
            } else {
                main_c.lerp(t.surface_hi, 0.10 + 0.08 * active_k)
            };
        }
        let strip_c = strip_top.lerp(strip_bot, frac).alpha(0.98);

        let (xl, xr) = outer_span_bound(py, wf, hf, cut_x, cut_y, rad);
        let x_min = (xl.floor() as i32 - 1).max(0);
        let x_max = (xr.ceil() as i32 + 1).min(cr.w - 1);

        if dy < cap_rows || dy >= cr.h - cap_rows {
            for dx in x_min..=x_max {
                let sd = card_sdf(dx as f32 + 0.5, py, &verts, rad);
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                if cov <= 0.02 {
                    continue;
                }
                let bt = (sd + bw + 0.5).clamp(0.0, 1.0);
                let base = if dx < split_x_local {
                    main_c
                } else if dx == split_x_local {
                    div_col
                } else {
                    strip_c
                };
                ui.cv.fill(R::new(cr.x + dx, cr.y + dy, 1, 1), base.lerp(border_col, bt).fade(cov));
            }
        } else {
            let l_end = (xl.ceil() as i32 + band).min(x_max);
            let r_start = (xr.floor() as i32 - band).max(l_end + 1);

            for dx in x_min..=l_end {
                let sd = card_sdf(dx as f32 + 0.5, py, &verts, rad);
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                if cov <= 0.02 {
                    continue;
                }
                let bt = (sd + bw + 0.5).clamp(0.0, 1.0);
                let base = if dx < split_x_local {
                    main_c
                } else if dx == split_x_local {
                    div_col
                } else {
                    strip_c
                };
                ui.cv.fill(R::new(cr.x + dx, cr.y + dy, 1, 1), base.lerp(border_col, bt).fade(cov));
            }

            let flat_l = l_end + 1;
            let flat_r = r_start;
            if flat_r > flat_l {
                let m_end = split_x_local.clamp(flat_l, flat_r);
                if m_end > flat_l {
                    ui.cv.fill(R::new(cr.x + flat_l, cr.y + dy, m_end - flat_l, 1), main_c);
                }
                if split_x_local >= flat_l && split_x_local < flat_r {
                    ui.cv.fill(R::new(cr.x + split_x_local, cr.y + dy, 1, 1), div_col);
                }
                let s_start = (split_x_local + 1).clamp(flat_l, flat_r);
                if flat_r > s_start {
                    ui.cv.fill(R::new(cr.x + s_start, cr.y + dy, flat_r - s_start, 1), strip_c);
                }
            }

            for dx in r_start..=x_max {
                let sd = card_sdf(dx as f32 + 0.5, py, &verts, rad);
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                if cov <= 0.02 {
                    continue;
                }
                let bt = (sd + bw + 0.5).clamp(0.0, 1.0);
                let base = if dx < split_x_local {
                    main_c
                } else if dx == split_x_local {
                    div_col
                } else {
                    strip_c
                };
                ui.cv.fill(R::new(cr.x + dx, cr.y + dy, 1, 1), base.lerp(border_col, bt).fade(cov));
            }
        }
    }

    // 4. Right Sidebar Strip Details: 5 Clickable Yellow Stars + Colored Cartoon Pill
    let rail_cx = cr.x + split_x_local + 1 + (cr.w - split_x_local - 3) / 2;
    let star_r = (hf * 0.0155).clamp(3.6, 4.8);
    let star_top_y = cr.y + ((hf * 0.062).round() as i32).max(16);
    let star_step = ((hf * 0.052).round() as i32).clamp(13, 16);
    let gold = crate::gfx::C::hex(0xfacc15);
    let gold_hi = crate::gfx::C::hex(0xfde047);

    for si in 1..=5_u8 {
        let sy = star_top_y + (si as i32 - 1) * star_step;
        let is_lit = si <= star_rating;
        let is_prev = star_hov.is_some_and(|h| si <= h);
        let sc = if is_lit {
            gold.lerp(gold_hi, if is_prev { 0.85 } else { 0.35 * active_k })
        } else if is_prev {
            gold_hi.alpha(0.74)
        } else {
            white.alpha(0.24 + 0.14 * active_k)
        };
        let draw_r = if is_prev && star_hov == Some(si) { star_r + 0.5 } else { star_r };
        draw_five_star_aa(ui, rail_cx, sy, draw_r, sc);
    }

    let pill_lift = if smooth {
        (hov_amt.max(0.0) * if jelly { 6.0_f32 } else { 4.0_f32 }).round() as i32
    } else if cur || hov_k > 0.5 {
        3
    } else {
        0
    };
    draw_rail_cartoon_pill(
        ui,
        it,
        rail_cx,
        cr.bottom() - 8,
        strip_w,
        active_k,
        pill_lift,
    );

    // 5. Left Main Panel: Simple Clean Icon + Clean Typography
    let main_x = cr.x + 2;
    let main_w = (split_x_local - 2).max(60);
    let main_cx = main_x + main_w / 2;
    let div_y = cr.y + div_y_local;


    let stage_top = cr.y + (cut_y * 0.52).round() as i32;
    let stage_h = (div_y - stage_top).max(60);
    let ic_cx = main_cx;
    let ic_cy = stage_top + stage_h / 2 - if smooth { (hov_amt * 2.5).round() as i32 } else { 0 };
    let base_ic = ((main_w.min(stage_h) * 56) / 100).clamp(48, 78);
    let grow_px = if smooth {
        let gmax = if jelly { 6.0_f32 } else { 4.0_f32 };
        ((hov_amt.max(0.0) * gmax / 2.0).round() as i32) * 2
    } else {
        0
    };
    let draw_sz = (base_ic + grow_px).min(main_w - 20).min(stage_h - 12).max(36);

    match &it.kind {
        Kind::App(_) | Kind::Win(_) => {
            ui.app_icon(&it.icon, ic_cx - draw_sz / 2, ic_cy - draw_sz / 2, draw_sz, 1.0);
        }
        Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Pin(_) | Kind::Clip(_) | Kind::Folder(_) | Kind::Web(_) | Kind::Yt(_) => {
            let scale = if draw_sz >= 64 { 6 } else if draw_sz >= 50 { 5 } else if draw_sz >= 38 { 4 } else { 3 };
            let glyph_px = 7 * scale;
            ui.cv.icon(
                if it.icon.is_empty() { "folder" } else { &it.icon },
                ic_cx - glyph_px / 2,
                ic_cy - glyph_px / 2,
                scale,
                if active_k > 0.35 { t.text_hi } else { t.text },
            );
        }
    }

    let seam_c = if t.light {
        t.border.alpha(0.45 + 0.25 * active_k)
    } else {
        white.alpha(0.10 + 0.14 * active_k)
    };
    ui.cv.fill(R::new(main_x + 12, div_y, (main_w - 24).max(12), 1), seam_c);
    if matches!(it.kind, Kind::Win(_)) {
        let pw = (ui.f.width(PX, "WINDOW") + 12).min((main_w - 20).max(48));
        let pr = R::new(main_x + main_w - pw - 10, cr.y + 10, pw, 18);
        ui.cv.rounded_fill(pr, 4, if active_k > 0.25 { t.ember.alpha(0.22) } else { t.surface_hi });
        ui.cv.rounded_outline(pr, 4, 1, if active_k > 0.25 { t.ember } else { t.border });
        ui.cv.text_center(ui.f, PX, pr, "WINDOW", if active_k > 0.25 { t.text_hi } else { t.text });
    }

    let raw = !matches!(it.kind, Kind::Sys(_));
    let name: &str = if raw { &it.name } else { crate::i18n::tr(&it.name) };
    let text_w = (main_w - 18).max(48);
    let foot_h = (cr.bottom() - 8 - div_y).max(46);
    let info_raw = it.sub.trim();
    let (l1, l2) = if !info_raw.is_empty() {
        wrap_cartridge_info(ui, info_raw, text_w)
    } else {
        (String::new(), String::new())
    };
    let info_lines = (!l1.is_empty()) as i32 + (!l2.is_empty()) as i32;
    let block_h = 18 + if info_lines > 0 { 6 + info_lines * 14 } else { 0 };
    let y_name = div_y + ((foot_h - block_h).max(8) / 2);

    let name_elided = ui.f.elide(PX, name, text_w);
    let nw = ui.f.width(PX, &name_elided).min(text_w);
    let nx = main_cx - nw / 2;
    let name_c = if active_k > 0.25 {
        if t.light { t.text_hi } else { white }
    } else {
        t.text_hi.fade(0.90)
    };
    ui.cv.text_in(ui.f, PX, R::new(nx, y_name, nw + 2, 16), &name_elided, name_c);
    if active_k > 0.35 {
        ui.cv.text_in(ui.f, PX, R::new(nx + 1, y_name, nw + 2, 16), &name_elided, name_c.fade(0.45 * active_k));
    }

    if info_lines > 0 {
        let info_c = t.text_dim.lerp(t.text, 0.16 * active_k).fade(0.78 + 0.20 * active_k);
        let y_l1 = y_name + 21;
        if !l1.is_empty() && y_l1 + 14 <= cr.bottom() - 8 {
            let w1 = ui.f.width(PX, &l1).min(text_w);
            ui.cv.text_in(ui.f, PX, R::new(main_cx - w1 / 2, y_l1, w1 + 2, 14), &l1, info_c);
        }
        let y_l2 = y_l1 + 14;
        if !l2.is_empty() && y_l2 + 14 <= cr.bottom() - 8 {
            let w2 = ui.f.width(PX, &l2).min(text_w);
            ui.cv.text_in(ui.f, PX, R::new(main_cx - w2 / 2, y_l2, w2 + 2, 14), &l2, info_c);
        }
    }
}

/// Renders the Finite (Non-Looping) Portrait Card Ribbon (7 visible at once, zero side buttons):
/// - Clean finite start (`0`) and finite end (`n - 7`): never wraps or loops endlessly
/// - Removes both left/right `<` `>` buttons for full edge-to-edge card width
/// - Ready for 1:1 left-click mouse drag-to-slide (`carousel_drag_press/motion/release`) plus
///   smooth wheel scrolling and interactive bottom scrub bar
#[allow(clippy::too_many_arguments)]
fn draw_notch_cards_stage(
    ui: &mut Ui,
    st: &State,
    drawer: R,
    inner_top: i32,
    frame_alpha: f32,
    raw_t: f32,
    animating: bool,
    anim_closing: bool,
    jelly: bool,
) {
    let t = ui.t;
    let l = &st.launcher;
    let n = l.items.len();
    if n == 0 {
        ui.cv.opacity = 1.0;
        return;
    }

    let smooth = st.set.smooth_anim();
    let (active_filter, pill_pos, pill_scroll) = FILTER_PILL_STATE.with(|cell| {
        let mut fs = cell.get();
        let now = Instant::now();
        let reset = !fs.init || fs.last_n != n || (!anim_closing && animating && raw_t < 0.08);
        if !smooth || reset {
            fs = FilterPillState::initial();
            fs.last_n = n;
            fs.last_at = Some(now);
            fs.init = true;
            cell.set(fs);
            return (0usize, 0.0_f32, 0.0_f32);
        }
        let dt = fs
            .last_at
            .map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045))
            .unwrap_or(0.016);
        let speed = st.set.anim_speed.clamp(0.25, 2.5);

        // Smooth spring animation for active pill highlight (`pos`)
        let tgt = fs.filter_idx as f32;
        let delta = tgt - fs.pos;
        if delta.abs() < 0.002 && fs.vel.abs() < 0.008 {
            fs.pos = tgt;
            fs.vel = 0.0;
        } else {
            let k = 220.0 / (speed * speed);
            let damp = 21.0 / speed;
            let acc = k * delta - damp * fs.vel;
            fs.vel += acc * dt;
            fs.pos = (fs.pos + fs.vel * dt).clamp(-0.35, (FILTER_PILL_COUNT - 1) as f32 + 0.35);
            ui.anim = true;
        }

        // Smooth spring animation for vertical pill rail scroll (`scroll`)
        fs.scroll_target = fs.scroll_target.clamp(0.0, fs.max_scroll.max(0.0));
        let sdelta = fs.scroll_target - fs.scroll;
        if sdelta.abs() < 0.25 && fs.scroll_vel.abs() < 0.6 {
            fs.scroll = fs.scroll_target;
            fs.scroll_vel = 0.0;
        } else {
            let sk = 190.0 / (speed * speed);
            let sdamp = 22.0 / speed;
            let sacc = sk * sdelta - sdamp * fs.scroll_vel;
            fs.scroll_vel += sacc * dt;
            fs.scroll = (fs.scroll + fs.scroll_vel * dt).clamp(-18.0, fs.max_scroll.max(0.0) + 18.0);
            ui.anim = true;
        }

        fs.last_n = n;
        fs.last_at = Some(now);
        cell.set(fs);
        (fs.filter_idx, fs.pos, fs.scroll)
    });

    let filtered_slots: Vec<usize> = (0..n)
        .filter(|&i| notch_matches_filter(&l.items[i], i, active_filter))
        .collect();
    let pool: Vec<usize> = if filtered_slots.is_empty() {
        (0..n).collect()
    } else {
        filtered_slots
    };
    let n = pool.len();

    let rail_pill_w = 30_i32;
    let rail_pill_gap_l = 8_i32;

    // 1. Edge-to-Edge Exact 0.5806 W/H Portrait Card Geometry (uses full left/right drawer width!)
    const REF_RATIO: f32 = 209.0 / 360.0;
    let pad_x = 12_i32;
    let gap_x = 10_i32;
    let top_y = (inner_top + 4).max(drawer.y + 20);
    let avail_w = (drawer.w - pad_x * 2 - rail_pill_w - rail_pill_gap_l).max(280);
    let est_avail_h = (drawer.bottom() - top_y - 22).max(176);
    let est_max_h = (est_avail_h - 4).clamp(172, 324);
    let ideal_w = est_max_h as f32 * REF_RATIO;
    let cols = (((avail_w + gap_x) as f32) / (ideal_w + gap_x as f32))
        .ceil()
        .clamp(4.0, (NOTCH_CARD_COLS + 2) as f32) as usize;

    let can_scroll = n > cols;
    let max_cam = n.saturating_sub(cols) as f32;
    let track_h = if can_scroll { 16_i32 } else { 8_i32 };
    let avail_h = (drawer.bottom() - top_y - track_h - 4).max(176);
    let max_h = (avail_h - 4).clamp(172, 324);

    let max_w_by_cols = ((avail_w - gap_x * (cols as i32 - 1)) / cols as i32).max(104);
    let mut card_w = max_w_by_cols.min(((max_h as f32) * REF_RATIO).round() as i32);
    let mut card_h = ((card_w as f32) / REF_RATIO).round() as i32;
    if card_h > max_h {
        card_h = max_h;
        card_w = ((card_h as f32) * REF_RATIO).round() as i32;
    }
    let oy = top_y + 4 + (avail_h - 4 - card_h).max(0) / 2;
    let pitch = (card_w + gap_x) as f32;

    let vis_cnt = n.min(cols);
    let used_w = vis_cnt as i32 * card_w + (vis_cnt.saturating_sub(1) as i32) * gap_x;
    let cards_area_w = (drawer.w - pad_x * 2 - rail_pill_w - rail_pill_gap_l).max(used_w);
    let ox = drawer.x + pad_x + (cards_area_w - used_w) / 2;
    let stage_r = R::new(ox - 6, oy - 8, used_w + 12, card_h + 16);

    // Sort apps so higher yellow-star cards move UP to the front (5★ -> 4★ -> 3★ -> 2★ -> 1★ -> 0★)
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        card_star_rating(&l.items[pool[b]])
            .cmp(&card_star_rating(&l.items[pool[a]]))
            .then_with(|| a.cmp(&b))
    });

    // 2. Finite Clamped Momentum Camera (`CAROUSEL_CAM` — strictly bounded `0.0 ..= max_cam`)
    // Completely decoupled from `l.cur` / mouse-hover: ONLY mouse drag, scrub-bar drag, wheel scroll,
    // filter switch, or star-click promotion can move the camera.
    let (cam, _cam_vel, is_dragging) = CAROUSEL_CAM.with(|cell| {
        let mut s = cell.get();
        let now = Instant::now();
        s.stage_r = stage_r;
        s.pitch = pitch;
        s.max_cam = max_cam;

        let reset_now = !s.init || s.last_n != n || (!anim_closing && animating && raw_t < 0.08);
        if anim_closing {
            if raw_t >= 0.94 {
                cell.set(CarouselState::initial());
            } else {
                s.pressing = false;
                s.scrubbing = false;
                s.dragging = false;
                cell.set(s);
            }
            return (s.pos.clamp(0.0, max_cam), 0.0, false);
        }

        if !smooth || reset_now {
            s = CarouselState::initial();
            s.pos = 0.0;
            s.target = 0.0;
            s.last_at = Some(now);
            s.last_n = n;
            s.init = true;
            s.stage_r = stage_r;
            s.pitch = pitch;
            s.max_cam = max_cam;
            cell.set(s);
            return (0.0, 0.0, false);
        }

        if s.dragging {
            s.last_at = Some(now);
            cell.set(s);
            return (s.pos, 0.0, true);
        }

        let dt = s
            .last_at
            .map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045))
            .unwrap_or(0.016);
        let speed = st.set.anim_speed.clamp(0.25, 2.5);
        s.target = s.target.clamp(0.0, max_cam);
        let delta = s.target - s.pos;

        if delta.abs() < 0.002 && s.vel.abs() < 0.008 {
            s.pos = s.target;
            s.vel = 0.0;
        } else {
            let k = (if jelly { 165.0 } else { 150.0 }) / (speed * speed);
            let damp = (if jelly { 16.5 } else { 24.5 }) / speed;
            let acc = k * delta - damp * s.vel;
            s.vel += acc * dt;
            s.pos += s.vel * dt;
            if s.pos < -0.65 {
                s.pos = -0.65;
                s.vel = s.vel.max(0.0);
            } else if s.pos > max_cam + 0.65 {
                s.pos = max_cam + 0.65;
                s.vel = s.vel.min(0.0);
            }
            ui.anim = true;
        }
        s.last_at = Some(now);
        cell.set(s);
        (s.pos, s.vel, false)
    });

    // 3. Collect ONLY valid finite display positions `0..n`
    let first_disp = (cam.floor() as isize - 1).max(0) as usize;
    let last_disp = (cam.ceil() as isize + cols as isize).min(n as isize - 1) as usize;

    // 4. Hover hit-testing (using real `slot = order[disp]` so hover stays glued to the right app!)
    let now_hov = if !anim_closing && !is_dragging {
        let mut found = None;
        for disp in first_disp..=last_disp {
            let vp = disp as f32 - cam;
            if vp < -0.25 || vp > (vis_cnt as f32 - 0.75) {
                continue;
            }
            let cx = ox + (vp * pitch).round() as i32;
            if ui.hover(R::new(cx, oy, card_w, card_h)) {
                found = Some(order[disp]);
                break;
            }
        }
        found
    } else {
        None
    };

    let (hov_cur, hov_prev, hov_in, hov_out) = if !smooth || anim_closing || is_dragging {
        DRAWER_HOV.with(|c| c.set((None, None, None)));
        (None, None, 0.0_f32, 0.0_f32)
    } else {
        let (mut hc, mut hp, mut hat) = DRAWER_HOV.with(|c| c.get());
        if now_hov != hc {
            hp = hc;
            hc = now_hov;
            hat = Some(Instant::now());
            DRAWER_HOV.with(|c| c.set((hc, hp, hat)));
        }
        let dur = (if jelly { 215.0_f32 } else { 135.0_f32 } * st.set.anim_speed.max(0.1)).max(36.0);
        let ht = hat
            .map(|at| (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0))
            .unwrap_or(1.0);
        if ht < 1.0 && (hc.is_some() || hp.is_some()) {
            ui.anim = true;
        }
        let ein = if jelly {
            crate::render::jelly_spring(ht)
        } else {
            ease_out_quart(ht)
        };
        let eout = 1.0 - ease_out_quart(ht);
        (hc, hp, ein, eout)
    };

    // 5. Render Finite Star-Sorted Portrait Ribbon with non-overlapping 5-star click zones
    let clip_x = (ox - 6).max(drawer.x + 6);
    let clip_r = (ox + used_w + 6).min(drawer.right() - 6);
    let clip_top = (top_y - 12).max(drawer.y + 4);
    let clip_bot = (drawer.bottom() - track_h + 4).min(drawer.bottom() - 2);
    ui.cv.push_clip(R::new(
        clip_x,
        clip_top,
        (clip_r - clip_x).max(40),
        (clip_bot - clip_top).max(40),
    ));

    let strip_w_hit = ((card_w as f32 * 0.163).round() as i32).clamp(24, 36);
    let split_x_hit = (card_w - strip_w_hit).max(card_w / 2);
    let star_top_off = ((card_h as f32 * 0.062).round() as i32).max(16);
    let star_step_hit = ((card_h as f32 * 0.052).round() as i32).clamp(13, 16);

    for disp in first_disp..=last_disp {
        let slot = order[disp];
        let real_slot = pool[slot];
        let Some(it) = l.items.get(real_slot) else { continue };
        let vp = disp as f32 - cam;

        let edge_alpha = if !can_scroll {
            1.0_f32
        } else if vp < 0.0 {
            (1.0 + vp * 1.15).clamp(0.0, 1.0)
        } else if vp > (cols as f32 - 1.0) {
            (1.0 - (vp - (cols as f32 - 1.0)) * 1.15).clamp(0.0, 1.0)
        } else {
            1.0_f32
        };
        if edge_alpha <= 0.02 {
            continue;
        }

        let card_p = if !animating {
            1.0_f32
        } else if anim_closing {
            (1.0 - ease_in_cubic((raw_t * 1.15).min(1.0))).clamp(0.0, 1.0)
        } else {
            let delay = 0.02 + vp.clamp(0.0, cols as f32) * 0.026;
            let span = (1.0 - delay).max(0.28);
            let u = ((raw_t - delay) / span).clamp(0.0, 1.0);
            if jelly {
                crate::render::jelly_spring(u)
            } else {
                ease_out_quart(u)
            }
        };
        if card_p <= 0.01 {
            continue;
        }

        let open_drop = ((1.0 - card_p) * if jelly { 26.0 } else { 18.0 }).round() as i32;
        let x_pos = ox + (vp * pitch).round() as i32;
        let base_r = R::new(x_pos, oy + open_drop, card_w, card_h);

        let hov_amt = if !anim_closing && !is_dragging {
            if hov_cur == Some(slot) {
                hov_in
            } else if hov_prev == Some(slot) {
                hov_out
            } else {
                0.0_f32
            }
        } else {
            0.0_f32
        };
        let hov_k = hov_amt.clamp(0.0, 1.0);
        let cur = !is_dragging && hov_cur.is_none() && real_slot == l.cur;

        // Compute exact lifted top Y so star hit zones track the card cleanly on hover
        let lift_est = if smooth {
            let amt = if cur && hov_amt <= 0.01 { 0.80_f32 } else { hov_amt };
            (amt * if jelly { 8.0_f32 } else { 6.0_f32 }).round().clamp(-3.0, 10.0) as i32
        } else if cur || hov_k > 0.5 {
            4
        } else {
            0
        };
        let top_eff = oy - lift_est;
        let rail_x = x_pos + split_x_hit;
        let rail_w_z = (card_w - split_x_hit).max(20);
        let half_step = star_step_hit / 2;

        let mut star_hov: Option<u8> = None;
        if !anim_closing && !is_dragging && edge_alpha > 0.65 {
            for si in 1..=5_u8 {
                let sy = top_eff + star_top_off + (si as i32 - 1) * star_step_hit;
                let z = R::new(rail_x, sy - half_step, rail_w_z, star_step_hit);
                if ui.hover(z) {
                    star_hov = Some(si);
                    break;
                }
            }
        }

        let rating = card_star_rating(it);
        ui.cv.opacity = (frame_alpha * edge_alpha * card_p.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        draw_notch_portrait_card(ui, it, base_r, cur, hov_amt, hov_k, smooth, jelly, rating, star_hov);

        if !anim_closing && edge_alpha > 0.65 {
            // 100% non-overlapping zones: clicking any of the 5 stars NEVER launches the app!
            let stars_zone_top = (top_eff + star_top_off - half_step).max(top_eff);
            let stars_zone_bot = top_eff + star_top_off + 4 * star_step_hit + (star_step_hit - half_step);
            // Left main panel -> launch app
            ui.zone(R::new(x_pos, oy, split_x_hit, card_h), Act::LRun(real_slot), Cur::Pointer);
            // Right rail below the 5 stars (including the colored cartoon pill) -> launch app
            if stars_zone_bot < oy + card_h {
                ui.zone(
                    R::new(rail_x, stars_zone_bot, rail_w_z, (oy + card_h - stars_zone_bot).max(8)),
                    Act::LRun(real_slot),
                    Cur::Pointer,
                );
            }
            // Individual star click zones 1..=5 -> toggle yellow star & promote card up!
            for si in 1..=5_u8 {
                let sy = stars_zone_top + (si as i32 - 1) * star_step_hit;
                ui.zone(R::new(rail_x, sy, rail_w_z, star_step_hit), Act::LStar(real_slot, si), Cur::Pointer);
            }
        }
    }
    ui.cv.pop_clip();

    // 6. Clean Minimal Bottom Glide Track ONLY (zero side buttons; maps strictly 0..=max_cam)
    if can_scroll && !anim_closing {
        ui.cv.opacity = frame_alpha;
        let track_w = (used_w * 34 / 100).clamp(160, 360);
        let track_x = drawer.x + (drawer.w - track_w) / 2;
        let track_y = drawer.bottom() - 12;
        CAROUSEL_CAM.with(|cell| {
            let mut s = cell.get();
            s.track_r = R::new(track_x, track_y - 8, track_w, 20);
            cell.set(s);
        });
        ui.cv.rounded_fill(R::new(track_x, track_y, track_w, 4), 2, t.border.alpha(0.45));

        let thumb_w = ((track_w as f32) * (cols as f32 / n as f32))
            .round()
            .clamp(28.0, (track_w / 2) as f32) as i32;
        let u_cam = if max_cam > 0.0 {
            (cam / max_cam).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_x = track_x + (((track_w - thumb_w) as f32) * u_cam).round() as i32;
        ui.cv.rounded_fill(
            R::new(thumb_x, track_y, thumb_w, 4),
            2,
            if t.light {
                t.text_hi.alpha(0.82)
            } else {
                crate::gfx::C::hex(0xffffff).alpha(0.84)
            },
        );

        let step_cards = page_size(st).max(1);
        let max_stop = (n.saturating_sub(cols)).div_ceil(step_cards).max(1);
        let segs = (max_stop + 1).min(20);
        for s in 0..segs {
            let sx = track_x + (track_w * s as i32) / segs as i32;
            let ex = track_x + (track_w * (s as i32 + 1)) / segs as i32;
            let stop_idx = if segs <= 1 {
                0
            } else {
                (s * max_stop + (segs - 1) / 2) / (segs - 1)
            };
            ui.zone(
                R::new(sx, track_y - 6, (ex - sx).max(6), 16),
                Act::LPage(stop_idx),
                Cur::Pointer,
            );
        }
    }
    // Draw compact vertical right-edge filter pill rail (rotated text + smooth scroll animation)
    if !anim_closing {
        let pill_w_act = 24_i32;
        let pill_w_idle = 22_i32;
        let total_stack_h = FILTER_PILL_COUNT as i32 * FILTER_PILL_H
            + (FILTER_PILL_COUNT as i32 - 1) * FILTER_PILL_GAP;
        let rail_clip_r = R::new(
            drawer.right() - pad_x - rail_pill_w,
            oy,
            rail_pill_w,
            card_h.max(48),
        );
        let max_scroll_px = (total_stack_h - rail_clip_r.h).max(0) as f32;

        FILTER_PILL_STATE.with(|cell| {
            let mut fs = cell.get();
            fs.rail_r = rail_clip_r;
            fs.max_scroll = max_scroll_px;
            let desired = filter_pill_center_scroll(fs.filter_idx, rail_clip_r.h, max_scroll_px);
            if (fs.scroll_target - desired).abs() > 0.5 && fs.scroll_vel.abs() < 1.0 {
                fs.scroll_target = desired;
            }
            cell.set(fs);
        });

        let scroll_off = pill_scroll.round() as i32;
        let content_top = if max_scroll_px <= 0.0 {
            rail_clip_r.y + (rail_clip_r.h - total_stack_h).max(0) / 2
        } else {
            rail_clip_r.y - scroll_off
        };
        let rail_cx = rail_clip_r.x + (rail_clip_r.w - 4) / 2;

        let white_c = crate::gfx::C::hex(0xffffff);
        let ink_c = crate::gfx::C::hex(0x090a0f);
        let base_bg = crate::gfx::C::hex(if t.light { 0xf4f4f6 } else { 0x121216 });

        ui.cv.push_clip(rail_clip_r);

        // 1. Sliding active vertical pill capsule (smoothly interpolates position & category accent)
        let act_y = content_top + (pill_pos * FILTER_PILL_STEP as f32).round() as i32;
        let act_r = R::new(rail_cx - pill_w_act / 2, act_y, pill_w_act, FILTER_PILL_H);
        let act_accent = filter_pill_blend_accent(pill_pos);
        ui.cv.opacity = frame_alpha;
        draw_pill_capsule_fill(ui, R::new(act_r.x + 1, act_r.y + 2, act_r.w, act_r.h), ink_c.alpha(0.55));
        draw_pill_capsule_fill(ui, act_r, act_accent.alpha(0.95));
        draw_pill_capsule_outline(ui, act_r, 1, ink_c.alpha(0.92));

        // 2. Individual compact vertical pills with 90-deg rotated text & edge fade while scrolling
        for (fi, &lbl) in FILTER_PILL_LABELS.iter().enumerate() {
            let py = content_top + fi as i32 * FILTER_PILL_STEP;
            let p_bot = py + FILTER_PILL_H;
            if p_bot < rail_clip_r.y - 4 || py > rail_clip_r.bottom() + 4 {
                continue;
            }
            let vis_top = py.max(rail_clip_r.y);
            let vis_bot = p_bot.min(rail_clip_r.bottom());
            let vis_h = (vis_bot - vis_top).max(0);
            let edge_k = (vis_h as f32 / (FILTER_PILL_H as f32 * 0.45)).clamp(0.18, 1.0);

            let is_act = fi == active_filter;
            let hit_r = R::new(rail_clip_r.x, vis_top, rail_clip_r.w, vis_h.max(1));
            let is_hov = vis_h >= 12 && ui.hover(hit_r);

            // Subtle curve offset: active/hovered pill nudges 1px inward cleanly
            let w_p = if is_act {
                pill_w_act
            } else if is_hov {
                pill_w_act
            } else {
                pill_w_idle
            };
            let pr = R::new(rail_cx - w_p / 2, py, w_p, FILTER_PILL_H);
            ui.cv.opacity = (frame_alpha * edge_k).clamp(0.0, 1.0);

            if !is_act {
                draw_pill_capsule_fill(
                    ui,
                    pr,
                    base_bg
                        .lerp(t.surface_hi, if is_hov { 0.55 } else { 0.22 })
                        .alpha(if t.light { 0.84 } else { 0.78 }),
                );
                let border_c = if is_hov {
                    filter_pill_accent(fi).alpha(0.88)
                } else {
                    t.border.alpha(0.58)
                };
                draw_pill_capsule_outline(ui, pr, 1, border_c);
            }

            let txt_c = if is_act {
                ink_c.alpha(0.96)
            } else if is_hov {
                white_c.alpha(0.96)
            } else if t.light {
                t.text.fade(0.86)
            } else {
                white_c.alpha(0.72)
            };
            draw_vertical_pill_rotated_text(ui, pr, lbl, txt_c);

            if vis_h >= 12 {
                ui.zone(hit_r, Act::LFilter(fi), Cur::Pointer);
            }
        }

        ui.cv.pop_clip();

        // 3. Subtle 2px vertical scroll indicator on the far right edge when pills scroll
        if max_scroll_px > 1.0 {
            ui.cv.opacity = frame_alpha * 0.75;
            let bar_x = drawer.right() - pad_x - 2;
            let bar_y = rail_clip_r.y + 8;
            let bar_h = (rail_clip_r.h - 16).max(24);
            ui.cv.fill(R::new(bar_x, bar_y, 2, bar_h), t.border.alpha(0.32));
            let thumb_h = ((bar_h as f32 * (rail_clip_r.h as f32 / total_stack_h as f32)).round() as i32)
                .clamp(16, bar_h);
            let frac = (pill_scroll / max_scroll_px).clamp(0.0, 1.0);
            let thumb_y = bar_y + ((bar_h - thumb_h) as f32 * frac).round() as i32;
            ui.cv.fill(R::new(bar_x, thumb_y, 2, thumb_h), filter_pill_blend_accent(pill_pos).alpha(0.85));
        }
    }

    ui.cv.opacity = 1.0;
}

/// Dispatcher between saved Drawer Card layouts (switchable live in Settings -> Look -> Drawer layout):
/// - `0` = Layout #3: Horizontal Cartridge Rack (15 modules/page)
/// - `1` = Finite Crack-Free Portrait Card Ribbon (7 visible, drag + scroll ready)
#[allow(clippy::too_many_arguments)]
fn draw_card_deck_stage(
    ui: &mut Ui,
    st: &State,
    drawer: R,
    inner_top: i32,
    frame_alpha: f32,
    raw_t: f32,
    animating: bool,
    anim_closing: bool,
    jelly: bool,
) {
    if st.set.drawer_layout == 0 {
        draw_cartridge_rack_stage(
            ui,
            st,
            drawer,
            inner_top,
            frame_alpha,
            raw_t,
            animating,
            anim_closing,
            jelly,
        );
    } else {
        draw_notch_cards_stage(
            ui,
            st,
            drawer,
            inner_top,
            frame_alpha,
            raw_t,
            animating,
            anim_closing,
            jelly,
        );
    }
}

fn draw_bottom_drawer(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let l = &st.launcher;
    let n = l.items.len();

    let (raw_t, anim_closing) = DRAWER_ANIM.with(|c| c.get());
    let animating = raw_t < 0.999 || anim_closing;
    let jelly = st.set.jelly_anim();

    // 0.0 (hidden) -> 1.0 (open); Jelly adds damped harmonic bounce + squash-and-stretch
    let p_open = if !animating {
        1.0_f32
    } else if anim_closing {
        if jelly { crate::render::jelly_close(raw_t) } else { 1.0 - ease_in_cubic(raw_t) }
    } else if jelly {
        crate::render::jelly_spring(raw_t)
    } else {
        ease_out_quint(raw_t)
    };
    let wob = if jelly && animating && !anim_closing {
        crate::render::jelly_wobble(raw_t)
    } else {
        0.0_f32
    };

    let cards = st.set.drawer_cards;
    let cols = drawer_cols(st);
    let rows = drawer_rows(st);
    let grid_rows = if cards { 1 } else { rows };
    let per_page = cols * grid_rows;
    let dock_clear = 74;
    let base_w = (w * 86 / 100).clamp(760, 1480).min(w - 48);
    let target_h = if cards {
        match rows {
            2 => 274,
            3 => 372,
            _ => 464,
        }
    } else {
        match rows {
            2 => 256,
            3 => 348,
            _ => 436,
        }
    };
    let base_h = target_h.min(h - dock_clear - 56).max(200);

    // Smooth glide in Default mode; bouncy spring + squash-and-stretch in Jelly mode
    let slide_dist = if jelly {
        if anim_closing { 96.0_f32 } else { 126.0_f32 }
    } else if anim_closing {
        88.0_f32
    } else {
        110.0_f32
    };
    let slide_y = ((1.0 - p_open) * slide_dist).round() as i32;
    let width_p = if jelly {
        (0.92 + 0.08 * p_open.clamp(0.0, 1.12) - wob * 0.055).clamp(0.84, 1.06)
    } else {
        0.96 + 0.04 * p_open
    };
    let height_p = if jelly {
        (1.0 + wob * 0.075).clamp(0.92, 1.08)
    } else {
        1.0_f32
    };

    let drawer_w = ((base_w as f32 * width_p).round() as i32).clamp(320, w - 24);
    let drawer_h = ((base_h as f32 * height_p).round() as i32).clamp(180, h - dock_clear - 32);
    let dx = (w - drawer_w) / 2;
    let dy = ((h - dock_clear - drawer_h).max(32)) + slide_y;
    let drawer = R::new(dx, dy, drawer_w, drawer_h);

    // Floating search pill lifts (or bounces with phase lag in Jelly) into its top-edge slot
    let search_p = if !animating {
        1.0_f32
    } else if anim_closing {
        if jelly {
            crate::render::jelly_close((raw_t * 1.15).min(1.0))
        } else {
            (1.0 - ease_in_cubic((raw_t * 1.2).min(1.0))).clamp(0.0, 1.0)
        }
    } else if jelly {
        crate::render::jelly_spring(((raw_t - 0.05) / 0.92).clamp(0.0, 1.0))
    } else {
        ease_out_quart(((raw_t - 0.06) / 0.72).clamp(0.0, 1.0))
    };
    let search_lift = ((1.0 - search_p) * if jelly { 22.0 } else { 16.0 }).round() as i32;
    let search_w = ((drawer_w * 38 / 100).clamp(320, 500) as f32 * (0.92 + 0.08 * search_p.clamp(0.0, 1.14))).round() as i32;
    let search_h = 34;
    let field = R::new((w - search_w) / 2, dy - 18 + search_lift, search_w, search_h);

    if !anim_closing {
        ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);
    }

    // Drawer pixel frame with clean alpha fade
    let frame_alpha = if !animating {
        1.0_f32
    } else if anim_closing {
        (1.0 - raw_t * raw_t).clamp(0.0, 1.0)
    } else {
        0.30 + 0.70 * ease_out_quart((raw_t * 1.45).min(1.0))
    };
    ui.cv.opacity = frame_alpha;
    ui.frame(drawer, true);

    // Center-out accent sweep along the top border
    let sweep_p = if !animating {
        1.0_f32
    } else if anim_closing {
        p_open
    } else {
        ease_out_quart(((raw_t - 0.05) / 0.85).clamp(0.0, 1.0))
    };
    let sweep_w = ((drawer.w - 8) as f32 * sweep_p).round() as i32;
    if sweep_w > 4 {
        let sx = drawer.x + (drawer.w - sweep_w) / 2;
        let line_col = if animating && !anim_closing {
            t.ember.lerp(t.red, raw_t)
        } else {
            t.red
        };
        ui.cv.fill(R::new(sx, drawer.y + 1, sweep_w, 2), line_col);
    }

    // Search pill
    ui.cv.opacity = (frame_alpha * search_p).clamp(0.0, 1.0);
    let kw_active = if !l.clip { split_keyword(&l.field.text).map(|(k, _)| k) } else { None };
    let field = if let Some(kw) = kw_active {
        let badge = R::new(field.x, field.y, 36, field.h);
        draw_kw_badge(ui, kw, badge);
        R::new(field.x + 42, field.y, (field.w - 42).max(160), field.h)
    } else {
        field
    };
    ui.field(field, &l.field, "Type to search…", true, false, Act::Block);
    ui.cv.opacity = frame_alpha;

    if kw_active.is_some() {
        let inner_top = field.bottom() + 10;
        let area = R::new(drawer.x + 14, inner_top, drawer.w - 28, (drawer.bottom() - inner_top - 12).max(120));
        draw_keyword_results(ui, st, area, false);
        ui.cv.opacity = 1.0;
        return;
    }

    if n == 0 {
        ui.text_center(PX, R::new(drawer.x, drawer.y + drawer.h / 2 - 10, drawer.w, 20), "ничего не нашлось", t.text_faint);
        ui.cv.opacity = 1.0;
        return;
    }

    if cards {
        draw_card_deck_stage(ui, st, drawer, field.bottom() + 8, frame_alpha, raw_t, animating, anim_closing, jelly);
        return;
    }

    let pages = n.div_ceil(per_page);
    let page = (l.cur / per_page).min(pages.saturating_sub(1));
    let start = page * per_page;

    let pad_x = 18;
    let inner_top = field.bottom() + 10;
    let pager_h = if pages > 1 { 26 } else { 10 };
    let inner_h = (drawer.bottom() - inner_top - pager_h).max(120);
    let inner_w = drawer.w - pad_x * 2;

    let gap_x = if cards { 16 } else { 8 };
    let gap_y = if cards { 0 } else { 8 };
    let min_cw = if cards { 124 } else { 68 };
    let min_ch = if cards { 160 } else { 64 };
    let cell_h = ((inner_h - gap_y * (grid_rows as i32 - 1)) / grid_rows as i32).max(min_ch);
    let avail_w = ((inner_w - gap_x * (cols as i32 - 1)) / cols as i32).max(min_cw);
    let cell_w = if cards { avail_w.min((cell_h * 90 / 100).max(min_cw)) } else { avail_w };
    let grid_w = cell_w * cols as i32 + gap_x * (cols as i32 - 1);
    let grid_h = cell_h * grid_rows as i32 + gap_y * (grid_rows as i32 - 1);
    let ox = drawer.x + (drawer.w - grid_w) / 2;
    let oy = inner_top + ((inner_h - grid_h) / 2).max(0);
    let icon_sz = if cell_h >= 84 { 40 } else { 32 };
    let _ = &l.counts;

    // Clip icon wave inside drawer bounds with extra top headroom so hovered row-0 icons never clip
    let clip_top = (inner_top - 18).max(drawer.y + 2);
    ui.cv.push_clip(R::new(drawer.x + 2, clip_top, drawer.w - 4, (drawer.bottom() - clip_top).max(40)));

    // Hover animation state for drawer tiles/cards (smooth lift + grow; spring bounce in Jelly; static in Legacy)
    let smooth = st.set.smooth_anim();
    let now_hov = if !anim_closing && smooth {
        let mut found = None;
        for (slot, _) in l.items.iter().enumerate().skip(start).take(per_page) {
            let local = slot - start;
            let col = (local % cols) as i32;
            let row = (local / cols) as i32;
            let hit = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);
            if ui.hover(hit) {
                found = Some(slot);
                break;
            }
        }
        found
    } else {
        None
    };

    let (hov_cur, hov_prev, hov_in, hov_out) = if !smooth || anim_closing {
        DRAWER_HOV.with(|c| c.set((None, None, None)));
        (None, None, 0.0_f32, 0.0_f32)
    } else {
        let (mut hc, mut hp, mut hat) = DRAWER_HOV.with(|c| c.get());
        if now_hov != hc {
            hp = hc;
            hc = now_hov;
            hat = Some(Instant::now());
            DRAWER_HOV.with(|c| c.set((hc, hp, hat)));
        }
        let dur = (if jelly { 230.0_f32 } else { 140.0_f32 } * st.set.anim_speed.max(0.1)).max(40.0);
        let ht = hat.map(|at| (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)).unwrap_or(1.0);
        if ht < 1.0 && (hc.is_some() || hp.is_some()) {
            ui.anim = true;
        }
        let ein = if jelly { crate::render::jelly_spring(ht) } else { ease_out_quart(ht) };
        let eout = 1.0 - ease_out_quart(ht);
        (hc, hp, ein, eout)
    };

    let mid_col = (cols as f32 - 1.0) * 0.5;
    for (slot, it) in l.items.iter().enumerate().skip(start).take(per_page) {
        let local = slot - start;
        let col = (local % cols) as i32;
        let row = (local / cols) as i32;

        let cell_p = if !animating {
            1.0_f32
        } else if anim_closing {
            (1.0 - ease_in_cubic((raw_t * 1.15).min(1.0))).clamp(0.0, 1.0)
        } else {
            let delay = 0.06 + (row as f32) * 0.045 + (col as f32 - mid_col).abs() * 0.022;
            let span = (1.0 - delay).max(0.28);
            let u = ((raw_t - delay) / span).clamp(0.0, 1.0);
            if jelly {
                crate::render::jelly_spring(u)
            } else {
                ease_out_quart(u)
            }
        };
        if cell_p <= 0.01 {
            continue;
        }
        let cell_lift = ((1.0 - cell_p) * if jelly { 26.0 } else { 20.0 }).round() as i32;
        ui.cv.opacity = (frame_alpha * cell_p.clamp(0.0, 1.0)).clamp(0.0, 1.0);

        let r = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y) + cell_lift, cell_w, cell_h);

        let cur = slot == l.cur;
        let hov = !anim_closing && ui.hover(r);
        let hov_amt = if smooth && !anim_closing {
            if hov_cur == Some(slot) {
                hov_in
            } else if hov_prev == Some(slot) {
                hov_out
            } else {
                0.0_f32
            }
        } else {
            0.0_f32
        };
        let hov_k = hov_amt.clamp(0.0, 1.0);

        if cur {
            ui.cv.pxbox(r, &BoxStyle::new(crate::theme::CLEAR, t.red));
            ui.cv.fill(R::new(r.x + 2, r.y + 1, r.w - 4, 2), t.ember);
        } else if smooth && hov_k > 0.02 {
            let bd = t.border.lerp(t.red, hov_k).fade(hov_k);
            ui.cv.pxbox(r, &BoxStyle::new(crate::theme::CLEAR, bd));
            let bar_w = (((r.w - 8) as f32) * hov_k).round() as i32;
            if bar_w > 2 {
                ui.cv.fill(R::new(r.x + (r.w - bar_w) / 2, r.y + 1, bar_w, 2), t.ember.fade(0.9 * hov_k));
            }
        } else if hov {
            ui.cv.pxbox(r, &BoxStyle::new(crate::theme::CLEAR, t.border));
        }
        if !anim_closing {
            ui.zone(r, Act::LRun(slot), Cur::Pointer);
        }

        let hov_lift = if smooth {
            (hov_amt * if jelly { 7.0_f32 } else { 5.0_f32 }).round() as i32
        } else {
            0
        };
        let grow_px = if smooth {
            let gmax = if jelly { 10.0_f32 } else { 8.0_f32 };
            ((hov_amt.max(0.0) * gmax / 2.0).round() as i32) * 2
        } else {
            0
        };
        let draw_sz = (icon_sz + grow_px).max(16);
        let iy = r.y + ((cell_h - icon_sz - 22) / 2).clamp(6, 12);
        let draw_iy = iy - hov_lift - (draw_sz - icon_sz) / 2;
        match &it.kind {
            Kind::App(_) | Kind::Win(_) => {
                let ix = r.x + (r.w - draw_sz) / 2;
                ui.app_icon(&it.icon, ix, draw_iy, draw_sz, 1.0);
            }
            Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Pin(_) | Kind::Clip(_) | Kind::Folder(_) | Kind::Web(_) | Kind::Yt(_) => {
                let scale = if draw_sz >= 44 { 4 } else if draw_sz >= 40 { 3 } else { 2 };
                let glyph_px = 7 * scale;
                let ix = r.x + (r.w - glyph_px) / 2;
                let ic_y = iy - hov_lift + (icon_sz - glyph_px) / 2;
                ui.cv.icon(if it.icon.is_empty() { "folder" } else { &it.icon }, ix, ic_y, scale, if cur || hov_k > 0.5 { t.ember } else { t.red });
            }
        }

        let raw = !matches!(it.kind, Kind::Sys(_));
        let name: &str = if raw { &it.name } else { crate::i18n::tr(&it.name) };
        let label_y = iy + icon_sz + 5;
        let label_w = (r.w - 8).max(20);
        let nc = if cur || hov_k > 0.45 { t.text_hi } else { t.text };
        let lw = ui.f.width(PX, name);
        if lw <= label_w {
            let lx = r.x + (r.w - lw) / 2;
            ui.cv.text_in(ui.f, PX, R::new(lx, label_y, lw + 2, 14), name, nc);
        } else {
            ui.cv.text_in(ui.f, PX, R::new(r.x + 4, label_y, label_w, 14), name, nc);
        }
    }
    ui.cv.pop_clip();

    ui.cv.opacity = frame_alpha;
    if pages > 1 {
        let dot_w = 18;
        let dot_gap = 8;
        let strip_w = pages as i32 * dot_w + (pages as i32 - 1) * dot_gap;
        let sx = drawer.x + (drawer.w - strip_w) / 2;
        let py = drawer.bottom() - 20;
        for p in 0..pages {
            let dr = R::new(sx + p as i32 * (dot_w + dot_gap), py, dot_w, 14);
            let active = p == page;
            let hov = !anim_closing && ui.hover(dr);
            let bar_r = if active {
                R::new(dr.x, dr.y + 4, dot_w, 4)
            } else {
                R::new(dr.x + 4, dr.y + 4, dot_w - 8, 4)
            };
            let col = if active {
                t.red
            } else if hov {
                t.text
            } else {
                t.border
            };
            ui.cv.fill(bar_r, col);
            if !anim_closing {
                ui.zone(dr, Act::LPage(p), Cur::Pointer);
            }
        }
    }
    ui.cv.opacity = 1.0;
}


// ── Quick Launcher (Smooth SDF anti-aliased slanted monochrome + 6 scrollable pills) ──
const QUICK_PILL_COUNT: usize = 6;
const QUICK_PILL_LABELS: [&str; QUICK_PILL_COUNT] = [
    "APPS",
    "RECENT",
    "GAMES",
    "MEDIA",
    "SYS",
    "UTIL",
];
const QUICK_PILL_W: i32 = 102;
const QUICK_PILL_H: i32 = 28;
const QUICK_PILL_GAP: i32 = 10;
const QUICK_PILL_STEP: i32 = QUICK_PILL_W + QUICK_PILL_GAP;

#[derive(Clone, Copy)]
struct QuickAnimState {
    sel_y: f32,
    sel_vel: f32,
    pill_pos: f32,
    pill_vel: f32,
    pill_scroll: f32,
    pill_scroll_target: f32,
    pill_scroll_vel: f32,
    pill_max_scroll: f32,
    pill_clip_r: R,
    list_r: R,
    sb_pos: f32,
    sb_vel: f32,
    sb_top: f32,
    sb_h: f32,
    sb_vis: usize,
    prev_open: f32,
    prev_vel: f32,
    pills_vis: f32,
    pills_vis_vel: f32,
    open_at: Option<Instant>,
    tab_at: Option<Instant>,
    last_at: Option<Instant>,
    init: bool,
}

impl QuickAnimState {
    const fn initial() -> Self {
        Self {
            sel_y: 0.0,
            sel_vel: 0.0,
            pill_pos: 0.0,
            pill_vel: 0.0,
            pill_scroll: 0.0,
            pill_scroll_target: 0.0,
            pill_scroll_vel: 0.0,
            pill_max_scroll: 0.0,
            pill_clip_r: R::new(0, 0, 0, 0),
            list_r: R::new(0, 0, 0, 0),
            sb_pos: 0.0,
            sb_vel: 0.0,
            sb_top: 0.0,
            sb_h: 0.0,
            sb_vis: 6,
            prev_open: 0.0,
            prev_vel: 0.0,
            pills_vis: 1.0,
            pills_vis_vel: 0.0,
            open_at: None,
            tab_at: None,
            last_at: None,
            init: false,
        }
    }
}

thread_local! {
    static QUICK_ANIM: std::cell::Cell<QuickAnimState> =
        const { std::cell::Cell::new(QuickAnimState::initial()) };
    static QUICK_MODAL_ANIM: std::cell::Cell<(f32, bool)> =
        const { std::cell::Cell::new((1.0, false)) };
    static WAS_QUICK_MODAL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    static QUICK_LOOP_EPOCH: Instant = Instant::now();
}

pub fn is_quick(st: &State) -> bool {
    st.launcher.quick && !st.launcher.clip
}

pub fn set_quick_anim(t: f32, closing: bool) {
    QUICK_MODAL_ANIM.with(|c| c.set((t.clamp(0.0, 1.0), closing)));
}

pub fn set_was_quick(on: bool) {
    WAS_QUICK_MODAL.with(|c| c.set(on));
}

pub fn was_quick() -> bool {
    WAS_QUICK_MODAL.with(|c| c.get())
}

fn quick_pill_center_scroll(fi: usize, vp_w: i32, max_scroll: f32) -> f32 {
    if max_scroll <= 0.0 || vp_w <= 0 {
        return 0.0;
    }
    let cx = fi as f32 * QUICK_PILL_STEP as f32 + QUICK_PILL_W as f32 * 0.5;
    (cx - vp_w as f32 * 0.5).clamp(0.0, max_scroll)
}

fn reset_quick_anim() {
    QUICK_ANIM.with(|cell| {
        let mut qs = QuickAnimState::initial();
        let now = Instant::now();
        qs.open_at = Some(now);
        qs.tab_at = Some(now);
        cell.set(qs);
    });
}

fn on_quick_tab_changed(idx: usize, impulse: f32) {
    let clamped = idx.min(QUICK_PILL_COUNT - 1);
    QUICK_ANIM.with(|cell| {
        let mut qs = cell.get();
        qs.pill_scroll_target = quick_pill_center_scroll(clamped, qs.pill_clip_r.w, qs.pill_max_scroll);
        qs.pill_vel += impulse * 4.5;
        qs.pill_scroll_vel += impulse * 180.0;
        qs.sb_pos = 0.0;
        qs.sb_vel = 0.0;
        qs.tab_at = Some(Instant::now());
        qs.last_at = Some(Instant::now());
        cell.set(qs);
    });
}

pub fn select_quick_pill(st: &mut State, fidx: usize) {
    let next = fidx.min(QUICK_PILL_COUNT - 1);
    let dir = if next > st.launcher.quick_tab {
        1.0
    } else if next < st.launcher.quick_tab {
        -1.0
    } else {
        0.0
    };
    st.launcher.quick_tab = next;
    st.launcher.cur = 0;
    st.launcher.scroll = 0;
    st.launcher.refresh(&st.apps, &st.niri.wins);
    on_quick_tab_changed(next, dir);
}

/// Mouse-wheel scrolling inside Quick Launcher:
/// - Over the top pill strip: cycles & spring-scrolls the 6 drawer filter pills
/// - Over the app list: smoothly scrolls & glides selection through visible apps
pub fn quick_wheel_scroll(st: &mut State, mx: f32, my: f32, dir: i32) -> bool {
    if !is_quick(st) || dir == 0 {
        return false;
    }
    let (over_pills, over_list) = QUICK_ANIM.with(|cell| {
        let qs = cell.get();
        let p = qs.pill_clip_r.w > 0
            && mx >= (qs.pill_clip_r.x - 10) as f32
            && mx <= (qs.pill_clip_r.right() + 10) as f32
            && my >= (qs.pill_clip_r.y - 10) as f32
            && my <= (qs.pill_clip_r.bottom() + 14) as f32;
        let l = qs.list_r.w > 0
            && mx >= (qs.list_r.x - 10) as f32
            && mx <= (qs.list_r.right() + 10) as f32
            && my >= (qs.list_r.y - 8) as f32
            && my <= (qs.list_r.bottom() + 10) as f32;
        (p, l)
    });

    if over_pills {
        let step = if dir > 0 { 1_isize } else { -1_isize };
        let cur = st.launcher.quick_tab.min(QUICK_PILL_COUNT - 1);
        let next = (cur as isize + step).clamp(0, (QUICK_PILL_COUNT - 1) as isize) as usize;
        if next != cur {
            st.launcher.quick_tab = next;
            st.launcher.cur = 0;
            st.launcher.scroll = 0;
            st.launcher.refresh(&st.apps, &st.niri.wins);
            on_quick_tab_changed(next, step as f32);
        } else {
            // Subtle tactile spring bounce at the ends of the pill strip
            QUICK_ANIM.with(|cell| {
                let mut qs = cell.get();
                qs.pill_scroll_vel += step as f32 * 130.0;
                qs.last_at = Some(Instant::now());
                cell.set(qs);
            });
        }
        return true;
    }

    if over_list {
        let n = st.launcher.items.len();
        if n > 0 {
            if dir > 0 {
                st.launcher.cur = (st.launcher.cur + 1).min(n - 1);
            } else {
                st.launcher.cur = st.launcher.cur.saturating_sub(1);
            }
            st.launcher.keep_visible();
        }
        return true;
    }
    false
}

/// Jump directly to an app index when clicking the Quick Launcher slanted pill scrollbar track.
pub fn quick_scrollbar_jump(st: &mut State, idx: usize) {
    let n = st.launcher.items.len();
    if n == 0 {
        return;
    }
    let target = idx.min(n - 1);
    st.launcher.cur = target;
    let vis = QUICK_ANIM.with(|c| c.get().sb_vis).max(1);
    if n > vis {
        st.launcher.scroll = target.saturating_sub(vis / 2).min(n - vis);
    } else {
        st.launcher.scroll = 0;
    }
}

/// Continuously scrub `l.cur` and `l.scroll` while dragging the Quick Launcher slanted pill scrollbar.
pub fn quick_scrollbar_scrub(st: &mut State, my: f32) -> bool {
    if !is_quick(st) {
        return false;
    }
    let n = st.launcher.items.len();
    if n <= 1 {
        return false;
    }
    let (sb_top, sb_h, vis) = QUICK_ANIM.with(|c| {
        let qs = c.get();
        (qs.sb_top, qs.sb_h, qs.sb_vis.max(1))
    });
    if sb_h <= 4.0 {
        return false;
    }
    let frac = ((my - sb_top) / sb_h).clamp(0.0, 1.0);
    let idx = (frac * (n - 1) as f32).round() as usize;
    st.launcher.cur = idx.min(n - 1);
    if n > vis {
        st.launcher.scroll = st.launcher.cur.saturating_sub(vis / 2).min(n - vis);
    } else {
        st.launcher.scroll = 0;
    }
    QUICK_ANIM.with(|cell| {
        let mut qs = cell.get();
        qs.sb_pos = frac;
        qs.sb_vel = 0.0;
        qs.last_at = Some(Instant::now());
        cell.set(qs);
    });
    true
}

/// Smooth pure-monochrome loop (pure white -> bright silver -> cool slate -> bright silver).
/// Push coalesced 1px-accurate slanted blur slices strictly inside the outer border
/// so Niri's `ext-background-effect` fills right up to the frame without corner bleed.
fn push_ql_slant_blur(ui: &mut Ui, top_x: f32, y: i32, w: f32, h: i32, slope: f32) {
    let inset = 2.2_f32;
    let bw = (w - inset * 2.0).floor() as i32;
    if h <= 6 || bw <= 4 {
        return;
    }
    let y_start = 2_i32;
    let y_end = h - 2;
    let mut run_y = y_start;
    let mut run_lx = (top_x - (y_start as f32 + 0.5) * slope + inset).ceil() as i32;
    for dy in (y_start + 1)..y_end {
        let lx = (top_x - (dy as f32 + 0.5) * slope + inset).ceil() as i32;
        if lx != run_lx {
            ui.cv.blur.push(R::new(run_lx + ui.cv.ox, y + run_y + ui.cv.oy, bw, dy - run_y));
            run_y = dy;
            run_lx = lx;
        }
    }
    if y_end > run_y {
        ui.cv.blur.push(R::new(run_lx + ui.cv.ox, y + run_y + ui.cv.oy, bw, y_end - run_y));
    }
}

/// Resolve Quick Launcher's optional `skwd-wall` wallpaper accent color.
/// Returns `None` when disabled (pure monochrome) or `Some((accent, on_accent))` when enabled.
fn quick_skwd_accent(st: &State) -> Option<(crate::gfx::C, crate::gfx::C)> {
    if !st.set.quick_launcher_accent {
        return None;
    }
    let raw = crate::skwd::live_accent(st)
        .map(|rgb| crate::gfx::C(0xff000000 | rgb))
        .unwrap_or(st.t.red);
    let (r, g, b) = raw.rgbf();
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    // Lift very dark wallpaper accents slightly so borders, dots & pills stay legible on obsidian
    let acc = if luma < 0.32 {
        raw.lerp(crate::gfx::C::hex(0xffffff), ((0.38 - luma) * 1.15).clamp(0.16, 0.50))
    } else {
        raw
    };
    let (ar, ag, ab) = acc.rgbf();
    let aluma = 0.299 * ar + 0.587 * ag + 0.114 * ab;
    let on_acc = if aluma > 0.56 {
        crate::gfx::C::hex(0x090a0d)
    } else {
        crate::gfx::C::hex(0xffffff)
    };
    Some((acc, on_acc))
}

fn quick_mono_loop(phase: f32) -> crate::gfx::C {
    const STOPS: [u32; 4] = [
        0xffffff,
        0xc4c8d2,
        0x5a5e6b,
        0xc4c8d2,
    ];
    let p = phase.rem_euclid(1.0) * STOPS.len() as f32;
    let i0 = (p.floor() as usize) % STOPS.len();
    let i1 = (i0 + 1) % STOPS.len();
    let frac = p - p.floor();
    let k = frac * frac * (3.0 - 2.0 * frac);
    crate::gfx::C::hex(STOPS[i0]).lerp(crate::gfx::C::hex(STOPS[i1]), k)
}

fn quick_item_labels(it: &Item) -> (&'static str, &'static str) {
    match &it.kind {
        Kind::Web(_) => ("Browser", "WEB"),
        Kind::Yt(_) => ("Media", "YOUTUBE"),
        Kind::Sys(_) | Kind::Setting(_) | Kind::Cmd(_) => ("System", "SYS"),
        Kind::Calc(_) => ("Utility", "CALC"),
        Kind::File(_) | Kind::Folder(_) => ("Files", "FILE"),
        Kind::Clip(_) | Kind::Pin(_) => ("Clipboard", "CLIP"),
        Kind::App(_) | Kind::Win(_) => match app_cat_bucket(it) {
            1 => ("Browser", "UTIL"),
            2 => ("Media", "MEDIA"),
            3 => ("System", "SYS"),
            4 => ("Games", "GAMES"),
            _ => ("App", "APP"),
        },
    }
}

#[inline]
fn ql_smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn ql_gamma_cov(cov: f32) -> f32 {
    if cov <= 0.005 {
        0.0
    } else if cov >= 0.995 {
        1.0
    } else {
        cov.powf(0.58)
    }
}

/// Fast analytical Gaussian CDF (`sigma = 0.55px`) for zipper-free linear-light edge filtering.
#[inline]
fn ql_gauss_cdf(x: f32) -> f32 {
    // 1.20279 / (0.55 * sqrt(2)) = 1.54636
    0.5 + 0.5 * (x * 1.54636_f32).tanh()
}

#[inline]
fn ql_to_lin(c: crate::gfx::C) -> (f32, f32, f32, f32) {
    let (r, g, b) = c.rgbf();
    (r.powf(2.2), g.powf(2.2), b.powf(2.2), c.a() as f32 / 255.0)
}

#[inline]
fn ql_from_lin(lr: f32, lg: f32, lb: f32, a: f32) -> crate::gfx::C {
    const INV_GAMMA: f32 = 1.0 / 2.2;
    crate::gfx::C::from_f(
        lr.clamp(0.0, 1.0).powf(INV_GAMMA),
        lg.clamp(0.0, 1.0).powf(INV_GAMMA),
        lb.clamp(0.0, 1.0).powf(INV_GAMMA),
    )
    .alpha(a)
}

/// Exact perpendicular Euclidean Signed Distance to a parallelogram leaning left by `slope`.
/// Negative = inside, 0 = on boundary, positive = outside (in true perpendicular pixels).
#[inline]
fn ql_para_sd(px: f32, py: f32, top_x: f32, y0: f32, y1: f32, w: f32, slope: f32, inv_len: f32) -> f32 {
    let d_top = y0 - py;
    let d_bot = py - y1;
    let lx = top_x - (py - y0) * slope;
    let d_left = (lx - px) / inv_len;
    let d_right = (px - (lx + w)) / inv_len;
    d_top.max(d_bot).max(d_left).max(d_right)
}

/// Linear-light Gaussian-filtered Exact-SDF slanted box (eliminates diagonal zippering/roping).
#[allow(clippy::too_many_arguments)]
fn draw_ql_sdf_box(
    ui: &mut Ui,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    border_w: f32,
    fill_c: crate::gfx::C,
    border_c: crate::gfx::C,
) {
    if h <= 2 || w <= 2.0 {
        return;
    }
    let y0 = y as f32;
    let y1 = (y + h) as f32;
    let inv_len = (1.0 + slope * slope).sqrt();
    let pad_px = 1.9_f32;
    let band = (border_w + pad_px + 1.5) * inv_len;

    let (fr_l, fg_l, fb_l, fa) = ql_to_lin(fill_c);
    let (br_l, bg_l, bb_l, ba) = ql_to_lin(border_c);
    let has_border = border_w > 0.05 && ba > 0.005;

    let sample = |sd: f32| -> Option<crate::gfx::C> {
        let d_in = -sd;
        let c0 = ql_gauss_cdf(d_in);
        if c0 <= 0.012 {
            return None;
        }
        let (w_b, w_f) = if has_border {
            let c1 = ql_gauss_cdf(d_in - border_w);
            ((c0 - c1).max(0.0), c1.max(0.0))
        } else {
            (0.0, c0)
        };
        let a_sum = w_b * ba + w_f * fa;
        if a_sum <= 0.012 {
            return None;
        }
        let lr = (w_b * ba * br_l + w_f * fa * fr_l) / a_sum;
        let lg = (w_b * ba * bg_l + w_f * fa * fg_l) / a_sum;
        let lb = (w_b * ba * bb_l + w_f * fa * fb_l) / a_sum;
        let eff_a = if c0 < 0.992 {
            (a_sum / c0.max(1e-4)) * c0.powf(0.68)
        } else {
            a_sum
        };
        Some(ql_from_lin(lr, lg, lb, eff_a))
    };

    let iy_start = y - 2;
    let iy_end = y + h + 2;
    let cap_h = (border_w + 3.0).ceil() as i32;

    for py_i in iy_start..iy_end {
        let py = py_i as f32 + 0.5;
        let lx = top_x - (py - y0) * slope;
        let rx = lx + w;
        let x0 = (lx - pad_px * inv_len - 1.0).floor() as i32;
        let x1 = (rx + pad_px * inv_len + 1.0).ceil() as i32;
        if x1 <= x0 {
            continue;
        }
        let in_cap = py_i < y + cap_h || py_i >= y + h - cap_h;
        if in_cap {
            for px_i in x0..x1 {
                let sd = ql_para_sd(px_i as f32 + 0.5, py, top_x, y0, y1, w, slope, inv_len);
                if let Some(c) = sample(sd) {
                    ui.cv.fill(R::new(px_i, py_i, 1, 1), c);
                }
            }
        } else {
            let fl = ((lx + band).ceil() as i32).clamp(x0, x1);
            let fr = ((rx - band).floor() as i32).clamp(fl, x1);
            for px_i in x0..fl {
                let sd = ql_para_sd(px_i as f32 + 0.5, py, top_x, y0, y1, w, slope, inv_len);
                if let Some(c) = sample(sd) {
                    ui.cv.fill(R::new(px_i, py_i, 1, 1), c);
                }
            }
            if fr > fl && fill_c.a() > 0 {
                ui.cv.fill(R::new(fl, py_i, fr - fl, 1), fill_c);
            }
            for px_i in fr..x1 {
                let sd = ql_para_sd(px_i as f32 + 0.5, py, top_x, y0, y1, w, slope, inv_len);
                if let Some(c) = sample(sd) {
                    ui.cv.fill(R::new(px_i, py_i, 1, 1), c);
                }
            }
        }
    }
}

/// Draw a smooth traveling monochrome/accent light glint along a horizontal border segment.
fn draw_ql_glint_line(ui: &mut Ui, x_start: f32, y: i32, w: f32, h: i32, phase: f32, col: crate::gfx::C) {
    if w <= 16.0 || col.a() == 0 {
        return;
    }
    let glint_w = (w * 0.26).clamp(56.0, 150.0);
    let center = x_start + phase.rem_euclid(1.0) * w;
    let steps = 24_i32;
    let step_w = (glint_w / steps as f32).max(2.0);
    for s in 0..steps {
        let u = (s as f32 + 0.5) / steps as f32;
        let sx = center - glint_w * 0.5 + u * glint_w;
        if sx < x_start || sx + step_w > x_start + w {
            continue;
        }
        let bell = (std::f32::consts::PI * u).sin().powi(2);
        if bell > 0.04 {
            ui.cv.fill(R::new(sx.round() as i32, y, step_w.ceil() as i32, h), col.fade(bell));
        }
    }
}

/// Linear-light Gaussian-filtered Exact-SDF single-border slanted card:
/// soft shadow + single crisp outer border (`2.15px`) + obsidian/glass fill (no inner border line).
#[allow(clippy::too_many_arguments)]
fn draw_ql_sdf_card(
    ui: &mut Ui,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    fill_c: crate::gfx::C,
    outer_c: crate::gfx::C,
    glint_phase: f32,
    glint_c: crate::gfx::C,
) {
    if h <= 4 || w <= 8.0 {
        return;
    }
    // 1. Soft slanted drop shadow
    let sh_c = crate::gfx::C::hex(0x000000).alpha(0.38);
    draw_ql_sdf_box(ui, top_x + 4.0, y + 5, w, h, slope, 0.0, sh_c, sh_c);

    // 2. Single-pass Linear-Light Gaussian CDF card (outer border + interior fill only)
    draw_ql_sdf_box(ui, top_x, y, w, h, slope, 2.15, fill_c, outer_c);

    // 3. Traveling light glint along top & bottom horizontal border edges
    draw_ql_glint_line(ui, top_x + 4.0, y, w - 8.0, 2, glint_phase, glint_c);
    let bot_lx = top_x - h as f32 * slope;
    draw_ql_glint_line(ui, bot_lx + 4.0, y + h - 2, w - 8.0, 2, 1.0 - glint_phase, glint_c);
}

struct QlSmoothLuts {
    gauss: [f32; 256],
    lin: [f32; 256],
    srgb: [f32; 512],
    cov_gamma: [f32; 256],
}

fn ql_smooth_luts() -> &'static QlSmoothLuts {
    static LUTS: std::sync::OnceLock<QlSmoothLuts> = std::sync::OnceLock::new();
    LUTS.get_or_init(|| {
        let mut gauss = [0.0_f32; 256];
        for (i, slot) in gauss.iter_mut().enumerate() {
            let d = -3.0 + 6.0 * (i as f32 / 255.0);
            // Smooth Gaussian CDF (sigma = 0.62px -> k = 1.372) minimizes 0.18-slope roping
            *slot = 0.5 + 0.5 * (d * 1.372_f32).tanh();
        }
        let mut lin = [0.0_f32; 256];
        for (i, slot) in lin.iter_mut().enumerate() {
            let u = i as f32 / 255.0;
            *slot = if u <= 0.04045 {
                u / 12.92
            } else {
                ((u + 0.055) / 1.055).powf(2.4)
            };
        }
        let mut srgb = [0.0_f32; 512];
        for (i, slot) in srgb.iter_mut().enumerate() {
            let v = i as f32 / 511.0;
            *slot = if v <= 0.0031308 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
        }
        let mut cov_gamma = [0.0_f32; 256];
        for (i, slot) in cov_gamma.iter_mut().enumerate() {
            *slot = (i as f32 / 255.0).powf(0.66);
        }
        QlSmoothLuts { gauss, lin, srgb, cov_gamma }
    })
}

#[inline]
fn ql_lut_gauss(luts: &QlSmoothLuts, d: f32) -> f32 {
    if d <= -3.0 {
        return 0.0;
    }
    if d >= 3.0 {
        return 1.0;
    }
    let f = (d + 3.0) * (255.0 / 6.0);
    let i = (f as usize).min(254);
    let frac = f - i as f32;
    luts.gauss[i] + (luts.gauss[i + 1] - luts.gauss[i]) * frac
}

#[inline]
fn ql_lut_srgb(luts: &QlSmoothLuts, v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    // Exact IEC linear segment avoids quantizing dark fills (#0a0b0e) down to #000000
    if v <= 0.0031308 {
        return 12.92 * v;
    }
    let f = v * 511.0;
    let i = (f as usize).min(510);
    let frac = f - i as f32;
    luts.srgb[i] + (luts.srgb[i + 1] - luts.srgb[i]) * frac
}

#[inline]
fn ql_lut_cov_gamma(luts: &QlSmoothLuts, c: f32) -> f32 {
    if c <= 0.0 {
        return 0.0;
    }
    if c >= 1.0 {
        return 1.0;
    }
    luts.cov_gamma[((c * 255.0 + 0.5) as usize).min(255)]
}

#[inline]
fn ql_col_to_lin(luts: &QlSmoothLuts, c: crate::gfx::C) -> (f32, f32, f32, f32) {
    let r = ((c.0 >> 16) & 255) as usize;
    let g = ((c.0 >> 8) & 255) as usize;
    let b = (c.0 & 255) as usize;
    (luts.lin[r], luts.lin[g], luts.lin[b], c.a() as f32 / 255.0)
}

#[inline]
fn ql_blend_over_lin(
    luts: &QlSmoothLuts,
    dst: u32,
    sr_l: f32,
    sg_l: f32,
    sb_l: f32,
    sa: f32,
) -> u32 {
    if sa <= 0.004 {
        return dst;
    }
    if sa >= 0.996 {
        return crate::gfx::C::from_f(
            ql_lut_srgb(luts, sr_l),
            ql_lut_srgb(luts, sg_l),
            ql_lut_srgb(luts, sb_l),
        )
        .premul();
    }
    let da_u = dst >> 24;
    if da_u == 0 {
        return crate::gfx::C::from_f(
            ql_lut_srgb(luts, sr_l),
            ql_lut_srgb(luts, sg_l),
            ql_lut_srgb(luts, sb_l),
        )
        .alpha(sa)
        .premul();
    }
    let (dr_u, dg_u, db_u) = if da_u == 255 {
        (((dst >> 16) & 255) as usize, ((dst >> 8) & 255) as usize, (dst & 255) as usize)
    } else {
        (
            ((((dst >> 16) & 255) * 255) / da_u).min(255) as usize,
            ((((dst >> 8) & 255) * 255) / da_u).min(255) as usize,
            (((dst & 255) * 255) / da_u).min(255) as usize,
        )
    };
    let da = da_u as f32 / 255.0;
    let inv = 1.0 - sa;
    let out_a = sa + da * inv;
    if out_a <= 0.004 {
        return 0;
    }
    let k_dst = da * inv;
    let inv_out = 1.0 / out_a;
    let or_l = (sr_l * sa + luts.lin[dr_u] * k_dst) * inv_out;
    let og_l = (sg_l * sa + luts.lin[dg_u] * k_dst) * inv_out;
    let ob_l = (sb_l * sa + luts.lin[db_u] * k_dst) * inv_out;
    crate::gfx::C::from_f(
        ql_lut_srgb(luts, or_l),
        ql_lut_srgb(luts, og_l),
        ql_lut_srgb(luts, ob_l),
    )
    .alpha(out_a)
    .premul()
}

/// Push rounded-corner slanted blur slices tucked strictly underneath the opaque 2.05px border
/// (inset = 0.65px + exact slanted corner arc centers) so Niri's integer blur edge is 100% hidden.
#[allow(clippy::too_many_arguments)]
fn push_ql_rpara_blur(ui: &mut Ui, top_x: f32, y: i32, w: f32, h: i32, slope: f32, rad: f32) {
    if h <= 4 || w <= 8.0 {
        return;
    }
    let inv_len = (1.0 + slope * slope).sqrt();
    let hf = h as f32;
    let r = rad.clamp(0.0, (hf * 0.48).min(w / (2.0 * inv_len) * 0.94));
    let tl_x = top_x - r * slope + r * inv_len;
    let tr_x = top_x - r * slope + w - r * inv_len;
    let bl_x = top_x - (hf - r) * slope + r * inv_len;
    let br_x = top_x - (hf - r) * slope + w - r * inv_len;

    let y_start = 1_i32;
    let y_end = h - 1;
    let mut run_y = y_start;
    let mut run_lx = 0_i32;
    let mut run_bw = 0_i32;
    let mut active = false;

    for dy in y_start..y_end {
        let py = dy as f32 + 0.5;
        let (lx_f, rx_f) = if py < r {
            let cy = r - py;
            let dx = (r * r - cy * cy).max(0.0).sqrt();
            (tl_x - dx, tr_x + dx)
        } else if py > hf - r {
            let cy = py - (hf - r);
            let dx = (r * r - cy * cy).max(0.0).sqrt();
            (bl_x - dx, br_x + dx)
        } else {
            let lx0 = top_x - py * slope;
            (lx0, lx0 + w)
        };
        let lx = (lx_f + 0.65).round() as i32;
        let rx = (rx_f - 0.65).round() as i32;
        let bw = (rx - lx).max(0);
        if bw <= 2 {
            if active {
                ui.cv.blur.push(R::new(run_lx + ui.cv.ox, y + run_y + ui.cv.oy, run_bw, dy - run_y));
                active = false;
            }
            continue;
        }
        if !active {
            run_y = dy;
            run_lx = lx;
            run_bw = bw;
            active = true;
        } else if lx != run_lx || bw != run_bw {
            ui.cv.blur.push(R::new(run_lx + ui.cv.ox, y + run_y + ui.cv.oy, run_bw, dy - run_y));
            run_y = dy;
            run_lx = lx;
            run_bw = bw;
        }
    }
    if active && y_end > run_y {
        ui.cv.blur.push(R::new(run_lx + ui.cv.ox, y + run_y + ui.cv.oy, run_bw, y_end - run_y));
    }
}

#[inline]
fn ql_dist_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let ab2 = abx * abx + aby * aby;
    if ab2 <= 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / ab2).clamp(0.0, 1.0);
    (px - (ax + abx * t)).hypot(py - (ay + aby * t))
}

/// Exact true-Euclidean rounded parallelogram SDF (|grad sd| == 1.00000 everywhere,
/// exact circular arcs tangent to all 4 edges with zero acute/obtuse corner distortion).
#[inline]
#[allow(clippy::too_many_arguments)]
fn ql_rpara_sd_exact(
    px: f32,
    py: f32,
    top_x: f32,
    y0: f32,
    y1: f32,
    w: f32,
    slope: f32,
    inv_len: f32,
    r: f32,
    tl_x: f32,
    tr_x: f32,
    bl_x: f32,
    br_x: f32,
) -> f32 {
    let yt = y0 + r;
    let yb = y1 - r;
    let d_top = yt - py;
    let d_bot = py - yb;
    let lx = top_x - (py - y0) * slope;
    let d_left = (lx - px) / inv_len + r;
    let d_right = (px - (lx + w)) / inv_len + r;
    let d_max = d_top.max(d_bot).max(d_left).max(d_right);
    if d_max <= 0.0 {
        return d_max - r;
    }
    let mut best = f32::INFINITY;
    if d_top > 0.0 {
        let cx = px.clamp(tl_x, tr_x);
        best = best.min((px - cx).hypot(py - yt));
    }
    if d_bot > 0.0 {
        let cx = px.clamp(bl_x, br_x);
        best = best.min((px - cx).hypot(py - yb));
    }
    if d_left > 0.0 {
        best = best.min(ql_dist_seg(px, py, tl_x, yt, bl_x, yb));
    }
    if d_right > 0.0 {
        best = best.min(ql_dist_seg(px, py, tr_x, yt, br_x, yb));
    }
    best - r
}

/// Exact-SDF LUT Linear-Light Gaussian CDF rounded slanted box:
/// - True Euclidean corners (no bulge/pinch), true linear-light blending over existing pixels,
///   and 0 powf()/tanh() calls per pixel for smooth 60-144 FPS rendering.
#[allow(clippy::too_many_arguments)]
fn draw_ql_rpara_box(
    ui: &mut Ui,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    rad: f32,
    border_w: f32,
    fill_c: crate::gfx::C,
    border_c: crate::gfx::C,
) {
    if h <= 2 || w <= 2.0 {
        return;
    }
    let clip = ui.cv.clip_rect();
    if clip.empty() {
        return;
    }
    let op = ui.cv.opacity.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let luts = ql_smooth_luts();
    let y0 = y as f32;
    let hf = h as f32;
    let y1 = y0 + hf;
    let inv_len = (1.0 + slope * slope).sqrt();
    let r = rad.clamp(0.0, (hf * 0.48).min(w / (2.0 * inv_len) * 0.94));
    let tl_x = top_x - r * slope + r * inv_len;
    let tr_x = top_x - r * slope + w - r * inv_len;
    let bl_x = top_x - (hf - r) * slope + r * inv_len;
    let br_x = top_x - (hf - r) * slope + w - r * inv_len;

    let pad_px = 2.2_f32;
    let side_band = (border_w + pad_px + 1.5) * inv_len;
    let corner_band = (r + border_w + pad_px + 2.5) * inv_len;

    let (fr_l, fg_l, fb_l, fa) = ql_col_to_lin(luts, fill_c);
    let (br_l, bg_l, bb_l, ba) = ql_col_to_lin(luts, border_c);
    let has_border = border_w > 0.05 && ba > 0.005;
    let fill_premul = if fa > 0.005 {
        fill_c.fade(op).premul()
    } else {
        0
    };

    let blend_sd = |dst: u32, sd: f32| -> u32 {
        let d_in = -sd;
        let c0 = ql_lut_gauss(luts, d_in);
        if c0 <= 0.010 {
            return dst;
        }
        if !has_border {
            if c0 >= 0.994 {
                return if fill_premul != 0 { crate::gfx::over(dst, fill_premul) } else { dst };
            }
            if dst >> 24 == 0 {
                let eff_a = fa * ql_lut_cov_gamma(luts, c0) * op;
                return crate::gfx::C::from_f(
                    ql_lut_srgb(luts, fr_l),
                    ql_lut_srgb(luts, fg_l),
                    ql_lut_srgb(luts, fb_l),
                )
                .alpha(eff_a)
                .premul();
            }
            return ql_blend_over_lin(luts, dst, fr_l, fg_l, fb_l, fa * c0 * op);
        }

        let c1 = ql_lut_gauss(luts, d_in - border_w);
        if c1 >= 0.994 {
            return if fill_premul != 0 { crate::gfx::over(dst, fill_premul) } else { dst };
        }
        let w_b = (c0 - c1).max(0.0) * ba;
        let w_f = c1.max(0.0) * fa;
        let a_sum = w_b + w_f;
        if a_sum <= 0.010 {
            return dst;
        }
        let inv_a = 1.0 / a_sum;
        let lr = (w_b * br_l + w_f * fr_l) * inv_a;
        let lg = (w_b * bg_l + w_f * fg_l) * inv_a;
        let lb = (w_b * bb_l + w_f * fb_l) * inv_a;

        if dst >> 24 == 0 {
            let eff_a = if c0 < 0.992 {
                (a_sum / c0.max(1e-4)) * ql_lut_cov_gamma(luts, c0)
            } else {
                a_sum
            } * op;
            if eff_a <= 0.008 {
                return dst;
            }
            return crate::gfx::C::from_f(
                ql_lut_srgb(luts, lr),
                ql_lut_srgb(luts, lg),
                ql_lut_srgb(luts, lb),
            )
            .alpha(eff_a)
            .premul();
        }
        ql_blend_over_lin(luts, dst, lr, lg, lb, a_sum * op)
    };

    let ox = ui.cv.ox;
    let oy = ui.cv.oy;
    let buf_w = ui.cv.w;
    let buf_h = ui.cv.h;
    let cx_min = (clip.x - ox).max(-ox);
    let cx_max = (clip.right() - ox).min(buf_w - ox);
    let iy_start = (y - 2).max(clip.y - oy).max(-oy);
    let iy_end = (y + h + 3).min(clip.bottom() - oy).min(buf_h - oy);
    let cap_y = (r + border_w + pad_px + 1.0).ceil() as i32;

    for py_i in iy_start..iy_end {
        let dst_y = py_i + oy;
        let row_off = (dst_y * buf_w) as usize;
        let py = py_i as f32 + 0.5;
        let lx = top_x - (py - y0) * slope;
        let rx = lx + w;
        let x0 = ((lx - pad_px * inv_len - 1.0).floor() as i32).max(cx_min);
        let x1 = ((rx + pad_px * inv_len + 1.0).ceil() as i32).min(cx_max);
        if x1 <= x0 {
            continue;
        }
        let in_cap = py_i < y + cap_y || py_i >= y + h - cap_y;
        let band = if in_cap { corner_band } else { side_band };
        let fl = ((lx + band).ceil() as i32).clamp(x0, x1);
        let fr = ((rx - band).floor() as i32).clamp(fl, x1);

        for px_i in x0..fl {
            let idx = row_off + (px_i + ox) as usize;
            let sd = ql_rpara_sd_exact(px_i as f32 + 0.5, py, top_x, y0, y1, w, slope, inv_len, r, tl_x, tr_x, bl_x, br_x);
            ui.cv.buf[idx] = blend_sd(ui.cv.buf[idx], sd);
        }
        if fr > fl {
            let a = (fl + ox) as usize;
            let b = (fr + ox) as usize;
            if in_cap {
                let d_vert = (y0 - py).max(py - y1);
                for p in &mut ui.cv.buf[row_off + a..row_off + b] {
                    *p = blend_sd(*p, d_vert);
                }
            } else if fill_premul != 0 {
                if fill_premul >> 24 == 255 {
                    ui.cv.buf[row_off + a..row_off + b].fill(fill_premul);
                } else {
                    for p in &mut ui.cv.buf[row_off + a..row_off + b] {
                        *p = crate::gfx::over(*p, fill_premul);
                    }
                }
            }
        }
        for px_i in fr..x1 {
            let idx = row_off + (px_i + ox) as usize;
            let sd = ql_rpara_sd_exact(px_i as f32 + 0.5, py, top_x, y0, y1, w, slope, inv_len, r, tl_x, tr_x, bl_x, br_x);
            ui.cv.buf[idx] = blend_sd(ui.cv.buf[idx], sd);
        }
    }
}

/// Fast single-pass rounded Slant Box chip (exact Euclidean corners + true linear-light AA).
#[allow(clippy::too_many_arguments)]
fn draw_ql_slant_chip(
    ui: &mut Ui,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    rad: f32,
    border_w: f32,
    fill_c: crate::gfx::C,
    border_c: crate::gfx::C,
) {
    draw_ql_rpara_box(ui, top_x, y, w, h, slope, rad, border_w, fill_c, border_c);
}

/// Fast single-pass rounded slanted container card (2.05px opaque border completely covers rounded blur edge).
#[allow(clippy::too_many_arguments)]
fn draw_ql_rpara_card(
    ui: &mut Ui,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    rad: f32,
    fill_c: crate::gfx::C,
    border_c: crate::gfx::C,
) {
    if h <= 4 || w <= 8.0 {
        return;
    }
    draw_ql_rpara_box(ui, top_x, y, w, h, slope, rad, 2.05, fill_c, border_c);
}

/// Smoothstep + gamma-aware anti-aliased solid circle (for the inner 3-dot rails).
fn draw_ql_dot(ui: &mut Ui, cx: f32, cy: f32, radius: f32, col: crate::gfx::C) {
    if radius <= 0.2 || col.a() == 0 {
        return;
    }
    let aa = 0.72_f32;
    let x0 = (cx - radius - aa - 1.0).floor() as i32;
    let x1 = (cx + radius + aa + 1.0).ceil() as i32;
    let y0 = (cy - radius - aa - 1.0).floor() as i32;
    let y1 = (cy + radius + aa + 1.0).ceil() as i32;
    for py in y0..=y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = ql_gamma_cov(ql_smoothstep(radius + aa, radius - aa, dist));
            if cov > 0.02 {
                ui.cv.fill(R::new(px, py, 1, 1), col.fade(cov));
            }
        }
    }
}


/// Draw an upright (un-sheared) app icon centered cleanly inside the slanted icon box
/// with a subtle `6px` rounded-square mask so full-bleed square icons look crisp & cohesive
/// alongside circular icons without diagonal skewing or wall clipping.
#[allow(clippy::too_many_arguments)]
fn draw_ql_fitted_icon(
    ui: &mut Ui,
    img: &Img,
    top_x: f32,
    y: i32,
    w: f32,
    h: i32,
    slope: f32,
    _border_inset: f32,
) {
    if img.w <= 0 || img.h <= 0 || w <= 4.0 || h <= 4 {
        return;
    }
    let clip = ui.cv.clip_rect();
    if clip.empty() {
        return;
    }
    let op = ui.cv.opacity.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let y0 = y as f32;
    let icon_sz = 28.0_f32;
    let half = icon_sz * 0.5;
    let corner_r = 6.0_f32;
    // Fixed parallelogram center (NOT per-scanline shifted) so icon artwork stays 100% upright
    let cx_box = top_x - (h as f32 * 0.5) * slope + w * 0.5;
    let cy_box = y0 + h as f32 * 0.5;

    let ox = ui.cv.ox;
    let oy = ui.cv.oy;
    let buf_w = ui.cv.w;
    let buf_h = ui.cv.h;
    let iw = img.w;
    let ih = img.h;

    let sample_px = |sx: i32, sy: i32| -> u32 {
        let cx = sx.clamp(0, iw - 1);
        let cy = sy.clamp(0, ih - 1);
        img.px[(cy * iw + cx) as usize]
    };
    let bilerp_premul = |u: f32, v: f32| -> u32 {
        let fx = (u * iw as f32 - 0.5).clamp(0.0, (iw - 1) as f32);
        let fy = (v * ih as f32 - 0.5).clamp(0.0, (ih - 1) as f32);
        let x0 = fx.floor() as i32;
        let y0i = fy.floor() as i32;
        let x1 = (x0 + 1).min(iw - 1);
        let y1i = (y0i + 1).min(ih - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0i as f32;
        let p00 = sample_px(x0, y0i);
        let p10 = sample_px(x1, y0i);
        let p01 = sample_px(x0, y1i);
        let p11 = sample_px(x1, y1i);
        let mix = |sh: u32| -> u32 {
            let c00 = ((p00 >> sh) & 255) as f32;
            let c10 = ((p10 >> sh) & 255) as f32;
            let c01 = ((p01 >> sh) & 255) as f32;
            let c11 = ((p11 >> sh) & 255) as f32;
            let top = c00 + (c10 - c00) * tx;
            let bot = c01 + (c11 - c01) * tx;
            (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u32
        };
        mix(24) << 24 | mix(16) << 16 | mix(8) << 8 | mix(0)
    };

    let py_start = ((cy_box - half - 1.5).floor() as i32).max(clip.y - oy);
    let py_end = ((cy_box + half + 1.5).ceil() as i32).min(clip.bottom() - oy);
    let px_start = ((cx_box - half - 1.5).floor() as i32).max(clip.x - ox);
    let px_end = ((cx_box + half + 1.5).ceil() as i32).min(clip.right() - ox);

    for py_i in py_start..py_end {
        let dst_y = py_i + oy;
        if dst_y < 0 || dst_y >= buf_h {
            continue;
        }
        let py = py_i as f32 + 0.5;
        let dy = py - cy_box;
        let aspect = (iw.max(1) as f32) / (ih.max(1) as f32);
        let (u_scale, v_scale) = if aspect > 1.0 { (1.0 / aspect, 1.0) } else { (1.0, aspect) };
        let v = (dy / icon_sz) * v_scale + 0.5;
        if dy.abs() > half + 1.0 {
            continue;
        }
        let row_off = (dst_y * buf_w) as usize;
        for px_i in px_start..px_end {
            let dst_x = px_i + ox;
            if dst_x < 0 || dst_x >= buf_w {
                continue;
            }
            let px = px_i as f32 + 0.5;
            let dx = px - cx_box;
            // Upright rounded-square SDF mask (`corner_r = 6px`)
            let qx = dx.abs() - (half - corner_r);
            let qy = dy.abs() - (half - corner_r);
            let sd_rr = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner_r;
            let mask = ql_gauss_cdf(-sd_rr);
            if mask <= 0.02 {
                continue;
            }
            let u = (dx / icon_sz) * u_scale + 0.5;
            let p = bilerp_premul(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
            if (p >> 24) == 0 {
                continue;
            }
            let eff_k = op * mask;
            let src_px = if eff_k >= 0.995 { p } else { crate::gfx::scale_premul(p, eff_k) };
            let idx = row_off + dst_x as usize;
            ui.cv.buf[idx] = crate::gfx::over(ui.cv.buf[idx], src_px);
        }
    }
}

/// Draw a smooth linear-light Gaussian-filtered slanted pill (capsule with true circular ends)
/// aligned with `slope` along the right inner wall of the Quick Launcher.
#[allow(clippy::too_many_arguments)]
fn draw_ql_slant_pill(
    ui: &mut Ui,
    top_cx: f32,
    y_top: f32,
    h: f32,
    radius: f32,
    slope: f32,
    col: crate::gfx::C,
) {
    if h <= 2.0 || radius <= 0.4 || col.a() == 0 {
        return;
    }
    let r = radius.min(h * 0.48);
    let ay = y_top + r;
    let by = (y_top + h - r).max(ay);
    let ax = top_cx - r * slope;
    let bx = top_cx - (by - y_top) * slope;
    let abx = bx - ax;
    let aby = by - ay;
    let ab2 = (abx * abx + aby * aby).max(1e-4);

    let pad = r + 2.2;
    let y0 = (y_top - 2.0).floor() as i32;
    let y1 = (y_top + h + 2.0).ceil() as i32;
    let (cr_l, cg_l, cb_l, ca) = ql_to_lin(col);

    for py_i in y0..=y1 {
        let py = py_i as f32 + 0.5;
        let cx_est = top_cx - (py - y_top) * slope;
        let x0 = (cx_est - pad).floor() as i32;
        let x1 = (cx_est + pad).ceil() as i32;
        for px_i in x0..=x1 {
            let px = px_i as f32 + 0.5;
            let t = (((px - ax) * abx + (py - ay) * aby) / ab2).clamp(0.0, 1.0);
            let dx = px - (ax + abx * t);
            let dy = py - (ay + aby * t);
            let sd = dx.hypot(dy) - r;
            let cov = ql_gauss_cdf(-sd);
            if cov <= 0.015 {
                continue;
            }
            let eff_a = ca * if cov < 0.992 { cov.powf(0.68) } else { 1.0 };
            if eff_a > 0.012 {
                ui.cv.fill(R::new(px_i, py_i, 1, 1), ql_from_lin(cr_l, cg_l, cb_l, eff_a));
            }
        }
    }
}

/// Draw an image fitted into an upright rounded rectangle (`r`, corner radius `corner_r`)
/// with smooth bilinear downscaling and Gaussian SDF edge masking.
fn draw_ql_rounded_img(ui: &mut Ui, img: &Img, r: R, corner_r: f32) {
    if img.w <= 0 || img.h <= 0 || r.w <= 2 || r.h <= 2 {
        return;
    }
    let clip = ui.cv.clip_rect();
    if clip.empty() {
        return;
    }
    let op = ui.cv.opacity.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let cx = r.x as f32 + r.w as f32 * 0.5;
    let cy = r.y as f32 + r.h as f32 * 0.5;
    let hw = r.w as f32 * 0.5;
    let hh = r.h as f32 * 0.5;
    let cr = corner_r.min(hw).min(hh);
    let ox = ui.cv.ox;
    let oy = ui.cv.oy;
    let buf_w = ui.cv.w;
    let buf_h = ui.cv.h;
    let iw = img.w;
    let ih = img.h;

    let sample_px = |sx: i32, sy: i32| -> u32 {
        let cx_i = sx.clamp(0, iw - 1);
        let cy_i = sy.clamp(0, ih - 1);
        img.px[(cy_i * iw + cx_i) as usize]
    };
    let bilerp_premul = |u: f32, v: f32| -> u32 {
        let fx = (u * iw as f32 - 0.5).clamp(0.0, (iw - 1) as f32);
        let fy = (v * ih as f32 - 0.5).clamp(0.0, (ih - 1) as f32);
        let x0 = fx.floor() as i32;
        let y0i = fy.floor() as i32;
        let x1 = (x0 + 1).min(iw - 1);
        let y1i = (y0i + 1).min(ih - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0i as f32;
        let p00 = sample_px(x0, y0i);
        let p10 = sample_px(x1, y0i);
        let p01 = sample_px(x0, y1i);
        let p11 = sample_px(x1, y1i);
        let mix = |sh: u32| -> u32 {
            let c00 = ((p00 >> sh) & 255) as f32;
            let c10 = ((p10 >> sh) & 255) as f32;
            let c01 = ((p01 >> sh) & 255) as f32;
            let c11 = ((p11 >> sh) & 255) as f32;
            let top = c00 + (c10 - c00) * tx;
            let bot = c01 + (c11 - c01) * tx;
            (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u32
        };
        mix(24) << 24 | mix(16) << 16 | mix(8) << 8 | mix(0)
    };

    let py_start = (r.y - 1).max(clip.y - oy);
    let py_end = (r.bottom() + 1).min(clip.bottom() - oy);
    let px_start = (r.x - 1).max(clip.x - ox);
    let px_end = (r.right() + 1).min(clip.right() - ox);

    for py_i in py_start..py_end {
        let dst_y = py_i + oy;
        if dst_y < 0 || dst_y >= buf_h {
            continue;
        }
        let py = py_i as f32 + 0.5;
        let dy = py - cy;
        let v = ((py - r.y as f32) / r.h as f32).clamp(0.0, 1.0);
        let row_off = (dst_y * buf_w) as usize;
        for px_i in px_start..px_end {
            let dst_x = px_i + ox;
            if dst_x < 0 || dst_x >= buf_w {
                continue;
            }
            let px = px_i as f32 + 0.5;
            let dx = px - cx;
            let qx = dx.abs() - (hw - cr);
            let qy = dy.abs() - (hh - cr);
            let sd_rr = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - cr;
            let mask = ql_gauss_cdf(-sd_rr);
            if mask <= 0.02 {
                continue;
            }
            let u = ((px - r.x as f32) / r.w as f32).clamp(0.0, 1.0);
            let p = bilerp_premul(u, v);
            if (p >> 24) == 0 {
                continue;
            }
            let eff_k = op * mask;
            let src_px = if eff_k >= 0.995 { p } else { crate::gfx::scale_premul(p, eff_k) };
            let idx = row_off + dst_x as usize;
            ui.cv.buf[idx] = crate::gfx::over(ui.cv.buf[idx], src_px);
        }
    }
}

/// Right-hand small-medium slanted preview card beside the Quick Launcher bottom box
/// for aspect-correct album artwork (`yt`/`ytm`/`ms`), webpage/Wikipedia previews (`wb`/`wk`),
/// and clipboard images.
#[allow(clippy::too_many_arguments)]
fn draw_ql_preview_card(
    ui: &mut Ui,
    st: &State,
    prev_x: f32,
    prev_y: i32,
    prev_w: f32,
    prev_h: i32,
    slope: f32,
    active_kw: &str,
    bg_card: crate::gfx::C,
    bg_deep: crate::gfx::C,
    bg_tag: crate::gfx::C,
    frame_outer: crate::gfx::C,
    glint_phase: f32,
    glint_c: crate::gfx::C,
    acc_hi: crate::gfx::C,
    active_pill_bg: crate::gfx::C,
    active_pill_fg: crate::gfx::C,
    pure_white: crate::gfx::C,
    muted_txt: crate::gfx::C,
    border_dim: crate::gfx::C,
    ql_blur: bool,
    enter_t: f32,
    prev_open: f32,
) {
    let l = &st.launcher;
    let Some(it) = l.items.get(l.cur) else {
        return;
    };

    if ql_blur && enter_t >= 0.20 && prev_open >= 0.25 {
        if st.set.quick_launcher_style != "classic" {
            push_ql_rpara_blur(ui, prev_x, prev_y, prev_w, prev_h, slope, 12.0);
        } else {
            push_ql_slant_blur(ui, prev_x, prev_y, prev_w, prev_h, slope);
        }
    }
    if st.set.quick_launcher_style != "classic" {
        draw_ql_rpara_card(ui, prev_x, prev_y, prev_w, prev_h, slope, 12.0, bg_card, frame_outer);
    } else {
        draw_ql_sdf_card(
            ui,
            prev_x,
            prev_y,
            prev_w,
            prev_h,
            slope,
            bg_card,
            frame_outer,
            glint_phase,
            glint_c,
        );
    }

    // Only capture pointer clicks once the card has emerged clear of the bottom box
    if prev_open >= 0.75 {
        let mid_x = (prev_x - (prev_h as f32 * 0.5) * slope).round() as i32;
        ui.zone(R::new(mid_x, prev_y, prev_w.round() as i32, prev_h), Act::Block, Cur::Default);
    }

    // Helper: horizontal text bounds strictly inside the slanted card at vertical coordinate `y`
    let line_rect = |y: i32, h: i32| -> R {
        let lx = prev_x - (y - prev_y) as f32 * slope + 20.0;
        R::new(lx.round() as i32, y, (prev_w - 40.0).max(80.0).round() as i32, h)
    };
    let bottom_limit = prev_y + prev_h - 14;

    // Helper: compute centered upright aspect-preserving image frame inside the slanted card
    let fit_art_rect = |img: &Img, y_top: i32, max_w: f32, max_h: f32| -> R {
        let aspect = (img.w.max(1) as f32) / (img.h.max(1) as f32);
        let (dw, dh) = if aspect >= 1.0 {
            let w = max_w.min(max_h * aspect);
            (w, w / aspect)
        } else {
            let h = max_h.min(max_w / aspect);
            (h * aspect, h)
        };
        let iw = dw.round().max(48.0) as i32;
        let ih = dh.round().max(48.0) as i32;
        let lw_top = prev_x - (y_top - prev_y) as f32 * slope;
        let rw_bot = prev_x + prev_w - (y_top + ih - prev_y) as f32 * slope;
        let ix = ((lw_top + rw_bot - iw as f32) * 0.5).round() as i32;
        R::new(ix, y_top, iw, ih)
    };

    match &it.kind {
        Kind::Yt(id) => {
            let img_y = prev_y + 18;
            let tk = format!("yt:{id}");
            let art_r = if let Some(Some(img)) = l.thumbs.get(&tk) {
                let r = fit_art_rect(img, img_y, 218.0, 176.0);
                ui.cv.rounded_fill(r, 10, bg_deep);
                draw_ql_rounded_img(ui, img, r.inset(2), 8.0);
                ui.cv.rounded_outline(r, 10, 1, acc_hi.alpha(0.72));
                r
            } else {
                let iw = 212_i32;
                let ih = 124_i32;
                let lw_top = prev_x - (img_y - prev_y) as f32 * slope;
                let rw_bot = prev_x + prev_w - (img_y + ih - prev_y) as f32 * slope;
                let ix = ((lw_top + rw_bot - iw as f32) * 0.5).round() as i32;
                let r = R::new(ix, img_y, iw, ih);
                ui.cv.rounded_fill(r, 10, bg_deep);
                draw_yt_icon(ui, r.x + r.w / 2 - 11, r.cy() - 8);
                ui.cv.text_center(
                    ui.f,
                    PX,
                    R::new(r.x + 8, r.cy() + 14, r.w - 16, 14),
                    "Loading cover…",
                    muted_txt,
                );
                ui.cv.rounded_outline(r, 10, 1, acc_hi.alpha(0.62));
                r
            };

            let mut ty = art_r.bottom() + 14;
            let lr0 = line_rect(ty, 16);
            for line in ui.f.wrap(PX, &it.name, lr0.w, 3) {
                if ty + 16 > bottom_limit - 56 {
                    break;
                }
                ui.cv.text_in(ui.f, PX, line_rect(ty, 16), &line, pure_white);
                ty += 17;
            }
            if !it.sub.is_empty() && ty + 15 <= bottom_limit - 38 {
                ui.cv.text_in(ui.f, PX, line_rect(ty + 3, 15), &it.sub, acc_hi.alpha(0.90));
            }

            // Clickable audio preview pill button showing the live configured keybind
            let playing = preview_audio_mtx().lock().unwrap().playing_id.as_deref() == Some(id.as_str());
            let pkey = crate::keys::preview_key(&st.set);
            let lbl = if playing {
                if pkey.is_empty() { "■ Stop Preview".to_string() } else { format!("■ Stop ({pkey})") }
            } else if pkey.is_empty() {
                "▶ Audio Preview".to_string()
            } else {
                format!("▶ Preview ({pkey})")
            };
            let btn_h = 28_i32;
            let btn_y = prev_y + prev_h - btn_h - 14;
            let btn_r = line_rect(btn_y, btn_h);
            let hov = prev_open >= 0.75 && ui.hover(btn_r);
            let btn_rad = btn_h / 2;
            if playing {
                ui.cv.rounded_fill(btn_r, btn_rad, active_pill_bg);
                ui.cv.rounded_outline(btn_r, btn_rad, 1, frame_outer.alpha(0.95));
                ui.cv.text_center(ui.f, PX, btn_r, &lbl, active_pill_fg);
            } else {
                ui.cv.rounded_fill(btn_r, btn_rad, if hov { bg_tag } else { bg_deep });
                ui.cv.rounded_outline(
                    btn_r,
                    btn_rad,
                    1,
                    if hov { acc_hi.alpha(0.95) } else { border_dim.alpha(0.85) },
                );
                ui.cv.text_center(ui.f, PX, btn_r, &lbl, pure_white);
            }
            if prev_open >= 0.75 {
                ui.zone(btn_r, Act::LPrevPlay, Cur::Pointer);
            }
        }
        Kind::Web(url) => {
            let key = format!("{active_kw}|{}|{url}", it.name);
            let det = l.previews.get(&key);
            let pthumb_k = format!("prev:{key}");
            let mut ty = prev_y + 18;

            if let Some(Some(img)) = l.thumbs.get(&pthumb_k) {
                let art_r = fit_art_rect(img, ty, 212.0, 156.0);
                ui.cv.rounded_fill(art_r, 10, bg_deep);
                draw_ql_rounded_img(ui, img, art_r.inset(2), 8.0);
                ui.cv.rounded_outline(art_r, 10, 1, acc_hi.alpha(0.72));
                ty = art_r.bottom() + 12;
            } else {
                let hr = line_rect(ty, 36);
                let badge = R::new(hr.x, ty, 36, 36);
                ui.cv.rounded_fill(badge, 8, bg_deep);
                ui.cv.rounded_outline(badge, 8, 1, acc_hi.alpha(0.60));
                match it.icon.as_str() {
                    "ddg" => draw_ddg_icon(ui, badge.x + 8, badge.cy()),
                    "wk" => draw_wiki_icon(ui, badge.x + 8, badge.cy()),
                    _ => draw_yt_icon(ui, badge.x + 7, badge.cy()),
                }
                let h_txt = det.map(|d| d.title.as_str()).unwrap_or(&it.name);
                let tw = (hr.w - 44).max(60);
                let mut h_ty = ty + 2;
                for line in ui.f.wrap(PX, h_txt, tw, 2) {
                    ui.cv.text_in(ui.f, PX, R::new(badge.right() + 10, h_ty, tw, 16), &line, pure_white);
                    h_ty += 17;
                }
                ty += 46;
            }

            if let Some(d) = det {
                if pthumb_k_has_img(l, &pthumb_k) {
                    let lr0 = line_rect(ty, 16);
                    for line in ui.f.wrap(PX, &d.title, lr0.w, 2) {
                        if ty + 16 > bottom_limit {
                            break;
                        }
                        ui.cv.text_in(ui.f, PX, line_rect(ty, 16), &line, pure_white);
                        ty += 17;
                    }
                }
                if !d.subtitle.is_empty() && ty + 15 <= bottom_limit {
                    ui.cv.text_in(ui.f, PX, line_rect(ty + 1, 15), &d.subtitle, acc_hi.alpha(0.92));
                    ty += 20;
                }
                if !d.extract.is_empty() && ty + 15 <= bottom_limit {
                    let avail = (bottom_limit - ty).max(0);
                    let max_lines = (avail / 16).clamp(1, 9) as usize;
                    let lr0 = line_rect(ty, 15);
                    for line in ui.f.wrap(PX, &d.extract, lr0.w, max_lines) {
                        if ty + 15 > bottom_limit {
                            break;
                        }
                        ui.cv.text_in(ui.f, PX, line_rect(ty, 15), &line, pure_white.fade(0.84));
                        ty += 16;
                    }
                } else if ty + 15 <= bottom_limit {
                    ui.cv.text_in(ui.f, PX, line_rect(ty, 15), &it.sub, muted_txt);
                }
            } else if ty + 16 <= bottom_limit {
                ui.cv.text_in(ui.f, PX, line_rect(ty, 16), &it.sub, muted_txt);
                if ty + 38 <= bottom_limit {
                    ui.cv.text_in(ui.f, PX, line_rect(ty + 22, 16), "Loading preview…", acc_hi.alpha(0.75));
                }
            }
        }
        Kind::Clip(_) | Kind::Pin(_) => {
            if let Some(Some(img)) = thumb_key(l, &it.kind).and_then(|tk| l.thumbs.get(&tk)) {
                let art_r = fit_art_rect(img, prev_y + 22, 212.0, 212.0);
                ui.cv.rounded_fill(art_r, 10, bg_deep);
                draw_ql_rounded_img(ui, img, art_r.inset(2), 8.0);
                ui.cv.rounded_outline(art_r, 10, 1, acc_hi.alpha(0.72));
                let ty = art_r.bottom() + 14;
                if ty + 16 <= bottom_limit {
                    ui.cv.text_in(ui.f, PX, line_rect(ty, 16), &it.name, pure_white);
                }
            }
        }
        _ => {}
    }
}

fn draw_quick_launcher(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let l = &st.launcher;
    let elapsed = QUICK_LOOP_EPOCH.with(|e| e.elapsed().as_secs_f32());
    let anim_on = st.set.animations;
    // Continuous monochrome border/dot loop while Quick Launcher is open (0% CPU once closed)
    ui.anim = true;

    let (modal_t, modal_closing) = QUICK_MODAL_ANIM.with(|c| c.get());
    let parent_alpha = ui.cv.opacity;

    // ── Entrance / close + tab-cascade timing (ALWAYS runs by default when animations=true) ──
    let (open_sec, tab_sec) = QUICK_ANIM.with(|cell| {
        let mut qs = cell.get();
        let now = Instant::now();
        let stale = qs.last_at.map(|t| t.elapsed().as_millis() > 450).unwrap_or(true);
        if qs.open_at.is_none() || (stale && !modal_closing) {
            qs.open_at = Some(now);
            qs.tab_at = Some(now);
            qs.init = false;
            qs.last_at = Some(now);
            cell.set(qs);
        }
        (
            qs.open_at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(1.0),
            qs.tab_at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(1.0),
        )
    });
    let speed = st.set.anim_speed.clamp(0.25, 2.5);
    let enter_t = if !anim_on {
        1.0
    } else if modal_closing {
        (1.0 - modal_t).clamp(0.0, 1.0).powi(2)
    } else {
        let u = (open_sec / (0.30 * speed)).clamp(0.0, 1.0);
        // Smooth cubic ease-out with subtle crisp settle
        1.0 - (1.0 - u).powi(3)
    };

    // ── Pure Monochrome Color Loop (White <-> Silver <-> Slate) ─────────────
    let loop_phase = elapsed / 4.2;
    let mono_hi = quick_mono_loop(loop_phase);
    let mono_mid = quick_mono_loop(loop_phase + 0.35);

    let ql_blur = st.set.quick_blur_on();
    let bg_card = crate::gfx::C::hex(0x0a0b0e).alpha(if ql_blur { 0.62 } else { 0.96 });
    let bg_deep = crate::gfx::C::hex(0x040507).alpha(if ql_blur { 0.68 } else { 0.98 });
    let bg_row = crate::gfx::C::hex(0x111218).alpha(if ql_blur { 0.62 } else { 0.95 });
    let bg_tab = crate::gfx::C::hex(0x151720).alpha(if ql_blur { 0.64 } else { 0.96 });
    let bg_tag = crate::gfx::C::hex(0x1d1f29).alpha(if ql_blur { 0.72 } else { 0.96 });
    let ink_dark = crate::gfx::C::hex(0x090a0d);
    let pure_white = crate::gfx::C::hex(0xffffff);
    let muted_txt = crate::gfx::C::hex(0x8c909e);
    let muted_dark = crate::gfx::C::hex(0x4a4d5a);
    let border_dim = crate::gfx::C::hex(0x363945);

    let skwd_acc = quick_skwd_accent(st);
    let acc_col = skwd_acc.map(|(a, _)| a);
    let acc_hi = acc_col.unwrap_or(mono_hi);
    let active_pill_bg = acc_col.unwrap_or(pure_white);
    let active_pill_fg = skwd_acc.map(|(_, on)| on).unwrap_or(ink_dark);
    let active_dot_col = acc_col.unwrap_or(pure_white);

    // Keep outer/inner slanted border lines richly colored when skwd accent is ON
    // (gentle brightness breath in the accent hue instead of washing out to white)
    let breath = 0.5 + 0.5 * (elapsed * 1.5).sin();
    let frame_outer = match acc_col {
        Some(a) => a.lerp(ink_dark, 0.16 * (1.0 - breath)),
        None => pure_white.lerp(mono_hi, 0.28),
    };
    let glint_c = match acc_col {
        Some(a) => a.lerp(pure_white, 0.24).alpha(0.95),
        None => pure_white.alpha(0.90),
    };
    let border_dim = match acc_col {
        Some(a) => border_dim.lerp(a, 0.26),
        None => border_dim,
    };

    const SLANT: f32 = 0.18;
    let slant_box = st.set.quick_launcher_style != "classic";
    let slant_pills = slant_box || st.set.quick_launcher_classic_slant_pills;
    let chip_dark = crate::gfx::C::hex(0x111215).alpha(if ql_blur { 0.84 } else { 0.98 });
    let chip_hov = crate::gfx::C::hex(0x1b1d24).alpha(if ql_blur { 0.88 } else { 0.98 });
    const VIS_ROWS: usize = 6;
    const ROW_H: i32 = 44;
    const ROW_GAP: i32 = 8;
    const ROW_STEP: i32 = ROW_H + ROW_GAP;

    // Clicking transparent space closes Quick Launcher
    ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);

    let active_kw = split_keyword(&l.field.text).map(|(k, _)| k).unwrap_or("wb");
    let live_preview = !l.clip && (
        l.is_web_list()
        || l.items.get(l.cur).is_some_and(|it| matches!(it.kind, Kind::Yt(_) | Kind::Web(_)))
        || l.items.get(l.cur).and_then(|it| thumb_key(l, &it.kind)).is_some_and(|tk| matches!(l.thumbs.get(&tk), Some(Some(_))))
    );
    let hide_pills = !l.clip && is_prefixed_query(&l.field.text);
    let (prev_open, pills_vis) = QUICK_ANIM.with(|cell| {
        let mut qs = cell.get();
        let prev_tgt = if live_preview { 1.0_f32 } else { 0.0_f32 };
        let pills_tgt = if hide_pills { 0.0_f32 } else { 1.0_f32 };
        if !anim_on || !qs.init {
            qs.prev_open = prev_tgt;
            qs.prev_vel = 0.0;
            qs.pills_vis = pills_tgt;
            qs.pills_vis_vel = 0.0;
        } else {
            let dt = qs.last_at.map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045)).unwrap_or(0.016);
            // 1) Side preview card spring with gentle ~3% card-draw settle
            let delta = prev_tgt - qs.prev_open;
            if delta.abs() < 0.0015 && qs.prev_vel.abs() < 0.006 {
                qs.prev_open = prev_tgt;
                qs.prev_vel = 0.0;
            } else {
                let pk = 300.0 / (speed * speed);
                let pd = 21.0 / speed;
                let acc = pk * delta - pd * qs.prev_vel;
                qs.prev_vel += acc * dt;
                qs.prev_open = (qs.prev_open + qs.prev_vel * dt).clamp(0.0, 1.06);
            }
            // 2) Smooth critically-damped top-box pill hide/reveal spring (hides pills on keywords)
            let p_delta = pills_tgt - qs.pills_vis;
            if p_delta.abs() < 0.0015 && qs.pills_vis_vel.abs() < 0.006 {
                qs.pills_vis = pills_tgt;
                qs.pills_vis_vel = 0.0;
            } else {
                let hk = 320.0 / (speed * speed);
                let hd = 35.0 / speed;
                let hacc = hk * p_delta - hd * qs.pills_vis_vel;
                qs.pills_vis_vel += hacc * dt;
                qs.pills_vis = (qs.pills_vis + qs.pills_vis_vel * dt).clamp(0.0, 1.0);
            }
        }
        cell.set(qs);
        (qs.prev_open, qs.pills_vis)
    });

    // ── Symmetrical Slant Geometry (Wider Below Box: top=640px, bottom=688px) ──
    let box_w = (w as f32 - 192.0).clamp(540.0, 640.0);
    let bot_w = (box_w + 48.0).min((w as f32 - 144.0).max(box_w));
    let top_h_full = 112_i32;
    let top_h_compact = 66_i32;
    let top_h = (top_h_compact as f32 + (top_h_full - top_h_compact) as f32 * pills_vis).round() as i32;
    let top_ref_y = 16_i32;
    let bot_y_base = top_ref_y + top_h_full + 12;
    let top_y_base = bot_y_base - 12 - top_h;
    let bot_h = (h - bot_y_base - 28).clamp(220, 340);
    let total_h = (bot_y_base + bot_h - top_ref_y) as f32;

    let bot_tr_rel = bot_w * 0.5 - (bot_y_base - top_ref_y) as f32 * SLANT;
    let right_rel = (box_w * 0.5).max(bot_tr_rel);
    let left_rel = -(total_h * SLANT + bot_w * 0.5);
    let axis_top_x = w as f32 * 0.5 - (left_rel + right_rel) * 0.5;
    let prev_w = 276.0_f32;
    let prev_gap = 14.0_f32;
    // Slide top box down the exact continuous 0.18 slant rail when pills collapse (bottom box stays rock-steady!)
    let base_top_x = axis_top_x - (top_y_base - top_ref_y) as f32 * SLANT - box_w * 0.5;
    let base_bot_x = axis_top_x - (bot_y_base - top_ref_y) as f32 * SLANT - bot_w * 0.5;

    // Smooth counter-gliding slanted entrance / exit animation
    let top_slide = (1.0 - enter_t) * 32.0;
    let bot_slide = (1.0 - enter_t) * 36.0;
    let top_y = top_y_base - (top_slide * 0.35).round() as i32;
    let top_x = base_top_x + top_slide;
    let bot_y = bot_y_base + (bot_slide * 0.35).round() as i32;
    let bot_x = base_bot_x - bot_slide * 0.72;

    let base_alpha = (parent_alpha * (0.08 + 0.92 * enter_t)).clamp(0.0, 1.0);
    ui.cv.opacity = base_alpha;

    // ── 1. Above Slanted Box: Inner Dual 3-Dot Rails + Search + Scrollable 6 Pills ──
    if ql_blur && enter_t >= 0.20 {
        if slant_box {
            push_ql_rpara_blur(ui, top_x, top_y, box_w, top_h, SLANT, 12.0);
        } else {
            push_ql_slant_blur(ui, top_x, top_y, box_w, top_h, SLANT);
        }
    }
    if slant_box {
        draw_ql_rpara_card(ui, top_x, top_y, box_w, top_h, SLANT, 12.0, bg_card, frame_outer);
    } else {
        draw_ql_sdf_card(
            ui,
            top_x,
            top_y,
            box_w,
            top_h,
            SLANT,
            bg_card,
            frame_outer,
            (elapsed * 0.28).rem_euclid(1.0),
            glint_c,
        );
    }

    // Dual 3-dot rails INSIDE the left & right slanted walls of the above box
    // Smoothly adapts vertical spacing & dot size as the top box collapses/expands with pills_vis
    let dot_mid = top_y as f32 + top_h as f32 * 0.5;
    let dot_sp = 14.0 + 14.0 * pills_vis;
    let dot_ys = [dot_mid - dot_sp, dot_mid, dot_mid + dot_sp];
    let active_dot = ((elapsed / 0.45).floor() as usize) % 3;
    let dot_idle = crate::gfx::C::hex(0x3e4250).alpha(0.88);
    let dot_r = 3.2_f32 + 1.0_f32 * pills_vis;
    for (di, &cy_f) in dot_ys.iter().enumerate() {
        let dy_f = cy_f - top_y as f32;
        let lx_wall = top_x - dy_f * SLANT;
        let rx_wall = lx_wall + box_w;

        let dot_col = if di == active_dot { active_dot_col } else { dot_idle };
        let l_cx = lx_wall + 22.0;
        let r_cx = rx_wall - 22.0;

        draw_ql_dot(ui, l_cx, cy_f, dot_r, dot_col);
        draw_ql_dot(ui, r_cx, cy_f, dot_r, dot_col);
    }

    // Slanted Search Bar INSIDE the above box (single-pass smooth SDF!)
    let qtab = l.quick_tab.min(QUICK_PILL_COUNT - 1);
    let top_side_pad = 44.0_f32;
    let search_y = top_y + 14;
    let search_h = 38_i32;
    let search_w = box_w - top_side_pad * 2.0;
    let search_tx = top_x - (search_y - top_y) as f32 * SLANT + top_side_pad;

    if slant_box {
        draw_ql_rpara_box(ui, search_tx, search_y, search_w, search_h, SLANT, 8.0, 1.5, bg_deep, frame_outer.alpha(0.85));
    } else {
        draw_ql_sdf_box(
            ui,
            search_tx,
            search_y,
            search_w,
            search_h,
            SLANT,
            1.75,
            bg_deep,
            frame_outer.alpha(0.92),
        );
    }

    let placeholder = "Search";

    let s_mid_x = (search_tx - (search_h as f32 * 0.5) * SLANT).round() as i32;
    let s_tx = s_mid_x + 16;
    let s_ty = search_y + (search_h - 14) / 2;
    let s_right = s_mid_x + search_w.round() as i32 - 14;

    let caret_pulse = 0.40 + 0.60 * ((elapsed * 4.2).sin() * 0.5 + 0.5);
    let caret_c = acc_col.unwrap_or(pure_white).alpha(caret_pulse);
    let s_tw = (s_right - s_tx).max(80);
    if l.field.text.is_empty() {
        ui.cv.fill(R::new(s_tx, s_ty - 2, 2, 18), caret_c);
        ui.cv.text_in(ui.f, PX, R::new(s_tx + 7, s_ty, s_tw - 7, 14), placeholder, muted_txt);
    } else {
        ui.cv.text_in(ui.f, PX, R::new(s_tx, s_ty, s_tw, 14), &l.field.text, pure_white);
        let pre: String = l.field.text.chars().take(l.field.cur).collect();
        let caret_x = (s_tx + ui.f.width(PX, &pre)).min(s_tx + s_tw - 2);
        ui.cv.fill(R::new(caret_x, s_ty - 2, 2, 18), caret_c);
    }
    ui.zone(R::new(s_mid_x, search_y, search_w.round() as i32, search_h), Act::Block, Cur::Text);

    // ── Scrollable 6-Pill Filter Bar (exact same 6 pills as the Drawer!) ────
    let pill_y = search_y + search_h + 12 - ((1.0 - pills_vis) * 14.0).round() as i32;
    let pill_vp_w = (box_w - top_side_pad * 2.0).round() as i32;
    let pill_vp_x = (top_x - (pill_y + QUICK_PILL_H / 2 - top_y) as f32 * SLANT + top_side_pad).round() as i32;
    let pill_clip_r = R::new(pill_vp_x, pill_y, pill_vp_w, QUICK_PILL_H);
    let total_pill_w = QUICK_PILL_COUNT as i32 * QUICK_PILL_W
        + (QUICK_PILL_COUNT as i32 - 1) * QUICK_PILL_GAP;
    let max_pill_scroll = (total_pill_w - pill_vp_w).max(0) as f32;

    // Step spring physics for active pill position, horizontal pill scroll, and active row glide
    let list_top = bot_y + 18;
    let vis_rows = ((bot_y + bot_h - 16 - list_top + ROW_GAP) / ROW_STEP).clamp(1, VIS_ROWS as i32) as usize;
    let total = l.items.len();
    let scroll = l.scroll.min(total.saturating_sub(vis_rows));
    let cur_in_view = l.cur.saturating_sub(scroll).min(vis_rows.saturating_sub(1));
    let target_sel_y = (list_top + cur_in_view as i32 * ROW_STEP) as f32;

    let bot_mid_x = (bot_x - (bot_h as f32 * 0.5) * SLANT).round() as i32;
    let cur_list_r = R::new(bot_mid_x, bot_y, bot_w.round() as i32, bot_h);

    let (sel_y, pill_pos, pill_scroll) = QUICK_ANIM.with(|cell| {
        let mut qs = cell.get();
        let now = Instant::now();
        qs.pill_clip_r = if pills_vis > 0.55 { pill_clip_r } else { R::new(0, 0, 0, 0) };
        qs.pill_max_scroll = max_pill_scroll;
        qs.list_r = cur_list_r;
        qs.sb_top = list_top as f32;
        qs.sb_h = (vis_rows as i32 * ROW_STEP - ROW_GAP).max(32) as f32;
        qs.sb_vis = vis_rows;
        let target_sb = if total > 1 { l.cur as f32 / (total - 1) as f32 } else { 0.0 };

        let desired_scroll = quick_pill_center_scroll(qtab, pill_vp_w, max_pill_scroll);
        if (qs.pill_scroll_target - desired_scroll).abs() > 0.5 && qs.pill_scroll_vel.abs() < 1.0 {
            qs.pill_scroll_target = desired_scroll;
        }

        if !anim_on || !qs.init {
            qs.sel_y = target_sel_y;
            qs.sel_vel = 0.0;
            qs.sb_pos = target_sb;
            qs.sb_vel = 0.0;
            qs.pill_pos = qtab as f32;
            qs.pill_vel = 0.0;
            qs.pill_scroll = desired_scroll;
            qs.pill_scroll_target = desired_scroll;
            qs.pill_scroll_vel = 0.0;
            qs.last_at = Some(now);
            qs.init = true;
            cell.set(qs);
            return (target_sel_y, qs.pill_pos, qs.pill_scroll);
        }

        let dt = qs
            .last_at
            .map(|at| at.elapsed().as_secs_f32().clamp(0.001, 0.045))
            .unwrap_or(0.016);

        // 1) Active row highlight spring glide
        let r_delta = target_sel_y - qs.sel_y;
        if r_delta.abs() < 0.25 && qs.sel_vel.abs() < 0.8 {
            qs.sel_y = target_sel_y;
            qs.sel_vel = 0.0;
        } else {
            let k = 340.0 / (speed * speed);
            let damp = 24.0 / speed;
            let acc = k * r_delta - damp * qs.sel_vel;
            qs.sel_vel += acc * dt;
            qs.sel_y += qs.sel_vel * dt;
        }

        // 2) Active filter pill highlight spring glide
        let p_tgt = qtab as f32;
        let p_delta = p_tgt - qs.pill_pos;
        if p_delta.abs() < 0.002 && qs.pill_vel.abs() < 0.008 {
            qs.pill_pos = p_tgt;
            qs.pill_vel = 0.0;
        } else {
            let pk = 240.0 / (speed * speed);
            let pdamp = 21.0 / speed;
            let pacc = pk * p_delta - pdamp * qs.pill_vel;
            qs.pill_vel += pacc * dt;
            qs.pill_pos = (qs.pill_pos + qs.pill_vel * dt)
                .clamp(-0.35, (QUICK_PILL_COUNT - 1) as f32 + 0.35);
        }

        // 3) Horizontal pill strip scroll spring glide
        qs.pill_scroll_target = qs.pill_scroll_target.clamp(0.0, max_pill_scroll);
        let s_delta = qs.pill_scroll_target - qs.pill_scroll;
        if s_delta.abs() < 0.25 && qs.pill_scroll_vel.abs() < 0.6 {
            qs.pill_scroll = qs.pill_scroll_target;
            qs.pill_scroll_vel = 0.0;
        } else {
            let sk = 200.0 / (speed * speed);
            let sdamp = 21.0 / speed;
            let sacc = sk * s_delta - sdamp * qs.pill_scroll_vel;
            qs.pill_scroll_vel += sacc * dt;
            qs.pill_scroll = (qs.pill_scroll + qs.pill_scroll_vel * dt)
                .clamp(-20.0, max_pill_scroll + 20.0);
        }

        // 4) Scrollbar pill spring smoothly tracking selected app (`l.cur`)
        let sb_delta = target_sb - qs.sb_pos;
        if sb_delta.abs() < 0.001 && qs.sb_vel.abs() < 0.005 {
            qs.sb_pos = target_sb;
            qs.sb_vel = 0.0;
        } else {
            let bk = 340.0 / (speed * speed);
            let bdamp = 24.0 / speed;
            let bacc = bk * sb_delta - bdamp * qs.sb_vel;
            qs.sb_vel += bacc * dt;
            qs.sb_pos = (qs.sb_pos + qs.sb_vel * dt).clamp(0.0, 1.0);
        }

        qs.last_at = Some(now);
        cell.set(qs);
        (qs.sel_y, qs.pill_pos, qs.pill_scroll)
    });

    // Draw the clipped horizontal scrollable capsule pill strip (smoothly hides when using keywords)
    let pill_alpha = (base_alpha * pills_vis.powf(1.45)).clamp(0.0, 1.0);
    let pills_avail_h = (top_y + top_h - 6 - pill_clip_r.y).max(0);
    let pill_draw_clip = R::new(pill_clip_r.x, pill_clip_r.y, pill_clip_r.w, QUICK_PILL_H.min(pills_avail_h));
    if pills_vis > 0.04 && pill_draw_clip.h > 2 {
        let content_x = if max_pill_scroll <= 0.0 {
            pill_clip_r.x + (pill_clip_r.w - total_pill_w).max(0) / 2
        } else {
            pill_clip_r.x - pill_scroll.round() as i32
        };
        let pill_rad = QUICK_PILL_H / 2;

        let eff_pill_clip = if slant_pills {
            let py0 = (pill_draw_clip.y - 2).max(top_y + 2);
            let py1 = (pill_draw_clip.bottom() + 2).min(top_y + top_h - 2);
            R::new(pill_draw_clip.x - 6, py0, pill_draw_clip.w + 12, (py1 - py0).max(1))
        } else {
            pill_draw_clip
        };
        ui.cv.push_clip(eff_pill_clip);

        // 1) Inactive filter chips (Slant Box or Classic capsule)
        let half_slant_dx = QUICK_PILL_H as f32 * 0.5 * SLANT;
        for (fi, &_label) in QUICK_PILL_LABELS.iter().enumerate() {
            let px = content_x + fi as i32 * QUICK_PILL_STEP;
            let p_right = px + QUICK_PILL_W;
            if p_right < pill_clip_r.x - 4 || px > pill_clip_r.right() + 4 {
                continue;
            }
            let vis_l = px.max(pill_clip_r.x);
            let vis_r = p_right.min(pill_clip_r.right());
            let vis_w = (vis_r - vis_l).max(0);
            let edge_k = (vis_w as f32 / (QUICK_PILL_W as f32 * 0.45)).clamp(0.16, 1.0);

            let is_act = fi == qtab;
            let hit_r = R::new(vis_l, pill_clip_r.y, vis_w.max(1), QUICK_PILL_H);
            let is_hov = !is_act && pills_vis > 0.65 && vis_w >= 16 && ui.hover(hit_r);
            let pr = R::new(px, pill_clip_r.y, QUICK_PILL_W, QUICK_PILL_H);

            ui.cv.opacity = (pill_alpha * edge_k).clamp(0.0, 1.0);
            if !is_act {
                if slant_pills {
                    let p_fill = if slant_box {
                        if is_hov { chip_hov } else { chip_dark }
                    } else if is_hov {
                        bg_tag
                    } else {
                        bg_tab
                    };
                    draw_ql_slant_chip(
                        ui,
                        px as f32 + half_slant_dx + 2.0,
                        pill_clip_r.y,
                        (QUICK_PILL_W - 4) as f32,
                        QUICK_PILL_H,
                        SLANT,
                        8.0,
                        1.35,
                        p_fill,
                        if is_hov { acc_hi.alpha(0.88) } else { border_dim.alpha(0.88) },
                    );
                } else {
                    ui.cv.rounded_fill(pr, pill_rad, if is_hov { bg_tag } else { bg_tab });
                    ui.cv.rounded_outline(
                        pr,
                        pill_rad,
                        1,
                        if is_hov { acc_hi.alpha(0.90) } else { border_dim.alpha(0.85) },
                    );
                }
            }
            if pills_vis > 0.65 && vis_w >= 14 {
                ui.zone(hit_r, Act::LFilter(fi), Cur::Pointer);
            }
        }

        // 2) Spring-gliding active filter chip (Slant Box or Classic capsule)
        let act_px = content_x + (pill_pos * QUICK_PILL_STEP as f32).round() as i32;
        let act_pr = R::new(act_px, pill_clip_r.y, QUICK_PILL_W, QUICK_PILL_H);
        ui.cv.opacity = pill_alpha;
        if slant_pills {
            draw_ql_slant_chip(
                ui,
                act_px as f32 + half_slant_dx + 2.0,
                pill_clip_r.y,
                (QUICK_PILL_W - 4) as f32,
                QUICK_PILL_H,
                SLANT,
                8.0,
                1.4,
                active_pill_bg,
                if acc_col.is_some() { active_pill_bg.lerp(pure_white, 0.25) } else { mono_hi.alpha(0.95) },
            );
        } else {
            ui.cv.rounded_fill(
                R::new(act_pr.x + 2, act_pr.y + 2, act_pr.w, act_pr.h),
                pill_rad,
                ink_dark.alpha(0.55),
            );
            ui.cv.rounded_fill(act_pr, pill_rad, active_pill_bg);
            ui.cv.rounded_outline(
                act_pr,
                pill_rad,
                1,
                if acc_col.is_some() { ink_dark.alpha(0.85) } else { mono_hi.alpha(0.95) },
            );
        }

        // 3) Crisp labels on top of both inactive & gliding active capsules
        for (fi, &label) in QUICK_PILL_LABELS.iter().enumerate() {
            let px = content_x + fi as i32 * QUICK_PILL_STEP;
            let p_right = px + QUICK_PILL_W;
            if p_right < pill_clip_r.x - 4 || px > pill_clip_r.right() + 4 {
                continue;
            }
            let vis_l = px.max(pill_clip_r.x);
            let vis_r = p_right.min(pill_clip_r.right());
            let vis_w = (vis_r - vis_l).max(0);
            let edge_k = (vis_w as f32 / (QUICK_PILL_W as f32 * 0.45)).clamp(0.16, 1.0);
            let is_act = (pill_pos - fi as f32).abs() < 0.48;
            let hit_r = R::new(vis_l, pill_clip_r.y, vis_w.max(1), QUICK_PILL_H);
            let is_hov = !is_act && pills_vis > 0.65 && vis_w >= 16 && ui.hover(hit_r);
            let pr = R::new(px, pill_clip_r.y, QUICK_PILL_W, QUICK_PILL_H);

            ui.cv.opacity = (pill_alpha * edge_k).clamp(0.0, 1.0);
            let txt_c = if is_act {
                active_pill_fg
            } else if is_hov {
                pure_white
            } else {
                pure_white.fade(0.80)
            };
            ui.cv.text_center(ui.f, PX, pr, label, txt_c);
        }

        ui.cv.pop_clip();

        // Subtle horizontal scroll track directly under the pill strip
        let tr_y = pill_clip_r.bottom() + 6;
        if max_pill_scroll > 1.0 && tr_y + 3 <= top_y + top_h - 4 {
            ui.cv.opacity = pill_alpha * 0.88;
            let tr_w = (pill_clip_r.w - 40).max(60);
            let tr_x = pill_clip_r.x + (pill_clip_r.w - tr_w) / 2;
            ui.cv.rounded_fill(R::new(tr_x, tr_y, tr_w, 3), 2, border_dim.alpha(0.50));
            let thumb_w = ((tr_w as f32 * (pill_clip_r.w as f32 / total_pill_w as f32)).round() as i32)
                .clamp(36, tr_w);
            let frac = (pill_scroll / max_pill_scroll).clamp(0.0, 1.0);
            let thumb_x = tr_x + ((tr_w - thumb_w) as f32 * frac).round() as i32;
            ui.cv.rounded_fill(R::new(thumb_x, tr_y, thumb_w, 3), 2, acc_hi.alpha(0.95));
        }
    }

    // ── 1b. Right-Side Slanted Card (slides smoothly from behind bottom box; main launcher stays centered) ──
    if prev_open > 0.03 && !l.items.is_empty() {
        let p_alpha = prev_open.clamp(0.0, 1.0).powf(0.70);
        let slide_from_behind = (1.0 - prev_open) * 124.0;
        let lift_y = ((1.0 - prev_open.clamp(0.0, 1.0)) * 10.0).round() as i32;
        let prev_x = bot_x + bot_w + prev_gap - slide_from_behind;
        ui.cv.opacity = (base_alpha * p_alpha).clamp(0.0, 1.0);
        draw_ql_preview_card(
            ui,
            st,
            prev_x,
            bot_y + lift_y,
            prev_w,
            bot_h,
            SLANT,
            active_kw,
            bg_card,
            bg_deep,
            bg_tag,
            frame_outer,
            (elapsed * 0.22 + 0.25).rem_euclid(1.0),
            glint_c,
            acc_hi,
            active_pill_bg,
            active_pill_fg,
            pure_white,
            muted_txt,
            border_dim,
            ql_blur,
            enter_t,
            prev_open,
        );
    }

    // ── 2. Below Slanted Box (Equal Width — Dedicated to 4 Separated Rows) ──
    ui.cv.opacity = base_alpha;
    if ql_blur && enter_t >= 0.20 {
        if slant_box {
            push_ql_rpara_blur(ui, bot_x, bot_y, bot_w, bot_h, SLANT, 12.0);
        } else {
            push_ql_slant_blur(ui, bot_x, bot_y, bot_w, bot_h, SLANT);
        }
    }
    if slant_box {
        draw_ql_rpara_card(ui, bot_x, bot_y, bot_w, bot_h, SLANT, 12.0, bg_card, frame_outer);
    } else {
        draw_ql_sdf_card(
            ui,
            bot_x,
            bot_y,
            bot_w,
            bot_h,
            SLANT,
            bg_card,
            frame_outer,
            (elapsed * 0.24 + 0.5).rem_euclid(1.0),
            glint_c,
        );
    }

    let inner_pad = 22.0_f32;
    let row_total_w = bot_w - inner_pad * 2.0;

    if total == 0 {
        let mid_x = (bot_x - (bot_h as f32 * 0.5) * SLANT).round() as i32;
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(mid_x, bot_y + bot_h / 2 - 8, bot_w.round() as i32, 16),
            "No matching apps",
            muted_txt,
        );
        ui.cv.opacity = parent_alpha;
        return;
    }

    let ico_box_w = 48.0_f32;
    let ico_gap = 9.0_f32;
    let bar_w = row_total_w - ico_box_w - ico_gap;

    // Row cascade clock: triggers on BOTH modal open and category pill switch!
    let cascade_sec = open_sec.min(tab_sec);

    // Pass A: Dark inactive separated slanted rows (single-pass smooth SDF!)
    for (vi, _) in l.items.iter().enumerate().skip(scroll).take(vis_rows) {
        let row_i = vi - scroll;
        let row_u = if anim_on && !modal_closing {
            ((cascade_sec - row_i as f32 * 0.022) / (0.24 * speed)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let row_ease = 1.0 - (1.0 - row_u).powi(3);
        let row_dx = (1.0 - row_ease) * 24.0;

        let ry = list_top + row_i as i32 * ROW_STEP;
        let ico_tx = bot_x - (ry - bot_y) as f32 * SLANT + inner_pad + row_dx;
        let bar_tx = ico_tx + ico_box_w + ico_gap;
        let ico_mid_x = (ico_tx - (ROW_H as f32 * 0.5) * SLANT).round() as i32;
        let hit_r = R::new(ico_mid_x, ry, row_total_w.round() as i32, ROW_H);
        let is_cur = vi == l.cur;
        let is_hov = !is_cur && ui.hover(hit_r);

        ui.cv.opacity = (base_alpha * (0.12 + 0.88 * row_ease)).clamp(0.0, 1.0);
        if slant_box {
            if is_cur && (sel_y - ry as f32).abs() < 0.75 {
                continue;
            }
            let bg_c = if is_hov { chip_hov } else { chip_dark };
            let bd_c = if is_hov { acc_hi.alpha(0.82) } else { border_dim };
            draw_ql_slant_chip(ui, ico_tx, ry, ico_box_w, ROW_H, SLANT, 9.0, 1.45, bg_c, bd_c);
            draw_ql_slant_chip(ui, bar_tx, ry, bar_w, ROW_H, SLANT, 9.0, 1.45, bg_c, bd_c);
        } else {
            let bg_c = if is_hov { bg_tab } else { bg_row };
            let bd_c = if is_hov { acc_hi.alpha(0.82) } else { border_dim };
            draw_ql_sdf_box(ui, ico_tx, ry, ico_box_w, ROW_H, SLANT, 1.40, bg_c, bd_c);
            draw_ql_sdf_box(ui, bar_tx, ry, bar_w, ROW_H, SLANT, 1.40, bg_c, bd_c);
        }
    }

    // Pass B: Spring-gliding pure-white active slanted icon tile + main row bar (smooth SDF!)
    ui.cv.opacity = base_alpha;
    let act_ry = sel_y.round() as i32;
    let act_ico_tx = bot_x - (sel_y - bot_y as f32) * SLANT + inner_pad;
    let act_bar_tx = act_ico_tx + ico_box_w + ico_gap;
    if slant_box {
        let act_rim = acc_col.unwrap_or_else(|| pure_white.lerp(mono_mid, 0.20));
        draw_ql_slant_chip(ui, act_ico_tx, act_ry, ico_box_w, ROW_H, SLANT, 9.0, 1.55, pure_white, act_rim);
        draw_ql_slant_chip(ui, act_bar_tx, act_ry, bar_w, ROW_H, SLANT, 9.0, 1.55, pure_white, act_rim);
    } else {
        let act_rim = acc_col.unwrap_or_else(|| pure_white.lerp(mono_mid, 0.20));
        draw_ql_sdf_box(ui, act_ico_tx, act_ry, ico_box_w, ROW_H, SLANT, 1.75, pure_white, act_rim);
        draw_ql_sdf_box(ui, act_bar_tx, act_ry, bar_w, ROW_H, SLANT, 1.75, pure_white, act_rim);
    }

    // Pass C: Icons, text, subtitles, `RUN`/category badges, and click zones
    for (vi, it) in l.items.iter().enumerate().skip(scroll).take(vis_rows) {
        let row_i = vi - scroll;
        let row_u = if anim_on && !modal_closing {
            ((cascade_sec - row_i as f32 * 0.022) / (0.24 * speed)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let row_ease = 1.0 - (1.0 - row_u).powi(3);
        let row_dx = (1.0 - row_ease) * 24.0;

        let ry = list_top + row_i as i32 * ROW_STEP;
        let ico_tx = bot_x - (ry - bot_y) as f32 * SLANT + inner_pad + row_dx;
        let bar_tx = ico_tx + ico_box_w + ico_gap;
        let ico_mid_x = (ico_tx - (ROW_H as f32 * 0.5) * SLANT).round() as i32;
        let bar_mid_x = (bar_tx - (ROW_H as f32 * 0.5) * SLANT).round() as i32;
        let bar_iw = bar_w.round() as i32;
        let hit_r = R::new(ico_mid_x, ry, row_total_w.round() as i32, ROW_H);
        let is_cur = vi == l.cur;

        ui.cv.opacity = (base_alpha * (0.12 + 0.88 * row_ease)).clamp(0.0, 1.0);

        let ico_cx = ico_mid_x + (ico_box_w * 0.5).round() as i32;
        let cy = ry + ROW_H / 2;
        let sym_col = if is_cur { ink_dark } else { acc_hi };
        match &it.kind {
            Kind::App(_) | Kind::Win(_) => {
                if let Some(img) = ui.ic.app(&it.icon, 32) {
                    let b_in = if is_cur { 1.85 } else { 1.50 };
                    draw_ql_fitted_icon(ui, &img, ico_tx, ry, ico_box_w, ROW_H, SLANT, b_in);
                }
            }
            Kind::Yt(id) => {
                let tk = format!("yt:{id}");
                if let Some(Some(img)) = l.thumbs.get(&tk) {
                    let b_in = if is_cur { 1.85 } else { 1.50 };
                    draw_ql_fitted_icon(ui, img, ico_tx, ry, ico_box_w, ROW_H, SLANT, b_in);
                } else {
                    draw_yt_icon(ui, ico_cx - 11, cy);
                }
            }
            Kind::Web(url) => {
                let pk = format!("prev:{active_kw}|{}|{url}", it.name);
                if let Some(Some(img)) = l.thumbs.get(&pk) {
                    let b_in = if is_cur { 1.85 } else { 1.50 };
                    draw_ql_fitted_icon(ui, img, ico_tx, ry, ico_box_w, ROW_H, SLANT, b_in);
                } else {
                    match it.icon.as_str() {
                        "ddg" => draw_ddg_icon(ui, ico_cx - 10, cy),
                        "wk" => draw_wiki_icon(ui, ico_cx - 10, cy),
                        _ => draw_yt_icon(ui, ico_cx - 11, cy),
                    }
                }
            }
            Kind::Pin(_) => {
                if let Some(Some(img)) = thumb_key(l, &it.kind).and_then(|tk| l.thumbs.get(&tk)) {
                    let b_in = if is_cur { 1.85 } else { 1.50 };
                    draw_ql_fitted_icon(ui, img, ico_tx, ry, ico_box_w, ROW_H, SLANT, b_in);
                } else {
                    ui.cv.icon("pin", ico_cx - 10, cy - 10, 3, sym_col);
                }
            }
            Kind::Clip(_) => {
                if let Some(Some(img)) = thumb_key(l, &it.kind).and_then(|tk| l.thumbs.get(&tk)) {
                    let b_in = if is_cur { 1.85 } else { 1.50 };
                    draw_ql_fitted_icon(ui, img, ico_tx, ry, ico_box_w, ROW_H, SLANT, b_in);
                } else {
                    ui.cv.icon("search", ico_cx - 10, cy - 10, 3, sym_col);
                }
            }
            Kind::Sys(_) | Kind::Calc(_) | Kind::Setting(_) | Kind::Cmd(_) | Kind::File(_) | Kind::Folder(_) => {
                ui.cv.icon(&it.icon, ico_cx - 10, cy - 10, 3, sym_col);
            }
        }

        let (cat_sub, cat_tag) = quick_item_labels(it);
        let is_win = matches!(it.kind, Kind::Win(_));
        let badge_txt = if is_win { "WINDOW" } else if is_cur { "RUN" } else { cat_tag };
        let b_pad = if is_cur || is_win { 18 } else { 16 };
        let bw = (ui.f.width(PX, badge_txt) + b_pad).max(46);
        let bh = 28_i32;
        let bx = bar_mid_x + bar_iw - bw - 14;
        let by = cy - bh / 2;
        let br = R::new(bx, by, bw, bh);

        if slant_box {
            let b_tx = bx as f32 + (bh as f32 * 0.5 * SLANT);
            if is_cur {
                draw_ql_rpara_box(ui, b_tx, by, bw as f32, bh, SLANT, 6.0, 1.0, ink_dark, acc_hi.alpha(0.85));
                ui.cv.text_center(ui.f, PX, br, badge_txt, pure_white);
            } else {
                draw_ql_rpara_box(ui, b_tx, by, bw as f32, bh, SLANT, 6.0, 1.0, bg_tag, border_dim.alpha(0.80));
                ui.cv.text_center(ui.f, PX, br, badge_txt, pure_white.fade(0.86));
            }
        } else if is_cur {
            ui.cv.fill(br, ink_dark);
            ui.cv.outline(br, acc_hi.alpha(0.88), 1);
            ui.cv.text_center(ui.f, PX, br, badge_txt, pure_white);
        } else {
            ui.cv.fill(br, bg_tag);
            ui.cv.outline(br, border_dim.alpha(0.80), 1);
            ui.cv.text_center(ui.f, PX, br, badge_txt, pure_white.fade(0.86));
        }

        let sub_str = if !it.sub.is_empty() && it.sub.chars().count() <= 16 {
            it.sub.as_str()
        } else {
            cat_sub
        };
        let sub_w = ui.f.width(PX, sub_str).min(110);
        let sub_x = bx - sub_w - 14;
        if sub_x > bar_mid_x + 140 {
            ui.cv.text_right(
                ui.f,
                PX,
                R::new(sub_x, cy - 7, sub_w + 2, 14),
                sub_str,
                if is_cur { muted_dark } else { muted_txt },
            );
        }

        let name_x = bar_mid_x + 18;
        let name_max_w = ((if sub_x > bar_mid_x + 140 { sub_x } else { bx }) - name_x - 12).max(80);
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(name_x, cy - 7, name_max_w, 14),
            &it.name,
            if is_cur { ink_dark } else { pure_white },
        );

        let row_act = if matches!(it.kind, Kind::Yt(_) | Kind::Web(_)) { Act::LSelect(vi) } else { Act::LRun(vi) };
        ui.zone(hit_r, row_act, Cur::Pointer);
    }

    // ── 3. Slanted Pill Scrollbar (tracks selected app `l.cur` + click & drag) ──
    ui.cv.opacity = base_alpha;
    if total > vis_rows {
        let track_h = (vis_rows as i32 * ROW_STEP - ROW_GAP).max(32) as f32;
        let thumb_h = (track_h * (vis_rows as f32 / total as f32)).clamp(30.0, track_h * 0.65);
        let track_top_cx = bot_x + bot_w - 11.5 - (list_top - bot_y) as f32 * SLANT;

        let sb_pos = QUICK_ANIM.with(|c| c.get().sb_pos.clamp(0.0, 1.0));
        let thumb_y = list_top as f32 + (track_h - thumb_h) * sb_pos;
        let thumb_top_cx = bot_x + bot_w - 11.5 - (thumb_y - bot_y as f32) * SLANT;

        // Check hover across the slanted scrollbar channel so the pill swells subtly on hover/drag
        let mid_cx = bot_x + bot_w - 11.5 - (list_top as f32 + track_h * 0.5 - bot_y as f32) * SLANT;
        let sb_hov_r = R::new((mid_cx - 12.0).round() as i32, list_top, 24, track_h.round() as i32);
        let sb_active = ui.hover(sb_hov_r);

        // Background slanted pill track
        draw_ql_slant_pill(
            ui,
            track_top_cx,
            list_top as f32,
            track_h,
            2.6,
            SLANT,
            border_dim.alpha(if sb_active { 0.52 } else { 0.34 }),
        );
        // Foreground slanted pill handle smoothly following `l.cur`
        draw_ql_slant_pill(
            ui,
            thumb_top_cx,
            thumb_y,
            thumb_h,
            if sb_active { 3.3 } else { 2.8 },
            SLANT,
            acc_hi.alpha(if sb_active { 1.0 } else { 0.94 }),
        );

        // Slanted click-to-jump & drag-to-scrub hit slices along the scrollbar channel
        let slices = total.min(24).max(1);
        for si in 0..slices {
            let sy0 = list_top + ((si as f32 / slices as f32) * track_h).round() as i32;
            let sy1 = list_top + (((si + 1) as f32 / slices as f32) * track_h).round() as i32;
            let sh = (sy1 - sy0).max(1);
            let sy_mid = sy0 as f32 + sh as f32 * 0.5;
            let cx = bot_x + bot_w - 11.5 - (sy_mid - bot_y as f32) * SLANT;
            let idx = if slices <= 1 {
                0
            } else {
                ((si as f32 / (slices - 1) as f32) * (total - 1) as f32).round() as usize
            };
            ui.zone(
                R::new((cx - 9.0).round() as i32, sy0, 18, sh),
                Act::LPage(idx.min(total - 1)),
                Cur::Pointer,
            );
        }
    }

    ui.cv.opacity = parent_alpha;
}
