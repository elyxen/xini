// Настройки: группы вкладок слева, содержимое справа. Всё применяется сразу и пишется в
// ~/.config/yami/shell.json (его можно править и руками — шелл подхватит).
//
// Вкладка — строка в GROUPS: ключ, имя, значок, слова для поиска и функция рисования (каждая в
// своём модуле). Содержимое листается колесом: сколько его, узнаём по зонам, которые вкладка
// нарисовала (Canvas::reach), так что новая строка настроек сама удлиняет прокрутку.

use crate::app::{App, Modal, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
pub use crate::bartab::{BDrag, BarEd};
use crate::settabs::{tab_about, tab_color, tab_dock, tab_look, tab_notif, tab_shots, tab_system, tab_widgets, tab_windows};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

pub const SIZE: (i32, i32) = (800, 600);
pub const MODERN_SIZE: (i32, i32) = (1366, 1010);
const SIDE_W: i32 = 168;
const ROW_H: i32 = 26;
const HEAD_H: i32 = 22;
const RAIL_W: i32 = 54;
const LEFT_DROP_W: i32 = 196;
const RIGHT_PUSH_W: i32 = 204;
const MODERN_HEAD_H: i32 = 46;
const SUBTAB_BAR_H: i32 = 46;

pub fn size_for(set: &crate::config::Settings) -> (i32, i32) {
    if set.settings_modern {
        let drop_pad = if set.settings_tabs_mode == "left" { LEFT_DROP_W } else { 0 };
        (MODERN_SIZE.0 + drop_pad * 2, MODERN_SIZE.1)
    } else {
        SIZE
    }
}

/// Screen-aware centered Settings window (68% x 93%) plus 54px detached left-rail gutter.
/// In "left" drop mode, adds symmetric transparent gutters so the Settings window stays
/// pixel-locked at the exact same horizontal center while menus drop cleanly to the left.
pub fn size_for_output(set: &crate::config::Settings, ow: i32, oh: i32) -> (i32, i32) {
    if !set.settings_modern {
        return SIZE;
    }
    if ow <= 0 || oh <= 0 {
        return size_for(set);
    }
    let drop_pad = if set.settings_tabs_mode == "left" { LEFT_DROP_W } else { 0 };
    let max_fw = (ow - 16 - RAIL_W - drop_pad * 2).max(760);
    let frame_w = (ow * 68 / 100).clamp(800, 1520).min(max_fw);
    let frame_h = (oh * 93 / 100).clamp(680, 1240).min((oh - 36).max(600));
    (frame_w + RAIL_W + drop_pad * 2 + 6, frame_h + 6)
}
/// шаг колеса, пикселей
const WHEEL: i32 = 48;

pub struct Tab {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    /// слова для поиска из лаунчера («?vrr» → экраны), по-русски и по-английски
    pub find: &'static str,
    pub draw: fn(&mut Ui, &State, R),
    /// у вкладки свой список с прокруткой (клавиши): общую не включать
    pub own_scroll: bool,
}

const fn tab(id: &'static str, name: &'static str, icon: &'static str, find: &'static str, draw: fn(&mut Ui, &State, R)) -> Tab {
    Tab { id, name, icon, find, draw, own_scroll: false }
}

/// группы по смыслу: как выглядит, рабочий стол, что делают руки, система
pub const GROUPS: &[(&str, &[Tab])] = &[
    (
        "внешний вид",
        &[
            tab("color", "цвет", "drop", "палитра акцент цвет тема темы шаблон светлая тёмная стекло прозрачность плотность palette accent colour color theme themes template light dark glass opacity lyrics pink paleta destaque cor cores tema temas modelo claro escuro vidro transparência", tab_color), // i18n-ok
            tab("wall", "обои", "image", "обои картинка фон папка миниатюры skwd skwd-wall видео wallpaper background image folder thumbnails picker video papel parede imagem fundo pasta miniaturas seletor vídeo", crate::wall::tab), // i18n-ok
            tab("look", "вид", "eye", "пиксельность пиксели лёгкий режим слабый тормозит виртуалка эффекты развёртка размытие значки иконки курсор pixel pixelation lite slow lag vm animation effects reveal scanlines blur icons modern wifi cursor paper ink book visual aparência pixels pixelização leve lento animação efeitos desfoque ícones cursor", tab_look), // i18n-ok
            tab("anim", "анимации", "slides", "анимации появление закрытие скорость длительность узор дизеринг развёртка шум диагональ блоки плавно сразу движение animations reveal open close speed duration pattern dither fade motion animações abrir fechar velocidade duração padrão movimento", crate::animtab::tab), // i18n-ok
            tab("fonts", "шрифты", "text", "шрифт размер терминал fastfetch браузер fonts size terminal browser fonte fontes tamanho terminal navegador", crate::fonttab::tab), // i18n-ok
        ],
    ),
    (
        "рабочий стол",
        &[
            tab("bar", "бар", "menu", "бар модули часы разделитель плавающий плашка ширина центр трей стрелка температура bar modules clock separator floating pill width center tray arrow temperature barra módulos relógio separador flutuante largura centro bandeja temperatura", crate::bartab::tab_bar), // i18n-ok
            tab("widgets", "виджеты", "grid", "виджеты график часы заметка widgets graph clock note widgets gráfico relógio nota", tab_widgets), // i18n-ok
            tab("dock", "док", "tile", "док закреплённые корзина звук dock pinned trash sound sfx dock fixados", tab_dock), // i18n-ok
            tab("sidebar", "Sidebar", "left", "sidebar drawer panel quick settings width hover empty desktop drag close панель сайдбар ширина наведение край", crate::sidebar::tab), // i18n-ok
            tab("windows", "окна", "float", "окна отступы плавающие стол заголовки углы скругление рамка gaps floating stacking windows titlebars corners rounded radius border janelas espaço flutuantes títulos cantos arredondados borda mosaico", tab_windows), // i18n-ok
            tab("screens", "экраны", "screen", "экраны монитор разрешение частота масштаб vrr hz герц поворот display monitor resolution refresh scale rotation telas tela monitor resolução frequência escala rotação", crate::displays::tab), // i18n-ok
            tab("plugins", "плагины", "bolt", "плагины дополнения расширения plugins addons extensions", crate::plugmgr::tab), // i18n-ok
        ],
    ),
    (
        "действия",
        &[
            Tab { own_scroll: true, ..tab("keys", "клавиши", "keys", "клавиши сочетания хоткеи раскладка keys shortcuts hotkeys layout keyboard teclas atalhos teclado layout disposição", crate::keys::tab) }, // i18n-ok
            tab("shots", "скриншоты", "camera", "скриншоты снимок лупа screenshot loupe captura capturas tela imagem lupa", tab_shots), // i18n-ok
            tab("games", "игры", "play", "игры steam proton разрывы gamemode ntsync tearing games shader jogos jogo cortes shader", crate::games::tab), // i18n-ok
        ],
    ),
    (
        "система",
        &[
            tab("system", "система", "gear", "система язык сон блокировка ожидание ночной свет system language idle sleep lock night light sistema idioma língua português brasileiro brasil suspender bloqueio inatividade luz noturna", tab_system), // i18n-ok
            tab("login", "экран входа", "lock", "экран входа вход логин greetd пользователи пароль numlock вуаль менеджер входа login screen greeter display manager users password numlock veil tela de login entrada greetd usuários senha numlock véu gerenciador de login", crate::login::tab), // i18n-ok
            tab("bt", "bluetooth", "bt", "bluetooth блютуз наушники колонки мышь клавиатура сопряжение подключить забыть заряд bluetooth headphones speaker mouse keyboard pair connect forget battery fones caixa de som mouse teclado parear conectar esquecer bateria", crate::bttab::tab), // i18n-ok
            tab("notif", "уведомления", "bell", "уведомления не беспокоить место история osd громкость яркость notifications do not disturb position history osd volume brightness notificações notificação perturbe posição histórico volume brilho", tab_notif), // i18n-ok
            tab("agents", "службы", "bolt", "службы трей polkit порталы флешки телефоны автоподключение обложки тексты погода services tray portals automount drives phones covers lyrics weather serviços serviço bandeja portais discos telefones montagem capas letras clima", crate::agents::tab), // i18n-ok
            tab("updates", "обновления", "down", "обновления версия откат updates version rollback atualizações atualizar versão reverter", crate::update::tab), // i18n-ok
            tab("about", "о шелле", "about", "о шелле версия память about version memory sobre versão memória", tab_about), // i18n-ok
        ],
    ),
];

/// все вкладки подряд
pub fn tabs() -> impl Iterator<Item = &'static Tab> {
    GROUPS.iter().flat_map(|g| g.1.iter())
}

/// вкладка по ключу (из IPC, лаунчера, `shot settings:<id>`)
pub fn find(id: &str) -> Option<&'static Tab> {
    tabs().find(|t| t.id == id)
}

fn group_of(id: &str) -> &'static str {
    GROUPS
        .iter()
        .find(|(_, tabs)| tabs.iter().any(|t| t.id == id))
        .map(|(g, _)| *g)
        .unwrap_or("")
}

pub fn group_idx_of(id: &str) -> usize {
    GROUPS
        .iter()
        .position(|(_, ts)| ts.iter().any(|t| t.id == id))
        .unwrap_or(0)
}

fn group_icon(gi: usize) -> &'static str {
    match gi {
        0 => "drop",
        1 => "grid",
        2 => "keys",
        _ => "gear",
    }
}

fn group_cycle_act(gi: usize) -> &'static str {
    match gi {
        0 => "sgrp_0",
        1 => "sgrp_1",
        2 => "sgrp_2",
        _ => "sgrp_3",
    }
}

fn group_tabs(st: &State, gi: usize) -> Vec<&'static Tab> {
    GROUPS
        .get(gi)
        .map(|(_, ts)| ts.iter().filter(|tb| st.mods_here.shows(tb.id)).collect())
        .unwrap_or_default()
}

/// Tactile Studio theme scoped to modern Settings:
/// - "eink": Warm Alabaster White Ceramic Studio (auto-selected with Light theme)
/// - "black": Velvety Palette-Infused Matte Dark Studio (auto-selected with Dark theme)
/// - "glass": Pass-through to classic translucent shell theme
fn studio_theme(st: &State, base: crate::theme::Theme) -> crate::theme::Theme {
    use crate::gfx::C;
    if st.set.settings_paper_mode == "glass" {
        return base;
    }
    let live_acc = if st.set.wall_skwd && st.set.wall_skwd_colors {
        st.skwd.colors.map(|(a, _)| C(0xff000000 | a)).unwrap_or(base.red)
    } else {
        base.red
    };
    if st.set.settings_paper_mode == "black" {
        let acc = live_acc;
        let on = if crate::theme::lightness(acc) > 0.54 { C::hex(0x161412) } else { C::hex(0xf7f5f0) };
        let tint_k = (0.55 + st.set.tint.clamp(0.0, 2.0) * 0.35).clamp(0.45, 1.25);
        let code_bg = C::hex(0x0f0f13).lerp(acc, (0.045 * tint_k).min(0.14));
        let bg = C::hex(0x15151a).lerp(acc, (0.068 * tint_k).min(0.18));
        let panel = C::hex(0x1f1f27).lerp(acc, (0.100 * tint_k).min(0.24));
        let surface = C::hex(0x282832).lerp(acc, (0.125 * tint_k).min(0.28));
        let surface_hi = C::hex(0x343442).lerp(acc, (0.155 * tint_k).min(0.32));
        let border = C::hex(0x454556).lerp(acc, (0.220 * tint_k).min(0.38));
        crate::theme::Theme {
            bg,
            panel,
            surface,
            surface_hi,
            code_bg,
            border,
            dim: C::hex(0x8a8796).lerp(acc, 0.15),
            red: acc,
            blood: acc.lerp(bg, 0.28),
            glow: acc.lerp(C::hex(0xffffff), 0.20),
            ember: acc.lerp(C::hex(0xffffff), 0.26),
            selection: panel.lerp(acc, 0.25),
            text: C::hex(0xf0ede8),
            text_dim: C::hex(0xb4b0bc).lerp(acc, 0.08),
            text_faint: C::hex(0x7e7b88).lerp(acc, 0.08),
            on_accent: on,
            text_hi: C::hex(0xfcfaf6),
            shade: C(0xc8000000),
            ok: C::hex(0x52c47c),
            warn: C::hex(0xe5a94c),
            glass: 0.99,
            light: false,
        }
    } else {
        let acc = live_acc;
        let on = if crate::theme::lightness(acc) > 0.54 { C::hex(0x1f1c18) } else { C::hex(0xfaf8f4) };
        crate::theme::Theme {
            bg: C::hex(0xf0eee8),
            panel: C::hex(0xf4f2ec),
            surface: C::hex(0xeae6de),
            surface_hi: C::hex(0xe0dbd0),
            code_bg: C::hex(0xfcfbf8),
            border: C::hex(0xded9cf),
            dim: C::hex(0x888175),
            red: acc,
            blood: acc.lerp(C::hex(0x26211c), 0.22),
            glow: acc.lerp(C::hex(0xffffff), 0.18),
            ember: acc.lerp(C::hex(0x26211c), 0.14),
            selection: C::hex(0xebe6dc).lerp(acc, 0.18),
            text: C::hex(0x34302a),
            text_dim: C::hex(0x6e685e),
            text_faint: C::hex(0x9a9387),
            on_accent: on,
            text_hi: C::hex(0x1d1a16),
            shade: C(0x3a000000),
            ok: C::hex(0x2d7a47),
            warn: C::hex(0xb36414),
            glass: 0.99,
            light: true,
        }
    }
}
/// Collect interactive focusable cards/controls from a frame's Zone list.
/// Filters out background/scroll/drag/close zones and tiny sub-arrows nested inside `num_btn`.
fn focusable_zones(zones: &[crate::ui::Zone]) -> Vec<(R, Act)> {
    let raw: Vec<(R, Act)> = zones
        .iter()
        .filter(|z| matches!(z.cur, Cur::Pointer | Cur::Text))
        .filter(|z| !matches!(z.act, Act::CloseModal | Act::Block | Act::MDrag | Act::SScroll | Act::SSideScroll))
        .filter(|z| z.r.w >= 14 && z.r.h >= 14)
        .map(|z| (z.r, z.act.clone()))
        .collect();
    let mut out: Vec<(R, Act)> = Vec::with_capacity(raw.len());
    for (i, (r, act)) in raw.iter().enumerate() {
        let nested_in_bigger = raw.iter().enumerate().any(|(j, (pr, _))| {
            i != j
                && pr.w > r.w
                && pr.x <= r.x
                && pr.right() >= r.right()
                && pr.y <= r.y
                && pr.bottom() >= r.bottom()
        });
        if nested_in_bigger {
            continue;
        }
        if out.iter().any(|(er, _)| *er == *r) {
            continue;
        }
        out.push((*r, act.clone()));
    }
    out
}

/// Pick the best initial card when entering keyboard travel mode (Space) or switching tabs/drawers.
fn pick_initial_focus(
    fzones: &[(R, Act)],
    body_buf: R,
    srail_open: bool,
    drop_pad_buf: i32,
    fr_buf: R,
    tabs_mode: &str,
) -> Option<R> {
    if fzones.is_empty() {
        return None;
    }
    if srail_open && tabs_mode == "left" {
        if let Some((r, _)) = fzones
            .iter()
            .filter(|(r, _)| r.right() <= drop_pad_buf + 4)
            .min_by_key(|(r, _)| (r.y, r.x))
        {
            return Some(*r);
        }
    }
    if srail_open && tabs_mode == "right" {
        if let Some((r, _)) = fzones
            .iter()
            .filter(|(r, _)| r.x >= fr_buf.x && r.right() <= fr_buf.x + RIGHT_PUSH_W + 16 && r.y >= fr_buf.y + MODERN_HEAD_H)
            .min_by_key(|(r, _)| (r.y, r.x))
        {
            return Some(*r);
        }
    }
    // Prefer the top-leftmost card inside the main Settings content body
    if let Some((r, _)) = fzones
        .iter()
        .filter(|(r, _)| {
            let cx = r.x + r.w / 2;
            let cy = r.y + r.h / 2;
            cx >= body_buf.x - 8 && cx <= body_buf.right() + 8 && cy >= body_buf.y - 8 && cy <= body_buf.bottom() + 8
        })
        .min_by_key(|(r, _)| (r.y / 16, r.x))
    {
        return Some(*r);
    }
    fzones.iter().min_by_key(|(r, _)| (r.y, r.x)).map(|(r, _)| *r)
}

/// Directory for custom Home Gate pictures (`~/.config/yami/settings-home`).
pub fn settings_home_dir() -> std::path::PathBuf {
    crate::config::config_dir().join("yami").join("settings-home")
}

/// Portrait-friendly cover crop: centers horizontally and frames vertically at ~28% from top
/// so anime / character artwork keeps faces and eyes centered cleanly inside wide cards.
fn cover_crop_upper(sw: u32, sh: u32, tw: u32, th: u32) -> (u32, u32, u32, u32) {
    let (cw, ch) = if sw as u64 * th as u64 > sh as u64 * tw as u64 {
        ((sh as u64 * tw as u64 / th as u64) as u32, sh)
    } else {
        (sw, (sw as u64 * th as u64 / tw as u64) as u32)
    };
    let (cw, ch) = (cw.clamp(1, sw.max(1)), ch.clamp(1, sh.max(1)));
    let cx = (sw.saturating_sub(cw)) / 2;
    let cy = (sh.saturating_sub(ch) * 28) / 100;
    (cx, cy, cw, ch)
}

fn load_home_image(path: &std::path::Path, tw: u32, th: u32) -> Option<crate::gfx::Img> {
    let src = image::open(path).ok()?.to_rgba8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let (cx, cy, cw, ch) = cover_crop_upper(sw, sh, tw, th);
    let crop = image::imageops::crop_imm(&src, cx, cy, cw, ch);
    let out = image::imageops::resize(&*crop, tw, th, image::imageops::FilterType::Triangle);
    Some(crate::icons::from_rgba(&out))
}

/// Resize full-screen / custom Home Gate cover while preserving exact source aspect ratio (zero crop).
fn load_home_image_fit(path: &std::path::Path, max_w: u32, max_h: u32) -> Option<crate::gfx::Img> {
    let src = image::open(path).ok()?.to_rgba8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let scale = (max_w as f32 / sw as f32).min(max_h as f32 / sh as f32).min(1.0);
    let nw = ((sw as f32 * scale).round() as u32).clamp(1, max_w.max(1));
    let nh = ((sh as f32 * scale).round() as u32).clamp(1, max_h.max(1));
    let out = if nw == sw && nh == sh {
        src
    } else {
        image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle)
    };
    Some(crate::icons::from_rgba(&out))
}

fn home_gate_act(gi: usize) -> &'static str {
    match gi {
        0 => "shome_g0",
        1 => "shome_g1",
        2 => "shome_g2",
        _ => "shome_g3",
    }
}

fn home_gate_desc(gi: usize) -> &'static str {
    match gi {
        0 => "Colors, wallpaper, surface style, animations & fonts",
        1 => "Bar modules, widgets, dock, window rules & displays",
        2 => "Keybinds, screenshots & gaming performance",
        _ => "System, login screen, bluetooth, notifications & updates",
    }
}

fn home_gate_hint_file(gi: usize) -> &'static str {
    match gi {
        0 => "appearance.png",
        1 => "desktop.png",
        2 => "actions.png",
        _ => "system.png",
    }
}

/// Draw a cover image inside a recessed rounded frame.
/// When `fit_full` is true (category gate previews), fits 100% of the image with zero cropping
/// over a soft ambient backdrop so full 1080p screenshots show top bar to bottom dock intact.
fn draw_home_cover(
    ui: &mut Ui,
    r: R,
    img: Option<&crate::gfx::Img>,
    fallback_icon: &str,
    hint_label: &str,
    well_bg: crate::gfx::C,
    well_bd: crate::gfx::C,
    is_glass: bool,
    fit_full: bool,
) {
    let t = ui.t;
    ui.cv.tactile_well(r, 5, well_bg, well_bd, t.light);
    let inner = r.inset(1);
    ui.cv.push_clip(inner);
    if let Some(im) = img {
        if fit_full {
            let k_fit = (inner.w as f32 / im.w.max(1) as f32).min(inner.h as f32 / im.h.max(1) as f32);
            let fw = ((im.w as f32 * k_fit).round() as i32).clamp(1, inner.w.max(1));
            let fh = ((im.h as f32 * k_fit).round() as i32).clamp(1, inner.h.max(1));
            let fx = inner.x + (inner.w - fw) / 2;
            let fy = inner.y + (inner.h - fh) / 2;
            if fw < inner.w || fh < inner.h {
                let k_cov = (inner.w as f32 / im.w.max(1) as f32).max(inner.h as f32 / im.h.max(1) as f32);
                let cw = (im.w as f32 * k_cov).ceil() as i32;
                let ch = (im.h as f32 * k_cov).ceil() as i32;
                let cx = inner.x + (inner.w - cw) / 2;
                let cy = inner.y + (inner.h - ch) / 2;
                ui.cv.image_scaled(im, R::new(cx, cy, cw, ch), 0.24);
                let veil = if t.light {
                    crate::gfx::C::hex(0xf4f2ec).alpha(0.42)
                } else {
                    crate::gfx::C::hex(0x0a0a0d).alpha(0.52)
                };
                ui.cv.fill(inner, veil);
            }
            let fit_r = R::new(fx, fy, fw, fh);
            ui.cv.image_scaled(im, fit_r, 1.0);
            if fw < inner.w || fh < inner.h {
                ui.cv.outline(fit_r, crate::gfx::C::hex(if t.light { 0x000000 } else { 0xffffff }).alpha(0.14), 1);
            }
        } else {
            let k = (inner.w as f32 / im.w.max(1) as f32).max(inner.h as f32 / im.h.max(1) as f32);
            let dw = (im.w as f32 * k).ceil() as i32;
            let dh = (im.h as f32 * k).ceil() as i32;
            let dx = inner.x + (inner.w - dw) / 2;
            let dy = inner.y + ((inner.h - dh) * 28) / 100;
            ui.cv.image_scaled(im, R::new(dx, dy, dw, dh), 1.0);
        }
    } else {
        // Clean tactile studio placeholder with accent top rim + icon tile + filename hint
        let wash = t.red.alpha(if is_glass {
            if t.light { 0.08 } else { 0.12 }
        } else if t.light {
            0.07
        } else {
            0.10
        });
        ui.cv.fill(inner, wash);
        ui.cv.fill(R::new(inner.x, inner.y, inner.w, 2), t.red.alpha(0.32));
        let tile = R::new(inner.x + (inner.w - 48) / 2, inner.y + (inner.h - 48 - if hint_label.is_empty() { 0 } else { 18 }) / 2, 48, 48);
        let tbg = if is_glass {
            crate::gfx::C::hex(0xffffff).alpha(if t.light { 0.35 } else { 0.10 })
        } else if t.light {
            crate::gfx::C::hex(0xffffff).alpha(0.85)
        } else {
            t.surface_hi.alpha(0.85)
        };
        ui.cv.rounded_fill(tile, 6, tbg);
        ui.cv.rounded_outline(tile, 6, 1, t.red.alpha(0.45));
        ui.cv.icon_in(fallback_icon, tile, 3, t.red);
        if !hint_label.is_empty() {
            ui.cv.text_center(ui.f, PX, R::new(inner.x + 8, tile.bottom() + 6, (inner.w - 16).max(20), 18), hint_label, t.text_faint);
        }
    }
    ui.cv.recessed_cutout_shadow(inner);
    ui.cv.pop_clip();
}

