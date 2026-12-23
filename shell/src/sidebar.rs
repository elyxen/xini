// Full-height right-display attached slide-in Sidebar (`yami-shell msg sidebar` or `sidebar` bar module):
// - Spans the entire display height flush against the right edge (0 px gap), gliding right -> left
//   on open and retracting left -> right into the bezel on close (0% idle CPU at rest).
// - Modular layout with rearrangement & visibility persisted in `Settings` (Settings -> Desktop -> Sidebar).
// - Includes Header (X brand logo, 32px clock, date, battery icon, Settings), 2x2 quick toggles,
//   horizontal drag+wheel Volume & Brightness sliders, 3-way Power Profiles, live System + zero-wakeup
//   GPU cards, auto-collapsing Media player, scrollable Notification Center, and Quick Actions dock
//   (Mic, Caffeine with coffee cup icon, Shot, Lock, Power).

use crate::app::{App, SKind, State};
use crate::clock::{local_now, RU_DAY_FULL, RU_MON};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use zbus::blocking::Proxy;

pub const ALL_MODULES: &[(&str, &str, &str)] = &[
    ("header", "Header", "Logo, clock, date, battery & settings"),
    ("toggles", "Quick Toggles", "Wi-Fi, Bluetooth, Night Light, DND, Mic & Caffeine"),
    ("gamemode", "GPU Mode", "Auto (Hybrid), Intel (0W), or NVIDIA Mode"),
    ("dns", "DNS Switcher", "Auto, Cloudflare, Google & AdGuard (DoT)"),
    ("sliders", "Sliders", "Volume & brightness controls"),
    ("profiles", "Power Profiles", "Saver, Balanced & Performance"),
    ("stats", "System & GPU", "CPU, RAM, Intel iGPU & NVIDIA dGPU"),
    ("usage", "App Usage", "Daily screen time & top used apps"),
    ("gallery", "Gallery", "Custom image showcase on default sidebar"),
    ("media", "Media Player", "Auto-collapsing track & playback"),
    ("notifs", "Notifications", "Scrollable notification history"),
    ("footer", "Tabs & Power", "3 sidebar pages (Main, Zen, Deck) & Power"),
];

pub fn default_module_ids() -> Vec<String> {
    ALL_MODULES.iter().map(|(id, _, _)| (*id).to_string()).collect()
}

/// Normalize configured sidebar module order so every valid module ID appears exactly once.
pub fn ordered_modules(s: &crate::config::Settings) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::with_capacity(ALL_MODULES.len());
    for raw in &s.sidebar_modules {
        if let Some(&(id, _, _)) = ALL_MODULES.iter().find(|(k, _, _)| *k == raw.as_str()) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    for &(id, _, _) in ALL_MODULES {
        if !out.contains(&id) {
            if id == "gallery" {
                let pos = out
                    .iter()
                    .position(|x| matches!(*x, "media" | "notifs" | "footer"))
                    .unwrap_or(out.len());
                out.insert(pos, id);
            } else {
                out.push(id);
            }
        }
    }
    out
}

pub fn module_visible(s: &crate::config::Settings, id: &str) -> bool {
    !s.sidebar_hidden.iter().any(|h| h == id)
}

static CAFFEINE: OnceLock<Mutex<Option<zbus::zvariant::OwnedFd>>> = OnceLock::new();

thread_local! {
    static SIDE_NOTIF_SCROLL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SIDE_LEAVE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

pub fn reset_scroll() {
    SIDE_NOTIF_SCROLL.with(|c| c.set(0));
}

pub fn reset_leave() {
    SIDE_LEAVE.with(|c| c.set(None));
}

#[derive(Clone, Copy)]
struct ControlsDrawer {
    open: bool,
    from: f32,
    t0: Option<Instant>,
}

impl ControlsDrawer {
    const fn closed() -> Self {
        Self { open: false, from: 0.0, t0: None }
    }
}

thread_local! {
    static SIDE_CONTROLS: std::cell::Cell<ControlsDrawer> = const { std::cell::Cell::new(ControlsDrawer::closed()) };
}

fn is_drawer_mod(id: &str) -> bool {
    matches!(id, "toggles" | "sliders" | "profiles" | "stats" | "gamemode" | "dns")
}

fn controls_eval(d: ControlsDrawer, anim_on: bool) -> (f32, bool) {
    let target = if d.open { 1.0 } else { 0.0 };
    if !anim_on {
        return (target, false);
    }
    match d.t0 {
        None => (target, false),
        Some(t0) => {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / 180.0).clamp(0.0, 1.0);
            if p >= 1.0 {
                (target, false)
            } else {
                let ease = 1.0 - (1.0 - p).powi(3);
                (d.from + (target - d.from) * ease, true)
            }
        }
    }
}

pub fn reset_controls() {
    SIDE_CONTROLS.with(|c| c.set(ControlsDrawer::closed()));
    gallery_drag_reset();
}

pub fn toggle_controls() {
    SIDE_CONTROLS.with(|c| {
        let d = c.get();
        let (cur, _) = controls_eval(d, true);
        c.set(ControlsDrawer {
            open: !d.open,
            from: cur,
            t0: Some(Instant::now()),
        });
    });
}

fn controls_state(anim_on: bool) -> (bool, f32, bool) {
    SIDE_CONTROLS.with(|c| {
        let mut d = c.get();
        let (k, anim) = controls_eval(d, anim_on);
        if !anim && d.t0.is_some() {
            d.t0 = None;
            d.from = if d.open { 1.0 } else { 0.0 };
            c.set(d);
        }
        (d.open, k, anim)
    })
}

fn draw_controls_header(ui: &mut Ui, st: &State, b: R, y: i32, open: bool) -> i32 {
    let t = ui.t;
    let r = R::new(b.x, y, b.w, 38);
    let hov = ui.hover(r);

    ui.cv.rounded_fill(r, 4, if hov { t.surface_hi } else { t.surface });
    ui.cv.rounded_outline(
        r,
        4,
        1,
        if open || hov { t.red.alpha(0.75) } else { t.border },
    );

    let mut lx = r.x + 12;
    let lw = ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, r.y, 96, r.h),
        "Controls",
        if open || hov { t.text_hi } else { t.text },
    );
    lx += lw + 10;

    let wifi_on = st.net.wifi_present && st.net.wifi_on;
    ui.cv.icon("wifi", lx, r.cy() - 7, 2, if wifi_on { t.red } else { t.text_faint });
    lx += 20;

    let bt_conn = st.bt.devices.iter().any(|d| d.connected);
    let bt_col = if !st.bt.powered {
        t.text_faint
    } else if bt_conn {
        t.red
    } else {
        t.text_dim
    };
    ui.cv.icon("bt", lx, r.cy() - 7, 2, bt_col);
    lx += 20;

    if st.night.on {
        ui.cv.icon("moon", lx, r.cy() - 7, 2, t.ember);
        lx += 18;
    }
    if st.set.dnd {
        ui.cv.icon("bellx", lx, r.cy() - 7, 2, t.ember);
        lx += 18;
    }
    if caffeine_on() {
        ui.cv.icon("coffee", lx, r.cy() - 7, 2, t.ember);
        lx += 18;
    }
    if st.audio.mic_muted {
        ui.cv.icon("mute", lx, r.cy() - 7, 2, t.ember);
        lx += 18;
    }

    let chev_x = r.right() - 24;
    ui.cv.icon(
        if open { "up" } else { "down" },
        chev_x,
        r.cy() - 7,
        2,
        if open || hov { t.red } else { t.text_dim },
    );

    let mut rx = chev_x - 8;

    // Live GPU Mode pill (always visible at a glance)
    let gmode = st.set.gpu_mode.as_str();
    let awake = crate::games::gpu_is_awake();
    let (gpu_s, gpu_bg, gpu_fg) = if gmode == "nvidia" {
        ("NVIDIA", t.red.alpha(0.22), t.red)
    } else if gmode == "intel" {
        if !awake {
            ("INTEL · 0W", crate::gpuproc::INTEL_BLUE.alpha(0.18), crate::gpuproc::INTEL_BLUE)
        } else {
            ("INTEL · ON", t.ember.alpha(0.20), t.ember)
        }
    } else if !awake {
        ("AUTO · 0W", crate::gpuproc::NVIDIA_GREEN.alpha(0.18), crate::gpuproc::NVIDIA_GREEN)
    } else {
        ("AUTO · NV", crate::gpuproc::NVIDIA_GREEN.alpha(0.22), crate::gpuproc::NVIDIA_GREEN)
    };
    let gpw = ui.f.width(PX, gpu_s) + 12;
    if rx - gpw >= lx + 6 {
        rx -= gpw;
        let gpr = R::new(rx, r.cy() - 11, gpw, 22);
        ui.cv.rounded_fill(gpr, 4, gpu_bg);
        ui.cv.text_center(ui.f, PX, gpr, gpu_s, gpu_fg);
        rx -= 6;
    }

    // Active custom DNS pill (pops up only when DoT DNS override is active)
    let ds = crate::dns::snapshot();
    let dns_badge = if !ds.iface.is_empty() {
        match ds.active.as_str() {
            "cloudflare" => Some(("1.1.1.1", crate::gpuproc::INTEL_BLUE.alpha(0.18), crate::gpuproc::INTEL_BLUE)),
            "google" => Some(("8.8.8.8", crate::gpuproc::INTEL_BLUE.alpha(0.18), crate::gpuproc::INTEL_BLUE)),
            "adguard" => Some(("AdBlock", crate::gpuproc::NVIDIA_GREEN.alpha(0.18), crate::gpuproc::NVIDIA_GREEN)),
            _ => None,
        }
    } else {
        None
    };
    if let Some((dns_s, dns_bg, dns_fg)) = dns_badge {
        let dpw = ui.f.width(PX, dns_s) + 12;
        if rx - dpw >= lx + 6 {
            rx -= dpw;
            let dpr = R::new(rx, r.cy() - 11, dpw, 22);
            ui.cv.rounded_fill(dpr, 4, dns_bg);
            ui.cv.text_center(ui.f, PX, dpr, dns_s, dns_fg);
        }
    }

    ui.zone(r, Act::SideControlsToggle, Cur::Pointer);
    y + 48
}

pub fn notif_wheel(d: i32, total: usize) {
    let max_sc = total.saturating_sub(3);
    SIDE_NOTIF_SCROLL.with(|c| {
        let cur = c.get() as isize + d as isize;
        c.set(cur.clamp(0, max_sc as isize) as usize);
    });
}

fn caffeine_slot() -> &'static Mutex<Option<zbus::zvariant::OwnedFd>> {
    CAFFEINE.get_or_init(|| Mutex::new(None))
}

pub fn caffeine_on() -> bool {
    caffeine_slot().lock().map(|g| g.is_some()).unwrap_or(false)
}

/// Toggle native `logind` idle inhibition (Caffeine) without external tools or background polling.
pub fn toggle_caffeine() -> bool {
    let mut g = caffeine_slot().lock().unwrap();
    if g.is_some() {
        *g = None;
        return false;
    }
    let fd = crate::net::system().and_then(|c| {
        let p = Proxy::new(
            &c,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .ok()?;
        let m = p
            .call_method("Inhibit", &("idle", "yami", "caffeine (sidebar)", "block"))
            .ok()?;
        m.body().deserialize::<zbus::zvariant::OwnedFd>().ok()
    });
    let on = fd.is_some();
    *g = fd;
    on
}

// ── Per-Page Independent Modules + Desktop Marquee + Draggable Left Modules Box ──
pub fn default_page_modules(page: u8) -> Vec<String> {
    match page {
        0 => default_module_ids(),
        _ => vec!["header".into(), "gallery".into(), "footer".into()],
    }
}

pub fn page_modules(s: &crate::config::Settings, page: u8) -> Vec<&'static str> {
    let p = page.min(2) as usize;
    let mut out: Vec<&'static str> = Vec::with_capacity(ALL_MODULES.len());
    for raw in &s.sidebar_page_modules[p] {
        if let Some(&(id, _, _)) = ALL_MODULES.iter().find(|(k, _, _)| *k == raw.as_str()) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    // Keep bottom page tabs reachable so you can never lock yourself out of P1/P2/P3
    if !out.contains(&"footer") {
        out.push("footer");
    }
    out
}

#[derive(Clone, Copy)]
struct DesktopMarquee {
    active: bool,
    sid: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl DesktopMarquee {
    const fn idle() -> Self {
        Self { active: false, sid: 0, x0: 0, y0: 0, x1: 0, y1: 0 }
    }
}

thread_local! {
    static DESK_MARQUEE: std::cell::Cell<DesktopMarquee> = const { std::cell::Cell::new(DesktopMarquee::idle()) };
}

pub fn desktop_marquee_active() -> bool {
    DESK_MARQUEE.with(|c| c.get().active)
}

pub fn desktop_marquee_start(sid: u32, x: i32, y: i32) {
    DESK_MARQUEE.with(|c| {
        c.set(DesktopMarquee { active: true, sid, x0: x, y0: y, x1: x, y1: y });
    });
}

pub fn desktop_marquee_motion(sid: u32, x: i32, y: i32) -> bool {
    DESK_MARQUEE.with(|c| {
        let mut m = c.get();
        if m.active && m.sid == sid {
            m.x1 = x;
            m.y1 = y;
            c.set(m);
            true
        } else {
            false
        }
    })
}

pub fn desktop_marquee_end(sid: u32) -> bool {
    DESK_MARQUEE.with(|c| {
        let m = c.get();
        if m.active && (sid == 0 || m.sid == sid) {
            c.set(DesktopMarquee::idle());
            true
        } else {
            false
        }
    })
}

pub fn draw_desktop_marquee(ui: &mut Ui, _st: &State, _w: i32, _h: i32) {
    let m = DESK_MARQUEE.with(|c| c.get());
    if !m.active {
        return;
    }
    let rx = m.x0.min(m.x1);
    let ry = m.y0.min(m.y1);
    let rw = (m.x1 - m.x0).abs();
    let rh = (m.y1 - m.y0).abs();
    if rw < 4 && rh < 4 {
        return;
    }
    let r = R::new(rx, ry, rw.max(2), rh.max(2));
    let t = ui.t;
    ui.cv.rounded_fill(r, 2, t.red.alpha(0.18));
    ui.cv.rounded_outline(r, 2, 1, t.red.alpha(0.85));
}

pub const EDIT_PALETTE_W: i32 = 260;
pub const EDIT_PALETTE_GAP: i32 = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditDrop {
    Place(&'static str, usize, bool),
    Remove(&'static str),
    Cancel,
}

#[derive(Clone, Copy)]
struct SideEditState {
    open: bool,
    anim_from: f32,
    anim_t0: Option<Instant>,
    anim_cur: f32,
    dragging: bool,
    from_sidebar: bool,
    drag_id: &'static str,
    cursor_x: i32,
    cursor_y: i32,
    sidebar_x: i32,
    sidebar_w: i32,
    drop_idx: usize,
    over_sidebar: bool,
    pal_y: i32,
    pal_drag_base: i32,
    pal_dragging: bool,
    gal_menu_open: bool,
}

impl SideEditState {
    const fn idle() -> Self {
        Self {
            open: false,
            anim_from: 0.0,
            anim_t0: None,
            anim_cur: 0.0,
            dragging: false,
            from_sidebar: false,
            drag_id: "",
            cursor_x: 0,
            cursor_y: 0,
            sidebar_x: 0,
            sidebar_w: 0,
            drop_idx: 0,
            over_sidebar: false,
            pal_y: 48,
            pal_drag_base: 48,
            pal_dragging: false,
            gal_menu_open: false,
        }
    }
}

thread_local! {
    static SIDE_EDIT: std::cell::Cell<SideEditState> = const { std::cell::Cell::new(SideEditState::idle()) };
    static SIDE_SLOTS: std::cell::RefCell<Vec<(&'static str, i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn panel_w(surf_w: i32) -> i32 {
    (surf_w - (EDIT_PALETTE_W + EDIT_PALETTE_GAP)).max(200)
}

pub fn edit_mode() -> bool {
    SIDE_EDIT.with(|c| c.get().open)
}

pub fn edit_anim_k() -> f32 {
    SIDE_EDIT.with(|c| c.get().anim_cur)
}

fn edit_anim_raw(s: SideEditState, anim_on: bool, anim_speed: f32) -> (f32, bool) {
    let target = if s.open { 1.0 } else { 0.0 };
    if !anim_on {
        return (target, false);
    }
    match s.anim_t0 {
        None => (target, false),
        Some(t0) => {
            let base_ms = if s.open { 260.0 } else { 200.0 };
            let dur = (base_ms * anim_speed.clamp(0.4, 2.0)).clamp(100.0, 460.0);
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            if p >= 1.0 {
                (target, false)
            } else {
                let ease = 1.0 - (1.0 - p).powi(3);
                (s.anim_from + (target - s.anim_from) * ease, true)
            }
        }
    }
}

pub fn reset_edit_mode() {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        s.open = false;
        s.anim_from = 0.0;
        s.anim_t0 = None;
        s.anim_cur = 0.0;
        s.dragging = false;
        s.from_sidebar = false;
        s.drag_id = "";
        s.over_sidebar = false;
        s.pal_dragging = false;
        s.gal_menu_open = false;
        c.set(s);
    });
}

pub fn set_edit_mode(on: bool) {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        if s.open != on {
            let (cur, _) = edit_anim_raw(s, true, 1.0);
            s.open = on;
            s.anim_from = cur;
            s.anim_cur = cur;
            s.anim_t0 = Some(Instant::now());
        }
        s.dragging = false;
        s.from_sidebar = false;
        s.drag_id = "";
        s.over_sidebar = false;
        s.pal_dragging = false;
        if !on {
            s.gal_menu_open = false;
        }
        c.set(s);
    });
}

pub fn edit_anim_eval(anim_on: bool, anim_speed: f32) -> (f32, bool) {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        let (k, anim) = edit_anim_raw(s, anim_on, anim_speed);
        s.anim_cur = k;
        if !anim && s.anim_t0.is_some() {
            s.anim_t0 = None;
            s.anim_from = if s.open { 1.0 } else { 0.0 };
        }
        c.set(s);
        (k, anim)
    })
}

pub fn edit_input_rects(w: i32, h: i32) -> Vec<R> {
    let sx = EDIT_PALETTE_W + EDIT_PALETTE_GAP;
    let sw = (w - sx).max(200);
    let mut rects = vec![R::new(sx, 0, sw, h)];
    if edit_mode() {
        let (py, ph) = palette_rect_y_h(h);
        rects.push(R::new(0, py, EDIT_PALETTE_W, ph));
    }
    rects
}

pub fn edit_toggle() -> bool {
    let next = !edit_mode();
    set_edit_mode(next);
    next
}

pub fn edit_is_removing() -> bool {
    SIDE_EDIT.with(|c| {
        let s = c.get();
        s.dragging && s.from_sidebar && !s.over_sidebar && !s.drag_id.is_empty()
    })
}

pub fn gal_menu_open() -> bool {
    SIDE_EDIT.with(|c| c.get().gal_menu_open)
}

pub fn gal_menu_toggle() {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        s.gal_menu_open = !s.gal_menu_open;
        c.set(s);
    });
}

pub fn palette_rect_y_h(total_h: i32) -> (i32, i32) {
    let want = if gal_menu_open() { 676 } else { 496 };
    let ph = want.min((total_h - 32).max(360)).max(360);
    let max_y = (total_h - ph - 16).max(16);
    let y = SIDE_EDIT.with(|c| {
        let mut s = c.get();
        s.pal_y = s.pal_y.clamp(16, max_y);
        c.set(s);
        s.pal_y
    });
    (y, ph)
}

pub fn palette_drag_update(dy: i32) {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        if !s.pal_dragging {
            s.pal_dragging = true;
            s.pal_drag_base = s.pal_y;
        }
        s.pal_y = (s.pal_drag_base + dy).max(16);
        c.set(s);
    });
}

pub fn palette_drag_end() {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        s.pal_dragging = false;
        s.pal_drag_base = s.pal_y;
        c.set(s);
    });
}

pub fn edit_drag_update(id: &'static str, start_x: i32, x: i32, y: i32) {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        if !s.dragging {
            s.from_sidebar = start_x >= s.sidebar_x - 16;
        }
        s.dragging = true;
        s.drag_id = id;
        s.cursor_x = x;
        s.cursor_y = y;
        s.over_sidebar = x >= s.sidebar_x - 16;
        if s.over_sidebar {
            let idx = SIDE_SLOTS.with(|sl| {
                let slots = sl.borrow();
                for (i, &(_, y0, y1)) in slots.iter().enumerate() {
                    if y < (y0 + y1) / 2 {
                        return i;
                    }
                }
                slots.len()
            });
            s.drop_idx = idx;
        }
        c.set(s);
    });
}

