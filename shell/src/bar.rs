// Бар: тёмная матовая панель у любого края экрана (bar_pos: верх, низ, слева, справа), тонкая линия
// со стороны стола. Модули и их порядок — в настройках (bar_left / bar_center / bar_right); у бокового
// бара это верх, середина и низ столбца, а каждый модуль рисуется в узком виде (vmodule).

use crate::app::{App, SKind, State, BAR_H};
use crate::clock::{local_now, RU_DAY};
use crate::config::Settings;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::icons;
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Tone, Ui};

// ── плавные анимации панели: рабочие столы и панель задач ────────────────────
#[derive(Clone, Default)]
struct WsAnimState {
    active_id: Option<u64>,
    from_pos: f32,
    to_pos: f32,
    started: Option<std::time::Instant>,
    last_pos: std::collections::HashMap<u64, f32>,
}

#[derive(Clone)]
struct TaskItemAnim {
    from_pos: f32,
    to_pos: f32,
    from_len: f32,
    to_len: f32,
    move_at: Option<std::time::Instant>,
    born: std::time::Instant,
    delay_ms: f32,
}

#[derive(Clone, Default)]
struct TaskBarAnimState {
    active_ws: Option<u64>,
    focused_id: Option<u64>,
    focus_from: (f32, f32),
    focus_to: (f32, f32),
    focus_at: Option<std::time::Instant>,
    items: std::collections::HashMap<u64, TaskItemAnim>,
}

thread_local! {
    static WS_BAR_ANIM: std::cell::RefCell<std::collections::HashMap<String, WsAnimState>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static TASK_BAR_ANIM: std::cell::RefCell<std::collections::HashMap<String, TaskBarAnimState>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static ISLAND_MERGE_TARGET: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static ISLAND_MERGE_MAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ISLAND_WANT_W: std::cell::RefCell<std::collections::HashMap<u32, i32>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static ISLAND_EMPTY: std::cell::RefCell<std::collections::HashSet<u32>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    static MAIN_MOD_X: std::cell::RefCell<std::collections::HashMap<String, (i32, i32)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static ISLAND_ANIMS: std::cell::RefCell<std::collections::HashMap<u32, IslandAnim>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static ISLAND_WANT_POS: std::cell::RefCell<std::collections::HashMap<u32, (i32, i32)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static MAIN_BAR_PULSE: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
    static MAIN_BAR_ORIGIN: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    static MAIN_BAR_SEGMENTS: std::cell::RefCell<Option<Vec<R>>> = const { std::cell::RefCell::new(None) };
}

pub fn set_main_bar_origin(origin: (i32, i32)) {
    MAIN_BAR_ORIGIN.with(|c| c.set(origin));
}

pub fn main_bar_input_rects(s: &Settings) -> Option<Vec<R>> {
    if !islands_enabled(s) {
        return None;
    }
    if !main_has_modules(s) {
        return Some(vec![]);
    }
    MAIN_BAR_SEGMENTS.with(|c| c.borrow().clone())
}

fn merge_intervals(mut ivs: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    ivs.retain(|&(a, b)| b > a);
    if ivs.is_empty() {
        return ivs;
    }
    ivs.sort_by_key(|x| x.0);
    let mut out = vec![ivs[0]];
    for (a, b) in ivs.into_iter().skip(1) {
        let last = out.last_mut().unwrap();
        if a <= last.1 {
            last.1 = last.1.max(b);
        } else {
            out.push((a, b));
        }
    }
    out
}

fn complement_intervals(total_w: i32, cutouts: &[(i32, i32)], min_w: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut cur = 0;
    for &(a, b) in cutouts {
        if a - cur >= min_w {
            out.push((cur, a));
        }
        cur = cur.max(b);
    }
    if total_w - cur >= min_w {
        out.push((cur, total_w));
    }
    out
}

