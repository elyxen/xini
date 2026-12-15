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
pub const MODERN_SIZE: (i32, i32) = (1312, 1010);
const SIDE_W: i32 = 168;
const ROW_H: i32 = 26;
const HEAD_H: i32 = 22;
const MODERN_HEAD_H: i32 = 38;
const BOOK_SPINE_W: i32 = 10;
const BOOK_FOOT_H: i32 = 34;
const BOOK_HERO_H: i32 = 46;
const BOOK_STATUS_H: i32 = 96;

pub fn size_for(set: &crate::config::Settings) -> (i32, i32) {
    if set.settings_modern {
        MODERN_SIZE
    } else {
        SIZE
    }
}

/// Screen-aware centered open-book size (68% width x 93% height):
/// leaves the left/right desktop widgets clear while giving tall two-column book space.
pub fn size_for_output(set: &crate::config::Settings, ow: i32, oh: i32) -> (i32, i32) {
    if !set.settings_modern {
        return SIZE;
    }
    if ow <= 0 || oh <= 0 {
        return MODERN_SIZE;
    }
    let frame_w = (ow * 68 / 100).clamp(860, 1520).min((ow - 64).max(800));
    let frame_h = (oh * 93 / 100).clamp(680, 1240).min((oh - 36).max(600));
    (frame_w + 6, frame_h + 6)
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

fn book_left_w(fr_w: i32) -> i32 {
    (fr_w * 27 / 100).clamp(248, 316)
}

fn book_index_rect(w: i32, h: i32) -> R {
    let fr = R::new(0, 0, w - 6, h - 6);
    let lw = book_left_w(fr.w);
    let top = 1 + MODERN_HEAD_H + 54;
    let bot = fr.bottom() - BOOK_STATUS_H - 12;
    R::new(fr.x + 1, top, lw - 2, (bot - top).max(120))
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
    let fr = R::new(0, 0, w - 6, h - 6);
    if modern {
        let lw = book_left_w(fr.w);
        let rx = fr.x + 1 + lw + BOOK_SPINE_W;
        let rw = fr.right() - rx - 1;
        let top = 1 + MODERN_HEAD_H + BOOK_HERO_H + 8;
        let bot = fr.bottom() - BOOK_FOOT_H - 10;
        R::new(rx + 22, top, (rw - 48).max(200), (bot - top).max(160))
    } else {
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
    if st.set.settings_paper {
        let pt = paper_theme(st, saved_t);
        ui.t = pt;
        ui.cv.shade = pt.shade;
    }
    let t = ui.t;
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr, false);

    // ── Top Book Header (38px, draggable) ───────────────────────────────────
    let head = R::new(1, 1, fr.w - 2, MODERN_HEAD_H);
    if !st.set.settings_paper {
        ui.cv.blur_rect(head, 0);
    }
    ui.cv.fill(head, if st.set.settings_paper { t.panel } else { t.glass_panel() });
    ui.cv.fill(R::new(head.x, head.bottom() - 1, head.w, 1), t.border);
    ui.zone(head, Act::MDrag, Cur::Default);

    let badge = R::new(head.x + 12, head.y + 7, 24, 24);
    ui.cv.pxbox(badge, &BoxStyle::new(t.surface_hi, t.red));
    ui.cv.icon_in("gear", badge, 2, t.ember);
    let title_x = badge.right() + 10;
    let tw = ui.text_in(PX, R::new(title_x, head.y, 160, head.h - 1), "настройки", t.text_hi);
    let sub = crate::tf!("yami {} · {:.0} МБ", "yami {} · {:.0} MB", "yami {} · {:.0} MB", env!("CARGO_PKG_VERSION"), st.rss);
    ui.text_in(PX, R::new(title_x + tw + 12, head.y, 180, head.h - 1), &sub, t.text_faint);
    ui.button(R::new(head.right() - 32, head.y + 7, 24, 24), "", "close", Tone::Danger, false, true, Act::CloseModal);

    // ── Open-Book Geometry: Left Page | Center Spine | Right Page ───────────
    let lw = book_left_w(fr.w);
    let left_page = R::new(fr.x + 1, head.bottom(), lw, fr.bottom() - head.bottom() - 1);
    let spine = R::new(left_page.right(), head.bottom(), BOOK_SPINE_W, left_page.h);
    let right_page = R::new(spine.right(), head.bottom(), fr.right() - spine.right() - 1, left_page.h);

    // Left page background (slightly warmer/deeper page tone)
    ui.cv.fill(left_page, if st.set.settings_paper { t.panel.alpha(0.95) } else { t.panel.alpha(0.52) });
    // Center book spine crease (subtle shaded gutter)
    ui.cv.fill(spine, if st.set.settings_paper { t.surface.alpha(0.9) } else { t.bg.alpha(0.35) });
    ui.cv.fill(R::new(spine.x, spine.y, 1, spine.h), t.border.alpha(0.85));
    ui.cv.fill(R::new(spine.x + spine.w / 2, spine.y, 1, spine.h), t.border.alpha(0.55));
    ui.cv.fill(R::new(spine.right() - 1, spine.y, 1, spine.h), t.border.alpha(0.85));
    // Right page background (clean main reading page)
    ui.cv.fill(right_page, if st.set.settings_paper { t.bg } else { t.bg.alpha(0.18) });

    // ── LEFT PAGE: Live In-Window Search + Grouped Index + Live Status ──────
    let s_pad = 12;
    let has_q = !st.sfind.text.trim().is_empty();
    let clear_w = if has_q { 26 } else { 0 };
    let sf_r = R::new(left_page.x + s_pad, left_page.y + 12, left_page.w - s_pad * 2 - clear_w - if has_q { 4 } else { 0 }, 30);
    let sf_foc = st.field_focus == Some("sfind");
    ui.field(sf_r, &st.sfind, "Search settings…", sf_foc, false, Act::SField("sfind"));
    if has_q {
        ui.button(R::new(sf_r.right() + 4, sf_r.y + 2, 24, 26), "", "close", Tone::Ghost, false, true, Act::SCycle("sfind_clear"));
    }

    let idx_r = book_index_rect(w, h);
    ui.zone(idx_r, Act::SSideScroll, Cur::Default);
    ui.cv.push_clip(idx_r);
    let q = st.sfind.text.trim().to_lowercase();
    let mut y = idx_r.y + 4 - st.stab_scroll;
    let mut any_hit = false;
    for (gname, tabs_in_g) in GROUPS {
        let matched: Vec<&Tab> = tabs_in_g
            .iter()
            .filter(|tb| st.mods_here.shows(tb.id) && tab_matches(tb, &q))
            .collect();
        if matched.is_empty() {
            continue;
        }
        any_hit = true;
        ui.cv.fill(R::new(idx_r.x + 12, y + 6, 3, 10), t.red.alpha(0.85));
        ui.text_in(PX, R::new(idx_r.x + 21, y, idx_r.w - 30, 22), gname, t.text_faint);
        y += 23;
        for tb in matched {
            let r = R::new(idx_r.x + 10, y, idx_r.w - 22, 28);
            let active = st.stab == tb.id;
            let hov = ui.hover(r);
            if active {
                ui.cv.pxbox(r, &BoxStyle::new(t.selection, t.red));
                ui.cv.fill(R::new(r.x, r.y + 4, 3, r.h - 8), t.ember);
            } else if hov {
                ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi.alpha(0.75), t.border));
            }
            let ic = if active { t.ember } else if hov { t.red } else { t.text_dim };
            let tc = if active || hov { t.text_hi } else { t.text };
            ui.cv.icon(tb.icon, r.x + 10, r.cy() - 7, 2, ic);
            ui.text_in(PX, R::new(r.x + 30, r.y, r.w - 36, r.h), tb.name, tc);
            ui.zone(r, Act::STab(tb.id), Cur::Pointer);
            y += 30;
        }
        y += 7;
    }
    if !any_hit {
        ui.text_center(PX, R::new(idx_r.x + 10, idx_r.y + 24, idx_r.w - 20, 22), "no matching settings", t.text_faint);
    }
    let idx_full = y + st.stab_scroll - idx_r.y + 4;
    st.stab_h.set(idx_full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(idx_r.right() - 6, idx_r.y + 4, 4, idx_r.h - 8), idx_r.h, idx_full, st.stab_scroll);

    // Pinned Live Rice Status Card at bottom of Left Page
    let st_card = R::new(left_page.x + 10, left_page.bottom() - BOOK_STATUS_H - 6, left_page.w - 20, BOOK_STATUS_H);
    ui.cv.pxbox(st_card, &BoxStyle::new(t.surface.alpha(0.75), t.border));
    let mut sy = st_card.y + 8;
    let sx = st_card.x + 10;
    let sw_in = st_card.w - 20;
    let icons_val = if st.set.modern_icons { "Modern" } else { "Pixel" };
    let sfx_val = if st.set.trash_sfx { "On" } else { "Off" };
    let lyr_val = if st.set.lyrics_accent { "Accent" } else { "Pink" };
    let paper_val = if st.set.settings_paper {
        match (st.set.settings_paper_mode.as_str(), st.set.settings_paper_accent) {
            ("black", true) => "Black+Sync",
            ("black", false) => "Black Ink",
            (_, true) => "E-Ink+Sync",
            (_, false) => "E-Ink",
        }
    } else {
        "Theme"
    };
    for (lbl, val, hi) in [
        ("UI icons", icons_val, st.set.modern_icons),
        ("Trash SFX", sfx_val, st.set.trash_sfx),
        ("Lyrics", lyr_val, st.set.lyrics_accent),
        ("Book page", paper_val, st.set.settings_paper),
    ] {
        ui.cv.text_in(ui.f, PX, R::new(sx, sy, sw_in / 2, 18), lbl, t.text_faint);
        ui.cv.text_right(ui.f, PX, R::new(sx, sy, sw_in, 18), val, if hi { t.ember } else { t.text_dim });
        sy += 20;
    }

    // ── RIGHT PAGE: Hero Header + Eased Page-Flip Content + Page-Turn Footer ─
    let all_vis: Vec<&Tab> = tabs().filter(|tb| st.mods_here.shows(tb.id)).collect();
    let cur_idx = all_vis.iter().position(|tb| tb.id == st.stab).unwrap_or(0);
    let tb = all_vis.get(cur_idx).copied().unwrap_or(&GROUPS[0].1[0]);
    let page_total = all_vis.len().max(1);

    // Right page hero header
    let hero = R::new(right_page.x + 22, right_page.y + 10, right_page.w - 44, BOOK_HERO_H - 10);
    let h_ic = R::new(hero.x, hero.y + 3, 28, 28);
    ui.cv.pxbox(h_ic, &BoxStyle::new(t.surface, t.red));
    ui.cv.icon_in(tb.icon, h_ic, 2, t.ember);
    let grp = group_of(tb.id);
    if !grp.is_empty() {
        ui.text_in(PX, R::new(h_ic.right() + 12, hero.y, hero.w - 130, 15), grp, t.text_faint);
    }
    ui.text_in(PX, R::new(h_ic.right() + 12, hero.y + 16, hero.w - 130, 18), tb.name, t.text_hi);
    let pg_txt = format!("{:02} / {:02}", cur_idx + 1, page_total);
    ui.cv.text_right(ui.f, PX, R::new(hero.x, hero.y + 8, hero.w, 20), &pg_txt, t.text_faint);
    ui.cv.fill(R::new(hero.x, hero.bottom() + 4, hero.w, 1), t.border.alpha(0.75));

    // Compute cubic ease-out directional page-flip animation (0% CPU once settled)
    let (slide_x, flip_alpha, sweep_k) = if st.set.anim() {
        if let Some((at, dir)) = st.stab_anim {
            let dur = 190.0 * st.set.anim_speed.max(0.1);
            let p = (at.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            if p < 1.0 {
                ui.anim = true;
                let e = 1.0 - (1.0 - p).powi(3);
                let sx = (dir as f32 * (1.0 - e) * 34.0).round() as i32;
                (sx, 0.28 + 0.72 * e, 1.0 - e)
            } else {
                (0, 1.0, 0.0)
            }
        } else {
            (0, 1.0, 0.0)
        }
    } else {
        (0, 1.0, 0.0)
    };

    // Scrollable content area
    ui.zone(R::new(right_page.x, right_page.y + BOOK_HERO_H, right_page.w, right_page.h - BOOK_HERO_H - BOOK_FOOT_H), Act::SScroll, Cur::Default);
    let body = body_rect(w, h, 0, true);
    let off = if tb.own_scroll { 0 } else { scroll_of(st) };
    ui.cv.push_clip(R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8));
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
    // Subtle moving page-turn shadow sweep near the spine during flip
    if sweep_k > 0.01 {
        let sw_band = (28.0 * sweep_k).round().max(4.0) as i32;
        ui.cv.fill(R::new(right_page.x, right_page.y, sw_band, right_page.h), t.shade.fade(0.28 * sweep_k));
    }
    ui.cv.pop_clip();
    scrollbar(ui, R::new(right_page.right() - 10, body.y, 4, body.h), body.h, full, off);

    // Bottom page-turn footer (< Prev | Page progress | Next >)
    let foot = R::new(right_page.x + 22, right_page.bottom() - BOOK_FOOT_H, right_page.w - 44, BOOK_FOOT_H);
    ui.cv.fill(R::new(foot.x, foot.y, foot.w, 1), t.border.alpha(0.65));
    let prev_tb = all_vis[(cur_idx + page_total - 1) % page_total];
    let next_tb = all_vis[(cur_idx + 1) % page_total];
    let prev_lbl = crate::i18n::tr(prev_tb.name);
    let next_lbl = crate::i18n::tr(next_tb.name);
    let prev_w = (ui.f.width(PX, prev_lbl) + 34).clamp(96, 170);
    let next_w = (ui.f.width(PX, next_lbl) + 34).clamp(96, 170);
    ui.button(R::new(foot.x, foot.y + 6, prev_w, 24), prev_lbl, "left", Tone::Ghost, false, true, Act::SCycle("stab_prev"));
    ui.button(R::new(foot.right() - next_w, foot.y + 6, next_w, 24), next_lbl, "right", Tone::Ghost, false, true, Act::SCycle("stab_next"));

    // Center page progress bar
    let bar_w = (foot.w - prev_w - next_w - 40).clamp(80, 260);
    let bar_x = foot.x + (foot.w - bar_w) / 2;
    let bar_y = foot.y + 16;
    ui.cv.fill(R::new(bar_x, bar_y, bar_w, 3), t.border.alpha(0.6));
    let fill_w = ((bar_w as f32 * (cur_idx + 1) as f32 / page_total as f32).round() as i32).clamp(8, bar_w);
    ui.cv.fill(R::new(bar_x, bar_y, fill_w, 3), t.red);

    ui.t = saved_t;
    ui.cv.shade = saved_shade;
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

    /// колесо над списком вкладок
    pub fn settings_side_scroll(&mut self, d: i32) {
        let view_h = if self.st.set.settings_modern {
            let (w, h) = self
                .surfs
                .values()
                .find(|s| s.kind == SKind::Modal && !s.closing && s.w > 0 && s.h > 12)
                .map(|s| (s.w, s.h - 12))
                .unwrap_or_else(|| size_for(&self.st.set));
            book_index_rect(w, h).h
        } else {
            side_rect(SIZE.1, SIDE_W).h
        };
        let max = (self.st.stab_h.get() - view_h).max(0);
        self.st.stab_scroll = (self.st.stab_scroll + d * WHEEL).clamp(0, max);
        self.dirty(&SKind::Modal);
    }
}