pub fn edit_drag_finish() -> EditDrop {
    SIDE_EDIT.with(|c| {
        let mut s = c.get();
        let out = if !s.dragging || s.drag_id.is_empty() {
            EditDrop::Cancel
        } else if s.over_sidebar {
            EditDrop::Place(s.drag_id, s.drop_idx, s.from_sidebar)
        } else if s.from_sidebar {
            EditDrop::Remove(s.drag_id)
        } else {
            EditDrop::Cancel
        };
        s.dragging = false;
        s.from_sidebar = false;
        s.drag_id = "";
        s.over_sidebar = false;
        c.set(s);
        out
    })
}

fn edit_record_slot(id: &'static str, y0: i32, y1: i32) {
    SIDE_SLOTS.with(|sl| sl.borrow_mut().push((id, y0, y1)));
}

/// Draggable floating Left Modules Window shown in Live Edit Mode.
/// Includes an expandable/collapsible Gallery menu directly inside the Gallery module row.
pub fn draw_palette(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let tab = active_tab();
    let page_mods = page_modules(&st.set, tab);
    let edit_st = SIDE_EDIT.with(|c| c.get());
    let removing = edit_st.dragging && edit_st.from_sidebar && !edit_st.over_sidebar;
    let mut y = b.y;

    let title_r = R::new(b.x, y, (b.w - 54).max(80), 24);
    ui.cv.icon("grid", title_r.x + 2, title_r.cy() - 7, 2, t.red);
    let hdr_s = format!("Modules · P{}", tab + 1);
    ui.cv.text_in(ui.f, PX, R::new(title_r.x + 22, title_r.y, title_r.w - 24, title_r.h), &hdr_s, t.text_hi);
    ui.zone(title_r, Act::SidePaletteDrag, Cur::Grab);

    let done_r = R::new(b.right() - 48, y, 48, 24);
    let dhov = ui.hover(done_r);
    ui.cv.rounded_fill(done_r, 4, if dhov { t.ember } else { t.red });
    ui.cv.text_center(ui.f, PX, done_r, "Done", t.on_accent);
    ui.zone(done_r, Act::SideEditToggle, Cur::Pointer);
    y += 28;

    let sub_s = if removing {
        "Drop here to remove from page"
    } else {
        "Drag in to add · Drag back to remove"
    };
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x, y, b.w, 16),
        sub_s,
        if removing { t.ember } else { t.text_dim },
    );
    y += 20;
    ui.cv.fill(R::new(b.x, y, b.w, 1), if removing { t.red } else { t.border.alpha(0.65) });
    y += 8;

    let foot_h = 4;
    let list_bottom = b.bottom() - foot_h;

    for &(id, name, _desc) in ALL_MODULES {
        if id == "footer" {
            continue;
        }
        if y + 32 > list_bottom {
            break;
        }
        let vis = page_mods.contains(&id);
        let is_dragged = edit_st.dragging && edit_st.drag_id == id;
        let is_gal = id == "gallery";
        let r = R::new(b.x, y, b.w, 30);
        let hov = !edit_st.dragging && ui.hover(r);

        let bg = if is_dragged {
            t.red.alpha(0.22)
        } else if hov {
            t.surface_hi
        } else if vis {
            t.surface
        } else {
            t.code_bg.alpha(0.75)
        };
        let bd = if is_dragged || hov || (is_gal && edit_st.gal_menu_open) {
            t.red
        } else if vis {
            t.border
        } else {
            t.border.alpha(0.45)
        };
        ui.cv.rounded_fill(r, 4, bg);
        ui.cv.rounded_outline(r, 4, 1, bd);

        ui.cv.icon("drag", r.x + 7, r.cy() - 7, 2, if hov || is_dragged { t.red } else { t.text_faint });

        // Expand/collapse button on the Gallery module row
        let mut right_x = r.right() - 6;
        let mut chev_r = R::new(0, 0, 0, 0);
        if is_gal {
            chev_r = R::new(right_x - 22, r.cy() - 10, 22, 20);
            let chov = !edit_st.dragging && ui.hover(chev_r);
            ui.cv.rounded_fill(
                chev_r,
                3,
                if edit_st.gal_menu_open {
                    t.red.alpha(0.22)
                } else if chov {
                    t.surface_hi
                } else {
                    t.code_bg.alpha(0.85)
                },
            );
            ui.cv.rounded_outline(
                chev_r,
                3,
                1,
                if edit_st.gal_menu_open || chov { t.red } else { t.border.alpha(0.7) },
            );
            ui.cv.icon(
                if edit_st.gal_menu_open { "down" } else { "right" },
                chev_r.x + 4,
                chev_r.cy() - 7,
                2,
                if edit_st.gal_menu_open || chov { t.red } else { t.text_dim },
            );
            right_x = chev_r.x - 4;
        }

        let badge = if vis { "On" } else { "+ Add" };
        let bw = ui.f.width(PX, badge) + 12;
        let br = R::new(right_x - bw, r.cy() - 9, bw, 18);
        ui.cv.rounded_fill(br, 3, if vis { t.ok.alpha(0.16) } else { t.red.alpha(0.14) });
        ui.cv.text_center(ui.f, PX, br, badge, if vis { t.ok } else { t.red });

        ui.cv.text_in(
            ui.f,
            PX,
            R::new(r.x + 26, r.y, (br.x - r.x - 32).max(40), r.h),
            name,
            if vis || hov { t.text_hi } else { t.text_dim },
        );
        ui.zone(r, Act::SideEditDrag(id), Cur::Grab);
        if is_gal {
            ui.zone(chev_r, Act::SideGalMenuToggle, Cur::Pointer);
        }
        y += 34;

        // Expandable Gallery sub-menu right inside the Gallery module slot
        if is_gal && edit_st.gal_menu_open {
            let slots = gallery_slots_on_page(&st.set, tab);
            let shown = slots.len().min(4);
            let rows_h = if shown == 0 { 22 } else { shown as i32 * 26 };
            let box_h = rows_h + 36;
            if y + box_h <= list_bottom {
                let sub_r = R::new(b.x + 8, y, (b.w - 8).max(120), box_h);
                ui.cv.rounded_fill(sub_r, 4, t.code_bg.alpha(0.88));
                ui.cv.rounded_outline(sub_r, 4, 1, t.red.alpha(0.55));
                let mut sy = sub_r.y + 5;
                if slots.is_empty() {
                    ui.cv.text_in(
                        ui.f,
                        PX,
                        R::new(sub_r.x + 8, sy, sub_r.w - 16, 18),
                        &format!("No galleries on P{}", tab + 1),
                        t.text_dim,
                    );
                    sy += 22;
                } else {
                    for (idx, &slot) in slots.iter().take(4).enumerate() {
                        let cnt = gallery_list(&st.set, slot).len();
                        let fit_on = gallery_fit(&st.set, slot);
                        let row_r = R::new(sub_r.x + 6, sy, sub_r.w - 12, 22);
                        ui.cv.rounded_fill(row_r, 3, t.surface.alpha(0.9));

                        let del_r = R::new(row_r.right() - 22, row_r.y + 1, 20, 20);
                        let dh = ui.hover(del_r);
                        ui.cv.rounded_fill(del_r, 3, if dh { t.blood } else { t.code_bg });
                        ui.cv.icon("trash", del_r.x + 3, del_r.cy() - 7, 2, if dh { t.on_accent } else { t.text_dim });
                        ui.zone(del_r, Act::SideGalDel(slot), Cur::Pointer);

                        let fit_r = R::new(del_r.x - 34, row_r.y + 1, 30, 20);
                        let fh = ui.hover(fit_r);
                        ui.cv.rounded_fill(fit_r, 3, if fh { t.surface_hi } else { t.code_bg });
                        ui.cv.text_center(ui.f, PX, fit_r, if fit_on { "Fit" } else { "Fill" }, if fh { t.red } else { t.text });
                        ui.zone(fit_r, Act::SideGalleryFit(slot), Cur::Pointer);

                        let pic_r = R::new(fit_r.x - 24, row_r.y + 1, 20, 20);
                        let ph = ui.hover(pic_r);
                        ui.cv.rounded_fill(pic_r, 3, if ph { t.red } else { t.code_bg });
                        ui.cv.icon("plus", pic_r.x + 3, pic_r.cy() - 7, 2, if ph { t.on_accent } else { t.text });
                        ui.zone(pic_r, Act::SideGalleryAdd(slot), Cur::Pointer);

                        let lbl = format!("G{} · {}", idx + 1, cnt);
                        ui.cv.text_in(ui.f, PX, R::new(row_r.x + 6, row_r.y, (pic_r.x - row_r.x - 10).max(40), row_r.h), &lbl, t.text_hi);
                        sy += 26;
                    }
                }
                let add_r = R::new(sub_r.x + 6, sy + 2, sub_r.w - 12, 24);
                ui.button(
                    add_r,
                    &format!("Add Gallery to P{}", tab + 1),
                    "plus",
                    Tone::Primary,
                    false,
                    true,
                    Act::SideGalAddPage(tab),
                );
                y += box_h + 6;
            }
        }
    }

}

/// Floating drag ghost pill + live red drop-line inside sidebar (or red Remove pill when undragging).
pub fn draw_drag_ghost(ui: &mut Ui, _st: &State) {
    let es = SIDE_EDIT.with(|c| c.get());
    if !es.dragging || es.drag_id.is_empty() {
        return;
    }
    let t = ui.t;
    let removing = es.from_sidebar && !es.over_sidebar;

    if es.over_sidebar && es.sidebar_w > 40 {
        let drop_y = SIDE_SLOTS.with(|sl| {
            let slots = sl.borrow();
            if slots.is_empty() {
                80
            } else if es.drop_idx < slots.len() {
                slots[es.drop_idx].1 - 3
            } else {
                slots.last().map(|s| s.2 + 2).unwrap_or(80)
            }
        });
        let lx = es.sidebar_x + 4;
        let lw = (es.sidebar_w - 8).max(40);
        ui.cv.rounded_fill(R::new(lx, drop_y, lw, 3), 2, t.red);
        ui.cv.rounded_fill(R::new(lx - 2, drop_y - 3, 8, 9), 4, t.red);
        ui.cv.rounded_fill(R::new(lx + lw - 6, drop_y - 3, 8, 9), 4, t.red);
    }

    let base_name = ALL_MODULES
        .iter()
        .find(|(k, _, _)| *k == es.drag_id)
        .map(|(_, n, _)| *n)
        .unwrap_or(es.drag_id);
    let label = if removing {
        format!("Remove {base_name}")
    } else if es.drag_id == "gallery" && !es.from_sidebar && es.over_sidebar {
        "+ Add Gallery".to_string()
    } else {
        base_name.to_string()
    };
    let gw = (ui.f.width(PX, &label) + 46).clamp(120, 240);
    let gh = 30;
    let gr = R::new(es.cursor_x - gw / 2, es.cursor_y - gh / 2, gw, gh);
    ui.cv.rounded_fill(R::new(gr.x + 2, gr.y + 3, gr.w, gr.h), 4, crate::gfx::C::hex(0x000000).alpha(0.45));
    ui.cv.rounded_fill(gr, 4, if removing { t.blood } else { t.red });
    ui.cv.rounded_outline(gr, 4, 1, t.ember);
    ui.cv.icon(if removing { "trash" } else { "drag" }, gr.x + 8, gr.cy() - 7, 2, t.on_accent);
    ui.cv.text_in(ui.f, PX, R::new(gr.x + 28, gr.y, gr.w - 34, gr.h), &label, t.on_accent);
}

/// Fallback static size when output dimensions are unavailable.
pub fn size(st: &State) -> (i32, i32) {
    let base_w = st.set.sidebar_width.clamp(320, 640);
    (base_w + EDIT_PALETTE_W + EDIT_PALETTE_GAP, 900)
}

/// Full-height attached right-display drawer dimensions using the user's configured width.
pub fn size_for_output(st: &State, ow: i32, oh: i32) -> (i32, i32) {
    let max_w = if ow > 0 {
        (ow * 48 / 100).clamp(380, 640)
    } else {
        640
    };
    let base_w = st.set.sidebar_width.clamp(320, max_w);
    let w = base_w + EDIT_PALETTE_W + EDIT_PALETTE_GAP;
    let h = if oh > 0 { oh } else { 900 };
    (w, h)
}

/// Optional compact bar button (`sidebar` module) for horizontal bars.
pub fn bar(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    if !measure {
        let t = ui.t;
        let r = R::new(x, 0, 26, h - 1);
        let active = ui.hover(r) || st.popup_is("sidebar");
        if active {
            ui.cv.rounded_fill(R::new(x + 2, (h - 22) / 2, 22, 22), 4, t.selection.alpha(0.75));
        }
        ui.cv.icon("menu", x + 6, (h - 15) / 2, 2, if active { t.red } else { t.text_dim });
        ui.zone(r, Act::Popup("sidebar"), Cur::Pointer);
    }
    26
}

/// Optional compact bar button (`sidebar` module) for vertical bars.
pub fn vbar(ui: &mut Ui, st: &State, x: i32, w: i32, y: i32, measure: bool) -> i32 {
    if !measure {
        let t = ui.t;
        let r = R::new(x, y, w, 26);
        let active = ui.hover(r) || st.popup_is("sidebar");
        if active {
            ui.cv.rounded_fill(R::new(x + (w - 22) / 2, y + 2, 22, 22), 4, t.selection.alpha(0.75));
        }
        ui.cv.icon("menu", x + (w - 14) / 2, y + 6, 2, if active { t.red } else { t.text_dim });
        ui.zone(r, Act::Popup("sidebar"), Cur::Pointer);
    }
    26
}

fn draw_toggle_tile(
    ui: &mut Ui,
    r: R,
    icon: &str,
    title: &str,
    sub: &str,
    on: bool,
    enabled: bool,
    act: Act,
    more: Option<Act>,
) {
    let t = ui.t;
    let more_w = if more.is_some() { 30 } else { 0 };
    let main_r = R::new(r.x, r.y, r.w - more_w, r.h);
    let hov = enabled && ui.hover(main_r);

    let bg = if on {
        t.red
    } else if hov {
        t.surface_hi
    } else {
        t.surface
    };
    let bd = if on {
        t.ember
    } else if hov {
        t.red.alpha(0.80)
    } else {
        t.border
    };
    ui.cv.rounded_fill(r, 4, bg);
    ui.cv.rounded_outline(r, 4, 1, bd);

    let fg = if !enabled {
        t.text_faint
    } else if on {
        t.on_accent
    } else {
        t.text_hi
    };
    let sub_fg = if !enabled {
        t.text_faint
    } else if on {
        t.on_accent.alpha(0.82)
    } else {
        t.text_dim
    };

    let ib = R::new(r.x + 10, r.cy() - 15, 30, 30);
    ui.cv.rounded_fill(
        ib,
        4,
        if on {
            t.on_accent.alpha(0.16)
        } else {
            t.code_bg.alpha(0.85)
        },
    );
    ui.cv.icon(
        icon,
        ib.x + 8,
        ib.y + 8,
        2,
        if on {
            t.on_accent
        } else if enabled {
            t.red
        } else {
            t.text_faint
        },
    );

    let tx = ib.right() + 10;
    let tw = (main_r.right() - tx - 6).max(28);
    ui.cv.text_in(ui.f, PX, R::new(tx, r.y + 11, tw, 18), title, fg);
    ui.cv.text_in(ui.f, PX, R::new(tx, r.y + 32, tw, 16), sub, sub_fg);

    if enabled {
        ui.zone(main_r, act, Cur::Pointer);
    }

    if let Some(m_act) = more {
        let mr = R::new(r.right() - more_w, r.y, more_w, r.h);
        let mhov = ui.hover(mr);
        let sep_col = if on { t.on_accent.alpha(0.28) } else { t.border.alpha(0.75) };
        ui.cv.fill(R::new(mr.x, mr.y + 10, 1, mr.h - 20), sep_col);
        if mhov {
            ui.cv.rounded_fill(
                mr.inset(2),
                3,
                if on { t.on_accent.alpha(0.18) } else { t.surface_hi },
            );
        }
        ui.cv.icon(
            "right",
            mr.x + 8,
            mr.cy() - 7,
            2,
            if on {
                t.on_accent
            } else if mhov {
                t.text_hi
            } else {
                t.text_dim
            },
        );
        ui.zone(mr, m_act, Cur::Pointer);
    }
}

fn draw_hslider(ui: &mut Ui, r: R, icon: &str, frac: f32, off: bool, mute_act: Option<Act>, drag_act: Act) {
    let t = ui.t;
    let ir = R::new(r.x, r.y, 32, r.h);
    let ihov = mute_act.is_some() && ui.hover(ir);
    if ihov {
        ui.cv.rounded_fill(ir, 4, t.surface_hi);
    }
    ui.cv.icon(
        icon,
        ir.x + 9,
        ir.cy() - 7,
        2,
        if off { t.text_faint } else if ihov { t.text_hi } else { t.red },
    );
    if let Some(ma) = mute_act {
        ui.zone(ir, ma, Cur::Pointer);
    }

    let pct_w = 46;
    let track = R::new(ir.right() + 8, r.cy() - 5, (r.w - 32 - 8 - pct_w - 10).max(50), 10);
    let hit = R::new(track.x, r.y, track.w, r.h);
    let hov = drag_act != Act::Block && ui.hover(hit);

    ui.cv.rounded_fill(track, 4, t.code_bg);
    ui.cv.rounded_outline(track, 4, 1, if hov { t.red.alpha(0.88) } else { t.border });
    if !off {
        let fw = ((track.w as f32 * frac.clamp(0.0, 1.0)).round() as i32).min(track.w);
        if fw > 0 {
            ui.cv.rounded_fill(R::new(track.x, track.y, fw.max(6).min(track.w), track.h), 4, t.red);
        }
        let kx = (track.x + fw - 4).clamp(track.x, track.right() - 8);
        ui.cv.rounded_fill(R::new(kx, track.y - 3, 8, track.h + 6), 2, if hov { t.text_hi } else { t.ember });
    }

    let pct_txt = if off && drag_act == Act::Block {
        "—".to_string()
    } else if off {
        "MUTE".to_string()
    } else {
        format!("{}%", (frac * 100.0).round() as i32)
    };
    ui.cv.text_right(
        ui.f,
        PX,
        R::new(r.right() - pct_w, r.y, pct_w, r.h),
        &pct_txt,
        if off { t.text_faint } else { t.text },
    );

    if drag_act != Act::Block {
        ui.zone(hit, drag_act, Cur::Pointer);
    }
}

fn draw_mini_bar(ui: &mut Ui, r: R, frac: f32, col: crate::gfx::C) {
    let t = ui.t;
    ui.cv.rounded_fill(r, 2, t.code_bg);
    let fw = ((r.w as f32 * frac.clamp(0.0, 1.0)).round() as i32).min(r.w);
    if fw > 0 {
        ui.cv.rounded_fill(R::new(r.x, r.y, fw.max(3).min(r.w), r.h), 2, col);
    }
}

struct GalleryEntry {
    path: String,
    tw: i32,
    th: i32,
    fit: bool,
    light: bool,
    fx_q: u16,
    fy_q: u16,
    zoom_bps: u16,
    img: Option<std::sync::Arc<crate::gfx::Img>>,
}

struct GalleryPanSrc {
    path: String,
    tw: i32,
    th: i32,
    light: bool,
    img: std::sync::Arc<crate::gfx::Img>,
}

struct GalleryCache {
    dims: std::collections::HashMap<String, Option<(u32, u32)>>,
    entries: Vec<GalleryEntry>,
    in_flight: std::collections::HashSet<(String, i32, i32, bool, bool, u16, u16, u16)>,
    pan_src: Option<GalleryPanSrc>,
}

static GALLERY_CACHE: OnceLock<Mutex<GalleryCache>> = OnceLock::new();
static EMPTY_STRINGS: Vec<String> = Vec::new();

fn gallery_cache() -> &'static Mutex<GalleryCache> {
    GALLERY_CACHE.get_or_init(|| {
        Mutex::new(GalleryCache {
            dims: std::collections::HashMap::new(),
            entries: Vec::with_capacity(32),
            in_flight: std::collections::HashSet::new(),
            pan_src: None,
        })
    })
}

pub fn gallery_list(s: &crate::config::Settings, slot: usize) -> &[String] {
    s.sidebar_galleries
        .get(slot)
        .map(|g| g.images.as_slice())
        .unwrap_or(&EMPTY_STRINGS)
}

