// Игры: правила niri для игровых окон (на весь экран, VRR, разрывы на yami-niri, кеш шейдеров)
// и игровой режим шелла: пока игра (или любое окно на весь экран) в фокусе — уведомления
// молча уходят в историю, а профиль питания — «производительность»; после — как было.

use crate::app::{App, State};
use crate::gfx::R;
use crate::settings::title;
use crate::ui::{Act, Ui};

/// app-id игр по умолчанию (Steam/Proton, gamescope) — как регулярки niri
const GAME_IDS: &[&str] = &["^steam_app_", "^gamescope$"];

/// свои app-id из настроек: через запятую или пробел; `osu!` — точно, `minecraft*` — начало
fn user_ids(s: &str) -> Vec<String> {
    s.split([',', ' ']).map(|x| x.trim()).filter(|x| !x.is_empty()).map(String::from).collect()
}

pub(crate) fn regex_escape(s: &str) -> String {
    s.chars().map(|c| if r"\.+*?()|[]{}^$#".contains(c) { format!("\\{c}") } else { c.to_string() }).collect()
}

/// app-id из поля настроек → регулярки для правил niri: «steam*» — все app-id с этим началом,
/// остальное — буквально. Одна «*» легла бы на все окна — пропускается
pub(crate) fn id_regexes(s: &str) -> Vec<String> {
    user_ids(s)
        .iter()
        .filter_map(|u| match u.strip_suffix('*') {
            Some("") => None,
            Some(p) => Some(format!("^{}", regex_escape(p))),
            None => Some(format!("^{}$", regex_escape(u))),
        })
        .collect()
}

/// это игра? (по app-id)
pub fn is_game(set: &crate::config::Settings, app_id: &str) -> bool {
    app_id.starts_with("steam_app_")
        || app_id == "gamescope"
        || user_ids(&set.game_apps).iter().any(|u| match u.strip_suffix('*') {
            Some(p) => !p.is_empty() && app_id.starts_with(p),
            None => app_id == u,
        })
}

/// часть rules.kdl: правило игровых окон и кеш шейдеров
pub fn kdl(set: &crate::config::Settings, yami: bool, l: &mut Vec<String>) {
    let tearing = set.game_tearing && yami;
    // скруглённые углы обрезали бы угол картинки и интерфейса игры
    let square = set.num("win_radius") > 0;
    if set.game_fullscreen || set.game_vrr || tearing || square {
        l.push("// games (settings → games)".into());
        l.push("window-rule {".into());
        for id in GAME_IDS {
            l.push(format!("    match app-id=r#\"{id}\"#"));
        }
        for re in id_regexes(&set.game_apps) {
            l.push(format!("    match app-id=r#\"{re}\"#"));
        }
        if set.game_fullscreen {
            l.push("    open-fullscreen true".into());
        }
        if set.game_vrr {
            // VRR, когда игра на экране и у монитора variable-refresh-rate on-demand=true
            l.push("    variable-refresh-rate true".into());
        }
        if tearing {
            // yami-niri: кадр — сразу, без ожидания vblank (меньше задержка, возможны разрывы)
            l.push("    allow-tearing true".into());
        }
        if square {
            l.push("    geometry-corner-radius 0".into());
        }
        l.push("    border { off; }".into());
        l.push("}".into());
        l.push(String::new());
    }
    let mut env: Vec<String> = vec![];
    if set.game_cache {
        // кеш шейдеров побольше и без чистки: меньше фризов при первом запуске сцены
        env.push("    __GL_SHADER_DISK_CACHE_SIZE \"12000000000\"".into());
        env.push("    __GL_SHADER_DISK_CACHE_SKIP_CLEANUP \"1\"".into());
        env.push("    MESA_SHADER_CACHE_MAX_SIZE \"12G\"".into());
    }
    crate::gameboost::env_kdl(set, &mut env);
    append_igpu_kdl_env(&mut env);
    if !env.is_empty() {
        l.push("environment {".into());
        l.append(&mut env);
        l.push("}".into());
        l.push(String::new());
    }
}

/// игровой режим шелла
#[derive(Default)]
pub struct GameMode {
    /// сейчас в фокусе игра / окно на весь экран
    pub game: bool,
    pub manual: bool,
    pub fullscreen: bool,
    /// профиль до игры (чтобы вернуть)
    pub prof_before: Option<String>,
    /// игра в фокусе у GameMode (gameboost.rs)
    pub boost: crate::gameboost::Boost,
}