fn skip_cutouts(x: i32, mw: i32, dir: i32, cutouts: &[(i32, i32)], pad: i32) -> (i32, bool) {
    if cutouts.is_empty() {
        return (x, false);
    }
    let mut cur = x;
    let mut jumped = false;
    for _ in 0..=cutouts.len() {
        let mx = if dir > 0 { cur } else { cur - mw };
        let mut hit = false;
        if dir > 0 {
            for &(c0, c1) in cutouts {
                if mx < c1 + pad && mx + mw > c0 - pad {
                    cur = c1 + pad;
                    jumped = true;
                    hit = true;
                    break;
                }
            }
        } else {
            for &(c0, c1) in cutouts.iter().rev() {
                if mx < c1 + pad && mx + mw > c0 - pad {
                    cur = c0 - pad;
                    jumped = true;
                    hit = true;
                    break;
                }
            }
        }
        if !hit {
            break;
        }
    }
    (cur, jumped)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IslandAnimKind {
    Slide,
    Split,
    Merge,
}

#[derive(Clone)]
struct IslandAnim {
    from: (i32, i32),
    to: (i32, i32),
    started: std::time::Instant,
    dur_ms: f32,
    kind: IslandAnimKind,
    /// Newly joined module IDs + inward slide direction (+1 from right, -1 from left)
    joined_mods: Vec<String>,
    join_dir: i32,
}

#[inline]
fn island_ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

pub fn take_island_pos(iid: u32) -> Option<(i32, i32)> {
    ISLAND_WANT_POS.with(|m| m.borrow_mut().remove(&iid))
}

fn has_island_pos_anim(iid: u32) -> bool {
    ISLAND_ANIMS.with(|m| {
        m.borrow()
            .get(&iid)
            .is_some_and(|a| a.from != a.to)
    })
}

fn island_spawn_pos(iid: u32, fallback: (i32, i32)) -> (i32, i32) {
    ISLAND_ANIMS.with(|m| {
        m.borrow()
            .get(&iid)
            .map(|a| a.from)
            .unwrap_or(fallback)
    })
}

fn island_current_pos(iid: u32, fallback: (i32, i32), anim_speed: f32) -> (i32, i32) {
    ISLAND_ANIMS.with(|m| {
        let Some(a) = m.borrow().get(&iid).cloned() else {
            return fallback;
        };
        let dur = (a.dur_ms * anim_speed.clamp(0.4, 2.0)).clamp(70.0, 420.0);
        let t = (a.started.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
        let k = island_ease(t);
        let cx = (a.from.0 as f32 + (a.to.0 - a.from.0) as f32 * k).round() as i32;
        let cy = (a.from.1 as f32 + (a.to.1 - a.from.1) as f32 * k).round() as i32;
        (cx, cy)
    })
}

fn clear_island_anim(iid: u32) {
    ISLAND_ANIMS.with(|m| {
        m.borrow_mut().remove(&iid);
    });
    ISLAND_WANT_POS.with(|m| {
        m.borrow_mut().remove(&iid);
    });
}

fn set_island_anim(
    iid: u32,
    from: (i32, i32),
    to: (i32, i32),
    kind: IslandAnimKind,
    joined_mods: Vec<String>,
    join_dir: i32,
) {
    let dur_ms = match kind {
        IslandAnimKind::Split => 210.0,
        IslandAnimKind::Merge => 235.0,
        IslandAnimKind::Slide => 195.0,
    };
    ISLAND_ANIMS.with(|m| {
        m.borrow_mut().insert(
            iid,
            IslandAnim {
                from,
                to,
                started: std::time::Instant::now(),
                dur_ms,
                kind,
                joined_mods,
                join_dir,
            },
        );
    });
}

fn trigger_main_bar_pulse() {
    MAIN_BAR_PULSE.with(|c| c.set(Some(std::time::Instant::now())));
}

/// Separate / groupable bar islands are active ONLY when Floating Bar (`bar_float`) is enabled on a horizontal bar.
pub fn islands_enabled(s: &Settings) -> bool {
    s.bar_float && !vert(s)
}

/// True if at least one non-separator module still lives on the Main Bar.
pub fn main_has_modules(s: &Settings) -> bool {
    [&s.bar_left, &s.bar_center, &s.bar_right]
        .iter()
        .flat_map(|l| l.iter())
        .any(|m| m != "sep" && !s.module_detached(m))
}

pub fn is_island_empty(iid: u32) -> bool {
    ISLAND_EMPTY.with(|s| s.borrow().contains(&iid))
}

pub fn take_island_resize(iid: u32) -> Option<i32> {
    ISLAND_WANT_W.with(|m| m.borrow_mut().remove(&iid))
}

fn set_island_merge_preview(target: Option<u32>, main: bool) {
    ISLAND_MERGE_TARGET.with(|c| c.set(target));
    ISLAND_MERGE_MAIN.with(|c| c.set(main));
}

#[inline]
fn bar_ease(st: &State, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if st.set.jelly_anim() {
        crate::render::jelly_spring(t)
    } else if st.set.smooth_anim() {
        1.0 - (1.0 - t).powi(5)
    } else {
        1.0 - (1.0 - t).powi(3)
    }
}

#[inline]
fn bar_anim_dur(st: &State, base_ms: f32) -> f32 {
    let mult = if st.set.jelly_anim() {
        1.35
    } else if st.set.smooth_anim() {
        1.0
    } else {
        0.72
    };
    (base_ms * mult * st.set.anim_speed.max(0.1)).max(40.0)
}

const H: i32 = BAR_H;

/// тень плашки бара (плавает или уже экрана), px
pub const SHADE: i32 = 3;

/// где бар на мониторе длиной ow вдоль своего края (ширина у верхнего и нижнего, высота у бокового):
/// (отступ от своего края, отступ по бокам, толщина поверхности).
/// Якорь — свой край (bar_pos) и оба соседних, длина — отступами по бокам: так бар остаётся первым у niri и не
/// сужается чужими исключёнными зонами. Полоса во всю ширину — вплотную к краю, как раньше;
/// плашка (плавает или уже экрана) — с тенью, поверхность выше на её размер
pub fn geo(s: &Settings, ow: i32) -> (i32, i32, i32) {
    let m = if s.bar_float { s.num("bar_margin") } else { 0 };
    let pc = s.num("bar_width_pc");
    if strip(s) {
        return (0, 0, H);
    }
    let side = if pc >= 100 {
        m
    } else {
        // ширина плашки — доля монитора, не уже 240 px и не шире места между отступами
        // (на узком мониторе с большим отступом нижняя граница уступает верхней)
        let hi = (ow - 2 * m).max(1);
        let w = (ow * pc / 100).clamp(240.min(hi), hi);
        ((ow - w - SHADE) / 2).max(m)
    };
    (m, side, H + SHADE)
}

#[cfg(test)]
mod tests {
    #[test]
    fn shapes() {
        let mut s = crate::config::Settings::default();
        assert_eq!(super::geo(&s, 1920), (0, 0, super::H));
        s.bar_float = true;
        assert_eq!(super::geo(&s, 1920), (6, 6, super::H + super::SHADE));
        s.bar_width_pc = 60;
        let (top, side, _) = super::geo(&s, 1920);
        // 60 % монитора; поля по бокам одинаковые, поэтому ±1 px
        assert_eq!(top, 6);
        assert!((1920 - 2 * side - super::SHADE - 1152).abs() <= 1);
        // узкий монитор и большой отступ — без паники, плашка в пределах экрана
        s.bar_margin = 32;
        s.bar_width_pc = 30;
        for ow in [0, 1, 100, 250, 300] {
            assert!(super::geo(&s, ow).1 >= 0);
        }
        for ow in [640, 1280, 3840] {
            let (_, side, _) = super::geo(&s, ow);
            assert!(side >= 32 && 2 * side + 240 <= ow, "{ow}");
        }
    }

    #[test]
    fn rate_fits_three_signs() {
        use super::rate3;
        assert_eq!(rate3(0.0), "0K");
        assert_eq!(rate3(9.0 * 1024.0), "9K");
        assert_eq!(rate3(596.0 * 1024.0), ".6M");
        assert_eq!(rate3(12.0 * 1048576.0), "12M");
        assert_eq!(rate3(1.5 * 1073741824.0), "2G");
        for b in [0.0, 1e3, 1e5, 101_900.0, 1e6, 1e7, 1.04e8, 1e8, 1e9, 1e10, 1e11] {
            assert!(rate3(b).chars().count() <= 3, "{b} → {}", rate3(b));
        }
    }
}

/// бар у нижнего края экрана
pub fn low(s: &Settings) -> bool {
    s.bar_pos == "bottom"
}

/// бар у левого или правого края: столбец модулей
pub fn vert(s: &Settings) -> bool {
    matches!(s.bar_pos.as_str(), "left" | "right")
}

/// края экрана для бара по кругу в настройках: значение, подпись
pub const EDGES: &[(&str, &str)] = &[("top", "сверху"), ("bottom", "снизу"), ("left", "слева"), ("right", "справа")];

/// бар — полоса во всю ширину вплотную к краю (не плашка)
pub fn strip(s: &Settings) -> bool {
    !s.bar_float && s.num("bar_width_pc") >= 100
}

pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) {
    if vert(&st.set) {
        MAIN_BAR_SEGMENTS.with(|c| *c.borrow_mut() = None);
        return draw_v(ui, st, out, h);
    }
    let t = ui.t;
    let set = &st.set;
    MAIN_MOD_X.with(|m| m.borrow_mut().clear());
    if islands_enabled(set) && !main_has_modules(set) {
        MAIN_BAR_SEGMENTS.with(|c| *c.borrow_mut() = Some(vec![]));
        return;
    }

    let merge_main = st.editing && ISLAND_MERGE_MAIN.with(|c| c.get());
    let pulse_glow = if set.animations && !set.lite {
        MAIN_BAR_PULSE.with(|c| {
            if let Some(t0) = c.get() {
                let dur = (220.0 * set.anim_speed.clamp(0.4, 2.0)).clamp(90.0, 400.0);
                let p = (t0.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                if p >= 1.0 {
                    c.set(None);
                    0.0
                } else {
                    ui.anim = true;
                    1.0 - island_ease(p)
                }
            } else {
                0.0
            }
        })
    } else {
        MAIN_BAR_PULSE.with(|c| c.set(None));
        0.0
    };
    let bar_border = if merge_main {
        t.ember
    } else if pulse_glow > 0.01 {
        t.border.lerp(t.ember, pulse_glow * 0.85)
    } else {
        t.border
    };

    let pw = if strip(set) { w } else { (w - SHADE).max(1) };

    // Collect top-row floating island cutouts in bar-local X coordinates so the Main Bar parts cleanly around them.
    let cutouts: Vec<(i32, i32)> = if islands_enabled(set) && !set.bar_islands.is_empty() {
        let (bx0, by0) = MAIN_BAR_ORIGIN.with(|c| c.get());
        let cut_gap = set.num("bar_island_gap");
        let mut raw: Vec<(i32, i32)> = Vec::new();
        for b in &set.bar_islands {
            if b.modules.is_empty() {
                continue;
            }
            let (ix, iy) = if set.animations && !set.lite {
                island_current_pos(b.id, (b.x, b.y), set.anim_speed)
            } else {
                (b.x, b.y)
            };
            if (iy - by0).abs() > H - 4 {
                continue;
            }
            let (_, iw_surf) = island_layout(ui, st, out, &b.modules, b.pad);
            if iw_surf <= 0 {
                continue;
            }
            let iw = (iw_surf - SHADE).max(20);
            let lx = ix - bx0;
            let c0 = (lx - cut_gap).clamp(0, pw);
            let c1 = (lx + iw + cut_gap).clamp(0, pw);
            if c1 > c0 {
                raw.push((c0, c1));
            }
        }
        merge_intervals(raw)
    } else {
        vec![]
    };

    let segs = if cutouts.is_empty() {
        vec![(0, pw)]
    } else {
        complement_intervals(pw, &cutouts, 22)
    };
    let seg_l = segs.first().map(|s| s.0).unwrap_or(0);
    let seg_r = segs.last().map(|s| s.1).unwrap_or(pw);
    let cut_total: i32 = cutouts.iter().map(|&(a, b)| b - a).sum();

    let mid = set.num("bar_mid");
    let (pad_l, pad_r) = (set.num("bar_pad_l"), set.num("bar_pad_r"));
    let start_l = seg_l + pad_l;
    let start_r = (seg_r - pad_r).max(start_l);

    let has = |l: &[String]| l.iter().any(|m| m == "tasks" && !set.module_detached(m));
    let at = if has(&set.bar_left) { 0 } else if has(&set.bar_center) { 1 } else if has(&set.bar_right) { 2 } else { 3 };
    let nat = tasks_width(st, out, i32::MAX);
    let tw = |g: usize, full: i32| if g == at { full } else { 0 };
    let mut grow = |full: i32| {
        let lw = row(ui, st, out, &mut set.bar_left.iter(), 0, 1, false, tw(0, full), &[], None);
        let cw = row(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, tw(1, full), &[], None);
        let rw = row(ui, st, out, &mut set.bar_right.iter(), 0, 1, false, tw(2, full), &[], None);
        let mids = mid * ((lw > 0 && (cw > 0 || rw > 0)) as i32 + (cw > 0 && rw > 0) as i32);
        lw + cw + rw + mids
    };
    let avail_w = (pw - pad_l - pad_r - cut_total).max(60);
    let over = if at < 3 && nat > 0 { grow(nat) - avail_w } else { 0 };
    let tw_now = if over > 0 { tasks_width(st, out, (nat - over).max(0)) } else { nat };

    // Dry-run layout to find exact module X spans so we only draw background pills for segments that have modules.
    let mut mod_spans: Vec<(i32, i32)> = Vec::new();
    let left_end_m = row(ui, st, out, &mut set.bar_left.iter(), start_l, 1, false, tw(0, tw_now), &cutouts, Some(&mut mod_spans));
    let right_start_m = row(ui, st, out, &mut set.bar_right.iter().rev(), start_r, -1, false, tw(2, tw_now), &cutouts, Some(&mut mod_spans));
    let x0 = if left_end_m > start_l { left_end_m + mid } else { left_end_m };
    let x1 = if right_start_m < start_r { right_start_m - mid } else { right_start_m };
    let ctw = tw(1, tw_now);
    let gw = row(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, ctw, &[], None);
    let mut cx = if set.bar_center_align == "after-left" {
        x0
    } else {
        (pw / 2 - gw / 2).clamp(x0, (x1 - gw).max(x0))
    };
    if gw > 0 && !cutouts.is_empty() {
        let (nx, _) = skip_cutouts(cx, gw, 1, &cutouts, 6);
        if nx + gw <= x1 {
            cx = nx;
        }
    }
    let _ = row(ui, st, out, &mut set.bar_center.iter(), cx, 1, false, ctw, &cutouts, Some(&mut mod_spans));

    if cutouts.is_empty() {
        MAIN_BAR_SEGMENTS.with(|c| *c.borrow_mut() = None);
        ui.zone(R::new(0, 0, w, H), Act::BarBg, Cur::Default);
        if strip(set) {
            ui.cv.blur_rect(R::new(0, 0, w, H), 0);
            ui.cv.fill(R::new(0, 0, w, H), t.glass_panel());
            ui.cv.fill(R::new(0, if low(set) { 0 } else { H - 1 }, w, if merge_main { 2 } else { 1 }), bar_border);
        } else {
            ui.cv.pxbox(R::new(0, 0, pw, H), &BoxStyle::new(t.glass_panel(), bar_border).shadow(SHADE));
            if pulse_glow > 0.02 {
                ui.cv.fill(R::new(1, 1, (pw - 2).max(0), (H - 2).max(0)), t.ember.alpha(0.09 * pulse_glow));
            }
        }
    } else {
        let mut active_rects: Vec<R> = Vec::new();
        for &(s0, s1) in &segs {
            let has_mod = mod_spans.iter().any(|&(a, b)| b > s0 && a < s1);
            if !has_mod {
                continue;
            }
            let sw = (s1 - s0).max(16);
            let sr = R::new(s0, 0, sw, H);
            ui.zone(sr, Act::BarBg, Cur::Default);
            ui.cv.pxbox(sr, &BoxStyle::new(t.glass_panel(), bar_border).shadow(SHADE));
            if pulse_glow > 0.02 {
                ui.cv.fill(R::new(sr.x + 1, 1, (sr.w - 2).max(0), (H - 2).max(0)), t.ember.alpha(0.09 * pulse_glow));
            }
            active_rects.push(R::new(s0, 0, sw + SHADE, H + SHADE));
        }
        MAIN_BAR_SEGMENTS.with(|c| *c.borrow_mut() = Some(active_rects));
    }

    let _ = row(ui, st, out, &mut set.bar_left.iter(), start_l, 1, true, tw(0, tw_now), &cutouts, None);
    let _ = row(ui, st, out, &mut set.bar_right.iter().rev(), start_r, -1, true, tw(2, tw_now), &cutouts, None);

    ui.cv.push_clip(R::new(x0, 0, (x1 - x0).max(0), H));
    row(ui, st, out, &mut set.bar_center.iter(), cx, 1, true, ctw, &cutouts, None);
    ui.cv.pop_clip();
}

/// ряд модулей от x0 в сторону dir (1 — вправо, -1 — влево). Разделитель — только между двумя
/// видимыми модулями: без пар и висячих по краям. Возвращает внешний край последнего модуля (x0,
/// если модулей нет); draw = false — только меряет; tw — ширина окон стола в этом ряду (0 — их нет)
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    st: &State,
    out: &str,
    list: &mut dyn Iterator<Item = &String>,
    x0: i32,
    dir: i32,
    draw: bool,
    tw: i32,
    cutouts: &[(i32, i32)],
    mut spans: Option<&mut Vec<(i32, i32)>>,
) -> i32 {
    let (gap, sw) = (st.set.num("bar_gap"), st.set.num("bar_sep_w"));
    let mut x = x0;
    let (mut pending, mut any) = (false, false);
    for m in list {
        if m == "sep" {
            pending = any;
            continue;
        }
        if st.set.module_detached(m) {
            continue;
        }
        let mw = if m == "tasks" { tw } else { module(ui, st, out, m, 0, true) };
        if mw == 0 {
            continue;
        }
        if any {
            x += dir * gap;
        }
        let mut draw_sep_at: Option<i32> = None;
        if pending {
            draw_sep_at = Some(if dir > 0 { x } else { x - sw });
            x += dir * (sw + gap);
            pending = false;
        }
        let (nx, jumped) = skip_cutouts(x, mw, dir, cutouts, 6);
        if jumped {
            x = nx;
            draw_sep_at = None;
        }
        if draw {
            if let Some(sx) = draw_sep_at {
                sep(ui, st, sx, sw);
            }
        }
        let mx = if dir > 0 { x } else { x - mw };
        if let Some(ref mut sp) = spans {
            sp.push((mx, mx + mw));
        }
        if draw {
            if m == "tasks" {
                tasks(ui, st, out, R::new(mx, 0, mw, H - 1));
            } else {
                module(ui, st, out, m, mx, false);
            }
            MAIN_MOD_X.with(|map| {
                map.borrow_mut().insert(m.clone(), (mx, mw));
            });
            if st.editing && islands_enabled(&st.set) {
                let mr = R::new(mx, 1, mw, (H - 3).max(8));
                let hov = ui.hover(mr);
                ui.cv.rounded_outline(mr, 3, 1, if hov { ui.t.ember } else { ui.t.red.alpha(0.55) });
                ui.zone(mr, Act::BarEditMod(m.clone()), Cur::Pointer);
            }
        }
        x += dir * mw;
        any = true;
    }
    x
}
/// разделитель шириной w от x: точки, черта, клетки или просто место
fn sep(ui: &mut Ui, st: &State, x: i32, w: i32) {
    let t = ui.t;
    let c = match st.set.bar_sep_color.as_str() {
        "accent" => t.red,
        "dim" => t.text_faint,
        _ => t.border,
    };
    let cx = x + w / 2 - 1;
    match st.set.bar_sep.as_str() {
        "line" => ui.cv.fill(R::new(cx, 7, 1, H - 14), c),
        "blocks" => {
            for i in 0..3 {
                ui.cv.fill(R::new(cx, H / 2 - 7 + i * 5, 3, 3), c);
            }
        }
        "gap" => {}
        _ => ui.cv.sep(cx, H / 2, c),
    }
}

/// значок программы трея 16×16 с левым верхним углом в x, y (бар и всплывашка `tray`)
/// значок программы трея; `pixel` (trayPixel, #19) — клетками в тонах палитры, как в доке и
/// лаунчере со «значками пиксельными»
pub fn tray_icon(ui: &mut Ui, it: &crate::dbus::TrayItem, x: i32, y: i32, pixel: bool) {
    let t = ui.t;
    // свой файл программы, потом имя в теме значков, потом её картинка (IconPixmap)
    let name = &it.icon;
    // пиксельному — исходник крупнее: сетка усредняется по площади
    let src = if pixel { 64 } else { 16 };
    let img = it.file.as_ref().and_then(|f| ui.ic.file(std::path::Path::new(f), src)).or_else(|| if name.is_empty() { None } else { ui.ic.get(name, src) }).or_else(|| it.pixmap.clone());
    match img {
        Some(img) if pixel => {
            let p = ui.ic.pixeled(&img, 16);
            ui.cv.image(&p, x, y, 1.0);
        }
        Some(img) => ui.cv.image(&img, x, y, 1.0),
        None => ui.cv.icon("dots", x + 1, y + 1, 2, t.text_dim),
    }
}

/// модуль бара: рисует (или только меряет) с левого края x, возвращает ширину
fn module(ui: &mut Ui, st: &State, out: &str, m: &str, x: i32, measure: bool) -> i32 {
    let t = ui.t;
    let cy = (H - 1) / 2;
    match m {
        "launcher" => {
            if !measure {
                let r = R::new(x, 0, 26, H - 1);
                let hov = ui.hover(r) || st.modal == Some(crate::app::Modal::Launcher);
                crate::brand::draw_bar_logo(ui, R::new(x + 3, cy - 10, 20, 20), hov, st.set.animations && !st.set.lite);
                ui.zone(r, Act::Launcher, Cur::Pointer);
            }
            26
        }
        "workspaces" => {
            let list = st.niri.bar_ws(out);
            let w = list.len() as i32 * 26 - 4;
            if measure {
                return w.max(0);
            }
            let anim_on = st.set.anim() && st.set.bar_ws_anim;
            if !anim_on {
                let mut wx = x;
                for ws in list {
                    let r = R::new(wx, cy - 11, 22, 22);
                    let busy = st.niri.has_windows(ws.id);
                    let hov = ui.hover(r);
                    let fill = if ws.active { t.red } else if hov { t.surface_hi } else if busy { t.surface } else { CLEAR };
                    let outline = if ws.urgent || ws.active { t.ember } else if busy { t.border } else { t.border.fade(0.5) };
                    // срочный стол мигает
                    let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                    if !blink {
                        ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(ws.active || busy).shadow(if ws.active { 2 } else { 0 }));
                        let label = ws.name.as_ref().and_then(|n| n.chars().next()).map(|c| c.to_string()).unwrap_or_else(|| ws.idx.to_string());
                        let c = if ws.active { t.on_accent } else if busy { t.text } else { t.text_faint };
                        ui.text_center(PX, r, &label, c);
                    }
                    if ws.urgent && !ws.active {
                        ui.anim = true;
                    }
                    ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
                    wx += 26;
                }
                return w;
            }

            let dur = bar_anim_dur(st, 210.0);
            let active_slot = list.iter().enumerate().find(|(_, ws)| ws.active).map(|(i, ws)| (ws.id, (x + i as i32 * 26) as f32));
            let pill_rect: Option<R> = WS_BAR_ANIM.with(|cell| {
                let mut map = cell.borrow_mut();
                let state = map.entry(format!("h:{out}")).or_default();
                let mut cur_pos = active_slot.map(|(_, p)| p);
                if let Some((aid, target_x)) = active_slot {
                    if state.active_id != Some(aid) {
                        if let Some(prev_id) = state.active_id {
                            let prev_x = if let Some(at) = state.started {
                                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                                let k = bar_ease(st, raw);
                                state.from_pos + (state.to_pos - state.from_pos) * k
                            } else {
                                state.last_pos.get(&prev_id).copied().unwrap_or(state.to_pos)
                            };
                            state.from_pos = prev_x;
                            state.to_pos = target_x;
                            state.started = Some(std::time::Instant::now());
                        } else {
                            state.from_pos = target_x;
                            state.to_pos = target_x;
                            state.started = None;
                        }
                        state.active_id = Some(aid);
                    } else if (state.to_pos - target_x).abs() > 0.5 {
                        state.from_pos = target_x;
                        state.to_pos = target_x;
                        state.started = None;
                    }
                }
                state.last_pos.clear();
                for (i, ws) in list.iter().enumerate() {
                    state.last_pos.insert(ws.id, (x + i as i32 * 26) as f32);
                }
                if let Some(at) = state.started {
                    let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                    let k = bar_ease(st, raw);
                    let px = state.from_pos + (state.to_pos - state.from_pos) * k;
                    let dist = (state.to_pos - state.from_pos).abs();
                    let stretch_mul = if st.set.jelly_anim() { 0.34 } else { 0.24 };
                    let stretch = ((raw * std::f32::consts::PI).sin() * dist * stretch_mul).min(18.0);
                    let pw = (22.0 + stretch).round() as i32;
                    let left = (px - stretch * 0.5).round() as i32;
                    let clamped_x = left.clamp(x - 2, (x + w - pw + 2).max(x - 2));
                    if raw < 1.0 {
                        ui.anim = true;
                    } else {
                        state.started = None;
                        state.from_pos = state.to_pos;
                    }
                    Some(R::new(clamped_x, cy - 11, pw, 22))
                } else {
                    cur_pos.take().map(|px| R::new(px.round() as i32, cy - 11, 22, 22))
                }
            });

            // Pass 1: inactive/busy/hover slot frames + click zones
            for (i, ws) in list.iter().enumerate() {
                let r = R::new(x + i as i32 * 26, cy - 11, 22, 22);
                let busy = st.niri.has_windows(ws.id);
                let hov = ui.hover(r);
                let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                if !blink {
                    let fill = if hov { t.surface_hi } else if busy { t.surface } else { CLEAR };
                    let outline = if ws.urgent { t.ember } else if busy { t.border } else { t.border.fade(0.5) };
                    ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(busy));
                }
                if ws.urgent && !ws.active {
                    ui.anim = true;
                }
                ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
            }
            // Pass 2: sliding/stretching active workspace pill
            if let Some(pr) = pill_rect {
                ui.cv.pxbox(pr, &BoxStyle::new(t.red, t.ember).bevel(true).shadow(2));
            }
            // Pass 3: labels on top with smooth accent contrast blend as pill passes over
            for (i, ws) in list.iter().enumerate() {
                let r = R::new(x + i as i32 * 26, cy - 11, 22, 22);
                let busy = st.niri.has_windows(ws.id);
                let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                if !blink {
                    let label = ws.name.as_ref().and_then(|n| n.chars().next()).map(|c| c.to_string()).unwrap_or_else(|| ws.idx.to_string());
                    let base_c = if busy { t.text } else { t.text_faint };
                    let overlap = pill_rect.map(|pr| {
                        let ov = (r.right().min(pr.right()) - r.x.max(pr.x)).max(0);
                        (ov as f32 / r.w.max(1) as f32).clamp(0.0, 1.0)
                    }).unwrap_or(if ws.active { 1.0 } else { 0.0 });
                    let c = base_c.lerp(t.on_accent, overlap);
                    ui.text_center(PX, r, &label, c);
                }
            }
            w
        }
        "mode" => {
            let label = if st.niri.stacking { "стол" } else { "лента" };
            let w = ui.w(PX, label) + 14 + 7 + 14;
            if !measure {
                let r = R::new(x, cy - 11, w, 22);
                ui.button(r, label, if st.niri.stacking { "float" } else { "tile" }, Tone::Plain, st.niri.stacking, true, Act::Mode);
            }
            w
        }
        // трей стрелкой: одна кнопка, значки — во всплывашке (popups.rs `tray`); точка — кто-то зовёт
        "tray" if st.set.tray_mode == "arrow" => {
            if crate::popups::tray_items(st).next().is_none() {
                return 0;
            }
            if !measure {
                let r = R::new(x, cy - 11, 22, 22);
                let open = st.popup_is("tray");
                let hov = ui.hover(r);
                if hov || open {
                    ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, if open { t.red } else { t.border }));
                }
                ui.cv.icon(if open { "up" } else { "down" }, x + 4, cy - 7, 2, if hov || open { t.text_hi } else { t.text_dim });
                if crate::popups::tray_items(st).any(|i| i.status == "NeedsAttention") {
                    ui.cv.fill(R::new(x + 17, cy - 9, 4, 4), t.ember);
                }
                ui.zone(r, Act::Popup("tray"), Cur::Pointer);
            }
            22
        }
        "tray" => {
            let w = crate::popups::tray_items(st).count() as i32 * 24 - 2;
            if measure || w <= 0 {
                return w.max(0);
            }
            let mut ix = x;
            for it in crate::popups::tray_items(st) {
                let r = R::new(ix, cy - 11, 22, 22);
                if ui.hover(r) {
                    ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, t.red));
                }
                tray_icon(ui, it, ix + 3, cy - 8, st.set.tray_pixel);
                ui.zone(r, Act::Tray(it.service.clone()), Cur::Pointer);
                ix += 24;
            }
            w
        }
        "net" => {
            // значок wi-fi или кабеля: точка рядом с треем читалась как ещё один его значок (#8)
            let off = !st.sys.online;
            // по маршруту по умолчанию (sys.rs), а не по списку nmcli: тот есть, только пока открыта всплывашка
            let wifi = st.sys.wifi;
            let w = if off { 14 + 6 + ui.w(PX, "нет сети") } else { 14 };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if off { t.ember } else if hov { t.text_hi } else { t.text };
                ui.cv.icon(if wifi { "wifi" } else { "lan" }, x, cy - 7, 2, c);
                if off {
                    ui.text_in(PX, R::new(x + 20, 0, w, H - 1), "нет сети", t.ember);
                }
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            w
        }
        "netspeed" => {
            let s = format!("↓{} ↑{}", crate::sys::rate(st.sys.rx), crate::sys::rate(st.sys.tx));
            let w = ui.w(PX, "↓8888K ↑8888K");
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                ui.text_in(PX, r, &s, if ui.hover(r) { t.text } else { t.text_dim });
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            w
        }
        "privacy" => crate::privacy::bar(ui, st, x, H, measure),
        "sidebar" => crate::sidebar::bar(ui, st, x, H, measure),
        "gpuproc" => crate::gpuproc::bar(ui, st, x, H, measure),
        "bt" => {
            if !st.bt.present {
                return 0;
            }
            let n = st.bt.devices.iter().filter(|d| d.connected).count();
            let label = if n > 0 { n.to_string() } else { String::new() };
            let w = 14 + if n > 0 { 4 + ui.w(PX, &label) } else { 0 };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if !st.bt.powered { t.text_faint } else if hov { t.text_hi } else if n > 0 { t.red } else { t.text_dim };
                ui.cv.icon("bt", x, cy - 7, 2, c);
                if n > 0 {
                    ui.text_in(PX, R::new(x + 18, 0, 40, H - 1), &label, t.text);
                }
                ui.zone(r, Act::Popup("bt"), Cur::Pointer);
            }
            w
        }
        "profile" => {
            if !measure {
                let r = R::new(x - 2, 0, 18, H - 1);
                let hov = ui.hover(r);
                let c = if hov { t.text_hi } else if !st.prof.present { t.text_faint } else if st.prof.active == "performance" { t.red } else if st.prof.active == "power-saver" { t.ok } else { t.text_dim };
                ui.cv.icon(st.prof.icon(), x, cy - 7, 2, c);
                ui.zone(r, Act::Popup("profile"), Cur::Pointer);
            }
            14
        }
        "bat" => {
            // батарея ноутбука: нет батареи — модуля нет. Значок — клетками по 2 px, как все значки бара
            let Some(bat) = st.sys.bat else { return 0 };
            // от сети и не заряжается (полная или держит порог): по желанию модуля нет (#21)
            if st.set.bat_hide_full && bat.plugged && !bat.charging {
                return 0;
            }
            let txt = format!("{}%", bat.pct);
            let bw = if bat.charging { 16 } else { 0 };
            let w = bw + 22 + 6 + ui.w(PX, &txt);
            if measure {
                return w;
            }
            let r = R::new(x - 2, 0, w + 4, H - 1);
            let hov = ui.hover(r);
            let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
            let col = if low { t.ember } else if bat.charging || bat.plugged { t.ok } else { t.red };
            if bat.charging {
                ui.cv.icon("bolt", x, cy - 7, 2, if hov { t.text_hi } else { t.ok });
            }
            let body = if low { t.ember } else if hov { t.text_hi } else { t.text_dim };
            ui.cv.battery(x + bw, cy - 7, 2, bat.pct as f32 / 100.0, body, col, t.surface_hi.lerp(t.border, 0.45));
            ui.text_in(PX, R::new(x + bw + 28, 0, w, H - 1), &txt, if low { t.ember } else if hov { t.text } else { t.text_dim });
            ui.zone(r, Act::Popup("profile"), Cur::Pointer);
            w
        }
        "kb" => {
            let s = st.niri.kb_short();
            let s = if s.is_empty() { "??".to_string() } else { s };
            let w = ui.w(PX, &s) + 12;
            if !measure {
                ui.button(R::new(x, cy - 11, w, 22), &s, "", Tone::Plain, false, true, Act::Kb);
            }
            w
        }
        // температура коротко: столбик-градусник и число, без подписи и шкалы
        "temp" if st.set.temp_style == "compact" => {
            let txt = format!("{}°", st.sys.temp.round());
            let hot = st.sys.temp > 80.0;
            let tw = ui.w(PX, "88°").max(ui.w(PX, &txt));
            let w = 4 + 5 + tw;
            if measure {
                return w;
            }
            let r = R::new(x, 0, w, H - 1);
            let hov = ui.hover(r);
            // 7 клеток по 2 px: целые пиксели, без полутонов
            let cells = ((st.sys.temp / 100.0).clamp(0.0, 1.0) * 7.0).round() as i32;
            ui.cv.fill(R::new(x, cy - 7, 4, 14), t.surface_hi.lerp(t.border, 0.45));
            ui.cv.fill(R::new(x, cy + 7 - cells * 2, 4, cells * 2), if hot { t.ember } else { t.red });
            ui.text_in(PX, R::new(x + 9, 0, tw, H - 1), &txt, if hot { t.ember } else if hov { t.text } else { t.text_dim });
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            w
        }
        "cpu" | "ram" | "temp" | "gpu" | "disk" => {
            // видеокарту нечем спросить (нет amdgpu и nvidia-smi) — модуля нет
            if m == "gpu" && !st.sys.has_gpu {
                return 0;
            }
            let s = &st.sys;
            let (label, v, txt, hot) = match m {
                "cpu" => ("цп", s.cpu, format!("{}%", (s.cpu * 100.0).round()), s.cpu > 0.85),
                "ram" => ("озу", s.mem, format!("{}%", (s.mem * 100.0).round()), s.mem > 0.85),
                // спящую дискретку ноутбука не будим (sys.rs): «сон» вместо цифр
                "gpu" if s.gpu_sleep => ("гп", 0.0, crate::i18n::tr("сон").to_string(), false),
                "gpu" => ("гп", s.gpu_load, format!("{}%", (s.gpu_load * 100.0).round()), s.gpu_load > 0.95 || s.gpu_temp > 85.0),
                "disk" => ("диск", s.disk, format!("{}%", (s.disk * 100.0).round()), s.disk > 0.9),
                _ => ("t°", (s.temp / 100.0).min(1.0), format!("{}°", s.temp.round()), s.temp > 80.0),
            };
            let lw = ui.w(PX, label);
            // у диска истории нет: «график» — шкалой
            let style = if m == "disk" && st.set.cpu_style == "graph" { "gauge" } else { st.set.cpu_style.as_str() };
            let gw = if style == "number" { 0 } else { 48 };
            let w = lw + 6 + gw + if gw > 0 { 6 } else { 0 } + 34;
            if measure {
                return w;
            }
            let r = R::new(x, 0, w, H - 1);
            let hov = ui.hover(r);
            ui.text_in(PX, R::new(x, 0, lw, H - 1), label, if hov { t.text_dim } else { t.text_faint });
            let gx = x + lw + 6;
            let col = if hot { t.ember } else { t.red };
            if style == "graph" {
                let src = match m {
                    "cpu" => "cpu",
                    "ram" => "ram",
                    "gpu" => "gpu_load",
                    _ => "temp",
                };
                let (ser, full) = st.sys.series(src);
                let pts = ser.tail(24);
                for (i, p) in pts.iter().enumerate() {
                    let hh = ((p / full).clamp(0.0, 1.0) * 14.0).round() as i32;
                    ui.cv.fill(R::new(gx + i as i32 * 2, cy + 7 - hh.max(1), 2, hh.max(1)), if i == pts.len() - 1 { t.ember } else { col.fade(0.8) });
                }
                ui.cv.fill(R::new(gx, cy + 8, 48, 1), t.border);
            } else if style == "gauge" {
                ui.cv.gauge(R::new(gx, cy - 5, 48, 10), 6, v, col, t.surface_hi.lerp(t.border, 0.45), 2);
            }
            let tx = gx + gw + if gw > 0 { 6 } else { 0 };
            ui.text_in(PX, R::new(tx, 0, 34, H - 1), &txt, if hot { t.ember } else { t.text_dim });
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            w
        }
        "vol" => {
            let a = &st.audio;
            let s = if a.muted { "—".to_string() } else { format!("{}", (a.volume * 100.0).round()) };
            let w = 14 + 5 + ui.w(PX, "100");
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                let hov = ui.hover(r);
                ui.cv.icon(if a.muted { "mute" } else { "speaker" }, x, cy - 7, 2, if a.muted { t.text_faint } else if hov { t.text_hi } else { t.text });
                ui.text_in(PX, R::new(x + 19, 0, w - 19, H - 1), &s, if a.muted { t.text_faint } else { t.text });
                ui.zone(r, Act::Popup("sound"), Cur::Pointer);
            }
            w
        }
        "media" => {
            let me = &st.media;
            if me.title.is_empty() {
                return 0;
            }
            let w = 200;
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                let hov = ui.hover(r);
                // маленький эквалайзер: 5 столбиков (mediaViz = off — без него, #13)
                let eq = st.set.media_viz != "off";
                if eq {
                    let eq_bars = crate::xini_sound::smooth_bar_viz(ui, &st.viz, me.playing() && !st.viz.is_empty());
                    for (i, &v) in eq_bars.iter().enumerate() {
                        let hh = (2.0 + v * 12.0).round() as i32;
                        ui.cv.fill(R::new(x + i as i32 * 3, cy + 7 - hh, 2, hh), t.red);
                    }
                } else {
                    ui.cv.icon("music", x, cy - 6, 2, if me.playing() { t.red } else { t.text_faint });
                }
                let label = if me.artist.is_empty() { me.title.clone() } else { format!("{} — {}", me.artist, me.title) };
                ui.text_in(PX, R::new(x + 20, 0, w - 20, H - 1), &label, if hov { t.text_hi } else { t.text_dim });
                ui.zone(r, Act::Popup("media"), Cur::Pointer);
            }
            w
        }
        "clock" => {
            let tm = local_now();
            let time = if st.set.clock_seconds { format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec) } else { format!("{:02}:{:02}", tm.hour, tm.min) };
            let date = format!("{} {:02}.{:02}", crate::i18n::tr(RU_DAY[tm.wday as usize]), tm.day, tm.mon);
            let tw = ui.w(PX, &time);
            let dw = if st.set.clock_date { ui.w(PX, &date) + 6 } else { 0 };
            let w = tw + dw;
            if !measure {
                let r = R::new(x - 4, 0, w + 8, H - 1);
                let hov = ui.hover(r) || st.popup_is("cal");
                if hov {
                    ui.cv.fill(R::new(x - 4, H - 3, w + 8, 2), t.red);
                }
                ui.text_in(PX, R::new(x, 0, tw, H - 1), &time, if hov { t.text_hi } else { t.text });
                if st.set.clock_date {
                    ui.text_in(PX, R::new(x + tw + 6, 0, dw, H - 1), &date, t.text_dim);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            w
        }
        "night" => {
            if !measure {
                let r = R::new(x - 2, 0, 18, H - 1);
                let hov = ui.hover(r);
                let c = if hov { t.text_hi } else if st.night.on { t.warn } else { t.text_faint };
                ui.cv.icon("moon", x, cy - 7, 2, c);
                ui.zone(r, Act::NightToggle, Cur::Pointer);
            }
            14
        }
        "weather" => {
            // погода (weather.rs): значок и температура; города нет или ответа ещё нет — «?»
            let wt = crate::weather::ready(st);
            let txt = wt.map(|w| crate::weather::deg(w.temp)).unwrap_or_else(|| "?".into());
            let w = 16 + ui.w(PX, &txt);
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if hov { t.text_hi } else if wt.is_some() { t.text } else { t.text_faint };
                ui.cv.icon(wt.map(|w| crate::weather::icon(w.code, w.day)).unwrap_or("cloud"), x, cy - 7, 2, c);
                ui.cv.text_in(ui.f, PX, R::new(x + 16, 0, w - 14, H - 1), &txt, c);
                ui.zone(r, Act::Popup("weather"), Cur::Pointer);
            }
            w
        }
        m if m.starts_with("x:") => {
            // модуль-скрипт: значок 7×7 и текст его цветом роли
            let Some(p) = st.plugins.shown.get(m) else { return 0 };
            if p.text.is_empty() && p.icon.is_empty() {
                return 0;
            }
            let icon = !p.icon.is_empty() && crate::gfx::icon7(&p.icon).is_some();
            // в баре — первая строка, не длиннее 48 знаков (многострочное — для виджета)
            let text: String = p.text.lines().next().unwrap_or("").chars().take(48).collect();
            let tw = ui.f.width(PX, &text);
            let w = if icon { 16 } else { 0 } + tw;
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = !p.click.is_empty() && ui.hover(r);
                let c = if hov { t.text_hi } else { crate::plugins::color(&t, &p.color) };
                if icon {
                    ui.cv.icon(&p.icon, x, cy - 7, 2, c);
                }
                ui.cv.text_in(ui.f, PX, R::new(x + if icon { 16 } else { 0 }, 0, tw + 2, H - 1), &text, c);
                if !p.click.is_empty() {
                    ui.zone(r, Act::Plug(p.click.clone()), Cur::Pointer);
                }
            }
            w
        }
        "notif" => {
            let n = st.notifs.history.len();
            let w = 14 + if n > 0 { 4 + ui.w(PX, &n.to_string()) } else { 0 };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if st.set.dnd { t.text_faint } else if hov { t.text_hi } else if n > 0 { t.red } else { t.text_dim };
                ui.cv.icon(if st.set.dnd { "bellx" } else { "bell" }, x, cy - 7, 2, c);
                if n > 0 {
                    ui.text_in(PX, R::new(x + 18, 0, 30, H - 1), &n.to_string(), t.text);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            w
        }
        "settings" => {
            if !measure {
                ui.button(R::new(x, cy - 11, 26, 22), "", "gear", Tone::Ghost, st.modal == Some(crate::app::Modal::Settings), true, Act::Settings);
            }
            26
        }
        "power" => {
            if !measure {
                ui.button(R::new(x, cy - 11, 26, 22), "", "power", Tone::Danger, st.modal == Some(crate::app::Modal::Power), true, Act::Power);
            }
            26
        }
        _ => 0,
    }
}