pub fn gallery_list_mut(s: &mut crate::config::Settings, slot: usize) -> Option<&mut Vec<String>> {
    s.sidebar_galleries.get_mut(slot).map(|g| &mut g.images)
}

pub fn gallery_idx(s: &crate::config::Settings, slot: usize) -> usize {
    s.sidebar_galleries.get(slot).map(|g| g.idx).unwrap_or(0)
}

pub fn gallery_idx_mut(s: &mut crate::config::Settings, slot: usize) -> Option<&mut usize> {
    s.sidebar_galleries.get_mut(slot).map(|g| &mut g.idx)
}

pub fn gallery_fit(s: &crate::config::Settings, slot: usize) -> bool {
    s.sidebar_galleries.get(slot).map(|g| g.fit).unwrap_or(false)
}

pub fn gallery_fit_mut(s: &mut crate::config::Settings, slot: usize) -> Option<&mut bool> {
    s.sidebar_galleries.get_mut(slot).map(|g| &mut g.fit)
}

#[inline]
fn focus_q(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 1000.0).round() as u16
}

fn gallery_focus_of(st: &State, path: &str) -> (f32, f32) {
    st.set
        .sidebar_gallery_focus
        .get(path)
        .map(|&[fx, fy]| (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0)))
        .unwrap_or((0.50, 0.28))
}

fn gallery_dims(path: &str) -> Option<(u32, u32)> {
    {
        let g = gallery_cache().lock().unwrap();
        if let Some(&d) = g.dims.get(path) {
            return d;
        }
    }
    let dims = image::image_dimensions(path).ok().or_else(|| {
        yami_px::paths::read_capped(std::path::Path::new(path), crate::icons::MAX_FILE)
            .and_then(|bytes| crate::icons::decode(&bytes, crate::icons::MAX_DECODE))
            .map(|d| (d.width(), d.height()))
    });
    let mut g = gallery_cache().lock().unwrap();
    g.dims.insert(path.to_string(), dims);
    dims
}

#[inline]
fn blend_over_rgb(fg: [u8; 4], bg: [u8; 3]) -> [u8; 4] {
    let a = fg[3] as u32;
    if a == 255 {
        return [fg[0], fg[1], fg[2], 255];
    }
    if a == 0 {
        return [bg[0], bg[1], bg[2], 255];
    }
    let inv = 255 - a;
    [
        ((fg[0] as u32 * a + bg[0] as u32 * inv + 127) / 255) as u8,
        ((fg[1] as u32 * a + bg[1] as u32 * inv + 127) / 255) as u8,
        ((fg[2] as u32 * a + bg[2] as u32 * inv + 127) / 255) as u8,
        255,
    ]
}

fn box_blur_rgba(img: &mut image::RgbaImage, radius: i32) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    if w <= 1 || h <= 1 || radius <= 0 {
        return;
    }
    let mut tmp = vec![[0u8; 4]; (w * h) as usize];
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                let x0 = (x - radius).max(0);
                let x1 = (x + radius).min(w - 1);
                for kx in x0..=x1 {
                    let p = img.get_pixel(kx as u32, y as u32).0;
                    r += p[0] as u32;
                    g += p[1] as u32;
                    b += p[2] as u32;
                    n += 1;
                }
                tmp[(y * w + x) as usize] = [(r / n) as u8, (g / n) as u8, (b / n) as u8, 255];
            }
        }
        for y in 0..h {
            let y0 = (y - radius).max(0);
            let y1 = (y + radius).min(h - 1);
            for x in 0..w {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for ky in y0..=y1 {
                    let p = tmp[(ky * w + x) as usize];
                    r += p[0] as u32;
                    g += p[1] as u32;
                    b += p[2] as u32;
                    n += 1;
                }
                img.put_pixel(x as u32, y as u32, image::Rgba([(r / n) as u8, (g / n) as u8, (b / n) as u8, 255]));
            }
        }
    }
}

fn uniform_edge_color(img: &image::RgbaImage, side_margins: bool, veil: [u8; 3]) -> Option<[u8; 3]> {
    let (w, h) = img.dimensions();
    if w < 4 || h < 4 {
        return None;
    }
    let mut samples: Vec<[u8; 3]> = Vec::with_capacity(128);
    if side_margins {
        let step = (h / 48).max(1);
        for y in (0..h).step_by(step as usize) {
            for x in [0, 1, w - 2, w - 1] {
                let p = blend_over_rgb(img.get_pixel(x, y).0, veil);
                samples.push([p[0], p[1], p[2]]);
            }
        }
    } else {
        let step = (w / 48).max(1);
        for x in (0..w).step_by(step as usize) {
            for y in [0, 1, h - 2, h - 1] {
                let p = blend_over_rgb(img.get_pixel(x, y).0, veil);
                samples.push([p[0], p[1], p[2]]);
            }
        }
    }
    if samples.is_empty() {
        return None;
    }
    let n = samples.len() as u64;
    let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
    for &[r, g, b] in &samples {
        sr += r as u64;
        sg += g as u64;
        sb += b as u64;
    }
    let mr = (sr / n) as i32;
    let mg = (sg / n) as i32;
    let mb = (sb / n) as i32;

    let mut mad = 0u64;
    for &[r, g, b] in &samples {
        mad += ((r as i32 - mr).abs() + (g as i32 - mg).abs() + (b as i32 - mb).abs()) as u64;
    }
    let avg_dev = mad as f32 / (n as f32 * 3.0);
    if avg_dev <= 24.0 {
        Some([mr as u8, mg as u8, mb as u8])
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn gallery_bake(
    path: &str,
    tw: i32,
    th: i32,
    fit: bool,
    light: bool,
    fx: f32,
    fy: f32,
    zoom_bps: u16,
) -> Option<(u32, u32, std::sync::Arc<crate::gfx::Img>)> {
    let decoded = yami_px::paths::read_capped(std::path::Path::new(path), crate::icons::MAX_FILE)
        .and_then(|bytes| crate::icons::decode(&bytes, crate::icons::MAX_DECODE))
        .map(|d| d.to_rgba8())?;

    let (sw, sh) = decoded.dimensions();
    let (tw_u, th_u) = (tw.max(1) as u32, th.max(1) as u32);
    let veil: [u8; 3] = if light { [0xf4, 0xf2, 0xec] } else { [0x0c, 0x0d, 0x11] };

    let out = if fit {
        let k_fit = (tw as f32 / sw.max(1) as f32).min(th as f32 / sh.max(1) as f32);
        let fw = ((sw as f32 * k_fit).round() as u32).clamp(1, tw_u);
        let fh = ((sh as f32 * k_fit).round() as u32).clamp(1, th_u);
        let side_margins = fw < tw_u;

        let mut canvas = if let Some(edge_rgb) = uniform_edge_color(&decoded, side_margins, veil) {
            image::RgbaImage::from_pixel(tw_u, th_u, image::Rgba([edge_rgb[0], edge_rgb[1], edge_rgb[2], 255]))
        } else {
            let (cw, ch) = if sw as u64 * th_u as u64 > sh as u64 * tw_u as u64 {
                ((sh as u64 * tw_u as u64 / th_u as u64) as u32, sh)
            } else {
                (sw, (sw as u64 * th_u as u64 / tw_u as u64) as u32)
            };
            let (cw, ch) = (cw.clamp(1, sw.max(1)), ch.clamp(1, sh.max(1)));
            let cx = sw.saturating_sub(cw) / 2;
            let cy = sh.saturating_sub(ch) / 2;
            let crop = image::imageops::crop_imm(&decoded, cx, cy, cw, ch);
            let mut small = image::imageops::resize(&*crop, 48, 48, image::imageops::FilterType::Triangle);
            for p in small.pixels_mut() {
                let flat = blend_over_rgb(p.0, veil);
                p.0 = [
                    ((flat[0] as u32 * 74 + veil[0] as u32 * 26) / 100) as u8,
                    ((flat[1] as u32 * 74 + veil[1] as u32 * 26) / 100) as u8,
                    ((flat[2] as u32 * 74 + veil[2] as u32 * 26) / 100) as u8,
                    255,
                ];
            }
            box_blur_rgba(&mut small, 4);
            image::imageops::resize(&small, tw_u, th_u, image::imageops::FilterType::Triangle)
        };

        let fg = if fw == sw && fh == sh {
            decoded
        } else {
            image::imageops::resize(&decoded, fw, fh, image::imageops::FilterType::Lanczos3)
        };
        let ox = (tw_u - fw) / 2;
        let oy = (th_u - fh) / 2;
        for y in 0..fh {
            for x in 0..fw {
                let fp = fg.get_pixel(x, y).0;
                let bp = canvas.get_pixel(ox + x, oy + y).0;
                canvas.put_pixel(ox + x, oy + y, image::Rgba(blend_over_rgb(fp, [bp[0], bp[1], bp[2]])));
            }
        }
        canvas
    } else {
        let (cw0, ch0) = if sw as u64 * th_u as u64 > sh as u64 * tw_u as u64 {
            ((sh as u64 * tw_u as u64 / th_u as u64) as u32, sh)
        } else {
            (sw, (sw as u64 * th_u as u64 / tw_u as u64) as u32)
        };
        let (cw0, ch0) = (cw0.clamp(1, sw.max(1)), ch0.clamp(1, sh.max(1)));
        let cx0 = ((sw.saturating_sub(cw0) as f32) * fx.clamp(0.0, 1.0)).round() as u32;
        let cy0 = ((sh.saturating_sub(ch0) as f32) * fy.clamp(0.0, 1.0)).round() as u32;

        let zb = zoom_bps.max(1000) as u64;
        let cw = ((cw0 as u64 * 1000) / zb).clamp(1, cw0 as u64) as u32;
        let ch = ((ch0 as u64 * 1000) / zb).clamp(1, ch0 as u64) as u32;
        let cx = (cx0 + cw0.saturating_sub(cw) / 2).min(sw.saturating_sub(cw));
        let cy = (cy0 + ch0.saturating_sub(ch) / 2).min(sh.saturating_sub(ch));

        let crop = image::imageops::crop_imm(&decoded, cx, cy, cw, ch);
        let mut canvas = image::imageops::resize(&*crop, tw_u, th_u, image::imageops::FilterType::Lanczos3);
        for p in canvas.pixels_mut() {
            if p.0[3] < 255 {
                p.0 = blend_over_rgb(p.0, veil);
            }
        }
        canvas
    };

    Some((sw, sh, std::sync::Arc::new(crate::icons::from_rgba(&out))))
}

fn gallery_pan_image(path: &str, tw: i32, th: i32, light: bool) -> Option<std::sync::Arc<crate::gfx::Img>> {
    let tw = tw.max(1);
    let th = th.max(1);
    {
        let g = gallery_cache().lock().unwrap();
        if let Some(ref ps) = g.pan_src {
            if ps.path == path && ps.tw == tw && ps.th == th && ps.light == light {
                return Some(ps.img.clone());
            }
        }
    }
    let decoded = yami_px::paths::read_capped(std::path::Path::new(path), crate::icons::MAX_FILE)
        .and_then(|bytes| crate::icons::decode(&bytes, crate::icons::MAX_DECODE))
        .map(|d| d.to_rgba8())?;
    let (sw, sh) = decoded.dimensions();
    let scale = (tw as f32 / sw.max(1) as f32).max(th as f32 / sh.max(1) as f32);
    let pw = ((sw as f32 * scale).round() as u32).max(tw as u32);
    let ph = ((sh as f32 * scale).round() as u32).max(th as u32);
    let veil: [u8; 3] = if light { [0xf4, 0xf2, 0xec] } else { [0x0c, 0x0d, 0x11] };
    let mut canvas = if pw == sw && ph == sh {
        decoded
    } else {
        image::imageops::resize(&decoded, pw, ph, image::imageops::FilterType::Lanczos3)
    };
    for p in canvas.pixels_mut() {
        if p.0[3] < 255 {
            p.0 = blend_over_rgb(p.0, veil);
        }
    }
    let img = std::sync::Arc::new(crate::icons::from_rgba(&canvas));
    let mut g = gallery_cache().lock().unwrap();
    g.dims.insert(path.to_string(), Some((sw, sh)));
    g.pan_src = Some(GalleryPanSrc {
        path: path.to_string(),
        tw,
        th,
        light,
        img: img.clone(),
    });
    Some(img)
}

#[derive(Clone, Copy)]
struct GallerySlide {
    active: bool,
    ox: i32,
    anim_from: i32,
    anim_t0: Option<Instant>,
    last_idx: usize,
    h_init: bool,
    h_from: i32,
    h_cur: i32,
    h_t0: Option<Instant>,
    hov_on: bool,
    hov_from: f32,
    hov_cur: f32,
    hov_t0: Option<Instant>,
    adjusting: bool,
    pan_active: bool,
    pan_start: (f32, f32),
    pan_cur: (f32, f32),
}

impl GallerySlide {
    const fn idle() -> Self {
        Self {
            active: false,
            ox: 0,
            anim_from: 0,
            anim_t0: None,
            last_idx: 0,
            h_init: false,
            h_from: 0,
            h_cur: 0,
            h_t0: None,
            hov_on: false,
            hov_from: 0.0,
            hov_cur: 0.0,
            hov_t0: None,
            adjusting: false,
            pan_active: false,
            pan_start: (0.50, 0.28),
            pan_cur: (0.50, 0.28),
        }
    }
}

thread_local! {
    static SIDE_TAB: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static SIDE_PAGE_SCROLL: std::cell::Cell<[i32; 3]> = const { std::cell::Cell::new([0, 0, 0]) };
    static SIDE_PAGE_MAX: std::cell::Cell<[i32; 3]> = const { std::cell::Cell::new([0, 0, 0]) };
    static GALLERY_SLIDES: std::cell::RefCell<Vec<GallerySlide>> = const { std::cell::RefCell::new(Vec::new()) };
    static GALLERY_PAN_PATHS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn ensure_slide<'a>(v: &'a mut Vec<GallerySlide>, slot: usize) -> &'a mut GallerySlide {
    if v.len() <= slot {
        v.resize(slot + 1, GallerySlide::idle());
    }
    &mut v[slot]
}

fn ensure_pan_path<'a>(v: &'a mut Vec<String>, slot: usize) -> &'a mut String {
    if v.len() <= slot {
        v.resize(slot + 1, String::new());
    }
    &mut v[slot]
}

pub fn active_tab() -> u8 {
    SIDE_TAB.with(|c| c.get().min(2))
}

pub fn set_tab(tab: u8) {
    SIDE_TAB.with(|c| c.set(tab.min(2)));
    gallery_drag_reset();
}

pub fn page_is_scrollable() -> bool {
    let t = active_tab() as usize;
    SIDE_PAGE_MAX.with(|c| c.get()[t] > 0)
}

pub fn page_wheel(d: i32) {
    let t = active_tab() as usize;
    let max_sc = SIDE_PAGE_MAX.with(|c| c.get()[t]).max(0);
    SIDE_PAGE_SCROLL.with(|c| {
        let mut arr = c.get();
        arr[t] = (arr[t] + d * 48).clamp(0, max_sc);
        c.set(arr);
    });
}

fn page_scroll_get(tab: u8, max_sc: i32) -> i32 {
    let t = tab.min(2) as usize;
    let max_sc = max_sc.max(0);
    SIDE_PAGE_MAX.with(|c| {
        let mut arr = c.get();
        arr[t] = max_sc;
        c.set(arr);
    });
    SIDE_PAGE_SCROLL.with(|c| {
        let mut arr = c.get();
        let clamped = arr[t].clamp(0, max_sc);
        arr[t] = clamped;
        c.set(arr);
        clamped
    })
}

pub fn gallery_is_adjusting(slot: usize) -> bool {
    GALLERY_SLIDES.with(|c| c.borrow().get(slot).map(|s| s.adjusting).unwrap_or(false))
}

pub fn gallery_set_adjusting(slot: usize, on: bool) {
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        if on {
            ensure_slide(&mut v, slot);
        }
        for (k, s) in v.iter_mut().enumerate() {
            s.adjusting = on && k == slot;
            s.pan_active = false;
            s.active = false;
            s.ox = 0;
            s.anim_t0 = None;
        }
    });
    if !on {
        GALLERY_PAN_PATHS.with(|p| {
            for s in p.borrow_mut().iter_mut() {
                s.clear();
            }
        });
        if let Ok(mut g) = gallery_cache().lock() {
            g.pan_src = None;
        }
    }
}

pub fn gallery_drag_reset() {
    GALLERY_SLIDES.with(|c| {
        for s in c.borrow_mut().iter_mut() {
            s.active = false;
            s.ox = 0;
            s.anim_from = 0;
            s.anim_t0 = None;
            s.hov_on = false;
            s.hov_from = 0.0;
            s.hov_cur = 0.0;
            s.hov_t0 = None;
            s.adjusting = false;
            s.pan_active = false;
        }
    });
    GALLERY_PAN_PATHS.with(|p| {
        for s in p.borrow_mut().iter_mut() {
            s.clear();
        }
    });
    SIDE_PAGE_SCROLL.with(|c| c.set([0, 0, 0]));
}

pub fn gallery_clear_slide_states() {
    GALLERY_SLIDES.with(|c| c.borrow_mut().clear());
    GALLERY_PAN_PATHS.with(|p| p.borrow_mut().clear());
}

pub fn gallery_pan_update(slot: usize, path: &str, dx: f64, dy: f64, inner_w: i32, inner_h: i32, saved: (f32, f32)) {
    let inner_w = inner_w.max(1);
    let inner_h = inner_h.max(1);
    let (max_ox, max_oy) = if let Some((sw, sh)) = gallery_dims(path) {
        let scale = (inner_w as f32 / sw.max(1) as f32).max(inner_h as f32 / sh.max(1) as f32);
        let pw = ((sw as f32 * scale).round() as i32).max(inner_w);
        let ph = ((sh as f32 * scale).round() as i32).max(inner_h);
        ((pw - inner_w).max(0), (ph - inner_h).max(0))
    } else {
        (0, 0)
    };
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        if !s.pan_active {
            s.pan_active = true;
            s.pan_start = (saved.0.clamp(0.0, 1.0), saved.1.clamp(0.0, 1.0));
            GALLERY_PAN_PATHS.with(|p| *ensure_pan_path(&mut p.borrow_mut(), slot) = path.to_string());
        }
        let fx = if max_ox > 0 {
            (s.pan_start.0 - dx as f32 / max_ox as f32).clamp(0.0, 1.0)
        } else {
            s.pan_start.0
        };
        let fy = if max_oy > 0 {
            (s.pan_start.1 - dy as f32 / max_oy as f32).clamp(0.0, 1.0)
        } else {
            s.pan_start.1
        };
        s.pan_cur = (fx, fy);
    });
}

pub fn gallery_pan_finish(slot: usize) -> Option<(String, [f32; 2])> {
    let mut out = None;
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        if let Some(s) = v.get_mut(slot) {
            if s.pan_active {
                s.pan_active = false;
                let cur = s.pan_cur;
                let path = GALLERY_PAN_PATHS.with(|p| p.borrow().get(slot).cloned().unwrap_or_default());
                if !path.is_empty() {
                    out = Some((path, [cur.0, cur.1]));
                }
            }
        }
    });
    out
}

fn gallery_live_focus(slot: usize, path: &str, saved: (f32, f32)) -> (f32, f32, bool) {
    GALLERY_SLIDES.with(|c| {
        if let Some(s) = c.borrow().get(slot) {
            if s.pan_active {
                let same = GALLERY_PAN_PATHS.with(|p| p.borrow().get(slot).map(String::as_str) == Some(path));
                if same {
                    return (s.pan_cur.0, s.pan_cur.1, true);
                }
            }
        }
        (saved.0, saved.1, false)
    })
}

fn gallery_hover_k(slot: usize, hov: bool, anim_on: bool) -> (f32, bool) {
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        let target = if hov { 1.0 } else { 0.0 };
        if s.hov_on != hov {
            s.hov_on = hov;
            if anim_on {
                s.hov_from = s.hov_cur;
                s.hov_t0 = Some(Instant::now());
            } else {
                s.hov_cur = target;
                s.hov_from = target;
                s.hov_t0 = None;
            }
        }
        if let Some(t0) = s.hov_t0 {
            if !anim_on {
                s.hov_cur = target;
                s.hov_t0 = None;
                (target, false)
            } else {
                let p = (t0.elapsed().as_secs_f32() * 1000.0 / 180.0).clamp(0.0, 1.0);
                if p >= 1.0 {
                    s.hov_cur = target;
                    s.hov_t0 = None;
                    (target, false)
                } else {
                    let ease = 1.0 - (1.0 - p).powi(3);
                    let cur = s.hov_from + (target - s.hov_from) * ease;
                    s.hov_cur = cur;
                    (cur, true)
                }
            }
        } else {
            s.hov_cur = target;
            (target, false)
        }
    })
}