impl App {
    /// после событий niri: что в фокусе — игра, на весь экран?
    pub fn game_sync(&mut self) {
        let (game, full, pid) = match self.st.niri.focused_win() {
            Some(w) => {
                let out = w.ws.and_then(|i| self.st.niri.ws.iter().find(|x| x.id == i)).map(|x| x.output.clone()).unwrap_or_default();
                let (ow, oh) = self.output_size(&out);
                let full = w.layout.size.0 >= ow as f64 && w.layout.size.1 >= oh as f64;
                let game = is_game(&self.st.set, &w.app_id);
                (game, full, if game { w.pid } else { None })
            }
            None => (false, false, None),
        };
        crate::gameboost::focus(&self.st.set, &mut self.st.game.boost, pid);
        let was = std::mem::replace(&mut self.st.game.fullscreen, full);
        if was && !full {
            // вышли из полноэкранного: накопившееся под ним — нарисовать
            self.flush();
        }
        let gm = &mut self.st.game;
        if game == gm.game {
            return;
        }
        gm.game = game;
        if !self.st.set.game_profile || !self.st.prof.present {
            return;
        }
        if game {
            if self.st.prof.active != "performance" && self.st.prof.list.iter().any(|p| p == "performance") {
                self.st.game.prof_before = Some(self.st.prof.active.clone());
                self.prof_set("performance".into());
            }
        } else if !self.st.game.manual {
            if let Some(p) = self.st.game.prof_before.take() {
                self.prof_set(p);
            }
        }
    }

    /// уведомления сейчас только в историю: «не беспокоить» или игра на весь экран
    pub fn quiet(&self) -> bool {
        self.st.set.dnd || self.st.game.manual || (self.st.set.game_dnd && (self.st.game.game || self.st.game.fullscreen))
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let p = &st.game_probe;
    let half = (b.w - 20) / 2;
    let (l, r) = (b.x, b.x + half + 20);
    // окна игр: как их открывает niri
    let mut y = title(ui, b.x, b.y, b.w, "игровые окна");
    ui.toggle(R::new(l, y, half, 40), "сразу на весь экран", "Steam, gamescope и свои ниже", s.game_fullscreen, Act::SBool("game_fullscreen"));
    ui.toggle(R::new(r, y, half, 40), "VRR в играх", "экраны → VRR «в играх»", s.game_vrr, Act::SBool("game_vrr"));
    y += 46;
    let hint = if st.niri.yami { "меньше задержка, возможны разрывы" } else { "нужен yami-niri (наш форк)" };
    ui.toggle(R::new(l, y, half, 40), "разрывы (tearing)", hint, s.game_tearing, Act::SBool("game_tearing"));
    y += 46;
    // свои игры: какие ещё окна считать играми
    let focused = st.field_focus == Some("game_apps");
    ui.field(R::new(b.x, y, b.w - 130, 26), &st.game_field, "свои игры: app-id через запятую, osu!, minecraft*", focused, false, Act::SField("game_apps"));
    ui.button(R::new(b.right() - 120, y, 120, 26), "применить", "check", crate::ui::Tone::Plain, false, true, Act::SCycle("game_apply"));
    y += 30;
    y += ui.wrap(crate::font::PX, R::new(b.x, y, b.w, 40), "app-id окна видно в «niri msg windows». * в конце — по началу имени.", t.text_faint, 2) + 10;
    // пока игра в фокусе — и обратно после
    y = title(ui, b.x, y, b.w, "пока играешь");
    ui.toggle(R::new(l, y, half, 40), "не беспокоить", "уведомления — молча в историю", s.game_dnd, Act::SBool("game_dnd"));
    let ph = if st.prof.present { "потом — как было" } else { "нет power-profiles-daemon" };
    ui.toggle(R::new(r, y, half, 40), "профиль «производительность»", ph, s.game_profile, Act::SBool("game_profile"));
    y += 46;
    let gm = if p.gamemode { "игра в фокусе — сама" } else { "нет gamemoded" };
    ui.toggle(R::new(l, y, half, 40), "GameMode", gm, s.game_gamemode, Act::SBool("game_gamemode"));
    y += 52;
    // переменные окружения: действуют со следующего входа
    y = title(ui, b.x, y, b.w, "Proton и драйвер (со следующего входа)");
    let nt = if p.ntsync { "PROTON_USE_NTSYNC=1" } else { "нет /dev/ntsync" };
    ui.toggle(R::new(l, y, half, 40), "ntsync для Proton", nt, s.game_ntsync, Act::SBool("game_ntsync"));
    ui.toggle(R::new(r, y, half, 40), "большой кеш шейдеров", "меньше фризов в новых сценах", s.game_cache, Act::SBool("game_cache"));
}

// ── 3-Mode GPU Manager: Smart Auto (Desktop 0W iGPU, Launchers pick GPU, 3D/Games RTX), Intel (0W), NVIDIA (RTX) ──
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

const MODE_AUTO: u8 = 0;
const MODE_INTEL: u8 = 1;
const MODE_NVIDIA: u8 = 2;

static GPU_MODE_ATOMIC: AtomicU8 = AtomicU8::new(MODE_AUTO);
static EXTRA_GAME_APPS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn extra_game_apps() -> &'static Mutex<Vec<String>> {
    EXTRA_GAME_APPS.get_or_init(|| Mutex::new(Vec::new()))
}

fn sync_extra_game_apps(raw: &str) {
    let list: Vec<String> = raw
        .split([',', ' '])
        .map(|s| s.trim().trim_end_matches('*').to_lowercase())
        .filter(|s| s.len() >= 2)
        .collect();
    if let Ok(mut g) = extra_game_apps().lock() {
        *g = list;
    }
}

fn mode_to_u8(m: &str) -> u8 {
    match m {
        "intel" => MODE_INTEL,
        "nvidia" => MODE_NVIDIA,
        _ => MODE_AUTO,
    }
}

