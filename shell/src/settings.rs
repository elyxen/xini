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
pub const MODERN_SIZE: (i32, i32) = (1360, 1010);
const SIDE_W: i32 = 168;
const ROW_H: i32 = 26;
const HEAD_H: i32 = 22;
const RAIL_W: i32 = 48;
const MODERN_HEAD_H: i32 = 46;
const SUBTAB_BAR_H: i32 = 46;

pub fn size_for(set: &crate::config::Settings) -> (i32, i32) {
    if set.settings_modern {
        MODERN_SIZE
    } else {
        SIZE
    }
}

/// Screen-aware centered Settings window (68% x 93%) plus 48px exterior left-edge binder tab gutter.
pub fn size_for_output(set: &crate::config::Settings, ow: i32, oh: i32) -> (i32, i32) {
    if !set.settings_modern {
        return SIZE;
    }
    if ow <= 0 || oh <= 0 {
        return MODERN_SIZE;
    }
    let frame_w = (ow * 68 / 100).clamp(860, 1520).min((ow - 64 - RAIL_W).max(800));
    let frame_h = (oh * 93 / 100).clamp(680, 1240).min((oh - 36).max(600));
    (frame_w + RAIL_W + 6, frame_h + 6)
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
            tab("windows", "окна", "float", "окна отступы плавающие стол заголовки углы скругление рамка gaps floating stacking windows titlebars corners rounded radius border janelas espaço flutuantes títulos cantos arredondados borda mosaico", tab_windows), // i18n-ok
            tab("screens", "экраны", "screen", "экраны монитор разрешение частота масштаб vrr hz герц поворот display monitor resolution refresh scale rotation telas tela monitor resolução frequência escala rotação", crate::displays::tab), // i18n-ok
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

/// где рисовать содержимое (видимая часть) — общее для рисования и колеса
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
    ui.ghost(R::new(fr.right() - 28, 5, 24, 22), "close", Act::CloseModal);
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
    let is_glass = st.set.settings_paper_mode == "glass";
    let pt = studio_theme(st, saved_t);
    ui.t = pt;
    ui.cv.shade = pt.shade;
    ui.cv.slab_buttons = true;
    let t = ui.t;
    let s = &st.set;

    // Transparent left outer gutter — clicking empty gutter space closes Settings
    ui.zone(R::new(0, 0, RAIL_W, h), Act::CloseModal, Cur::Default);

    // Main Settings window frame offset right by RAIL_W so binder buttons protrude cleanly outside
    let fr = R::new(RAIL_W, 0, (w - RAIL_W - 6).max(320), (h - 6).max(320));
    if is_glass {
        ui.frame(fr, false);
    } else {
        ui.cv.rounded_fill(R::new(fr.x + 2, fr.y + 5, fr.w, fr.h), 6, crate::gfx::C(if t.light { 0x18000000 } else { 0x42000000 }));
        ui.cv.rounded_fill(R::new(fr.x + 1, fr.y + 3, fr.w, fr.h), 6, crate::gfx::C(if t.light { 0x12000000 } else { 0x30000000 }));
        ui.cv.rounded_fill(fr, 6, t.bg);
        ui.cv.rounded_outline(fr, 6, 1, t.border);
        ui.zone(fr, Act::Block, Cur::Default);
    }

    // ── Exterior Protruding Left-Edge Binder Buttons (01..04, Direct 1-Click) ─
    let active_gi = group_idx_of(st.stab);
    let tab_h = 84;
    let tab_gap = 8;
    let tab_y0 = fr.y + 38;
    for gi in 0..GROUPS.len() {
        let ty = tab_y0 + gi as i32 * (tab_h + tab_gap);
        let is_cur = active_gi == gi;
        let hit = R::new(0, ty, RAIL_W + 2, tab_h);
        let hov = ui.hover(hit);
        let x_left = if is_cur { 4 } else if hov { 6 } else { 8 };
        let tw = (fr.x - x_left) + 6;
        let tr = R::new(x_left, ty, tw, tab_h);
        let fill = if is_cur {
            if t.light { crate::gfx::C::hex(0xfcfbf8) } else { t.surface_hi }
        } else if hov {
            t.panel
        } else if t.light {
            crate::gfx::C::hex(0xeae6de)
        } else {
            t.bg.lerp(t.panel, 0.65)
        };
        let bd = if is_cur { t.red } else if hov { t.border } else { t.border.alpha(0.8) };
        ui.cv.rounded_fill(R::new(tr.x - 1, tr.y + 3, tr.w - 4, tr.h), 4, crate::gfx::C(if t.light { 0x1a000000 } else { 0x38000000 }));
        ui.cv.rounded_fill(tr, 4, fill);
        ui.cv.rounded_outline(tr, 4, 1, bd);
        ui.cv.fill(R::new(fr.x, tr.y + 1, 6, tr.h - 2), t.bg);
        if is_cur {
            ui.cv.fill(R::new(fr.x - 1, tr.y + 1, 3, tr.h - 2), fill);
            ui.cv.rounded_fill(R::new(tr.x + 2, tr.y + 12, 3, tr.h - 24), 1, t.red);
        }
        let ic_col = if is_cur { t.red } else if hov { t.text_hi } else { t.text_dim };
        ui.cv.icon(group_icon(gi), tr.x + (fr.x - tr.x - 14) / 2 + 1, tr.y + 22, 2, ic_col);
        let num = format!("{:02}", gi + 1);
        ui.cv.text_center(ui.f, PX, R::new(tr.x + 2, tr.y + 46, fr.x - tr.x - 2, 18), &num, if is_cur { t.text_hi } else { t.text_faint });
        ui.zone(hit, Act::SCycle(group_cycle_act(gi)), Cur::Pointer);
    }

    // ── Studio Header (46px, draggable) ─────────────────────────────────────
    let head = R::new(fr.x + 1, fr.y + 1, fr.w - 2, MODERN_HEAD_H);
    if is_glass {
        ui.cv.blur_rect(head, 0);
        ui.cv.fill(head, t.glass_panel());
    } else {
        ui.cv.rounded_fill(R::new(head.x, head.y, head.w, head.h + 10), 5, t.panel);
        ui.cv.fill(R::new(head.x, head.bottom(), head.w, 12), t.bg);
    }
    ui.cv.fill(R::new(head.x + 12, head.bottom() - 1, head.w - 24, 1), t.border.alpha(0.75));
    ui.zone(head, Act::MDrag, Cur::Default);

    let tb = find(st.stab).unwrap_or(&GROUPS[0].1[0]);
    let grp_name = group_of(tb.id);
    ui.cv.icon(group_icon(active_gi), head.x + 20, head.cy() - 7, 2, t.text_dim);
    let gw = ui.text_in(PX, R::new(head.x + 40, head.y, 170, head.h - 1), grp_name, t.text_dim);
    let sep_x = head.x + 40 + gw + 8;
    ui.cv.icon("right", sep_x, head.cy() - 7, 2, t.text_faint);
    ui.cv.icon(tb.icon, sep_x + 20, head.cy() - 7, 2, t.red);
    let tw = ui.text_in(PX, R::new(sep_x + 40, head.y, 190, head.h - 1), tb.name, t.text_hi);
    let sub = crate::tf!("yami {} · {:.0} МБ", "yami {} · {:.0} MB", "yami {} · {:.0} MB", env!("CARGO_PKG_VERSION"), st.rss);
    ui.cv.text_in(ui.f, PX, R::new(sep_x + 52 + tw, head.y, 175, head.h - 1), &sub, t.text_faint);

    // Right: inline Search (Ctrl+F / '/') + clean tactile Close button
    let close_r = R::new(head.right() - 38, head.y + 10, 26, 26);
    ui.button(close_r, "", "close", Tone::Plain, false, true, Act::CloseModal);

    let q_trim = st.sfind.text.trim();
    let has_q = !q_trim.is_empty();
    let clear_w = if has_q { 24 } else { 0 };
    let search_w = (fr.w * 22 / 100).clamp(190, 260);
    let sf_x = close_r.x - 10 - clear_w - if has_q { 4 } else { 0 } - search_w;
    let sf_r = R::new(sf_x, head.y + 9, search_w, 28);
    let sf_foc = st.field_focus == Some("sfind");
    ui.field(sf_r, &st.sfind, "Search… (Ctrl+F)", sf_foc, false, Act::SField("sfind"));
    if has_q {
        ui.button(R::new(sf_r.right() + 4, sf_r.y + 2, 22, 24), "", "close", Tone::Ghost, false, true, Act::SCycle("sfind_clear"));
    }

    // ── Inline Recessed Sub-Tab Tray (Inside Settings, Zero Popups) ─────────
    let sheet = R::new(fr.x + 1, head.bottom(), fr.w - 2, fr.bottom() - head.bottom() - 1);
    if is_glass {
        ui.cv.fill(sheet, t.bg.alpha(0.16));
    }
    let body = body_rect(w, h, 0, true);
    let sub_tabs: Vec<&Tab> = if has_q {
        let ql = q_trim.to_lowercase();
        tabs().filter(|item| st.mods_here.shows(item.id) && tab_matches(item, &ql)).collect()
    } else {
        group_tabs(st, active_gi)
    };
    let well_bg = if is_glass {
        t.code_bg.alpha((t.glass + 0.08).min(0.95))
    } else if t.light {
        crate::gfx::C::hex(0xebe7df)
    } else {
        t.code_bg
    };
    let well_bd = if is_glass {
        t.border
    } else if t.light {
        crate::gfx::C::hex(0xdad4c9)
    } else {
        t.border
    };
    let tray_y = head.bottom() + 10;
    let tray_h = 34;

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
                let sbg = if t.light { crate::gfx::C::hex(0xffffff) } else { t.surface_hi };
                ui.cv.slab_3d(sr, 4, sbg, down);
            } else if hov {
                ui.cv.rounded_fill(sr, 4, t.panel.alpha(0.65));
            }
            let fg = if sel || hov { t.text_hi } else { t.text_dim };
            let (dx, dy) = if sel && down { (-1, 2) } else { (0, 0) };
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

        // Right-aligned subtle category/search indicator when there is open space beside the tray
        let rem_x = tray.right() + 14;
        let rem_w = body.right() - rem_x;
        if rem_w >= 86 {
            let badge_txt = if has_q {
                format!("{} matches", sub_tabs.len())
            } else {
                let idx_in_g = sub_tabs.iter().position(|item| item.id == st.stab).map(|i| i + 1).unwrap_or(1);
                format!("{:02} / {:02}", idx_in_g, sub_tabs.len())
            };
            ui.cv.text_right(ui.f, PX, R::new(rem_x, tray.y, rem_w, tray.h), &badge_txt, t.text_faint);
        }
    }

    // ── Full-Width Settings Content Sheet ───────────────────────────────────
    ui.zone(R::new(sheet.x, tray_y + tray_h + 4, sheet.w, (sheet.bottom() - (tray_y + tray_h + 4)).max(40)), Act::SScroll, Cur::Default);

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

    let off = if tb.own_scroll { 0 } else { scroll_of(st) };
    ui.cv.push_clip(R::new(body.x - 6, body.y - 6, body.w + 12, body.h + 12));
    let prev_ox = ui.cv.ox;
    let prev_op = ui.cv.opacity;
    ui.cv.ox += slide_x;
    ui.cv.opacity *= flip_alpha;
    ui.cv.reach = i32::MIN;
    (tb.draw)(ui, st, R::new(body.x, body.y - off, body.w, body.h));
    let full = if tb.own_scroll { body.h } else { ui.cv.reach.saturating_add(off + 18 - body.y).max(body.h) };
    ui.cv.ox = prev_ox;
    ui.cv.opacity = prev_op;
    st.sscroll_h.set(full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(fr.right() - 10, body.y, 4, body.h), body.h, full, off);

    ui.t = saved_t;
    ui.cv.shade = saved_shade;
    ui.cv.slab_buttons = saved_slab;
}

