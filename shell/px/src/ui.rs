// Немедленный UI: каждый кадр рисуем заново и записываем зоны (прямоугольник → действие).
// Клик ищет верхнюю зону под курсором и выполняет её действие; наведение — просто
// «курсор внутри прямоугольника» в момент рисования, без анимаций, а значит без мерцания.

use crate::font::{self, Face, Fonts};
use crate::gfx::{BoxStyle, Canvas, C, R};
use crate::icons::Icons;
use crate::theme::{Theme, CLEAR};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cur {
    Default,
    Pointer,
    Grab,
    Text,
    /// угол окна: тянуть — размер
    Resize,
}

#[derive(Clone, Debug)]
pub struct Zone<A> {
    pub r: R,
    pub act: A,
    pub cur: Cur,
}

/// однострочное поле ввода
#[derive(Default, Clone)]
pub struct Field {
    pub text: String,
    pub cur: usize,
    /// весь текст выделен (Ctrl+A): ввод заменяет его, стирание убирает целиком
    pub all: bool,
}

impl Field {
    pub fn set(&mut self, s: &str) {
        self.text = s.to_string();
        self.cur = self.text.chars().count();
        self.all = false;
    }
    /// выделить всё (пустое поле выделять нечего)
    pub fn select_all(&mut self) {
        self.all = !self.text.is_empty();
        self.cur = self.text.chars().count();
    }
    /// выделенный текст (для копирования)
    pub fn selected(&self) -> Option<&str> {
        self.all.then_some(self.text.as_str())
    }
    /// снять выделение вместе с текстом; true — было что снимать
    fn take_all(&mut self) -> bool {
        if self.all {
            self.clear();
            true
        } else {
            false
        }
    }
    fn byte(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.text.len())
    }
    pub fn insert(&mut self, s: &str) {
        self.take_all();
        let b = self.byte(self.cur);
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(b, &s);
        self.cur += s.chars().count();
    }
    pub fn backspace(&mut self, word: bool) {
        if self.take_all() || self.cur == 0 {
            return;
        }
        let chars: Vec<char> = self.text.chars().collect();
        let mut from = self.cur - 1;
        if word {
            while from > 0 && chars[from] == ' ' {
                from -= 1;
            }
            while from > 0 && chars[from - 1] != ' ' {
                from -= 1;
            }
        }
        let (a, b) = (self.byte(from), self.byte(self.cur));
        self.text.replace_range(a..b, "");
        self.cur = from;
    }
    pub fn delete(&mut self) {
        if self.take_all() {
            return;
        }
        let n = self.text.chars().count();
        if self.cur < n {
            let (a, b) = (self.byte(self.cur), self.byte(self.cur + 1));
            self.text.replace_range(a..b, "");
        }
    }
    pub fn left(&mut self) {
        // как в любом поле: стрелка снимает выделение и встаёт к его краю
        if std::mem::take(&mut self.all) {
            self.cur = 0;
            return;
        }
        self.cur = self.cur.saturating_sub(1);
    }
    pub fn right(&mut self) {
        self.all = false;
        self.cur = (self.cur + 1).min(self.text.chars().count());
    }
    pub fn home(&mut self) {
        self.all = false;
        self.cur = 0;
    }
    pub fn end(&mut self) {
        self.all = false;
        self.cur = self.text.chars().count();
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.cur = 0;
        self.all = false;
    }

    /// стереть (пароль): байты затираются нулями, а не просто отпускаются
    pub fn wipe(&mut self) {
        wipe(&mut self.text);
        self.cur = 0;
        self.all = false;
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Primary,
    Danger,
    Ghost,
}

pub struct Ui<'a, 'b, A> {
    pub cv: Canvas<'b>,
    pub f: &'a mut Fonts,
    pub ic: &'a mut Icons,
    pub t: Theme,
    pub zones: Vec<Zone<A>>,
    pub ptr: Option<(f64, f64)>,
    pub down: bool,
    /// нужен ещё кадр (идёт анимация)
    pub anim: bool,
    /// мигание курсора ввода
    pub blink: bool,
    /// перевод надписей приложения (у каждого своя таблица)
    pub tr: fn(&str) -> &str,
}

std::thread_local! {
    static SEARCH_PROBE: std::cell::RefCell<Option<Vec<(String, String, i32)>>> = const { std::cell::RefCell::new(None) };
}