// ── боковой бар ──────────────────────────────────────────────────────────────
// Столбец толщиной H: левая группа сверху, правая снизу, середина по центру. Ширина модулей одна
// (W), высота своя; числа без подписей единиц, где они не влезают, часы — часами над минутами.

/// ширина содержимого столбца (линия со стороны стола — вне её)
const W: i32 = H - 1;

/// x содержимого: у левого бара линия справа, у правого слева
fn vx(st: &State) -> i32 {
    (st.set.bar_pos == "right") as i32
}

/// боковой бар высотой h: фон, три группы модулей сверху вниз
fn draw_v(ui: &mut Ui, st: &State, out: &str, h: i32) {
    let t = ui.t;
    let set = &st.set;
    ui.zone(R::new(0, 0, H, h), Act::BarBg, Cur::Default);
    let h = if strip(set) {
        ui.cv.blur_rect(R::new(0, 0, H, h), 0);
        ui.cv.fill(R::new(0, 0, H, h), t.glass_panel());
        ui.cv.fill(R::new(if set.bar_pos == "right" { 0 } else { H - 1 }, 0, 1, h), t.border);
        h
    } else {
        let ph = h - SHADE;
        ui.cv.pxbox(R::new(0, 0, H, ph), &BoxStyle::new(t.glass_panel(), t.border).shadow(SHADE));
        ph
    };
    let mid = set.num("bar_mid");
    let (pad_t, pad_b) = (set.num("bar_pad_l"), set.num("bar_pad_r"));
    // окна стола сжимаются, как у верхнего бара: сначала все группы без них, остаток — им
    let has = |l: &[String]| l.iter().any(|m| m == "tasks");
    let at = if has(&set.bar_left) { 0 } else if has(&set.bar_center) { 1 } else if has(&set.bar_right) { 2 } else { 3 };
    let th = |g: usize, full: i32| if g == at { full } else { 0 };
    let nat = vtasks_h(st, out, i32::MAX);
    let mut need = |full: i32| {
        let a = col(ui, st, out, &mut set.bar_left.iter(), 0, 1, false, th(0, full));
        let b = col(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, th(1, full));
        let c = col(ui, st, out, &mut set.bar_right.iter(), 0, 1, false, th(2, full));
        a + b + c + mid * ((a > 0 && (b > 0 || c > 0)) as i32 + (b > 0 && c > 0) as i32)
    };
    let over = if at < 3 && nat > 0 { need(nat) - (h - pad_t - pad_b) } else { 0 };
    let th_now = if over > 0 { vtasks_h(st, out, nat - over) } else { nat };
    let top_end = col(ui, st, out, &mut set.bar_left.iter(), pad_t, 1, true, th(0, th_now));
    let bot_start = col(ui, st, out, &mut set.bar_right.iter().rev(), h - pad_b, -1, true, th(2, th_now));
    let y0 = if top_end > pad_t { top_end + mid } else { top_end };
    let y1 = if bot_start < h - pad_b { bot_start - mid } else { bot_start };
    let cth = th(1, th_now);
    let gh = col(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, cth);
    let cy = if set.bar_center_align == "after-left" { y0 } else { (h / 2 - gh / 2).clamp(y0, (y1 - gh).max(y0)) };
    ui.cv.push_clip(R::new(0, y0, H, (y1 - y0).max(0)));
    col(ui, st, out, &mut set.bar_center.iter(), cy, 1, true, cth);
    ui.cv.pop_clip();
}