#[allow(dead_code)]
pub fn gpu_mode_str() -> &'static str {
    match GPU_MODE_ATOMIC.load(Ordering::Relaxed) {
        MODE_INTEL => "intel",
        MODE_NVIDIA => "nvidia",
        _ => "auto",
    }
}

struct GpuWakeHold {
    child: Option<Child>,
    _inhibit: Option<zbus::zvariant::OwnedFd>,
    pci_dir: Option<PathBuf>,
    wrote_power_ctrl: bool,
}

static GPU_HOLD: OnceLock<Mutex<Option<GpuWakeHold>>> = OnceLock::new();

fn gpu_hold() -> &'static Mutex<Option<GpuWakeHold>> {
    GPU_HOLD.get_or_init(|| Mutex::new(None))
}

/// Fast lock-free check: true when explicit NVIDIA Mode is active.
#[allow(dead_code)]
pub fn is_manual_active() -> bool {
    GPU_MODE_ATOMIC.load(Ordering::Relaxed) == MODE_NVIDIA
}

fn intel_vk_icds() -> String {
    let mut out = Vec::new();
    for p in [
        "/usr/share/vulkan/icd.d/intel_icd.x86_64.json",
        "/usr/share/vulkan/icd.d/intel_icd.i686.json",
    ] {
        if Path::new(p).exists() {
            out.push(p);
        }
    }
    out.join(":")
}

fn nvidia_vk_icds() -> String {
    let mut out = Vec::new();
    for p in [
        "/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json",
        "/usr/share/vulkan/icd.d/nvidia_icd.i686.json",
    ] {
        if Path::new(p).exists() {
            out.push(p);
        }
    }
    if out.is_empty() && Path::new("/usr/share/vulkan/icd.d/nvidia_icd.json").exists() {
        out.push("/usr/share/vulkan/icd.d/nvidia_icd.json");
    }
    out.join(":")
}

fn find_intel_pci_id() -> String {
    if let Ok(rd) = std::fs::read_dir("/sys/bus/pci/devices") {
        for ent in rd.flatten() {
            let p = ent.path();
            let vend = std::fs::read_to_string(p.join("vendor")).unwrap_or_default();
            let cls = std::fs::read_to_string(p.join("class")).unwrap_or_default();
            if vend.trim().eq_ignore_ascii_case("0x8086")
                && (cls.trim().starts_with("0x0300") || cls.trim().starts_with("0x0302"))
            {
                let dev = std::fs::read_to_string(p.join("device"))
                    .unwrap_or_default()
                    .trim()
                    .trim_start_matches("0x")
                    .to_lowercase();
                if !dev.is_empty() {
                    return format!("8086:{dev}!");
                }
            }
        }
    }
    "8086:a7a8!".to_string()
}

/// Appends Intel-only default environment lines into `~/.config/yami/niri/rules.kdl` on hybrid
/// Intel+NVIDIA systems so basic desktop apps and daemons never probe the dGPU.
fn append_igpu_kdl_env(env: &mut Vec<String>) {
    if find_nvidia_pci().is_none() {
        return;
    }
    let intel_id = find_intel_pci_id();
    env.push(format!("    MESA_VK_DEVICE_SELECT \"{intel_id}\""));
    let icds = intel_vk_icds();
    if !icds.is_empty() {
        env.push(format!("    VK_DRIVER_FILES \"{icds}\""));
        env.push(format!("    VK_ICD_FILENAMES \"{icds}\""));
    }
    let mesa_egl = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
    if Path::new(mesa_egl).exists() {
        env.push(format!("    __EGL_VENDOR_LIBRARY_FILENAMES \"{mesa_egl}\""));
    }
    env.push("    __GLX_VENDOR_LIBRARY_NAME \"mesa\"".into());
}

/// Core desktop & 2D apps that stay strictly locked on Intel iGPU (0W D3cold) unless launched
/// explicitly via Dock -> "Run on NVIDIA".
fn is_igpu_locked(argv: &[String]) -> bool {
    let bin = argv[0]
        .rsplit('/')
        .next()
        .unwrap_or(&argv[0])
        .to_lowercase();
    if bin.starts_with("yami-")
        || matches!(
            bin.as_str(),
            "krita" | "helium" | "zen" | "zen-bin" | "firefox" | "chromium" | "google-chrome"
                | "brave" | "ghostty" | "kitty" | "alacritty" | "foot" | "wezterm" | "sonora"
                | "systemctl" | "pavucontrol" | "nm-connection-editor" | "blueman-manager"
                | "xdg-open" | "sh" | "bash" | "fish" | "zsh" | "plasma-systemmonitor"
        )
    {
        return true;
    }
    let joined = argv.join(" ").to_lowercase();
    joined.contains("krita") || joined.contains("/opt/helium/")
}

