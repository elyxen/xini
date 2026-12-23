// Экран входа (yami-greet) в виде шелла: шелл выкладывает в /var/lib/yami-greet/look то, из
// чего тот рисуется, — look.json (палитра и тона, язык, проявление, 闇, шрифт, раскладки,
// мониторы из ~/.config/yami/niri/outputs.kdl, настройки экрана входа greet*) и wall.png (обои: как на столе,
// пиксельные из палитры или никаких — greetWall). Папку отдаёт пользователю установщик; нет её или
// она не наша — ничего не пишется. Экран входа проверяет всё сам: для него это чужие данные.
// Здесь же вкладка «экран входа» и `yami login` (sync, status, log, preview). Как прошёл его
// последний запуск, greet-session пишет в /var/lib/yami-greet/log (читать может каждый).

use crate::app::{App, State};
use crate::config::Settings;
use crate::settings::{opt_btn, title};
use crate::ui::{Act, Ui};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use yami_px::font::PX;
use yami_px::gfx::{Img, R};
use yami_px::ui::Tone;

/// ключи настроек, которые читает экран входа (yami_px::look::Look::from_json, data::Opts, kdl.rs)
const KEYS: [&str; 26] = [
    "preset", "corners", "radius", "shadow", "palette", "accent", "tint", "glass", "lift", "inner", "light", "lang", "reveal", "revealGrain", "animations", "animSpeed", "lite", "wallKanji", "fontShell", "greetUsers", "greetDim", "greetClock",
    "greetHost", "greetPower", "greetOff", "greetNumlock",
];

/// куда ставит модуль (install-system.sh)
const GREET: &str = "/usr/local/bin/yami-greet";
const LOG_DIR: &str = "/var/lib/yami-greet/log";

/// папка вида экрана входа; YAMI_GREET_LOOK — для проверок без root
pub fn dir() -> PathBuf {
    std::env::var_os("YAMI_GREET_LOOK").map(PathBuf::from).unwrap_or_else(|| "/var/lib/yami-greet/look".into())
}