impl App {
    /// колесо над вкладкой: листать, если есть куда (true — пролистали)
    pub fn settings_scroll(&mut self, d: i32) -> bool {
        let (w, h) = self
            .surfs
            .values()
            .find(|s| s.kind == SKind::Modal && !s.closing && s.w > 0 && s.h > 12)
            .map(|s| (s.w, s.h - 12))
            .unwrap_or_else(|| size_for(&self.st.set));
        let modern = self.st.set.settings_modern;
        let (view, own) = match &self.st.welcome {
            Some(wz) => (crate::welcome::body_rect(wz, w, h).h, wz.own_scroll()),
            None => (body_rect(w, h, SIDE_W, modern).h, find(self.st.stab).is_some_and(|t| t.own_scroll)),
        };
        let max = (self.st.sscroll_h.get() - view).max(0);
        if max == 0 || own {
            return false;
        }
        let at = (scroll_of(&self.st) + d * WHEEL).clamp(0, max);
        self.st.sscroll = (at, self.st.stab);
        self.dirty(&SKind::Modal);
        true
    }

    /// Jump directly to a category group from the exterior left binder tabs (0..4).
    /// Restores the last visited sub-tab in that group, or falls back to its first visible tab.
    pub fn settings_open_group(&mut self, gi: usize) {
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

    /// Cycle sub-tabs inside the active group with Left / Right arrows.
    pub fn settings_step_in_group(&mut self, delta: i32) {
        let gi = group_idx_of(self.st.stab);
        let items = group_tabs(&self.st, gi);
        if items.len() <= 1 || delta == 0 {
            return;
        }
        let cur = items.iter().position(|tb| tb.id == self.st.stab).unwrap_or(0);
        let next = ((cur as i32 + delta).rem_euclid(items.len() as i32)) as usize;
        self.settings_click(&Act::STab(items[next].id));
    }

    /// колесо над списком вкладок
    pub fn settings_side_scroll(&mut self, d: i32) {
        if self.st.set.settings_modern {
            return;
        }
        let max = (self.st.stab_h.get() - side_rect(SIZE.1, SIDE_W).h).max(0);
        self.st.stab_scroll = (self.st.stab_scroll + d * WHEEL).clamp(0, max);
        self.dirty(&SKind::Modal);
    }
}

pub fn title(ui: &mut Ui, x: i32, y: i32, w: i32, s: &str) -> i32 {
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
    let t = ui.t;
    let hov = ui.hover(r);
    let down = hov && ui.down;
    let (dx, dy) = if ui.cv.slab_buttons && down { (-1, 2) } else { (0, 0) };
    if ui.cv.slab_buttons {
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
    let t = ui.t;
    let hov = ui.hover(r);
    let down = hov && ui.down;
    let (dx, dy) = if ui.cv.slab_buttons && down { (-1, 2) } else { (0, 0) };
    if ui.cv.slab_buttons {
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
                || (!self.mods.ctrl && !self.mods.alt && e.utf8.as_deref() == Some("/")))
        {
            self.st.field_focus = Some("sfind");
            self.st.sfind.select_all();
            self.dirty(&SKind::Modal);
            return;
        }
        if self.st.set.settings_modern {
            if e.keysym == Keysym::Escape && !self.st.sfind.text.is_empty() {
                self.st.sfind.clear();
                self.dirty(&SKind::Modal);
                return;
            }
            if !self.mods.ctrl && !self.mods.alt {
                match e.keysym {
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