/// столбец модулей от y0 вниз (dir 1) или вверх (-1); как `row`, только по вертикали
fn col(ui: &mut Ui, st: &State, out: &str, list: &mut dyn Iterator<Item = &String>, y0: i32, dir: i32, draw: bool, th: i32) -> i32 {
    let (gap, sw) = (st.set.num("bar_gap"), st.set.num("bar_sep_w"));
    let mut y = y0;
    let (mut pending, mut any) = (false, false);
    for m in list {
        if m == "sep" {
            pending = any;
            continue;
        }
        if st.set.module_detached(m) {
            continue;
        }
        let mh = if m == "tasks" { th } else { vmodule(ui, st, out, m, 0, true) };
        if mh == 0 {
            continue;
        }
        if any {
            y += dir * gap;
        }
        if pending {
            if draw {
                vsep(ui, st, if dir > 0 { y } else { y - sw }, sw);
            }
            y += dir * (sw + gap);
            pending = false;
        }
        if draw {
            let my = if dir > 0 { y } else { y - mh };
            if m == "tasks" {
                vtasks(ui, st, out, R::new(vx(st), my, W, mh));
            } else {
                vmodule(ui, st, out, m, my, false);
            }
        }
        y += dir * mh;
        any = true;
    }
    y
}

/// разделитель бокового бара: те же точки, черта и клетки, только поперёк
fn vsep(ui: &mut Ui, st: &State, y: i32, h: i32) {
    let t = ui.t;
    let c = match st.set.bar_sep_color.as_str() {
        "accent" => t.red,
        "dim" => t.text_faint,
        _ => t.border,
    };
    let (x, cy) = (vx(st), y + h / 2 - 1);
    match st.set.bar_sep.as_str() {
        "line" => ui.cv.fill(R::new(x + 7, cy, W - 14, 1), c),
        "blocks" => {
            for i in 0..3 {
                ui.cv.fill(R::new(x + W / 2 - 7 + i * 5, cy, 3, 3), c);
            }
        }
        "gap" => {}
        _ => {
            for i in 0..4 {
                ui.cv.fill(R::new(x + W / 2 - 8 + i * 4, cy, 2, 2), c);
            }
        }
    }
}

/// значок 7×7 клетками по 2 px по центру столбца на y
fn vicon(ui: &mut Ui, st: &State, name: &str, y: i32, c: crate::gfx::C) {
    ui.cv.icon(name, vx(st) + W / 2 - 7, y, 2, c);
}

/// строка текста по центру столбца на y (14 px)
fn vtext(ui: &mut Ui, st: &State, y: i32, s: &str, c: crate::gfx::C) {
    ui.text_center(PX, R::new(vx(st), y, W, 14), s, c);
}

/// значок и под ним короткая подпись (громкость, погода, батарея…): высота 30 или 14 без подписи
fn vstack(ui: &mut Ui, st: &State, y: i32, icon: &str, ic: crate::gfx::C, label: &str, lc: crate::gfx::C, act: Act, measure: bool) -> i32 {
    let h = if label.is_empty() { 14 } else { 30 };
    if !measure {
        vicon(ui, st, icon, y, ic);
        if !label.is_empty() {
            vtext(ui, st, y + 16, label, lc);
        }
        ui.zone(R::new(vx(st), y - 2, W, h + 4), act, Cur::Pointer);
    }
    h
}

/// скорость не длиннее трёх знаков — столбец узкий: 9K, 596K → .6M, 12M, 1.5G → 2G
pub fn rate3(b: f64) -> String {
    let k = b / 1024.0;
    let m = k / 1024.0;
    let g = m / 1024.0;
    if k < 99.5 {
        format!("{}K", k.round() as i64)
    } else if m < 0.95 {
        format!(".{}M", ((m * 10.0).round() as i64).max(1))
    } else if m < 99.5 {
        format!("{}M", m.round() as i64)
    } else if g < 0.95 {
        format!(".{}G", ((g * 10.0).round() as i64).max(1))
    } else {
        format!("{}G", g.round() as i64)
    }
}