/// Game launchers with their own built-in GPU selector (Irori, Lutris, Heroic, Steam, Bottles, etc.).
/// In `Auto` mode these receive a soft Intel default (`apply_launcher_auto_env`, without
/// `VK_DRIVER_FILES` / `50_mesa.json`) so choosing dGPU or iGPU inside the launcher works natively.
fn is_hybrid_launcher(argv: &[String]) -> bool {
    let bin = argv[0]
        .rsplit('/')
        .next()
        .unwrap_or(&argv[0])
        .to_lowercase();
    let joined = argv.join(" ").to_lowercase();
    const LAUNCHERS: &[&str] = &[
        "irori",
        "lutris",
        "heroic",
        "bottles",
        "steam",
        "prismlauncher",
        "polymc",
        "multimc",
        "cartridges",
        "faugus",
        "minigalaxy",
        "rare",
    ];
    LAUNCHERS.iter().any(|k| bin.contains(k) || joined.contains(k))
}

/// Standalone games, emulators, and heavy 3D apps that should automatically wake and render on
/// the NVIDIA RTX dGPU in `Auto` mode (and let RTX sleep back to D3cold 0W once closed).
fn is_auto_nvidia_app(argv: &[String], desktop_prefers_dgpu: bool) -> bool {
    if desktop_prefers_dgpu {
        return true;
    }
    let bin = argv[0]
        .rsplit('/')
        .next()
        .unwrap_or(&argv[0])
        .to_lowercase();
    let joined = argv.join(" ").to_lowercase();
    const TARGETS: &[&str] = &[
        "blender",
        "godot",
        "unityhub",
        "unreal",
        "minecraft",
        "gamescope",
        "gamemoderun",
        "mangohud",
        "proton",
        "wine",
        "umu-run",
        "retroarch",
        "rpcs3",
        "ryujinx",
        "dolphin-emu",
        "pcsx2",
        "cemu",
        "duckstation",
        "ppsspp",
        "shadps4",
        "azahar",
        "citron",
        "eden",
        "suyu",
        "yuzu",
        "osu!",
        "osu-lazer",
        "sober",
        "vinegar",
        ".exe",
    ];
    if TARGETS.iter().any(|k| bin.contains(k) || joined.contains(k)) {
        return true;
    }
    if let Ok(extra) = extra_game_apps().lock() {
        if extra.iter().any(|k| bin.contains(k) || joined.contains(k)) {
            return true;
        }
    }
    false
}

#[allow(dead_code)]
pub fn should_use_nvidia_app(argv: &[String], desktop_prefers_dgpu: bool) -> bool {
    if argv.is_empty() || is_hybrid_launcher(argv) || is_igpu_locked(argv) {
        return GPU_MODE_ATOMIC.load(Ordering::Relaxed) == MODE_NVIDIA
            && !argv.is_empty()
            && !is_igpu_locked(argv);
    }
    match GPU_MODE_ATOMIC.load(Ordering::Relaxed) {
        MODE_INTEL => false,
        MODE_NVIDIA => true,
        _ => is_auto_nvidia_app(argv, desktop_prefers_dgpu),
    }
}

#[allow(dead_code)]
pub fn should_use_nvidia(argv: &[String]) -> bool {
    should_use_nvidia_app(argv, false)
}

/// Smart GPU routing for every app spawned by `yami-shell`:
/// - Game launchers (`irori`, `steam`, `lutris`, `heroic`, etc.):
///     * `Auto` -> soft Intel default (`apply_launcher_auto_env`) so built-in GPU pickers work natively.
///     * `Intel` -> strict Intel lock (`apply_intel_env`).
///     * `NVIDIA` -> full NVIDIA PRIME offload (`apply_nvidia_env`).
/// - Core desktop & 2D apps (`helium`, `zen`, `krita`, `sonora`, terminals, `yami-*`):
///     * Always strict Intel lock (`apply_intel_env`, 0W D3cold) unless Dock -> "Run on NVIDIA".
/// - Everything else (standalone games, emulators, `.desktop` `PrefersNonDefaultGPU=true` /
///   `Categories=Game`, Blender, Kdenlive, utilities):
///     * `NVIDIA` -> full NVIDIA PRIME offload.
///     * `Intel` -> strict Intel lock (0W).
///     * `Auto` -> NVIDIA PRIME offload for standalone games / emulators / 3D / `PrefersNonDefaultGPU`
///       / Settings->Games; strict Intel lock (0W) for regular apps like Kdenlive UI (CUDA/NVENC still
///       wakes RTX on demand during export).
pub fn apply_spawn_gpu_env(cmd: &mut Command, argv: &[String], desktop_prefers_dgpu: bool) {
    if argv.is_empty() {
        apply_intel_env(cmd);
        return;
    }
    let mode = GPU_MODE_ATOMIC.load(Ordering::Relaxed);
    if is_hybrid_launcher(argv) {
        match mode {
            MODE_NVIDIA => apply_nvidia_env(cmd),
            MODE_INTEL => apply_intel_env(cmd),
            _ => apply_launcher_auto_env(cmd),
        }
        return;
    }
    if is_igpu_locked(argv) {
        apply_intel_env(cmd);
        return;
    }
    match mode {
        MODE_NVIDIA => apply_nvidia_env(cmd),
        MODE_INTEL => apply_intel_env(cmd),
        _ => {
            if is_auto_nvidia_app(argv, desktop_prefers_dgpu) {
                apply_nvidia_env(cmd);
            } else {
                apply_intel_env(cmd);
            }
        }
    }
}