struct HomeHwInfo {
    distro: String,
    kernel: String,
    cpu: String,
    ram_gib: f32,
}

std::thread_local! {
    static HOME_ANIM_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static HOME_DISK: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

/// Query root (`/`) disk usage once when Home opens (zero per-frame I/O, never wakes dGPU).
fn refresh_home_disk() {
    let out = std::process::Command::new("df")
        .args(["-B1", "--output=used,size", "/"])
        .output();
    if let Ok(o) = out {
        if o.status.success() {
            let txt = String::from_utf8_lossy(&o.stdout);
            if let Some(line) = txt.lines().nth(1) {
                let mut it = line.split_whitespace();
                if let (Some(u), Some(t)) = (it.next(), it.next()) {
                    if let (Ok(ub), Ok(tb)) = (u.parse::<f64>(), t.parse::<f64>()) {
                        let gib = 1073741824.0;
                        HOME_DISK.with(|c| c.set(((ub / gib) as f32, (tb / gib) as f32)));
                    }
                }
            }
        }
    }
}

/// Read static Linux distro, kernel release, CPU model, and total RAM once (zero per-frame I/O).
fn home_hw_info() -> &'static HomeHwInfo {
    static INFO: std::sync::OnceLock<HomeHwInfo> = std::sync::OnceLock::new();
    INFO.get_or_init(|| {
        let distro = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|txt| {
                txt.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim().trim_matches('"').to_string()))
                    .or_else(|| {
                        txt.lines()
                            .find_map(|l| l.strip_prefix("NAME=").map(|v| v.trim().trim_matches('"').to_string()))
                    })
            })
            .map(|s| {
                if let Some((head, _)) = s.split_once(" (") {
                    head.trim().to_string()
                } else {
                    s
                }
            })
            .unwrap_or_else(|| "Linux".to_string());

        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| {
                let k = s.trim();
                k.strip_suffix(".x86_64")
                    .or_else(|| k.strip_suffix(".aarch64"))
                    .unwrap_or(k)
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Linux".to_string());

        let cpu = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|txt| {
                txt.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.trim() == "model name" {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                })
            })
            .map(|s| {
                let cleaned = s
                    .replace("(R)", "")
                    .replace("(TM)", "")
                    .replace("13th Gen ", "")
                    .replace("12th Gen ", "")
                    .replace("14th Gen ", "")
                    .replace("Intel Core ", "")
                    .replace("Intel ", "")
                    .replace("AMD Ryzen ", "Ryzen ")
                    .replace(" CPU", "")
                    .replace(" Processor", "");
                cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .unwrap_or_else(|| "CPU".to_string());

        let ram_gib = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|txt| {
                txt.lines().find_map(|l| {
                    let rest = l.strip_prefix("MemTotal:")?;
                    let kb: f64 = rest.split_whitespace().next()?.parse().ok()?;
                    Some((kb / 1048576.0) as f32)
                })
            })
            .unwrap_or(0.0);

        HomeHwInfo { distro, kernel, cpu, ram_gib }
    })
}

/// Home Gate page — taller wallpaper hero + live palette strip + animated system telemetry deck
/// and full-height 2x2 visual category gate cards.
fn draw_home_gate(ui: &mut Ui, st: &State, b: R, is_glass: bool) {
    let t = ui.t;
    let s = &st.set;
    let card_bg = if is_glass {
        if t.light { crate::gfx::C::hex(0xffffff).alpha(0.26) } else { t.panel.alpha((t.glass * 0.46).clamp(0.16, 0.42)) }
    } else if t.light {
        crate::gfx::C::hex(0xfcfbf8)
    } else {
        t.panel
    };
    let card_bd = if is_glass {
        if t.light { crate::gfx::C::hex(0x000000).alpha(0.14) } else { crate::gfx::C::hex(0xffffff).alpha(0.16) }
    } else if t.light {
        crate::gfx::C::hex(0xe2ddd4)
    } else {
        t.border
    };
    let well_bg = if is_glass {
        if t.light { crate::gfx::C::hex(0x000000).alpha(0.08) } else { crate::gfx::C::hex(0x000000).alpha(0.24) }
    } else if t.light {
        crate::gfx::C::hex(0xebe7df)
    } else {
        t.code_bg
    };
    let well_bd = if is_glass {
        if t.light { crate::gfx::C::hex(0x000000).alpha(0.15) } else { crate::gfx::C::hex(0xffffff).alpha(0.16) }
    } else if t.light {
        crate::gfx::C::hex(0xdad4c9)
    } else {
        t.border
    };

    // ── TOP HERO GATE CARD (Taller 16:9 Live Wallpaper + Live Palette + Animated System Telemetry) ─
    let hero_h = 176;
    let hero = R::new(b.x, b.y, b.w, hero_h);
    ui.cv.tactile_card(hero, 6, card_bg, card_bd, t.light);

    let pv_w = (hero.w * 28 / 100).clamp(224, 292);
    let pv = R::new(hero.x + 12, hero.y + 12, pv_w, hero.h - 24);
    let pv_hov = ui.hover(pv);
    let banner_img = st.wall.as_deref().or(st.shome_imgs[0].as_ref());
    draw_home_cover(
        ui,
        pv,
        banner_img,
        "image",
        "",
        well_bg,
        if pv_hov { t.red.alpha(0.85) } else { well_bd },
        is_glass,
        false,
    );
    ui.zone(pv, Act::STab("wall"), Cur::Pointer);

    // Right System Information Deck (Distro, Kernel, CPU, Memory & Disk Space)
    // Uses a smooth 520ms entrance + gauge fill-up animation on Home open, then settles at 0% idle CPU.
    let hw = home_hw_info();
    let show_sys = hero.w - pv_w - 44 >= 480;
    let sys_w = if show_sys { (hero.w * 44 / 100).clamp(370, 520) } else { 0 };
    let sys_x = hero.right() - 12 - sys_w;
    if show_sys {
        let div_x = sys_x - 12;
        ui.cv.fill(R::new(div_x, hero.y + 16, 1, hero.h - 32), t.border.alpha(0.55));

        let speed = s.anim_speed.max(0.1);
        let total_ms = 520.0 * speed;
        let el_ms = if s.anim() {
            let at = HOME_ANIM_AT.with(|c| {
                if let Some(t0) = c.get() {
                    t0
                } else {
                    let now = std::time::Instant::now();
                    c.set(Some(now));
                    now
                }
            });
            let el = at.elapsed().as_secs_f32() * 1000.0;
            if el < total_ms {
                ui.anim = true;
            }
            el
        } else {
            total_ms
        };
        let stage_e = |idx: usize| -> f32 {
            if !s.anim() || el_ms >= total_ms {
                return 1.0;
            }
            let delay = idx as f32 * 52.0 * speed;
            let dur = 260.0 * speed;
            let p = ((el_ms - delay) / dur).clamp(0.0, 1.0);
            1.0 - (1.0 - p).powi(3)
        };

        let (cpu_ser, cpu_full) = st.sys.series("cpu");
        let cpu_frac = cpu_ser.tail(1).iter().copied().next().unwrap_or(0.0) / cpu_full.max(0.001);
        let cpu_frac = cpu_frac.clamp(0.0, 1.0);
        let cpu_pct = (cpu_frac * 100.0).clamp(0.0, 100.0);

        let (ram_ser, ram_full) = st.sys.series("ram");
        let ram_frac = ram_ser.tail(1).iter().copied().next().unwrap_or(0.0) / ram_full.max(0.001);
        let ram_frac = ram_frac.clamp(0.0, 1.0);
        let ram_pct = (ram_frac * 100.0).clamp(0.0, 100.0);

        let (tmp_ser, _) = st.sys.series("temp");
        let tmp_c = tmp_ser.tail(1).iter().copied().next().unwrap_or(0.0);

        let (mut disk_used, mut disk_tot) = HOME_DISK.with(|c| c.get());
        if disk_tot <= 0.1 {
            refresh_home_disk();
            let d = HOME_DISK.with(|c| c.get());
            disk_used = d.0;
            disk_tot = d.1;
        }
        let disk_frac = if disk_tot > 0.1 { (disk_used / disk_tot).clamp(0.0, 1.0) } else { 0.0 };

        // Top Header Row: System Info + Shell RSS + Active Windows + Session Uptime
        let sy0 = hero.y + 12;
        let up = st.started.elapsed().as_secs();
        let up_txt = if up >= 3600 {
            format!("up {}h {:02}m", up / 3600, (up / 60) % 60)
        } else {
            format!("up {}m {:02}s", up / 60, up % 60)
        };
        let up_w = ui.f.width(PX, &up_txt) + 10;
        let hdr_left = format!("SYSTEM  ·  yami {:.0} MB  ·  {} wins", st.rss, st.niri.wins.len());
        ui.cv.rounded_fill(R::new(sys_x, sy0 + 6, 6, 6), 3, t.ok);
        ui.cv.text_in(ui.f, PX, R::new(sys_x + 12, sy0, (sys_w - up_w - 16).max(80), 20), &hdr_left, t.text_dim);
        ui.cv.text_right(ui.f, PX, R::new(sys_x + sys_w - up_w, sy0, up_w, 20), &up_txt, t.text_faint);

        // 2×2 Staggered Spec Cards: Distro | Kernel / CPU | Memory
        let gy0 = sy0 + 25;
        let cgap = 8;
        let rgap = 6;
        let cw = (sys_w - cgap) / 2;
        let ch = 42;

        let cpu_badge = if tmp_c > 1.0 {
            format!("{:.0}% · {:.0}°C", cpu_pct, tmp_c)
        } else {
            format!("{:.0}%", cpu_pct)
        };
        let mem_val = if hw.ram_gib > 0.5 {
            format!("{:.1} / {:.1} GiB", hw.ram_gib * ram_frac, hw.ram_gib)
        } else {
            format!("{:.0}% used", ram_pct)
        };
        let mem_badge = format!("{:.0}%", ram_pct);

        let tiles: [(&str, &str, &str, &str, Option<f32>, crate::gfx::C, Act); 4] = [
            ("leaf", "DISTRO", hw.distro.as_str(), "", None, t.red, Act::STab("about")),
            ("bolt", "KERNEL", hw.kernel.as_str(), "", None, t.glow, Act::STab("about")),
            ("cpu", "CPU", hw.cpu.as_str(), cpu_badge.as_str(), Some(cpu_frac), t.red, Act::SysMon),
            ("ram", "MEMORY", mem_val.as_str(), mem_badge.as_str(), Some(ram_frac), t.glow, Act::SysMon),
        ];

        let saved_op = ui.cv.opacity;
        for (idx, (icon, label, value, badge, bar_frac, ic_c, act)) in tiles.into_iter().enumerate() {
            let e = stage_e(idx);
            let dy_in = ((1.0 - e) * 9.0).round() as i32;
            let col = idx as i32 % 2;
            let row = idx as i32 / 2;
            let cx = sys_x + col * (cw + cgap);
            let w_card = if col == 1 { sys_x + sys_w - cx } else { cw };
            let cr = R::new(cx, gy0 + row * (ch + rgap) + dy_in, w_card, ch);
            let hov = ui.hover(cr);
            let down = hov && ui.down;

            ui.cv.opacity = saved_op * (0.18 + 0.82 * e);
            if is_glass {
                let cbg = if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(if hov { 0.48 } else { 0.26 })
                } else {
                    t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.10).alpha(if hov { 0.30 } else { 0.14 })
                };
                let cbd = if hov {
                    t.red.alpha(0.85)
                } else if t.light {
                    crate::gfx::C::hex(0x000000).alpha(0.14)
                } else {
                    crate::gfx::C::hex(0xffffff).alpha(0.16)
                };
                ui.cv.glass_slab(cr, 5, cbg, cbd, down);
            } else if hov {
                let cbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                ui.cv.slab_3d(cr, 5, cbg, down);
            } else {
                let cbg = if t.light { crate::gfx::C::hex(0xf2efe8) } else { t.surface };
                ui.cv.rounded_fill(cr, 5, cbg);
                ui.cv.rounded_outline(cr, 5, 1, card_bd);
            }

            let (dx, dy) = if hov && down {
                if is_glass { (0, 1) } else { (-1, 2) }
            } else {
                (0, 0)
            };

            let ibox = R::new(cr.x + 7 + dx, cr.y + 7 + dy, 24, 24);
            let ibg = if hov {
                ic_c.alpha(if t.light { 0.16 } else { 0.26 })
            } else {
                t.border.alpha(0.28)
            };
            ui.cv.rounded_fill(ibox, 4, ibg);
            ui.cv.icon_in(icon, ibox, 2, ic_c);

            let tx = ibox.right() + 7;
            let tw = (cr.right() - tx - 7).max(24);
            if badge.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(tx, cr.y + 4 + dy, tw, 15), label, t.text_faint);
            } else {
                let bw = (ui.f.width(PX, badge) + 4).min(tw - 28).max(20);
                ui.cv.text_in(ui.f, PX, R::new(tx, cr.y + 4 + dy, (tw - bw - 4).max(20), 15), label, t.text_faint);
                let bcol = if bar_frac.is_some_and(|f| f > 0.85) { t.warn } else { t.text_dim };
                ui.cv.text_right(ui.f, PX, R::new(cr.right() - 7 - bw + dx, cr.y + 4 + dy, bw, 15), badge, bcol);
            }
            ui.cv.text_in(ui.f, PX, R::new(tx, cr.y + 18 + dy, tw, 18), value, if hov { t.text_hi } else { t.text });

            if let Some(frac) = bar_frac {
                let gb = R::new(cr.x + 7 + dx, cr.bottom() - 5 + dy, cr.w - 14, 3);
                ui.cv.rounded_fill(gb, 1, well_bg);
                let fill_f = (frac * e).clamp(0.02, 1.0);
                let fw = ((gb.w as f32 * fill_f).round() as i32).clamp(3, gb.w);
                let bcol = if frac > 0.85 { t.warn } else { ic_c };
                ui.cv.rounded_fill(R::new(gb.x, gb.y, fw, gb.h), 1, bcol.alpha(0.90));
                if e < 0.99 {
                    let sx = (gb.x + fw - 4).clamp(gb.x, gb.right() - 4);
                    ui.cv.rounded_fill(R::new(sx, gb.y, 4, gb.h), 1, t.ember);
                }
            }

            ui.zone(cr, act, Cur::Pointer);
        }

        // Bottom Full-Width Root Disk Space (`/`) Card with Animated Fill Bar
        let de = stage_e(4);
        let d_dy = ((1.0 - de) * 9.0).round() as i32;
        let dr = R::new(sys_x, gy0 + ch * 2 + rgap + 6 + d_dy, sys_w, 31);
        let dhov = ui.hover(dr);
        ui.cv.opacity = saved_op * (0.18 + 0.82 * de);
        ui.cv.tactile_well(dr, 5, well_bg, if dhov { t.red.alpha(0.85) } else { well_bd }, t.light);

        let disk_txt = if disk_tot > 0.1 {
            format!("{:.1} / {:.1} GiB ({:.0}%)", disk_used, disk_tot, disk_frac * 100.0)
        } else {
            "scanning…".to_string()
        };
        let dcol = if disk_frac >= 0.85 { t.warn } else { t.red };
        ui.cv.icon("folder", dr.x + 9, dr.y + 4, 2, dcol);
        ui.cv.text_in(ui.f, PX, R::new(dr.x + 28, dr.y + 2, 76, 17), "Disk (/)", if dhov { t.text_hi } else { t.text_dim });
        ui.cv.text_right(ui.f, PX, R::new(dr.x + 100, dr.y + 2, (dr.w - 110).max(40), 17), &disk_txt, t.text_hi);

        let db = R::new(dr.x + 9, dr.y + 22, dr.w - 18, 5);
        let track_bg = if is_glass {
            crate::gfx::C::hex(if t.light { 0x000000 } else { 0xffffff }).alpha(0.12)
        } else if t.light {
            crate::gfx::C::hex(0xdad4c9)
        } else {
            t.bg
        };
        ui.cv.rounded_fill(db, 2, track_bg);
        let dfw = ((db.w as f32 * (disk_frac * de).clamp(0.02, 1.0)).round() as i32).clamp(4, db.w);
        ui.cv.rounded_fill(R::new(db.x, db.y, dfw, db.h), 2, dcol.alpha(0.92));
        if de < 0.99 {
            let sx = (db.x + dfw - 6).clamp(db.x, db.right() - 6);
            ui.cv.rounded_fill(R::new(sx, db.y, 6, db.h), 2, t.ember);
        }

        ui.zone(dr, Act::STab("system"), Cur::Pointer);
        ui.cv.opacity = saved_op;
    }

    // Center hero column: title, live status, synced wallpaper source, shortcuts hint & live palette swatches
    let hx = pv.right() + 18;
    let h_right = if show_sys { sys_x - 24 } else { hero.right() - 16 };
    let hw_col = (h_right - hx).max(150);
    ui.cv.rounded_fill(R::new(hx, hero.y + 22, 6, 6), 2, t.red);
    ui.cv.text_in(ui.f, PX, R::new(hx + 14, hero.y + 15, hw_col - 14, 20), "HOME  ·  SETTINGS GATE", t.text_hi);

    let total_tabs: usize = (0..GROUPS.len()).map(|gi| group_tabs(st, gi).len()).sum();
    let theme_lbl = if s.light { "Light" } else { "Dark" };
    let surf_lbl = match s.settings_paper_mode.as_str() {
        "black" => "Matte Black",
        "glass" => "Classic Glass",
        _ => "Alabaster White",
    };
    let ic_lbl = if s.modern_icons { "Modern icons" } else { "Pixel icons" };
    let meta = format!("{}  ·  {}  ·  {}  ·  {} pages", theme_lbl, surf_lbl, ic_lbl, total_tabs);
    ui.cv.text_in(ui.f, PX, R::new(hx, hero.y + 42, hw_col, 18), &meta, t.text_dim);

    let wall_line = if let Some((p, kind)) = s.wall_skwd.then_some(st.skwd.pick.as_ref()).flatten() {
        let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("synced");
        let kind_s = match kind.as_str() {
            "video" => "video",
            "we" => "scene",
            _ => "skwd-wall",
        };
        format!("{}  ·  {}", kind_s, name)
    } else if !s.wallpaper.is_empty() {
        let name = std::path::Path::new(&s.wallpaper)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&s.wallpaper);
        format!("wallpaper  ·  {}", name)
    } else {
        "palette wallpaper  ·  auto-generated".to_string()
    };
    ui.cv.text_in(ui.f, PX, R::new(hx, hero.y + 66, hw_col, 18), &wall_line, t.text_faint);

    let kbd_hint = "Space search  ·  hjkl travel  ·  1-4 jump";
    ui.cv.text_in(ui.f, PX, R::new(hx, hero.y + 92, hw_col, 18), kbd_hint, t.text_faint);

    // Live palette swatch strip (click to jump directly into Color & Theme)
    let pal_r = R::new(hx, hero.bottom() - 40, hw_col, 28);
    let live_t = st.t;
    let chips = [live_t.bg, live_t.panel, live_t.surface_hi, live_t.border, live_t.blood, live_t.red, live_t.ember];
    let mut sx = pal_r.x + 2;
    let sy = pal_r.y + 3;
    for (idx, col) in chips.into_iter().enumerate() {
        if sx + 22 > pal_r.right() - 74 {
            break;
        }
        ui.cv.swatch_chip(R::new(sx, sy, 20, 20), col, idx == 5, t.light);
        sx += 27;
    }
    let hex_txt = live_t.red.hex_str().to_uppercase();
    if sx + 56 <= pal_r.right() {
        ui.cv.text_in(ui.f, PX, R::new(sx + 6, pal_r.y, pal_r.right() - sx - 6, pal_r.h), &hex_txt, t.text_dim);
    }
    ui.zone(pal_r, Act::STab("color"), Cur::Pointer);

    // ── 2×2 CATEGORY GATE CARDS (Full-Height Clean Picture Covers + What's Inside + Direct Sub-Tab Chips) ─
    let col_gap = 14;
    let row_gap = 12;
    let card_w = (b.w - col_gap) / 2;
    let pad = 10;
    let inner_w = (card_w - pad * 2).max(120);
    let chip_h = 26;
    let chip_gap = 6;

    // Precompute chip wrapping per group so the 2 rows expand cleanly down to b.bottom() with zero dead space
    let mut group_items: Vec<Vec<&'static Tab>> = Vec::with_capacity(GROUPS.len());
    let mut chip_layouts: Vec<Vec<(i32, i32, i32)>> = Vec::with_capacity(GROUPS.len());
    let mut chip_block_hs: Vec<i32> = Vec::with_capacity(GROUPS.len());

    for gi in 0..GROUPS.len() {
        let items = group_tabs(st, gi);
        let mut lay = Vec::with_capacity(items.len());
        let mut cx = 0;
        let mut cy = 0;
        for item in &items {
            let cw = (ui.w(PX, item.name) + 32).clamp(64, inner_w.min(168));
            if cx > 0 && cx + cw > inner_w {
                cx = 0;
                cy += chip_h + chip_gap;
            }
            lay.push((cx, cy, cw));
            cx += cw + chip_gap;
        }
        let chips_block_h = if items.is_empty() { 0 } else { cy + chip_h };
        group_items.push(items);
        chip_layouts.push(lay);
        chip_block_hs.push(chips_block_h);
    }

    let r0_chips = chip_block_hs.get(0).copied().unwrap_or(26).max(chip_block_hs.get(1).copied().unwrap_or(26));
    let r1_chips = chip_block_hs.get(2).copied().unwrap_or(26).max(chip_block_hs.get(3).copied().unwrap_or(26));
    let fixed_per_card = pad + 8 + 20 + 18 + 8 + pad;
    let avail_covers = b.h - hero_h - 12 - row_gap - (fixed_per_card * 2 + r0_chips + r1_chips);
    let base_cover_h = (avail_covers / 2).max(152);
    let odd_px = (avail_covers - base_cover_h * 2).max(0);

    let mut row_y = hero.bottom() + 12;
    for row in 0..2 {
        let g0 = row * 2;
        let row_chips = if row == 0 { r0_chips } else { r1_chips };
        let cover_h = base_cover_h + if row == 1 { odd_px } else { 0 };
        let row_h = fixed_per_card + cover_h + row_chips;
        for col in 0..2 {
            let gi = g0 + col;
            if gi >= GROUPS.len() {
                continue;
            }
            let cx = b.x + col as i32 * (card_w + col_gap);
            let card = R::new(cx, row_y, if col == 1 { b.right() - cx } else { card_w }, row_h);

            // Clickable gate area (cover + title + description — strictly above the sub-tab chips)
            let cover = R::new(card.x + pad, card.y + pad, card.w - pad * 2, cover_h);
            let gate_hit = R::new(card.x + pad, card.y + pad, card.w - pad * 2, cover_h + 8 + 20 + 18);
            let gate_hov = ui.hover(gate_hit);

            let c_bd = if gate_hov { t.red.alpha(0.85) } else { card_bd };
            ui.cv.tactile_card(card, 6, card_bg, c_bd, t.light);

            // Clean unobstructed picture cover slot (fits full 1080p image with zero cropping)
            let hint_str = format!("Drop {}", home_gate_hint_file(gi));
            draw_home_cover(ui, cover, st.shome_imgs[gi + 1].as_ref(), group_icon(gi), &hint_str, well_bg, well_bd, is_glass, true);

            // Category title + open arrow
            let title_y = cover.bottom() + 8;
            ui.cv.icon(group_icon(gi), card.x + pad + 2, title_y + 3, 2, t.red);
            ui.text_in(PX, R::new(card.x + pad + 24, title_y, card.w - pad * 2 - 48, 20), GROUPS[gi].0, t.text_hi);
            ui.cv.icon("right", card.right() - pad - 16, title_y + 3, 2, if gate_hov { t.red } else { t.text_faint });

            // What's inside description
            ui.cv.text_in(ui.f, PX, R::new(card.x + pad + 2, title_y + 20, card.w - pad * 2 - 4, 18), home_gate_desc(gi), t.text_dim);

            // Register gate cover + header click zone
            ui.zone(gate_hit, Act::SCycle(home_gate_act(gi)), Cur::Pointer);

            // Direct clickable sub-tab chips along the bottom of the card
            let chips_y0 = title_y + 44;
            for (item, &(ox, oy, cw)) in group_items[gi].iter().zip(chip_layouts[gi].iter()) {
                let cr = R::new(card.x + pad + ox, chips_y0 + oy, cw, chip_h);
                let hov = ui.hover(cr);
                let down = hov && ui.down;
                if is_glass {
                    let cbg = if t.light {
                        crate::gfx::C::hex(0xffffff).alpha(if hov { 0.50 } else { 0.28 })
                    } else {
                        t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.12).alpha(if hov { 0.30 } else { 0.16 })
                    };
                    let cbd = if hov {
                        t.red.alpha(0.85)
                    } else if t.light {
                        crate::gfx::C::hex(0x000000).alpha(0.16)
                    } else {
                        crate::gfx::C::hex(0xffffff).alpha(0.18)
                    };
                    ui.cv.glass_slab(cr, 4, cbg, cbd, down);
                } else if hov {
                    let cbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                    ui.cv.slab_3d(cr, 4, cbg, down);
                } else {
                    let cbg = if t.light { crate::gfx::C::hex(0xf2efe8) } else { t.surface };
                    ui.cv.rounded_fill(cr, 4, cbg);
                    ui.cv.rounded_outline(cr, 4, 1, card_bd);
                }
                let (dx, dy) = if hov && down {
                    if is_glass { (0, 1) } else { (-1, 2) }
                } else {
                    (0, 0)
                };
                ui.cv.icon(item.icon, cr.x + 8 + dx, cr.cy() - 7 + dy, 2, if hov { t.red } else { t.text_dim });
                ui.text_in(PX, R::new(cr.x + 26 + dx, cr.y + dy, (cr.w - 30).max(12), cr.h), item.name, if hov { t.text_hi } else { t.text });
                ui.zone(cr, Act::STab(item.id), Cur::Pointer);
            }
        }
        row_y += row_h + row_gap;
    }

    ui.cv.reach = ui.cv.reach.max(row_y - row_gap);
}