/// экран входа установлен и папка вида — наша
pub fn writable() -> bool {
    let Ok(c) = std::ffi::CString::new(dir().to_string_lossy().as_bytes()) else { return false };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// yami-greet: установленный установщиком, а у сборки пакетного менеджера (Nix) — рядом с шеллом
pub fn greet_bin() -> Option<PathBuf> {
    if Path::new(GREET).exists() {
        return Some(GREET.into());
    }
    let near = yami_px::paths::self_exe().with_file_name("yami-greet");
    (!crate::update::enabled() && near.is_file()).then_some(near)
}

const ZENITH_GREET_BIN: &str = "/usr/local/bin/zenith-greet-gui";
const ZENITH_CACHE_DIR: &str = "/var/cache/zenith-greet";
const ZENITH_BACKUP_DIR: &str = "/var/cache/zenith-greet/default-backup";

static PICKED_ZENITH_WALL: Mutex<Option<String>> = Mutex::new(None);
static ZENITH_STATUS: Mutex<String> = Mutex::new(String::new());

pub fn zenith_installed() -> bool {
    Path::new(ZENITH_GREET_BIN).exists()
}

pub fn zenith_writable() -> bool {
    let Ok(c) = std::ffi::CString::new(ZENITH_CACHE_DIR) else { return false };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

fn set_zenith_status(msg: impl Into<String>) {
    if let Ok(mut s) = ZENITH_STATUS.lock() {
        *s = msg.into();
    }
}

fn get_zenith_status() -> String {
    ZENITH_STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

fn is_video_wall(p: &Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("mp4" | "mkv" | "webm" | "mov" | "gif")
    )
}

fn read_zenith_theme() -> serde_json::Map<String, serde_json::Value> {
    let p = Path::new(ZENITH_CACHE_DIR).join("theme.json");
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_zenith_theme(map: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let p = Path::new(ZENITH_CACHE_DIR).join("theme.json");
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(map.clone()))
        .map_err(|e| e.to_string())?
        + "\n";
    let tmp = Path::new(ZENITH_CACHE_DIR).join(".theme.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("write theme.json: {e}"))?;
    readable(&tmp);
    std::fs::rename(&tmp, &p).map_err(|e| format!("rename theme.json: {e}"))?;
    readable(&p);
    Ok(())
}

/// Snapshot the user's current Zenith Greet theme + wallpaper once so "Keep Default" / Restore is lossless.
pub fn ensure_zenith_default_backup() {
    let bdir = Path::new(ZENITH_BACKUP_DIR);
    if bdir.join("theme.json").exists() || !zenith_writable() {
        return;
    }
    let _ = std::fs::create_dir_all(bdir);
    let src_theme = Path::new(ZENITH_CACHE_DIR).join("theme.json");
    if src_theme.is_file() {
        let _ = std::fs::copy(&src_theme, bdir.join("theme.json"));
    }
    let map = read_zenith_theme();
    if let Some(wp) = map.get("wallpaper").and_then(|v| v.as_str()) {
        let p = Path::new(wp);
        if p.is_file() {
            if let Some(name) = p.file_name() {
                let _ = std::fs::copy(p, bdir.join(name));
            }
        }
    }
    let live = Path::new(ZENITH_CACHE_DIR).join("live-wallpaper");
    if live.is_file() {
        let _ = std::fs::copy(&live, bdir.join("live-wallpaper"));
    }
}

pub fn zenith_current_bg_label() -> String {
    let map = read_zenith_theme();
    let mode = map.get("bgMode").and_then(|v| v.as_str()).unwrap_or("wall");
    if mode == "live" {
        return "Live video wallpaper".into();
    }
    if mode == "matte" {
        return "Matte dark background".into();
    }
    if let Some(wp) = map.get("wallpaper").and_then(|v| v.as_str()) {
        if let Some(name) = Path::new(wp).file_name().and_then(|n| n.to_str()) {
            return name.to_string();
        }
    }
    "Default greeter wallpaper".into()
}

pub fn zenith_restore_default() {
    if !zenith_writable() {
        set_zenith_status("Need write access to /var/cache/zenith-greet");
        return;
    }
    let bdir = Path::new(ZENITH_BACKUP_DIR);
    let btheme = bdir.join("theme.json");
    if !btheme.is_file() {
        set_zenith_status("Keeping current default wallpaper");
        return;
    }
    if let Ok(entries) = std::fs::read_dir(bdir) {
        for ent in entries.flatten() {
            let src = ent.path();
            if src.is_file() {
                if let Some(name) = src.file_name() {
                    let dst = Path::new(ZENITH_CACHE_DIR).join(name);
                    if std::fs::copy(&src, &dst).is_ok() {
                        readable(&dst);
                    }
                }
            }
        }
    }
    set_zenith_status("Restored default Zenith Greet wallpaper");
}

pub fn zenith_apply_custom_file(src_path: &str) {
    if !zenith_writable() {
        set_zenith_status("Need write access to /var/cache/zenith-greet");
        return;
    }
    let src = Path::new(src_path);
    if !src.is_file() {
        set_zenith_status("Selected wallpaper file not found");
        return;
    }
    ensure_zenith_default_backup();
    let mut map = read_zenith_theme();
    if is_video_wall(src) {
        let dst = Path::new(ZENITH_CACHE_DIR).join("live-wallpaper");
        if let Err(e) = std::fs::copy(src, &dst) {
            set_zenith_status(format!("Copy failed: {e}"));
            return;
        }
        readable(&dst);
        map.insert("bgMode".into(), "live".into());
        map.insert("liveWallpaper".into(), dst.display().to_string().into());
    } else {
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
        let dst = Path::new(ZENITH_CACHE_DIR).join(format!("custom-wallpaper.{ext}"));
        if let Err(e) = std::fs::copy(src, &dst) {
            set_zenith_status(format!("Copy failed: {e}"));
            return;
        }
        readable(&dst);
        map.insert("bgMode".into(), "wall".into());
        map.insert("wallpaper".into(), dst.display().to_string().into());
    }
    match write_zenith_theme(&map) {
        Ok(()) => {
            let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("wallpaper");
            set_zenith_status(format!("Applied to Zenith Greet: {name}"));
        }
        Err(e) => set_zenith_status(e),
    }
}

pub fn zenith_sync_desktop(set: Settings) {
    if !zenith_writable() {
        set_zenith_status("Need write access to /var/cache/zenith-greet");
        return;
    }
    ensure_zenith_default_backup();
    std::thread::spawn(move || {
        let (w, h) = crate::niri::request(&serde_json::json!("Outputs"))
            .and_then(|v| {
                let o = v["Ok"]["Outputs"].as_object()?.values().find_map(|o| o["logical"].as_object().cloned())?;
                Some((o.get("width")?.as_i64()? as i32, o.get("height")?.as_i64()? as i32))
            })
            .unwrap_or((1920, 1080));
        let t = yami_px::theme::Theme::new(set.accent_rgb(), set.tint, set.glass, set.lift, set.inner, set.light).apply();
        let job = crate::wall::Job::new(&set, &t, w, h, crate::wall::own(&set));
        let (Some(img), _) = crate::wall::prepare(&job) else {
            set_zenith_status("Could not read current desktop wallpaper");
            return;
        };
        let rgb: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        let Some(buf) = image::RgbImage::from_raw(img.w as u32, img.h as u32, rgb) else {
            return;
        };
        let tmp = Path::new(ZENITH_CACHE_DIR).join(".desktop-wallpaper.png.tmp");
        let dst = Path::new(ZENITH_CACHE_DIR).join("desktop-wallpaper.png");
        if buf.save_with_format(&tmp, image::ImageFormat::Png).is_ok()
            && readable(&tmp)
            && std::fs::rename(&tmp, &dst).is_ok()
        {
            readable(&dst);
            let mut map = read_zenith_theme();
            map.insert("bgMode".into(), "wall".into());
            map.insert("wallpaper".into(), dst.display().to_string().into());
            match write_zenith_theme(&map) {
                Ok(()) => set_zenith_status("Synced desktop wallpaper to Zenith Greet"),
                Err(e) => set_zenith_status(e),
            }
        } else {
            let _ = std::fs::remove_file(&tmp);
            set_zenith_status("Failed writing desktop-wallpaper.png");
        }
    });
}

fn spawn_zenith_wall_picker() {
    std::thread::spawn(|| {
        let start = yami_px::paths::pictures();
        let out = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Choose Zenith Greet Wallpaper",
                &format!("--filename={}/", start.display()),
                "--file-filter=Wallpapers | *.png *.jpg *.jpeg *.webp *.bmp *.mp4 *.mkv *.webm *.gif",
            ])
            .output()
            .or_else(|_| {
                std::process::Command::new("kdialog")
                    .args([
                        "--getopenfilename",
                        &start.display().to_string(),
                        "*.png *.jpg *.jpeg *.webp *.bmp *.mp4 *.mkv *.webm *.gif",
                    ])
                    .output()
            });
        if let Ok(o) = out {
            if o.status.success() {
                let picked = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !picked.is_empty() && Path::new(&picked).is_file() {
                    if let Ok(mut slot) = PICKED_ZENITH_WALL.lock() {
                        *slot = Some(picked);
                    }
                }
            }
        }
    });
}

pub fn installed() -> bool {
    greet_bin().is_some() || zenith_installed()
}

pub fn look(set: &Settings) -> String {
    let v = serde_json::to_value(set).unwrap_or_default();
    let mut o = serde_json::Map::new();
    o.insert("_".into(), "written by yami-shell for the login screen (yami-greet)".into());
    for k in KEYS {
        if let Some(x) = v.get(k) {
            o.insert(k.into(), x.clone());
        }
    }
    o.insert("kbLayout".into(), crate::keys::layouts(set).into());
    o.insert("kbSwitch".into(), set.kb_switch.clone().into());
    let outs = std::fs::read_to_string(crate::dirs::niri_dir().join("outputs.kdl")).unwrap_or_default();
    o.insert("outputs".into(), outs.chars().take(64 * 1024).collect::<String>().into());
    serde_json::to_string_pretty(&serde_json::Value::Object(o)).unwrap_or_default() + "\n"
}

static LAST: Mutex<String> = Mutex::new(String::new());

/// look.json, если вид изменился (настройки, палитра, мониторы, раскладки)
pub fn publish(set: &Settings) {
    let text = look(set);
    let Ok(mut last) = LAST.lock() else { return };
    if *last == text || !writable() {
        return;
    }
    let p = dir().join("look.json");
    if std::fs::read_to_string(&p).ok().as_deref() != Some(text.as_str()) {
        let _ = crate::config::write_atomic(&p, &text);
    }
    readable(&p);
    *last = text;
}

/// экран входа работает от своего пользователя: файл — на чтение всем, какой бы ни была umask
fn readable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o644)).is_ok()
}