/// Begin capturing rendered control labels, hints, and y-positions for live Settings search indexing.
pub fn probe_begin() {
    SEARCH_PROBE.with(|p| *p.borrow_mut() = Some(Vec::with_capacity(32)));
}

/// Record a control label + hint + local y-position during a search dry-run pass (no-op otherwise).
pub fn probe_record(title: &str, hint: &str, y: i32) {
    let t = title.trim();
    if t.is_empty() {
        return;
    }
    SEARCH_PROBE.with(|p| {
        if let Some(list) = p.borrow_mut().as_mut() {
            list.push((t.to_string(), hint.trim().to_string(), y));
        }
    });
}

/// Finish a search dry-run pass and return all captured `(title, hint, y)` entries.
pub fn probe_end() -> Vec<(String, String, i32)> {
    SEARCH_PROBE.with(|p| p.borrow_mut().take().unwrap_or_default())
}

/// действие зоны: каждое приложение со своим набором; `block` глушит клики по фону рамки
pub trait Action: Clone {
    fn block() -> Self;
}

impl<'a, 'b, A: Action> Ui<'a, 'b, A> {
    /// Construct a zero-pixel dry-run `Ui` used to index Settings controls & locations automatically.
    pub fn dry_run(cv: Canvas<'b>, f: &'a mut Fonts, ic: &'a mut Icons, t: Theme, tr: fn(&str) -> &str) -> Ui<'a, 'b, A> {
        Ui {
            cv,
            f,
            ic,
            t,
            zones: Vec::new(),
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr,
        }
    }
    pub fn hover(&self, r: R) -> bool {
        let r = R::new(r.x + self.cv.ox, r.y + self.cv.oy, r.w, r.h);
        self.ptr.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
    }
    /// зона щелчка; её часть за обрезкой холста не ловит ничего: строка, прокрученная под шапку
    /// списка, не перехватывает щелчки шапки
    pub fn zone(&mut self, r: R, act: A, cur: Cur) {
        self.cv.reach = self.cv.reach.max(r.y + r.h);
        let r = R::new(r.x + self.cv.ox, r.y + self.cv.oy, r.w, r.h).inter(&self.cv.clip_rect());
        if r.w > 0 && r.h > 0 {
            self.zones.push(Zone { r, act, cur });
        }
    }