pub fn gallery_drag_update(slot: usize, dx: f64, w: i32) {
    let lim = w.max(120);
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        s.active = true;
        s.anim_t0 = None;
        s.ox = (dx.round() as i32).clamp(-lim, lim);
    });
}

pub fn gallery_drag_finish(slot: usize, w: i32, len: usize) -> i32 {
    let span = w.max(120) + 8;
    let thresh = ((w as f32) * 0.16).round().clamp(36.0, 90.0) as i32;
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        let ox = s.ox;
        s.active = false;
        s.ox = 0;
        if len > 1 && ox <= -thresh {
            s.anim_from = ox + span;
            s.anim_t0 = Some(Instant::now());
            1
        } else if len > 1 && ox >= thresh {
            s.anim_from = ox - span;
            s.anim_t0 = Some(Instant::now());
            -1
        } else if ox != 0 {
            s.anim_from = ox;
            s.anim_t0 = Some(Instant::now());
            0
        } else {
            0
        }
    })
}

fn gallery_slide_offset(slot: usize, anim_on: bool) -> (i32, bool, bool) {
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        if s.active {
            return (s.ox, true, false);
        }
        if let Some(t0) = s.anim_t0 {
            if !anim_on {
                s.anim_t0 = None;
                s.anim_from = 0;
                (0, false, false)
            } else {
                let p = (t0.elapsed().as_secs_f32() * 1000.0 / 180.0).clamp(0.0, 1.0);
                if p >= 1.0 {
                    s.anim_t0 = None;
                    s.anim_from = 0;
                    (0, false, false)
                } else {
                    let ease = 1.0 - (1.0 - p).powi(3);
                    let cur = ((s.anim_from as f32) * (1.0 - ease)).round() as i32;
                    (cur, false, true)
                }
            }
        } else {
            (0, false, false)
        }
    })
}

