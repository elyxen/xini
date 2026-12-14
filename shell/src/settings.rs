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
pub const MODERN_SIZE: (i32, i32) = (1586, 900);
const SIDE_W: i32 = 168;
const ROW_H: i32 = 26;
const HEAD_H: i32 = 22;
const MODERN_HEAD_H: i32 = 42;
const MODERN_SUB_H: i32 = 42;

pub fn size_for(set: &crate::config::Settings) -> (i32, i32) {
    if set.settings_modern {
        MODERN_SIZE
    } else {
        SIZE
    }
}

/// Screen-aware centered window size: tall, spacious layout with slightly wider frame
/// while keeping clean clearance for the top bar and bottom dock.
pub fn size_for_output(set: &crate::config::Settings, ow: i32, oh: i32) -> (i32, i32) {
    if !set.settings_modern {
        return SIZE;
    }
    if ow <= 0 || oh <= 0 {
        return MODERN_SIZE;
    }
    let frame_w = (ow * 88 / 100).clamp(820, 1580).min(ow - 48);
    let w = frame_w + 6;
    let h = (oh * 84 / 100).clamp(760, 960).min((oh - 100).max(640));
    (w, h)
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
            tab("look", "вид", "eye", "пиксельность пиксели лёгкий режим слабый тормозит виртуалка эффекты развёртка размытие значки иконки курсор pixel pixelation lite slow lag vm animation effects reveal scanlines blur icons modern wifi cursor visual aparência pixels pixelização leve lento animação efeitos desfoque ícones cursor", tab_look), // i18n-ok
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

/// где рисовать содержимое (видимая часть) — общее для рисования и колеса
fn body_rect(w: i32, h: i32, sw: i32, modern: bool) -> R {
    let fr = R::new(0, 0, w - 6, h - 6);
    if modern {
        let top = 1 + MODERN_HEAD_H + MODERN_SUB_H + 14;
        let card = R::new(fr.x + 18, top, fr.w - 36, (fr.bottom() - top - 16).max(200));
        let inner_w = (card.w - 44).max(200);
        R::new(card.x + 20, card.y + 16, inner_w, (card.h - 32).max(160))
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
    let t = ui.t;
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr, false);

    // ── Row 1: Clean Window Titlebar (42px) with Centered Category Deck ────
    let head = R::new(1, 1, fr.w - 2, MODERN_HEAD_H);
    ui.cv.blur_rect(head, 0);
    ui.cv.fill(head, t.glass_panel());
    ui.cv.fill(R::new(head.x, head.bottom() - 1, head.w, 1), t.border);
    ui.zone(head, Act::MDrag, Cur::Default);

    // Left: gear badge + title + subtle version/RAM info
    let badge = R::new(head.x + 14, head.y + 8, 26, 26);
    ui.cv.pxbox(badge, &BoxStyle::new(t.surface_hi, t.red));
    ui.cv.icon_in("gear", badge, 2, t.ember);
    let title_x = badge.right() + 10;
    let tw = ui.text_in(PX, R::new(title_x, head.y, 140, head.h - 1), "настройки", t.text_hi);
    let sub = crate::tf!("{} · {:.0} МБ", "{} · {:.0} MB", "{} · {:.0} MB", env!("CARGO_PKG_VERSION"), st.rss);
    ui.text_in(PX, R::new(title_x + tw + 10, head.y, 130, head.h - 1), &sub, t.text_faint);

    // Center: 4 Category pills (Appearance, Desktop, Actions, System)
    let active_grp = group_of(st.stab);
    let mut cat_items: Vec<(&str, &str, &'static str)> = Vec::with_capacity(GROUPS.len());
    for (gname, tabs) in GROUPS {
        if let Some(first) = tabs.iter().find(|tb| st.mods_here.shows(tb.id)) {
            cat_items.push((gname, first.icon, first.id));
        }
    }
    let cat_ws: Vec<i32> = cat_items.iter().map(|(g, _, _)| (ui.w(PX, g) + 34).max(96)).collect();
    let cat_gap = 6;
    let total_cw: i32 = cat_ws.iter().sum::<i32>() + cat_gap * (cat_ws.len().saturating_sub(1) as i32);
    let mut cx = head.x + (head.w - total_cw) / 2;
    let min_cx = title_x + tw + 140;
    if cx < min_cx {
        cx = min_cx;
    }
    for ((gname, _, first_id), cw) in cat_items.iter().zip(cat_ws.iter()) {
        let r = R::new(cx, head.y + 8, *cw, 26);
        let sel = *gname == active_grp;
        let hov = ui.hover(r);
        if sel {
            ui.cv.pxbox(r, &BoxStyle::new(t.selection, t.red));
            ui.cv.fill(R::new(r.x + 6, r.bottom() - 2, r.w - 12, 2), t.ember);
        } else if hov {
            ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi.alpha(0.75), t.border));
        }
        ui.text_center(PX, r, gname, if sel || hov { t.text_hi } else { t.text_dim });
        ui.zone(r, Act::STab(first_id), Cur::Pointer);
        cx += *cw + cat_gap;
    }

    // Right: Close button only (clean native window)
    ui.button(R::new(head.right() - 34, head.y + 9, 24, 24), "", "close", Tone::Danger, false, true, Act::CloseModal);

    // ── Row 2: Horizontal Sub-Tab Bar (42px) for Active Category ───────────
    let subbar = R::new(1, head.bottom(), fr.w - 2, MODERN_SUB_H);
    ui.cv.fill(subbar, t.panel.alpha(0.55));
    ui.cv.fill(R::new(subbar.x, subbar.bottom() - 1, subbar.w, 1), t.border);

    let active_tabs: Vec<&Tab> = GROUPS
        .iter()
        .find(|(g, _)| *g == active_grp)
        .map(|(_, ts)| ts.iter().filter(|tb| st.mods_here.shows(tb.id)).collect())
        .unwrap_or_default();
    let tab_ws: Vec<i32> = active_tabs.iter().map(|tb| (ui.w(PX, tb.name) + 42).max(94)).collect();
    let tab_gap = 8;
    let total_tw: i32 = tab_ws.iter().sum::<i32>() + tab_gap * (tab_ws.len().saturating_sub(1) as i32);
    let mut tx = subbar.x + ((subbar.w - total_tw) / 2).max(16);
    for (tb, tw) in active_tabs.iter().zip(tab_ws.iter()) {
        let r = R::new(tx, subbar.y + 7, *tw, 28);
        let active = st.stab == tb.id;
        let hov = ui.hover(r);
        if active {
            ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, t.red));
            ui.cv.fill(R::new(r.x + 4, r.bottom() - 2, r.w - 8, 2), t.ember);
        } else if hov {
            ui.cv.pxbox(r, &BoxStyle::new(t.surface.alpha(0.8), t.border));
        }
        let ic = if active { t.ember } else if hov { t.red } else { t.text_dim };
        let tc = if active || hov { t.text_hi } else { t.text };
        ui.cv.icon(tb.icon, r.x + 11, r.cy() - 7, 2, ic);
        ui.text_in(PX, R::new(r.x + 31, r.y, r.w - 37, r.h), tb.name, tc);
        ui.zone(r, Act::STab(tb.id), Cur::Pointer);
        tx += *tw + tab_gap;
    }

    // ── Row 3: Spacious Framed Content Card ─────────────────────────────────
    let tb = find(st.stab).unwrap_or(&GROUPS[0].1[0]);
    let top = subbar.bottom() + 14;
    let card = R::new(fr.x + 18, top, fr.w - 36, (fr.bottom() - top - 16).max(200));
    ui.zone(R::new(fr.x + 1, subbar.bottom(), fr.w - 2, fr.bottom() - subbar.bottom() - 1), Act::SScroll, Cur::Default);
    ui.cv.pxbox(card, &BoxStyle::new(t.panel.alpha(0.36), t.border.alpha(0.75)));

    let body = body_rect(w, h, 0, true);
    let off = if tb.own_scroll { 0 } else { scroll_of(st) };
    ui.cv.push_clip(R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8));
    ui.cv.reach = i32::MIN;
    (tb.draw)(ui, st, R::new(body.x, body.y - off, body.w, body.h));
    let full = if tb.own_scroll { body.h } else { ui.cv.reach.saturating_add(off + 18 - body.y).max(body.h) };
    st.sscroll_h.set(full);
    ui.cv.pop_clip();
    scrollbar(ui, R::new(card.right() - 10, card.y + 12, 4, card.h - 24), body.h, full, off);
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
        if self.st.set.settings_modern {
            return;
        }
        let h = SIZE.1;
        let max = (self.st.stab_h.get() - side_rect(h, SIDE_W).h).max(0);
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
                Keysym::Escape => self.st.field_focus = None,
                Keysym::Return | Keysym::KP_Enter => {
                    if f == "hex" {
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