/// модуль бокового бара: рисует (или только меряет) с верхнего края y, возвращает высоту
fn vmodule(ui: &mut Ui, st: &State, out: &str, m: &str, y: i32, measure: bool) -> i32 {
    let t = ui.t;
    let (x0, cx) = (vx(st), vx(st) + W / 2);
    // полоса под мышью — со стороны стола, как подчёркивание часов у верхнего бара
    let mark = |ui: &mut Ui, r: R| {
        if ui.hover(r) {
            let lx = if st.set.bar_pos == "right" { x0 } else { x0 + W - 2 };
            ui.cv.fill(R::new(lx, r.y, 2, r.h), t.red);
        }
    };
    match m {
        "launcher" => {
            if !measure {
                let r = R::new(x0, y, W, 26);
                let hov = ui.hover(r) || st.modal == Some(crate::app::Modal::Launcher);
                crate::brand::draw_bar_logo(ui, R::new(cx - 10, y + 3, 20, 20), hov, st.set.animations && !st.set.lite);
                ui.zone(r, Act::Launcher, Cur::Pointer);
            }
            26
        }
        "workspaces" => {
            let list = st.niri.bar_ws(out);
            let h = (list.len() as i32 * 26 - 4).max(0);
            if measure {
                return h;
            }
            let anim_on = st.set.anim() && st.set.bar_ws_anim;
            if !anim_on {
                for (i, ws) in list.into_iter().enumerate() {
                    let r = R::new(cx - 11, y + i as i32 * 26, 22, 22);
                    let busy = st.niri.has_windows(ws.id);
                    let hov = ui.hover(r);
                    let fill = if ws.active { t.red } else if hov { t.surface_hi } else if busy { t.surface } else { CLEAR };
                    let outline = if ws.urgent || ws.active { t.ember } else if busy { t.border } else { t.border.fade(0.5) };
                    let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                    if !blink {
                        ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(ws.active || busy).shadow(if ws.active { 2 } else { 0 }));
                        let label = ws.name.as_ref().and_then(|n| n.chars().next()).map(|c| c.to_string()).unwrap_or_else(|| ws.idx.to_string());
                        let c = if ws.active { t.on_accent } else if busy { t.text } else { t.text_faint };
                        ui.text_center(PX, r, &label, c);
                    }
                    if ws.urgent && !ws.active {
                        ui.anim = true;
                    }
                    ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
                }
                return h;
            }

            let dur = bar_anim_dur(st, 210.0);
            let active_slot = list.iter().enumerate().find(|(_, ws)| ws.active).map(|(i, ws)| (ws.id, (y + i as i32 * 26) as f32));
            let pill_rect: Option<R> = WS_BAR_ANIM.with(|cell| {
                let mut map = cell.borrow_mut();
                let state = map.entry(format!("v:{out}")).or_default();
                let mut cur_pos = active_slot.map(|(_, p)| p);
                if let Some((aid, target_y)) = active_slot {
                    if state.active_id != Some(aid) {
                        if let Some(prev_id) = state.active_id {
                            let prev_y = if let Some(at) = state.started {
                                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                                let k = bar_ease(st, raw);
                                state.from_pos + (state.to_pos - state.from_pos) * k
                            } else {
                                state.last_pos.get(&prev_id).copied().unwrap_or(state.to_pos)
                            };
                            state.from_pos = prev_y;
                            state.to_pos = target_y;
                            state.started = Some(std::time::Instant::now());
                        } else {
                            state.from_pos = target_y;
                            state.to_pos = target_y;
                            state.started = None;
                        }
                        state.active_id = Some(aid);
                    } else if (state.to_pos - target_y).abs() > 0.5 {
                        state.from_pos = target_y;
                        state.to_pos = target_y;
                        state.started = None;
                    }
                }
                state.last_pos.clear();
                for (i, ws) in list.iter().enumerate() {
                    state.last_pos.insert(ws.id, (y + i as i32 * 26) as f32);
                }
                if let Some(at) = state.started {
                    let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                    let k = bar_ease(st, raw);
                    let py = state.from_pos + (state.to_pos - state.from_pos) * k;
                    let dist = (state.to_pos - state.from_pos).abs();
                    let stretch_mul = if st.set.jelly_anim() { 0.34 } else { 0.24 };
                    let stretch = ((raw * std::f32::consts::PI).sin() * dist * stretch_mul).min(18.0);
                    let ph = (22.0 + stretch).round() as i32;
                    let top = (py - stretch * 0.5).round() as i32;
                    let clamped_y = top.clamp(y - 2, (y + h - ph + 2).max(y - 2));
                    if raw < 1.0 {
                        ui.anim = true;
                    } else {
                        state.started = None;
                        state.from_pos = state.to_pos;
                    }
                    Some(R::new(cx - 11, clamped_y, 22, ph))
                } else {
                    cur_pos.take().map(|py| R::new(cx - 11, py.round() as i32, 22, 22))
                }
            });

            for (i, ws) in list.iter().enumerate() {
                let r = R::new(cx - 11, y + i as i32 * 26, 22, 22);
                let busy = st.niri.has_windows(ws.id);
                let hov = ui.hover(r);
                let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                if !blink {
                    let fill = if hov { t.surface_hi } else if busy { t.surface } else { CLEAR };
                    let outline = if ws.urgent { t.ember } else if busy { t.border } else { t.border.fade(0.5) };
                    ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(busy));
                }
                if ws.urgent && !ws.active {
                    ui.anim = true;
                }
                ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
            }
            if let Some(pr) = pill_rect {
                ui.cv.pxbox(pr, &BoxStyle::new(t.red, t.ember).bevel(true).shadow(2));
            }
            for (i, ws) in list.iter().enumerate() {
                let r = R::new(cx - 11, y + i as i32 * 26, 22, 22);
                let busy = st.niri.has_windows(ws.id);
                let blink = ws.urgent && !ws.active && (st.started.elapsed().as_millis() / 400) % 2 == 1;
                if !blink {
                    let label = ws.name.as_ref().and_then(|n| n.chars().next()).map(|c| c.to_string()).unwrap_or_else(|| ws.idx.to_string());
                    let base_c = if busy { t.text } else { t.text_faint };
                    let overlap = pill_rect.map(|pr| {
                        let ov = (r.bottom().min(pr.bottom()) - r.y.max(pr.y)).max(0);
                        (ov as f32 / r.h.max(1) as f32).clamp(0.0, 1.0)
                    }).unwrap_or(if ws.active { 1.0 } else { 0.0 });
                    let c = base_c.lerp(t.on_accent, overlap);
                    ui.text_center(PX, r, &label, c);
                }
            }
            h
        }
        "mode" => {
            if !measure {
                ui.button(R::new(cx - 11, y, 22, 22), "", if st.niri.stacking { "float" } else { "tile" }, Tone::Plain, st.niri.stacking, true, Act::Mode);
            }
            22
        }
        "tray" if st.set.tray_mode == "arrow" => {
            if crate::popups::tray_items(st).next().is_none() {
                return 0;
            }
            if !measure {
                let r = R::new(cx - 11, y, 22, 22);
                let open = st.popup_is("tray");
                let hov = ui.hover(r);
                if hov || open {
                    ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, if open { t.red } else { t.border }));
                }
                // стрелка — в сторону, где встанет всплывашка
                let away = if st.set.bar_pos == "right" { "left" } else { "right" };
                let back = if away == "left" { "right" } else { "left" };
                ui.cv.icon(if open { back } else { away }, cx - 7, y + 4, 2, if hov || open { t.text_hi } else { t.text_dim });
                if crate::popups::tray_items(st).any(|i| i.status == "NeedsAttention") {
                    ui.cv.fill(R::new(cx + 6, y + 2, 4, 4), t.ember);
                }
                ui.zone(r, Act::Popup("tray"), Cur::Pointer);
            }
            22
        }
        "tray" => {
            let h = crate::popups::tray_items(st).count() as i32 * 24 - 2;
            if measure || h <= 0 {
                return h.max(0);
            }
            for (i, it) in crate::popups::tray_items(st).enumerate() {
                let r = R::new(cx - 11, y + i as i32 * 24, 22, 22);
                if ui.hover(r) {
                    ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, t.red));
                }
                tray_icon(ui, it, r.x + 3, r.y + 3, st.set.tray_pixel);
                ui.zone(r, Act::Tray(it.service.clone()), Cur::Pointer);
            }
            h
        }
        "net" => {
            let off = !st.sys.online;
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 18));
            let c = if off { t.ember } else if hov { t.text_hi } else { t.text };
            vstack(ui, st, y, if st.sys.wifi { "wifi" } else { "lan" }, c, "", c, Act::Popup("net"), measure)
        }
        "netspeed" => {
            if !measure {
                let r = R::new(x0, y, W, 30);
                let hov = ui.hover(r);
                vtext(ui, st, y, &rate3(st.sys.rx), if hov { t.text_hi } else { t.text });
                vtext(ui, st, y + 16, &rate3(st.sys.tx), if hov { t.text } else { t.text_dim });
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            30
        }
        "privacy" => crate::privacy::vbar(ui, st, x0, W, y, measure),
        "sidebar" => crate::sidebar::vbar(ui, st, x0, W, y, measure),
        "gpuproc" => crate::gpuproc::vbar(ui, st, x0, W, y, measure),
        "bt" => {
            if !st.bt.present {
                return 0;
            }
            let n = st.bt.devices.iter().filter(|d| d.connected).count();
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 34));
            let c = if !st.bt.powered { t.text_faint } else if hov { t.text_hi } else if n > 0 { t.red } else { t.text_dim };
            vstack(ui, st, y, "bt", c, &if n > 0 { n.to_string() } else { String::new() }, t.text, Act::Popup("bt"), measure)
        }
        "profile" => {
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 18));
            let c = if hov { t.text_hi } else if !st.prof.present { t.text_faint } else if st.prof.active == "performance" { t.red } else if st.prof.active == "power-saver" { t.ok } else { t.text_dim };
            vstack(ui, st, y, st.prof.icon(), c, "", c, Act::Popup("profile"), measure)
        }
        "bat" => {
            let Some(bat) = st.sys.bat else { return 0 };
            if st.set.bat_hide_full && bat.plugged && !bat.charging {
                return 0;
            }
            let bh = if bat.charging { 16 } else { 0 };
            let h = bh + 14 + 2 + 14;
            if measure {
                return h;
            }
            let r = R::new(x0, y - 2, W, h + 4);
            let hov = ui.hover(r);
            let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
            let col = if low { t.ember } else if bat.charging || bat.plugged { t.ok } else { t.red };
            if bat.charging {
                vicon(ui, st, "bolt", y, if hov { t.text_hi } else { t.ok });
            }
            let body = if low { t.ember } else if hov { t.text_hi } else { t.text_dim };
            ui.cv.battery(cx - 11, y + bh, 2, bat.pct as f32 / 100.0, body, col, t.surface_hi.lerp(t.border, 0.45));
            vtext(ui, st, y + bh + 16, &bat.pct.to_string(), if low { t.ember } else if hov { t.text } else { t.text_dim });
            ui.zone(r, Act::Popup("profile"), Cur::Pointer);
            h
        }
        "kb" => {
            if !measure {
                let s = st.niri.kb_short();
                let s = if s.is_empty() { "??".to_string() } else { s };
                let bw = (ui.w(PX, &s) + 8).min(W - 2);
                ui.button(R::new(cx - bw / 2, y, bw, 22), &s, "", Tone::Plain, false, true, Act::Kb);
            }
            22
        }
        "cpu" | "ram" | "temp" | "gpu" | "disk" => {
            if m == "gpu" && !st.sys.has_gpu {
                return 0;
            }
            let s = &st.sys;
            // подпись — значком: слово на любом языке в столбец шириной 31 px не влезает
            let (icon, v, txt, hot) = match m {
                "cpu" => ("cpu", s.cpu, format!("{}", (s.cpu * 100.0).round()), s.cpu > 0.85),
                "ram" => ("ram", s.mem, format!("{}", (s.mem * 100.0).round()), s.mem > 0.85),
                "gpu" if s.gpu_sleep => ("screen", 0.0, "z".to_string(), false),
                "gpu" => ("screen", s.gpu_load, format!("{}", (s.gpu_load * 100.0).round()), s.gpu_load > 0.95 || s.gpu_temp > 85.0),
                "disk" => ("save", s.disk, format!("{}", (s.disk * 100.0).round()), s.disk > 0.9),
                _ => ("temp", (s.temp / 100.0).min(1.0), format!("{}°", s.temp.round()), s.temp > 80.0),
            };
            // коротко (temp_style) — градусник вместо подписи и шкалы
            let compact = m == "temp" && st.set.temp_style == "compact";
            let style = if compact { "number" } else if m == "disk" && st.set.cpu_style == "graph" { "gauge" } else { st.set.cpu_style.as_str() };
            let gh = if style == "number" { 0 } else { 12 };
            let h = if compact { 14 + 2 + 14 } else { 16 + gh + 14 };
            if measure {
                return h;
            }
            let r = R::new(x0, y, W, h);
            let hov = ui.hover(r);
            let col = if hot { t.ember } else { t.red };
            let mut ty = y;
            if compact {
                let cells = ((st.sys.temp / 100.0).clamp(0.0, 1.0) * 7.0).round() as i32;
                ui.cv.fill(R::new(cx - 2, y, 4, 14), t.surface_hi.lerp(t.border, 0.45));
                ui.cv.fill(R::new(cx - 2, y + 14 - cells * 2, 4, cells * 2), col);
                ty += 16;
            } else {
                vicon(ui, st, icon, y, if hov { t.text_dim } else { t.text_faint });
                ty += 16;
                let gx = cx - 12;
                if style == "graph" {
                    let src = match m {
                        "cpu" => "cpu",
                        "ram" => "ram",
                        "gpu" => "gpu_load",
                        _ => "temp",
                    };
                    let (ser, full) = st.sys.series(src);
                    let pts = ser.tail(12);
                    for (i, p) in pts.iter().enumerate() {
                        let hh = ((p / full).clamp(0.0, 1.0) * 8.0).round() as i32;
                        ui.cv.fill(R::new(gx + i as i32 * 2, ty + 9 - hh.max(1), 2, hh.max(1)), if i == pts.len() - 1 { t.ember } else { col.fade(0.8) });
                    }
                } else if style == "gauge" {
                    ui.cv.gauge(R::new(gx, ty + 2, 24, 6), 4, v, col, t.surface_hi.lerp(t.border, 0.45), 2);
                }
                ty += gh;
            }
            vtext(ui, st, ty, &txt, if hot { t.ember } else if hov { t.text } else { t.text_dim });
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            h
        }
        "vol" => {
            let a = &st.audio;
            let s = if a.muted { "—".to_string() } else { format!("{}", (a.volume * 100.0).round()) };
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 34));
            let ic = if a.muted { t.text_faint } else if hov { t.text_hi } else { t.text };
            vstack(ui, st, y, if a.muted { "mute" } else { "speaker" }, ic, &s, if a.muted { t.text_faint } else { t.text }, Act::Popup("sound"), measure)
        }
        "media" => {
            let me = &st.media;
            if me.title.is_empty() {
                return 0;
            }
            if !measure {
                let r = R::new(x0, y - 2, W, 18);
                mark(ui, r);
                if st.set.media_viz != "off" {
                    let eq_bars = crate::xini_sound::smooth_bar_viz(ui, &st.viz, me.playing() && !st.viz.is_empty());
                    for (i, &v) in eq_bars.iter().enumerate() {
                        let hh = (2.0 + v * 12.0).round() as i32;
                        ui.cv.fill(R::new(cx - 7 + i as i32 * 3, y + 14 - hh, 2, hh), t.red);
                    }
                } else {
                    vicon(ui, st, "music", y, if me.playing() { t.red } else { t.text_faint });
                }
                ui.zone(r, Act::Popup("media"), Cur::Pointer);
            }
            14
        }
        "clock" => {
            let tm = local_now();
            let mut parts = vec![format!("{:02}", tm.hour), format!("{:02}", tm.min)];
            if st.set.clock_seconds {
                parts.push(format!("{:02}", tm.sec));
            }
            let lines = parts.len() as i32;
            let date = st.set.clock_date;
            let h = lines * 14 + (lines - 1) * 2 + if date { 6 + 14 } else { 0 };
            if !measure {
                let r = R::new(x0, y - 2, W, h + 4);
                let hov = ui.hover(r) || st.popup_is("cal");
                if hov {
                    let lx = if st.set.bar_pos == "right" { x0 } else { x0 + W - 2 };
                    ui.cv.fill(R::new(lx, r.y, 2, r.h), t.red);
                }
                for (i, p) in parts.iter().enumerate() {
                    vtext(ui, st, y + i as i32 * 16, p, if hov { t.text_hi } else { t.text });
                }
                if date {
                    // число месяца под часами, отделённое чертой
                    let dy = y + lines * 16;
                    ui.cv.fill(R::new(cx - 5, dy + 1, 10, 1), t.border);
                    vtext(ui, st, dy + 6, &format!("{:02}", tm.day), t.text_dim);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            h
        }
        "night" => {
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 18));
            let c = if hov { t.text_hi } else if st.night.on { t.warn } else { t.text_faint };
            vstack(ui, st, y, "moon", c, "", c, Act::NightToggle, measure)
        }
        "weather" => {
            let wt = crate::weather::ready(st);
            let txt = wt.map(|w| crate::weather::deg(w.temp)).unwrap_or_else(|| "?".into());
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 34));
            let c = if hov { t.text_hi } else if wt.is_some() { t.text } else { t.text_faint };
            vstack(ui, st, y, wt.map(|w| crate::weather::icon(w.code, w.day)).unwrap_or("cloud"), c, &txt, c, Act::Popup("weather"), measure)
        }
        m if m.starts_with("x:") => {
            let Some(p) = st.plugins.shown.get(m) else { return 0 };
            if p.text.is_empty() && p.icon.is_empty() {
                return 0;
            }
            let icon = !p.icon.is_empty() && crate::gfx::icon7(&p.icon).is_some();
            // столбец узкий: столько знаков первой строки, сколько влезает
            let mut text = String::new();
            for ch in p.text.lines().next().unwrap_or("").chars().take(8) {
                text.push(ch);
                if ui.f.width(PX, &text) > W - 2 {
                    text.pop();
                    break;
                }
            }
            let h = if icon { 14 } else { 0 } + if text.is_empty() { 0 } else if icon { 16 } else { 14 };
            if h == 0 || measure {
                return h;
            }
            let r = R::new(x0, y - 2, W, h + 4);
            let hov = !p.click.is_empty() && ui.hover(r);
            let c = if hov { t.text_hi } else { crate::plugins::color(&t, &p.color) };
            if icon {
                vicon(ui, st, &p.icon, y, c);
            }
            if !text.is_empty() {
                ui.cv.text_center(ui.f, PX, R::new(x0, y + if icon { 16 } else { 0 }, W, 14), &text, c);
            }
            if !p.click.is_empty() {
                ui.zone(r, Act::Plug(p.click.clone()), Cur::Pointer);
            }
            h
        }
        "notif" => {
            let n = st.notifs.history.len();
            let hov = !measure && ui.hover(R::new(x0, y - 2, W, 34));
            let c = if st.set.dnd { t.text_faint } else if hov { t.text_hi } else if n > 0 { t.red } else { t.text_dim };
            vstack(ui, st, y, if st.set.dnd { "bellx" } else { "bell" }, c, &if n > 0 { n.min(99).to_string() } else { String::new() }, t.text, Act::Popup("cal"), measure)
        }
        "settings" => {
            if !measure {
                ui.button(R::new(cx - 12, y, 24, 22), "", "gear", Tone::Ghost, st.modal == Some(crate::app::Modal::Settings), true, Act::Settings);
            }
            22
        }
        "power" => {
            if !measure {
                ui.button(R::new(cx - 12, y, 24, 22), "", "power", Tone::Danger, st.modal == Some(crate::app::Modal::Power), true, Act::Power);
            }
            22
        }
        _ => 0,
    }
}

/// окна стола в боковом баре — квадратами со значком; высота не больше max (0 — нет окон или места)
const VTASK: i32 = 26;
fn vtasks_h(st: &State, out: &str, max: i32) -> i32 {
    let n = task_list(st, out).len() as i32;
    let tg = st.set.num("bar_task_gap");
    let fit = (max.saturating_add(tg) / (VTASK + tg)).clamp(0, n);
    if fit == 0 {
        return 0;
    }
    fit * VTASK + (fit - 1) * tg
}

fn vtasks(ui: &mut Ui, st: &State, out: &str, area: R) {
    let t = ui.t;
    let tg = st.set.num("bar_task_gap");
    let list = task_list(st, out);
    let fit = ((area.h + tg) / (VTASK + tg)).max(0) as usize;
    let shown: Vec<_> = list.into_iter().take(fit).collect();
    if shown.is_empty() || area.h <= 0 {
        return;
    }
    let anim_on = st.set.anim() && st.set.bar_task_anim;
    if !anim_on {
        let mut y = area.y;
        for w in shown {
            let r = R::new(area.x + (area.w - VTASK) / 2, y, VTASK, VTASK);
            let hidden = st.niri.is_min(&w);
            let hov = ui.hover(r);
            let fill = if w.focused { t.selection } else if hov { t.surface_hi } else if hidden { CLEAR } else { t.surface };
            let outline = if w.focused || hov { t.red } else if hidden { t.border.fade(0.6) } else { t.border };
            ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(!hidden).shadow(if w.focused { 2 } else { 0 }));
            if w.focused {
                ui.cv.fill(R::new(r.x + 4, r.bottom() - 3, r.w - 8, 1), t.ember);
            }
            if w.urgent && !w.focused {
                ui.cv.outline(r, t.ember, 1);
            }
            let icon = icons::icon_for(&st.apps, &w.app_id);
            ui.app_icon(&icon, r.x + 5, r.y + 5, 16, if hidden { 0.45 } else { 1.0 });
            ui.zone(r, Act::Task(w.id), Cur::Pointer);
            y += VTASK + tg;
        }
        return;
    }

    let dur = bar_anim_dur(st, 200.0);
    let enter_dur = bar_anim_dur(st, 180.0);
    let ws_id = st.niri.active_ws(out).map(|w| w.id);
    let now = std::time::Instant::now();
    let (item_frames, focus_bar): (Vec<(f32, f32)>, Option<(f32, f32)>) = TASK_BAR_ANIM.with(|cell| {
        let mut map = cell.borrow_mut();
        let state = map.entry(format!("v:{out}")).or_default();
        let ws_changed = state.active_ws.is_some() && state.active_ws != ws_id;
        state.active_ws = ws_id;
        if ws_changed {
            state.items.clear();
            state.focus_at = None;
            state.focused_id = None;
        }
        let ids: Vec<u64> = shown.iter().map(|w| w.id).collect();
        state.items.retain(|id, _| ids.contains(id));

        let mut frames = Vec::with_capacity(shown.len());
        let mut focus_target: Option<(u64, f32, f32)> = None;
        for (idx, w) in shown.iter().enumerate() {
            let target_y = (area.y + idx as i32 * (VTASK + tg)) as f32;
            let entry = state.items.entry(w.id).or_insert_with(|| TaskItemAnim {
                from_pos: target_y,
                to_pos: target_y,
                from_len: VTASK as f32,
                to_len: VTASK as f32,
                move_at: None,
                born: now,
                delay_ms: if ws_changed { (idx as f32 * 22.0).min(110.0) } else { 0.0 },
            });
            if (entry.to_pos - target_y).abs() > 0.5 {
                let cur_y = if let Some(at) = entry.move_at {
                    let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                    entry.from_pos + (entry.to_pos - entry.from_pos) * bar_ease(st, raw)
                } else {
                    entry.to_pos
                };
                entry.from_pos = cur_y;
                entry.to_pos = target_y;
                entry.move_at = Some(now);
            }
            let draw_y = if let Some(at) = entry.move_at {
                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                let y = entry.from_pos + (entry.to_pos - entry.from_pos) * bar_ease(st, raw);
                if raw < 1.0 {
                    ui.anim = true;
                } else {
                    entry.move_at = None;
                    entry.from_pos = entry.to_pos;
                }
                y
            } else {
                entry.to_pos
            };
            let el_ms = entry.born.elapsed().as_secs_f32() * 1000.0 - entry.delay_ms;
            let enter_raw = (el_ms / enter_dur).clamp(0.0, 1.0);
            if el_ms < enter_dur {
                ui.anim = true;
            }
            let enter_k = bar_ease(st, enter_raw);
            if w.focused {
                focus_target = Some((w.id, draw_y, VTASK as f32));
            }
            frames.push((draw_y, enter_k));
        }

        let fbar = if let Some((fid, fy, fh)) = focus_target {
            if state.focused_id != Some(fid) {
                if state.focused_id.is_some() {
                    let cur = if let Some(at) = state.focus_at {
                        let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                        let k = bar_ease(st, raw);
                        (
                            state.focus_from.0 + (state.focus_to.0 - state.focus_from.0) * k,
                            state.focus_from.1 + (state.focus_to.1 - state.focus_from.1) * k,
                        )
                    } else {
                        state.focus_to
                    };
                    state.focus_from = cur;
                    state.focus_to = (fy, fh);
                    state.focus_at = Some(now);
                } else {
                    state.focus_from = (fy, fh);
                    state.focus_to = (fy, fh);
                    state.focus_at = None;
                }
                state.focused_id = Some(fid);
            } else {
                state.focus_to = (fy, fh);
            }
            if let Some(at) = state.focus_at {
                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                let k = bar_ease(st, raw);
                let y = state.focus_from.0 + (state.focus_to.0 - state.focus_from.0) * k;
                let h = state.focus_from.1 + (state.focus_to.1 - state.focus_from.1) * k;
                if raw < 1.0 {
                    ui.anim = true;
                } else {
                    state.focus_at = None;
                    state.focus_from = state.focus_to;
                }
                Some((y, h))
            } else {
                Some((fy, fh))
            }
        } else {
            state.focused_id = None;
            state.focus_at = None;
            None
        };
        (frames, fbar)
    });

    ui.cv.push_clip(area);
    let was_op = ui.cv.opacity;
    for (w, (draw_y, enter_k)) in shown.iter().zip(item_frames.iter()) {
        let slide = ((1.0 - *enter_k) * 8.0).round() as i32;
        let r = R::new(area.x + (area.w - VTASK) / 2 + slide, draw_y.round() as i32, VTASK, VTASK);
        ui.cv.opacity = was_op * enter_k.clamp(0.0, 1.0);
        let hidden = st.niri.is_min(w);
        let hov = ui.hover(r);
        let fill = if w.focused { t.selection } else if hov { t.surface_hi } else if hidden { CLEAR } else { t.surface };
        let outline = if w.focused || hov { t.red } else if hidden { t.border.fade(0.6) } else { t.border };
        ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(!hidden).shadow(if w.focused { 2 } else { 0 }));
        if w.urgent && !w.focused {
            ui.cv.outline(r, t.ember, 1);
        }
        let icon = icons::icon_for(&st.apps, &w.app_id);
        ui.app_icon(&icon, r.x + 5, r.y + 5, 16, if hidden { 0.45 } else { 1.0 });
        ui.zone(r, Act::Task(w.id), Cur::Pointer);
    }
    ui.cv.opacity = was_op;
    if let Some((fy, fh)) = focus_bar {
        let bx = area.x + (area.w - VTASK) / 2;
        let by = (fy + fh - 3.0).round() as i32;
        ui.cv.fill(R::new(bx + 4, by, VTASK - 8, 2), t.ember);
    }
    ui.cv.pop_clip();
}