/// Indexed Settings page or individual control entry for instant Space-search across all locations.
#[derive(Clone, Debug)]
pub struct SearchHit {
    pub tab_id: &'static str,
    #[allow(dead_code)]
    pub group_idx: usize,
    pub group_name: &'static str,
    pub tab_name: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub hint: String,
    pub scroll_y: i32,
    pub is_page: bool,
    pub haystack: String,
}

fn settings_sfind_results<'a>(st: &'a State, q: &str) -> Vec<&'a SearchHit> {
    let ql = q.trim().to_lowercase();
    if ql.is_empty() {
        return Vec::new();
    }
    let toks: Vec<&str> = ql.split_whitespace().collect();
    let mut scored: Vec<(i32, usize, &'a SearchHit)> = Vec::new();
    for (i, hit) in st.sfind_idx.iter().enumerate() {
        if !toks.iter().all(|tok| hit.haystack.contains(tok)) {
            continue;
        }
        let tl = hit.title.to_lowercase();
        let hl = hit.hint.to_lowercase();
        let mut score = if tl == ql {
            1000
        } else if tl.starts_with(&ql) {
            820
        } else if tl.contains(&ql) {
            660
        } else if hit.is_page {
            520
        } else if hl.contains(&ql) {
            420
        } else {
            280
        };
        if hit.is_page {
            score += 40;
        }
        scored.push((score, i, hit));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, h)| h).collect()
}

fn tab_matches(tb: &Tab, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let name_l = tb.name.to_lowercase();
    let tr_l = crate::i18n::tr(tb.name).to_lowercase();
    let find_l = tb.find.to_lowercase();
    q.split_whitespace().all(|tok| name_l.contains(tok) || tr_l.contains(tok) || find_l.contains(tok))
}

/// High-contrast Paper & Ink reading theme scoped strictly to the Settings window.
/// Supports Crisp E-Ink ("eink") and Black Paper Ink ("black"), with optional skwd-wall / palette accent sync.
#[allow(dead_code)]
fn paper_theme(st: &State, base: crate::theme::Theme) -> crate::theme::Theme {
    use crate::gfx::C;
    let luma = |c: C| -> f32 {
        let (r, g, b) = c.rgbf();
        0.299 * r + 0.587 * g + 0.114 * b
    };
    let synced_raw = if st.set.wall_skwd {
        st.skwd.colors.map(|(a, _)| C(0xff000000 | a)).unwrap_or(base.red)
    } else {
        base.red
    };
    let sync = st.set.settings_paper_accent;

    if st.set.settings_paper_mode == "black" {
        let (red, blood, glow, ember, selection, on_accent) = if sync {
            let l = luma(synced_raw);
            let acc = if l < 0.34 {
                synced_raw.lerp(C::hex(0xf5f3ee), ((0.42 - l) * 1.1).clamp(0.18, 0.55))
            } else {
                synced_raw
            };
            let on = if luma(acc) > 0.58 { C::hex(0x0b0b0d) } else { C::hex(0xfafaf8) };
            (
                acc,
                acc.lerp(C::hex(0x09090b), 0.30),
                acc.lerp(C::hex(0xffffff), 0.14),
                acc.lerp(C::hex(0xffffff), 0.22),
                C::hex(0x141418).lerp(acc, 0.22),
                on,
            )
        } else {
            // Refined default warm copper-amber ink on matte black paper
            (
                C::hex(0xd4956a),
                C::hex(0x9e6742),
                C::hex(0xe2a67d),
                C::hex(0xeab892),
                C::hex(0x211b17),
                C::hex(0x0e0c0a),
            )
        };
        crate::theme::Theme {
            bg: C::hex(0x09090b),
            panel: C::hex(0x101014),
            surface: C::hex(0x18181e),
            surface_hi: C::hex(0x22222b),
            code_bg: C::hex(0x050507),
            border: C::hex(0x2d2d37),
            dim: C::hex(0x6c6c78),
            red,
            blood,
            glow,
            ember,
            selection,
            text: C::hex(0xebe9e3),
            text_dim: C::hex(0xa2a09a),
            text_faint: C::hex(0x6b6964),
            on_accent,
            text_hi: C::hex(0xfcfbf7),
            shade: C(0xc8000000),
            ok: C::hex(0x52c47c),
            warn: C::hex(0xe5a94c),
            glass: 0.98,
            light: false,
        }
    } else {
        // Crisp E-Ink paper
        let (red, blood, glow, ember, selection, on_accent) = if sync {
            let l = luma(synced_raw);
            let acc = if l > 0.56 {
                synced_raw.lerp(C::hex(0x1a1a18), ((l - 0.44) * 0.95).clamp(0.18, 0.55))
            } else {
                synced_raw
            };
            let on = if luma(acc) > 0.60 { C::hex(0x141412) } else { C::hex(0xfafaf8) };
            (
                acc,
                acc.lerp(C::hex(0x141412), 0.25),
                acc.lerp(C::hex(0x2e2e2b), 0.12),
                acc.lerp(C::hex(0x111110), 0.15),
                C::hex(0xebebea).lerp(acc, 0.20),
                on,
            )
        } else {
            // Pure monochrome ink
            (
                C::hex(0x1f1f1d),
                C::hex(0x141412),
                C::hex(0x2e2e2b),
                C::hex(0x111110),
                C::hex(0xd4d4ce),
                C::hex(0xfafaf8),
            )
        };
        crate::theme::Theme {
            bg: C::hex(0xf5f5f3),
            panel: C::hex(0xebebea),
            surface: C::hex(0xe2e2df),
            surface_hi: C::hex(0xd6d6d2),
            code_bg: C::hex(0xfcfcfa),
            border: C::hex(0x9a9a94),
            dim: C::hex(0x5a5a56),
            red,
            blood,
            glow,
            ember,
            selection,
            text: C::hex(0x1a1a18),
            text_dim: C::hex(0x474743),
            text_faint: C::hex(0x70706a),
            on_accent,
            text_hi: C::hex(0x0c0c0b),
            shade: C(0x55000000),
            ok: C::hex(0x235c35),
            warn: C::hex(0x8a4b08),
            glass: 0.99,
            light: true,
        }
    }
}

/// Compute symmetric drop-left gutter and main Settings frame rectangle.
fn modern_frame_rect(set: &crate::config::Settings, w: i32, h: i32) -> (i32, R) {
    let drop_pad = if set.settings_tabs_mode == "left" && w >= 680 + RAIL_W + LEFT_DROP_W * 2 {
        LEFT_DROP_W
    } else {
        0
    };
    let fr_x = drop_pad + RAIL_W;
    let fr_w = (w - RAIL_W - drop_pad * 2 - 6).max(320);
    (drop_pad, R::new(fr_x, 0, fr_w, (h - 6).max(320)))
}

/// Returns true if `(lx, ly)` (relative to the Settings modal surface top-left) lies inside
/// the Settings frame, within a generous safe radius around the left rail buttons (72px left,
/// 56px top/bottom), around an open drop-left submenu (36px), or within a 24px frame edge halo.
/// Clicks outside this region are considered "far outside" and close Settings cleanly.
pub fn in_safe_click_radius(st: &State, w: i32, h: i32, lx: f64, ly: f64) -> bool {
    if !st.set.settings_modern {
        return lx >= -24.0 && lx <= (w + 24) as f64 && ly >= -24.0 && ly <= (h + 24) as f64;
    }
    let s = &st.set;
    let (drop_pad, fr) = modern_frame_rect(s, w, h);
    let pad_frame = 24.0;
    if lx >= fr.x as f64 - pad_frame
        && lx <= fr.right() as f64 + pad_frame
        && ly >= fr.y as f64 - pad_frame
        && ly <= fr.bottom() as f64 + pad_frame
    {
        return true;
    }
    let home_h = 54;
    let home_sep = 12;
    let tab_h = 80;
    let tab_gap = 8;
    let cats_h = GROUPS.len() as i32 * tab_h + (GROUPS.len().saturating_sub(1) as i32) * tab_gap;
    let total_rail_h = home_h + home_sep + cats_h;
    let rail_y0 = fr.y + ((fr.h - total_rail_h) / 2).max(20);
    let rail_r_x = 72.0;
    let rail_r_y = 56.0;
    if lx >= drop_pad as f64 - rail_r_x
        && lx <= fr.x as f64 + 16.0
        && ly >= rail_y0 as f64 - rail_r_y
        && ly <= (rail_y0 + total_rail_h) as f64 + rail_r_y
    {
        return true;
    }
    if s.settings_tabs_mode == "left" && drop_pad >= 120 {
        if let Some((lgi, _)) = st.srail_open {
            let items = group_tabs(st, lgi);
            if !items.is_empty() {
                let row_h = 34;
                let row_gap = 6;
                let hdr_h = 32;
                let pad_y = 10;
                let full_list_h = items.len() as i32 * row_h + items.len().saturating_sub(1) as i32 * row_gap;
                let max_panel_h = (fr.h - 48).min(254).max(150);
                let panel_h = (hdr_h + pad_y * 2 + full_list_h).min(max_panel_h).max(tab_h);
                let full_w = (drop_pad - 10).clamp(152, 188);
                let menu_right = (drop_pad - 4).max(full_w + 2);
                let px = (menu_right - full_w).max(2);
                let tab_y0 = rail_y0 + home_h + home_sep;
                let btn_cy = tab_y0 + lgi as i32 * (tab_h + tab_gap) + tab_h / 2;
                let py = (btn_cy - panel_h / 2).clamp(fr.y + 16, (fr.bottom() - panel_h - 16).max(fr.y + 16));
                let sub_r = 36.0;
                if lx >= px as f64 - sub_r
                    && lx <= (drop_pad + 16) as f64
                    && ly >= py as f64 - sub_r
                    && ly <= (py + panel_h) as f64 + sub_r
                {
                    return true;
                }
            }
        }
    }
    false
}

/// где рисовать содержимое (видимая часть) — общее для рисования и колеса
fn body_rect_for(set: &crate::config::Settings, w: i32, h: i32, sw: i32, show_subtabs: bool, push_w: i32) -> R {
    if set.settings_modern {
        let (_, fr) = modern_frame_rect(set, w, h);
        let top = fr.y + MODERN_HEAD_H + if show_subtabs { SUBTAB_BAR_H } else { 0 } + 14;
        R::new(fr.x + push_w + 24, top, (fr.w - push_w - 52).max(200), (fr.bottom() - top - 16).max(160))
    } else {
        let fr = R::new(0, 0, w - 6, h - 6);
        R::new(1 + sw + 20, 48, fr.right() - sw - 1 - 48, fr.h - 64)
    }
}

fn body_rect(w: i32, h: i32, sw: i32, modern: bool) -> R {
    if modern {
        let fr = R::new(RAIL_W, 0, (w - RAIL_W - 6).max(320), (h - 6).max(320));
        let top = fr.y + MODERN_HEAD_H + SUBTAB_BAR_H + 14;
        R::new(fr.x + 24, top, (fr.w - 52).max(200), (fr.bottom() - top - 16).max(160))
    } else {
        let fr = R::new(0, 0, w - 6, h - 6);
        R::new(1 + sw + 20, 48, fr.right() - sw - 1 - 48, fr.h - 64)
    }
}

fn side_rect(h: i32, sw: i32) -> R {
    R::new(1, 31, sw, h - 6 - 32)
}

/// ширина колонки вкладок: по самой длинной вкладке на языке интерфейса (немецкие длиннее
/// русских), не уже SIDE_W и не шире SIDE_W + 36; высоты от неё не зависят
fn side_w(ui: &mut Ui, st: &State) -> i32 {
    let longest = GROUPS.iter().flat_map(|g| g.1.iter()).filter(|tb| st.mods_here.shows(tb.id)).map(|tb| ui.w(PX, tb.name)).max().unwrap_or(0);
    // поля колонки 2×8, значок 14 + 7, по 8 у краёв кнопки
    (longest + 16 + 21 + 16).clamp(SIDE_W, SIDE_W + 36)
}

/// прокрутка открытой вкладки (сдвиг запомнен для неё; другая вкладка начинается сверху)
pub fn scroll_of(st: &State) -> i32 {
    if st.sscroll.1 == st.stab {
        st.sscroll.0
    } else {
        0
    }
}

/// полоса прокрутки: клетки дорожки и бегунок
pub(crate) fn scrollbar(ui: &mut Ui, r: R, view: i32, full: i32, at: i32) {
    let t = ui.t;
    if full <= view {
        return;
    }
    ui.cv.fill(R::new(r.x + 1, r.y, 2, r.h), t.border.alpha(0.5));
    let th = (r.h * view / full).max(18);
    let ty = r.y + (r.h - th) * at / (full - view).max(1);
    ui.cv.fill(R::new(r.x, ty, 4, th), t.red);
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    if st.welcome.is_some() {
        return crate::welcome::draw(ui, st, w, h);
    }
    if st.set.settings_modern {
        return draw_modern(ui, st, w, h);
    }
    let t = ui.t;
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr, false);
    let sub = crate::tf!("yami {} · {:.0} МБ", "yami {} · {:.0} MB", "yami {} · {:.0} MB", env!("CARGO_PKG_VERSION"), st.rss);
    ui.header(R::new(1, 1, fr.w - 2, 30), "gear", "настройки", &sub);
    // за заголовок окно двигается (крестик зарегистрирован позже — он сверху)
    ui.zone(R::new(1, 1, fr.w - 2, 30), Act::MDrag, Cur::Default);
    // No close icon button on the Settings window frame (close via clicking far outside or Esc)
    // вкладки группами; список длиннее окна — листается колесом
    let sw = side_w(ui, st);
    let side = side_rect(h, sw);
    ui.cv.fill(side, t.panel.alpha(0.5));
    ui.cv.fill(R::new(side.right(), side.y, 1, side.h), t.border);
    ui.zone(side, Act::SSideScroll, Cur::Default);
    ui.cv.push_clip(side);
    let mut y = side.y + 8 - st.stab_scroll;
    for (gname, tabs) in GROUPS {
        ui.cv.fill(R::new(side.x + 12, y + 8, 4, 4), t.red.alpha(0.7));
        ui.text_in(PX, R::new(side.x + 22, y, side.w - 30, HEAD_H - 4), gname, t.text_faint);
        y += HEAD_H;
        // вкладки модулей, которых нет (скриншоты без yami-shot, экран входа без yami-greet), прячутся
        for tb in tabs.iter().filter(|tb| st.mods_here.shows(tb.id)) {
            let r = R::new(side.x + 8, y, side.w - 16, ROW_H - 2);
            ui.button(r, tb.name, tb.icon, Tone::Ghost, st.stab == tb.id, true, Act::STab(tb.id));
            if st.stab == tb.id {
                ui.cv.fill(R::new(r.x - 8, r.y, 3, r.h), t.red);
            }
            y += ROW_H;
        }
        y += 6;
    }
    let side_full = y + st.stab_scroll - side.y;
    st.stab_h.set(side_full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(side.right() - 5, side.y + 2, 4, side.h - 4), side.h, side_full, st.stab_scroll);
    // содержимое: фон-зона для колеса, вкладка со сдвигом, полоса прокрутки справа
    let body = body_rect(w, h, sw, false);
    let tb = find(st.stab).unwrap_or(&GROUPS[0].1[0]);
    let off = if tb.own_scroll { 0 } else { scroll_of(st) };
    ui.zone(R::new(side.right() + 1, 31, fr.right() - side.right() - 2, fr.h - 32), Act::SScroll, Cur::Default);
    ui.cv.push_clip(R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8));
    ui.cv.reach = i32::MIN;
    (tb.draw)(ui, st, R::new(body.x, body.y - off, body.w, body.h));
    let full = if tb.own_scroll { body.h } else { ui.cv.reach.saturating_add(off + 12 - body.y).max(body.h) };
    st.sscroll_h.set(full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(body.right() + 18, body.y, 4, body.h), body.h, full, off);
}