fn gallery_morph_slot_h(slot: usize, idx: usize, target_slot: i32, anim_on: bool) -> (i32, bool) {
    GALLERY_SLIDES.with(|c| {
        let mut v = c.borrow_mut();
        let s = ensure_slide(&mut v, slot);
        if !s.h_init {
            s.h_init = true;
            s.last_idx = idx;
            s.h_cur = target_slot;
            s.h_from = target_slot;
            s.h_t0 = None;
            return (target_slot, false);
        }
        if s.last_idx != idx {
            s.last_idx = idx;
            if anim_on && (s.h_cur - target_slot).abs() >= 2 {
                s.h_from = s.h_cur;
                s.h_t0 = Some(Instant::now());
            } else {
                s.h_cur = target_slot;
                s.h_t0 = None;
            }
        }
        if let Some(t0) = s.h_t0 {
            if !anim_on {
                s.h_cur = target_slot;
                s.h_t0 = None;
                (target_slot, false)
            } else {
                let p = (t0.elapsed().as_secs_f32() * 1000.0 / 180.0).clamp(0.0, 1.0);
                if p >= 1.0 {
                    s.h_cur = target_slot;
                    s.h_t0 = None;
                    (target_slot, false)
                } else {
                    let ease = 1.0 - (1.0 - p).powi(3);
                    let cur = (s.h_from as f32 + (target_slot - s.h_from) as f32 * ease).round() as i32;
                    s.h_cur = cur;
                    (cur, true)
                }
            }
        } else {
            s.h_cur = target_slot;
            (target_slot, false)
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn gallery_store_entry(
    g: &mut GalleryCache,
    path: String,
    tw: i32,
    th: i32,
    fit: bool,
    light: bool,
    fx_q: u16,
    fy_q: u16,
    zoom_bps: u16,
    img: Option<std::sync::Arc<crate::gfx::Img>>,
) {
    g.entries.retain(|e| {
        !(e.path == path
            && e.tw == tw
            && e.th == th
            && e.fit == fit
            && e.light == light
            && e.fx_q == fx_q
            && e.fy_q == fy_q
            && e.zoom_bps == zoom_bps)
    });
    g.entries.push(GalleryEntry {
        path,
        tw,
        th,
        fit,
        light,
        fx_q,
        fy_q,
        zoom_bps,
        img,
    });
    if g.entries.len() > 32 {
        g.entries.remove(0);
    }
}

fn gallery_prewarm(st: &State, slot: usize, idx: usize, tw: i32, th: i32, fit: bool, light: bool) {
    let paths = gallery_list(&st.set, slot);
    let len = paths.len();
    if len <= 1 || tw <= 1 || th <= 1 {
        return;
    }
    let mut cands = vec![(idx + 1) % len];
    let prev = (idx + len - 1) % len;
    if prev != cands[0] {
        cands.push(prev);
    }
    let mut todo: Vec<(String, f32, f32, u16, u16)> = Vec::with_capacity(2);
    {
        let mut g = gallery_cache().lock().unwrap();
        for ni in cands {
            let p = &paths[ni];
            let (fx, fy) = gallery_focus_of(st, p);
            let (fx_q, fy_q) = (focus_q(fx), focus_q(fy));
            let key = (p.clone(), tw, th, fit, light, fx_q, fy_q, 1000);
            let cached = g.entries.iter().any(|e| {
                e.path == *p
                    && e.tw == tw
                    && e.th == th
                    && e.fit == fit
                    && e.light == light
                    && e.fx_q == fx_q
                    && e.fy_q == fy_q
                    && e.zoom_bps == 1000
            });
            if !cached && !g.in_flight.contains(&key) {
                g.in_flight.insert(key);
                todo.push((p.clone(), fx, fy, fx_q, fy_q));
            }
        }
    }
    if todo.is_empty() {
        return;
    }
    let _ = std::thread::spawn(move || {
        for (p, fx, fy, fx_q, fy_q) in todo {
            let baked = gallery_bake(&p, tw, th, fit, light, fx, fy, 1000);
            let mut g = gallery_cache().lock().unwrap();
            g.in_flight.remove(&(p.clone(), tw, th, fit, light, fx_q, fy_q, 1000));
            match baked {
                Some((sw, sh, img)) => {
                    g.dims.insert(p.clone(), Some((sw, sh)));
                    gallery_store_entry(&mut g, p, tw, th, fit, light, fx_q, fy_q, 1000, Some(img));
                }
                None => {
                    gallery_store_entry(&mut g, p, tw, th, fit, light, fx_q, fy_q, 1000, None);
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn gallery_render(
    path: &str,
    tw: i32,
    th: i32,
    fit: bool,
    light: bool,
    fx: f32,
    fy: f32,
    zoom_bps: u16,
    non_blocking: bool,
) -> (Option<std::sync::Arc<crate::gfx::Img>>, bool, bool) {
    let tw = tw.max(1);
    let th = th.max(1);
    let (fx_q, fy_q) = (focus_q(fx), focus_q(fy));
    {
        let mut g = gallery_cache().lock().unwrap();
        if let Some(e) = g.entries.iter().rev().find(|e| {
            e.path == path
                && e.tw == tw
                && e.th == th
                && e.fit == fit
                && e.light == light
                && e.fx_q == fx_q
                && e.fy_q == fy_q
                && e.zoom_bps == zoom_bps
        }) {
            return (e.img.clone(), false, true);
        }
        if non_blocking {
            let fallback = g
                .entries
                .iter()
                .rev()
                .find(|e| {
                    e.path == path
                        && e.fit == fit
                        && e.light == light
                        && e.fx_q == fx_q
                        && e.fy_q == fy_q
                        && e.img.is_some()
                })
                .or_else(|| {
                    g.entries
                        .iter()
                        .rev()
                        .find(|e| e.path == path && e.fit == fit && e.light == light && e.img.is_some())
                })
                .and_then(|e| e.img.clone());
            let key = (path.to_string(), tw, th, fit, light, fx_q, fy_q, zoom_bps);
            if !g.in_flight.contains(&key) {
                g.in_flight.insert(key);
                let p = path.to_string();
                let _ = std::thread::spawn(move || {
                    let baked = gallery_bake(&p, tw, th, fit, light, fx, fy, zoom_bps);
                    let mut g = gallery_cache().lock().unwrap();
                    g.in_flight.remove(&(p.clone(), tw, th, fit, light, fx_q, fy_q, zoom_bps));
                    match baked {
                        Some((sw, sh, img)) => {
                            g.dims.insert(p.clone(), Some((sw, sh)));
                            gallery_store_entry(&mut g, p, tw, th, fit, light, fx_q, fy_q, zoom_bps, Some(img));
                        }
                        None => {
                            gallery_store_entry(&mut g, p, tw, th, fit, light, fx_q, fy_q, zoom_bps, None);
                        }
                    }
                });
            }
            return (fallback, true, false);
        }
    }

    let baked = gallery_bake(path, tw, th, fit, light, fx, fy, zoom_bps);
    let mut g = gallery_cache().lock().unwrap();
    match baked {
        Some((sw, sh, img)) => {
            g.dims.insert(path.to_string(), Some((sw, sh)));
            gallery_store_entry(&mut g, path.to_string(), tw, th, fit, light, fx_q, fy_q, zoom_bps, Some(img.clone()));
            (Some(img), false, true)
        }
        None => {
            gallery_store_entry(&mut g, path.to_string(), tw, th, fit, light, fx_q, fy_q, zoom_bps, None);
            (None, false, true)
        }
    }
}

#[inline]
fn blit_gallery_frame(ui: &mut Ui, inner: R, im: &crate::gfx::Img, ox: i32) {
    let dst = R::new(inner.x + ox, inner.y, inner.w, inner.h);
    ui.cv.image_fast(im, dst);
}

#[inline]
fn blit_gallery_zoomed(ui: &mut Ui, inner: R, im: &crate::gfx::Img, zoom: f32) {
    if zoom <= 1.001 {
        ui.cv.image_fast(im, inner);
        return;
    }
    let zw = ((inner.w as f32) * zoom).round() as i32;
    let zh = ((inner.h as f32) * zoom).round() as i32;
    let zx = inner.x - (zw - inner.w) / 2;
    let zy = inner.y - (zh - inner.h) / 2;
    ui.cv.image_fast(im, R::new(zx, zy, zw, zh));
}

fn draw_gallery_scrim(ui: &mut Ui, inner: R, k: f32) {
    if k <= 0.02 || inner.h < 72 {
        return;
    }
    let blk = crate::gfx::C::hex(0x050608);
    let bands = [(0, 9, 0.36f32), (9, 9, 0.24), (18, 9, 0.13), (27, 8, 0.05)];
    for (off, h, a) in bands {
        let al = a * k;
        ui.cv.fill(R::new(inner.x, inner.y + off, inner.w, h), blk.alpha(al));
        ui.cv.fill(R::new(inner.x, inner.bottom() - off - h, inner.w, h), blk.alpha(al));
    }
}

fn is_gallery_ext(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
}

fn collect_dir_images(dir: &std::path::Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut paths: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_gallery_ext(p))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .take(48)
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

fn pick_gallery_images(from: &std::path::Path, folder: bool) -> Vec<String> {
    if folder {
        let dir_picked = if crate::proc::have("yami-files") {
            crate::proc::files_pick("dir", from, &["--title", "Gallery — Select Folder"])
        } else if crate::proc::have("zenity") {
            let mut c = std::process::Command::new("zenity");
            c.args([
                "--file-selection",
                "--directory",
                "--title=Gallery — Select Folder",
                &format!("--filename={}/", from.display()),
            ]);
            crate::proc::owned(&mut c)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(|s| s.trim().to_string()))
        } else if crate::proc::have("kdialog") {
            let mut c = std::process::Command::new("kdialog");
            c.args(["--getexistingdirectory"])
                .arg(from)
                .args(["--title", "Gallery — Select Folder"]);
            crate::proc::owned(&mut c)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(|s| s.trim().to_string()))
        } else {
            None
        };
        return dir_picked
            .map(|d| collect_dir_images(std::path::Path::new(&d)))
            .unwrap_or_default();
    }

    if crate::proc::have("yami-files") {
        let mut c = std::process::Command::new("yami-files");
        c.args([
            "--pick",
            "open",
            "--title",
            "Gallery — Select Image",
            "--filter",
            "Images|*.png;*.jpg;*.jpeg;*.webp|image/png;image/jpeg;image/webp",
            "--folder",
        ])
        .arg(from);
        if let Ok(o) = crate::proc::owned(&mut c).output() {
            if o.status.success() {
                return String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && std::path::Path::new(s).is_file())
                    .map(str::to_string)
                    .collect();
            }
        }
        return vec![];
    }

    if crate::proc::have("zenity") {
        let mut c = std::process::Command::new("zenity");
        c.args([
            "--file-selection",
            "--multiple",
            "--separator=\n",
            "--title=Gallery — Select Images",
            &format!("--filename={}/", from.display()),
            "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.PNG *.JPG *.JPEG *.WEBP",
        ]);
        if let Ok(o) = crate::proc::owned(&mut c).output() {
            if o.status.success() {
                return String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && std::path::Path::new(s).is_file())
                    .map(str::to_string)
                    .collect();
            }
        }
        return vec![];
    }

    if crate::proc::have("kdialog") {
        let mut c = std::process::Command::new("kdialog");
        c.arg("--getopenfilename")
            .arg(from)
            .args([
                "Images (*.png *.jpg *.jpeg *.webp)",
                "--multiple",
                "--separate-output",
                "--title",
                "Gallery — Select Images",
            ]);
        if let Ok(o) = crate::proc::owned(&mut c).output() {
            if o.status.success() {
                return String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && std::path::Path::new(s).is_file())
                    .map(str::to_string)
                    .collect();
            }
        }
    }
    vec![]
}

const GALLERY_EMPTY_H: i32 = 140;
const GALLERY_MIN_H: i32 = 140;
const GALLERY_MAX_H: i32 = 660;

fn gallery_slots_on_page(s: &crate::config::Settings, page: u8) -> Vec<usize> {
    s.sidebar_galleries
        .iter()
        .enumerate()
        .filter(|(_, g)| g.page.min(2) == page)
        .map(|(i, _)| i)
        .collect()
}

/// Two clean, consistent orientation presets (full sidebar width, zero shifting side gaps):
/// - Portrait  (`h >= w`): 3:4 portrait card
/// - Landscape (`w > h`):  16:10 widescreen card
fn gallery_slot_height(st: &State, slot: usize, box_w: i32, max_slot_h: i32) -> i32 {
    let max_card = (max_slot_h - 10).clamp(GALLERY_MIN_H, GALLERY_MAX_H);
    let list = gallery_list(&st.set, slot);
    let len = list.len();
    if len == 0 {
        return GALLERY_EMPTY_H.min(max_card) + 10;
    }
    let idx = gallery_idx(&st.set, slot) % len;
    let path = &list[idx];
    let inner_w = (box_w - 2).max(120) as f32;
    let card_h = if let Some((sw, sh)) = gallery_dims(path) {
        if sh >= sw {
            ((inner_w * 1.34).round() as i32 + 2).clamp(240.min(max_card), max_card)
        } else {
            ((inner_w * 0.60).round() as i32 + 2).clamp(150.min(max_card), 270.min(max_card))
        }
    } else {
        220.min(max_card)
    };
    card_h + 10
}

fn footer_height(st: &State) -> i32 {
    if st.set.sidebar_footer_compact {
        42
    } else {
        62
    }
}

fn draw_gallery(ui: &mut Ui, st: &State, slot: usize, b: R, y: i32, alloc_h: i32) -> i32 {
    if alloc_h < 24 {
        return y;
    }
    let t = ui.t;
    let card_h = (alloc_h - 10).clamp(16, GALLERY_MAX_H);
    let list = gallery_list(&st.set, slot);
    let len = list.len();
    let r = R::new(b.x, y, b.w, card_h);
    let mid_x = r.x + r.w / 2;
    let hov = ui.hover(r);
    let anim_on = st.set.animations && !st.set.lite;

    ui.cv.rounded_fill(r, 4, t.surface);

    let inner = r.inset(1);
    ui.cv.push_clip(inner);

    if len == 0 {
        let (hov_k, hov_anim) = gallery_hover_k(slot, hov, anim_on);
        if hov_anim {
            ui.anim = true;
        }
        ui.cv.fill(inner, t.red.alpha(0.05 + 0.06 * hov_k));
        let lift = (hov_k * 3.0).round() as i32;
        let tile = R::new(mid_x - 20, r.cy() - 34 - lift, 40, 40);
        ui.cv.rounded_fill(tile, 4, t.code_bg.alpha(0.85).lerp(t.surface_hi, hov_k));
        ui.cv.rounded_outline(tile, 4, 1, t.border.lerp(t.red, hov_k));
        ui.cv.icon("image", tile.x + 13, tile.y + 13, 2, t.text_dim.lerp(t.red, hov_k));
        let title_s = if st.set.sidebar_galleries.len() > 1 {
            format!("Gallery {}", slot + 1)
        } else {
            "Gallery".to_string()
        };
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(r.x + 12, tile.bottom() + 8, r.w - 24, 18),
            &title_s,
            t.text.lerp(t.text_hi, hov_k),
        );
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(r.x + 12, tile.bottom() + 26, r.w - 24, 16),
            "Click to add images",
            t.text_dim,
        );
        ui.cv.pop_clip();
        ui.cv.rounded_outline(r, 4, 1, t.border.lerp(t.red.alpha(0.85), hov_k));
        ui.zone(r, Act::SideGalleryAdd(slot), Cur::Pointer);
        if hov_k > 0.02 && card_h >= 72 {
            let y_off = ((1.0 - hov_k) * 6.0).round() as i32;
            let fr = R::new(r.right() - 30, r.y + 6 - y_off, 24, 22);
            let fhov = hov_k > 0.35 && ui.hover(fr);
            let pill_bg = crate::gfx::C::hex(0x0a0b0e).alpha((if fhov { 0.90 } else { 0.72 }) * hov_k);
            ui.cv.rounded_fill(fr, 4, pill_bg);
            ui.cv.rounded_outline(fr, 4, 1, (if fhov { t.red } else { t.border.alpha(0.80) }).fade(hov_k));
            ui.cv.icon("folder", fr.x + 5, fr.y + 4, 2, (if fhov { t.red } else { t.text_hi }).fade(hov_k));
            if hov_k > 0.35 {
                ui.zone(fr, Act::SideGalleryAddDir(slot), Cur::Pointer);
            }
        }
        return y + alloc_h;
    }

    let idx = gallery_idx(&st.set, slot) % len;
    let path = &list[idx];
    let adjusting = gallery_is_adjusting(slot);
    let (slide_ox, dragging, slide_anim) = if len > 1 && !adjusting {
        gallery_slide_offset(slot, anim_on)
    } else {
        (0, false, false)
    };
    if slide_anim {
        ui.anim = true;
    }
    let (hov_k, hov_anim) = gallery_hover_k(slot, hov && !dragging && !adjusting, anim_on);
    if hov_anim {
        ui.anim = true;
    }

    let morphing = ui.anim && !dragging && !slide_anim && !hov_anim && !adjusting;
    let fit = if adjusting { false } else { gallery_fit(&st.set, slot) };
    let saved_focus = gallery_focus_of(st, path);

    if adjusting {
        let (fx, fy, panning) = gallery_live_focus(slot, path, saved_focus);
        if let Some(pan_im) = gallery_pan_image(path, inner.w, inner.h, t.light) {
            let max_ox = (pan_im.w - inner.w).max(0);
            let max_oy = (pan_im.h - inner.h).max(0);
            let ox = ((max_ox as f32) * fx).round() as i32;
            let oy = ((max_oy as f32) * fy).round() as i32;
            ui.cv.image_fast(&pan_im, R::new(inner.x - ox, inner.y - oy, pan_im.w, pan_im.h));
        } else {
            ui.cv.fill(inner, t.code_bg);
        }
        let guide_c = crate::gfx::C::hex(0xffffff).alpha(if panning { 0.32 } else { 0.14 });
        ui.cv.fill(R::new(inner.x + inner.w / 3, inner.y, 1, inner.h), guide_c);
        ui.cv.fill(R::new(inner.x + (inner.w * 2) / 3, inner.y, 1, inner.h), guide_c);
        ui.cv.fill(R::new(inner.x, inner.y + inner.h / 3, inner.w, 1), guide_c);
        ui.cv.fill(R::new(inner.x, inner.y + (inner.h * 2) / 3, inner.w, 1), guide_c);
        draw_gallery_scrim(ui, inner, 0.85);
    } else {
        let want_zoom = !fit && !dragging && !slide_anim && hov_k > 0.002;
        if want_zoom && hov_k >= 0.995 {
            let (zim, z_pending, z_exact) = gallery_render(path, inner.w, inner.h, false, t.light, saved_focus.0, saved_focus.1, 1036, true);
            if z_pending {
                ui.anim = true;
            }
            if let Some(im) = zim {
                if z_exact {
                    blit_gallery_frame(ui, inner, &im, 0);
                } else {
                    blit_gallery_zoomed(ui, inner, &im, 1.036);
                }
            }
        } else {
            let (main_im, main_pending, _) = gallery_render(
                path,
                inner.w,
                inner.h,
                fit,
                t.light,
                saved_focus.0,
                saved_focus.1,
                1000,
                morphing || dragging || slide_anim,
            );
            if main_pending {
                ui.anim = true;
            }
            if let Some(im) = main_im {
                if want_zoom {
                    blit_gallery_zoomed(ui, inner, &im, 1.0 + 0.036 * hov_k);
                    let _ = gallery_render(path, inner.w, inner.h, false, t.light, saved_focus.0, saved_focus.1, 1036, true);
                } else {
                    blit_gallery_frame(ui, inner, &im, slide_ox);
                }
            } else if !main_pending {
                ui.cv.fill(inner, t.code_bg);
                ui.cv.text_center(ui.f, PX, inner, "Image missing", t.text_dim);
            }
        }
        if len > 1 && !morphing {
            gallery_prewarm(st, slot, idx, inner.w, inner.h, fit, t.light);
        }
        if len > 1 && slide_ox != 0 {
            let span = inner.w + 8;
            let (n_idx, n_ox) = if slide_ox < 0 {
                ((idx + 1) % len, slide_ox + span)
            } else {
                ((idx + len - 1) % len, slide_ox - span)
            };
            let n_path = &list[n_idx];
            let n_focus = gallery_focus_of(st, n_path);
            let (n_im, n_pending, _) = gallery_render(n_path, inner.w, inner.h, fit, t.light, n_focus.0, n_focus.1, 1000, true);
            if n_pending {
                ui.anim = true;
            }
            if let Some(nim) = n_im {
                blit_gallery_frame(ui, inner, &nim, n_ox);
            }
        }

        if hov_k > 0.02 && !dragging {
            draw_gallery_scrim(ui, inner, hov_k);
        }

        let dots_a = 1.0 - hov_k;
        if len > 1 && dots_a > 0.04 && card_h >= 60 {
            let show_n = len.min(9) as i32;
            let dot_w = 5;
            let dot_gap = 5;
            let tot = show_n * dot_w + (show_n - 1) * dot_gap;
            let mut dx = mid_x - tot / 2;
            let dy = r.bottom() - 10;
            let active_dot = (idx % show_n as usize) as i32;
            for di in 0..show_n {
                let col = if di == active_dot {
                    t.red.fade(dots_a)
                } else {
                    crate::gfx::C::hex(0xffffff).alpha(0.45 * dots_a)
                };
                ui.cv.rounded_fill(R::new(dx, dy, dot_w, 4), 2, col);
                dx += dot_w + dot_gap;
            }
        }
    }

    ui.cv.pop_clip();
    let rim_k = if adjusting { 1.0 } else { hov_k };
    ui.cv.rounded_outline(r, 4, 1, t.border.lerp(t.red.alpha(0.88), rim_k));
    ui.zone(r, Act::SideGalleryScroll(slot), if adjusting || len > 1 { Cur::Grab } else { Cur::Default });

    let ui_k = if adjusting { 1.0 } else if dragging { 0.0 } else { hov_k };
    if ui_k > 0.02 && card_h >= 72 {
        let dark = crate::gfx::C::hex(0x0a0b0e);
        let white = crate::gfx::C::hex(0xf4f5f8);
        let interactive = adjusting || ui_k > 0.35;
        let top_y = r.y + 8 - ((1.0 - ui_k) * 6.0).round() as i32;
        let bot_off = ((1.0 - ui_k) * 6.0).round() as i32;

        if adjusting {
            // Top-left: quick Fill/Fit toggle while editing
            let fit_lbl = if gallery_fit(&st.set, slot) { "Fit" } else { "Fill" };
            let fit_r = R::new(r.x + 8, r.y + 8, 42, 22);
            let fit_h = ui.hover(fit_r);
            ui.cv.rounded_fill(fit_r, 4, dark.alpha(if fit_h { 0.92 } else { 0.78 }));
            ui.cv.rounded_outline(fit_r, 4, 1, if fit_h { t.red } else { white.alpha(0.28) });
            ui.cv.text_center(ui.f, PX, fit_r, fit_lbl, if fit_h { t.red } else { white });
            ui.zone(fit_r, Act::SideGalleryFit(slot), Cur::Pointer);

            // Top-right: Remove photo (only in editor mode) + Reset + Done
            let done_r = R::new(r.right() - 64, r.y + 8, 56, 22);
            let done_h = ui.hover(done_r);
            ui.cv.rounded_fill(done_r, 4, if done_h { t.ember } else { t.red });
            ui.cv.rounded_outline(done_r, 4, 1, t.ember);
            ui.cv.icon("check", done_r.x + 6, done_r.y + 4, 2, t.on_accent);
            ui.cv.text_in(ui.f, PX, R::new(done_r.x + 22, done_r.y, 32, done_r.h), "Done", t.on_accent);
            ui.zone(done_r, Act::SideGalleryAdjust(slot), Cur::Pointer);

            let rst_r = R::new(done_r.x - 28, r.y + 8, 24, 22);
            let rst_h = ui.hover(rst_r);
            ui.cv.rounded_fill(rst_r, 4, dark.alpha(if rst_h { 0.92 } else { 0.76 }));
            ui.cv.rounded_outline(rst_r, 4, 1, if rst_h { t.red } else { white.alpha(0.28) });
            ui.cv.icon("restore", rst_r.x + 5, rst_r.y + 4, 2, if rst_h { t.red } else { white });
            ui.zone(rst_r, Act::SideGalleryResetFocus(slot), Cur::Pointer);

            let del_r = R::new(rst_r.x - 28, r.y + 8, 24, 22);
            let del_h = ui.hover(del_r);
            ui.cv.rounded_fill(del_r, 4, if del_h { t.blood.alpha(0.92) } else { dark.alpha(0.76) });
            ui.cv.rounded_outline(del_r, 4, 1, if del_h { t.red } else { white.alpha(0.28) });
            ui.cv.icon("trash", del_r.x + 5, del_r.y + 4, 2, white);
            ui.zone(del_r, Act::SideGalleryDel(slot), Cur::Pointer);

            // Bottom: 1-click framing presets (Top / Face / Mid / Low) when not actively panning
            let (_, cur_fy, panning) = gallery_live_focus(slot, path, saved_focus);
            if !panning {
                let presets: [(u8, &str, f32); 4] = [
                    (0, "Top", 0.10),
                    (1, "Face", 0.28),
                    (2, "Mid", 0.50),
                    (3, "Low", 0.80),
                ];
                let pw = 44;
                let pgap = 4;
                let tot_w = 4 * pw + 3 * pgap;
                let mut px = mid_x - tot_w / 2;
                let py = r.bottom() - 28;
                for (pid, lbl, pfy) in presets {
                    let pr = R::new(px, py, pw, 22);
                    let phov = ui.hover(pr);
                    let active = (cur_fy - pfy).abs() < 0.06;
                    ui.cv.rounded_fill(
                        pr,
                        4,
                        if active {
                            t.red.alpha(0.92)
                        } else {
                            dark.alpha(if phov { 0.92 } else { 0.76 })
                        },
                    );
                    ui.cv.rounded_outline(pr, 4, 1, if active || phov { t.red } else { white.alpha(0.26) });
                    ui.cv.text_center(ui.f, PX, pr, lbl, if active { t.on_accent } else if phov { t.red } else { white });
                    ui.zone(pr, Act::SideGalleryPreset(slot, pid), Cur::Pointer);
                    px += pw + pgap;
                }
            }
        } else {
            let fit_lbl = if gallery_fit(&st.set, slot) { "Fit" } else { "Fill" };
            let fit_r = R::new(r.x + 8, top_y, 42, 22);
            let fit_h = interactive && ui.hover(fit_r);
            ui.cv.rounded_fill(fit_r, 4, dark.alpha((if fit_h { 0.92 } else { 0.72 }) * ui_k));
            ui.cv.rounded_outline(fit_r, 4, 1, (if fit_h { t.red } else { white.alpha(0.24) }).fade(ui_k));
            ui.cv.text_center(ui.f, PX, fit_r, fit_lbl, (if fit_h { t.red } else { white }).fade(ui_k));
            if interactive {
                ui.zone(fit_r, Act::SideGalleryFit(slot), Cur::Pointer);
            }

            let adj_r = R::new(r.right() - 32, top_y, 24, 22);
            let dir_r = R::new(adj_r.x - 28, top_y, 24, 22);
            let add_r = R::new(dir_r.x - 28, top_y, 24, 22);
            for (br, ic, act) in [
                (add_r, "plus", Act::SideGalleryAdd(slot)),
                (dir_r, "folder", Act::SideGalleryAddDir(slot)),
                (adj_r, "crop", Act::SideGalleryAdjust(slot)),
            ] {
                let bh = interactive && ui.hover(br);
                ui.cv.rounded_fill(br, 4, dark.alpha((if bh { 0.92 } else { 0.72 }) * ui_k));
                ui.cv.rounded_outline(br, 4, 1, (if bh { t.red } else { white.alpha(0.24) }).fade(ui_k));
                ui.cv.icon(ic, br.x + 5, br.y + 4, 2, (if bh { t.red } else { white }).fade(ui_k));
                if interactive {
                    ui.zone(br, act, Cur::Pointer);
                }
            }

            if len > 1 {
                let cnt_s = format!("{}/{}", idx + 1, len);
                let cw = ui.f.width(PX, &cnt_s) + 14;
                let cr = R::new(mid_x - cw / 2, r.bottom() - 26 + bot_off, cw, 20);
                ui.cv.rounded_fill(cr, 4, dark.alpha(0.74 * ui_k));
                ui.cv.text_center(ui.f, PX, cr, &cnt_s, white.alpha(0.92 * ui_k));
            }
        }
    }

    y + alloc_h
}

#[allow(dead_code)]
fn draw_empty_page_cta(ui: &mut Ui, _st: &State, page: u8, b: R, y: i32, avail_h: i32) -> i32 {
    let t = ui.t;
    let card_h = avail_h.clamp(150, 240);
    let r = R::new(b.x, y, b.w, card_h);
    let mid_x = r.x + r.w / 2;
    let hov = ui.hover(r);

    ui.cv.rounded_fill(r, 4, t.surface.alpha(0.80));
    ui.cv.rounded_outline(r, 4, 1, if hov { t.red.alpha(0.80) } else { t.border });
    let tile = R::new(mid_x - 20, r.cy() - 40, 40, 40);
    ui.cv.rounded_fill(tile, 4, if hov { t.surface_hi } else { t.code_bg.alpha(0.85) });
    ui.cv.rounded_outline(tile, 4, 1, if hov { t.red } else { t.border });
    ui.cv.icon("plus", tile.x + 13, tile.y + 13, 2, if hov { t.red } else { t.text_dim });
    let title = format!("Page {} · Zen Space", page + 1);
    ui.cv.text_center(ui.f, PX, R::new(r.x + 12, tile.bottom() + 10, r.w - 24, 18), &title, if hov { t.text_hi } else { t.text });
    ui.cv.text_center(ui.f, PX, R::new(r.x + 12, tile.bottom() + 28, r.w - 24, 16), "Click to add a Gallery here", t.text_dim);
    ui.zone(r, Act::SideGalleryEnablePage(page), Cur::Pointer);
    y + card_h + 10
}

#[allow(dead_code)]
fn draw_add_gallery_strip(ui: &mut Ui, page: u8, b: R, y: i32) -> i32 {
    let t = ui.t;
    let r = R::new(b.x, y, b.w, 30);
    let hov = ui.hover(r);
    ui.cv.rounded_fill(r, 4, if hov { t.surface_hi } else { t.surface.alpha(0.65) });
    ui.cv.rounded_outline(r, 4, 1, if hov { t.red.alpha(0.80) } else { t.border.alpha(0.75) });
    let lbl = "Add another gallery";
    let tw = ui.f.width(PX, lbl);
    let sx = r.x + (r.w - (14 + 6 + tw)) / 2;
    ui.cv.icon("plus", sx, r.cy() - 7, 2, if hov { t.red } else { t.text_dim });
    ui.cv.text_in(ui.f, PX, R::new(sx + 20, r.y, tw + 4, r.h), lbl, if hov { t.text_hi } else { t.text_dim });
    ui.zone(r, Act::SideGalleryEnablePage(page), Cur::Pointer);
    y + 38
}

fn fixed_mod_height(st: &State, id: &str) -> i32 {
    match id {
        "header" => 72,
        "toggles" => 196,
        "gamemode" => 98,
        "dns" => 94,
        "sliders" => 96,
        "profiles" => if st.prof.present { 46 } else { 0 },
        "stats" => 68,
        "usage" => 156,
        "media" => if st.media.title.is_empty() { 0 } else { 72 },
        "footer" => footer_height(st),
        _ => 0,
    }
}

fn draw_header(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let hdr = R::new(b.x, y, b.w, 54);
    crate::brand::draw_logo(ui, R::new(hdr.x, hdr.y + 10, 32, 32), 0.96);

    let tm = local_now();
    let time_s = format!("{:02}:{:02}", tm.hour, tm.min);
    let clock_face = font::px(32);
    ui.text(clock_face, hdr.x + 42, hdr.y, &time_s, t.text_hi);
    let day = crate::i18n::tr(RU_DAY_FULL[tm.wday as usize % 7]);
    let mon = crate::i18n::tr(RU_MON[(tm.mon as usize).clamp(1, 12) - 1]);
    let date_s = format!("{}, {} {}", day, tm.day, mon);
    ui.cv.text_in(ui.f, PX, R::new(hdr.x + 42, hdr.y + 34, (hdr.w - 150).max(90), 18), &date_s, t.text_dim);

    let set_r = R::new(hdr.right() - 32, hdr.y + 10, 32, 32);
    let shov = ui.hover(set_r);
    ui.cv.rounded_fill(set_r, 4, if shov { t.surface_hi } else { t.surface });
    ui.cv.rounded_outline(set_r, 4, 1, if shov { t.red } else { t.border });
    ui.cv.icon("gear", set_r.x + 9, set_r.y + 9, 2, if shov { t.red } else { t.text });
    ui.zone(set_r, Act::Settings, Cur::Pointer);

    if let Some(bat) = st.sys.bat {
        let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
        let fill = if low { t.ember } else if bat.charging || bat.plugged { t.ok } else { t.red };
        let body = if low { t.ember } else { t.text_dim };
        let empty = t.surface_hi.lerp(t.border, 0.45);
        let bolt_w = if bat.charging { 16 } else { 0 };
        let bw = bolt_w + 22 + 16;
        let br = R::new(set_r.x - bw - 8, hdr.y + 10, bw, 32);
        let bhov = ui.hover(br);
        ui.cv.rounded_fill(br, 4, if bhov { t.surface_hi } else { t.surface });
        ui.cv.rounded_outline(br, 4, 1, if low { t.ember.alpha(0.75) } else if bhov { t.red } else { t.border });
        let ix = br.x + 8;
        if bat.charging {
            ui.cv.icon("bolt", ix, br.cy() - 7, 2, t.ok);
        }
        ui.cv.battery(ix + bolt_w, br.cy() - 7, 2, bat.pct as f32 / 100.0, body, fill, empty);
        ui.zone(br, Act::Popup("profile"), Cur::Pointer);
    }

    ui.cv.fill(R::new(b.x, y + 60, b.w, 1), t.border.alpha(0.75));
    y + 72
}

fn draw_toggles(ui: &mut Ui, st: &State, b: R, mut y: i32) -> i32 {
    let gap = 8;
    let cw = (b.w - gap) / 2;
    let ch = 56;

    let wifi_on = st.net.wifi_present && st.net.wifi_on;
    let wifi_sub = if !st.net.wifi_present {
        "No adapter".to_string()
    } else if !wifi_on {
        "Off".to_string()
    } else {
        st.net
            .nets
            .iter()
            .find(|n| n.active)
            .map(|n| n.ssid.clone())
            .or_else(|| st.net.active.first().map(|a| a.0.clone()))
            .unwrap_or_else(|| "Connected".to_string())
    };
    draw_toggle_tile(
        ui,
        R::new(b.x, y, cw, ch),
        "wifi",
        "Wi-Fi",
        &wifi_sub,
        wifi_on,
        st.net.wifi_present && !st.net.busy,
        Act::Wifi(!st.net.wifi_on),
        Some(Act::Popup("net")),
    );

    let bt_conn = st.bt.devices.iter().filter(|d| d.connected).count();
    let bt_sub = if !st.bt.present {
        "No adapter".to_string()
    } else if !st.bt.powered {
        "Off".to_string()
    } else if bt_conn > 0 {
        format!("{bt_conn} connected")
    } else {
        "On".to_string()
    };
    draw_toggle_tile(
        ui,
        R::new(b.x + cw + gap, y, b.w - cw - gap, ch),
        "bt",
        "Bluetooth",
        &bt_sub,
        st.bt.powered,
        st.bt.present,
        Act::BtPower(!st.bt.powered),
        Some(Act::Popup("bt")),
    );
    y += ch + gap;

    draw_toggle_tile(
        ui,
        R::new(b.x, y, cw, ch),
        "moon",
        "Night Light",
        if st.night.on { "Active" } else { "Off" },
        st.night.on,
        true,
        Act::NightToggle,
        None,
    );
    draw_toggle_tile(
        ui,
        R::new(b.x + cw + gap, y, b.w - cw - gap, ch),
        if st.set.dnd { "bellx" } else { "bell" },
        "Do Not Disturb",
        if st.set.dnd { "Silenced" } else { "Off" },
        st.set.dnd,
        true,
        Act::Dnd,
        None,
    );
    y += ch + gap;

    let mic_on = !st.audio.mic_muted;
    draw_toggle_tile(
        ui,
        R::new(b.x, y, cw, ch),
        if mic_on { "mic" } else { "mute" },
        "Microphone",
        if mic_on { "Active" } else { "Muted" },
        mic_on,
        true,
        Act::MicMute,
        None,
    );
    let caf = caffeine_on();
    draw_toggle_tile(
        ui,
        R::new(b.x + cw + gap, y, b.w - cw - gap, ch),
        "coffee",
        "Caffeine",
        if caf { "Awake" } else { "Off" },
        caf,
        true,
        Act::SideCaffeine,
        None,
    );
    y + ch + 12
}

fn draw_gamemode(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let mode = st.set.gpu_mode.as_str();
    let nv = mode == "nvidia";
    let intel = mode == "intel";
    let auto_m = !nv && !intel;
    let awake = crate::games::gpu_is_awake();
    let r = R::new(b.x, y, b.w, 88);

    ui.cv.rounded_fill(r, 4, t.surface);
    ui.cv.rounded_outline(
        r,
        4,
        1,
        if nv {
            t.red.alpha(0.75)
        } else if intel {
            crate::gpuproc::INTEL_BLUE.alpha(0.55)
        } else {
            t.border
        },
    );

    // Top row: title + live hardware D3cold / RTX pill
    let (pill_lbl, pill_bg, pill_fg) = if nv && awake {
        ("RTX ACTIVE", t.red.alpha(0.22), t.red)
    } else if nv {
        ("WAKING...", t.red.alpha(0.16), t.text_dim)
    } else if !awake {
        ("D3cold · 0W", crate::gpuproc::NVIDIA_GREEN.alpha(0.16), crate::gpuproc::NVIDIA_GREEN)
    } else if auto_m {
        ("RTX ON · AUTO", crate::gpuproc::NVIDIA_GREEN.alpha(0.20), crate::gpuproc::NVIDIA_GREEN)
    } else {
        ("dGPU AWAKE", t.ember.alpha(0.20), t.ember)
    };
    let pw = ui.f.width(PX, pill_lbl) + 14;
    let pr = R::new(r.right() - pw - 10, r.y + 8, pw, 20);
    ui.cv.rounded_fill(pr, 4, pill_bg);
    ui.cv.text_center(ui.f, PX, pr, pill_lbl, pill_fg);

    let title_w = (pr.x - (r.x + 10) - 8).max(60);
    ui.cv.text_in(ui.f, PX, R::new(r.x + 10, r.y + 8, title_w, 18), "GPU Mode", t.text_hi);

    let sub = if nv {
        "RTX awake · All non-desktop apps -> RTX"
    } else if intel {
        "All apps on Intel iGPU · Max battery"
    } else {
        "Desktop -> iGPU · 3D & Games -> RTX"
    };
    ui.cv.text_in(ui.f, PX, R::new(r.x + 10, r.y + 28, r.w - 20, 15), sub, t.text_dim);

    // Bottom row: 3 explicit mode buttons [ Auto ] [ Intel ] [ NVIDIA ]
    let gap = 6;
    let inner_w = r.w - 20;
    let bw = (inner_w - gap * 2) / 3;
    let x0 = r.x + 10;
    let x1 = x0 + bw + gap;
    let x2 = x1 + bw + gap;
    let w2 = (r.right() - 10 - x2).max(bw);
    let by = r.y + 48;
    let bh = 30;

    let btns: [(&'static str, &'static str, R, bool, crate::gfx::C); 3] = [
        ("auto", "Auto", R::new(x0, by, bw, bh), auto_m, crate::gpuproc::NVIDIA_GREEN),
        ("intel", "Intel", R::new(x1, by, bw, bh), intel, crate::gpuproc::INTEL_BLUE),
        ("nvidia", "NVIDIA", R::new(x2, by, w2, bh), nv, t.red),
    ];

    for (key, lbl, br, active, col) in btns {
        let hov = ui.hover(br);
        ui.cv.rounded_fill(
            br,
            4,
            if active {
                col
            } else if hov {
                t.surface_hi
            } else {
                t.code_bg.alpha(0.85)
            },
        );
        ui.cv.rounded_outline(
            br,
            4,
            1,
            if active {
                col
            } else if hov {
                col.alpha(0.70)
            } else {
                t.border
            },
        );
        ui.cv.text_center(
            ui.f,
            PX,
            br,
            lbl,
            if active {
                t.on_accent
            } else if hov {
                t.text_hi
            } else {
                t.text_dim
            },
        );
        ui.zone(br, Act::GpuModeSet(key), Cur::Pointer);
    }

    y + 98
}

fn draw_dns(ui: &mut Ui, _st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let ds = crate::dns::snapshot();
    let r = R::new(b.x, y, b.w, 84);

    ui.cv.rounded_fill(r, 4, t.surface);
    ui.cv.rounded_outline(r, 4, 1, t.border);

    let (pill_lbl, pill_bg, pill_fg) = if ds.busy {
        ("SWITCHING...", t.surface_hi, t.text_dim)
    } else if !ds.err.is_empty() {
        ("AUTH NEEDED", t.red.alpha(0.18), t.red)
    } else if ds.iface.is_empty() {
        ("OFFLINE", t.code_bg.alpha(0.85), t.text_faint)
    } else {
        match ds.active.as_str() {
            "cloudflare" => ("1.1.1.1 · DoT", crate::gpuproc::INTEL_BLUE.alpha(0.18), crate::gpuproc::INTEL_BLUE),
            "google" => ("8.8.8.8 · DoT", crate::gpuproc::INTEL_BLUE.alpha(0.18), crate::gpuproc::INTEL_BLUE),
            "adguard" => ("AdBlock · DoT", crate::gpuproc::NVIDIA_GREEN.alpha(0.18), crate::gpuproc::NVIDIA_GREEN),
            _ => ("ISP · Auto", t.code_bg.alpha(0.90), t.text_dim),
        }
    };
    let pw = ui.f.width(PX, pill_lbl) + 14;
    let pr = R::new(r.right() - pw - 10, r.y + 8, pw, 20);
    ui.cv.rounded_fill(pr, 4, pill_bg);
    ui.cv.text_center(ui.f, PX, pr, pill_lbl, pill_fg);

    let title_w = (pr.x - (r.x + 10) - 8).max(60);
    ui.cv.text_in(ui.f, PX, R::new(r.x + 10, r.y + 9, title_w, 18), "DNS", t.text_hi);

    let gap = 6;
    let inner_w = r.w - 20;
    let bw = (inner_w - gap * 3) / 4;
    let by = r.y + 42;
    let bh = 30;
    let cf_lbl = if bw < 76 { "CF" } else { "Cloudflare" };
    let presets: [(&'static str, &str); 4] = [
        ("auto", "Auto"),
        ("cloudflare", cf_lbl),
        ("google", "Google"),
        ("adguard", "AdGuard"),
    ];

    for (idx, (id, lbl)) in presets.into_iter().enumerate() {
        let bx = r.x + 10 + idx as i32 * (bw + gap);
        let w = if idx == 3 { (r.right() - 10 - bx).max(bw) } else { bw };
        let br = R::new(bx, by, w, bh);
        let active = ds.active == id;
        let hov = ui.hover(br);
        let col = if id == "adguard" {
            crate::gpuproc::NVIDIA_GREEN
        } else if id == "auto" {
            t.red
        } else {
            crate::gpuproc::INTEL_BLUE
        };
        ui.cv.rounded_fill(
            br,
            4,
            if active {
                col
            } else if hov {
                t.surface_hi
            } else {
                t.code_bg.alpha(0.85)
            },
        );
        ui.cv.rounded_outline(
            br,
            4,
            1,
            if active {
                col
            } else if hov {
                col.alpha(0.70)
            } else {
                t.border
            },
        );
        ui.cv.text_center(
            ui.f,
            PX,
            br,
            lbl,
            if active {
                t.on_accent
            } else if hov {
                t.text_hi
            } else {
                t.text_dim
            },
        );
        ui.zone(br, Act::DnsSet(id), Cur::Pointer);
    }

    y + 94
}

fn draw_sliders(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let sl_box = R::new(b.x, y, b.w, 84);
    ui.cv.rounded_fill(sl_box, 4, t.surface);
    ui.cv.rounded_outline(sl_box, 4, 1, t.border);

    let a = &st.audio;
    draw_hslider(
        ui,
        R::new(sl_box.x + 10, sl_box.y + 8, sl_box.w - 20, 32),
        if a.muted { "mute" } else { "speaker" },
        a.volume as f32,
        a.muted,
        Some(Act::VolMute),
        Act::SideVol,
    );
    draw_hslider(
        ui,
        R::new(sl_box.x + 10, sl_box.y + 44, sl_box.w - 20, 32),
        "sun",
        st.bright.unwrap_or(0.0),
        st.bright.is_none(),
        None,
        if st.bright.is_some() { Act::SideBright } else { Act::Block },
    );
    y + 96
}

fn draw_profiles(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    if !st.prof.present {
        return y;
    }
    let t = ui.t;
    let pw = (b.w - 2 * 8) / 3;
    let labels = [
        ("power-saver", "leaf", "Saver"),
        ("balanced", "gauge", "Balanced"),
        ("performance", "bolt", "Perf"),
    ];
    for (i, (id, ic, lbl)) in labels.iter().enumerate() {
        let pr = R::new(
            b.x + i as i32 * (pw + 8),
            y,
            if i == 2 { b.w - 2 * (pw + 8) } else { pw },
            34,
        );
        let avail = st.prof.list.is_empty() || st.prof.list.iter().any(|x| x == id);
        let on = st.prof.active == *id;
        let hov = avail && ui.hover(pr);
        ui.cv.rounded_fill(pr, 4, if on { t.red } else if hov { t.surface_hi } else { t.surface });
        ui.cv.rounded_outline(pr, 4, 1, if on { t.ember } else if hov { t.red } else { t.border });
        let fg = if !avail { t.text_faint } else if on { t.on_accent } else { t.text };
        ui.cv.icon(ic, pr.x + 12, pr.cy() - 7, 2, if on { t.on_accent } else if avail { t.red } else { t.text_faint });
        ui.cv.text_in(ui.f, PX, R::new(pr.x + 32, pr.y, pr.w - 36, pr.h), lbl, fg);
        if avail {
            ui.zone(pr, Act::Prof((*id).to_string()), Cur::Pointer);
        }
    }
    y + 46
}

fn draw_stats(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let gap = 10;
    let cw = (b.w - gap) / 2;

    let sys_r = R::new(b.x, y, cw, 56);
    let sh = ui.hover(sys_r);
    ui.cv.rounded_fill(sys_r, 4, if sh { t.surface_hi } else { t.surface });
    ui.cv.rounded_outline(sys_r, 4, 1, if sh { t.red } else { t.border });
    ui.cv.text_in(ui.f, PX, R::new(sys_r.x + 12, sys_r.y + 7, sys_r.w - 20, 16), "SYSTEM", t.text_faint);
    let cpu_f = st.sys.cpu.clamp(0.0, 1.0);
    let mem_f = st.sys.mem.clamp(0.0, 1.0);
    let sys_val = format!("CPU {:.0}%   RAM {:.0}%", cpu_f * 100.0, mem_f * 100.0);
    ui.cv.text_in(ui.f, PX, R::new(sys_r.x + 12, sys_r.y + 24, sys_r.w - 20, 16), &sys_val, t.text_hi);
    let mbw = (sys_r.w - 30) / 2;
    draw_mini_bar(ui, R::new(sys_r.x + 12, sys_r.bottom() - 10, mbw, 4), cpu_f, t.red);
    draw_mini_bar(ui, R::new(sys_r.x + 18 + mbw, sys_r.bottom() - 10, mbw, 4), mem_f, t.ember);
    ui.zone(sys_r, Act::SysMon, Cur::Pointer);

    let gpu_r = R::new(b.x + cw + gap, y, b.w - cw - gap, 56);
    let gh = ui.hover(gpu_r);
    let gsnap = crate::gpuproc::snapshot();
    ui.cv.rounded_fill(gpu_r, 4, if gh { t.surface_hi } else { t.surface });
    ui.cv.rounded_outline(gpu_r, 4, 1, if gh { crate::gpuproc::INTEL_BLUE } else { t.border });
    ui.cv.text_in(ui.f, PX, R::new(gpu_r.x + 12, gpu_r.y + 7, gpu_r.w - 20, 16), "GPU", t.text_faint);
    let i_txt = format!("iGPU {:.0}%", gsnap.intel_load_pct.round());
    ui.cv.text_in(ui.f, PX, R::new(gpu_r.x + 12, gpu_r.y + 24, 92, 16), &i_txt, crate::gpuproc::INTEL_BLUE);
    if gsnap.has_nvidia {
        let nv_txt = if gsnap.nv_d3cold {
            "dGPU 0W".to_string()
        } else {
            format!("NV {:.0}%", gsnap.nv_load_pct.round())
        };
        ui.cv.text_right(
            ui.f,
            PX,
            R::new(gpu_r.right() - 88, gpu_r.y + 24, 78, 16),
            &nv_txt,
            crate::gpuproc::NVIDIA_GREEN,
        );
    }
    let gbw = (gpu_r.w - 30) / 2;
    draw_mini_bar(ui, R::new(gpu_r.x + 12, gpu_r.bottom() - 10, gbw, 4), gsnap.intel_load_pct / 100.0, crate::gpuproc::INTEL_BLUE);
    draw_mini_bar(
        ui,
        R::new(gpu_r.x + 18 + gbw, gpu_r.bottom() - 10, gbw, 4),
        if gsnap.nv_d3cold { 0.0 } else { gsnap.nv_load_pct / 100.0 },
        crate::gpuproc::NVIDIA_GREEN,
    );
    ui.zone(gpu_r, Act::Popup("gpuproc"), Cur::Pointer);
    y + 68
}


fn draw_usage(ui: &mut Ui, _st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let snap = crate::usage::snapshot(4);
    let card_h = 144;
    let card = R::new(b.x, y, b.w, card_h);
    ui.cv.rounded_fill(card, 4, t.surface);
    ui.cv.rounded_outline(card, 4, 1, t.border);

    ui.cv.text_in(ui.f, PX, R::new(card.x + 12, card.y + 8, 96, 16), "APP USAGE", t.text_faint);
    let total_txt = format!("Today {}", crate::usage::fmt_dur(snap.total_secs));
    ui.cv.text_right(
        ui.f,
        PX,
        R::new(card.x + 110, card.y + 8, (card.w - 150).max(60), 16),
        &total_txt,
        t.text_hi,
    );

    let rst_r = R::new(card.right() - 28, card.y + 6, 22, 20);
    let rhov = ui.hover(rst_r);
    ui.cv.rounded_fill(rst_r, 3, if rhov { t.surface_hi } else { t.surface });
    ui.cv.icon("restore", rst_r.x + 4, rst_r.y + 3, 2, if rhov { t.red } else { t.text_dim });
    ui.zone(rst_r, Act::SideUsageReset, Cur::Pointer);

    ui.cv.fill(R::new(card.x + 10, card.y + 28, (card.w - 20).max(20), 1), t.border.alpha(0.55));

    if snap.top.is_empty() {
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(card.x + 12, card.y + 42, (card.w - 24).max(60), 20),
            "Tracking focused apps...",
            t.text_faint,
        );
        return y + card_h + 12;
    }

    let max_secs = snap.top.first().map(|x| x.1).unwrap_or(1).max(1);
    let colors = [t.red, t.ember, t.ok, t.text_dim];
    let mut ry = card.y + 34;
    for (idx, (app_id, secs)) in snap.top.iter().enumerate() {
        let name = crate::usage::pretty_name(app_id);
        let dur = crate::usage::fmt_dur(*secs);
        let active = *app_id == snap.active_app;
        ui.app_icon(app_id, card.x + 12, ry + 1, 14, 1.0);
        if active {
            ui.cv.fill(R::new(card.x + 30, ry + 5, 5, 5), t.ok);
        }
        let tx = if active { card.x + 39 } else { card.x + 31 };
        let tw = (card.w - (tx - card.x) - 66).max(40);
        ui.cv.text_in(ui.f, PX, R::new(tx, ry, tw, 15), &name, if active { t.text_hi } else { t.text });
        ui.cv.text_right(ui.f, PX, R::new(card.right() - 64, ry, 52, 15), &dur, t.text_dim);

        let frac = (*secs as f32 / max_secs as f32).clamp(0.03, 1.0);
        draw_mini_bar(
            ui,
            R::new(card.x + 12, ry + 17, (card.w - 24).max(30), 4),
            frac,
            colors[idx.min(colors.len() - 1)],
        );
        ry += 26;
    }
    y + card_h + 12
}

fn draw_media(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    if st.media.title.is_empty() {
        return y;
    }
    let t = ui.t;
    let mr = R::new(b.x, y, b.w, 60);
    ui.cv.rounded_fill(mr, 4, t.surface);
    ui.cv.rounded_outline(mr, 4, 1, t.border);
    let art_r = R::new(mr.x + 6, mr.y + 6, 48, 48);
    match st.art.get(&st.media.art).cloned().flatten() {
        Some(img) => {
            ui.cv.image_scaled(&img, art_r, 1.0);
            ui.cv.outline(art_r, t.border, 1);
        }
        None => {
            ui.cv.fill(art_r, t.code_bg);
            ui.cv.icon("music", art_r.x + 17, art_r.y + 17, 2, t.red);
        }
    }
    let bw = 28;
    let tx = art_r.right() + 10;
    let tw = (mr.right() - tx - 3 * (bw + 4) - 8).max(40);
    let tr = R::new(tx, mr.y + 6, tw, mr.h - 12);
    let thov = ui.hover(tr);
    ui.cv.text_in(ui.f, PX, R::new(tx, mr.y + 10, tw, 18), &st.media.title, if thov { t.text_hi } else { t.text });
    let msub = if st.media.artist.is_empty() {
        if st.media.playing() { "Playing" } else { "Paused" }
    } else {
        &st.media.artist
    };
    ui.cv.text_in(ui.f, PX, R::new(tx, mr.y + 31, tw, 16), msub, t.text_dim);
    ui.zone(tr, Act::Popup("media"), Cur::Pointer);

    let mut bx = mr.right() - 3 * (bw + 4) - 6;
    for (ic, act) in [
        ("prev", Act::MediaPrev),
        (if st.media.playing() { "pause" } else { "play" }, Act::MediaPlay),
        ("next", Act::MediaNext),
    ] {
        let br = R::new(bx, mr.cy() - bw / 2, bw, bw);
        let main = matches!(act, Act::MediaPlay);
        let bh = ui.hover(br);
        ui.cv.rounded_fill(br, 4, if main { t.red } else if bh { t.surface_hi } else { t.panel });
        ui.cv.rounded_outline(br, 4, 1, if bh { t.ember } else { t.border });
        ui.cv.icon(ic, br.x + 7, br.y + 7, 2, if main { t.on_accent } else { t.text });
        ui.zone(br, act, Cur::Pointer);
        bx += bw + 4;
    }
    y + 72
}

fn draw_notifs(ui: &mut Ui, st: &State, b: R, y0: i32, alloc_h: i32) -> i32 {
    if alloc_h < 68 {
        return y0;
    }
    let t = ui.t;
    let mut y = y0;
    ui.cv.fill(R::new(b.x, y, b.w, 1), t.border.alpha(0.65));
    y += 10;

    let n = st.notifs.history.len();
    ui.cv.icon(if st.set.dnd { "bellx" } else { "bell" }, b.x + 2, y + 4, 2, t.red);
    let n_title = if n > 0 {
        format!("Notifications ({n})")
    } else {
        "Notifications".to_string()
    };
    ui.cv.text_in(ui.f, PX, R::new(b.x + 24, y, b.w - 110, 22), &n_title, t.text_hi);
    let clr_r = R::new(b.right() - 78, y - 1, 78, 24);
    ui.button(clr_r, "Clear all", "", Tone::Ghost, false, n > 0, Act::NotifClear);
    y += 30;

    let list_bottom = (y0 + alloc_h - 10).max(y + 24);
    let list_r = R::new(b.x, y, b.w, (list_bottom - y).max(20));
    ui.zone(list_r, Act::SideNotifScroll, Cur::Default);

    if n == 0 {
        ui.cv.rounded_fill(list_r, 4, t.surface.alpha(0.55));
        ui.cv.rounded_outline(list_r, 4, 1, t.border.alpha(0.55));
        let mid_y = list_r.cy();
        ui.cv.icon("bell", list_r.x + list_r.w / 2 - 10, mid_y - 26, 3, t.border);
        ui.cv.text_center(ui.f, PX, R::new(list_r.x, mid_y + 4, list_r.w, 20), "All caught up", t.text_faint);
    } else {
        let max_sc = n.saturating_sub(3);
        let scroll = SIDE_NOTIF_SCROLL.with(|c| {
            let s = c.get().min(max_sc);
            c.set(s);
            s
        });
        ui.cv.push_clip(list_r);
        let mut ny = list_r.y;
        for note in st.notifs.history.iter().skip(scroll) {
            if ny + 44 > list_r.bottom() {
                break;
            }
            let card_h = if note.body.is_empty() { 54 } else { 72 };
            let cr = R::new(list_r.x, ny, list_r.w - if n > 4 { 6 } else { 0 }, card_h);
            let nhov = ui.hover(cr);
            ui.cv.pxbox(
                cr,
                &BoxStyle::new(
                    if nhov { t.surface_hi } else { t.surface },
                    if note.critical { t.ember } else { t.border },
                ),
            );
            ui.zone(cr, Act::NotifClick(note.id), Cur::Pointer);

            let mut nx = cr.x + 10;
            if !note.icon.is_empty() {
                let icon = note.icon.clone();
                ui.app_icon(&icon, nx, cr.y + 7, 16, 1.0);
                nx += 22;
            }
            let app = if note.app.is_empty() {
                "system".to_string()
            } else {
                note.app.to_lowercase()
            };
            let aw = ui.cv.text_in(ui.f, PX, R::new(nx, cr.y + 6, cr.w / 2, 18), &app, t.red);
            ui.cv.text_in(ui.f, PX, R::new(nx + aw + 8, cr.y + 6, 68, 18), &note.time, t.text_faint);
            ui.ghost(R::new(cr.right() - 26, cr.y + 5, 22, 20), "close", Act::NotifDel(note.id));
            ui.cv.text_in(ui.f, PX, R::new(cr.x + 10, cr.y + 27, cr.w - 20, 18), &note.summary, t.text_hi);
            if !note.body.is_empty() {
                ui.cv.text_in(
                    ui.f,
                    PX,
                    R::new(cr.x + 10, cr.y + 47, cr.w - 20, 18),
                    &note.body.replace('\n', " "),
                    t.text_dim,
                );
            }
            ny += card_h + 8;
        }
        ui.cv.pop_clip();

        if n > 4 && max_sc > 0 {
            let th = (list_r.h * 3 / n as i32).max(22).min(list_r.h);
            let ty = list_r.y + (list_r.h - th) * scroll as i32 / max_sc as i32;
            ui.cv.fill(R::new(list_r.right() - 2, ty, 2, th), t.red.alpha(0.75));
        }
    }
    y0 + alloc_h
}

fn draw_footer(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    ui.cv.fill(R::new(b.x, y, b.w, 1), t.border.alpha(0.70));
    let tab = active_tab();
    let actions: [(&str, &str, bool, Act); 4] = [
        ("home", "Main", tab == 0, Act::SideTab(0)),
        ("image", "Zen", tab == 1, Act::SideTab(1)),
        ("grid", "Deck", tab == 2, Act::SideTab(2)),
        ("power", "Power", false, Act::Power),
    ];

    if st.set.sidebar_footer_compact {
        let fgap = 6;
        let fw = (b.w - 3 * fgap) / 4;
        for (i, (ic, lbl, lit, act)) in actions.into_iter().enumerate() {
            let x = b.x + i as i32 * (fw + fgap);
            let w = if i == 3 { (b.right() - x).max(48) } else { fw };
            let fr = R::new(x, y + 8, w, 32);
            let hov = ui.hover(fr);
            let is_power = matches!(act, Act::Power);
            let bg = if lit {
                t.red
            } else if hov && is_power {
                t.blood
            } else if hov {
                t.surface_hi
            } else {
                t.surface
            };
            let bd = if lit {
                t.ember
            } else if hov {
                t.red
            } else {
                t.border
            };
            ui.cv.rounded_fill(fr, 4, bg);
            ui.cv.rounded_outline(fr, 4, 1, bd);
            let ic_col = if lit || (hov && is_power) {
                t.on_accent
            } else if hov {
                t.text_hi
            } else {
                t.text
            };
            let tx_col = if lit || (hov && is_power) {
                t.on_accent
            } else if hov {
                t.text_hi
            } else {
                t.text_dim
            };
            let tw = ui.f.width(PX, lbl);
            let content_w = 14 + 5 + tw;
            let sx = fr.x + ((fr.w - content_w) / 2).max(4);
            ui.cv.icon(ic, sx, fr.cy() - 7, 2, ic_col);
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(sx + 19, fr.y, (fr.right() - (sx + 19) - 3).max(12), fr.h),
                lbl,
                tx_col,
            );
            ui.zone(fr, act, Cur::Pointer);
        }
        return y + 42;
    }

    let fgap = 8;
    let fw = (b.w - 3 * fgap) / 4;
    for (i, (ic, lbl, lit, act)) in actions.into_iter().enumerate() {
        let fr = R::new(
            b.x + i as i32 * (fw + fgap),
            y + 8,
            if i == 3 { b.w - 3 * (fw + fgap) } else { fw },
            50,
        );
        let hov = ui.hover(fr);
        let is_power = matches!(act, Act::Power);
        let bg = if lit {
            t.red
        } else if hov && is_power {
            t.blood
        } else if hov {
            t.surface_hi
        } else {
            t.surface
        };
        let bd = if lit {
            t.ember
        } else if hov {
            t.red
        } else {
            t.border
        };
        ui.cv.rounded_fill(fr, 4, bg);
        ui.cv.rounded_outline(fr, 4, 1, bd);
        let ic_col = if lit || (hov && is_power) {
            t.on_accent
        } else if hov {
            t.text_hi
        } else {
            t.text
        };
        let tx_col = if lit || (hov && is_power) {
            t.on_accent
        } else if hov {
            t.text_hi
        } else {
            t.text_dim
        };
        ui.cv.icon(ic, fr.x + (fr.w - 14) / 2, fr.y + 8, 2, ic_col);
        ui.cv.text_center(ui.f, PX, R::new(fr.x + 2, fr.y + 27, fr.w - 4, 17), lbl, tx_col);
        ui.zone(fr, act, Cur::Pointer);
    }
    y + 62
}

// ── Smooth directional slide-in animation between Sidebar pages (P1 / P2 / P3, zero old-page ghosting) ──
#[derive(Clone, Copy)]
struct PageAnim {
    init: bool,
    cur_tab: u8,
    dir: i32,
    t0: Option<Instant>,
}

impl PageAnim {
    const fn empty() -> Self {
        Self {
            init: false,
            cur_tab: 0,
            dir: 1,
            t0: None,
        }
    }
}

thread_local! {
    static PAGE_ANIM: std::cell::Cell<PageAnim> = const { std::cell::Cell::new(PageAnim::empty()) };
}

fn reset_page_anim() {
    PAGE_ANIM.with(|c| {
        let mut a = c.get();
        a.init = false;
        a.t0 = None;
        c.set(a);
    });
}

/// Returns `(incoming_ox, incoming_alpha, animating)`.
/// Draws only the incoming page so opaque gallery images from the previous page never ghost through.
fn page_anim_eval(tab: u8, w: i32, anim_on: bool, anim_speed: f32) -> (i32, f32, bool) {
    PAGE_ANIM.with(|c| {
        let mut a = c.get();
        if !a.init {
            a.init = true;
            a.cur_tab = tab;
            a.t0 = None;
            c.set(a);
            return (0, 1.0, false);
        }
        if a.cur_tab != tab {
            if anim_on {
                a.dir = if tab > a.cur_tab { 1 } else { -1 };
                a.cur_tab = tab;
                a.t0 = Some(Instant::now());
            } else {
                a.cur_tab = tab;
                a.t0 = None;
            }
            c.set(a);
        }
        let Some(t0) = a.t0 else {
            return (0, 1.0, false);
        };
        if !anim_on {
            a.t0 = None;
            c.set(a);
            return (0, 1.0, false);
        }
        let dur_ms = (200.0 * anim_speed.clamp(0.4, 2.0)).clamp(100.0, 360.0);
        let p = (t0.elapsed().as_secs_f32() * 1000.0 / dur_ms).clamp(0.0, 1.0);
        if p >= 1.0 {
            a.t0 = None;
            c.set(a);
            return (0, 1.0, false);
        }
        let ease = 1.0 - (1.0 - p).powi(4);
        let travel = ((w * 18 / 100).clamp(44, 96)) as f32;
        let in_ox = ((1.0 - ease) * travel).round() as i32 * a.dir;
        let in_alpha = (0.15 + 0.85 * ease).clamp(0.0, 1.0);
        (in_ox, in_alpha, true)
    })
}

fn draw_page_body(ui: &mut Ui, st: &State, b: R, tab: u8, editing: bool, record_slots: bool) -> i32 {
    let visible = page_modules(&st.set, tab);
    let anim_on = st.set.animations && !st.set.lite;

    let drawer_mods: Vec<&'static str> = visible
        .iter()
        .copied()
        .filter(|id| is_drawer_mod(id))
        .collect();
    let has_drawer = !drawer_mods.is_empty();
    let (ctrl_open, ctrl_k, ctrl_anim) = if !has_drawer {
        (false, 0.0, false)
    } else {
        controls_state(anim_on)
    };
    if ctrl_anim && record_slots {
        ui.anim = true;
    } else if ctrl_anim && !editing {
        ui.anim = true;
    }
    let raw_drawer_h: i32 = drawer_mods.iter().map(|id| fixed_mod_height(st, id)).sum();
    let drawer_body_h = ((raw_drawer_h as f32) * ctrl_k).round() as i32;
    let drawer_total_h = if has_drawer { 48 + drawer_body_h } else { 0 };

    let base_fixed_h: i32 = visible
        .iter()
        .filter(|id| !is_drawer_mod(id))
        .map(|id| fixed_mod_height(st, id))
        .sum::<i32>()
        + drawer_total_h;
    let has_notifs = visible.contains(&"notifs");
    let show_gallery = visible.contains(&"gallery");
    let foot_h = footer_height(st);
    let page_slots = if show_gallery {
        gallery_slots_on_page(&st.set, tab)
    } else {
        vec![]
    };

    let showcase_gal = tab > 0 && show_gallery && !has_notifs && !has_drawer;
    if !showcase_gal {
        let _ = page_scroll_get(tab, 0);
    }

    let mut slot_allocs: Vec<(usize, i32)> = Vec::with_capacity(page_slots.len());
    let mut total_gal_h = 0i32;
    if show_gallery && !showcase_gal {
        if page_slots.is_empty() {
            total_gal_h = 0;
        } else {
            let reserve_notifs = if has_notifs { 150 } else { 0 };
            let n = page_slots.len() as i32;
            let avail_all = (b.h - base_fixed_h - reserve_notifs).max(GALLERY_MIN_H + 10);
            let per_max = if n == 1 {
                avail_all.min((b.h * 58 / 100).max(300)).max(GALLERY_MIN_H + 10)
            } else {
                (avail_all / n).max(GALLERY_MIN_H + 10)
            };
            for &slot in &page_slots {
                let target_slot = gallery_slot_height(st, slot, b.w, per_max);
                let list = gallery_list(&st.set, slot);
                let g_idx = if list.is_empty() { 0 } else { gallery_idx(&st.set, slot) % list.len() };
                let (morphed, h_anim) = gallery_morph_slot_h(slot, g_idx, target_slot, anim_on);
                if h_anim {
                    ui.anim = true;
                }
                let normal_h = ((morphed as f32) * (1.0 - ctrl_k)).round() as i32;
                let edit_h = morphed.min(200);
                let ek = edit_anim_k();
                let h_now = if ek <= 0.001 {
                    normal_h
                } else if ek >= 0.999 {
                    edit_h
                } else {
                    (normal_h as f32 + (edit_h - normal_h) as f32 * ek).round() as i32
                };
                slot_allocs.push((slot, h_now));
                total_gal_h += h_now;
            }
        }
    }
    let fixed_h = base_fixed_h + total_gal_h;
    let notifs_h = if has_notifs {
        (b.h - fixed_h).max(if editing { 96 } else { 0 })
    } else {
        0
    };

    let draw_edit_handle = |ui: &mut Ui, id: &'static str, y0: i32, y1: i32| {
        if !editing || y1 <= y0 {
            return;
        }
        if record_slots {
            edit_record_slot(id, y0, y1);
        }
        if id == "footer" {
            return;
        }
        let mr = R::new(b.x - 2, y0, b.w + 4, (y1 - y0 - 4).max(24));
        ui.cv.rounded_outline(mr, 4, 1, ui.t.red.alpha(0.50));
        let handle = R::new(mr.x + 4, mr.y + 4, 22, 20);
        let hhov = ui.hover(handle);
        ui.cv.rounded_fill(handle, 3, crate::gfx::C::hex(0x0a0b0e).alpha(if hhov { 0.92 } else { 0.74 }));
        ui.cv.icon("drag", handle.x + 4, handle.y + 3, 2, if hhov { ui.t.red } else { crate::gfx::C::hex(0xf4f5f8) });
        ui.zone(handle, Act::SideEditDrag(id), Cur::Grab);
    };

    let mut y = b.y;
    let mut drew_drawer = false;

    for &id in &visible {
        if id == "footer" {
            continue;
        }
        if is_drawer_mod(id) {
            if !drew_drawer {
                drew_drawer = true;
                let cy0 = y;
                y = draw_controls_header(ui, st, b, y, ctrl_open);
                if editing && record_slots && drawer_body_h <= 0 {
                    if let Some(&first_dm) = drawer_mods.first() {
                        edit_record_slot(first_dm, cy0, y);
                    }
                }
                if drawer_body_h > 0 {
                    let body_y = y;
                    let clip_r = R::new(b.x, body_y, b.w, drawer_body_h);
                    ui.cv.rounded_fill(
                        R::new(b.x - 6, body_y, 2, (drawer_body_h - 10).max(4)),
                        1,
                        ui.t.red.alpha(0.65 * ctrl_k),
                    );
                    let clipping = ctrl_k < 0.999;
                    if clipping {
                        ui.cv.push_clip(clip_r);
                    }
                    let z0 = ui.zones.len();
                    let mut dy = body_y;
                    for dm in &drawer_mods {
                        let my0 = dy;
                        dy = match *dm {
                            "toggles" => draw_toggles(ui, st, b, dy),
                            "sliders" => draw_sliders(ui, st, b, dy),
                            "profiles" => draw_profiles(ui, st, b, dy),
                            "stats" => draw_stats(ui, st, b, dy),
                            "gamemode" => draw_gamemode(ui, st, b, dy),
                            "dns" => draw_dns(ui, st, b, dy),
                            _ => dy,
                        };
                        draw_edit_handle(ui, *dm, my0, dy);
                    }
                    if ctrl_k < 0.85 {
                        ui.zones.truncate(z0);
                    }
                    if clipping {
                        ui.cv.pop_clip();
                    }
                    y = body_y + drawer_body_h;
                }
            }
            continue;
        }
        let y0 = y;
        y = match id {
            "header" => draw_header(ui, st, b, y),
            "gamemode" => draw_gamemode(ui, st, b, y),
            "dns" => draw_dns(ui, st, b, y),
            "gallery" => {
                if showcase_gal {
                    let media_reserve = if visible.contains(&"media") && !st.media.title.is_empty() { 72 } else { 0 };
                    let view_h = (b.bottom() - foot_h - y - media_reserve).max(140);
                    let view_r = R::new(b.x, y, b.w, view_h);
                    if page_slots.is_empty() {
                        let _ = page_scroll_get(tab, 0);
                        y
                    } else {
                        let n = page_slots.len() as i32;
                        let per_max = if n == 1 {
                            view_h.min((b.h * 76 / 100).max(340)).max(GALLERY_MIN_H + 10)
                        } else if n == 2 {
                            (view_h / 2).max(200)
                        } else {
                            340
                        };
                        let mut heights: Vec<(usize, i32)> = Vec::with_capacity(page_slots.len());
                        let mut total_h = 0i32;
                        for &slot in &page_slots {
                            let target_slot = gallery_slot_height(st, slot, b.w, per_max);
                            let list = gallery_list(&st.set, slot);
                            let g_idx = if list.is_empty() { 0 } else { gallery_idx(&st.set, slot) % list.len() };
                            let (morphed, h_anim) = gallery_morph_slot_h(slot, g_idx, target_slot, anim_on);
                            if h_anim {
                                ui.anim = true;
                            }
                            heights.push((slot, morphed));
                            total_h += morphed;
                        }
                        let max_sc = (total_h - view_h).max(0);
                        let sc = page_scroll_get(tab, max_sc);
                        let content_b = if max_sc > 0 { R::new(b.x, b.y, (b.w - 6).max(120), b.h) } else { b };
                        if max_sc > 0 {
                            ui.zone(view_r, Act::SidePageScroll, Cur::Default);
                        }
                        ui.cv.push_clip(view_r);
                        let mut gy = y - sc;
                        for (slot, alloc) in heights {
                            if gy + alloc >= view_r.y - 8 && gy <= view_r.bottom() + 8 {
                                let _ = draw_gallery(ui, st, slot, content_b, gy, alloc);
                            }
                            gy += alloc;
                        }
                        ui.cv.pop_clip();
                        if max_sc > 0 {
                            let track = R::new(b.right() - 3, view_r.y + 2, 3, (view_r.h - 4).max(20));
                            ui.cv.rounded_fill(track, 1, ui.t.border.alpha(0.35));
                            let th = ((track.h as f32 * view_h as f32 / total_h.max(1) as f32).round() as i32).clamp(24, track.h);
                            let ty = track.y + ((track.h - th) as f32 * sc as f32 / max_sc.max(1) as f32).round() as i32;
                            ui.cv.rounded_fill(R::new(track.x, ty, track.w, th), 1, ui.t.red.alpha(0.75));
                        }
                        view_r.bottom()
                    }
                } else if page_slots.is_empty() {
                    y
                } else {
                    let mut gy = y;
                    for &(slot, alloc) in &slot_allocs {
                        gy = draw_gallery(ui, st, slot, b, gy, alloc);
                    }
                    gy
                }
            }
            "usage" => draw_usage(ui, st, b, y),
            "media" => draw_media(ui, st, b, y),
            "notifs" => draw_notifs(ui, st, b, y, notifs_h),
            _ => y,
        };
        draw_edit_handle(ui, id, y0, y);
    }
    y
}

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let tab = active_tab();
    let anim_on = st.set.animations && !st.set.lite;
    let editing = edit_mode();
    let foot_h = footer_height(st);

    if editing {
        SIDE_EDIT.with(|c| {
            let mut s = c.get();
            s.sidebar_x = b.x;
            s.sidebar_w = b.w;
            c.set(s);
        });
        SIDE_SLOTS.with(|sl| sl.borrow_mut().clear());
    }

    let (in_ox, in_alpha, page_animating) =
        page_anim_eval(tab, b.w, anim_on, st.set.anim_speed);
    if page_animating {
        ui.anim = true;
    }

    let y_after = if page_animating {
        let content_h = (b.h - foot_h + 6).max(60);
        let clip_r = R::new(b.x - 4, b.y - 4, b.w + 8, content_h);
        ui.cv.push_clip(clip_r);
        let (ox0, op0) = (ui.cv.ox, ui.cv.opacity);

        ui.cv.ox = ox0 + in_ox;
        ui.cv.opacity = op0 * in_alpha;
        let yy = draw_page_body(ui, st, b, tab, editing, editing);

        ui.cv.ox = ox0;
        ui.cv.opacity = op0;
        ui.cv.pop_clip();
        yy
    } else {
        draw_page_body(ui, st, b, tab, editing, editing)
    };

    // Footer + page switcher tabs stay rock-steady and crisp at the bottom during page slides
    let fy = y_after.max(b.bottom() - foot_h);
    let _ = draw_footer(ui, st, b, fy);
}