/// окна стола на мониторе: на его активном столе и свёрнутые
fn task_list(st: &State, out: &str) -> Vec<crate::niri::Win> {
    let Some(ws) = st.niri.active_ws(out) else { return Vec::new() };
    let mut list = st.niri.windows_on(ws.id);
    list.extend(st.niri.minimized());
    list
}

/// ширина окон стола не больше max: кнопки по taskWidth, теснее — уже, но не меньше MIN_TASK
/// (тогда влезают не все); 0 — окон нет или нет места даже под одну кнопку
const MIN_TASK: i32 = 24;
fn tasks_width(st: &State, out: &str, max: i32) -> i32 {
    let n = task_list(st, out).len() as i32;
    if n == 0 {
        return 0;
    }
    let tg = st.set.num("bar_task_gap");
    let iw = st.set.num("task_width").min((max.saturating_add(tg)) / n - tg).max(MIN_TASK);
    let fit = (max.saturating_add(tg) / (iw + tg)).clamp(0, n);
    if fit == 0 {
        return 0;
    }
    fit * iw + (fit - 1) * tg
}

/// окна стола: активное — в акценте с яркой полоской, свёрнутое — блёклое, со значком
fn tasks(ui: &mut Ui, st: &State, out: &str, area: R) {
    let t = ui.t;
    let list = task_list(st, out);
    if list.is_empty() || area.w <= 0 {
        return;
    }
    let n = list.len() as i32;
    let tg = st.set.num("bar_task_gap");
    let iw = st.set.num("task_width").min((area.w + tg) / n - tg).max(MIN_TASK);
    let anim_on = st.set.anim() && st.set.bar_task_anim;
    if !anim_on {
        ui.cv.push_clip(area);
        let mut x = area.x;
        for w in list {
            let r = R::new(x, area.cy() - 12, iw, 24);
            let hidden = st.niri.is_min(&w);
            let hov = ui.hover(r);
            let fill = if w.focused { t.selection } else if hov { t.surface_hi } else if hidden { CLEAR } else { t.surface };
            let outline = if w.focused || hov { t.red } else if hidden { t.border.fade(0.6) } else { t.border };
            ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(!hidden).shadow(if w.focused { 2 } else { 0 }));
            if w.focused {
                ui.cv.fill(R::new(r.x + 4, r.bottom() - 3, r.w - 8, 1), t.ember);
            }
            if w.urgent && !w.focused {
                ui.cv.outline(r, t.ember, 1);
            }
            let mut cx = r.x + 6;
            let icon = icons::icon_for(&st.apps, &w.app_id);
            ui.app_icon(&icon, cx, r.cy() - 8, 16, if hidden { 0.45 } else { 1.0 });
            cx += 22;
            if hidden {
                ui.cv.icon("min", cx, r.cy() - 7, 2, t.text_faint);
                cx += 20;
            }
            let title = if w.title.is_empty() { &w.app_id } else { &w.title };
            let c = if w.focused { t.text_hi } else if hidden { t.text_faint } else { t.text };
            ui.text_in(font::PX, R::new(cx, r.y, r.right() - cx - 6, r.h), title, c);
            ui.zone(r, Act::Task(w.id), Cur::Pointer);
            x += iw + tg;
        }
        ui.cv.pop_clip();
        return;
    }

    let dur = bar_anim_dur(st, 200.0);
    let enter_dur = bar_anim_dur(st, 185.0);
    let ws_id = st.niri.active_ws(out).map(|w| w.id);
    let now = std::time::Instant::now();
    let (item_frames, focus_bar): (Vec<(f32, f32, f32)>, Option<(f32, f32)>) = TASK_BAR_ANIM.with(|cell| {
        let mut map = cell.borrow_mut();
        let state = map.entry(format!("h:{out}")).or_default();
        let ws_changed = state.active_ws.is_some() && state.active_ws != ws_id;
        state.active_ws = ws_id;
        if ws_changed {
            state.items.clear();
            state.focus_at = None;
            state.focused_id = None;
        }
        let ids: Vec<u64> = list.iter().map(|w| w.id).collect();
        state.items.retain(|id, _| ids.contains(id));

        let mut frames = Vec::with_capacity(list.len());
        let mut focus_target: Option<(u64, f32, f32)> = None;
        for (idx, w) in list.iter().enumerate() {
            let target_x = (area.x + idx as i32 * (iw + tg)) as f32;
            let target_w = iw as f32;
            let entry = state.items.entry(w.id).or_insert_with(|| TaskItemAnim {
                from_pos: target_x,
                to_pos: target_x,
                from_len: target_w,
                to_len: target_w,
                move_at: None,
                born: now,
                delay_ms: if ws_changed { (idx as f32 * 22.0).min(110.0) } else { 0.0 },
            });
            if (entry.to_pos - target_x).abs() > 0.5 || (entry.to_len - target_w).abs() > 0.5 {
                let (cur_x, cur_w) = if let Some(at) = entry.move_at {
                    let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                    let k = bar_ease(st, raw);
                    (
                        entry.from_pos + (entry.to_pos - entry.from_pos) * k,
                        entry.from_len + (entry.to_len - entry.from_len) * k,
                    )
                } else {
                    (entry.to_pos, entry.to_len)
                };
                entry.from_pos = cur_x;
                entry.to_pos = target_x;
                entry.from_len = cur_w;
                entry.to_len = target_w;
                entry.move_at = Some(now);
            }
            let (draw_x, draw_w) = if let Some(at) = entry.move_at {
                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                let k = bar_ease(st, raw);
                let x = entry.from_pos + (entry.to_pos - entry.from_pos) * k;
                let w = entry.from_len + (entry.to_len - entry.from_len) * k;
                if raw < 1.0 {
                    ui.anim = true;
                } else {
                    entry.move_at = None;
                    entry.from_pos = entry.to_pos;
                    entry.from_len = entry.to_len;
                }
                (x, w)
            } else {
                (entry.to_pos, entry.to_len)
            };
            let el_ms = entry.born.elapsed().as_secs_f32() * 1000.0 - entry.delay_ms;
            let enter_raw = (el_ms / enter_dur).clamp(0.0, 1.0);
            if el_ms < enter_dur {
                ui.anim = true;
            }
            let enter_k = bar_ease(st, enter_raw);
            if w.focused {
                focus_target = Some((w.id, draw_x, draw_w));
            }
            frames.push((draw_x, draw_w, enter_k));
        }

        let fbar = if let Some((fid, fx, fw)) = focus_target {
            if state.focused_id != Some(fid) {
                if state.focused_id.is_some() {
                    let cur = if let Some(at) = state.focus_at {
                        let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                        let k = bar_ease(st, raw);
                        (
                            state.focus_from.0 + (state.focus_to.0 - state.focus_from.0) * k,
                            state.focus_from.1 + (state.focus_to.1 - state.focus_from.1) * k,
                        )
                    } else {
                        state.focus_to
                    };
                    state.focus_from = cur;
                    state.focus_to = (fx, fw);
                    state.focus_at = Some(now);
                } else {
                    state.focus_from = (fx, fw);
                    state.focus_to = (fx, fw);
                    state.focus_at = None;
                }
                state.focused_id = Some(fid);
            } else {
                state.focus_to = (fx, fw);
            }
            if let Some(at) = state.focus_at {
                let raw = (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
                let k = bar_ease(st, raw);
                let x = state.focus_from.0 + (state.focus_to.0 - state.focus_from.0) * k;
                let w = state.focus_from.1 + (state.focus_to.1 - state.focus_from.1) * k;
                if raw < 1.0 {
                    ui.anim = true;
                } else {
                    state.focus_at = None;
                    state.focus_from = state.focus_to;
                }
                Some((x, w))
            } else {
                Some((fx, fw))
            }
        } else {
            state.focused_id = None;
            state.focus_at = None;
            None
        };
        (frames, fbar)
    });

    ui.cv.push_clip(area);
    let was_op = ui.cv.opacity;
    for (w, (draw_x, draw_w, enter_k)) in list.iter().zip(item_frames.iter()) {
        let lift = ((1.0 - *enter_k) * 8.0).round() as i32;
        let rw = draw_w.round().max(MIN_TASK as f32) as i32;
        let r = R::new(draw_x.round() as i32, area.cy() - 12 + lift, rw, 24);
        ui.cv.opacity = was_op * enter_k.clamp(0.0, 1.0);
        let hidden = st.niri.is_min(w);
        let hov = ui.hover(r);
        let fill = if w.focused { t.selection } else if hov { t.surface_hi } else if hidden { CLEAR } else { t.surface };
        let outline = if w.focused || hov { t.red } else if hidden { t.border.fade(0.6) } else { t.border };
        ui.cv.pxbox(r, &BoxStyle::new(fill, outline).bevel(!hidden).shadow(if w.focused { 2 } else { 0 }));
        if w.urgent && !w.focused {
            ui.cv.outline(r, t.ember, 1);
        }
        let mut cx = r.x + 6;
        let icon = icons::icon_for(&st.apps, &w.app_id);
        ui.app_icon(&icon, cx, r.cy() - 8, 16, if hidden { 0.45 } else { 1.0 });
        cx += 22;
        if hidden {
            ui.cv.icon("min", cx, r.cy() - 7, 2, t.text_faint);
            cx += 20;
        }
        let title = if w.title.is_empty() { &w.app_id } else { &w.title };
        let c = if w.focused { t.text_hi } else if hidden { t.text_faint } else { t.text };
        if r.right() - cx - 6 > 4 {
            ui.text_in(font::PX, R::new(cx, r.y, r.right() - cx - 6, r.h), title, c);
        }
        ui.zone(r, Act::Task(w.id), Cur::Pointer);
    }
    ui.cv.opacity = was_op;
    // Sliding accent bar under the focused taskbar button
    if let Some((fx, fw)) = focus_bar {
        let bx = fx.round() as i32 + 4;
        let bw = (fw.round() as i32 - 8).max(4);
        let by = area.cy() + 9;
        ui.cv.fill(R::new(bx, by, bw, 2), t.ember);
    }
    ui.cv.pop_clip();
}

impl App {
    /// поверхность бара на мониторе
    pub fn mk_bar(&mut self, out: &str) {
        use smithay_client_toolkit::shell::wlr_layer::{KeyboardInteractivity, Layer};
        let p = self.bar_place(out);
        let id = self.mk(SKind::Bar, out, Layer::Top, "yami-bar", p.anchor, p.size, p.margin, p.excl, KeyboardInteractivity::None);
        if let Some(s) = self.surfs.get_mut(&id) {
            s.anchor_side = p.key;
            // mk считает угол по отступам сверху и слева, а у нижнего и правого бара они с другой стороны
            s.margin = p.origin;
            s.applied = p.origin;
        }
    }

    /// якорь, отступы и левый верхний угол поверхности бара на мониторе
    fn bar_place(&self, out: &str) -> BarPlace {
        use smithay_client_toolkit::shell::wlr_layer::Anchor;
        let (ow, oh) = self.output_size(out);
        let v = vert(&self.st.set);
        let (m, side, th) = geo(&self.st.set, if v { oh } else { ow });
        let key = format!("{} {m} {side} {th} {ow} {oh}", self.st.set.bar_pos);
        let (anchor, margin, size, origin) = match self.st.set.bar_pos.as_str() {
            "bottom" => (Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, (0, side, m, side), (0, th), (side, oh - m - th)),
            "left" => (Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM, (side, 0, side, m), (th, 0), (m, side)),
            "right" => (Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM, (side, m, side, 0), (th, 0), (ow - m - th, side)),
            _ => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, (m, side, 0, side), (0, th), (side, m)),
        };
        // нижний и правый: тень лежит между плашкой и краем, окна встают до самой плашки
        let excl = if matches!(self.st.set.bar_pos.as_str(), "bottom" | "right") { th } else { H };
        BarPlace { anchor, margin, size, origin, key, excl }
    }

    /// форма бара сменилась (настройки, размер монитора): поверхность меняется на месте, не
    /// пересоздаётся — у niri бар остаётся первым и не уступает место доку сбоку
    pub fn sync_bar(&mut self) {
        use smithay_client_toolkit::shell::WaylandSurface;
        let mut moved = false;
        for id in self.find(&SKind::Bar) {
            let out = self.surfs.get(&id).map(|s| s.output.clone()).unwrap_or_default();
            let p = self.bar_place(&out);
            let Some(s) = self.surfs.get_mut(&id) else { continue };
            if s.anchor_side == p.key {
                continue;
            }
            s.anchor_side = p.key;
            s.layer.set_anchor(p.anchor);
            s.layer.set_size(p.size.0 as u32, p.size.1 as u32);
            s.layer.set_margin(p.margin.0, p.margin.1, p.margin.2, p.margin.3);
            s.layer.set_exclusive_zone(p.excl);
            s.layer.commit();
            s.margin = p.origin;
            s.applied = p.origin;
            s.dirty = true;
            moved = true;
        }
        if moved {
            // всё, что встаёт рядом с баром, — на новое место
            self.close_popup();
            self.close_menu();
            self.close_kind(&SKind::Catcher);
            self.sync_dock();
            self.sync_widgets();
            self.sync_titles();
        }
    }

    pub fn bar_on(&self, out: &str) -> bool {
        shown_on(&self.st.set.bar_outputs, &self.output_names(), out)
    }

    /// бары по barOutputs: лишние убрать, недостающие создать
    pub fn sync_bar_outputs(&mut self) {
        let names = self.output_names();
        for n in names {
            let have = self.find_on(&SKind::Bar, &n);
            let want = !self.st.bar_hidden && self.bar_on(&n);
            match (have, want) {
                (Some(id), false) => {
                    self.destroy(id);
                    self.close_popup();
                    self.close_menu();
                }
                (None, true) => self.mk_bar(&n),
                _ => {}
            }
        }
    }

    /// сколько бар занимает сверху (0 — бара нет или он у другого края): док сверху, виджеты,
    /// заголовки окон и всё, что встаёт под верхний край, — ниже этого
    pub fn bar_bottom(&self, out: &str) -> i32 {
        self.bar_reserve(out).0
    }

    /// место бара у каждого края монитора: (сверху, справа, снизу, слева), как у set_margin
    pub fn bar_reserve(&self, out: &str) -> (i32, i32, i32, i32) {
        if self.st.bar_hidden || !self.bar_on(out) {
            return (0, 0, 0, 0);
        }
        // от края экрана до дальней стороны плашки: у нижнего и правого бара между ними ещё её тень
        let Some(b) = self.bar_rect(out) else { return (0, 0, 0, 0) };
        let (ow, oh) = self.output_size(out);
        match self.st.set.bar_pos.as_str() {
            "bottom" => (0, 0, oh - b.y, 0),
            "left" => (0, 0, 0, b.right()),
            "right" => (0, ow - b.x, 0, 0),
            _ => (b.bottom(), 0, 0, 0),
        }
    }

    /// прямоугольник самого бара на мониторе (без тени); None — бара на нём нет
    pub fn bar_rect(&self, out: &str) -> Option<R> {
        if self.st.bar_hidden || !self.bar_on(out) {
            return None;
        }
        let (ow, oh) = self.output_size(out);
        let s = &self.st.set;
        let (m, side, th) = geo(s, if vert(s) { oh } else { ow });
        // плашка рисуется в начале поверхности, тень (th - H) — после неё: справа и снизу
        let sh = th - H;
        Some(match s.bar_pos.as_str() {
            "bottom" => R::new(side, oh - m - th, ow - 2 * side - sh, H),
            "left" => R::new(m, side, H, oh - 2 * side - sh),
            "right" => R::new(ow - m - th, side, H, oh - 2 * side - sh),
            _ => R::new(side, m, ow - 2 * side - sh, H),
        })
    }
}