fn draw_modern(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let saved_t = ui.t;
    let saved_shade = ui.cv.shade;
    let saved_slab = ui.cv.slab_buttons;
    let saved_glass = ui.cv.slab_glass;
    let is_glass = st.set.settings_paper_mode == "glass";
    let pt = studio_theme(st, saved_t);
    ui.t = pt;
    ui.cv.shade = pt.shade;
    ui.cv.slab_buttons = true;
    ui.cv.slab_glass = is_glass;
    let t = ui.t;
    let s = &st.set;
    let tabs_mode = s.settings_tabs_mode.as_str();

    // Transparent outer gutters — clicking far outside closes Settings
    ui.zone(R::new(0, 0, w, h), Act::CloseModal, Cur::Default);

    // Main Settings window frame (pixel-locked to horizontal center across inline / drop-left / drop-right)
    let (drop_pad, fr) = modern_frame_rect(s, w, h);
    if is_glass {
        ui.frame(fr, false);
    } else {
        ui.cv.rounded_fill(R::new(fr.x + 2, fr.y + 5, fr.w, fr.h), 6, crate::gfx::C(if t.light { 0x18000000 } else { 0x42000000 }));
        ui.cv.rounded_fill(R::new(fr.x + 1, fr.y + 3, fr.w, fr.h), 6, crate::gfx::C(if t.light { 0x12000000 } else { 0x30000000 }));
        ui.cv.rounded_fill(fr, 6, t.bg);
        ui.cv.rounded_outline(fr, 6, 1, t.border);
        ui.zone(fr, Act::Block, Cur::Default);
    }
    // Safe 24px outer halo around the Settings frame so edge misses don't close it
    ui.zone(
        R::new((fr.x - 24).max(0), (fr.y - 24).max(0), (fr.w + 48).min(w), (fr.h + 48).min(h)),
        Act::Block,
        Cur::Default,
    );

    // ── Left-Center Aligned Floating Rail (Home Gate + Category Buttons 01..04, Strictly Clipped Outside fr) ─
    let is_home = st.stab == "home";
    let active_gi = group_idx_of(st.stab);
    let open_gi = if tabs_mode == "left" || tabs_mode == "right" {
        st.srail_open.map(|(g, _)| g)
    } else {
        None
    };
    let home_h = 54;
    let home_sep = 12;
    let tab_h = 80;
    let tab_gap = 8;
    let cats_h = GROUPS.len() as i32 * tab_h + (GROUPS.len().saturating_sub(1) as i32) * tab_gap;
    let total_rail_h = home_h + home_sep + cats_h;
    let rail_y0 = fr.y + ((fr.h - total_rail_h) / 2).max(20);
    let tab_y0 = rail_y0 + home_h + home_sep;
    let rail_gap = 8;
    let rail_right = (fr.x - rail_gap).max(drop_pad + 36);
    let rail_base_left = drop_pad + 6;

    // Safe click radius around left rail buttons (72px left, 56px above/below):
    // slight misses stay inside Settings, while clicking far outside closes it.
    let rail_safe_x = (drop_pad - 72).max(0);
    let rail_safe_y = (rail_y0 - 56).max(0);
    let rail_safe_w = (fr.x + 16 - rail_safe_x).max(0);
    let rail_safe_h = ((rail_y0 + total_rail_h + 56).min(h) - rail_safe_y).max(0);
    ui.zone(R::new(rail_safe_x, rail_safe_y, rail_safe_w, rail_safe_h), Act::Block, Cur::Default);
    ui.cv.push_clip(R::new(drop_pad, 0, (fr.x - drop_pad - 2).max(0), h));
    // Home gate button at top of left-center rail
    {
        let hit = R::new(drop_pad, rail_y0, (fr.x - drop_pad - 2).max(0), home_h);
        let hov = ui.hover(hit);
        let x_left = if is_home { drop_pad + 4 } else if hov { drop_pad + 5 } else { rail_base_left };
        let tw = (rail_right - x_left).max(32);
        let tr = R::new(x_left, rail_y0, tw, home_h);
        if is_glass {
            ui.cv.blur_rect(tr, 2);
            let fill = if is_home {
                if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.56)
                } else {
                    t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.10).alpha((t.glass * 0.72).clamp(0.36, 0.68))
                }
            } else if hov {
                if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.42)
                } else {
                    t.panel.alpha((t.glass * 0.70).clamp(0.30, 0.62))
                }
            } else {
                t.glass_bg()
            };
            let bd = if is_home {
                t.red
            } else if hov {
                t.border.alpha(0.85)
            } else if t.light {
                crate::gfx::C::hex(0x000000).alpha(0.18)
            } else {
                crate::gfx::C::hex(0xffffff).alpha(0.18)
            };
            ui.cv.glass_slab(tr, 4, fill, bd, false);
        } else {
            let fill = if is_home {
                if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.surface_hi }
            } else if hov {
                t.panel
            } else if t.light {
                crate::gfx::C::hex(0xeae6de)
            } else {
                t.bg.lerp(t.panel, 0.65)
            };
            let bd = if is_home { t.red } else if hov { t.border } else { t.border.alpha(0.8) };
            ui.cv.rounded_fill(R::new(tr.x - 1, tr.y + 3, tr.w, tr.h), 4, crate::gfx::C(if t.light { 0x16000000 } else { 0x30000000 }));
            ui.cv.rounded_fill(tr, 4, fill);
            ui.cv.rounded_outline(tr, 4, 1, bd);
        }
        if is_home {
            ui.cv.rounded_fill(R::new(tr.x + 2, tr.y + 11, 3, tr.h - 22), 1, t.red);
        }
        let ic_col = if is_home { t.red } else if hov { t.text_hi } else { t.text_dim };
        ui.cv.icon("home", tr.x + (tr.w - 14) / 2 + if is_home { 1 } else { 0 }, tr.cy() - 7, 2, ic_col);
        ui.zone(hit, Act::SCycle("shome"), Cur::Pointer);
    }
    for gi in 0..GROUPS.len() {
        let ty = tab_y0 + gi as i32 * (tab_h + tab_gap);
        let is_cur = !is_home && active_gi == gi;
        let is_open = open_gi == Some(gi);
        let hit = R::new(drop_pad, ty, (fr.x - drop_pad - 2).max(0), tab_h);
        let hov = ui.hover(hit);
        let x_left = if is_open || is_cur { drop_pad + 4 } else if hov { drop_pad + 5 } else { rail_base_left };
        let tw = (rail_right - x_left).max(32);
        let tr = R::new(x_left, ty, tw, tab_h);
        if is_glass {
            ui.cv.blur_rect(tr, 2);
            let fill = if is_open || is_cur {
                if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.56)
                } else {
                    t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.10).alpha((t.glass * 0.72).clamp(0.36, 0.68))
                }
            } else if hov {
                if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.42)
                } else {
                    t.panel.alpha((t.glass * 0.70).clamp(0.30, 0.62))
                }
            } else {
                t.glass_bg()
            };
            let bd = if is_open || is_cur {
                t.red
            } else if hov {
                t.border.alpha(0.85)
            } else if t.light {
                crate::gfx::C::hex(0x000000).alpha(0.18)
            } else {
                crate::gfx::C::hex(0xffffff).alpha(0.18)
            };
            ui.cv.glass_slab(tr, 4, fill, bd, false);
        } else {
            let fill = if is_open || is_cur {
                if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.surface_hi }
            } else if hov {
                t.panel
            } else if t.light {
                crate::gfx::C::hex(0xeae6de)
            } else {
                t.bg.lerp(t.panel, 0.65)
            };
            let bd = if is_open || is_cur { t.red } else if hov { t.border } else { t.border.alpha(0.8) };
            // Cast shadow strictly down-left inside the detached rail — zero overlap on Settings frame
            ui.cv.rounded_fill(R::new(tr.x - 1, tr.y + 3, tr.w, tr.h), 4, crate::gfx::C(if t.light { 0x16000000 } else { 0x30000000 }));
            ui.cv.rounded_fill(tr, 4, fill);
            ui.cv.rounded_outline(tr, 4, 1, bd);
        }
        if is_open || is_cur {
            let bar_x = if tabs_mode == "left" && is_open { tr.right() - 5 } else { tr.x + 2 };
            ui.cv.rounded_fill(R::new(bar_x, tr.y + 14, 3, tr.h - 28), 1, t.red);
        }
        let ic_col = if is_open || is_cur { t.red } else if hov { t.text_hi } else { t.text_dim };
        ui.cv.icon(group_icon(gi), tr.x + (tr.w - 14) / 2 + if is_cur || is_open { 1 } else { 0 }, tr.y + 20, 2, ic_col);
        let num = format!("{:02}", gi + 1);
        ui.cv.text_center(ui.f, PX, R::new(tr.x + 2, tr.y + 44, tr.w - 4, 18), &num, if is_open || is_cur { t.text_hi } else { t.text_faint });
        ui.zone(hit, Act::SCycle(group_cycle_act(gi)), Cur::Pointer);
    }
    ui.cv.pop_clip();

    // ── Studio Header (46px, draggable) ─────────────────────────────────────
    let head = R::new(fr.x + 1, fr.y + 1, fr.w - 2, MODERN_HEAD_H);
    if is_glass {
        ui.cv.fill(head, t.panel.alpha((t.glass * 0.45).clamp(0.14, 0.42)));
    } else {
        ui.cv.rounded_fill(R::new(head.x, head.y, head.w, head.h + 10), 5, t.panel);
        ui.cv.fill(R::new(head.x, head.bottom(), head.w, 12), t.bg);
    }
    ui.cv.fill(R::new(head.x + 12, head.bottom() - 1, head.w - 24, 1), t.border.alpha(if is_glass { 0.55 } else { 0.75 }));
    ui.zone(head, Act::MDrag, Cur::Default);

    let tb = find(st.stab).unwrap_or(&GROUPS[0].1[0]);
    let sub = crate::tf!("yami {} · {:.0} МБ", "yami {} · {:.0} MB", "yami {} · {:.0} MB", env!("CARGO_PKG_VERSION"), st.rss);
    if is_home {
        ui.cv.icon("home", head.x + 20, head.cy() - 7, 2, t.red);
        let tw = ui.cv.text_in(ui.f, PX, R::new(head.x + 40, head.y, 140, head.h - 1), "Home", t.text_hi);
        ui.cv.text_in(ui.f, PX, R::new(head.x + 52 + tw, head.y, 185, head.h - 1), &sub, t.text_faint);
    } else {
        let grp_name = group_of(tb.id);
        ui.cv.icon(group_icon(active_gi), head.x + 20, head.cy() - 7, 2, t.text_dim);
        let gw = ui.text_in(PX, R::new(head.x + 40, head.y, 170, head.h - 1), grp_name, t.text_dim);
        let sep_x = head.x + 40 + gw + 8;
        ui.cv.icon("right", sep_x, head.cy() - 7, 2, t.text_faint);
        ui.cv.icon(tb.icon, sep_x + 20, head.cy() - 7, 2, t.red);
        let tw = ui.text_in(PX, R::new(sep_x + 40, head.y, 190, head.h - 1), tb.name, t.text_hi);
        ui.cv.text_in(ui.f, PX, R::new(sep_x + 52 + tw, head.y, 175, head.h - 1), &sub, t.text_faint);
    }

    // No close icon button on the Settings window frame (close via clicking far outside or Esc)

    // ── Compute Drop-Right Push Width (Zero Overlap with Content Sheet) ─────
    let sheet = R::new(fr.x + 1, head.bottom(), fr.w - 2, fr.bottom() - head.bottom() - 1);
    let push_e = if tabs_mode == "right" {
        if let Some((_, opened_at)) = st.srail_open {
            if s.anim() {
                let dur = 160.0 * s.anim_speed.max(0.1);
                let p = (opened_at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                if p < 1.0 {
                    ui.anim = true;
                    1.0 - (1.0 - p).powi(3)
                } else {
                    1.0
                }
            } else {
                1.0
            }
        } else {
            0.0
        }
    } else {
        0.0
    };
    let push_w = if push_e > 0.0 {
        (RIGHT_PUSH_W as f32 * push_e).round() as i32
    } else {
        0
    };

    // ── Drop-Right Push-Aside Sidebar (Inside Left Edge of Settings, Pushes Content Right) ─
    if tabs_mode == "right" && push_w > 4 {
        if let Some((rgi, _)) = st.srail_open {
            let items = group_tabs(st, rgi);
            let sb = R::new(sheet.x, sheet.y, push_w, sheet.h);
            let sb_bg = if is_glass {
                if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.18)
                } else {
                    crate::gfx::C::hex(0x000000).alpha(0.18)
                }
            } else {
                t.panel
            };
            ui.cv.fill(sb, sb_bg);
            ui.cv.fill(R::new(sb.right() - 1, sb.y + 8, 1, (sb.h - 16).max(0)), t.border.alpha(0.70));
            ui.zone(sb, Act::Block, Cur::Default);

            if push_w >= 48 && !items.is_empty() {
                ui.cv.push_clip(R::new(sb.x + 2, sb.y + 2, (sb.w - 4).max(0), (sb.h - 4).max(0)));
                let pad_x = 12;
                let row_h = 34;
                let row_gap = 6;
                let hdr_h = 32;
                let full_list_h = items.len() as i32 * row_h + items.len().saturating_sub(1) as i32 * row_gap;
                let max_list_h = (sb.h - hdr_h - 44).min(360).max(120);
                let list_h = full_list_h.min(max_list_h);
                let block_h = hdr_h + 10 + list_h;
                let btn_cy = tab_y0 + rgi as i32 * (tab_h + tab_gap) + tab_h / 2;
                let by = (btn_cy - block_h / 2).clamp(sb.y + 14, (sb.bottom() - block_h - 14).max(sb.y + 14));
                let ix0 = sb.x + pad_x;
                let iw = (RIGHT_PUSH_W - pad_x * 2).max(40);

                // Category header + collapse button
                ui.cv.icon(group_icon(rgi), ix0 + 2, by + 9, 2, t.red);
                let gtitle = GROUPS.get(rgi).map(|(n, _)| *n).unwrap_or("");
                ui.text_in(PX, R::new(ix0 + 22, by + 4, (iw - 46).max(0), 22), gtitle, t.text_hi);
                let col_r = R::new(ix0 + iw - 22, by + 4, 22, 22);
                ui.button(col_r, "", "left", Tone::Ghost, false, true, Act::SCycle("srail_close"));
                ui.cv.fill(R::new(ix0, by + hdr_h, iw, 1), t.border.alpha(0.55));

                // Scrollable sub-tab rows
                let list_r = R::new(ix0, by + hdr_h + 10, iw, list_h);
                let need_scroll = full_list_h > list_r.h;
                let item_w = if need_scroll { (list_r.w - 8).max(20) } else { list_r.w };
                let max_sc = (full_list_h - list_r.h).max(0);
                st.stab_h.set(max_sc);
                let sc = st.srail_scroll.clamp(0, max_sc);

                ui.zone(list_r, Act::SSideScroll, Cur::Default);
                ui.cv.push_clip(list_r);
                let mut iy = list_r.y - sc;
                for item in &items {
                    let ir = R::new(list_r.x, iy, item_w, row_h);
                    let sel = st.stab == item.id;
                    let hov = ui.hover(ir);
                    let down = hov && ui.down;
                    if sel {
                        if is_glass {
                            let sbg = if t.light {
                                crate::gfx::C::hex(0xffffff).alpha(0.58)
                            } else {
                                t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.14).alpha(0.36)
                            };
                            ui.cv.glass_slab(ir, 4, sbg, t.red.alpha(0.85), down);
                        } else {
                            let sbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                            ui.cv.slab_3d(ir, 4, sbg, down);
                        }
                    } else if hov {
                        let hbg = if is_glass {
                            crate::gfx::C::hex(0xffffff).alpha(if t.light { 0.28 } else { 0.10 })
                        } else {
                            t.surface.alpha(0.85)
                        };
                        ui.cv.rounded_fill(ir, 4, hbg);
                    } else if is_glass {
                        let ibg = if t.light {
                            crate::gfx::C::hex(0x000000).alpha(0.05)
                        } else {
                            crate::gfx::C::hex(0x000000).alpha(0.16)
                        };
                        ui.cv.rounded_fill(ir, 4, ibg);
                    } else {
                        ui.cv.rounded_fill(ir, 4, t.surface.alpha(0.45));
                    }
                    let (dx, dy) = if sel && down {
                        if is_glass { (0, 1) } else { (-1, 2) }
                    } else {
                        (0, 0)
                    };
                    let fg = if sel || hov { t.text_hi } else { t.text };
                    ui.cv.icon(item.icon, ir.x + 10 + dx, ir.cy() - 7 + dy, 2, if sel { t.red } else { t.text_dim });
                    ui.text_in(PX, R::new(ir.x + 32 + dx, ir.y + dy, (ir.w - 40).max(0), ir.h), item.name, fg);
                    ui.zone(ir, Act::STab(item.id), Cur::Pointer);
                    iy += row_h + row_gap;
                }
                ui.cv.pop_clip();
                if need_scroll {
                    scrollbar(ui, R::new(list_r.right() - 4, list_r.y, 4, list_r.h), list_r.h, full_list_h, sc);
                }
                ui.cv.pop_clip();
            }
        }
    }

    // ── Inline Recessed Sub-Tab Tray (shown in "inline" mode outside Home) ─
    let show_subtabs = tabs_mode == "inline" && !is_home;
    let body = body_rect_for(s, w, h, 0, show_subtabs, push_w);
    let tray_y = head.bottom() + 10;
    let tray_h = 34;

    if show_subtabs {
        let sub_tabs: Vec<&Tab> = group_tabs(st, active_gi);
        let well_bg = if is_glass {
            if t.light { crate::gfx::C::hex(0x000000).alpha(0.08) } else { crate::gfx::C::hex(0x000000).alpha(0.24) }
        } else if t.light {
            crate::gfx::C::hex(0xebe7df)
        } else {
            t.code_bg
        };
        let well_bd = if is_glass {
            if t.light { crate::gfx::C::hex(0x000000).alpha(0.15) } else { crate::gfx::C::hex(0xffffff).alpha(0.16) }
        } else if t.light {
            crate::gfx::C::hex(0xdad4c9)
        } else {
            t.border
        };

        if sub_tabs.is_empty() {
            let empty_r = R::new(body.x, tray_y, body.w, tray_h);
            ui.cv.tactile_well(empty_r, 4, well_bg, well_bd, t.light);
            ui.cv.text_center(ui.f, PX, empty_r, "No matching settings", t.text_faint);
        } else {
            let gap = 4;
            let pad_x = 4;
            let raw_ws: Vec<i32> = sub_tabs.iter().map(|item| (ui.w(PX, item.name) + 36).clamp(72, 180)).collect();
            let raw_sum: i32 = raw_ws.iter().sum::<i32>() + gap * (sub_tabs.len().saturating_sub(1) as i32) + pad_x * 2;
            let tray_w = raw_sum.min(body.w);
            let tray = R::new(body.x, tray_y, tray_w, tray_h);
            ui.cv.tactile_well(tray, 4, well_bg, well_bd, t.light);

            let avail = (tray.w - pad_x * 2 - gap * (sub_tabs.len().saturating_sub(1) as i32)).max(40);
            let raw_inner: i32 = raw_ws.iter().sum::<i32>().max(1);
            let mut px = tray.x + pad_x;
            for (i, (item, rw)) in sub_tabs.iter().zip(raw_ws.iter()).enumerate() {
                let pw = if raw_sum <= body.w {
                    *rw
                } else if i + 1 == sub_tabs.len() {
                    (tray.right() - pad_x - px).max(36)
                } else {
                    ((*rw as i64 * avail as i64) / raw_inner as i64).max(36) as i32
                };
                let sr = R::new(px, tray.y + 3, pw, tray.h - 6);
                let sel = st.stab == item.id;
                let hov = ui.hover(sr);
                let down = hov && ui.down;
                if sel {
                    if is_glass {
                        let sbg = if t.light {
                            crate::gfx::C::hex(0xffffff).alpha(0.54)
                        } else {
                            t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.14).alpha(0.30)
                        };
                        ui.cv.glass_slab(sr, 4, sbg, t.red.alpha(0.78), down);
                    } else {
                        let sbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                        ui.cv.slab_3d(sr, 4, sbg, down);
                    }
                } else if hov {
                    let hbg = if is_glass {
                        crate::gfx::C::hex(0xffffff).alpha(if t.light { 0.24 } else { 0.08 })
                    } else {
                        t.panel.alpha(0.65)
                    };
                    ui.cv.rounded_fill(sr, 4, hbg);
                }
                let fg = if sel || hov { t.text_hi } else { t.text_dim };
                let (dx, dy) = if sel && down {
                    if is_glass { (0, 1) } else { (-1, 2) }
                } else {
                    (0, 0)
                };
                let tw_i = ui.w(PX, item.name);
                let show_icon = tw_i + 26 <= sr.w;
                if show_icon {
                    let total = 14 + 6 + tw_i;
                    let ix = sr.x + (sr.w - total) / 2 + dx;
                    ui.cv.icon(item.icon, ix, sr.cy() - 7 + dy, 2, if sel { t.red } else { fg });
                    ui.text_in(PX, R::new(ix + 20, sr.y + dy, (sr.right() - (ix + 20) - 4).max(0), sr.h), item.name, fg);
                } else {
                    ui.text_center(PX, R::new(sr.x + 4 + dx, sr.y + dy, (sr.w - 8).max(0), sr.h), item.name, fg);
                }
                ui.zone(sr, Act::STab(item.id), Cur::Pointer);
                px += pw + gap;
            }

            // Right-aligned subtle category position indicator when there is open space beside the tray
            let rem_x = tray.right() + 14;
            let rem_w = body.right() - rem_x;
            if rem_w >= 86 {
                let idx_in_g = sub_tabs.iter().position(|item| item.id == st.stab).map(|i| i + 1).unwrap_or(1);
                let badge_txt = format!("{:02} / {:02}", idx_in_g, sub_tabs.len());
                ui.cv.text_right(ui.f, PX, R::new(rem_x, tray.y, rem_w, tray.h), &badge_txt, t.text_faint);
            }
        }
    }

    // ── Full-Width Settings Content Sheet (Cleanly Pushed Right in "right" Mode) ─
    let scroll_top = if show_subtabs { tray_y + tray_h + 4 } else { head.bottom() + 4 };
    ui.zone(
        R::new(sheet.x + push_w, scroll_top, (sheet.w - push_w).max(40), (sheet.bottom() - scroll_top).max(40)),
        Act::SScroll,
        Cur::Default,
    );

    let (slide_x, flip_alpha) = if s.anim() {
        if let Some((at, dir)) = st.stab_anim {
            let dur = 180.0 * s.anim_speed.max(0.1);
            let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            if p < 1.0 {
                ui.anim = true;
                let e = 1.0 - (1.0 - p).powi(3);
                ((dir as f32 * (1.0 - e) * 32.0).round() as i32, 0.30 + 0.70 * e)
            } else {
                (0, 1.0)
            }
        } else {
            (0, 1.0)
        }
    } else {
        (0, 1.0)
    };

    let off = if !is_home && tb.own_scroll { 0 } else { scroll_of(st) };
    ui.cv.push_clip(R::new(body.x - 6, body.y - 6, body.w + 12, body.h + 12));
    let prev_ox = ui.cv.ox;
    let prev_op = ui.cv.opacity;
    ui.cv.ox += slide_x;
    ui.cv.opacity *= flip_alpha;
    ui.cv.reach = i32::MIN;
    if is_home {
        draw_home_gate(ui, st, R::new(body.x, body.y - off, body.w, body.h), is_glass);
    } else {
        (tb.draw)(ui, st, R::new(body.x, body.y - off, body.w, body.h));
    }
    let bot_pad = if is_home { 0 } else { 26 };
    let full = if !is_home && tb.own_scroll { body.h } else { ui.cv.reach.saturating_add(off + bot_pad - body.y).max(body.h) };
    ui.cv.ox = prev_ox;
    ui.cv.opacity = prev_op;
    st.sscroll_h.set(full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(fr.right() - 10, body.y, 4, body.h), body.h, full, off);

    // ── Drop-Left Detached Floating Menu (Strictly to the Left of Buttons 01..04, Zero Overlap) ─
    if tabs_mode == "left" && drop_pad >= 120 {
        if let Some((lgi, opened_at)) = st.srail_open {
            let items = group_tabs(st, lgi);
            if !items.is_empty() {
                let e = if s.anim() {
                    let dur = 160.0 * s.anim_speed.max(0.1);
                    let p = (opened_at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                    if p < 1.0 {
                        ui.anim = true;
                        1.0 - (1.0 - p).powi(3)
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };

                let row_h = 34;
                let row_gap = 6;
                let hdr_h = 32;
                let pad_y = 10;
                let full_list_h = items.len() as i32 * row_h + items.len().saturating_sub(1) as i32 * row_gap;
                let max_panel_h = (fr.h - 48).min(254).max(150);
                let panel_h = (hdr_h + pad_y * 2 + full_list_h).min(max_panel_h).max(tab_h);

                let full_w = (drop_pad - 10).clamp(152, 188);
                let cur_w = (full_w as f32 * e).round().max(18.0) as i32;
                let menu_right = (drop_pad - 4).max(cur_w + 2);
                let px = (menu_right - cur_w).max(2);
                let btn_cy = tab_y0 + lgi as i32 * (tab_h + tab_gap) + tab_h / 2;
                let py = (btn_cy - panel_h / 2).clamp(fr.y + 16, (fr.bottom() - panel_h - 16).max(fr.y + 16));
                let pr = R::new(px, py, cur_w, panel_h);

                // Strictly clipped to left of the rail buttons so zero shadow ever touches buttons or Settings
                ui.cv.push_clip(R::new(0, 0, (drop_pad + 2).max(0), h));
                if is_glass {
                    ui.cv.blur_rect(pr, 2);
                    let pbg = if t.light {
                        crate::gfx::C::hex(0xffffff).alpha(0.68)
                    } else {
                        t.panel.alpha((t.glass * 0.85).clamp(0.45, 0.78))
                    };
                    ui.cv.glass_slab(pr, 6, pbg, t.red.alpha(0.85), false);
                } else {
                    let pbg = if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.panel };
                    ui.cv.tactile_card(pr, 6, pbg, t.red, t.light);
                }
                // Accent anchor tab on the right edge facing the clicked left-center button
                let tab_y = (btn_cy - 10).clamp(pr.y + 8, (pr.bottom() - 28).max(pr.y + 8));
                ui.cv.rounded_fill(R::new(pr.right() - 4, tab_y, 3, 20), 1, t.red);
                // Safe 36px halo around drop-left submenu + bridge to the left rail buttons
                let sub_x = (pr.x - 36).max(0);
                let sub_y = (pr.y - 36).max(0);
                let sub_w = ((drop_pad + 16) - sub_x).max(pr.w + 36);
                let sub_h = ((pr.bottom() + 36).min(h) - sub_y).max(pr.h);
                ui.zone(R::new(sub_x, sub_y, sub_w, sub_h), Act::Block, Cur::Default);

                if cur_w >= 48 {
                    let inner_x = pr.x + 10;
                    let inner_w = (pr.w - 20).max(0);
                    ui.cv.push_clip(R::new(pr.x + 4, pr.y + 4, (pr.w - 8).max(0), (pr.h - 8).max(0)));
                    // Header row: category title + collapse right chevron
                    ui.cv.icon("down", inner_x + 1, pr.y + 10, 2, t.red);
                    let gtitle = GROUPS.get(lgi).map(|(n, _)| *n).unwrap_or("");
                    ui.text_in(PX, R::new(inner_x + 20, pr.y + 5, (inner_w - 22).max(0), 22), gtitle, t.text_hi);
                    ui.cv.fill(R::new(inner_x, pr.y + hdr_h, inner_w, 1), t.border.alpha(0.55));

                    // Scrollable sub-tab options list
                    let list_r = R::new(inner_x, pr.y + hdr_h + 8, inner_w, (pr.h - hdr_h - 16).max(32));
                    let need_scroll = full_list_h > list_r.h;
                    let item_w = if need_scroll { (list_r.w - 8).max(20) } else { list_r.w };
                    let max_sc = (full_list_h - list_r.h).max(0);
                    st.stab_h.set(max_sc);
                    let sc = st.srail_scroll.clamp(0, max_sc);

                    ui.zone(list_r, Act::SSideScroll, Cur::Default);
                    ui.cv.push_clip(list_r);
                    let mut iy = list_r.y - sc;
                    for item in &items {
                        let ir = R::new(list_r.x, iy, item_w, row_h);
                        let sel = st.stab == item.id;
                        let hov = ui.hover(ir);
                        let down = hov && ui.down;
                        if sel {
                            if is_glass {
                                let sbg = if t.light {
                                    crate::gfx::C::hex(0xffffff).alpha(0.60)
                                } else {
                                    t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.14).alpha(0.38)
                                };
                                ui.cv.glass_slab(ir, 4, sbg, t.red.alpha(0.85), down);
                            } else {
                                let sbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                                ui.cv.slab_3d(ir, 4, sbg, down);
                            }
                        } else if hov {
                            let hbg = if is_glass {
                                crate::gfx::C::hex(0xffffff).alpha(if t.light { 0.28 } else { 0.10 })
                            } else {
                                t.surface.alpha(0.85)
                            };
                            ui.cv.rounded_fill(ir, 4, hbg);
                        } else if is_glass {
                            let ibg = if t.light {
                                crate::gfx::C::hex(0x000000).alpha(0.05)
                            } else {
                                crate::gfx::C::hex(0x000000).alpha(0.18)
                            };
                            ui.cv.rounded_fill(ir, 4, ibg);
                        } else {
                            ui.cv.rounded_fill(ir, 4, t.surface.alpha(0.48));
                        }
                        let (dx, dy) = if sel && down {
                            if is_glass { (0, 1) } else { (-1, 2) }
                        } else {
                            (0, 0)
                        };
                        let fg = if sel || hov { t.text_hi } else { t.text };
                        ui.cv.icon(item.icon, ir.x + 8 + dx, ir.cy() - 7 + dy, 2, if sel { t.red } else { t.text_dim });
                        ui.text_in(PX, R::new(ir.x + 28 + dx, ir.y + dy, (ir.w - 34).max(0), ir.h), item.name, fg);
                        ui.zone(ir, Act::STab(item.id), Cur::Pointer);
                        iy += row_h + row_gap;
                    }
                    ui.cv.pop_clip();
                    if need_scroll {
                        scrollbar(ui, R::new(list_r.right() - 4, list_r.y, 4, list_r.h), list_r.h, full_list_h, sc);
                    }
                    ui.cv.pop_clip();
                }
                ui.cv.pop_clip();
            }
        }
    }

    // ── Animated Keyboard Card-Travel Reticle (Space -> hjkl, 0% idle CPU once settled) ─
    if st.skbd_on && st.snav_open.is_none() && st.field_focus.is_none() {
        let fzones = focusable_zones(&ui.zones);
        let body_buf = R::new(body.x + ui.cv.ox, body.y + ui.cv.oy, body.w, body.h);
        let fr_buf = R::new(fr.x + ui.cv.ox, fr.y + ui.cv.oy, fr.w, fr.h);
        let target_r = match st.skbd_rect.get() {
            Some(cur) if slide_x == 0 => {
                // Re-anchor cleanly to nearest live zone if layout shifted slightly (e.g. toggle/resize)
                let (cx, cy) = (cur.x + cur.w / 2, cur.y + cur.h / 2);
                let snapped = fzones
                    .iter()
                    .min_by_key(|(zr, _)| {
                        let (zx, zy) = (zr.x + zr.w / 2, zr.y + zr.h / 2);
                        (zx - cx).abs() + (zy - cy).abs()
                    })
                    .filter(|(zr, _)| {
                        let (zx, zy) = (zr.x + zr.w / 2, zr.y + zr.h / 2);
                        (zx - cx).abs() <= 44 && (zy - cy).abs() <= 44
                    })
                    .map(|(zr, _)| *zr)
                    .or_else(|| pick_initial_focus(&fzones, body_buf, st.srail_open.is_some(), drop_pad + ui.cv.ox, fr_buf, tabs_mode));
                if let Some(r) = snapped {
                    st.skbd_rect.set(Some(r));
                    r
                } else {
                    cur
                }
            }
            _ => {
                let picked = pick_initial_focus(&fzones, body_buf, st.srail_open.is_some(), drop_pad + ui.cv.ox, fr_buf, tabs_mode);
                if slide_x == 0 {
                    if let Some(r) = picked {
                        st.skbd_rect.set(Some(r));
                    }
                }
                picked.unwrap_or_default()
            }
        };
        if !target_r.empty() {
            let cur_r = if s.anim() {
                if let Some((from_r, at)) = st.skbd_anim {
                    let dur = 145.0 * s.anim_speed.max(0.1);
                    let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                    if p < 1.0 {
                        ui.anim = true;
                        let e = 1.0 - (1.0 - p).powi(3);
                        let lerp_i = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
                        let bloom = ((p * std::f32::consts::PI).sin() * 2.0).round() as i32;
                        R::new(
                            lerp_i(from_r.x, target_r.x) - bloom,
                            lerp_i(from_r.y, target_r.y) - bloom,
                            (lerp_i(from_r.w, target_r.w) + bloom * 2).max(8),
                            (lerp_i(from_r.h, target_r.h) + bloom * 2).max(8),
                        )
                    } else {
                        target_r
                    }
                } else {
                    target_r
                }
            } else {
                target_r
            };

            let prev_ox = ui.cv.ox;
            let prev_oy = ui.cv.oy;
            ui.cv.ox = 0;
            ui.cv.oy = 0;
            let wash = t.red.alpha(if t.light { 0.08 } else { 0.12 });
            ui.cv.rounded_fill(cur_r, 4, wash);
            let halo = R::new(cur_r.x - 4, cur_r.y - 4, cur_r.w + 8, cur_r.h + 8);
            ui.cv.rounded_outline(halo, 6, 1, t.red.alpha(0.32));
            let ring = R::new(cur_r.x - 2, cur_r.y - 2, cur_r.w + 4, cur_r.h + 4);
            ui.cv.rounded_outline(ring, 5, 2, t.red);
            // Crisp corner reticle ticks for tactile keyboard travel feel
            let tick = t.ember;
            let len = 7.min(ring.w / 4).min(ring.h / 3).max(4);
            // Top-left
            ui.cv.fill(R::new(ring.x, ring.y, len, 2), tick);
            ui.cv.fill(R::new(ring.x, ring.y, 2, len), tick);
            // Top-right
            ui.cv.fill(R::new(ring.right() - len, ring.y, len, 2), tick);
            ui.cv.fill(R::new(ring.right() - 2, ring.y, 2, len), tick);
            // Bottom-left
            ui.cv.fill(R::new(ring.x, ring.bottom() - 2, len, 2), tick);
            ui.cv.fill(R::new(ring.x, ring.bottom() - len, 2, len), tick);
            // Bottom-right
            ui.cv.fill(R::new(ring.right() - len, ring.bottom() - 2, len, 2), tick);
            ui.cv.fill(R::new(ring.right() - 2, ring.bottom() - len, 2, len), tick);
            ui.cv.ox = prev_ox;
            ui.cv.oy = prev_oy;
        }
    }

    // ── Space Quick-Nav Card Strip + Instant Type-to-Search All Settings & Locations ─
    if let Some((ngi, nci, _, opened_at)) = st.snav_open {
        // Click anywhere outside the floating cards / search deck to dismiss (zero dark scrim)
        ui.zone(fr, Act::SCycle("snav_close"), Cur::Default);

        let pop_e = if s.anim() {
            let dur = 145.0 * s.anim_speed.max(0.1);
            let p = (opened_at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            if p < 1.0 {
                ui.anim = true;
                1.0 - (1.0 - p).powi(3)
            } else {
                1.0
            }
        } else {
            1.0
        };
        let lift_y = ((1.0 - pop_e) * 16.0).round() as i32;
        let prev_op = ui.cv.opacity;
        ui.cv.opacity *= 0.28 + 0.72 * pop_e;

        let q_search = st.sfind.text.trim();
        if !q_search.is_empty() {
            // ── Mode B: Ranked All-Settings Location Search Deck ────────────
            let hits = settings_sfind_results(st, q_search);
            let show_n = hits.len().min(8);
            let sel_idx = if show_n == 0 { 0 } else { nci.min(show_n - 1) };

            let deck_w = (fr.w - 96).clamp(580, 760);
            let in_h = 42;
            let row_h = 46;
            let row_gap = 6;
            let foot_h = 28;
            let list_h = if show_n == 0 {
                64
            } else {
                show_n as i32 * row_h + (show_n.saturating_sub(1) as i32) * row_gap
            };
            let deck_h = 12 + in_h + 12 + list_h + 10 + foot_h + 10;
            let deck = R::new(
                fr.x + (fr.w - deck_w) / 2,
                fr.y + ((fr.h - deck_h) / 2).max(24) + lift_y,
                deck_w,
                deck_h,
            );

            if is_glass {
                ui.cv.blur_rect(deck, 2);
                let dbg = if t.light {
                    crate::gfx::C::hex(0xffffff).alpha(0.92)
                } else {
                    t.bg.lerp(t.panel, 0.56).alpha(0.92)
                };
                ui.cv.glass_slab(deck, 8, dbg, t.red.alpha(0.88), false);
            } else {
                let dbg = if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.panel };
                ui.cv.tactile_card(deck, 8, dbg, t.red, t.light);
            }
            ui.zone(deck, Act::Block, Cur::Default);

            // Top Search Input Well
            let in_r = R::new(deck.x + 14, deck.y + 12, deck.w - 28, in_h);
            let well_bg = if is_glass {
                if t.light { crate::gfx::C::hex(0x000000).alpha(0.06) } else { crate::gfx::C::hex(0x000000).alpha(0.26) }
            } else if t.light {
                crate::gfx::C::hex(0xebe7df)
            } else {
                t.code_bg
            };
            ui.cv.tactile_well(in_r, 5, well_bg, t.red.alpha(0.82), t.light);
            ui.cv.icon("search", in_r.x + 13, in_r.cy() - 7, 2, t.red);

            let clr_r = R::new(in_r.right() - 34, in_r.cy() - 12, 24, 24);
            ui.button(clr_r, "", "close", Tone::Ghost, false, true, Act::SCycle("sfind_clear"));

            let cnt_txt = if hits.is_empty() {
                "0 matches".to_string()
            } else if hits.len() > show_n {
                format!("{} of {} matches", show_n, hits.len())
            } else if hits.len() == 1 {
                "1 match".to_string()
            } else {
                format!("{} matches", hits.len())
            };
            let cnt_w = ui.f.width(PX, &cnt_txt) + 12;
            let cnt_r = R::new(clr_r.x - cnt_w - 6, in_r.y, cnt_w, in_r.h);
            ui.cv.text_right(ui.f, PX, cnt_r, &cnt_txt, t.text_faint);

            // Live typed query text + blinking cursor
            let tx_x = in_r.x + 36;
            let tx_w = (cnt_r.x - tx_x - 10).max(60);
            let txt_r = R::new(tx_x, in_r.y, tx_w, in_r.h);
            let full_q = &st.sfind.text;
            let before_q: String = full_q.chars().take(st.sfind.cur).collect();
            let bw = ui.f.width(PX, &before_q);
            let shift = (bw - (tx_w - 10)).max(0);
            ui.cv.push_clip(txt_r);
            let ty = txt_r.y + (txt_r.h - ui.f.line(PX)) / 2;
            if st.sfind.all && !full_q.is_empty() {
                let sel_w = ui.f.width(PX, full_q).min(tx_w);
                ui.cv.rounded_fill(R::new(tx_x, ty - 2, sel_w, ui.f.line(PX) + 4), 2, t.red.alpha(0.28));
            }
            ui.cv.text(ui.f, PX, tx_x - shift, ty, full_q, t.text_hi);
            if ui.blink {
                let cx = (tx_x + bw - shift).clamp(tx_x, txt_r.right() - 2);
                ui.cv.fill(R::new(cx, ty - 1, 2, ui.f.line(PX) + 2), t.red);
            }
            ui.cv.pop_clip();

            // Ranked Results List
            let list_y0 = in_r.bottom() + 12;
            if hits.is_empty() {
                let empty_r = R::new(deck.x + 14, list_y0, deck.w - 28, list_h);
                let msg = format!("No settings matching \"{}\"", q_search);
                ui.cv.text_center(ui.f, PX, empty_r, &msg, t.text_dim);
            } else {
                const PICK_ACTS: [&str; 8] = [
                    "sfind_pick_0",
                    "sfind_pick_1",
                    "sfind_pick_2",
                    "sfind_pick_3",
                    "sfind_pick_4",
                    "sfind_pick_5",
                    "sfind_pick_6",
                    "sfind_pick_7",
                ];
                for (idx, hit) in hits.iter().take(show_n).enumerate() {
                    let rr = R::new(deck.x + 14, list_y0 + idx as i32 * (row_h + row_gap), deck.w - 28, row_h);
                    let is_sel = idx == sel_idx;
                    let hov = ui.hover(rr);
                    let down = hov && ui.down;

                    if is_glass {
                        let rbg = if is_sel {
                            if t.light {
                                crate::gfx::C::hex(0xffffff).alpha(0.76)
                            } else {
                                t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.14).alpha(0.54)
                            }
                        } else if hov {
                            if t.light {
                                crate::gfx::C::hex(0xffffff).alpha(0.46)
                            } else {
                                t.panel.alpha(0.42)
                            }
                        } else if t.light {
                            crate::gfx::C::hex(0x000000).alpha(0.04)
                        } else {
                            crate::gfx::C::hex(0x000000).alpha(0.18)
                        };
                        let rbd = if is_sel {
                            t.red
                        } else if hov {
                            t.border.alpha(0.85)
                        } else if t.light {
                            crate::gfx::C::hex(0x000000).alpha(0.12)
                        } else {
                            crate::gfx::C::hex(0xffffff).alpha(0.14)
                        };
                        ui.cv.glass_slab(rr, 5, rbg, rbd, down);
                    } else if is_sel {
                        let rbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                        ui.cv.slab_3d(rr, 5, rbg, down);
                        ui.cv.rounded_outline(rr, 5, 1, t.red);
                    } else {
                        let rbg = if hov {
                            if t.light { crate::gfx::C::hex(0xf6f3ec) } else { t.surface_hi.alpha(0.72) }
                        } else if t.light {
                            crate::gfx::C::hex(0xf1eee7)
                        } else {
                            t.surface.alpha(0.68)
                        };
                        ui.cv.rounded_fill(rr, 5, rbg);
                        if hov {
                            ui.cv.rounded_outline(rr, 5, 1, t.border);
                        }
                    }

                    if is_sel {
                        ui.cv.rounded_fill(R::new(rr.x + 3, rr.y + 10, 3, rr.h - 20), 1, t.red);
                    }

                    let (dx, dy) = if is_sel && down {
                        if is_glass { (0, 1) } else { (-1, 2) }
                    } else {
                        (0, 0)
                    };

                    // Left icon tile
                    let ibox = R::new(rr.x + 12 + dx, rr.cy() - 14 + dy, 28, 28);
                    let ibg = if is_sel || hov {
                        t.red.alpha(if t.light { 0.14 } else { 0.24 })
                    } else {
                        t.border.alpha(0.26)
                    };
                    ui.cv.rounded_fill(ibox, 4, ibg);
                    ui.cv.icon_in(hit.icon, ibox, 2, if is_sel || hov { t.red } else { t.text_dim });

                    // Right-aligned Setting Location Pill (`Group › Tab`)
                    let loc_txt = if hit.tab_id == "home" {
                        "Settings Gate".to_string()
                    } else {
                        format!("{}  ›  {}", hit.group_name, hit.tab_name)
                    };
                    let loc_w = (ui.f.width(PX, &loc_txt) + 20).clamp(96, 260);
                    let loc_r = R::new(rr.right() - 12 - loc_w + dx, rr.cy() - 12 + dy, loc_w, 24);
                    let loc_bg = if is_sel {
                        t.red.alpha(if t.light { 0.14 } else { 0.22 })
                    } else if is_glass {
                        crate::gfx::C::hex(0xffffff).alpha(if t.light { 0.34 } else { 0.08 })
                    } else if t.light {
                        crate::gfx::C::hex(0xe6e1d7)
                    } else {
                        t.code_bg
                    };
                    ui.cv.rounded_fill(loc_r, 4, loc_bg);
                    ui.cv.text_center(ui.f, PX, loc_r.inset(4), &loc_txt, if is_sel { t.text_hi } else { t.text_dim });

                    // Title + optional hint on the left
                    let lx = ibox.right() + 10;
                    let lw = (loc_r.x - lx - 12).max(60);
                    if hit.hint.is_empty() {
                        ui.cv.text_in(ui.f, PX, R::new(lx, rr.y + dy, lw, rr.h), &hit.title, if is_sel || hov { t.text_hi } else { t.text });
                    } else {
                        ui.cv.text_in(ui.f, PX, R::new(lx, rr.y + 5 + dy, lw, 19), &hit.title, if is_sel || hov { t.text_hi } else { t.text });
                        ui.cv.text_in(ui.f, PX, R::new(lx, rr.y + 23 + dy, lw, 17), &hit.hint, t.text_faint);
                    }

                    ui.zone(rr, Act::SCycle(PICK_ACTS[idx]), Cur::Pointer);
                }
            }

            // Footer shortcut hint strip
            let fy = deck.bottom() - foot_h - 8;
            ui.cv.fill(R::new(deck.x + 14, fy - 4, deck.w - 28, 1), t.border.alpha(0.55));
            ui.cv.text_in(ui.f, PX, R::new(deck.x + 16, fy, deck.w - 32, foot_h), "↑↓ / Tab select  ·  Enter jump to location", t.text_faint);
            ui.cv.text_right(ui.f, PX, R::new(deck.x + 16, fy, deck.w - 32, foot_h), "Esc close", t.text_faint);
            ui.cv.opacity = prev_op;
        } else {
            // ── Mode A: Horizontal Sub-Tab Card Strip + Top Search Prompt Bar ──
            let items = group_tabs(st, ngi);
            if !items.is_empty() {
                let n = items.len();
                let clamped_ci = nci.min(n - 1);

                // Continuous animated focus index for smooth horizontal lens-wave card sizing
                let anim_ci = if s.anim() {
                    if let Some((from_ci, at)) = st.snav_ci_anim {
                        let dur = 140.0 * s.anim_speed.max(0.1);
                        let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                        if p < 1.0 {
                            ui.anim = true;
                            let e = 1.0 - (1.0 - p).powi(3);
                            from_ci + (clamped_ci as f32 - from_ci) * e
                        } else {
                            clamped_ci as f32
                        }
                    } else {
                        clamped_ci as f32
                    }
                } else {
                    clamped_ci as f32
                };

                // Responsive horizontal row geometry: bottom-aligned cards that swell toward the focused card
                let gap = if n >= 7 { 10 } else { 14 };
                let avail_w = (fr.w - 56).max(360);
                let max_base_w = if n >= 7 { 114 } else { 132 };
                let min_base_w = 78;
                let base_w = ((avail_w - (n as i32 - 1) * gap - 28) / n as i32).clamp(min_base_w, max_base_w);
                let base_h = (base_w * 82 / 100).clamp(84, 108);
                let grow_w = if n >= 7 { 14.0f32 } else { 18.0f32 };
                let grow_h = 22.0f32;

                let mut card_dims: Vec<(i32, i32)> = Vec::with_capacity(n);
                let mut total_w = (n.saturating_sub(1) as i32) * gap;
                for idx in 0..n {
                    let d = (idx as f32 - anim_ci).abs();
                    let k = 1.0 / (1.0 + 0.58 * d * d);
                    let cw = base_w + (grow_w * k).round() as i32;
                    let ch = base_h + (grow_h * k).round() as i32;
                    card_dims.push((cw, ch));
                    total_w += cw;
                }

                let max_h = base_h + grow_h.round() as i32;
                let sbar_h = 36;
                let sbar_gap = 14;
                let bar_h = 36;
                let bar_gap = 14;
                let total_h = sbar_h + sbar_gap + max_h + bar_gap + bar_h;
                let start_x = fr.x + (fr.w - total_w) / 2;
                let deck_top = fr.y + (fr.h - total_h) / 2 + lift_y;
                let base_bottom = deck_top + sbar_h + sbar_gap + max_h;

                // Sleek Search Prompt Pill above the horizontal card strip (just start typing!)
                let bar_w = total_w.clamp(440, (fr.w - 48).max(440));
                let sbar = R::new(fr.x + (fr.w - bar_w) / 2, deck_top, bar_w, sbar_h);
                if is_glass {
                    ui.cv.blur_rect(sbar, 2);
                    let sbg = if t.light {
                        crate::gfx::C::hex(0xffffff).alpha(0.88)
                    } else {
                        t.bg.lerp(t.panel, 0.52).alpha(0.88)
                    };
                    ui.cv.glass_slab(sbar, 6, sbg, t.border.alpha(0.85), false);
                } else {
                    let sbg = if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.panel };
                    ui.cv.tactile_card(sbar, 6, sbg, t.border, t.light);
                }
                ui.zone(sbar, Act::Block, Cur::Text);
                ui.cv.icon("search", sbar.x + 14, sbar.cy() - 7, 2, t.red);
                let right_hint = "1-4 group  ·  Space/Enter open";
                let rh_w = ui.f.width(PX, right_hint) + 16;
                ui.cv.text_in(
                    ui.f,
                    PX,
                    R::new(sbar.x + 34, sbar.y, (sbar.w - 46 - rh_w).max(100), sbar.h),
                    "Type to search all settings & locations…",
                    t.text_dim,
                );
                ui.cv.text_right(ui.f, PX, R::new(sbar.right() - rh_w - 10, sbar.y, rh_w, sbar.h), right_hint, t.text_faint);

                let mut focus_target: Option<R> = None;
                let mut hov_idx: Option<usize> = None;
                let mut cx = start_x;
                for (idx, (item, &(cw, ch))) in items.iter().zip(card_dims.iter()).enumerate() {
                    let ir = R::new(cx, base_bottom - ch, cw, ch);
                    let is_active_tab = st.stab == item.id;
                    let is_foc = clamped_ci == idx;
                    let hov = ui.hover(ir);
                    if hov {
                        hov_idx = Some(idx);
                    }
                    let down = hov && ui.down;

                    if is_glass {
                        ui.cv.blur_rect(ir, 2);
                        let ibg = if is_foc {
                            if t.light {
                                crate::gfx::C::hex(0xffffff).alpha(0.92)
                            } else {
                                t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.14).alpha(0.86)
                            }
                        } else if is_active_tab || hov {
                            if t.light {
                                crate::gfx::C::hex(0xffffff).alpha(0.82)
                            } else {
                                t.panel.lerp(t.surface_hi, 0.5).alpha(0.80)
                            }
                        } else if t.light {
                            crate::gfx::C::hex(0xffffff).alpha(0.72)
                        } else {
                            t.bg.lerp(t.panel, 0.45).alpha(0.76)
                        };
                        let ibd = if is_foc {
                            t.red
                        } else if is_active_tab {
                            t.red.alpha(0.60)
                        } else if hov {
                            t.border.alpha(0.92)
                        } else if t.light {
                            crate::gfx::C::hex(0x000000).alpha(0.20)
                        } else {
                            crate::gfx::C::hex(0xffffff).alpha(0.22)
                        };
                        ui.cv.glass_slab(ir, 6, ibg, ibd, down);
                    } else {
                        let ibg = if is_foc {
                            if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi }
                        } else if is_active_tab || hov {
                            if t.light { crate::gfx::C::hex(0xfaf8f3) } else { t.panel.lerp(t.surface_hi, 0.55) }
                        } else if t.light {
                            crate::gfx::C::hex(0xf1eee7)
                        } else {
                            t.panel
                        };
                        let ibd = if is_foc {
                            t.red
                        } else if is_active_tab {
                            t.red.alpha(0.55)
                        } else {
                            t.border
                        };
                        if is_foc {
                            ui.cv.slab_3d(ir, 6, ibg, down);
                        } else {
                            ui.cv.tactile_card(ir, 6, ibg, ibd, t.light);
                        }
                    }

                    let (dx, dy) = if is_foc && down {
                        if is_glass { (0, 1) } else { (-1, 2) }
                    } else {
                        (0, 0)
                    };

                    // Large crisp icon tile centered in upper portion of card
                    let tile_sz = if is_foc { 44 } else { 38 };
                    let tile = R::new(ir.x + (ir.w - tile_sz) / 2 + dx, ir.y + (ir.h - tile_sz - 28) / 2 + dy, tile_sz, tile_sz);
                    let tile_bg = if is_foc || is_active_tab {
                        t.red.alpha(if t.light { 0.14 } else { 0.24 })
                    } else {
                        t.border.alpha(0.25)
                    };
                    ui.cv.rounded_fill(tile, 5, tile_bg);
                    let ic_c = if is_foc || is_active_tab { t.red } else if hov { t.text_hi } else { t.text_dim };
                    ui.cv.icon_in(item.icon, tile, 3, ic_c);

                    // Active page dot indicator in top-right corner of the currently open sub-tab card
                    if is_active_tab {
                        ui.cv.rounded_fill(R::new(ir.right() - 12 + dx, ir.y + 8 + dy, 6, 6), 3, t.red);
                    }

                    // Centered sub-tab label underneath the icon
                    let lbl_r = R::new(ir.x + 6 + dx, tile.bottom() + 6, (ir.w - 12).max(16), 22);
                    ui.text_center(PX, lbl_r, item.name, if is_foc || is_active_tab || hov { t.text_hi } else { t.text });

                    ui.zone(ir, Act::STab(item.id), Cur::Pointer);
                    if is_foc {
                        focus_target = Some(ir);
                    }
                    cx += cw + gap;
                }

                // Animated gliding focus reticle traveling smoothly across cards on arrows
                if let Some(target_r) = focus_target {
                    st.snav_rect.set(Some(target_r));
                    let cur_r = if s.anim() {
                        if let Some((from_r, at)) = st.snav_anim {
                            let dur = 140.0 * s.anim_speed.max(0.1);
                            let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                            if p < 1.0 {
                                ui.anim = true;
                                let e = 1.0 - (1.0 - p).powi(3);
                                let lerp_i = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
                                let bloom = ((p * std::f32::consts::PI).sin() * 2.0).round() as i32;
                                R::new(
                                    lerp_i(from_r.x, target_r.x) - bloom,
                                    lerp_i(from_r.y, target_r.y) - bloom,
                                    (lerp_i(from_r.w, target_r.w) + bloom * 2).max(8),
                                    (lerp_i(from_r.h, target_r.h) + bloom * 2).max(8),
                                )
                            } else {
                                target_r
                            }
                        } else {
                            target_r
                        }
                    } else {
                        target_r
                    };

                    let halo = R::new(cur_r.x - 4, cur_r.y - 4, cur_r.w + 8, cur_r.h + 8);
                    ui.cv.rounded_outline(halo, 8, 1, t.red.alpha(0.35));
                    let ring = R::new(cur_r.x - 2, cur_r.y - 2, cur_r.w + 4, cur_r.h + 4);
                    ui.cv.rounded_outline(ring, 7, 2, t.red);
                    let tick = t.ember;
                    let len = 8.min(ring.w / 4).min(ring.h / 4).max(4);
                    ui.cv.fill(R::new(ring.x, ring.y, len, 2), tick);
                    ui.cv.fill(R::new(ring.x, ring.y, 2, len), tick);
                    ui.cv.fill(R::new(ring.right() - len, ring.y, len, 2), tick);
                    ui.cv.fill(R::new(ring.right() - 2, ring.y, 2, len), tick);
                    ui.cv.fill(R::new(ring.x, ring.bottom() - 2, len, 2), tick);
                    ui.cv.fill(R::new(ring.x, ring.bottom() - len, 2, len), tick);
                    ui.cv.fill(R::new(ring.right() - len, ring.bottom() - 2, len, 2), tick);
                    ui.cv.fill(R::new(ring.right() - 2, ring.bottom() - len, 2, len), tick);
                }

                // Track mouse hover transitions across cards: hovering a card wakes the bottom bar,
                // then going idle (whether still resting on a card or after leaving) fades & hides it.
                let (prev_hov, mut use_hov) = st.snav_hov.get();
                if hov_idx != prev_hov {
                    use_hov = hov_idx.is_some();
                    st.snav_hov.set((hov_idx, use_hov));
                    if hov_idx.is_some() {
                        st.snav_bar_at.set(Some(std::time::Instant::now()));
                    }
                }
                let bar_hold_ms = 1200.0f32;
                let bar_fade_ms = if s.anim() { 220.0 * s.anim_speed.max(0.1) } else { 0.0 };
                let (bar_alpha, bar_slide_y) = if let Some(at) = st.snav_bar_at.get() {
                    let el = at.elapsed().as_secs_f32() * 1000.0;
                    if el < bar_hold_ms {
                        ui.anim = true;
                        (1.0f32, 0i32)
                    } else if bar_fade_ms > 0.0 && el < bar_hold_ms + bar_fade_ms {
                        ui.anim = true;
                        let fp = ((el - bar_hold_ms) / bar_fade_ms).clamp(0.0, 1.0);
                        let fe = 1.0 - (1.0 - fp).powi(3);
                        (1.0 - fe, (fe * 8.0).round() as i32)
                    } else {
                        (0.0f32, 0i32)
                    }
                } else {
                    (0.0f32, 0i32)
                };

                // ── Auto-Hiding Bottom Status Bar (Wakes on Open / Key / Hover, Hides Smoothly When Idle) ─
                if bar_alpha > 0.01 {
                    let saved_bar_op = ui.cv.opacity;
                    ui.cv.opacity *= bar_alpha;
                    let bar = R::new(fr.x + (fr.w - bar_w) / 2, base_bottom + bar_gap + bar_slide_y, bar_w, bar_h);
                    if is_glass {
                        if bar_alpha > 0.25 {
                            ui.cv.blur_rect(bar, 2);
                        }
                        let bbg = if t.light {
                            crate::gfx::C::hex(0xffffff).alpha(0.88)
                        } else {
                            t.bg.lerp(t.panel, 0.50).alpha(0.88)
                        };
                        ui.cv.glass_slab(bar, 6, bbg, t.border.alpha(0.85), false);
                    } else {
                        let bbg = if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.panel };
                        ui.cv.tactile_card(bar, 6, bbg, t.border, t.light);
                    }
                    ui.zone(bar, Act::Block, Cur::Default);

                    let disp_ci = if use_hov { hov_idx.unwrap_or(clamped_ci) } else { clamped_ci };
                    let foc_item = items[disp_ci];
                    let foc_name = crate::i18n::tr(foc_item.name);
                    let active_in_g = items.iter().position(|it| it.id == st.stab);
                    let active_name = if is_home { "Home" } else { crate::i18n::tr(tb.name) };

                    // Left: focused/hovered sub-tab icon + name (and current active sub-tab name when browsing another)
                    ui.cv.icon(foc_item.icon, bar.x + 14, bar.cy() - 7, 2, t.red);
                    let left_txt = if st.stab == foc_item.id {
                        format!("{}  ·  active", foc_name)
                    } else {
                        format!("{}  ·  active: {}", foc_name, active_name)
                    };
                    let right_txt = match active_in_g {
                        Some(ai) if ai != disp_ci => format!("{:02} / {:02}  ·  active {:02} of {}", disp_ci + 1, n, ai + 1, n),
                        _ => format!("{:02} / {:02}  ·  {} sub-tabs", disp_ci + 1, n, n),
                    };
                    let rw = ui.f.width(PX, &right_txt) + 18;
                    let lw_avail = (bar.w - 36 - rw - 16).max(80);
                    ui.cv.text_in(ui.f, PX, R::new(bar.x + 34, bar.y, lw_avail, bar.h), &left_txt, t.text_hi);

                    // Center pips (only if clear horizontal room between left and right text)
                    let actual_lw = ui.f.width(PX, &left_txt).min(lw_avail);
                    let mid_l = bar.x + 34 + actual_lw + 14;
                    let mid_r = bar.right() - 14 - rw - 8;
                    let pip_gap = 5;
                    let pips_w = (n.saturating_sub(1) as i32) * (5 + pip_gap) + 16;
                    if mid_r - mid_l >= pips_w + 8 {
                        let mut px = (mid_l + mid_r - pips_w) / 2;
                        let py = bar.cy() - 2;
                        for idx in 0..n {
                            let is_f = idx == disp_ci;
                            let is_a = active_in_g == Some(idx);
                            let pw = if is_f { 16 } else { 5 };
                            let pc = if is_f {
                                t.red
                            } else if is_a {
                                t.red.alpha(0.55)
                            } else {
                                t.text_faint.alpha(0.55)
                            };
                            ui.cv.rounded_fill(R::new(px, py, pw, 5), 2, pc);
                            px += pw + pip_gap;
                        }
                    }

                    // Right: active position & total available sub-tabs count
                    ui.cv.text_right(ui.f, PX, R::new(bar.right() - rw - 12, bar.y, rw, bar.h), &right_txt, t.text_dim);
                    ui.cv.opacity = saved_bar_op;
                }
                ui.cv.opacity = prev_op;
            }
        }
    }
    ui.t = saved_t;
    ui.cv.shade = saved_shade;
    ui.cv.slab_buttons = saved_slab;
    ui.cv.slab_glass = saved_glass;
}

