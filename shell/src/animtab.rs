// Настройки → анимации: два полностью раздельных движка — Legacy (лёгкий, с узорами и клетками)
// и Новые плавные анимации (Default или Jelly, без узоров). Включён строго один из них.

use crate::app::{App, State};
use crate::config::{Anim, ANIM_GROUPS, ANIM_SPEEDS, REVEALS};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settabs::reveal_name;
use crate::settings::{num_btn, opt_btn, title};
use crate::ui::{Act, Cur, Tone, Ui};
use std::time::Instant;

/// что меняет щелчок в строке группы
const OPEN: u8 = 0;
const CLOSE: u8 = 1;
const SPEED: u8 = 2;
const MOTION: u8 = 3;
pub(crate) const DEMO: u8 = 4;
/// пауза между открытием и закрытием образца, мс
const HOLD: f32 = 600.0;

fn style_name(id: &str) -> &'static str {
    if id.is_empty() {
        "как везде"
    } else {
        reveal_name(id)
    }
}

/// образец сейчас: (k, raw_t, closing); None — стоит открытым
fn demo_state(st: &State, gi: usize) -> Option<(f32, f32, bool)> {
    let (g, at) = st.anim_demo?;
    if g as usize != gi || !st.set.anim() {
        return None;
    }
    let id = ANIM_GROUPS[gi].0;
    let s = &st.set;
    let smooth = s.smooth_anim();
    let jelly = s.jelly_anim();
    let open = if jelly {
        (s.anim_ms(id) * 1.65).max(340.0 * s.anim_speed.max(0.1))
    } else if smooth {
        s.anim_ms(id) * 1.25
    } else if s.reveal_for(id, false) == "none" {
        0.0
    } else {
        s.anim_ms(id)
    };
    let close = if !s.anim_close {
        0.0
    } else if jelly {
        (s.anim_ms(id) * 1.05).max(210.0 * s.anim_speed.max(0.1))
    } else if smooth {
        s.anim_ms(id) * 0.85
    } else if s.reveal_for(id, true) == "none" {
        0.0
    } else {
        s.anim_ms(id) * 0.7
    };
    let el = at.elapsed().as_secs_f32() * 1000.0;
    if el < open {
        let t = (el / open.max(1.0)).clamp(0.0, 1.0);
        let k = if jelly {
            crate::render::jelly_spring(t)
        } else if smooth {
            1.0 - (1.0 - t).powi(5)
        } else {
            1.0 - (1.0 - t).powi(3)
        };
        return Some((k, t, false));
    }
    if el < open + HOLD {
        return Some((1.0, 1.0, false));
    }
    let el = el - open - HOLD;
    if el < close {
        let t = (el / close.max(1.0)).clamp(0.0, 1.0);
        let k = if jelly {
            crate::render::jelly_close(t)
        } else if smooth {
            1.0 - t.powi(3)
        } else {
            1.0 - t * t
        };
        return Some((k, t, true));
    }
    (el < close + 300.0).then_some((0.0, 1.0, true))
}