fn key_file() -> PathBuf {
    crate::config::state_dir().join("login-wall.key")
}

/// чем рисовать фон экрана входа: desktop — как на столе, pixel — пиксельные из палитры, plain — цвет темы
pub fn wall_mode(s: &Settings) -> &'static str {
    match s.greet_wall.as_str() {
        "pixel" => "pixel",
        "plain" => "plain",
        _ => "desktop",
    }
}

/// экрану входа нужны эти обои: он есть, а картинку с таким ключом (wall::Job::key: всё, от чего
/// она зависит) ему ещё не писали
pub fn wanted(key: &str) -> bool {
    writable() && std::fs::read_to_string(key_file()).map(|k| k != key).unwrap_or(true)
}

/// обои экрану входа (из нити подготовки обоев): та же картинка, что на рабочем столе
pub fn wall(img: &Img, key: &str) {
    let kf = key_file();
    let rgb: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let Some(buf) = image::RgbImage::from_raw(img.w as u32, img.h as u32, rgb) else { return };
    let (tmp, dst) = (dir().join(".wall.png.tmp"), dir().join("wall.png"));
    if buf.save_with_format(&tmp, image::ImageFormat::Png).is_ok() && readable(&tmp) && std::fs::rename(&tmp, &dst).is_ok() {
        let _ = crate::config::write_atomic(&kf, key);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// обои экрана входа не как на столе (из нити): Some(job) — пиксельные из палитры, None — никаких
/// (фон темы под вуалью; экран входа не держит картинку вовсе)
pub fn wall_other(job: Option<crate::wall::Job>) {
    match job {
        Some(j) => {
            let key = format!("pixel|{}", j.key());
            if wanted(&key) {
                if let (Some(img), _) = crate::wall::prepare(&j) {
                    wall(&img, &key);
                }
            }
        }
        None if wanted("plain") => {
            let _ = std::fs::remove_file(dir().join("wall.png"));
            let _ = crate::config::write_atomic(&key_file(), "plain");
        }
        None => {}
    }
}

/// что известно об установленном экране входа (вкладка открылась — App::tab_probe)
#[derive(Default, Clone)]
pub struct Probe {
    pub installed: bool,
    pub look: bool,
    /// greetd — менеджер входа (или неизвестно: не systemd/OpenRC/runit)
    pub dm: Option<bool>,
    /// последняя строка greet-session: «2026-11-07 10:59:43 ok 412»
    pub last: String,
}

pub fn probe() -> Probe {
    Probe { installed: installed(), look: writable(), dm: dm(), last: last_result() }
}

/// greetd включён как менеджер входа: systemd (display-manager.service), OpenRC (default), runit
pub fn dm() -> Option<bool> {
    if let Ok(p) = std::fs::read_link("/etc/systemd/system/display-manager.service") {
        return Some(p.to_string_lossy().contains("greetd"));
    }
    if Path::new("/run/systemd/system").is_dir() {
        return Some(false);
    }
    if Path::new("/etc/runlevels/default").is_dir() {
        return Some(Path::new("/etc/runlevels/default/greetd").exists());
    }
    for d in ["/var/service", "/etc/runit/runsvdir/default", "/run/runit/service"] {
        if Path::new(d).is_dir() {
            return Some(Path::new(d).join("greetd").exists());
        }
    }
    None
}

pub fn last_result() -> String {
    yami_px::paths::read_capped(&Path::new(LOG_DIR).join("last"), 4096).map(|b| String::from_utf8_lossy(&b).lines().next().unwrap_or("").trim().to_string()).unwrap_or_default()
}

/// «2026-11-07 10:59:43 ok 412» → (время, итог по-людски, хорошо ли)
fn describe(last: &str) -> (String, String, bool) {
    let mut w = last.splitn(4, ' ');
    let (d, t, what, rest) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or("").trim());
    let when = format!("{d} {}", t.get(..5).unwrap_or(t));
    match what {
        "ok" => (when, crate::tf!("вход, первый кадр через {} мс", "logged in, first frame after {} ms", "login feito, primeiro quadro após {} ms", rest), true),
        "text" => (when, crate::tf!("текстовый вход: {}", "text login: {}", "login em texto: {}", rest), false),
        "fail" => (when, crate::tf!("не поднялся: {}", "did not come up: {}", "não subiu: {}", rest), false),
        "closed" => (when, crate::tf!("закрылся без входа: {}", "closed without a login: {}", "fechada sem login: {}", rest), true),
        _ => (when, last.to_string(), true),
    }
}

/// переключатели вкладки
pub fn toggle(s: &mut Settings, k: &str) -> bool {
    let v = match k {
        "greet_clock" => &mut s.greet_clock,
        "greet_host" => &mut s.greet_host,
        "greet_power" => &mut s.greet_power,
        "greet_numlock" => &mut s.greet_numlock,
        "splash_enabled" => &mut s.splash_enabled,
        _ => return false,
    };
    *v = !*v;
    true
}

const WALLS: &[(&str, &str)] = &[("desktop", "как на столе"), ("pixel", "пиксельные из палитры"), ("plain", "цвет темы")];

/// settings → система → экран входа
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let p = &st.login_probe;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    if zenith_installed() && greet_bin().is_none() {
        let mut y = title(ui, b.x, b.y, b.w, "login screen: greetd + zenith-greet");
        let w_ok = zenith_writable();
        let active_bg = zenith_current_bg_label();
        let status_line = if w_ok {
            format!("active greeter wallpaper: {active_bg}")
        } else {
            "run: sudo chown -R $USER:$USER /var/cache/zenith-greet".to_string()
        };
        ui.text_in(PX, R::new(b.x, y, b.w, 20), &status_line, if w_ok { t.text_dim } else { t.warn });
        y += 24;
        let note = get_zenith_status();
        if !note.is_empty() {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), &note, t.red);
            y += 22;
        }
        y += 6;

        y = title(ui, b.x, y, b.w, "greeter wallpaper (default kept unless changed)");
        let mode_lbl = match s.greet_wall_mode.as_str() {
            "desktop" => "sync desktop",
            "custom" => "custom file",
            _ => "keep default",
        };
        opt_btn(ui, R::new(lx, y, half, 28), "wallpaper mode", mode_lbl, Act::SCycle("zenith_wall_mode"));
        ui.button(R::new(rx, y, half, 28), "choose custom wallpaper...", "image", Tone::Primary, false, w_ok, Act::SCycle("zenith_wall_pick"));
        y += 36;
        let custom_lbl = if s.greet_custom_wall.is_empty() {
            "custom file: none selected (keeping current default)".to_string()
        } else {
            format!("custom file: {}", yami_px::paths::pretty(Path::new(&s.greet_custom_wall)))
        };
        ui.text_in(PX, R::new(b.x, y, b.w, 20), &custom_lbl, t.text_faint);
        y += 26;
        ui.button(R::new(lx, y, half, 28), "restore default wallpaper", "restore", Tone::Plain, false, w_ok, Act::SCycle("zenith_wall_reset"));
        ui.button(R::new(rx, y, half, 28), "sync desktop wallpaper now", "reboot", Tone::Plain, false, w_ok, Act::SCycle("zenith_wall_sync"));
        y += 42;

        y = title(ui, b.x, y, b.w, "login handover splash (kde style)");
        ui.toggle(
            R::new(lx, y, half, 40),
            "splash animation",
            "smooth fade handover into desktop",
            s.splash_enabled,
            Act::SBool("splash_enabled"),
        );
        ui.button(
            R::new(rx, y + 6, half, 28),
            "preview splash screen",
            "eye",
            Tone::Plain,
            false,
            true,
            Act::SCycle("splash_preview"),
        );
        return;
    }
    let mut y = title(ui, b.x, b.y, b.w, "экран входа: greetd + yami-greet");
    if !p.installed {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "не установлен: модуль yami-greet ставится из yami setup", t.warn);
        y += 22;
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "настройки ниже применятся, когда он появится", t.text_faint);
        y += 30;
    } else {
        let (dm, dc) = match p.dm {
            Some(true) => ("greetd — менеджер входа", t.text_dim),
            Some(false) => ("greetd не включён: yami setup", t.warn),
            None => ("стоит; служба greetd — в твоей системе инициализации", t.text_dim),
        };
        ui.text_in(PX, R::new(b.x, y, b.w, 20), dm, dc);
        y += 22;
        if p.last.is_empty() {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), "ещё не запускался с этой версии", t.text_faint);
        } else {
            let (when, what, good) = describe(&p.last);
            let ww = ui.cv.text_in(ui.f, PX, R::new(b.x, y, 160, 20), &when, t.text_faint);
            ui.cv.text_in(ui.f, PX, R::new(b.x + ww + 12, y, b.w - ww - 12, 20), (ui.tr)(&what), if good { t.text_dim } else { t.ember });
        }
        y += 22;
        if !p.look {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), "папка вида не твоя: экран входа не идёт за шеллом", t.warn);
            y += 22;
        }
        y += 8;
    }
    y = title(ui, b.x, y, b.w, "вид: палитра, язык и мониторы — как у шелла");
    let wall = WALLS.iter().find(|w| w.0 == wall_mode(s)).map(|w| w.1).unwrap_or(WALLS[0].1);
    opt_btn(ui, R::new(lx, y + 7, half, 26), "картинка", wall, Act::SCycle("greet_wall"));
    ui.slider(R::new(rx, y, half, 40), "вуаль над обоями", (s.greet_dim - 0.2) / 0.7, &format!("{}%", (s.greet_dim * 100.0).round()), 14, Act::SSlider("greet_dim", 0.2, 0.9, 14));
    y += 48;
    ui.toggle(R::new(lx, y, half, 40), "часы и дата", "большие, как на блокировке", s.greet_clock, Act::SBool("greet_clock"));
    ui.toggle(R::new(rx, y, half, 40), "имя машины", "в левом верхнем углу", s.greet_host, Act::SBool("greet_host"));
    y += 52;
    y = title(ui, b.x, y, b.w, "кто и как входит");
    let users = if s.greet_users == "name" { "ввод имени" } else { "списком" };
    opt_btn(ui, R::new(lx, y + 7, half, 26), "пользователи", users, Act::SCycle("greet_users"));
    ui.toggle(R::new(rx, y, half, 40), "кнопки питания", "сон, перезагрузка, выключение", s.greet_power, Act::SBool("greet_power"));
    y += 48;
    let off = if s.greet_off == 0 { "никогда".to_string() } else { crate::tf!("{} мин", "{} min", "{} min", s.greet_off) };
    ui.slider(R::new(lx, y, half, 40), "погасить мониторы через", s.greet_off as f32 / 30.0, &off, 15, Act::SSlider("greet_off", 0.0, 30.0, 15));
    ui.toggle(R::new(rx, y, half, 40), "numlock", "цифры на цифровом блоке сразу", s.greet_numlock, Act::SBool("greet_numlock"));
    y += 52;
    y = title(ui, b.x, y, b.w, "проверить");
    let bw = (b.w - 12) / 3;
    ui.button(R::new(b.x, y, bw, 28), "посмотреть", "eye", Tone::Plain, false, p.installed, Act::SCycle("login_preview"));
    ui.button(R::new(b.x + bw + 6, y, bw, 28), "отдать вид сейчас", "reboot", Tone::Plain, false, p.look, Act::SCycle("login_sync"));
    ui.button(R::new(b.x + 2 * (bw + 6), y, bw, 28), "журнал", "text", Tone::Plain, false, p.installed, Act::SCycle("login_log"));
    y += 34;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "«посмотреть» — экран входа поверх стола: пароль yami или esc", t.text_faint);
}