impl App {
    /// колесо над вкладкой: листать, если есть куда (true — пролистали)
    pub fn settings_scroll(&mut self, d: i32) -> bool {
        let rise = crate::render::rise_of(&SKind::Modal, &self.st.set);
        let (w, h) = self
            .surfs
            .values()
            .find(|s| s.kind == SKind::Modal && !s.closing && s.w > 0 && s.h > rise)
            .map(|s| (s.w, s.h - rise))
            .unwrap_or_else(|| size_for(&self.st.set));
        let show_subtabs = self.st.set.settings_tabs_mode == "inline" && self.st.stab != "home";
        let (view, own) = match &self.st.welcome {
            Some(wz) => (crate::welcome::body_rect(wz, w, h).h, wz.own_scroll()),
            None => (
                body_rect_for(&self.st.set, w, h, SIDE_W, show_subtabs, 0).h,
                self.st.stab != "home" && find(self.st.stab).is_some_and(|t| t.own_scroll),
            ),
        };
        let max = (self.st.sscroll_h.get() - view).max(0);
        if max == 0 || own {
            return false;
        }
        let old_at = scroll_of(&self.st);
        let at = (old_at + d * WHEEL).clamp(0, max);
        self.st.sscroll = (at, self.st.stab);
        if self.st.skbd_on && at != old_at {
            let ds = at - old_at;
            if let Some(cur) = self.st.skbd_rect.get() {
                let shifted = R::new(cur.x, cur.y - ds, cur.w, cur.h);
                self.st.skbd_rect.set(Some(shifted));
            }
        }
        self.dirty(&SKind::Modal);
        true
    }