pub fn title(ui: &mut Ui, x: i32, y: i32, w: i32, s: &str) -> i32 {
    let t = ui.t;
    ui.cv.fill(R::new(x, y + 7, 6, 6), t.red);
    ui.text_in(PX, R::new(x + 14, y, w - 14, 20), s, t.text);
    ui.cv.fill(R::new(x, y + 24, w, 1), t.border);
    y + 34
}

/// число в пикселях: ‹ значение › — щелчок по стрелке или колесо меняют на шаг
pub fn num_btn(ui: &mut Ui, r: R, label: &str, v: i32, key: &'static str) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if hov { t.red } else { t.border }).bevel(true));
    ui.text_in(PX, R::new(r.x + 8, r.y, r.w - 84, r.h), label, t.text_dim);
    ui.zone(r, Act::SNum(key, 1), Cur::Pointer);
    let (l, rr) = (R::new(r.right() - 72, r.y + 2, 16, r.h - 4), R::new(r.right() - 18, r.y + 2, 16, r.h - 4));
    for (b, icon) in [(l, "left"), (rr, "right")] {
        ui.cv.icon(icon, b.x + 1, b.cy() - 7, 2, if ui.hover(b) { t.ember } else { t.red });
    }
    ui.zone(l, Act::SNum(key, -1), Cur::Pointer);
    ui.zone(rr, Act::SNum(key, 1), Cur::Pointer);
    ui.cv.text_center(ui.f, PX, R::new(l.right(), r.y, rr.x - l.right(), r.h), &format!("{v}"), t.text);
}

/// кнопка выбора: подпись слева, значение справа; подписи — всё место, что значение не заняло
pub fn opt_btn(ui: &mut Ui, r: R, label: &str, val: &str, act: Act) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if hov { t.red } else { t.border }).bevel(true));
    // значение не наезжает на подпись: длинное — с многоточием, подписи — не меньше трети
    let lw = ui.f.width(PX, (ui.tr)(label)).min(r.w / 3);
    let room = r.w - 32 - lw - 12;
    let tv = (ui.tr)(val).to_string();
    let v = if ui.f.width(PX, &tv) > room { ui.f.elide(PX, &tv, room) } else { tv };
    let vw = ui.f.width(PX, &v);
    ui.text_in(PX, R::new(r.x + 8, r.y, r.w - 32 - vw - 12, r.h), label, t.text_dim);
    ui.cv.text_right(ui.f, PX, R::new(r.x, r.y, r.w - 24, r.h), &v, t.text);
    ui.cv.icon("right", r.right() - 18, r.cy() - 7, 2, t.red);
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
