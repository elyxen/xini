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
pub const GRID_SIZE: (i32, i32) = (780, 560);
pub const GRID_COLS: usize = 8;
pub const GRID_ROWS: usize = 4;
pub const GRID_PAGE: usize = GRID_COLS * GRID_ROWS;
pub const DRAWER_COLS: usize = 10;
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
    if st.set.launcher_layout != "drawer" || st.launcher.clip {
        return false;
    }
    let q = st.launcher.field.text.trim();
    !matches!(q.chars().next(), Some('=' | '>' | '/' | '?'))
}

pub fn is_grid(st: &State) -> bool {
    if !matches!(st.set.launcher_layout.as_str(), "float" | "drawer") || st.launcher.clip {
        return false;
    }
    let q = st.launcher.field.text.trim();
    !matches!(q.chars().next(), Some('=' | '>' | '/' | '?'))
}

pub fn grid_cols(st: &State) -> usize {
    if is_drawer(st) { DRAWER_COLS } else { GRID_COLS }
}

pub fn drawer_rows(st: &State) -> usize {
    st.set.drawer_rows.clamp(2, 4) as usize
}

pub fn page_size(st: &State) -> usize {
    if is_drawer(st) { DRAWER_COLS * drawer_rows(st) } else { GRID_PAGE }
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
        self.confirm_wipe = None;
        self.counts = std::fs::read_to_string(config::state_dir().join("launch.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        self.folders = load_folders();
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
        let vis = if self.is_yt_list() { 7 } else { ROWS };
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
                    sub: if a.generic.is_empty() { a.comment.clone() } else { a.generic.clone() },
                    icon: a.icon.clone(),
                });
            };
            for (_, i) in primary.into_iter().take(160) {
                push_app(&mut out, i);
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
                    let (x, y, cw, ch) = crate::wall::cover_rect(d.width(), d.height(), PREV_TW as u32, PREV_TH as u32);
                    crate::icons::from_rgba(&d.crop_imm(x, y, cw, ch).thumbnail_exact(PREV_TW as u32, PREV_TH as u32).to_rgba8())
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
        let text_w = (r.right() - x - 14).max(60);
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
                let sw = (r.right() - sx - 12).max(20);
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
                        let (x, y, cw, ch) = crate::wall::cover_rect(d.width(), d.height(), PREV_TW as u32, PREV_TH as u32);
                        crate::icons::from_rgba(&d.crop_imm(x, y, cw, ch).thumbnail_exact(PREV_TW as u32, PREV_TH as u32).to_rgba8())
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
        for (br, lbl, act) in [
            (b_prev, "⏮", Act::MediaPrev),
            (b_play, if st.media.playing() { "⏸" } else { "▶" }, Act::MediaPlay),
            (b_next, "⏭", Act::MediaNext),
        ] {
            let hv = ui.hover(br);
            ui.cv.pxbox(br, &BoxStyle::new(if hv { t.selection } else { t.bg.alpha(0.65) }, if hv { pink } else { t.border }).bevel(hv));
            ui.cv.text_center(ui.f, PX, br, lbl, if hv { t.text_hi } else { t.text });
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
        if !st.media.title.is_empty() {
            let status_dot = if st.media.playing() { "● NOW PLAYING" } else { "○ PAUSED" };
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 2, tw, 15), &format!("{status_dot}  ·  {}", st.media.title), t.text_hi);
            let sub = if st.media.artist.is_empty() { "Ctrl+Space: play selected in Sonora · Alt+Space: preview".to_string() } else { format!("{}  ·  Ctrl+Space plays in Sonora", st.media.artist) };
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 20, tw, 15), &sub, t.text_dim);
        } else {
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 2, tw, 15), "♪ Your music companion is ready", t.text_hi);
            ui.cv.text_in(ui.f, PX, R::new(tx, bi.y + 20, tw, 15), "Ctrl+Space — play in Sonora  ·  Alt+Space — audio preview  ·  Scroll — browse more", t.text_dim);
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
                ui.cv.text_center(ui.f, PX, badge_r, "■ PLAYING PREVIEW · Alt+Space stop", t.text_hi);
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
                    App::spawn(&argv);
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

    fn launch_app_index(&mut self, ai: usize) {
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
            App::spawn(&argv);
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

    pub fn launcher_folder_ungroup(&mut self) {
        let Some(fid) = self.st.launcher.open_folder.take() else { return };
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
        let mut empty = false;
        if let Some(f) = self.st.launcher.folders.iter_mut().find(|f| f.id == fid) {
            f.apps.retain(|id| id != &app_id);
            empty = f.apps.is_empty();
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
        if !already && dist < 10.0 {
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
                Some((a.icon.clone(), a.name.clone()))
            })
        } else {
            self.st.launcher.items.get(index).and_then(|it| match it.kind {
                Kind::App(_) => Some((it.icon.clone(), it.name.clone())),
                _ => None,
            })
        };
        if let Some((icon, name)) = meta {
            self.st.launcher.drag = Some(LDrag {
                from_folder,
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
        let Some(d) = drag.filter(|d| d.active) else {
            // Small micro-jiggle (<10px) during click: treat as a normal LMB click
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
        if d.from_folder {
            let fr = self.st.launcher.folder_rect.get();
            if !fr.contains(d.x, d.y) {
                self.launcher_folder_remove(d.index);
            } else {
                self.dirty(&SKind::Modal);
            }
            return;
        }
        let target = self
            .st
            .launcher
            .tile_rects
            .borrow()
            .iter()
            .find(|(slot, r)| *slot != d.index && r.contains(d.x, d.y))
            .map(|(slot, _)| *slot);
        let Some(dst_slot) = target else {
            self.dirty(&SKind::Modal);
            return;
        };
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
                if let Some(f) = self.st.launcher.folders.get_mut(fi) {
                    if !f.apps.contains(&src_id) {
                        f.apps.push(src_id);
                    }
                    save_folders(&self.st.launcher.folders);
                    self.lrefresh();
                }
            }
            Some(Kind::App(bi)) => {
                if let Some(dst_id) = self.st.apps.get(bi).map(|a| a.id.clone()) {
                    if dst_id != src_id {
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
                            apps: vec![dst_id, src_id],
                        });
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
            Keysym::space if self.mods.alt && !l.clip && l.is_yt_list() => {
                if let Some(Item { kind: Kind::Yt(id), .. }) = l.items.get(l.cur).cloned() {
                    let music = matches!(split_keyword(&l.field.text), Some(("ytm", _)));
                    let _ = toggle_yt_audio_preview(&id, music);
                    self.dirty(&SKind::Modal);
                }
                return;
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
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let c = !l.clip;
                l.set_mode(c, &self.st.apps, &self.st.niri.wins);
                if c {
                    load_clip(self.tx.clone());
                }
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
            let maxw = if l.clip {
                list.w - (x - r.x) - 70
            } else if matches!(it.kind, Kind::Web(_)) {
                list.w - (x - r.x) - 190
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
                let sr = R::new(sx, r.y, (r.right() - sx - 16).max(20), r.h - 2);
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
    let search_y = (h * 4 / 100).clamp(20, 44);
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
        (st.set.dock_size + 24 + crate::dock::MARGIN + 14).max(76)
    } else {
        18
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
    let start = page * GRID_PAGE;
    let on_page = (n - start).min(GRID_PAGE);

    let pager_h = if pages > 1 { 30 } else { 0 };
    let top_pad = (h * 3 / 100).clamp(18, 34);
    let stage_top = field.bottom() + top_pad;
    let stage_bot = h - dock_clear - pager_h - 10;
    let stage_h = (stage_bot - stage_top).max(200);

    let side_pad = (w * 5 / 100).clamp(28, 108);
    let avail_w = (w - side_pad * 2).min(1660).max(640);

    let gap_x = (avail_w / 76).clamp(14, 24);
    let gap_y = (stage_h / 36).clamp(14, 24);
    let cell_w = ((avail_w - gap_x * (GRID_COLS as i32 - 1)) / GRID_COLS as i32).clamp(110, 176);
    let cell_h = ((stage_h - gap_y * (GRID_ROWS as i32 - 1)) / GRID_ROWS as i32).clamp(102, 148);

    let used_cols = if pages == 1 && on_page < GRID_COLS { on_page } else { GRID_COLS };
    let used_rows = if pages == 1 { on_page.div_ceil(GRID_COLS).max(1) } else { GRID_ROWS };
    let grid_w = cell_w * used_cols as i32 + gap_x * (used_cols as i32 - 1).max(0);
    let grid_h = cell_h * used_rows as i32 + gap_y * (used_rows as i32 - 1).max(0);
    let ox = (w - grid_w) / 2;
    let oy = stage_top + ((stage_h - grid_h) / 2).max(0);

    let icon_sz = if cell_h >= 132 {
        56
    } else if cell_h >= 114 {
        52
    } else {
        44
    };

    let active_drag = l.drag.as_ref().filter(|d| d.active && !d.from_folder);

    for (slot, it) in l.items.iter().enumerate().skip(start).take(GRID_PAGE) {
        let local = slot - start;
        let col = (local % GRID_COLS) as i32;
        let row = (local / GRID_COLS) as i32;
        let r = R::new(ox + col * (cell_w + gap_x), oy + row * (cell_h + gap_y), cell_w, cell_h);
        let surf_r = R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h);
        l.tile_rects.borrow_mut().push((slot, surf_r));

        let is_drag_src = active_drag.is_some_and(|d| d.index == slot);
        let is_drop_target = active_drag.is_some_and(|d| {
            d.index != slot && surf_r.contains(d.x, d.y) && matches!(it.kind, Kind::App(_) | Kind::Folder(_))
        });

        let cur = !folder_open && slot == l.cur;
        let hov = !folder_open && ui.hover(r);

        if is_drop_target {
            ui.cv.pxbox(r, &BoxStyle::new(t.selection.alpha(0.75), t.ember).bevel(true));
            ui.cv.outline(r, t.ember, 2);
            let badge = if matches!(it.kind, Kind::Folder(_)) { "+ add" } else { "+ folder" };
            ui.cv.text_center(ui.f, PX, R::new(r.x, r.y + 3, r.w, 14), badge, t.text_hi);
        } else if (cur || hov) && !is_drag_src && active_drag.is_none() {
            let bg = if cur { t.selection.alpha(0.88) } else { t.glass_panel() };
            let bd = if cur { t.red } else { t.border };
            ui.cv.pxbox(r, &BoxStyle::new(bg, bd).bevel(cur));
            if cur {
                ui.cv.fill(R::new(r.x + 2, r.y + 1, r.w - 4, 2), t.ember);
            }
        }
        if !folder_open {
            ui.zone(r, if can_folder { Act::LFloat(slot) } else { Act::LRun(slot) }, Cur::Pointer);
        }

        let iy = r.y + ((cell_h - icon_sz - 34) / 2).clamp(12, 28);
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
                            ui.app_icon(&a.icon, fr.x + pad + mc * (mini + mg), fr.y + pad + mr * (mini + mg), mini, 1.0);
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
        let label_y = iy + icon_sz + 10;
        let label_h = (r.bottom() - label_y - 6).max(16);
        let label_w = (r.w - pad_x * 2).max(24);
        let nc = if is_drag_src { t.text_faint } else if cur { t.text_hi } else { t.text };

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

    if pages > 1 {
        let dot_w = 22;
        let dot_gap = 10;
        let strip_w = pages as i32 * dot_w + (pages as i32 - 1) * dot_gap;
        let sx = (w - strip_w) / 2;
        let py = (oy + grid_h + 18).min(h - dock_clear - 18);

        for p in 0..pages {
            let dr = R::new(sx + p as i32 * (dot_w + dot_gap), py, dot_w, 16);
            let active = p == page;
            let hov = !folder_open && ui.hover(dr);
            let bar_r = if active {
                R::new(dr.x, dr.y + 5, dot_w, 5)
            } else {
                R::new(dr.x + 5, dr.y + 5, dot_w - 10, 5)
            };
            let col = if active {
                t.red
            } else if hov {
                t.text
            } else {
                t.border
            };
            ui.cv.fill(bar_r, col);
            if !folder_open {
                ui.zone(dr, Act::LPage(p), Cur::Pointer);
            }
        }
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
        ui.app_icon(&d.icon, gr.x + (gw - 44) / 2, gr.y + 10, 44, 1.0);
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
    let fdrag = l.drag.as_ref().filter(|d| d.active && d.from_folder);

    for (idx, &ai) in apps.iter().enumerate().take(12) {
        let Some(a) = st.apps.get(ai) else { continue };
        let col = (idx % cols) as i32;
        let row = (idx / cols) as i32;
        let r = R::new(card.x + pad_x + col * (cell_w + gap), start_y + row * (cell_h + gap), cell_w, cell_h);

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

    let rows = drawer_rows(st);
    let per_page = DRAWER_COLS * rows;
    let dock_clear = 74;
    let base_w = (w * 86 / 100).clamp(760, 1480).min(w - 48);
    let target_h = match rows {
        2 => 256,
        3 => 348,
        _ => 436,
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

    let pages = n.div_ceil(per_page);
    let page = (l.cur / per_page).min(pages.saturating_sub(1));
    let start = page * per_page;

    let pad_x = 18;
    let inner_top = field.bottom() + 10;
    let pager_h = if pages > 1 { 26 } else { 10 };
    let inner_h = (drawer.bottom() - inner_top - pager_h).max(120);
    let inner_w = drawer.w - pad_x * 2;

    let gap_x = 8;
    let gap_y = 8;
    let cell_w = ((inner_w - gap_x * (DRAWER_COLS as i32 - 1)) / DRAWER_COLS as i32).max(68);
    let cell_h = ((inner_h - gap_y * (rows as i32 - 1)) / rows as i32).max(64);
    let grid_w = cell_w * DRAWER_COLS as i32 + gap_x * (DRAWER_COLS as i32 - 1);
    let grid_h = cell_h * rows as i32 + gap_y * (rows as i32 - 1);
    let ox = drawer.x + (drawer.w - grid_w) / 2;
    let oy = inner_top + ((inner_h - grid_h) / 2).max(0);
    let icon_sz = if cell_h >= 84 { 40 } else { 32 };

    // Clip icon wave inside drawer bounds with extra top headroom so hovered row-0 icons never clip
    let clip_top = (inner_top - 10).max(drawer.y + 4);
    ui.cv.push_clip(R::new(drawer.x + 4, clip_top, drawer.w - 8, (drawer.bottom() - clip_top).max(40)));

    // Hover animation state for drawer app icons (smooth lift + 2px-stepped grow; spring bounce in Jelly; static in Legacy)
    let smooth = st.set.smooth_anim();
    let now_hov = if !anim_closing && smooth {
        let mut found = None;
        for (slot, _) in l.items.iter().enumerate().skip(start).take(per_page) {
            let local = slot - start;
            let col = (local % DRAWER_COLS) as i32;
            let row = (local / DRAWER_COLS) as i32;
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

    let mid_col = (DRAWER_COLS as f32 - 1.0) * 0.5;
    for (slot, it) in l.items.iter().enumerate().skip(start).take(per_page) {
        let local = slot - start;
        let col = (local % DRAWER_COLS) as i32;
        let row = (local / DRAWER_COLS) as i32;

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