struct BarPlace {
    anchor: smithay_client_toolkit::shell::wlr_layer::Anchor,
    /// сверху, справа, снизу, слева — как у set_margin
    margin: (i32, i32, i32, i32),
    /// размер для set_size: длина вдоль края — 0 (растянут якорями), толщина — своя
    size: (i32, i32),
    origin: (i32, i32),
    key: String,
    /// исключённая зона от своего края (без отступа: его niri прибавляет сам)
    excl: i32,
}

/// бар на экране out (barOutputs = list, present — экраны сейчас): список пуст — везде; ни одного
/// экрана из списка нет (ноутбук без своего монитора) — тоже везде, иначе бара не осталось бы нигде
pub fn shown_on(list: &[String], present: &[String], out: &str) -> bool {
    list.is_empty() || list.iter().any(|o| o == out) || !present.iter().any(|n| list.contains(n))
}

/// Effective horizontal content padding for a floating island.
/// Single icon-button modules (`launcher`, `settings`, `power`, `sidebar`) already include 3px
/// internal margin around their icon, so their default outer pad is trimmed by 3px to form a
/// crisp 32x32 square pill at default settings. Users can override any island's pad live via scroll.
fn island_pad_for(s: &Settings, modules: &[String], custom_pad: Option<i32>) -> i32 {
    if let Some(p) = custom_pad {
        return p.clamp(0, 24);
    }
    let base = s.num("bar_island_pad");
    if modules.len() == 1 && matches!(modules[0].as_str(), "launcher" | "settings" | "power" | "sidebar") {
        (base - 3).max(0)
    } else {
        base
    }
}