#[derive(Clone, Copy)]
struct DragState {
    active: bool,
    ox: i32,
    snap_from: i32,
    snap_at: Option<Instant>,
    close_from: i32,
    closed_at: Option<Instant>,
}

impl DragState {
    const fn empty() -> Self {
        Self {
            active: false,
            ox: 0,
            snap_from: 0,
            snap_at: None,
            close_from: 0,
            closed_at: None,
        }
    }
}

thread_local! {
    static DRAG: std::cell::Cell<DragState> = const { std::cell::Cell::new(DragState::empty()) };
}

pub fn drag_reset() {
    DRAG.with(|c| {
        let mut st = c.get();
        st.active = false;
        st.ox = 0;
        st.snap_from = 0;
        st.snap_at = None;
        st.close_from = 0;
        c.set(st);
    });
}

pub fn drag_update(dx: f64, w: i32) {
    DRAG.with(|c| {
        let mut st = c.get();
        st.active = true;
        st.snap_at = None;
        st.ox = (dx.round() as i32).clamp(0, w.max(1));
        c.set(st);
    });
}

/// Finish a drag-right gesture; returns `true` when pulled past the dismiss threshold.
pub fn drag_finish(w: i32) -> bool {
    DRAG.with(|c| {
        let mut st = c.get();
        let ox = st.ox;
        st.active = false;
        st.ox = 0;
        let thresh = ((w as f32) * 0.24).round().clamp(72.0, 140.0) as i32;
        if ox >= thresh {
            st.close_from = ox;
            st.snap_at = None;
            c.set(st);
            true
        } else if ox > 0 {
            st.snap_from = ox;
            st.snap_at = Some(Instant::now());
            c.set(st);
            false
        } else {
            c.set(st);
            false
        }
    })
}