    /// Click on a left-center rail button (0..4):
    /// - In "left" or "right" drop mode: toggles the drop-left menu or push-right sidebar for that group.
    /// - In "inline" mode: jumps directly to the last visited sub-tab in that group.
    pub fn settings_open_group(&mut self, gi: usize) {
        let items = group_tabs(&self.st, gi);
        if items.is_empty() {
            return;
        }
        if matches!(self.st.set.settings_tabs_mode.as_str(), "left" | "right") {
            if self.st.skbd_on {
                if let Some(prev) = self.st.skbd_rect.get() {
                    self.st.skbd_anim = Some((prev, std::time::Instant::now()));
                }
                self.st.skbd_rect.set(None);
            }
            if matches!(self.st.srail_open, Some((cur, _)) if cur == gi) {
                self.st.srail_open = None;
            } else {
                self.st.srail_open = Some((gi, std::time::Instant::now()));
                self.st.srail_scroll = 0;
            }
            self.dirty(&SKind::Modal);
            return;
        }
        let target = self
            .st
            .sgroup_last
            .get(gi)
            .copied()
            .flatten()
            .filter(|id| items.iter().any(|tb| tb.id == *id))
            .unwrap_or(items[0].id);
        self.st.sfind.clear();
        self.settings_click(&Act::STab(target));
    }

    /// Jump straight into a category from a Home Gate card (always enters regardless of tabs mode).
    pub fn settings_enter_group(&mut self, gi: usize) {
        let items = group_tabs(&self.st, gi);
        if items.is_empty() {
            return;
        }
        let target = self
            .st
            .sgroup_last
            .get(gi)
            .copied()
            .flatten()
            .filter(|id| items.iter().any(|tb| tb.id == *id))
            .unwrap_or(items[0].id);
        self.st.sfind.clear();
        self.settings_click(&Act::STab(target));
    }

    /// Load custom Home Gate pictures from ~/.config/yami/settings-home (banner + 01..04).
    pub fn settings_home_load(&mut self, force: bool) {
        HOME_ANIM_AT.with(|c| c.set(Some(std::time::Instant::now())));
        refresh_home_disk();
        if self.st.shome_loaded && !force {
            return;
        }
        let dir = settings_home_dir();
        let mut imgs: [Option<crate::gfx::Img>; 5] = [None, None, None, None, None];
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && crate::wall::decodable(p))
            .collect();
        paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

