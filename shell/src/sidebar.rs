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
    ("toggles", "Quick Toggles", "Wi-Fi, Bluetooth, Night Light, DND"),
    ("gamemode", "GPU Mode", "Auto (Hybrid), Intel (0W), or NVIDIA Mode"),
    ("dns", "DNS Switcher", "Auto, Cloudflare, Google & AdGuard (DoT)"),
    ("sliders", "Sliders", "Volume & brightness controls"),
    ("profiles", "Power Profiles", "Saver, Balanced & Performance"),
    ("stats", "System & GPU", "CPU, RAM, Intel iGPU & NVIDIA dGPU"),
    ("media", "Media Player", "Auto-collapsing track & playback"),
    ("notifs", "Notifications", "Scrollable notification history"),
    ("footer", "Quick Actions", "Mic, Caffeine, Shot, Lock & Power"),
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
            out.push(id);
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
    matches!(id, "toggles" | "sliders" | "profiles" | "stats")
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

    let chev_x = r.right() - 24;
    ui.cv.icon(
        if open { "up" } else { "down" },
        chev_x,
        r.cy() - 7,
        2,
        if open || hov { t.red } else { t.text_dim },
    );

    let gsnap = crate::gpuproc::snapshot();
    let cpu_p = (st.sys.cpu.clamp(0.0, 1.0) * 100.0).round() as i32;
    let stat_s = if gsnap.has_nvidia {
        if gsnap.nv_d3cold {
            format!("CPU {cpu_p}% · 0W")
        } else {
            format!("CPU {cpu_p}% · NV {:.0}%", gsnap.nv_load_pct.round())
        }
    } else {
        let mem_p = (st.sys.mem.clamp(0.0, 1.0) * 100.0).round() as i32;
        format!("CPU {cpu_p}% · RAM {mem_p}%")
    };
    let pw = ui.f.width(PX, &stat_s) + 14;
    let px = chev_x - 8 - pw;
    if px >= lx + 6 {
        let pr = R::new(px, r.cy() - 11, pw, 22);
        ui.cv.rounded_fill(pr, 4, t.code_bg.alpha(0.85));
        let pfg = if gsnap.has_nvidia && gsnap.nv_d3cold {
            crate::gpuproc::NVIDIA_GREEN
        } else {
            t.text_dim
        };
        ui.cv.text_center(ui.f, PX, pr, &stat_s, pfg);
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

/// Fallback static size when output dimensions are unavailable.
pub fn size(st: &State) -> (i32, i32) {
    (st.set.sidebar_width.clamp(320, 640), 900)
}

/// Full-height attached right-display drawer dimensions using the user's configured width.
pub fn size_for_output(st: &State, ow: i32, oh: i32) -> (i32, i32) {
    let max_w = if ow > 0 {
        (ow * 48 / 100).clamp(380, 640)
    } else {
        640
    };
    let w = st.set.sidebar_width.clamp(320, max_w);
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

fn fixed_mod_height(st: &State, id: &str) -> i32 {
    match id {
        "header" => 72,
        "toggles" => 144,
        "gamemode" => 98,
        "dns" => 94,
        "sliders" => 96,
        "profiles" => if st.prof.present { 46 } else { 0 },
        "stats" => 68,
        "media" => if st.media.title.is_empty() { 0 } else { 72 },
        "footer" => 62,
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
    let gap = 10;
    let cw = (b.w - gap) / 2;
    let ch = 60;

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
    y + ch + 14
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
    let caf = caffeine_on();
    let actions: [(&str, &str, bool, Act); 5] = [
        ("mic", if st.audio.mic_muted { "Muted" } else { "Mic" }, !st.audio.mic_muted, Act::MicMute),
        ("coffee", "Caffeine", caf, Act::SideCaffeine),
        ("camera", "Shot", false, Act::SideShot),
        ("lock", "Lock", false, Act::LockNow),
        ("power", "Power", false, Act::Power),
    ];
    let fgap = 8;
    let fw = (b.w - 4 * fgap) / 5;
    for (i, (ic, lbl, lit, act)) in actions.into_iter().enumerate() {
        let fr = R::new(
            b.x + i as i32 * (fw + fgap),
            y + 8,
            if i == 4 { b.w - 4 * (fw + fgap) } else { fw },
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

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let visible: Vec<&'static str> = ordered_modules(&st.set)
        .into_iter()
        .filter(|id| module_visible(&st.set, id))
        .collect();

    let drawer_mods: Vec<&'static str> = visible
        .iter()
        .copied()
        .filter(|id| is_drawer_mod(id))
        .collect();
    let has_drawer = !drawer_mods.is_empty();
    let (ctrl_open, ctrl_k, ctrl_anim) = if has_drawer {
        controls_state(st.set.animations && !st.set.lite)
    } else {
        (false, 0.0, false)
    };
    if ctrl_anim {
        ui.anim = true;
    }
    let raw_drawer_h: i32 = drawer_mods.iter().map(|id| fixed_mod_height(st, id)).sum();
    let drawer_body_h = ((raw_drawer_h as f32) * ctrl_k).round() as i32;
    let drawer_total_h = if has_drawer { 48 + drawer_body_h } else { 0 };

    let fixed_h: i32 = visible
        .iter()
        .filter(|id| !is_drawer_mod(id))
        .map(|id| fixed_mod_height(st, id))
        .sum::<i32>()
        + drawer_total_h;
    let has_notifs = visible.contains(&"notifs");
    let notifs_h = if has_notifs {
        (b.h - fixed_h).max(96)
    } else {
        0
    };

    let mut y = b.y;
    let mut drew_drawer = false;
    let last_idx = visible.len().saturating_sub(1);
    for (idx, id) in visible.into_iter().enumerate() {
        if is_drawer_mod(id) {
            if !drew_drawer {
                drew_drawer = true;
                y = draw_controls_header(ui, st, b, y, ctrl_open);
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
                        dy = match *dm {
                            "toggles" => draw_toggles(ui, st, b, dy),
                            "sliders" => draw_sliders(ui, st, b, dy),
                            "profiles" => draw_profiles(ui, st, b, dy),
                            "stats" => draw_stats(ui, st, b, dy),
                            _ => dy,
                        };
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
        y = match id {
            "header" => draw_header(ui, st, b, y),
            "gamemode" => draw_gamemode(ui, st, b, y),
            "dns" => draw_dns(ui, st, b, y),
            "media" => draw_media(ui, st, b, y),
            "notifs" => draw_notifs(ui, st, b, y, notifs_h),
            "footer" => {
                // If Quick Actions is the last visible module and Notifications is hidden, pin it cleanly to the bottom
                let fy = if !has_notifs && idx == last_idx {
                    y.max(b.bottom() - 62)
                } else {
                    y
                };
                draw_footer(ui, st, b, fy)
            }
            _ => y,
        };
    }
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
}

impl App {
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