    pub fn text(&mut self, face: Face, x: i32, y: i32, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text(self.f, face, x, y, s, c)
    }
    pub fn text_in(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_in(self.f, face, r, s, c)
    }
    pub fn text_center(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_center(self.f, face, r, s, c)
    }
    pub fn text_right(&mut self, face: Face, r: R, s: &str, c: C) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_right(self.f, face, r, s, c)
    }
    pub fn wrap(&mut self, face: Face, r: R, s: &str, c: C, lines: usize) -> i32 {
        let s = (self.tr)(s);
        self.cv.text_wrap(self.f, face, r, s, c, lines)
    }
    pub fn w(&mut self, face: Face, s: &str) -> i32 {
        let s = (self.tr)(s);
        self.f.width(face, s)
    }

    pub fn app_icon(&mut self, name: &str, x: i32, y: i32, size: i32, k: f32) {
        if let Some(img) = self.ic.app(name, size) {
            self.cv.image(&img, x, y, k);
        }
    }

    /// кнопка с фаской (px.rs Button): светлая грань сверху-слева, тёмная снизу-справа,
    /// жёсткая тень; при нажатии вдавливается на пиксель
    #[allow(clippy::too_many_arguments)]
    pub fn button(&mut self, r: R, text: &str, icon: &str, tone: Tone, selected: bool, enabled: bool, act: A) -> bool {
        if !text.is_empty() && !matches!(text, "применить" | "apply" | "x" | "+" | "-") {
            probe_record((self.tr)(text), "", r.y);
        }
        let t = self.t;
        let hov = enabled && self.hover(r);
        let down = hov && self.down;
        if self.cv.slab_buttons {
            let h = if hov { 1.0 } else { 0.0 };
            let solid = tone != Tone::Ghost || selected;
            let is_accent = matches!(tone, Tone::Primary | Tone::Danger) || (selected && tone != Tone::Ghost);
            let glass_neutral = self.cv.slab_glass && solid && !is_accent;
            let mut base = match tone {
                Tone::Primary => t.red,
                Tone::Danger => t.blood,
                Tone::Ghost => CLEAR,
                Tone::Plain => if t.light { C::hex(0xffffff) } else { t.surface_hi },
            };
            if selected {
                base = if tone == Tone::Ghost {
                    if t.light { C::hex(0xffffff) } else { t.surface_hi }
                } else {
                    t.red
                };
            }
            if !enabled && solid {
                base = t.surface.lerp(t.bg, 0.35);
            }
            let fill = if !solid {
                if self.cv.slab_glass {
                    C::hex(0xffffff).alpha((if t.light { 0.24 } else { 0.10 }) * h)
                } else {
                    t.selection.alpha(0.55 * h)
                }
            } else if glass_neutral {
                let a = if !enabled {
                    0.12
                } else if selected {
                    if t.light { 0.44 } else { 0.24 }
                } else if hov {
                    if t.light { 0.46 } else { 0.22 }
                } else if t.light {
                    0.30
                } else {
                    0.14
                };
                if t.light { C::hex(0xffffff).alpha(a) } else { t.surface_hi.lerp(C::hex(0xffffff), 0.14).alpha(a) }
            } else if hov && !down {
                let lift_to = if t.light { C::hex(0xffffff) } else { t.ember.lerp(C::hex(0xffffff), 0.55) };
                base.lerp(lift_to, if t.light && crate::theme::lightness(base) > 0.90 { 0.0 } else { 0.10 })
            } else {
                base
            };
            let fg = if !enabled {
                t.text_faint
            } else if !solid {
                t.text_dim.lerp(t.text_hi, h)
            } else if glass_neutral {
                if hov || selected { t.text_hi } else { t.text }
            } else if crate::theme::lightness(fill) > 0.52 {
                C::hex(0x1f1c18)
            } else {
                C::hex(0xf5f2eb)
            };
            let (dx, dy) = if glass_neutral {
                if down { (0, 1) } else { (0, 0) }
            } else if solid && down {
                (-1, 2)
            } else {
                (0, 0)
            };
            if glass_neutral {
                let gbd = if selected {
                    t.red.alpha(0.80)
                } else if hov {
                    t.border.alpha(0.85)
                } else if t.light {
                    C::hex(0x000000).alpha(0.16)
                } else {
                    C::hex(0xffffff).alpha(0.18)
                };
                self.cv.glass_slab(r, 4, fill, gbd, down);
            } else if solid {
                self.cv.slab_3d(r, 4, fill, down);
            } else if hov {
                self.cv.rounded_fill(r, 4, fill);
            }
            let face = font::PX;
            let tw = if text.is_empty() { 0 } else { self.w(face, text) };
            let iw = if icon.is_empty() || (tw > 0 && tw + 21 + 8 > r.w) { 0 } else { 14 };
            let gap = if tw > 0 && iw > 0 { 7 } else { 0 };
            let total = tw + iw + gap;
            let mut x = (r.x + (r.w - total) / 2).max(r.x + 4) + dx;
            if iw > 0 {
                self.cv.icon(icon, x, r.y + (r.h - 14) / 2 + dy, 2, fg);
                x += iw + gap;
            }
            if tw > 0 {
                let avail = r.right() - x - 4;
                self.text_in(face, R::new(x, r.y + dy, avail.max(0), r.h), text, fg);
            }
            if enabled {
                self.zone(r, act, Cur::Pointer);
            }
            return hov;
        }
        let h = if hov { 1.0 } else { 0.0 };
        let mut base = match tone {
            Tone::Primary => t.red,
            Tone::Danger => t.blood,
            Tone::Ghost => CLEAR,
            Tone::Plain => t.surface,
        };
        if selected {
            base = t.blood;
        }
        if !enabled {
            base = base.lerp(t.surface, 0.7);
        }
        let fill = if tone == Tone::Ghost && !selected {
            t.selection.alpha(0.6 * h)
        } else if tone == Tone::Primary && !selected {
            base.lerp(t.ember, h * 0.45)
        } else {
            base.lerp(t.surface_hi, h)
        };
        // на глубоком акценте (выбранное, «опасные») — белый в обеих темах
        let on_deep = if crate::theme::lightness(fill) > 0.6 { crate::gfx::C::hex(0x0b0909) } else { crate::theme::WHITE };
        let fg = if !enabled {
            t.text_faint
        } else if tone == Tone::Ghost && !selected {
            t.text_dim.lerp(t.text_hi, h)
        } else if tone == Tone::Plain && !selected {
            t.text
        } else if tone == Tone::Primary && !selected {
            t.on_accent
        } else {
            on_deep
        };
        let d = if down { 1 } else { 0 };
        if tone != Tone::Ghost || selected || hov {
            let solid = tone != Tone::Ghost || selected;
            let outline = if tone == Tone::Plain && !selected { t.border.lerp(t.red, h) } else { CLEAR };
            let st = BoxStyle::new(fill, outline).shadow(if solid { 2 } else { 0 }).bevel(solid).pressed(down);
            self.cv.pxbox(R::new(r.x + d, r.y + d, r.w, r.h), &st);
        }
        // содержимое по центру
        let face = font::PX;
        let tw = if text.is_empty() { 0 } else { self.w(face, text) };
        // длинная надпись (другой язык) важнее значка: значок уступает ей место
        let iw = if icon.is_empty() || (tw > 0 && tw + 21 + 8 > r.w) { 0 } else { 14 };
        let gap = if tw > 0 && iw > 0 { 7 } else { 0 };
        let total = tw + iw + gap;
        let mut x = (r.x + (r.w - total) / 2).max(r.x + 4) + d;
        if iw > 0 {
            self.cv.icon(icon, x, r.y + (r.h - 14) / 2 + d, 2, fg);
            x += iw + gap;
        }
        if tw > 0 {
            let avail = r.right() - x - 4;
            self.text_in(face, R::new(x, r.y + d, avail.max(0), r.h), text, fg);
        }
        if enabled {
            self.zone(r, act, Cur::Pointer);
        }
        hov
    }

    /// маленькая кнопка-иконка без подложки
    pub fn ghost(&mut self, r: R, icon: &str, act: A) -> bool {
        self.button(r, "", icon, Tone::Ghost, false, true, act)
    }

    /// пиксельный флажок: квадрат с «лампочкой» внутри и подпись
    pub fn toggle(&mut self, r: R, text: &str, hint: &str, on: bool, act: A) {
        probe_record((self.tr)(text), if hint.is_empty() { "" } else { (self.tr)(hint) }, r.y);
        let t = self.t;
        let hov = self.hover(r);
        if self.cv.slab_buttons {
            if hov {
                let hov_bg = if self.cv.slab_glass {
                    C::hex(0xffffff).alpha(if t.light { 0.22 } else { 0.07 })
                } else {
                    t.surface.alpha(0.55)
                };
                self.cv.rounded_fill(r, 4, hov_bg);
            }
            let sw_w = 40;
            let sw_h = 22;
            let sw = R::new(r.right() - sw_w - 4, r.y + (r.h - sw_h) / 2, sw_w, sw_h);
            self.cv.pill_switch(sw, on, t.red, t.light);
            let tx_w = (sw.x - r.x - 10).max(20);
            if hint.is_empty() {
                self.text_in(font::PX, R::new(r.x + 4, r.y, tx_w, r.h), text, if hov || on { t.text_hi } else { t.text });
            } else {
                self.text_in(font::PX, R::new(r.x + 4, r.y + 2, tx_w, 20), text, if hov || on { t.text_hi } else { t.text });
                self.text_in(font::PX, R::new(r.x + 4, r.y + 21, tx_w, 16), hint, t.text_faint);
            }
            self.zone(r, act, Cur::Pointer);
            return;
        }
        let b = R::new(r.x, r.y + 4, 16, 16);
        self.cv.pxbox(b, &BoxStyle::new(t.code_bg, if hov { t.red } else { t.border }));
        if on {
            self.cv.fill(R::new(b.x + 4, b.y + 4, 8, 8), t.ember);
        }
        self.text_in(font::PX, R::new(r.x + 26, r.y + 2, r.w - 26, 20), text, if hov { t.text_hi } else { t.text });
        if !hint.is_empty() {
            self.text_in(font::PX, R::new(r.x + 26, r.y + 22, r.w - 26, 16), hint, t.text_faint);
        }
        self.zone(r, act, Cur::Pointer);
    }

    /// ползунок из клеток: подпись, значение справа, шкала под ними
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, r: R, text: &str, v: f32, vtext: &str, segments: i32, act: A) {
        probe_record((self.tr)(text), "", r.y);
        let t = self.t;
        if self.cv.slab_buttons {
            let v = v.clamp(0.0, 1.0);
            self.text_in(font::PX, R::new(r.x, r.y, r.w - 80, 18), text, t.text_hi);
            self.text_right(font::PX, R::new(r.x, r.y, r.w, 18), vtext, t.text_dim);
            let tr = R::new(r.x, r.y + 23, r.w, 12);
            let hit = R::new(r.x, r.y + 15, r.w, 28);
            let hov = self.hover(hit);
            let down = hov && self.down;

            // Recessed groove channel with subtle vertical tick dividers (glass-translucent in Classic Glass)
            let (well_bg, well_bd, tick_c) = if self.cv.slab_glass {
                if t.light {
                    (C::hex(0x000000).alpha(0.10), C::hex(0x000000).alpha(0.16), C::hex(0x000000).alpha(0.14))
                } else {
                    (C::hex(0x000000).alpha(0.26), C::hex(0xffffff).alpha(0.18), C::hex(0xffffff).alpha(0.12))
                }
            } else if t.light {
                (C::hex(0xdfd9ce), C::hex(0xcbc4b7), C::hex(0xc1b9ab))
            } else {
                (t.code_bg, t.border, t.surface)
            };
            self.cv.tactile_well(tr, 3, well_bg, well_bd, t.light);
            let segs = segments.clamp(4, 16);
            for i in 1..segs {
                let tx = tr.x + (tr.w * i) / segs;
                self.cv.fill(R::new(tx, tr.y + 3, 1, tr.h - 6), tick_c);
            }

            // Unified 22x24 sculpted vertical tactile adjuster across Alabaster White, Matte Black, and Classic Glass
            let thumb_w = 22;
            let thumb_h = 24;
            let travel = (tr.w - thumb_w).max(1);
            let kx = tr.x + ((travel as f32) * v).round() as i32;
            let fill_w = (kx + thumb_w / 2 - tr.x - 4).max(0);
            if fill_w > 3 {
                let rail_c = if t.light && !self.cv.slab_glass {
                    C::hex(0x59524a).lerp(t.red, 0.16)
                } else {
                    t.red.lerp(t.ember, 0.22)
                };
                self.cv.rounded_fill(R::new(tr.x + 4, tr.y + 4, fill_w, 4), 2, rail_c);
            }
            // Always keep the 22x24 sculpted vertical adjuster 100% opaque ceramic across White, Matte Black, and Classic Glass
            let thumb_r = R::new(kx, tr.cy() - thumb_h / 2, thumb_w, thumb_h);
            let (dx, dy) = if down { (-1, 2) } else { (0, 0) };
            let thumb_face = if t.light {
                if hov { C::hex(0xffffff) } else { C::hex(0xfcfbf9) }
            } else if hov {
                C::hex(0xffffff)
            } else {
                C::hex(0xf4f1ea)
            };
            self.cv.slab_3d(thumb_r, 4, thumb_face, down);
            if hov {
                let grip_c = if t.light { C::hex(0xd4cdc1) } else { t.red };
                self.cv.fill(R::new(thumb_r.x + thumb_r.w / 2 - 1 + dx, thumb_r.y + 7 + dy, 2, thumb_r.h - 14), grip_c);
            }
            self.zone(hit, act, Cur::Pointer);
            return;
        }
        self.text_in(font::PX, R::new(r.x, r.y, r.w - 80, 20), text, t.text);
        self.text_right(font::PX, R::new(r.x, r.y, r.w, 20), vtext, t.red);
        let g = R::new(r.x, r.y + 24, r.w, 12);
        let hov = self.hover(R::new(r.x, r.y + 18, r.w, 22));
        self.cv.gauge(g, segments, v, if hov { t.ember } else { t.red }, if hov { t.surface_hi } else { t.surface.lerp(t.border, 0.3) }, 2);
        self.zone(R::new(r.x, r.y + 18, r.w, 22), act, Cur::Pointer);
    }

    /// поле ввода: тёмное, рамка, при фокусе — акцент, курсор-уголь
    pub fn field(&mut self, r: R, f: &Field, placeholder: &str, focused: bool, masked: bool, act: A) {
        if !placeholder.is_empty() {
            probe_record((self.tr)(placeholder), "", r.y);
        }
        let t = self.t;
        if self.cv.slab_buttons {
            let (fill, bd) = if self.cv.slab_glass {
                let f = if t.light { C::hex(0xffffff).alpha(0.36) } else { C::hex(0x000000).alpha(0.28) };
                let b = if focused { t.red } else if t.light { C::hex(0x000000).alpha(0.18) } else { C::hex(0xffffff).alpha(0.20) };
                (f, b)
            } else {
                (if t.light { C::hex(0xffffff) } else { t.code_bg }, if focused { t.red } else { t.border })
            };
            self.cv.tactile_well(r, 4, fill, bd, t.light);
        } else {
            self.cv.pxbox(r, &BoxStyle::new(t.code_bg, if focused { t.red } else { t.border }));
        }
        let inner = R::new(r.x + 10, r.y, r.w - 20, r.h);
        let face = font::PX;
        let shown: String = if masked { "■".repeat(f.text.chars().count()) } else { f.text.clone() };
        let before: String = shown.chars().take(f.cur).collect();
        // введённое — как есть, без перевода интерфейса (набранное «сон» не станет «sleep»)
        let bw = self.f.width(face, &before);
        // прокрутка: курсор всегда виден
        let shift = (bw - (inner.w - 10)).max(0);
        self.cv.push_clip(inner);
        if shown.is_empty() {
            // в фокусе подсказка начинается за курсором, иначе он закрывает её первую букву
            let off = if focused { 12 } else { 0 };
            self.text_in(face, R::new(inner.x + off, inner.y, inner.w - off, inner.h), placeholder, t.text_faint);
        } else {
            let y = inner.y + (inner.h - self.f.line(face)) / 2;
            if f.all {
                // выделение — подложка цвета выделения под всем текстом
                let tw = self.f.width(face, &shown);
                self.cv.fill(R::new(inner.x - shift - 1, y - 1, tw + 2, self.f.line(face) + 2), t.selection);
            }
            self.cv.text(self.f, face, inner.x - shift, y, &shown, if f.all { t.text_hi } else { t.text });
        }
        if focused && self.blink {
            let lh = self.f.line(face);
            self.cv.fill(R::new(inner.x - shift + bw, r.y + (r.h - lh) / 2, 8, lh), t.ember);
        }
        self.cv.pop_clip();
        self.zone(r, act, Cur::Text);
    }

    /// шапка панели: квадрат-маркер, заголовок, справа — кнопки
    pub fn header(&mut self, r: R, icon: &str, title: &str, sub: &str) {
        let t = self.t;
        self.cv.header(&t, r);
        let mut x = r.x + 10;
        if icon.is_empty() {
            self.cv.fill(R::new(x, r.cy() - 3, 6, 6), t.red);
            x += 14;
        } else {
            self.cv.icon(icon, x, r.cy() - 7, 2, t.red);
            x += 22;
        }
        let w = self.text_in(font::PX, R::new(x, r.y, r.w - x - 40, r.h - 1), title, t.text);
        if !sub.is_empty() {
            self.text_in(font::PX, R::new(x + w + 8, r.y, r.w / 2, r.h - 1), sub, t.text_faint);
        }
    }

    /// рамка окна шелла: стекло, контур, тень
    pub fn frame(&mut self, r: R, accent: bool) {
        let t = self.t;
        self.cv.pxbox(r, &BoxStyle::new(t.glass_bg(), if accent { t.red } else { t.border }).shadow(6));
        self.zone(r, A::block(), Cur::Default);
    }
}

/// затереть строку нулями и очистить (пароли не остаются в отпущенной памяти)
pub fn wipe(s: &mut String) {
    // SAFETY: нули — допустимый UTF-8
    unsafe { std::ptr::write_bytes(s.as_mut_vec().as_mut_ptr(), 0, s.len()) };
    s.clear();
}

/// текст из буфера обмена для поля ввода: не дольше секунды и не больше 64 КБ — зависшая
/// программа-владелец буфера не должна замораживать окно
pub fn paste() -> Option<String> {
    use std::io::Read;
    let mut ch = std::process::Command::new("wl-paste").args(["-n", "-t", "text"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let mut out = ch.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = (&mut out).take(64 * 1024).read_to_end(&mut b);
        let _ = tx.send(b);
    });
    let r = rx.recv_timeout(std::time::Duration::from_secs(1)).ok();
    let _ = ch.kill();
    let _ = ch.wait();
    r.map(|b| String::from_utf8_lossy(&b).replace(['\n', '\r'], " "))
}