        let mut leftover: Vec<std::path::PathBuf> = Vec::new();
        for p in paths {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            let slot = match stem.as_str() {
                "banner" | "hero" | "home" | "00" => Some(0),
                "appearance" | "look" | "01" | "1" => Some(1),
                "desktop" | "desk" | "02" | "2" => Some(2),
                "actions" | "action" | "keys" | "03" | "3" => Some(3),
                "system" | "sys" | "04" | "4" => Some(4),
                _ => None,
            };
            if let Some(si) = slot {
                if imgs[si].is_none() {
                    imgs[si] = if si == 0 {
                        load_home_image(&p, 460, 220)
                    } else {
                        load_home_image_fit(&p, 800, 450)
                    };
                    continue;
                }
            }
            leftover.push(p);
        }
        // Any remaining pictures auto-fill empty category gate cards first, then banner
        for si in [1usize, 2, 3, 4, 0] {
            if imgs[si].is_none() {
                if let Some(p) = leftover.first().cloned() {
                    leftover.remove(0);
                    imgs[si] = if si == 0 {
                        load_home_image(&p, 460, 220)
                    } else {
                        load_home_image_fit(&p, 800, 450)
                    };
                }
            }
        }
        self.st.shome_imgs = imgs;
        self.st.shome_loaded = true;
        yami_px::trim_heap();
        self.dirty(&SKind::Modal);
    }

    /// Release decoded Home Gate pictures when Settings closes (0 B idle RAM).
    pub fn settings_home_free(&mut self) {
        HOME_ANIM_AT.with(|c| c.set(None));
        self.st.shome_imgs = [None, None, None, None, None];
        self.st.shome_loaded = false;
        yami_px::trim_heap();
    }

    /// Create (if needed) and open ~/.config/yami/settings-home in the file manager.
    pub fn settings_home_open_dir(&mut self) {
        let dir = settings_home_dir();
        let _ = std::fs::create_dir_all(&dir);
        let readme = dir.join("README.txt");
        if !readme.exists() {
            let _ = std::fs::write(
                &readme,
                "Drop .png / .jpg / .webp pictures here for the Settings Home Gate:
                 - banner.png      -> Top hero banner (falls back to your live wallpaper)
                 - appearance.png  -> 01 Appearance gate card (or 01.png)
                 - desktop.png     -> 02 Desktop gate card    (or 02.png)
                 - actions.png     -> 03 Actions gate card    (or 03.png)
                 - system.png      -> 04 System gate card     (or 04.png)
                 Any extra images automatically fill remaining empty cards.
                 Click Reload on Settings Home to preview new pictures instantly.
",
            );
        }
        App::open_dir(dir.display().to_string());
    }

    /// Cycle sub-tabs inside the active group with Left / Right arrows.
    pub fn settings_step_in_group(&mut self, delta: i32) {
        if self.st.stab == "home" {
            return;
        }
        let gi = group_idx_of(self.st.stab);
        let items = group_tabs(&self.st, gi);
        if items.len() <= 1 || delta == 0 {
            return;
        }
        let cur = items.iter().position(|tb| tb.id == self.st.stab).unwrap_or(0);
        let next = ((cur as i32 + delta).rem_euclid(items.len() as i32)) as usize;
        self.settings_click(&Act::STab(items[next].id));
    }

    /// колесо над списком вкладок (или внутри раскрытого меню слева/справа)
    pub fn settings_side_scroll(&mut self, d: i32) {
        if self.st.set.settings_modern {
            if self.st.srail_open.is_some() {
                let max = self.st.stab_h.get().max(0);
                self.st.srail_scroll = (self.st.srail_scroll + d * WHEEL).clamp(0, max);
                self.dirty(&SKind::Modal);
            }
            return;
        }
        let max = (self.st.stab_h.get() - side_rect(SIZE.1, SIDE_W).h).max(0);
        self.st.stab_scroll = (self.st.stab_scroll + d * WHEEL).clamp(0, max);
        self.dirty(&SKind::Modal);
    }

    /// Snapshot the current interpolated travel rect so rapid hjkl taps chain smoothly mid-flight.
    fn settings_kbd_visual_rect(&self) -> Option<R> {
        let target = self.st.skbd_rect.get()?;
        if self.st.set.anim() {
            if let Some((from_r, at)) = self.st.skbd_anim {
                let dur = 145.0 * self.st.set.anim_speed.max(0.1);
                let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                if p < 1.0 {
                    let e = 1.0 - (1.0 - p).powi(3);
                    let lerp_i = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
                    return Some(R::new(
                        lerp_i(from_r.x, target.x),
                        lerp_i(from_r.y, target.y),
                        lerp_i(from_r.w, target.w).max(8),
                        lerp_i(from_r.h, target.h).max(8),
                    ));
                }
            }
        }
        Some(target)
    }

    /// Collect all focusable cards/controls currently rendered on the Settings modal surface.
    fn settings_kbd_zones(&self) -> (Vec<(R, Act)>, i32, i32) {
        if let Some(s) = self.surfs.values().find(|s| s.kind == SKind::Modal && !s.closing) {
            let rise = crate::render::rise_of(&SKind::Modal, &self.st.set);
            (focusable_zones(&s.zones), s.w, (s.h - rise).max(320))
        } else {
            let (w, h) = size_for(&self.st.set);
            (vec![], w, h)
        }
    }

    /// Press Space to enter animated keyboard card-travel mode.
    pub fn settings_kbd_enter(&mut self) {
        self.st.skbd_on = true;
        let (fzones, w, h) = self.settings_kbd_zones();
        let show_subtabs = self.st.set.settings_tabs_mode == "inline" && self.st.stab != "home";
        let (drop_pad, fr) = modern_frame_rect(&self.st.set, w, h);
        let push_w = if self.st.set.settings_tabs_mode == "right" && self.st.srail_open.is_some() { RIGHT_PUSH_W } else { 0 };
        let body = body_rect_for(&self.st.set, w, h, SIDE_W, show_subtabs, push_w);
        // Estimate vertical modal lift offset (usually 12px from render.rs) from lowest/highest zone
        let oy = 12;
        let body_buf = R::new(body.x, body.y + oy, body.w, body.h);
        let fr_buf = R::new(fr.x, fr.y + oy, fr.w, fr.h);
        if let Some(r) = pick_initial_focus(&fzones, body_buf, self.st.srail_open.is_some(), drop_pad, fr_buf, self.st.set.settings_tabs_mode.as_str()) {
            self.st.skbd_rect.set(Some(r));
            self.st.skbd_anim = Some((r.inset(6), std::time::Instant::now()));
        } else {
            self.st.skbd_rect.set(None);
            self.st.skbd_anim = None;
        }
        self.dirty(&SKind::Modal);
    }

    /// Spatial HJKL card travel: moves focus to the best neighbor in direction (dx, dy)
    /// with smooth cubic ease-out travel animation and automatic page scrolling at edges.
    pub fn settings_kbd_move(&mut self, dx: i32, dy: i32) {
        let (fzones, w, h) = self.settings_kbd_zones();
        if fzones.is_empty() {
            return;
        }
        let Some(cur_r) = self.st.skbd_rect.get() else {
            self.settings_kbd_enter();
            return;
        };
        let from_r = self.settings_kbd_visual_rect().unwrap_or(cur_r);
        let (cx, cy) = (cur_r.x + cur_r.w / 2, cur_r.y + cur_r.h / 2);

        let mut best: Option<(i64, R)> = None;
        for (cr, _) in &fzones {
            let cr = *cr;
            if cr == cur_r {
                continue;
            }
            let (nx, ny) = (cr.x + cr.w / 2, cr.y + cr.h / 2);
            let (along, cross, tie) = if dx > 0 {
                if nx <= cx + 4 || cr.x < cur_r.x + 4 {
                    continue;
                }
                let ov = (cur_r.bottom().min(cr.bottom()) - cur_r.y.max(cr.y)).max(0);
                let c = if ov >= 4 {
                    0
                } else {
                    (cr.y - cur_r.bottom()).max(cur_r.y - cr.bottom()).max(0) + (ny - cy).abs()
                };
                ((nx - cx) as i64, c as i64, (ny - cy).abs() as i64)
            } else if dx < 0 {
                if nx >= cx - 4 || cr.right() > cur_r.right() - 4 {
                    continue;
                }
                let ov = (cur_r.bottom().min(cr.bottom()) - cur_r.y.max(cr.y)).max(0);
                let c = if ov >= 4 {
                    0
                } else {
                    (cr.y - cur_r.bottom()).max(cur_r.y - cr.bottom()).max(0) + (ny - cy).abs()
                };
                ((cx - nx) as i64, c as i64, (ny - cy).abs() as i64)
            } else if dy > 0 {
                if ny <= cy + 4 || cr.y < cur_r.y + 4 {
                    continue;
                }
                let ov = (cur_r.right().min(cr.right()) - cur_r.x.max(cr.x)).max(0);
                let c = if ov >= 4 {
                    0
                } else {
                    (cr.x - cur_r.right()).max(cur_r.x - cr.right()).max(0) + (nx - cx).abs()
                };
                ((ny - cy) as i64, c as i64, (nx - cx).abs() as i64)
            } else {
                if ny >= cy - 4 || cr.bottom() > cur_r.bottom() - 4 {
                    continue;
                }
                let ov = (cur_r.right().min(cr.right()) - cur_r.x.max(cr.x)).max(0);
                let c = if ov >= 4 {
                    0
                } else {
                    (cr.x - cur_r.right()).max(cur_r.x - cr.right()).max(0) + (nx - cx).abs()
                };
                ((cy - ny) as i64, c as i64, (nx - cx).abs() as i64)
            };
            let score = along + cross * 4 + tie / 4;
            if best.map_or(true, |(bs, _)| score < bs) {
                best = Some((score, cr));
            }
        }

        let show_subtabs = self.st.set.settings_tabs_mode == "inline" && self.st.stab != "home";
        let (_, fr) = modern_frame_rect(&self.st.set, w, h);
        let push_w = if self.st.set.settings_tabs_mode == "right" && self.st.srail_open.is_some() { RIGHT_PUSH_W } else { 0 };
        let body = body_rect_for(&self.st.set, w, h, SIDE_W, show_subtabs, push_w);
        let in_body = cx >= fr.x + push_w && cy >= body.y;

        if let Some((_, mut next_r)) = best {
            // Auto-scroll gently if travelling onto a card partially clipped near body bottom/top
            if in_body && dy != 0 {
                let body_top = body.y + 12;
                let body_bot = body.bottom() + 12;
                if dy > 0 && next_r.bottom() > body_bot - 14 {
                    let old_s = scroll_of(&self.st);
                    if self.settings_scroll(2) {
                        let ds = scroll_of(&self.st) - old_s;
                        next_r.y -= ds;
                    }
                } else if dy < 0 && next_r.y < body_top + 14 {
                    let old_s = scroll_of(&self.st);
                    if self.settings_scroll(-2) {
                        let ds = scroll_of(&self.st) - old_s;
                        next_r.y -= ds;
                    }
                }
            }
            self.st.skbd_anim = Some((from_r, std::time::Instant::now()));
            self.st.skbd_rect.set(Some(next_r));
            self.dirty(&SKind::Modal);
        } else if dy != 0 {
            // At bottom/top of visible viewport: scroll either open rail drawer or Settings body
            if self.st.srail_open.is_some() && !in_body {
                self.settings_side_scroll(dy);
            } else {
                let old_s = scroll_of(&self.st);
                if self.settings_scroll(dy * 2) {
                    let ds = scroll_of(&self.st) - old_s;
                    let shifted = R::new(cur_r.x, (cur_r.y - ds).clamp(body.y + 12, body.bottom()), cur_r.w, cur_r.h);
                    self.st.skbd_anim = Some((from_r, std::time::Instant::now()));
                    self.st.skbd_rect.set(Some(shifted));
                }
            }
        }
    }

    /// Find the focusable zone matching the current skbd_rect.
    fn settings_kbd_current(&self) -> Option<(R, Act)> {
        let cur = self.st.skbd_rect.get()?;
        let (fzones, _, _) = self.settings_kbd_zones();
        let (cx, cy) = (cur.x + cur.w / 2, cur.y + cur.h / 2);
        fzones
            .into_iter()
            .min_by_key(|(zr, _)| {
                let (zx, zy) = (zr.x + zr.w / 2, zr.y + zr.h / 2);
                (zx - cx).abs() + (zy - cy).abs()
            })
            .filter(|(zr, _)| {
                let (zx, zy) = (zr.x + zr.w / 2, zr.y + zr.h / 2);
                (zx - cx).abs() <= 40 && (zy - cy).abs() <= 40
            })
    }

    /// Activate the currently focused card (Enter or Space while in travel mode).
    pub fn settings_kbd_activate(&mut self) {
        let Some((zr, act)) = self.settings_kbd_current() else {
            self.settings_kbd_enter();
            return;
        };
        // Tactile press pulse on the focus ring
        self.st.skbd_anim = Some((zr.inset(3), std::time::Instant::now()));
        match act {
            Act::SSlider(k, lo, hi, steps) => {
                self.settings_slider_step(k, lo, hi, steps as i32, 1);
            }
            Act::SNum(k, _) => {
                self.settings_click(&Act::SNum(k, 1));
            }
            other => {
                self.settings_click(&other);
            }
        }
        self.dirty(&SKind::Modal);
    }

    /// Adjust a focused slider, number stepper, or dropdown via - / = or Shift+H / Shift+L.
    pub fn settings_kbd_nudge(&mut self, dir: i32) {
        let Some((zr, act)) = self.settings_kbd_current() else {
            return;
        };
        self.st.skbd_anim = Some((zr.inset(2), std::time::Instant::now()));
        match act {
            Act::SSlider(k, lo, hi, steps) => {
                self.settings_slider_step(k, lo, hi, steps as i32, dir);
            }
            Act::SNum(k, _) => {
                self.settings_click(&Act::SNum(k, dir));
            }
            Act::SCycle(_) | Act::SWall("scheme") => {
                self.settings_click(&act);
            }
            _ => {}
        }
        self.dirty(&SKind::Modal);
    }

    /// Keyboard step helper for Settings sliders (exact match with settabs.rs / wall.rs ranges).
    fn settings_slider_step(&mut self, k: &str, lo: f32, hi: f32, steps: i32, dir: i32) {
        let step = (hi - lo) / steps.max(1) as f32;
        let s = &mut self.st.set;
        let nudge_f = |v: &mut f32| {
            let next = (*v + step * dir as f32).clamp(lo, hi);
            *v = (next * 1000.0).round() / 1000.0;
        };
        let mut wall_dirty = false;
        match k {
            "tint" => nudge_f(&mut s.tint),
            "glass" => nudge_f(&mut s.glass),
            "lift" => nudge_f(&mut s.lift),
            "inner" => nudge_f(&mut s.inner),
            "dim" => nudge_f(&mut s.dim),
            "launcher_dim" => nudge_f(&mut s.launcher_dim),
            "float_w" => nudge_f(&mut s.float_w),
            "float_h" => nudge_f(&mut s.float_h),
            "greet_dim" => nudge_f(&mut s.greet_dim),
            "anim_speed" => nudge_f(&mut s.anim_speed),
            "wall_dim" => {
                nudge_f(&mut s.wall_dim);
                wall_dirty = true;
            }
            "wall_pixel" => {
                s.wall_pixel = (s.wall_pixel + dir).clamp(lo as i32, hi as i32);
                wall_dirty = true;
            }
            "lock_after" => {
                let d = (step.round() as i32).max(1) * dir;
                s.lock_after = (s.lock_after as i32 + d).clamp(lo as i32, hi as i32) as u32;
            }
            "screen_off_after" => {
                let d = (step.round() as i32).max(1) * dir;
                s.screen_off_after = (s.screen_off_after as i32 + d).clamp(lo as i32, hi as i32) as u32;
            }
            "notif_timeout" => {
                let d = (step.round() as i32).max(1) * dir;
                s.notif_timeout = (s.notif_timeout as i32 + d).clamp(lo as i32, hi as i32) as u32;
            }
            "dock_size" => {
                let d = (step.round() as i32).max(1) * dir;
                s.dock_size = (s.dock_size + d).clamp(lo as i32, hi as i32);
            }
            "curtain_cell" => {
                let d = (step.round() as i32).max(1) * dir;
                s.curtain_cell = (s.curtain_cell + d).clamp(lo as i32, hi as i32);
            }
            _ => return,
        }
        self.settings_changed();
        if wall_dirty {
            self.sync_wall();
        }
    }

    /// Snapshot current interpolated rect inside the Space Sub-Menu Popup so rapid H/L taps chain smoothly.
    fn settings_snav_visual_rect(&self) -> Option<R> {
        let target = self.st.snav_rect.get()?;
        if self.st.set.anim() {
            if let Some((from_r, at)) = self.st.snav_anim {
                let dur = 140.0 * self.st.set.anim_speed.max(0.1);
                let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                if p < 1.0 {
                    let e = 1.0 - (1.0 - p).powi(3);
                    let lerp_i = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
                    return Some(R::new(
                        lerp_i(from_r.x, target.x),
                        lerp_i(from_r.y, target.y),
                        lerp_i(from_r.w, target.w).max(8),
                        lerp_i(from_r.h, target.h).max(8),
                    ));
                }
            }
        }
        Some(target)
    }

    /// Snapshot current continuous focus index for smooth horizontal lens-wave card sizing.
    fn settings_snav_visual_ci(&self) -> f32 {
        let target = self.st.snav_open.map(|(_, ci, ..)| ci as f32).unwrap_or(0.0);
        if self.st.set.anim() {
            if let Some((from_ci, at)) = self.st.snav_ci_anim {
                let dur = 140.0 * self.st.set.anim_speed.max(0.1);
                let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                if p < 1.0 {
                    let e = 1.0 - (1.0 - p).powi(3);
                    return from_ci + (target - from_ci) * e;
                }
            }
        }
        target
    }

    /// Build (or refresh) the live search index across all visible Settings tabs and controls.
    /// Runs a zero-pixel dry pass over every tab's draw function so newly added toggles, sliders,
    /// dropdowns, or tabs are automatically indexed with their exact location & scroll position.
    pub fn settings_build_search_index(&mut self) {
        let mut out: Vec<SearchHit> = Vec::with_capacity(140);
        let home_hay = "home gate overview quick controls categories appearance desktop actions system";
        out.push(SearchHit {
            tab_id: "home",
            group_idx: 0,
            group_name: "Home",
            tab_name: "Settings Gate",
            icon: "home",
            title: "Home".to_string(),
            hint: "Overview, quick controls & category gates".to_string(),
            scroll_y: 0,
            is_page: true,
            haystack: home_hay.to_string(),
        });

        let is_glass = self.st.set.settings_paper_mode == "glass";
        let pt = studio_theme(&self.st, self.st.t);
        let probe_r = R::new(0, 0, 960, 2000);

        for (gi, (gname, tabs_slice)) in GROUPS.iter().enumerate() {
            let g_tr = crate::i18n::tr(gname);
            for tb in tabs_slice.iter().filter(|tb| self.st.mods_here.shows(tb.id)) {
                let t_tr = crate::i18n::tr(tb.name);
                let page_hay = format!(
                    "{} {} {} {} {} {} {}",
                    t_tr, tb.name, tb.id, tb.find, g_tr, gname,
                    if gi == 0 { "appearance" } else if gi == 1 { "desktop" } else if gi == 2 { "actions" } else { "system" }
                )
                .to_lowercase();
                out.push(SearchHit {
                    tab_id: tb.id,
                    group_idx: gi,
                    group_name: g_tr,
                    tab_name: t_tr,
                    icon: tb.icon,
                    title: t_tr.to_string(),
                    hint: format!("{} · open page", g_tr),
                    scroll_y: 0,
                    is_page: true,
                    haystack: page_hay.clone(),
                });

                yami_px::ui::probe_begin();
                {
                    let mut cv = crate::gfx::Canvas::new(&mut [], 0, 0);
                    cv.slab_buttons = true;
                    cv.slab_glass = is_glass;
                    let mut probe_ui = Ui::dry_run(cv, &mut self.res.fonts, &mut self.res.icons, pt, crate::i18n::tr);
                    (tb.draw)(&mut probe_ui, &self.st, probe_r);
                }
                let captured = yami_px::ui::probe_end();

                let mut seen: Vec<String> = Vec::with_capacity(captured.len());
                for (ctrl_title, ctrl_hint, ctrl_y) in captured {
                    let key = ctrl_title.to_lowercase();
                    if key == t_tr.to_lowercase() || seen.iter().any(|k| k == &key) {
                        continue;
                    }
                    seen.push(key);
                    let hay = format!("{} {} {}", ctrl_title, ctrl_hint, page_hay).to_lowercase();
                    out.push(SearchHit {
                        tab_id: tb.id,
                        group_idx: gi,
                        group_name: g_tr,
                        tab_name: t_tr,
                        icon: tb.icon,
                        title: ctrl_title,
                        hint: ctrl_hint,
                        scroll_y: (ctrl_y - 36).max(0),
                        is_page: false,
                        haystack: hay,
                    });
                }
            }
        }

        self.st.sfind_idx = out;
    }

    /// Open the Space Sub-Menu Horizontal Card Strip & All-Settings Search Overlay centered over Settings.
    pub fn settings_snav_open(&mut self) {
        let gi = group_idx_of(self.st.stab);
        let items = group_tabs(&self.st, gi);
        let ci = items.iter().position(|tb| tb.id == self.st.stab).unwrap_or(0);
        self.settings_build_search_index();
        self.st.sfind.clear();
        self.st.srail_open = None;
        self.st.srail_scroll = 0;
        let now = std::time::Instant::now();
        self.st.snav_open = Some((gi, ci, false, now));
        self.st.snav_rect.set(None);
        self.st.snav_anim = None;
        self.st.snav_ci_anim = None;
        self.st.snav_bar_at.set(Some(now));
        self.st.snav_hov.set((None, false));
        self.dirty(&SKind::Modal);
    }

    /// Move selection up/down inside the Space Search results list.
    pub fn settings_snav_search_move(&mut self, delta: i32) {
        let Some((gi, ci, on_rail, opened_at)) = self.st.snav_open else {
            return;
        };
        let total = settings_sfind_results(&self.st, self.st.sfind.text.trim()).len().min(8);
        if total <= 1 || delta == 0 {
            return;
        }
        let cur = ci.min(total - 1);
        let next = ((cur as i32 + delta).rem_euclid(total as i32)) as usize;
        self.st.snav_open = Some((gi, next, on_rail, opened_at));
        self.dirty(&SKind::Modal);
    }

    /// Jump directly to search result `idx`, opening its tab and scrolling straight to that setting.
    pub fn settings_sfind_pick(&mut self, idx: usize) {
        let hits = settings_sfind_results(&self.st, self.st.sfind.text.trim());
        let Some(hit) = hits.get(idx).copied() else {
            return;
        };
        let target_tab = hit.tab_id;
        let target_y = hit.scroll_y;
        let is_control = !hit.is_page && target_tab != "home";

        self.st.sfind.clear();
        self.st.snav_open = None;
        self.st.snav_rect.set(None);
        self.st.snav_anim = None;
        self.st.snav_ci_anim = None;
        self.st.snav_bar_at.set(None);
        self.st.snav_hov.set((None, false));

        self.settings_click(&Act::STab(target_tab));

        if is_control {
            let rise = crate::render::rise_of(&SKind::Modal, &self.st.set);
            let (w, h) = self
                .surfs
                .values()
                .find(|s| s.kind == SKind::Modal && !s.closing && s.w > 0 && s.h > rise)
                .map(|s| (s.w, s.h - rise))
                .unwrap_or_else(|| size_for(&self.st.set));
            let show_subtabs = self.st.set.settings_tabs_mode == "inline" && target_tab != "home";
            let view_h = body_rect_for(&self.st.set, w, h, SIDE_W, show_subtabs, 0).h;
            let max_sc = (self.st.sscroll_h.get() - view_h).max(0);
            let sc = if max_sc > 0 { target_y.clamp(0, max_sc) } else { target_y.max(0) };
            self.st.sscroll = (sc, target_tab);
            self.st.skbd_on = true;
            self.st.skbd_rect.set(None);
            self.st.skbd_anim = None;
        }
        self.dirty(&SKind::Modal);
    }

    /// Switch which category's sub-menus are shown if user presses 1..4 while the Space Popup is open.
    pub fn settings_snav_select_group(&mut self, gi: usize, _on_rail: bool) {
        let gi = gi.min(GROUPS.len().saturating_sub(1));
        if let Some(from_r) = self.settings_snav_visual_rect() {
            self.st.snav_anim = Some((from_r, std::time::Instant::now()));
        }
        let opened_at = self.st.snav_open.map(|(_, _, _, t)| t).unwrap_or_else(std::time::Instant::now);
        let items = group_tabs(&self.st, gi);
        let ci = self
            .st
            .sgroup_last
            .get(gi)
            .copied()
            .flatten()
            .and_then(|id| items.iter().position(|tb| tb.id == id))
            .unwrap_or(0);
        let now = std::time::Instant::now();
        self.st.snav_ci_anim = Some((ci as f32, now));
        self.st.snav_open = Some((gi, ci, false, opened_at));
        self.st.snav_bar_at.set(Some(now));
        let (h, _) = self.st.snav_hov.get();
        self.st.snav_hov.set((h, false));
        self.dirty(&SKind::Modal);
    }

    /// Animated horizontal card travel inside the Space Sub-Menu Popup (h/l, j/k, Left/Right).
    pub fn settings_snav_move(&mut self, dx: i32, dy: i32) {
        let Some((gi, ci, _, opened_at)) = self.st.snav_open else {
            return;
        };
        let len = group_tabs(&self.st, gi).len();
        if len <= 1 {
            return;
        }
        let delta = if dx != 0 { dx } else { dy };
        if delta == 0 {
            return;
        }
        let cur_ci = ci.min(len - 1);
        let next_ci = ((cur_ci as i32 + delta).rem_euclid(len as i32)) as usize;
        if next_ci == cur_ci {
            return;
        }
        let from_ci = self.settings_snav_visual_ci();
        if let Some(from_r) = self.settings_snav_visual_rect() {
            self.st.snav_anim = Some((from_r, std::time::Instant::now()));
        }
        let now = std::time::Instant::now();
        self.st.snav_ci_anim = Some((from_ci, now));
        self.st.snav_open = Some((gi, next_ci, false, opened_at));
        self.st.snav_bar_at.set(Some(now));
        let (h, _) = self.st.snav_hov.get();
        self.st.snav_hov.set((h, false));
        self.dirty(&SKind::Modal);
    }

    /// Select the focused sub-tab card and immediately hide the Space Popup + bottom status bar.
    pub fn settings_snav_activate(&mut self) {
        let Some((gi, ci, _, _)) = self.st.snav_open else {
            return;
        };
        let items = group_tabs(&self.st, gi);
        self.st.snav_open = None;
        self.st.snav_rect.set(None);
        self.st.snav_anim = None;
        self.st.snav_ci_anim = None;
        self.st.snav_bar_at.set(None);
        self.st.snav_hov.set((None, false));
        if let Some(item) = items.get(ci.min(items.len().saturating_sub(1))) {
            self.settings_click(&Act::STab(item.id));
        } else {
            self.dirty(&SKind::Modal);
        }
    }
}