impl App {
    pub fn login_cycle(&mut self, k: &str) -> bool {
        let s = &mut self.st.set;
        match k {
            "zenith_wall_mode" => {
                let next = match s.greet_wall_mode.as_str() {
                    "default" => "desktop",
                    "desktop" => "custom",
                    _ => "default",
                };
                s.greet_wall_mode = next.into();
                let mode_now = s.greet_wall_mode.clone();
                let custom_now = s.greet_custom_wall.clone();
                let snap = s.clone();
                self.settings_changed();
                match mode_now.as_str() {
                    "default" => zenith_restore_default(),
                    "desktop" => zenith_sync_desktop(snap),
                    "custom" => {
                        if !custom_now.is_empty() {
                            zenith_apply_custom_file(&custom_now);
                        } else {
                            spawn_zenith_wall_picker();
                        }
                    }
                    _ => {}
                }
                self.dirty(&crate::app::SKind::Modal);
                return true;
            }
            "zenith_wall_pick" => {
                spawn_zenith_wall_picker();
                return true;
            }
            "zenith_wall_reset" => {
                s.greet_wall_mode = "default".into();
                self.settings_changed();
                zenith_restore_default();
                self.dirty(&crate::app::SKind::Modal);
                return true;
            }
            "zenith_wall_sync" => {
                s.greet_wall_mode = "desktop".into();
                let snap = s.clone();
                self.settings_changed();
                zenith_sync_desktop(snap);
                self.dirty(&crate::app::SKind::Modal);
                return true;
            }
            "splash_preview" => {
                self.close_modal();
                self.start_splash();
                return true;
            }
            "greet_wall" => s.greet_wall = crate::settings::cycle(WALLS, wall_mode(s)).into(),
            "greet_users" => s.greet_users = if s.greet_users == "name" { "list" } else { "name" }.into(),
            "login_sync" => {
                std::thread::spawn(|| {
                    let _ = std::process::Command::new(yami_px::paths::self_exe()).args(["login", "sync"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
                });
                return true;
            }
            "login_preview" => {
                // вид отдаётся сразу: «посмотреть» показывает то, что сейчас в настройках
                publish(&self.st.set);
                self.close_modal();
                App::spawn(&[greet_bin().unwrap_or_else(|| GREET.into()).display().to_string(), "--demo".into()]);
                return true;
            }
            "login_log" => {
                let log = Path::new(LOG_DIR).join("greet.log");
                if log.exists() {
                    self.close_modal();
                    App::spawn(&["xdg-open".into(), log.display().to_string()]);
                }
                return true;
            }
            _ => return false,
        }
        self.settings_changed();
        true
    }

    pub fn poll_zenith_wall_pick(&mut self) {
        let picked = PICKED_ZENITH_WALL
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(path) = picked {
            self.st.set.greet_custom_wall = path.clone();
            self.st.set.greet_wall_mode = "custom".into();
            zenith_apply_custom_file(&path);
            self.settings_changed();
            self.dirty(&crate::app::SKind::Modal);
        }
    }
}

/// `yami login [sync|status|log|preview]`
pub fn cli(a: &[&str]) -> i32 {
    match a.first().copied() {
        None | Some("sync") => sync(),
        Some("status") => status(),
        Some("log") => {
            let p = Path::new(LOG_DIR).join("greet.log");
            match yami_px::paths::read_capped(&p, 1 << 20) {
                Some(b) => {
                    print!("{}", String::from_utf8_lossy(&b));
                    0
                }
                None => {
                    eprintln!("{}", crate::tf!("журнала нет: {}", "no log: {}", "sem log: {}", p.display()));
                    1
                }
            }
        }
        Some("preview") => {
            if !installed() {
                eprintln!("{}", crate::tf!("экран входа yami не установлен", "the yami login screen is not installed", "a tela de login do yami não está instalada"));
                return 1;
            }
            publish(&Settings::load());
            std::process::Command::new(greet_bin().unwrap_or_else(|| GREET.into())).arg("--demo").status().map(|s| s.code().unwrap_or(1)).unwrap_or(1)
        }
        _ => {
            eprintln!("yami login [sync|status|log|preview]");
            2
        }
    }
}

fn status() -> i32 {
    let p = probe();
    let yes = |b: bool| if b { "✓" } else { "·" };
    println!("{} yami-greet   {}", yes(p.installed), greet_bin().map(|p| p.display().to_string()).unwrap_or_else(|| "—".into()));
    let dm = match p.dm {
        Some(true) => crate::tf!("greetd — менеджер входа", "greetd is the login manager", "o greetd é o gerenciador de login"),
        Some(false) => crate::tf!("greetd не включён", "greetd is not enabled", "o greetd não está ativado"),
        None => crate::tf!("служба greetd — в твоей системе инициализации", "greetd: see your init system", "greetd: veja o seu sistema de init"),
    };
    println!("{} greetd       {dm}", yes(p.dm != Some(false)));
    println!("{} {}", yes(p.look), dir().display());
    if p.last.is_empty() {
        println!("· {}", crate::tf!("запусков ещё не было", "no start yet", "nenhuma inicialização ainda"));
    } else {
        let (when, what, good) = describe(&p.last);
        println!("{} {when}  {what}", yes(good));
    }
    println!("  {}", crate::tf!("журнал: yami login log ({}/greet.log)", "log: yami login log ({}/greet.log)", "log: yami login log ({}/greet.log)", LOG_DIR));
    i32::from(!p.installed)
}

/// выложить вид сейчас (установщик — до первого входа; шелл делает это сам при каждой смене вида).
/// Обои — под размер первого монитора niri
fn sync() -> i32 {
    if !writable() {
        eprintln!("{}", crate::tf!("экран входа yami не установлен: {} не открыта на запись", "the yami login screen is not installed: {} is not writable", "a tela de login do yami não está instalada: {} não é gravável", dir().display()));
        return 1;
    }
    let set = Settings::load();
    publish(&set);
    let (w, h) = crate::niri::request(&serde_json::json!("Outputs"))
        .and_then(|v| {
            let o = v["Ok"]["Outputs"].as_object()?.values().find_map(|o| o["logical"].as_object().cloned())?;
            Some((o.get("width")?.as_i64()? as i32, o.get("height")?.as_i64()? as i32))
        })
        .unwrap_or((1920, 1080));
    let t = yami_px::theme::Theme::new(set.accent_rgb(), set.tint, set.glass, set.lift, set.inner, set.light).apply();
    match wall_mode(&set) {
        "desktop" => {
            let job = crate::wall::Job::new(&set, &t, w, h, crate::wall::own(&set));
            let key = job.key();
            if let (Some(img), _) = crate::wall::prepare(&job) {
                wall(&img, &key);
            }
        }
        "pixel" => wall_other(Some(crate::wall::Job::new(&set, &t, w, h, None))),
        _ => wall_other(None),
    }
    println!("{}", dir().display());
    0
}