/// образец группы: «сцена» и на ней панель той формы, что у группы
pub(crate) fn sample(ui: &mut Ui, st: &State, gi: usize, r: R) {
    let t = ui.t;
    let id = ANIM_GROUPS[gi].0;
    let hov = ui.hover(r);
    ui.cv.pxbox(r, &BoxStyle::new(t.bg, if hov { t.red } else { t.border }));
    let (k, raw_t, closing) = demo_state(st, gi).unwrap_or((1.0, 1.0, false));
    if st.anim_demo.is_some_and(|d| d.0 as usize == gi) {
        ui.anim = true;
    }
    let a = st.set.anim_of(id);
    let smooth = st.set.smooth_anim();
    let jelly = st.set.jelly_anim();
    let style = st.set.reveal_for(id, closing);
    // место панели на сцене, как у настоящей: окно в центре, всплывашка под баром, карточка справа…
    let p = match id {
        "popups" => R::new(r.x + 44, r.y + 13, 44, 38),
        "menus" => R::new(r.x + 30, r.y + 16, 40, 34),
        "notifs" => R::new(r.x + 42, r.y + 8, 48, 24),
        "widgets" => R::new(r.x + 10, r.y + 14, 34, 36),
        "dock" => R::new(r.x + 20, r.y + r.h - 18, r.w - 40, 12),
        _ => R::new(r.x + 16, r.y + 12, r.w - 32, r.h - 24),
    };
    if id == "popups" {
        ui.cv.fill(R::new(r.x + 3, r.y + 3, r.w - 6, 6), t.surface_hi);
    }
    // движение: окна и всплывашки опускаются на место, карточки въезжают справа, док — снизу
    let travel = if jelly { 16.0 } else if smooth { 12.0 } else { 8.0 };
    let off = ((1.0 - k) * travel).round() as i32;
    let mut p = if !a.motion {
        p
    } else {
        match id {
            "notifs" => R::new(p.x + off * 2, p.y, p.w, p.h),
            "dock" => R::new(p.x, p.y + off, p.w, p.h),
            _ => R::new(p.x, p.y - off, p.w, p.h),
        }
    };
    // лёгкий squash & stretch на живом образце в режиме Jelly
    if jelly && a.motion && raw_t < 1.0 && !closing {
        let wob = crate::render::jelly_wobble(raw_t);
        let dw = (-(wob * 8.0)).round() as i32;
        let dh = (wob * 6.0).round() as i32;
        p = R::new(p.x - dw / 2, p.y - dh / 2, (p.w + dw).max(12), (p.h + dh).max(8));
    }
    if k <= 0.0 {
        ui.zone(r, Act::SAnim(gi as u8, DEMO), Cur::Pointer);
        return;
    }
    let was = ui.cv.opacity;
    if smooth {
        let full_tint = matches!(id, "popups" | "dock" | "notifs");
        let alpha = if full_tint {
            1.0
        } else if closing {
            (1.0 - raw_t * raw_t).clamp(0.0, 1.0)
        } else {
            let a = (raw_t * 1.5).min(1.0);
            0.40 + 0.60 * (1.0 - (1.0 - a).powi(4))
        };
        ui.cv.opacity = was * alpha;
    } else {
        let pixel = !matches!(style, "fade" | "none");
        ui.cv.opacity = was * if pixel { (0.35 + 0.65 * k).min(1.0) } else { k };
    }
    // рисовать только внутри сцены: въезд справа не вылезает за рамку
    ui.cv.push_clip(R::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4));
    ui.cv.pxbox(p, &BoxStyle::new(t.surface, t.border).shadow(2));
    let rows = ((p.h - 8) / 8).clamp(1, 4);
    for i in 0..rows {
        let w = (p.w - 12 - i * 6).max(6);
        ui.cv.fill(R::new(p.x + 6, p.y + 6 + i * 8, w, 3), if i == 0 { t.red } else { t.text_faint });
    }
    if !smooth && !matches!(style, "fade" | "none") && k < 1.0 {
        ui.cv.dissolve_rect_as(R::new(p.x - 3, p.y - 3, p.w + 8, p.h + 8), k, 2, yami_px::gfx::Reveal::from_id(style), st.set.reveal_grain);
    }
    ui.cv.pop_clip();
    ui.cv.opacity = was;
    ui.zone(r, Act::SAnim(gi as u8, DEMO), Cur::Pointer);
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let x2 = b.x + half + 20;
    let mut y = title(ui, b.x, b.y, b.w, "везде");

    // Строго раздельный выбор движка: либо Legacy (с узорами), либо Новые плавные (Default / Jelly)
    ui.button(
        R::new(b.x, y, half, 28),
        "legacy (лёгкий)",
        "",
        if !s.anim_smooth { Tone::Primary } else { Tone::Plain },
        !s.anim_smooth,
        true,
        Act::SCycle("anim_mode_legacy"),
    );
    ui.button(
        R::new(x2, y, half, 28),
        "новые (плавные)",
        "",
        if s.anim_smooth { Tone::Primary } else { Tone::Plain },
        s.anim_smooth,
        true,
        Act::SCycle("anim_mode_new"),
    );
    y += 38;

    ui.toggle(R::new(b.x, y, half, 26), "анимации", "", s.animations, Act::SBool("animations"));
    ui.toggle(R::new(x2, y, half, 26), "анимация закрытия", "", s.anim_close, Act::SBool("anim_close"));
    y += 34;
    ui.toggle(R::new(b.x, y, half, 26), "анимация столов", "", s.bar_ws_anim, Act::SBool("bar_ws_anim"));
    ui.toggle(R::new(x2, y, half, 26), "анимация задач", "", s.bar_task_anim, Act::SBool("bar_task_anim"));
    y += 34;
    ui.toggle(R::new(b.x, y, half, 36), "Smooth open/close", "Replace Yami pixel dissolve", s.niri_smooth_windows, Act::SBool("niri_smooth_windows"));
    ui.toggle(R::new(x2, y, half, 36), "Crisp resize (1:1)", "No-stretch smooth resize", s.niri_crisp_resize, Act::SBool("niri_crisp_resize"));
    y += 42;
    ui.slider(R::new(b.x, y, b.w, 40), "скорость анимаций (меньше — быстрее)", (s.anim_speed - 0.3) / 1.7, &format!("×{:.1}", s.anim_speed), 17, Act::SSlider("anim_speed", 0.3, 2.0, 17));
    y += 50;

    if !s.anim_smooth {
        // Узоры и размер клеток — только в Legacy-режиме
        opt_btn(ui, R::new(b.x, y, half, 26), "узор", reveal_name(&s.reveal), Act::SCycle("reveal"));
        num_btn(ui, R::new(x2, y, half, 26), "размер клеток", s.num("reveal_grain"), "reveal_grain");
        y += 32;
    } else {
        // Тип новой анимации: Default (плавный) или Jelly (упругий)
        let is_jelly = s.anim_style == "jelly";
        ui.button(
            R::new(b.x, y, half, 28),
            "default (плавный)",
            "",
            if !is_jelly { Tone::Primary } else { Tone::Plain },
            !is_jelly,
            true,
            Act::SCycle("anim_style_default"),
        );
        ui.button(
            R::new(x2, y, half, 28),
            "jelly (упругий)",
            "",
            if is_jelly { Tone::Primary } else { Tone::Plain },
            is_jelly,
            true,
            Act::SCycle("anim_style_jelly"),
        );
        y += 36;
        ui.text_in(PX, R::new(b.x, y, b.w, 18), "узоры и клетки доступны только в legacy-режиме", t.text_faint);
        y += 22;
    }

    if s.lite {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "лёгкий режим: анимаций нет (настройки → вид)", t.warn);
        y += 22;
    } else if !s.animations {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "анимации выключены: всё открывается сразу", t.text_faint);
        y += 22;
    }
    y += 8;
    y = title(ui, b.x, y, b.w, "по панелям");
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "щелчок по образцу покажет, как это выглядит", t.text_faint);
    y += 26;
    let sw = 96;
    let cx = b.x + sw + 14;
    let cw = (b.w - sw - 14 - 12) / 2;
    for (gi, (id, name, what, _)) in ANIM_GROUPS.iter().enumerate() {
        let a = s.anim_of(id);
        let sh = if s.anim_smooth { 62 } else { 76 };
        sample(ui, st, gi, R::new(b.x, y, sw, sh));
        let nw = ui.text_in(PX, R::new(cx, y, cw, 18), name, t.text);
        ui.text_in(PX, R::new(cx + nw + 10, y, b.right() - cx - nw - 10, 18), what, t.text_faint);
        let g = gi as u8;
        let ms = s.anim_ms(id).round() as i32;
        if !s.anim_smooth {
            opt_btn(ui, R::new(cx, y + 22, cw, 26), "появление", style_name(&a.open), Act::SAnim(g, OPEN));
            opt_btn(ui, R::new(cx + cw + 12, y + 22, cw, 26), "закрытие", style_name(&a.close), Act::SAnim(g, CLOSE));
            opt_btn(ui, R::new(cx, y + 52, cw, 26), "длительность", &crate::tf!("{} мс", "{} ms", "{} ms", ms), Act::SAnim(g, SPEED));
            ui.toggle(R::new(cx + cw + 12, y + 52, cw, 26), "движение", "", a.motion, Act::SAnim(g, MOTION));
            y += 92;
        } else {
            opt_btn(ui, R::new(cx, y + 28, cw, 26), "длительность", &crate::tf!("{} мс", "{} ms", "{} ms", ms), Act::SAnim(g, SPEED));
            ui.toggle(R::new(cx + cw + 12, y + 28, cw, 26), "движение", "", a.motion, Act::SAnim(g, MOTION));
            y += 78;
        }
    }
}