/// Soft Intel default for game launchers in `Auto` mode: launcher UI defaults to Intel via
/// `MESA_VK_DEVICE_SELECT`, while `VK_DRIVER_FILES` / `VK_ICD_FILENAMES` / `50_mesa.json` are
/// cleared so selecting RTX 5050 or Intel inside Irori / Lutris / Heroic / Steam works natively.
pub fn apply_launcher_auto_env(cmd: &mut Command) {
    for k in [
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
        "__EGL_VENDOR_LIBRARY_FILENAMES",
        "__NV_PRIME_RENDER_OFFLOAD",
        "__NV_PRIME_RENDER_OFFLOAD_PROVIDER",
        "__VK_LAYER_NV_optimus",
        "NV_PRIME_RENDER_OFFLOAD",
        "DRI_PRIME",
        "VK_LOADER_DRIVERS_DISABLE",
        "CUDA_VISIBLE_DEVICES",
        "DXVK_FILTER_DEVICE_NAME",
        "VKD3D_FILTER_DEVICE_NAME",
        "WLR_DRM_DEVICES",
        "AQ_DRM_DEVICES",
            "PROTON_DISABLE_NVAPI",
        "DXVK_ENABLE_NVAPI",
        "PROTON_HIDE_NVIDIA_GPU",
        "APPIMAGE_EXTRACT_AND_RUN",
        "PROTON_ENABLE_NVAPI",
        "__GL_THREADED_OPTIMIZATIONS",
] {
        cmd.env_remove(k);
    }
    cmd.env_remove("MESA_VK_DEVICE_SELECT").env_remove("MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE").env_remove("__GLX_VENDOR_LIBRARY_NAME");
}

/// Strict Intel iGPU isolation (prevents Vulkan/EGL/GLX probes from waking RTX from D3cold).
pub fn apply_intel_env(cmd: &mut Command) {
    for k in [
        "__NV_PRIME_RENDER_OFFLOAD",
        "__NV_PRIME_RENDER_OFFLOAD_PROVIDER",
        "__VK_LAYER_NV_optimus",
        "NV_PRIME_RENDER_OFFLOAD",
        "DRI_PRIME",
            "PROTON_ENABLE_NVAPI",
        "__GL_THREADED_OPTIMIZATIONS",
] {
        cmd.env_remove(k);
    }
    let icds = intel_vk_icds();
    if !icds.is_empty() {
        cmd.env("VK_DRIVER_FILES", &icds)
            .env("VK_ICD_FILENAMES", &icds);
    }
    cmd.env("MESA_VK_DEVICE_SELECT", find_intel_pci_id())
        .env("__GLX_VENDOR_LIBRARY_NAME", "mesa")
        .env("VK_LOADER_DRIVERS_DISABLE", "*nvidia*")
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("DXVK_FILTER_DEVICE_NAME", "Intel")
        .env("VKD3D_FILTER_DEVICE_NAME", "Intel")
        .env("PROTON_DISABLE_NVAPI", "1")
        .env("DXVK_ENABLE_NVAPI", "0")
        .env("PROTON_HIDE_NVIDIA_GPU", "1");
    let mesa_egl = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
    if Path::new(mesa_egl).exists() {
        cmd.env("__EGL_VENDOR_LIBRARY_FILENAMES", mesa_egl);
    }
}

/// Full NVIDIA PRIME render offload + NVIDIA Vulkan ICD + NVIDIA EGL for games, emulators & 3D apps.
pub fn apply_nvidia_env(cmd: &mut Command) {
    for k in [
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "MESA_VK_DEVICE_SELECT",
        "MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE",
        "__EGL_VENDOR_LIBRARY_FILENAMES",
        "DRI_PRIME",
        "VK_LOADER_DRIVERS_DISABLE",
        "CUDA_VISIBLE_DEVICES",
        "DXVK_FILTER_DEVICE_NAME",
        "VKD3D_FILTER_DEVICE_NAME",
        "WLR_DRM_DEVICES",
        "AQ_DRM_DEVICES",
            "PROTON_DISABLE_NVAPI",
        "DXVK_ENABLE_NVAPI",
        "PROTON_HIDE_NVIDIA_GPU",
        "APPIMAGE_EXTRACT_AND_RUN",
] {
        cmd.env_remove(k);
    }
    cmd.env("__NV_PRIME_RENDER_OFFLOAD", "1")
        .env("__NV_PRIME_RENDER_OFFLOAD_PROVIDER", "NVIDIA-G0")
        .env("__GLX_VENDOR_LIBRARY_NAME", "nvidia")
        .env("__VK_LAYER_NV_optimus", "NVIDIA_only")
        .env("NV_PRIME_RENDER_OFFLOAD", "1")
        .env("__GL_SHADER_DISK_CACHE", "1")
        .env("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP", "1")
        .env("__GL_SHADER_DISK_CACHE_SIZE", "10737418240")
        .env("__GL_THREADED_OPTIMIZATIONS", "1")
        .env("PROTON_ENABLE_NVAPI", "1")
        .env("DXVK_ENABLE_NVAPI", "1");

    let nv_icds = nvidia_vk_icds();
    if !nv_icds.is_empty() {
        cmd.env("VK_DRIVER_FILES", &nv_icds)
            .env("VK_ICD_FILENAMES", &nv_icds);
    }
    let nv_egl = "/usr/share/glvnd/egl_vendor.d/10_nvidia.json";
    if Path::new(nv_egl).exists() {
        cmd.env("__EGL_VENDOR_LIBRARY_FILENAMES", nv_egl);
    }
}