pub fn mark_closed() {
    reset_page_anim();
    DRAG.with(|c| {
        let mut st = c.get();
        st.active = false;
        st.ox = 0;
        st.snap_at = None;
        st.closed_at = Some(Instant::now());
        c.set(st);
    });
}

pub fn hover_cooling() -> bool {
    DRAG.with(|c| {
        c.get()
            .closed_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    })
}

/// Compute horizontal slide offset (`ox`) and whether a snap-back animation needs another frame.
pub fn anim_ox(w: i32, k: f32, closing: bool, anim_on: bool) -> (i32, bool) {
    DRAG.with(|c| {
        let mut st = c.get();
        if closing {
            if !anim_on {
                return (w, false);
            }
            let from = st.close_from.clamp(0, w);
            let ox = (from as f32 + (1.0 - k) * (w - from).max(0) as f32).round() as i32;
            return (ox.clamp(0, w), false);
        }
        if st.active {
            return (st.ox.clamp(0, w), false);
        }
        if let Some(t0) = st.snap_at {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / 180.0).clamp(0.0, 1.0);
            if p >= 1.0 {
                st.snap_at = None;
                st.snap_from = 0;
                c.set(st);
                return (0, false);
            }
            let ease = 1.0 - (1.0 - p).powi(3);
            let cur = ((st.snap_from as f32) * (1.0 - ease)).round() as i32;
            return (cur.clamp(0, w), true);
        }
        if !anim_on {
            (0, false)
        } else {
            let d = ((1.0 - k) * w as f32).round() as i32;
            (d.max(0), false)
        }
    })
}