impl App {
    /// щелчок вкладки анимаций; true — он был её
    pub fn anim_click(&mut self, act: &Act) -> bool {
        let &Act::SAnim(g, what) = act else { return false };
        let Some(&(id, ..)) = ANIM_GROUPS.get(g as usize) else { return true };
        if what != DEMO {
            let a = self.st.set.anims.entry(id.to_string()).or_default();
            let next = |cur: &str| -> String {
                let i = REVEALS.iter().position(|x| *x == cur);
                match i {
                    None => REVEALS[0].to_string(),
                    Some(i) if i + 1 < REVEALS.len() => REVEALS[i + 1].to_string(),
                    _ => String::new(),
                }
            };
            match what {
                OPEN => a.open = next(&a.open),
                CLOSE => a.close = next(&a.close),
                SPEED => {
                    let i = ANIM_SPEEDS.iter().position(|x| (x - a.speed).abs() < 0.01).map_or(2, |i| (i + 1) % ANIM_SPEEDS.len());
                    a.speed = ANIM_SPEEDS[i];
                }
                MOTION => a.motion = !a.motion,
                _ => {}
            }
            if *a == Anim::default() {
                self.st.set.anims.remove(id);
            }
            self.settings_changed();
        }
        self.st.anim_demo = Some((g, Instant::now()));
        self.dirty(&crate::app::SKind::Modal);
        true
    }
}