/// Compute exact pixel width and per-module widths for a floating bar island.
fn island_layout<'a>(
    ui: &mut Ui,
    st: &State,
    out: &str,
    modules: &'a [String],
    custom_pad: Option<i32>,
) -> (Vec<(&'a String, i32)>, i32) {
    let gap = st.set.num("bar_gap").max(6);
    let pad = island_pad_for(&st.set, modules, custom_pad);
    let mut widths: Vec<(&'a String, i32)> = Vec::with_capacity(modules.len());
    let mut content_w = 0;
    for m in modules {
        let mw = if m == "tasks" {
            let tw = tasks_width(st, out, 220);
            if tw > 0 { tw } else if st.editing { 48 } else { 0 }
        } else {
            let w0 = module(ui, st, out, m, 0, true);
            if w0 > 0 { w0 } else if st.editing { 34 } else { 0 }
        };
        if mw > 0 {
            if !widths.is_empty() {
                content_w += gap;
            }
            content_w += mw;
            widths.push((m, mw));
        }
    }
    let min_box = if custom_pad.is_some() { 26 } else { H };
    let total_w = if widths.is_empty() {
        0
    } else {
        (content_w + pad * 2).max(min_box) + SHADE
    };
    (widths, total_w)
}

/// Measure exact island pixel width before creating or positioning surfaces.
pub fn measure_island_w(
    st: &State,
    fonts: &mut crate::font::Fonts,
    icons: &mut crate::icons::Icons,
    out: &str,
    modules: &[String],
    custom_pad: Option<i32>,
) -> i32 {
    let mut dummy = [0u32; 1];
    let mut ui = Ui {
        cv: crate::gfx::Canvas::new(&mut dummy, 1, 1),
        f: fonts,
        ic: icons,
        t: st.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: st.blink,
        tr: crate::i18n::tr,
    };
    let (_, w) = island_layout(&mut ui, st, out, modules, custom_pad);
    if w > 0 { w } else { H + SHADE }
}

/// 1D horizontal non-overlap solver: keeps every island on the EXACT same row (`y`),
/// close to its original X, with crisp spacing and zero vertical drop to a lower row.
fn resolve_row_overlaps(items: &mut [(u32, i32, i32)], min_x: i32, max_x: i32, gap: i32) {
    if items.is_empty() {
        return;
    }
    items.sort_by_key(|a| a.1);
    for it in items.iter_mut() {
        it.1 = it.1.clamp(min_x, (max_x - it.2).max(min_x));
    }
    for i in 1..items.len() {
        let min_next = items[i - 1].1 + items[i - 1].2 + gap;
        if items[i].1 < min_next {
            items[i].1 = min_next;
        }
    }
    if let Some(last) = items.last_mut() {
        if last.1 + last.2 > max_x {
            last.1 = (max_x - last.2).max(min_x);
        }
    }
    for i in (0..items.len().saturating_sub(1)).rev() {
        let max_prev = items[i + 1].1 - gap - items[i].2;
        if items[i].1 > max_prev {
            items[i].1 = max_prev;
        }
    }
    if let Some(first) = items.first_mut() {
        if first.1 < min_x {
            first.1 = min_x;
        }
    }
    for i in 1..items.len() {
        let min_next = items[i - 1].1 + items[i - 1].2 + gap;
        if items[i].1 < min_next {
            items[i].1 = min_next.min((max_x - items[i].2).max(min_x));
        }
    }
}

/// Render a floating/grouped bar island with full bar module interactivity.
pub fn draw_island(ui: &mut Ui, st: &State, out: &str, iid: u32, w: i32, _h: i32) {
    if !islands_enabled(&st.set) {
        return;
    }
    let Some(island) = st.set.bar_islands.iter().find(|b| b.id == iid) else {
        return;
    };
    let t = ui.t;
    let gap = st.set.num("bar_gap").max(6);
    let pad = island_pad_for(&st.set, &island.modules, island.pad);

    let (widths, want_w) = island_layout(ui, st, out, &island.modules, island.pad);
    if widths.is_empty() {
        ISLAND_EMPTY.with(|s| {
            s.borrow_mut().insert(iid);
        });
        return;
    }
    ISLAND_EMPTY.with(|s| {
        s.borrow_mut().remove(&iid);
    });

    if (want_w - w).abs() > 1 {
        ISLAND_WANT_W.with(|map| {
            map.borrow_mut().insert(iid, want_w);
        });
    }

    // Evaluate active split / merge / glide animation for this island
    let anim_on = st.set.animations && !st.set.lite;
    let mut split_alpha = 1.0_f32;
    let mut glow_k = 0.0_f32;
    let mut merge_wash = 0.0_f32;
    let mut join_slide_px = 0_i32;
    let mut join_alpha = 1.0_f32;
    let mut joined_mods: Vec<String> = Vec::new();

    if anim_on {
        let step = ISLAND_ANIMS.with(|m| {
            let mut map = m.borrow_mut();
            let Some(a) = map.get(&iid).cloned() else {
                return None;
            };
            let dur = (a.dur_ms * st.set.anim_speed.clamp(0.4, 2.0)).clamp(70.0, 420.0);
            let p = (a.started.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            let k = island_ease(p);
            let cx = (a.from.0 as f32 + (a.to.0 - a.from.0) as f32 * k).round() as i32;
            let cy = (a.from.1 as f32 + (a.to.1 - a.from.1) as f32 * k).round() as i32;
            let done = p >= 1.0;
            if done {
                map.remove(&iid);
            }
            let pos = if done { a.to } else { (cx, cy) };
            Some((a, k, pos, done))
        });
        if let Some((a, k, pos, done)) = step {
            if a.from != a.to {
                ISLAND_WANT_POS.with(|m| {
                    m.borrow_mut().insert(iid, pos);
                });
            }
            if !done {
                ui.anim = true;
            }
            let rem = (1.0 - k).clamp(0.0, 1.0);
            match a.kind {
                IslandAnimKind::Split => {
                    split_alpha = (0.52 + 0.48 * k).clamp(0.0, 1.0);
                    glow_k = rem * 0.85;
                }
                IslandAnimKind::Merge => {
                    glow_k = rem;
                    merge_wash = rem * 0.14;
                    if !a.joined_mods.is_empty() {
                        join_slide_px = (rem * 14.0).round() as i32 * a.join_dir;
                        join_alpha = (0.35 + 0.65 * k).clamp(0.0, 1.0);
                        joined_mods = a.joined_mods;
                    }
                }
                IslandAnimKind::Slide => {}
            }
        }
    } else {
        clear_island_anim(iid);
    }

    let pw = (w - SHADE).max(20);
    let box_r = R::new(0, 0, pw, H);
    let merge_lit = st.editing && ISLAND_MERGE_TARGET.with(|c| c.get()) == Some(iid);
    let base_border = if st.editing { t.red } else { t.border };
    let border = if merge_lit {
        t.ember
    } else if glow_k > 0.01 {
        base_border.lerp(t.ember, glow_k)
    } else {
        base_border
    };
    let prev_op = ui.cv.opacity;
    ui.cv.opacity = prev_op * split_alpha;
    ui.cv.pxbox(box_r, &BoxStyle::new(t.glass_panel(), border).shadow(SHADE));
    if merge_wash > 0.005 {
        ui.cv.fill(R::new(1, 1, (pw - 2).max(0), (H - 2).max(0)), t.ember.alpha(merge_wash));
    }
    if merge_lit {
        ui.cv.outline(box_r, t.ember, 2);
    }
    if st.editing {
        ui.zone(box_r, Act::BarIslandDrag(iid), Cur::Grab);
    } else {
        ui.zone(box_r, Act::BarBg, Cur::Default);
    }

    ui.cv.push_clip(R::new(1, 0, (pw - 2).max(0), H));
    let content_w: i32 = widths.iter().map(|(_, mw)| *mw).sum::<i32>()
        + gap * (widths.len().saturating_sub(1) as i32);
    let mut x = ((pw - content_w) / 2).max(pad);
    let grouped = widths.len() > 1;
    let mod_base_op = ui.cv.opacity;
    for (idx, (m, mw)) in widths.into_iter().enumerate() {
        if idx > 0 {
            x += gap;
        }
        let is_joined = !joined_mods.is_empty() && joined_mods.iter().any(|jm| jm == m);
        let dx = if is_joined { join_slide_px } else { 0 };
        if is_joined {
            ui.cv.opacity = mod_base_op * join_alpha;
        }
        if m == "tasks" {
            let tw = tasks_width(st, out, mw);
            if tw > 0 {
                tasks(ui, st, out, R::new(x + dx, 0, mw, H - 1));
            } else if st.editing {
                ui.cv.text_center(ui.f, PX, R::new(x + dx, 0, mw, H), "tasks", t.text_dim);
            }
        } else {
            let drawn_w = module(ui, st, out, m, x + dx, false);
            if drawn_w == 0 && st.editing {
                ui.cv.text_center(ui.f, PX, R::new(x + dx, 0, mw, H), m, t.text_dim);
            }
        }
        if is_joined {
            ui.cv.opacity = mod_base_op;
        }
        if st.editing {
            let mr = R::new(x, 1, mw, (H - 3).max(8));
            if grouped && ui.hover(mr) {
                ui.cv.rounded_outline(mr, 3, 1, t.ember);
            }
            ui.zone(mr, Act::BarIslandMod(iid, m.clone()), Cur::Grab);
        }
        x += mw;
    }
    ui.cv.pop_clip();
    ui.cv.opacity = prev_op;
}

impl App {
    fn bar_island_row_y(&self, out: &str) -> i32 {
        let (_, oh) = self.output_size(out);
        let m = self.st.set.num("bar_margin").max(4);
        if low(&self.st.set) {
            (oh - m - H - SHADE).max(0)
        } else {
            m
        }
    }

    fn resolve_islands_on_row(&mut self, out: &str, row_y: i32) {
        let (ow, _) = self.output_size(out);
        let (_, side, _) = geo(&self.st.set, ow);
        let edge_pad = side.max(4);
        let max_x = (ow - edge_pad).max(120);
        let mut row_items: Vec<(u32, i32, i32)> = Vec::new();
        let snap_list: Vec<(u32, i32, Vec<String>, Option<i32>)> = self
            .st
            .set
            .bar_islands
            .iter()
            .filter(|b| (b.y - row_y).abs() <= H / 2)
            .map(|b| (b.id, b.x, b.modules.clone(), b.pad))
            .collect();
        for (id, x, mods, pad) in snap_list {
            let w = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, out, &mods, pad);
            row_items.push((id, x, w));
        }
        let before_pos: std::collections::HashMap<u32, (i32, i32)> = self
            .st
            .set
            .bar_islands
            .iter()
            .filter(|b| (b.y - row_y).abs() <= H / 2)
            .map(|b| (b.id, island_current_pos(b.id, (b.x, b.y), self.st.set.anim_speed)))
            .collect();
        resolve_row_overlaps(&mut row_items, edge_pad, max_x, self.st.set.num("bar_island_gap"));
        let anim_on = self.st.set.animations && !self.st.set.lite;
        for (id, nx, _) in row_items {
            if let Some(b) = self.st.set.bar_island_mut(id) {
                let by = b.y;
                b.x = nx;
                if anim_on {
                    let from = before_pos.get(&id).copied().unwrap_or((nx, by));
                    ISLAND_ANIMS.with(|m| {
                        let mut map = m.borrow_mut();
                        if let Some(existing) = map.get_mut(&id) {
                            existing.to = (nx, by);
                        } else if (from.0 - nx).abs() >= 2 {
                            map.insert(
                                id,
                                IslandAnim {
                                    from,
                                    to: (nx, by),
                                    started: std::time::Instant::now(),
                                    dur_ms: 195.0,
                                    kind: IslandAnimKind::Slide,
                                    joined_mods: vec![],
                                    join_dir: 0,
                                },
                            );
                        }
                    });
                }
            }
        }
    }

    pub fn sync_bar_islands(&mut self) {
        use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
        use smithay_client_toolkit::shell::WaylandSurface;
        let out = self.focus_out();
        if out.is_empty() {
            return;
        }
        let want: Vec<crate::config::BarIsland> =
            if !islands_enabled(&self.st.set) || self.st.bar_hidden || self.st.locked {
                vec![]
            } else {
                self.st
                    .set
                    .bar_islands
                    .iter()
                    .filter(|b| !b.modules.is_empty())
                    .cloned()
                    .collect()
            };
        let have: Vec<(u32, u32)> = self
            .surfs
            .iter()
            .filter_map(|(sid, s)| {
                if let SKind::BarIsland(id) = s.kind {
                    if !s.closing { Some((*sid, id)) } else { None }
                } else {
                    None
                }
            })
            .collect();
        for (sid, id) in &have {
            if !want.iter().any(|b| b.id == *id) {
                self.destroy(*sid);
            }
        }
        let (ow, oh) = self.output_size(&out);
        let ih = H + SHADE;
        for b in want {
            let ww = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &b.modules, b.pad)
                .clamp(28, (ow - 8).max(28));
            let x = b.x.clamp(0, (ow - ww).max(0));
            let y = b.y.clamp(0, (oh - ih).max(0));
            let sid = have.iter().find(|(_, id)| *id == b.id).map(|(s, _)| *s);
            match sid {
                None => {
                    let (sx, sy) = if self.st.set.animations && !self.st.set.lite {
                        let p = island_spawn_pos(b.id, (x, y));
                        (p.0.clamp(0, (ow - ww).max(0)), p.1.clamp(0, (oh - ih).max(0)))
                    } else {
                        (x, y)
                    };
                    let s = self.mk(
                        SKind::BarIsland(b.id),
                        &out,
                        Layer::Top,
                        "yami-bar-island",
                        Anchor::TOP | Anchor::LEFT,
                        (ww, ih),
                        (sy, 0, 0, sx),
                        -1,
                        KeyboardInteractivity::None,
                    );
                    if let Some(sf) = self.surfs.get_mut(&s) {
                        sf.margin = (sx, sy);
                        sf.applied = (sx, sy);
                    }
                }
                Some(sid) => {
                    let dragged = self.press.as_ref().map(|p| p.sid == sid && p.moved).unwrap_or(false);
                    let animating = self.st.set.animations && !self.st.set.lite && has_island_pos_anim(b.id);
                    if !dragged && !animating {
                        self.move_surface(sid, x, y);
                    }
                    if let Some(sf) = self.surfs.get_mut(&sid) {
                        if (sf.w - ww).abs() > 1 {
                            sf.layer.set_size(ww as u32, ih as u32);
                        }
                        sf.dirty = true;
                        sf.layer.commit();
                    }
                }
            }
        }
    }

    /// Double-click ONE module on the Main Bar: detaches ONLY that single module into its own
    /// floating island, leaving every other module intact inside the Main Bar.
    pub fn bar_detach_module(&mut self, mod_name: &str, at_x: i32) {
        if !islands_enabled(&self.st.set) || mod_name == "sep" || self.st.set.module_detached(mod_name) {
            return;
        }
        let out = self.focus_out();
        let (ow, _) = self.output_size(&out);
        let (_, side, _) = geo(&self.st.set, ow);
        let row_y = self.bar_island_row_y(&out);
        let mods = vec![mod_name.to_string()];
        let pad_px = island_pad_for(&self.st.set, &mods, None);
        let ww = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &mods, None);

        let min_x = side.max(4);
        let max_x = (ow - side.max(4) - ww).max(min_x);
        let from_x = MAIN_MOD_X
            .with(|m| m.borrow().get(mod_name).copied())
            .map(|(mx, _)| side + mx - pad_px)
            .unwrap_or(at_x - pad_px)
            .clamp(min_x, max_x);

        let id = self.st.set.next_bar_island_id();
        self.st.set.bar_islands.push(crate::config::BarIsland {
            id,
            modules: mods,
            x: from_x,
            y: row_y,
            pad: None,
        });

        // Stay RIGHT ON the exact bar row (`row_y`) — Main Bar dynamically parts around this island!
        if self.st.set.animations && !self.st.set.lite {
            set_island_anim(id, (from_x, row_y), (from_x, row_y), IslandAnimKind::Split, vec![], 0);
        }

        self.resolve_islands_on_row(&out, row_y);
        self.settings_changed();
        self.sync_bar_islands();
        self.dirty(&SKind::Bar);
    }


    /// Adjust a single floating island's horizontal content padding live (via mouse wheel in Edit Desktop).
    pub fn bar_island_step_pad(&mut self, iid: u32, delta: i32) {
        if !islands_enabled(&self.st.set) {
            return;
        }
        let out = self.focus_out();
        let (ow, _) = self.output_size(&out);
        let Some(pos) = self.st.set.bar_islands.iter().position(|b| b.id == iid) else {
            return;
        };
        let mods = self.st.set.bar_islands[pos].modules.clone();
        let cur = island_pad_for(&self.st.set, &mods, self.st.set.bar_islands[pos].pad);
        let next = (cur + delta).clamp(0, 24);
        if next == cur && self.st.set.bar_islands[pos].pad.is_some() {
            return;
        }
        let py = self.st.set.bar_islands[pos].y;
        self.st.set.bar_islands[pos].pad = Some(next);
        let new_w = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &mods, Some(next));
        if let Some(b) = self.st.set.bar_island_mut(iid) {
            b.x = b.x.clamp(0, (ow - new_w).max(0));
        }
        self.resolve_islands_on_row(&out, py);
        self.settings_changed();
        self.sync_bar_islands();
        self.dirty(&SKind::Bar);
    }

    /// Reset a floating island's custom padding back to the default (right-click in Edit Desktop).
    pub fn bar_island_reset_pad(&mut self, iid: u32) {
        if !islands_enabled(&self.st.set) {
            return;
        }
        let Some(pos) = self.st.set.bar_islands.iter().position(|b| b.id == iid) else {
            return;
        };
        if self.st.set.bar_islands[pos].pad.is_none() {
            return;
        }
        let py = self.st.set.bar_islands[pos].y;
        self.st.set.bar_islands[pos].pad = None;
        let out = self.focus_out();
        self.resolve_islands_on_row(&out, py);
        self.settings_changed();
        self.sync_bar_islands();
        self.dirty(&SKind::Bar);
    }

    pub fn bar_island_join_to_main(&mut self, iid: u32) {
        let before = self.st.set.bar_islands.len();
        self.st.set.bar_islands.retain(|b| b.id != iid);
        if self.st.set.bar_islands.len() != before {
            clear_island_anim(iid);
            trigger_main_bar_pulse();
            self.settings_changed();
            self.sync_bar_islands();
            self.dirty(&SKind::Bar);
        }
    }

    /// Double-click a module inside an island:
    /// - Single-module island -> smoothly rejoins it back into the Main Bar.
    /// - Multi-module grouped island -> pops ONLY that ONE clicked module out beside the group on the
    ///   same row, keeping all other modules in the group intact together.
    pub fn bar_island_double_click(&mut self, iid: u32, mod_name: &str) {
        if !islands_enabled(&self.st.set) {
            return;
        }
        let Some(pos) = self.st.set.bar_islands.iter().position(|b| b.id == iid) else {
            return;
        };
        if self.st.set.bar_islands[pos].modules.len() <= 1 {
            self.bar_island_join_to_main(iid);
            return;
        }

        let out = self.focus_out();
        let (ow, oh) = self.output_size(&out);
        let (px, py) = (self.st.set.bar_islands[pos].x, self.st.set.bar_islands[pos].y);
        let old_mods = self.st.set.bar_islands[pos].modules.clone();
        let Some(mi) = old_mods.iter().position(|m| m == mod_name) else {
            return;
        };

        let left_bias = mi == 0;
        self.st.set.bar_islands[pos].modules.retain(|m| m != mod_name);
        let rem_pad = self.st.set.bar_islands[pos].pad;
        let rem_mods = self.st.set.bar_islands[pos].modules.clone();
        let rem_w = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &rem_mods, rem_pad);
        let picked_mods = vec![mod_name.to_string()];
        let picked_w = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &picked_mods, None);
        let gap = self.st.set.num("bar_island_gap");

        let (rem_to_x, picked_from_x, picked_to_x, picked_to_y) = if left_bias {
            // Clicked the leftmost module: pop it on the left, slide remaining group right slightly
            if px + picked_w + gap + rem_w <= ow - 4 {
                (px + picked_w + gap, px, px, py)
            } else if px - gap - picked_w >= 4 {
                (px, px, px - gap - picked_w, py)
            } else {
                let ny = (py + H + SHADE + 8).min((oh - H - SHADE - 4).max(4));
                (px, px, px.clamp(4, (ow - picked_w - 4).max(4)), ny)
            }
        } else {
            // Pop the clicked module to the right of the remaining group (or left if near right edge)
            if px + rem_w + gap + picked_w <= ow - 4 {
                let seam = (px + rem_w - 14).max(px);
                (px, seam, px + rem_w + gap, py)
            } else if px - gap - picked_w >= 4 {
                (px, px, px - gap - picked_w, py)
            } else {
                let ny = (py + H + SHADE + 8).min((oh - H - SHADE - 4).max(4));
                (px, px + rem_w / 2, px.clamp(4, (ow - picked_w - 4).max(4)), ny)
            }
        };

        self.st.set.bar_islands[pos].x = rem_to_x;
        let new_id = self.st.set.next_bar_island_id();
        self.st.set.bar_islands.push(crate::config::BarIsland {
            id: new_id,
            modules: picked_mods,
            x: picked_to_x,
            y: picked_to_y,
            pad: None,
        });

        if self.st.set.animations && !self.st.set.lite {
            set_island_anim(iid, (px, py), (rem_to_x, py), IslandAnimKind::Split, vec![], 0);
            set_island_anim(new_id, (picked_from_x, py), (picked_to_x, picked_to_y), IslandAnimKind::Split, vec![], 0);
        }

        self.resolve_islands_on_row(&out, py);
        if picked_to_y != py {
            self.resolve_islands_on_row(&out, picked_to_y);
        }
        self.settings_changed();
        self.sync_bar_islands();
        self.dirty(&SKind::Bar);
    }

    pub fn bar_island_drag_move(&mut self, sid: u32, iid: u32, start: (i32, i32), dx: f64, dy: f64) {
        clear_island_anim(iid);
        let Some((out, ww, wh)) = self.surfs.get(&sid).map(|s| (s.output.clone(), s.w, s.h)) else {
            return;
        };
        let (ow, oh) = self.output_size(&out);
        let raw_x = (start.0 as f64 + dx).round() as i32;
        let raw_y = (start.1 as f64 + dy).round() as i32;
        let row_y = self.bar_island_row_y(&out);
        let (nx, ny, cross) = if self.mods.shift {
            (raw_x / 2 * 2, raw_y / 2 * 2, (false, false))
        } else {
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let (bars, bars_x) = ([row_y, bt, oh - bb], [bl, ow - br]);
            let others: Vec<R> = self
                .surfs
                .iter()
                .filter(|(k, s)| **k != sid && matches!(s.kind, SKind::BarIsland(_)) && !s.closing && s.output == out)
                .map(|(_, s)| R::new(s.margin.0, s.margin.1, (s.w - SHADE).max(16), H))
                .collect();
            crate::widgets::snap(raw_x, raw_y, (ww - SHADE).max(16), H, ow, oh, &bars, &bars_x, &others)
        };
        let nx = nx.clamp(0, (ow - ww.min(ow)).max(0));
        let ny = ny.clamp(0, (oh - wh.min(oh)).max(0));

        if self.st.snap_cross != cross {
            self.st.snap_cross = cross;
            self.dirty(&SKind::EditGrid);
        }
        if let Some(b) = self.st.set.bar_island_mut(iid) {
            b.x = nx;
            b.y = ny;
        }
        self.move_surface(sid, nx, ny);

        let cur = R::new(nx, ny, (ww - SHADE).max(16), H);
        let merge_target = self.surfs.iter().find_map(|(&osid, s)| {
            if osid == sid || s.closing || s.output != out {
                return None;
            }
            let SKind::BarIsland(oid) = s.kind else { return None };
            let other = R::new(s.margin.0, s.margin.1, (s.w - SHADE).max(16), H);
            let inter = cur.inter(&other);
            (inter.w >= 6 && inter.h >= 6).then_some(oid)
        });
        let prev_t = ISLAND_MERGE_TARGET.with(|c| c.get());
        if prev_t != merge_target {
            set_island_merge_preview(merge_target, false);
            self.dirty(&SKind::Bar);
        } else if (ny - row_y).abs() <= H + 8 || (start.1 - row_y).abs() <= H + 8 {
            // Live-part the Main Bar around the island while dragging along the top bar row
            for bsid in self.find(&SKind::Bar) {
                if let Some(bs) = self.surfs.get_mut(&bsid) {
                    bs.dirty = true;
                }
            }
        }
    }

    pub fn bar_island_drag_end(&mut self, sid: u32, iid: u32) {
        set_island_merge_preview(None, false);
        if self.st.snap_cross != (false, false) {
            self.st.snap_cross = (false, false);
            self.dirty(&SKind::EditGrid);
        }
        let Some((out, x, y, ww)) = self.surfs.get(&sid).map(|s| (s.output.clone(), s.margin.0, s.margin.1, s.w)) else {
            return;
        };
        let cur = R::new(x, y, (ww - SHADE).max(16), H);

        let cur_cx = cur.x + cur.w / 2;
        let target = self.surfs.iter().find_map(|(&osid, s)| {
            if osid == sid || s.closing || s.output != out {
                return None;
            }
            let SKind::BarIsland(oid) = s.kind else { return None };
            let other = R::new(s.margin.0, s.margin.1, (s.w - SHADE).max(16), H);
            let inter = cur.inter(&other);
            if inter.w >= 6 && inter.h >= 6 {
                let prepend = cur_cx < other.x + other.w / 2;
                Some((oid, prepend))
            } else {
                None
            }
        });
        if let Some((oid, prepend)) = target {
            if let Some(src_pos) = self.st.set.bar_islands.iter().position(|b| b.id == iid) {
                clear_island_anim(iid);
                let dst_from = self
                    .st
                    .set
                    .bar_islands
                    .iter()
                    .find(|b| b.id == oid)
                    .map(|b| island_current_pos(oid, (b.x, b.y), self.st.set.anim_speed))
                    .unwrap_or((x, y));
                let src = self.st.set.bar_islands.remove(src_pos);
                let joined = src.modules.clone();
                let (ow, _) = self.output_size(&out);
                let mut dst_y = y;
                let merged_mods = if let Some(dst) = self.st.set.bar_island_mut(oid) {
                    dst_y = dst.y;
                    if prepend {
                        let mut merged = src.modules;
                        for m in dst.modules.drain(..) {
                            if !merged.contains(&m) {
                                merged.push(m);
                            }
                        }
                        dst.modules = merged;
                    } else {
                        for m in src.modules {
                            if !dst.modules.contains(&m) {
                                dst.modules.push(m);
                            }
                        }
                    }
                    Some(dst.modules.clone())
                } else {
                    None
                };
                let mut dst_to = dst_from;
                if let Some(mods_clone) = merged_mods {
                    let dst_pad = self.st.set.bar_islands.iter().find(|b| b.id == oid).and_then(|b| b.pad);
                    let new_w = measure_island_w(&self.st, &mut self.res.fonts, &mut self.res.icons, &out, &mods_clone, dst_pad);
                    if let Some(dst2) = self.st.set.bar_island_mut(oid) {
                        dst2.x = dst2.x.clamp(0, (ow - new_w).max(0));
                        dst_to = (dst2.x, dst2.y);
                    }
                }
                if self.st.set.animations && !self.st.set.lite {
                    set_island_anim(oid, dst_from, dst_to, IslandAnimKind::Merge, joined, if prepend { -1 } else { 1 });
                }
                self.resolve_islands_on_row(&out, dst_y);
                self.settings_changed();
                self.sync_bar_islands();
                self.dirty(&SKind::Bar);
                return;
            }
        }

        self.settings_changed();
        self.dirty(&SKind::Bar);
    }
}