/// Settings -> Desktop -> Sidebar tab
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "Sidebar");

    let frac = ((s.sidebar_width - 320) as f32 / 320.0).clamp(0.0, 1.0);
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "Sidebar width",
        frac,
        &format!("{} px", s.sidebar_width),
        32,
        Act::SSlider("sidebar_width", 320.0, 640.0, 32),
    );
    y += 48;

    let pw = (b.w - 20) / 3;
    for (i, (val, lbl, act)) in [
        (360, "Compact · 360px", "sidebar_w_360"),
        (430, "Default · 430px", "sidebar_w_430"),
        (520, "Wide · 520px", "sidebar_w_520"),
    ]
    .into_iter()
    .enumerate()
    {
        let pr = R::new(b.x + i as i32 * (pw + 10), y, if i == 2 { b.w - 2 * (pw + 10) } else { pw }, 28);
        let sel = (s.sidebar_width - val).abs() <= 5;
        ui.button(
            pr,
            lbl,
            "",
            if sel { Tone::Primary } else { Tone::Plain },
            sel,
            true,
            Act::SCycle(act),
        );
    }
    y += 44;

    let gcount = s.sidebar_galleries.len();
    let g_hdr = format!("Zen Galleries ({gcount})");
    y = crate::settings::title(ui, b.x, y, b.w, &g_hdr);
    let gw3 = (b.w - 20) / 3;
    for (i, (page, lbl)) in [
        (0u8, "Add to P1 · Main"),
        (1u8, "Add to P2 · Zen"),
        (2u8, "Add to P3 · Deck"),
    ]
    .into_iter()
    .enumerate()
    {
        let gr = R::new(b.x + i as i32 * (gw3 + 10), y, if i == 2 { b.w - 2 * (gw3 + 10) } else { gw3 }, 28);
        ui.button(
            gr,
            lbl,
            "plus",
            Tone::Primary,
            false,
            true,
            Act::SSideGalAdd(page),
        );
    }
    y += 38;

    if gcount == 0 {
        let rr = R::new(b.x, y, b.w, 34);
        ui.cv.rounded_fill(rr, 4, t.surface.alpha(0.65));
        ui.cv.rounded_outline(rr, 4, 1, t.border);
        ui.cv.text_center(ui.f, PX, rr, "No galleries yet — click any Add button above", t.text_dim);
        y += 38;
    } else {
        for (slot, gal) in s.sidebar_galleries.iter().enumerate() {
            let rr = R::new(b.x, y, b.w, 34);
            ui.cv.rounded_fill(rr, 4, t.surface);
            ui.cv.rounded_outline(rr, 4, 1, t.border);
            let n_imgs = gal.images.len();
            let meta = if n_imgs == 0 {
                format!("Gallery {}  ·  Empty", slot + 1)
            } else if n_imgs == 1 {
                format!("Gallery {}  ·  1 image", slot + 1)
            } else {
                format!("Gallery {}  ·  {n_imgs} images", slot + 1)
            };
            let del_r = R::new(rr.right() - 30, rr.y + 5, 24, 24);
            let clr_r = R::new(del_r.x - 54, rr.y + 5, 50, 24);
            let p3_r = R::new(clr_r.x - 40, rr.y + 5, 36, 24);
            let p2_r = R::new(p3_r.x - 40, rr.y + 5, 36, 24);
            let p1_r = R::new(p2_r.x - 40, rr.y + 5, 36, 24);
            ui.cv.text_in(ui.f, PX, R::new(rr.x + 12, rr.y, (p1_r.x - rr.x - 16).max(70), rr.h), &meta, t.text_hi);
            let cur_p = gal.page.min(2);
            for (p_idx, pr, plbl) in [(0u8, p1_r, "P1"), (1u8, p2_r, "P2"), (2u8, p3_r, "P3")] {
                let sel = cur_p == p_idx;
                ui.button(
                    pr,
                    plbl,
                    "",
                    if sel { Tone::Primary } else { Tone::Plain },
                    sel,
                    true,
                    Act::SSideGalPage(slot, p_idx),
                );
            }
            ui.button(clr_r, "Clear", "", Tone::Ghost, false, n_imgs > 0, Act::SSideGalClear(slot));
            ui.button(del_r, "", "close", Tone::Ghost, false, true, Act::SSideGalDel(slot));
            y += 38;
        }
    }
    y += 10;

    y = crate::settings::title(ui, b.x, y, b.w, "Bottom bar layout");
    let fw2 = (b.w - 10) / 2;
    for (i, (is_cmp, lbl, act)) in [
        (true, "Compact · 1-line", "sidebar_footer_compact"),
        (false, "Tiles · tall", "sidebar_footer_tiles"),
    ]
    .into_iter()
    .enumerate()
    {
        let fr = R::new(b.x + i as i32 * (fw2 + 10), y, if i == 1 { b.w - fw2 - 10 } else { fw2 }, 28);
        let sel = s.sidebar_footer_compact == is_cmp;
        ui.button(
            fr,
            lbl,
            "",
            if sel { Tone::Primary } else { Tone::Plain },
            sel,
            true,
            Act::SCycle(act),
        );
    }
    y += 44;

    y = crate::settings::title(ui, b.x, y, b.w, "Gestures & empty desktop");
    ui.toggle(
        R::new(b.x, y, b.w, 42),
        "Hover right edge on empty desktop",
        "Auto-open at the right bezel only when the workspace has no windows",
        s.sidebar_hover_empty,
        Act::SBool("sidebar_hover_empty"),
    );
    y += 48;
    ui.toggle(
        R::new(b.x, y, b.w, 42),
        "Drag right to close",
        "Grab the left-edge handle or empty drawer area and pull right to dismiss",
        s.sidebar_drag_close,
        Act::SBool("sidebar_drag_close"),
    );
    y += 54;

    // ── Modules Rearrangement & Visibility ──────────────────────────────────
    y = crate::settings::title(ui, b.x, y, b.w, "Modules — order & visibility");
    let mods = ordered_modules(s);
    let total = mods.len();
    for (idx, id) in mods.into_iter().enumerate() {
        let (_, name, desc) = ALL_MODULES
            .iter()
            .find(|(k, _, _)| *k == id)
            .copied()
            .unwrap_or((id, id, ""));
        let vis = module_visible(s, id);
        let rr = R::new(b.x, y, b.w, 36);

        let down_r = R::new(rr.right() - 30, rr.y + 5, 26, 26);
        let up_r = R::new(down_r.x - 30, rr.y + 5, 26, 26);
        let vis_r = R::new(up_r.x - 66, rr.y + 5, 60, 26);
        let main_r = R::new(rr.x, rr.y, (vis_r.x - 6 - rr.x).max(60), rr.h);
        let hov = ui.hover(main_r);

        ui.cv.rounded_fill(
            rr,
            4,
            if !vis {
                t.code_bg.alpha(0.65)
            } else if hov {
                t.surface_hi
            } else {
                t.surface
            },
        );
        ui.cv.rounded_outline(
            rr,
            4,
            1,
            if hov {
                t.red.alpha(0.75)
            } else if vis {
                t.border
            } else {
                t.border.alpha(0.45)
            },
        );

        // Status indicator dot
        ui.cv.rounded_fill(
            R::new(rr.x + 12, rr.cy() - 4, 8, 8),
            4,
            if vis { t.red } else { t.border },
        );
        let nw = ui.cv.text_in(
            ui.f,
            PX,
            R::new(rr.x + 28, rr.y, 130, rr.h),
            name,
            if vis { t.text_hi } else { t.text_faint },
        );
        let dx = rr.x + 36 + nw;
        let dw = (main_r.right() - dx - 4).max(0);
        if dw > 40 {
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(dx, rr.y, dw, rr.h),
                desc,
                if vis { t.text_dim } else { t.text_faint },
            );
        }
        ui.zone(main_r, Act::SSideModToggle(id), Cur::Pointer);

        ui.button(
            vis_r,
            if vis { "Shown" } else { "Hidden" },
            "",
            if vis { Tone::Plain } else { Tone::Ghost },
            vis,
            true,
            Act::SSideModToggle(id),
        );
        ui.button(up_r, "", "up", Tone::Ghost, false, idx > 0, Act::SSideModMove(id, -1));
        ui.button(
            down_r,
            "",
            "down",
            Tone::Ghost,
            false,
            idx + 1 < total,
            Act::SSideModMove(id, 1),
        );
        y += 40;
    }

    y += 12;
    ui.button(
        R::new(b.x, y, 186, 32),
        "Open Sidebar Now",
        "left",
        Tone::Primary,
        false,
        true,
        Act::Popup("sidebar"),
    );
    ui.button(
        R::new(b.x + 196, y, 168, 32),
        "Reset layout",
        "restore",
        Tone::Plain,
        false,
        true,
        Act::SSideModReset,
    );
    y += 42;
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x, y, b.w, 20),
        "Niri bind:  yami-shell msg sidebar",
        t.text_faint,
    );
    ui.cv.reach = ui.cv.reach.max(y + 28);
}

impl App {

    /// Open native file/folder picker for any Sidebar Gallery slot (`0..N`).
    pub fn side_gallery_pick(&mut self, slot: usize, folder: bool) {
        if slot >= self.st.set.sidebar_galleries.len() {
            return;
        }
        let from = gallery_list(&self.st.set, slot)
            .last()
            .and_then(|p| std::path::Path::new(p).parent().map(std::path::Path::to_path_buf))
            .filter(|p| p.is_dir())
            .unwrap_or_else(yami_px::paths::pictures);
        self.close_popup();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let paths = pick_gallery_images(&from, folder);
            let _ = tx.send(crate::app::Msg::SideGalleryPicked(slot, paths));
        });
    }

    pub fn side_gallery_picked(&mut self, slot: usize, paths: Vec<String>) {
        if slot < self.st.set.sidebar_galleries.len() && !paths.is_empty() {
            let first_new = gallery_list(&self.st.set, slot).len();
            let mut added = false;
            if let Some(list) = gallery_list_mut(&mut self.st.set, slot) {
                for p in paths {
                    if !list.iter().any(|e| e == &p) {
                        list.push(p);
                        added = true;
                    }
                }
            }
            if added {
                let len = gallery_list(&self.st.set, slot).len();
                if let Some(ix) = gallery_idx_mut(&mut self.st.set, slot) {
                    *ix = first_new.min(len.saturating_sub(1));
                }
                self.settings_changed();
            }
        }
        let out = self.focus_out();
        if !out.is_empty() && !self.st.popup_is("sidebar") {
            self.open_popup("sidebar", &out, (0, 0));
        }
        self.dirty(&SKind::Popup);
    }

    pub fn side_gallery_current_path(&self, slot: usize) -> Option<String> {
        let list = gallery_list(&self.st.set, slot);
        let len = list.len();
        if len == 0 {
            return None;
        }
        Some(list[gallery_idx(&self.st.set, slot) % len].clone())
    }

    pub fn side_gallery_adjust_toggle(&mut self, slot: usize) {
        if gallery_list(&self.st.set, slot).is_empty() {
            return;
        }
        let next = !gallery_is_adjusting(slot);
        if next && gallery_fit(&self.st.set, slot) {
            if let Some(f) = gallery_fit_mut(&mut self.st.set, slot) {
                *f = false;
            }
            self.settings_changed();
        }
        gallery_set_adjusting(slot, next);
        self.dirty(&SKind::Popup);
    }

    pub fn side_gallery_apply_preset(&mut self, slot: usize, preset: u8) {
        if let Some(path) = self.side_gallery_current_path(slot) {
            let fy = match preset {
                0 => 0.10,
                1 => 0.28,
                2 => 0.50,
                _ => 0.80,
            };
            if gallery_fit(&self.st.set, slot) {
                if let Some(f) = gallery_fit_mut(&mut self.st.set, slot) {
                    *f = false;
                }
            }
            self.st.set.sidebar_gallery_focus.insert(path, [0.50, fy]);
            self.settings_changed();
            self.dirty(&SKind::Popup);
        }
    }

    /// Toggle visibility of a module on the ACTIVE sidebar page (P1, P2, or P3 independently).
    pub fn side_mod_toggle(&mut self, id: &'static str) {
        if id == "footer" {
            return;
        }
        let p = active_tab() as usize;
        let mut added = false;
        {
            let list = &mut self.st.set.sidebar_page_modules[p];
            if let Some(pos) = list.iter().position(|x| x == id) {
                list.remove(pos);
            } else {
                let insert_at = list.iter().position(|x| x == "footer").unwrap_or(list.len());
                list.insert(insert_at, id.to_string());
                added = true;
            }
        }
        if added && id == "gallery" && !self.st.set.sidebar_galleries.iter().any(|g| g.page == p as u8) {
            self.st.set.sidebar_galleries.push(crate::config::SidebarGallery {
                page: p as u8,
                ..Default::default()
            });
        }
        self.settings_changed();
        self.dirty(&SKind::Popup);
    }

    /// Remove (undrag) a module from the ACTIVE sidebar page when dragged back onto the Left Box.
    pub fn side_edit_remove(&mut self, id: &'static str) {
        if id == "footer" {
            return;
        }
        let p = active_tab() as usize;
        let before = self.st.set.sidebar_page_modules[p].len();
        self.st.set.sidebar_page_modules[p].retain(|x| x != id);
        if self.st.set.sidebar_page_modules[p].len() != before {
            self.settings_changed();
        }
        self.dirty(&SKind::Popup);
    }

    /// Place (or reorder) a module on the ACTIVE sidebar page at `drop_idx` and persist it.
    /// Dragging `gallery` directly from the Left Modules Box into the sidebar immediately adds a Gallery slot.
    pub fn side_edit_drop(&mut self, id: &'static str, drop_idx: usize, from_sidebar: bool) {
        let p = active_tab() as usize;
        let was_in_page = self.st.set.sidebar_page_modules[p].iter().any(|x| x == id);
        let vis_before: Vec<&'static str> = SIDE_SLOTS.with(|sl| {
            sl.borrow().iter().map(|&(k, _, _)| k).collect()
        });
        let anchor = vis_before
            .iter()
            .skip(drop_idx)
            .copied()
            .find(|&k| k != id);
        let mut list: Vec<String> = page_modules(&self.st.set, p as u8)
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        list.retain(|x| x != id);
        let footer_pos = list.iter().position(|x| x == "footer").unwrap_or(list.len());
        let insert_at = match anchor {
            Some("footer") => footer_pos,
            Some(a) => list.iter().position(|x| x == a).unwrap_or(footer_pos),
            None => footer_pos,
        };
        list.insert(insert_at.min(list.len()), id.to_string());
        self.st.set.sidebar_page_modules[p] = list;

        if id == "gallery" {
            let has_slot = self.st.set.sidebar_galleries.iter().any(|g| g.page == p as u8);
            if !has_slot || (!from_sidebar && was_in_page) {
                self.st.set.sidebar_galleries.push(crate::config::SidebarGallery {
                    page: p as u8,
                    ..Default::default()
                });
            }
        }

        self.settings_changed();
        self.dirty(&SKind::Popup);
    }

    /// Add a new gallery slot on `page` and ensure `gallery` is enabled on that page.
    pub fn side_gallery_add_to_page(&mut self, page: u8) {
        let p = page.min(2);
        self.st.set.sidebar_galleries.push(crate::config::SidebarGallery {
            page: p,
            ..Default::default()
        });
        let mods = &mut self.st.set.sidebar_page_modules[p as usize];
        if !mods.iter().any(|m| m == "gallery") {
            let pos = mods.iter().position(|m| m == "footer").unwrap_or(mods.len());
            mods.insert(pos, "gallery".to_string());
        }
        self.settings_changed();
        self.dirty(&SKind::Popup);
    }

    /// Delete gallery `slot` from the Left Modules Popup Gallery menu.
    pub fn side_gallery_remove_slot(&mut self, slot: usize) {
        if slot < self.st.set.sidebar_galleries.len() {
            self.st.set.sidebar_galleries.remove(slot);
            gallery_clear_slide_states();
            self.settings_changed();
            self.dirty(&SKind::Popup);
        }
    }


    pub fn side_gallery_reset_focus(&mut self, slot: usize) {
        if let Some(path) = self.side_gallery_current_path(slot) {
            if self.st.set.sidebar_gallery_focus.remove(&path).is_some() {
                self.settings_changed();
            }
            self.dirty(&SKind::Popup);
        }
    }

    pub fn side_gallery_enable_on_page(&mut self, page: u8) {
        let page = page.min(2);
        let new_slot = self.st.set.sidebar_galleries.len();
        self.st.set.sidebar_galleries.push(crate::config::SidebarGallery {
            page,
            ..Default::default()
        });
        self.settings_changed();
        self.side_gallery_pick(new_slot, false);
    }

    pub fn side_gallery_step(&mut self, slot: usize, delta: i32) {
        let len = gallery_list(&self.st.set, slot).len();
        if len <= 1 {
            return;
        }
        let cur = (gallery_idx(&self.st.set, slot) % len) as isize;
        let next = (cur + delta as isize).rem_euclid(len as isize) as usize;
        if let Some(ix) = gallery_idx_mut(&mut self.st.set, slot) {
            *ix = next;
        }
        self.settings_changed();
        self.dirty(&SKind::Popup);
    }

    pub fn side_gallery_del(&mut self, slot: usize) {
        let len = gallery_list(&self.st.set, slot).len();
        if len == 0 {
            return;
        }
        let idx = gallery_idx(&self.st.set, slot) % len;
        if let Some(list) = gallery_list_mut(&mut self.st.set, slot) {
            list.remove(idx);
        }
        let new_len = gallery_list(&self.st.set, slot).len();
        if let Some(ix) = gallery_idx_mut(&mut self.st.set, slot) {
            *ix = if new_len == 0 { 0 } else { idx.min(new_len - 1) };
        }
        self.settings_changed();
        self.dirty(&SKind::Popup);
    }

    /// Auto-close the sidebar after the pointer remains outside it for 3 seconds.
    pub fn sidebar_tick(&mut self) {
        if !self.st.popup_is("sidebar") {
            SIDE_LEAVE.with(|c| c.set(None));
            return;
        }
        let ptr_inside = self
            .ptr
            .is_some_and(|(sid, _, _)| matches!(self.surf_kind(sid), Some(SKind::Popup)));
        if ptr_inside || self.press.is_some() {
            SIDE_LEAVE.with(|c| c.set(None));
            return;
        }
        let should_close = SIDE_LEAVE.with(|c| {
            let now = Instant::now();
            let t0 = match c.get() {
                Some(t) => t,
                None => {
                    c.set(Some(now));
                    now
                }
            };
            t0.elapsed() >= Duration::from_secs(3)
        });
        if should_close {
            SIDE_LEAVE.with(|c| c.set(None));
            self.close_popup();
        }
    }

    /// Keep a 3px invisible right-edge hover trigger alive ONLY on an empty desktop when enabled.
    pub fn sync_sidebar_edge(&mut self) {
        let out = self.focus_out();
        let want = self.st.set.sidebar_hover_empty
            && !self.st.locked
            && !out.is_empty()
            && !self.st.popup_is("sidebar")
            && self.st.closing_popup.is_none()
            && self.st.modal.is_none()
            && !hover_cooling()
            && !self.st.niri.output_has_windows(&out);

        if !want {
            for id in self.find(&SKind::SideEdge) {
                self.destroy(id);
            }
            return;
        }

        for id in self.find(&SKind::SideEdge) {
            if self.surfs.get(&id).map(|s| s.output != out).unwrap_or(false) {
                self.destroy(id);
            }
        }
        if self.find(&SKind::SideEdge).is_empty() {
            let (_, oh) = self.output_size(&out);
            let (_, br, _, _) = self.bar_reserve(&out);
            let eh = if oh > 0 { (oh * 60 / 100).clamp(180, oh) } else { 480 };
            self.mk(
                SKind::SideEdge,
                &out,
                Layer::Top,
                "yami-side-edge",
                Anchor::RIGHT,
                (3, eh),
                (0, br, 0, 0),
                -1,
                KeyboardInteractivity::None,
            );
        }
    }
}