pub fn title(ui: &mut Ui, x: i32, y: i32, w: i32, s: &str) -> i32 {
    yami_px::ui::probe_record((ui.tr)(s), "section", y);
    let t = ui.t;
    if ui.cv.slab_buttons {
        let up = (ui.tr)(s).to_uppercase();
        ui.cv.rounded_fill(R::new(x, y + 7, 6, 6), 3, t.red);
        ui.cv.text_in(ui.f, PX, R::new(x + 14, y, w - 14, 20), &up, t.text_dim);
        ui.cv.fill(R::new(x, y + 24, w, 1), t.border.alpha(0.75));
        return y + 34;
    }
    ui.cv.fill(R::new(x, y + 7, 6, 6), t.red);
    ui.text_in(PX, R::new(x + 14, y, w - 14, 20), s, t.text);
    ui.cv.fill(R::new(x, y + 24, w, 1), t.border);
    y + 34
}

/// число в пикселях: ‹ значение › — щелчок по стрелке или колесо меняют на шаг
pub fn num_btn(ui: &mut Ui, r: R, label: &str, v: i32, key: &'static str) {
    yami_px::ui::probe_record((ui.tr)(label), &format!("{v}"), r.y);
    let t = ui.t;
    let hov = ui.hover(r);
    let down = hov && ui.down;
    let (dx, dy) = if ui.cv.slab_buttons && down {
        if ui.cv.slab_glass { (0, 1) } else { (-1, 2) }
    } else {
        (0, 0)
    };
    if ui.cv.slab_glass {
        let gfill = if t.light {
            crate::gfx::C::hex(0xffffff).alpha(if hov { 0.44 } else { 0.28 })
        } else {
            t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.12).alpha(if hov { 0.24 } else { 0.14 })
        };
        let gbd = if hov {
            t.border.alpha(0.85)
        } else if t.light {
            crate::gfx::C::hex(0x000000).alpha(0.16)
        } else {
            crate::gfx::C::hex(0xffffff).alpha(0.18)
        };
        ui.cv.glass_slab(r, 4, gfill, gbd, down);
    } else if ui.cv.slab_buttons {
        let base = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
        ui.cv.slab_3d(r, 4, base, down);
    } else {
        ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if hov { t.red } else { t.border }).bevel(true));
    }
    ui.text_in(PX, R::new(r.x + 10 + dx, r.y + dy, r.w - 86, r.h), label, t.text_dim);
    ui.zone(r, Act::SNum(key, 1), Cur::Pointer);
    let (l, rr) = (R::new(r.right() - 72, r.y + 2, 16, r.h - 4), R::new(r.right() - 18, r.y + 2, 16, r.h - 4));
    for (b, icon) in [(l, "left"), (rr, "right")] {
        ui.cv.icon(icon, b.x + 1 + dx, b.cy() - 7 + dy, 2, if ui.hover(b) { t.ember } else { t.red });
    }
    ui.zone(l, Act::SNum(key, -1), Cur::Pointer);
    ui.zone(rr, Act::SNum(key, 1), Cur::Pointer);
    ui.cv.text_center(ui.f, PX, R::new(l.right() + dx, r.y + dy, rr.x - l.right(), r.h), &format!("{v}"), t.text_hi);
}

/// кнопка выбора: подпись слева, значение справа; подписи — всё место, что значение не заняло
pub fn opt_btn(ui: &mut Ui, r: R, label: &str, val: &str, act: Act) {
    yami_px::ui::probe_record((ui.tr)(label), (ui.tr)(val), r.y);
    let t = ui.t;
    let hov = ui.hover(r);
    let down = hov && ui.down;
    let (dx, dy) = if ui.cv.slab_buttons && down {
        if ui.cv.slab_glass { (0, 1) } else { (-1, 2) }
    } else {
        (0, 0)
    };
    if ui.cv.slab_glass {
        let gfill = if t.light {
            crate::gfx::C::hex(0xffffff).alpha(if hov { 0.44 } else { 0.28 })
        } else {
            t.surface_hi.lerp(crate::gfx::C::hex(0xffffff), 0.12).alpha(if hov { 0.24 } else { 0.14 })
        };
        let gbd = if hov {
            t.border.alpha(0.85)
        } else if t.light {
            crate::gfx::C::hex(0x000000).alpha(0.16)
        } else {
            crate::gfx::C::hex(0xffffff).alpha(0.18)
        };
        ui.cv.glass_slab(r, 4, gfill, gbd, down);
    } else if ui.cv.slab_buttons {
        let base = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
        ui.cv.slab_3d(r, 4, base, down);
    } else {
        ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if hov { t.red } else { t.border }).bevel(true));
    }
    let lw = ui.f.width(PX, (ui.tr)(label)).min(r.w / 3);
    let room = r.w - 32 - lw - 12;
    let tv = (ui.tr)(val).to_string();
    let v = if ui.f.width(PX, &tv) > room { ui.f.elide(PX, &tv, room) } else { tv };
    let vw = ui.f.width(PX, &v);
    ui.text_in(PX, R::new(r.x + 10 + dx, r.y + dy, r.w - 34 - vw - 12, r.h), label, t.text_dim);
    ui.cv.text_right(ui.f, PX, R::new(r.x + dx, r.y + dy, r.w - 24, r.h), &v, t.text_hi);
    ui.cv.icon("right", r.right() - 18 + dx, r.cy() - 7 + dy, 2, t.red);
    ui.zone(r, act, Cur::Pointer);
}

/// следующее значение из ряда (после последнего — первое)
pub fn step_in(list: &[i32], cur: i32) -> i32 {
    list.iter().copied().find(|v| *v > cur).unwrap_or(list[0])
}

pub(crate) fn cycle<'a>(list: &[(&'a str, &'a str)], cur: &str) -> &'a str {
    let i = list.iter().position(|x| x.0 == cur).map(|i| (i + 1) % list.len()).unwrap_or(0);
    list[i].0
}

impl App {
    /// что есть в системе для открытой вкладки: игры (gamemode, ntsync…), skwd-wall для обоев.
    /// При открытии вкладки и настроек — не в каждом кадре
    pub fn tab_probe(&mut self) {
        match self.st.stab {
            "games" => self.st.game_probe = crate::gameboost::probe(),
            "system" => self.st.niri_link = crate::niricfg::status(),
            "wall" => self.st.skwd_here = crate::skwd::installed(),
            "login" => self.st.login_probe = crate::login::probe(),
            "look" if self.st.sets.is_none() => self.sets_load(),
            "home" => self.settings_home_load(false),
            "keys" => self.st.plugmgr.reload(),
            "plugins" => {
                self.st.plugmgr.reload();
                self.st.plugmgr.selected = None;
                self.st.plugmgr.startup_cmd_unlocked = false;
            }
            _ => {}
        }
    }

    pub fn settings_key(&mut self, e: &KeyEvent) {
        if self.keys_key(e) {
            return;
        }
        if let Some(f) = self.st.field_focus {
            match e.keysym {
                Keysym::Escape => {
                    if f == "sfind" && !self.st.sfind.text.is_empty() {
                        self.st.sfind.clear();
                        self.st.stab_scroll = 0;
                    }
                    self.st.field_focus = None;
                }
                Keysym::Return | Keysym::KP_Enter => {
                    if f == "sfind" {
                        let q = self.st.sfind.text.trim().to_lowercase();
                        if let Some(hit) = tabs().find(|tb| self.st.mods_here.shows(tb.id) && tab_matches(tb, &q)) {
                            self.settings_click(&Act::STab(hit.id));
                        }
                        self.st.field_focus = None;
                    } else if f == "hex" {
                        self.apply_hex();
                    } else if f == "float_apps" {
                        self.settings_click(&Act::SCycle("float_apply"));
                    } else if f == "cast_hide" {
                        self.settings_click(&Act::SCycle("cast_apply"));
                    } else if f == "shot_dir" {
                        self.settings_click(&Act::SCycle("shot_dir_apply"));
                    } else if f == "game_apps" {
                        self.settings_click(&Act::SCycle("game_apply"));
                    } else if f == "startup_anim_cmd" {
                        self.settings_click(&Act::SCycle("startup_anim_apply"));
                    } else if f == "night_geo" {
                        self.settings_click(&Act::SCycle("geo_apply"));
                    } else if f == "weather_city" {
                        self.settings_click(&Act::SCycle("weather_apply"));
                    } else if f == "kb_layout" {
                        self.settings_click(&Act::SCycle("kb_apply"));
                    } else if f == "key_cmd" {
                        self.settings_click(&Act::KeyAdd);
                    } else if f == "w_pass" {
                        self.settings_click(&Act::WInstall);
                    } else {
                        self.settings_click(&Act::SCycle("wall_apply"));
                    }
                }
                _ => {
                    let mods = self.mods;
                    let field = match f {
                        "sfind" => &mut self.st.sfind,
                        "hex" => &mut self.st.hex,
                        "shot_dir" => &mut self.st.shot_field,
                        "float_apps" => &mut self.st.float_field,
                        "cast_hide" => &mut self.st.cast_field,
                        "startup_anim_cmd" => &mut self.st.startup_anim_field,
                        "key_cmd" => &mut self.st.keys.cmd,
                        "game_apps" => &mut self.st.game_field,
                        "night_geo" => &mut self.st.geo_field,
                        "weather_city" => &mut self.st.weather_field,
                        "kb_layout" => &mut self.st.keys.lay,
                        "w_pass" => match self.st.welcome.as_mut() {
                            Some(w) => &mut w.pass,
                            None => &mut self.st.wall_field,
                        },
                        _ => &mut self.st.wall_field,
                    };
                    App::edit_field(field, e, &mods);
                    if f == "sfind" {
                        self.st.stab_scroll = 0;
                    }
                }
            }
            self.dirty(&SKind::Modal);
            return;
        }
        // первая настройка: Enter и Tab — по шагам, Esc закрывает
        if let Some(at) = self.st.welcome.as_ref().map(|w| w.step) {
            match e.keysym {
                // Esc спрашивает, а вопрос Esc и Enter просто убирают: случайно не закрыть
                Keysym::Escape => {
                    let asking = self.st.welcome.as_ref().is_some_and(|w| w.ask);
                    self.settings_click(&if asking { Act::WLeave(0) } else { Act::CloseModal });
                    return;
                }
                Keysym::Return | Keysym::KP_Enter => {
                    let asking = self.st.welcome.as_ref().is_some_and(|w| w.ask);
                    self.settings_click(&if asking { Act::WLeave(0) } else { Act::WNext });
                    return;
                }
                Keysym::Tab | Keysym::ISO_Left_Tab => {
                    let back = e.keysym == Keysym::ISO_Left_Tab || self.mods.shift;
                    self.settings_click(&if back { Act::WStep(at.saturating_sub(1)) } else { Act::WStep(at + 1) });
                    return;
                }
                _ => {}
            }
        }
        if self.st.set.settings_modern
            && ((self.mods.ctrl && crate::keys::latin_letter(e) == Some('F'))
                || (!self.mods.ctrl && !self.mods.alt && e.utf8.as_deref() == Some("/") && self.st.snav_open.is_none()))
        {
            self.settings_snav_open();
            return;
        }
        if self.st.set.settings_modern {
            // ── Priority 1: Space Quick-Nav + Type-to-Search All Settings Overlay ─
            if let Some((gi, ci, on_rail, opened_at)) = self.st.snav_open {
                let searching = !self.st.sfind.text.trim().is_empty();
                match e.keysym {
                    Keysym::Escape => {
                        self.st.sfind.clear();
                        self.st.snav_open = None;
                        self.st.snav_rect.set(None);
                        self.st.snav_anim = None;
                        self.st.snav_ci_anim = None;
                        self.st.snav_bar_at.set(None);
                        self.st.snav_hov.set((None, false));
                        self.dirty(&SKind::Modal);
                        return;
                    }
                    Keysym::Return | Keysym::KP_Enter => {
                        if searching {
                            self.settings_sfind_pick(ci);
                        } else {
                            self.settings_snav_activate();
                        }
                        return;
                    }
                    Keysym::Down => {
                        if searching {
                            self.settings_snav_search_move(1);
                        } else {
                            self.settings_snav_move(0, 1);
                        }
                        return;
                    }
                    Keysym::Up => {
                        if searching {
                            self.settings_snav_search_move(-1);
                        } else {
                            self.settings_snav_move(0, -1);
                        }
                        return;
                    }
                    Keysym::Left if !searching => {
                        self.settings_snav_move(-1, 0);
                        return;
                    }
                    Keysym::Right if !searching => {
                        self.settings_snav_move(1, 0);
                        return;
                    }
                    Keysym::Tab | Keysym::ISO_Left_Tab => {
                        let back = e.keysym == Keysym::ISO_Left_Tab || self.mods.shift;
                        if searching {
                            self.settings_snav_search_move(if back { -1 } else { 1 });
                        } else {
                            self.settings_snav_move(if back { -1 } else { 1 }, 0);
                        }
                        return;
                    }
                    _ => {}
                }
                if self.mods.ctrl && !self.mods.alt {
                    if let Some(ch) = crate::keys::latin_letter(e) {
                        match ch {
                            'J' | 'N' if searching => {
                                self.settings_snav_search_move(1);
                                return;
                            }
                            'K' | 'P' if searching => {
                                self.settings_snav_search_move(-1);
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                if !self.mods.ctrl && !self.mods.alt && self.st.sfind.text.is_empty() {
                    if e.utf8.as_deref() == Some(" ") {
                        self.settings_snav_activate();
                        return;
                    }
                    match e.utf8.as_deref() {
                        Some("0") => {
                            self.st.sfind.clear();
                            self.st.snav_open = None;
                            self.st.snav_rect.set(None);
                            self.st.snav_anim = None;
                            self.st.snav_ci_anim = None;
                            self.st.snav_bar_at.set(None);
                            self.st.snav_hov.set((None, false));
                            self.settings_click(&Act::STab("home"));
                            return;
                        }
                        Some("1") => { self.settings_snav_select_group(0, false); return; }
                        Some("2") => { self.settings_snav_select_group(1, false); return; }
                        Some("3") => { self.settings_snav_select_group(2, false); return; }
                        Some("4") => { self.settings_snav_select_group(3, false); return; }
                        _ => {}
                    }
                }
                let prev_q = self.st.sfind.text.clone();
                let mods = self.mods;
                App::edit_field(&mut self.st.sfind, e, &mods);
                if self.st.sfind.text != prev_q {
                    self.st.snav_open = Some((gi, 0, on_rail, opened_at));
                    self.st.snav_anim = None;
                    self.st.snav_ci_anim = None;
                    self.st.snav_bar_at.set(Some(std::time::Instant::now()));
                }
                self.dirty(&SKind::Modal);
                return;
            }

            if e.keysym == Keysym::Escape && self.st.srail_open.is_some() {
                self.st.srail_open = None;
                self.st.srail_scroll = 0;
                if self.st.skbd_on {
                    if let Some(prev) = self.st.skbd_rect.get() {
                        self.st.skbd_anim = Some((prev, std::time::Instant::now()));
                    }
                    self.st.skbd_rect.set(None);
                }
                self.dirty(&SKind::Modal);
                return;
            }
            if e.keysym == Keysym::Escape && self.st.skbd_on {
                self.st.skbd_on = false;
                self.st.skbd_rect.set(None);
                self.st.skbd_anim = None;
                self.dirty(&SKind::Modal);
                return;
            }
            if e.keysym == Keysym::Escape && !self.st.sfind.text.is_empty() {
                self.st.sfind.clear();
                self.dirty(&SKind::Modal);
                return;
            }
            if !self.mods.ctrl && !self.mods.alt {
                // Space pops up the animated Icon-Card Quick-Nav deck (left buttons 01..04 + their icon cards)
                if e.utf8.as_deref() == Some(" ") {
                    self.settings_snav_open();
                    return;
                }
                // Direct hjkl travels across in-page Settings controls & cards (auto-entering navigator mode)
                if let Some(ch) = crate::keys::latin_letter(e) {
                    if self.mods.shift && self.st.skbd_on {
                        match ch {
                            'H' => { self.settings_kbd_nudge(-1); return; }
                            'L' => { self.settings_kbd_nudge(1); return; }
                            _ => {}
                        }
                    } else if !self.mods.shift {
                        match ch {
                            'H' | 'J' | 'K' | 'L' => {
                                if !self.st.skbd_on {
                                    self.settings_kbd_enter();
                                } else {
                                    match ch {
                                        'H' => self.settings_kbd_move(-1, 0),
                                        'J' => self.settings_kbd_move(0, 1),
                                        'K' => self.settings_kbd_move(0, -1),
                                        _ => self.settings_kbd_move(1, 0),
                                    }
                                }
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                if self.st.skbd_on {
                    if matches!(e.keysym, Keysym::Return | Keysym::KP_Enter) {
                        self.settings_kbd_activate();
                        return;
                    }
                    match e.utf8.as_deref() {
                        Some("-") | Some("[") => { self.settings_kbd_nudge(-1); return; }
                        Some("=") | Some("+") | Some("]") => { self.settings_kbd_nudge(1); return; }
                        _ => {}
                    }
                }
                match e.keysym {
                    Keysym::BackSpace => {
                        if self.st.stab != "home" {
                            self.settings_click(&Act::STab("home"));
                            return;
                        }
                    }
                    Keysym::Left => {
                        self.settings_step_in_group(-1);
                        return;
                    }
                    Keysym::Right => {
                        self.settings_step_in_group(1);
                        return;
                    }
                    _ => {}
                }
                match e.utf8.as_deref() {
                    Some("0") => { self.settings_click(&Act::STab("home")); return; }
                    Some("1") => { self.settings_open_group(0); return; }
                    Some("2") => { self.settings_open_group(1); return; }
                    Some("3") => { self.settings_open_group(2); return; }
                    Some("4") => { self.settings_open_group(3); return; }
                    _ => {}
                }
            }
        }
        match e.keysym {
            Keysym::Escape => self.close_modal(),
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Down | Keysym::Up => {
                let back = e.keysym == Keysym::ISO_Left_Tab || e.keysym == Keysym::Up || self.mods.shift;
                let ids: Vec<&'static str> = tabs().filter(|t| self.st.mods_here.shows(t.id)).map(|t| t.id).collect();
                let n = ids.len();
                let i = ids.iter().position(|x| *x == self.st.stab).unwrap_or(0);
                self.st.stab = ids[if back { (i + n - 1) % n } else { (i + 1) % n }];
                self.st.stab_anim = Some((std::time::Instant::now(), if back { -1 } else { 1 }));
                self.tab_probe();
            }
            // листать вкладку: страница, начало, конец
            Keysym::Page_Down | Keysym::Page_Up => {
                let (sw, sh) = size_for(&self.st.set);
                let m = self.st.set.settings_modern;
                let page = (body_rect(sw, sh, SIDE_W, m).h - 40) / WHEEL;
                self.settings_scroll(if e.keysym == Keysym::Page_Down { page } else { -page });
            }
            Keysym::Home => {
                self.settings_scroll(-1000);
            }
            Keysym::End => {
                self.settings_scroll(1000);
            }
            _ => {}
        }
        if self.st.modal == Some(Modal::Settings) {
            self.dirty(&SKind::Modal);
        }
    }
}