static BWRAP_SYSFS_OK: OnceLock<bool> = OnceLock::new();

fn find_bwrap_bin() -> Option<String> {
    if Path::new("/usr/bin/bwrap").is_file() {
        return Some("/usr/bin/bwrap".to_string());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join("bwrap");
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

fn effective_exec_bin(argv: &[String]) -> String {
    let mut i = 0;
    while i < argv.len() {
        let base = argv[i]
            .rsplit('/')
            .next()
            .unwrap_or(&argv[i])
            .to_ascii_lowercase();
        if base == "env" {
            i += 1;
            while i < argv.len() {
                let tok = &argv[i];
                if tok == "-u" || tok == "--unset" || tok == "-C" || tok == "--chdir" {
                    i += 2;
                } else if tok.starts_with('-') || tok.contains('=') {
                    i += 1;
                } else {
                    break;
                }
            }
            continue;
        }
        return base;
    }
    String::new()
}

/// Apps that must stay unwrapped in `Intel` mode (terminals need setuid `sudo`/`pkexec`;
/// Flatpak creates its own nested `bwrap` namespace; system utilities stay native).
fn is_bwrap_excluded(argv: &[String]) -> bool {
    if argv.is_empty() {
        return true;
    }
    let bin = effective_exec_bin(argv);
    if bin.is_empty() || bin.starts_with("yami-") {
        return true;
    }
    if matches!(
        bin.as_str(),
        "bwrap"
            | "flatpak"
            | "sudo"
            | "pkexec"
            | "systemctl"
            | "niri"
            | "xdg-open"
            | "blueman-manager"
            | "nm-connection-editor"
            | "pavucontrol"
            | "plasma-systemmonitor"
            | "ghostty"
            | "kitty"
            | "alacritty"
            | "foot"
            | "wezterm"
            | "konsole"
            | "xterm"
            | "gnome-terminal"
            | "ptyxis"
            | "tilix"
            | "terminator"
            | "st"
            | "urxvt"
    ) {
        return true;
    }
    if matches!(bin.as_str(), "sh" | "bash" | "fish" | "zsh" | "nu" | "dash") {
        if argv.len() <= 1 {
            return true;
        }
        let joined = argv.join(" ").to_ascii_lowercase();
        if ["sudo", "pkexec", "flatpak", "systemctl", "bwrap"]
            .iter()
            .any(|k| joined.contains(k))
        {
            return true;
        }
    }
    false
}

/// Native Rust `bwrap` NVIDIA cloak for strict `Intel` mode (`D3cold · 0W`).
/// Hides `/dev/nvidia*`, NVIDIA DRM nodes, NVIDIA Vulkan/EGL ICD manifests, and the NVIDIA PCI
/// sysfs directory from GUI apps and game launchers so probing or per-game overrides cannot wake
/// the dGPU. Returns `None` in `Auto`/`NVIDIA` modes, on excluded apps, or if `bwrap` is absent.
fn find_gamemoderun_bin() -> Option<String> {
    if Path::new("/usr/bin/gamemoderun").is_file() {
        return Some("/usr/bin/gamemoderun".to_string());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join("gamemoderun");
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

/// Syncs Fedora `power-profiles-daemon` (`intel_pstate` + ACPI `platform_profile`)
/// whenever the active GPU mode changes:
/// - `NVIDIA` (Beast) -> `performance` (full fan curve, CPU turbo & RTX TGP)
/// - `Auto`           -> `balanced`
/// - `Intel`          -> `power-saver` (quiet fans, low watts, D3cold)
fn apply_mode_power_profile(mode: u8) {
    let profile = match mode {
        MODE_NVIDIA => "performance",
        MODE_INTEL => "power-saver",
        _ => "balanced",
    };
    let _ = std::thread::spawn(move || {
        let _ = Command::new("powerprofilesctl")
            .args(["set", profile])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// Wraps NVIDIA-offloaded games/apps (and game launchers in `NVIDIA` Beast mode) with
/// `gamemoderun` when installed. Keeps light 2D/iGPU-locked apps, terminals, shells,
/// Flatpak, and all `Intel`-mode launches unwrapped.
pub fn build_nvidia_beast_argv(argv: &[String], desktop_prefers_dgpu: bool) -> Option<Vec<String>> {
    let mode = GPU_MODE_ATOMIC.load(Ordering::Relaxed);
    if mode == MODE_INTEL || argv.is_empty() || is_bwrap_excluded(argv) || is_igpu_locked(argv) {
        return None;
    }
    if effective_exec_bin(argv) == "gamemoderun" {
        return None;
    }
    let should_boost = match mode {
        MODE_NVIDIA => true,
        _ => should_use_nvidia_app(argv, desktop_prefers_dgpu),
    };
    if !should_boost {
        return None;
    }
    let gm = find_gamemoderun_bin()?;
    let mut out = Vec::with_capacity(argv.len() + 1);
    out.push(gm);
    out.extend(argv.iter().cloned());
    Some(out)
}

pub fn build_intel_cloak_argv(argv: &[String]) -> Option<Vec<String>> {
    if GPU_MODE_ATOMIC.load(Ordering::Relaxed) != MODE_INTEL || is_bwrap_excluded(argv) {
        return None;
    }
    let nv_pci = find_nvidia_pci()?;
    let bwrap = find_bwrap_bin()?;

    let base_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let blk = base_dir.join("yami-nv-block");
    let emp = base_dir.join("yami-nv-empty");
    if !blk.exists() {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(&blk);
    }
    let _ = std::fs::create_dir_all(&emp);
    if !blk.exists() || !emp.is_dir() {
        return None;
    }

    let blk_s = blk.to_string_lossy().into_owned();
    let emp_s = emp.to_string_lossy().into_owned();

    let mut out = vec![
        bwrap.clone(),
        "--dev-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
    ];

    // 1. Hide /dev/nvidia* device nodes
    if let Ok(rd) = std::fs::read_dir("/dev") {
        let mut nv_devs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("nvidia"))
                    .unwrap_or(false)
            })
            .collect();
        nv_devs.sort();
        for p in nv_devs {
            let src = if p.is_dir() { &emp_s } else { &blk_s };
            out.push("--ro-bind".to_string());
            out.push(src.clone());
            out.push(p.to_string_lossy().into_owned());
        }
    }

    // 2. Hide NVIDIA DRM card* / renderD* nodes under /dev/dri
    let drm_dir = nv_pci.join("drm");
    if let Ok(rd) = std::fs::read_dir(&drm_dir) {
        let mut nodes: Vec<PathBuf> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let dev_node = Path::new("/dev/dri").join(name);
                if dev_node.exists() {
                    Some(dev_node)
                } else {
                    None
                }
            })
            .collect();
        nodes.sort();
        for node in nodes {
            out.push("--ro-bind".to_string());
            out.push(blk_s.clone());
            out.push(node.to_string_lossy().into_owned());
        }
    }

    // 3. Hide NVIDIA Vulkan ICD and GLVND EGL vendor manifests
    for dir in [
        "/usr/share/vulkan/icd.d",
        "/usr/share/glvnd/egl_vendor.d",
    ] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut manifests: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| {
                            let low = n.to_ascii_lowercase();
                            low.contains("nvidia") && low.ends_with(".json")
                        })
                        .unwrap_or(false)
                })
                .collect();
            manifests.sort();
            for m in manifests {
                out.push("--ro-bind".to_string());
                out.push(blk_s.clone());
                out.push(m.to_string_lossy().into_owned());
            }
        }
    }

    // 4. Hide NVIDIA PCI sysfs directory (probed once and cached for zero launch overhead)
    if let Ok(real_pci) = std::fs::canonicalize(&nv_pci) {
        let real_pci_s = real_pci.to_string_lossy().into_owned();
        let ok = *BWRAP_SYSFS_OK.get_or_init(|| {
            Command::new(&bwrap)
                .args(["--dev-bind", "/", "/", "--ro-bind", &emp_s, &real_pci_s, "true"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        });
        if ok {
            out.push("--ro-bind".to_string());
            out.push(emp_s);
            out.push(real_pci_s);
        }
    }

    out.push("--".to_string());
    out.extend(argv.iter().cloned());
    Some(out)
}

fn find_nvidia_pci() -> Option<PathBuf> {
    if let Ok(rd) = std::fs::read_dir("/sys/bus/pci/devices") {
        for ent in rd.flatten() {
            let p = ent.path();
            let vend = std::fs::read_to_string(p.join("vendor")).unwrap_or_default();
            let cls = std::fs::read_to_string(p.join("class")).unwrap_or_default();
            if vend.trim().eq_ignore_ascii_case("0x10de")
                && (cls.trim().starts_with("0x0300") || cls.trim().starts_with("0x0302"))
            {
                return Some(p);
            }
        }
    }
    None
}

fn acquire_game_inhibit() -> Option<zbus::zvariant::OwnedFd> {
    let c = crate::net::system()?;
    let p = zbus::blocking::Proxy::new(
        &c,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .ok()?;
    let m = p
        .call_method("Inhibit", &("idle", "yami", "nvidia mode", "block"))
        .ok()?;
    m.body().deserialize::<zbus::zvariant::OwnedFd>().ok()
}

fn spawn_gpu_keeper() -> Option<Child> {
    let py = r#"
import ctypes, signal, subprocess, sys, time
stop = False
def _h(_s, _f):
    global stop
    stop = True
    sys.exit(0)
signal.signal(signal.SIGTERM, _h)
signal.signal(signal.SIGINT, _h)
held = False
for libname in ("libcuda.so.1", "libcuda.so"):
    try:
        cu = ctypes.CDLL(libname)
        if cu.cuInit(0) == 0:
            dev = ctypes.c_int(0)
            ctx = ctypes.c_void_p()
            if cu.cuDeviceGet(ctypes.byref(dev), 0) == 0 and cu.cuCtxCreate_v2(ctypes.byref(ctx), 0, dev) == 0:
                held = True
                break
    except Exception:
        pass
if held:
    while not stop:
        signal.pause()
else:
    while not stop:
        subprocess.run(["nvidia-smi", "-L"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(2.5)
"#;
    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg(py)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_nvidia_env(&mut cmd);
    crate::proc::owned(&mut cmd).spawn().ok()
}

/// Zero-wakeup sysfs check: true if the NVIDIA dGPU is currently in D0 (`active`).
pub fn gpu_is_awake() -> bool {
    let Some(dir) = find_nvidia_pci() else { return false };
    std::fs::read_to_string(dir.join("power/runtime_status"))
        .map(|s| s.trim() == "active")
        .unwrap_or(false)
}

pub fn set_gpu_awake(on: bool) {
    let mut slot = gpu_hold().lock().unwrap();
    if !on {
        if let Some(mut h) = slot.take() {
            if let Some(mut ch) = h.child.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
            if h.wrote_power_ctrl {
                if let Some(dir) = h.pci_dir {
                    let _ = std::fs::write(dir.join("power/control"), "auto");
                }
            }
            drop(h._inhibit);
        } else if let Some(dir) = find_nvidia_pci() {
            let _ = std::fs::write(dir.join("power/control"), "auto");
        }
        return;
    }

    let pci_dir = find_nvidia_pci();
    let mut wrote_power_ctrl = false;
    if let Some(ref dir) = pci_dir {
        if std::fs::write(dir.join("power/control"), "on").is_ok() {
            wrote_power_ctrl = true;
        }
    }

    let child = if wrote_power_ctrl { None } else { spawn_gpu_keeper() };
    let inhibit = acquire_game_inhibit();

    *slot = Some(GpuWakeHold {
        child,
        _inhibit: inhibit,
        pci_dir,
        wrote_power_ctrl,
    });
}

pub fn keep_gpu_awake_tick(active: bool) {
    if !active {
        return;
    }
    let mut slot = gpu_hold().lock().unwrap();
    let Some(h) = slot.as_mut() else { return };
    if h.wrote_power_ctrl {
        return;
    }
    let dead = h
        .child
        .as_mut()
        .map(|c| c.try_wait().ok().flatten().is_some())
        .unwrap_or(true);
    if dead {
        h.child = spawn_gpu_keeper();
    }
}

impl App {
    /// Restore saved GPU mode (`auto` / `intel` / `nvidia`) silently at shell startup.
    pub fn init_gpu_mode_startup(&mut self) {
        let m = self.st.set.gpu_mode.clone();
        self.set_gpu_mode(&m, false);
        crate::btauto::init_startup();
    }

    pub fn set_gpu_mode(&mut self, mode: &str, toast: bool) {
        let norm = match mode {
            "intel" => "intel",
            "nvidia" => "nvidia",
            _ => "auto",
        };
        sync_extra_game_apps(&self.st.set.game_apps);
        let prev_mode = self.st.set.gpu_mode.clone();
        let changed = prev_mode != norm;
        self.st.set.gpu_mode = norm.to_string();
        { let __yami_mode = mode_to_u8(norm); if GPU_MODE_ATOMIC.swap(__yami_mode, Ordering::Relaxed) != __yami_mode { apply_mode_power_profile(__yami_mode); } };

        let nv = norm == "nvidia";
        self.st.game.manual = nv;
        set_gpu_awake(nv);

        if nv {
            if self.st.prof.present
                && self.st.prof.active != "performance"
                && self.st.prof.list.iter().any(|p| p == "performance")
            {
                if self.st.game.prof_before.is_none() {
                    self.st.game.prof_before = Some(self.st.prof.active.clone());
                }
                self.prof_set("performance".into());
            }
            crate::gpuproc::maybe_scan(true);
            if toast && changed {
                self.toast_note("NVIDIA Mode", "RTX active · Launches -> RTX · Perf");
            }
        } else {
            if !self.st.game.game {
                if let Some(prev) = self.st.game.prof_before.take() {
                    self.prof_set(prev);
                }
            }
            crate::gpuproc::maybe_scan(true);
            if toast && changed {
                if norm == "intel" {
                    self.toast_note("Intel Mode", "All apps locked to Intel · RTX -> D3cold");
                } else {
                    self.toast_note("Auto Mode", "Desktop -> iGPU · 3D & Games -> RTX");
                }
            }
        }
        if changed {
            self.settings_changed();
        }
        self.dirty(&crate::app::SKind::Bar);
        self.dirty(&crate::app::SKind::Popup);
    }

    /// Keybind/IPC toggle: flips between NVIDIA Mode and Auto.
    pub fn toggle_game_mode(&mut self) {
        if self.st.set.gpu_mode == "nvidia" {
            self.set_gpu_mode("auto", true);
        } else {
            self.set_gpu_mode("nvidia", true);
        }
    }
}
