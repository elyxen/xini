// Ввод: мышь (зоны, перетаскивание, колесо; оверлей скриншота — первым) и клавиатура (той
// поверхности, у которой фокус).

use crate::app::*;
use crate::ui::{Act, Cur, Field, Zone};
use crate::audio;

use smithay_client_toolkit::{
    seat::{
        keyboard::{KeyEvent, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind},
    },
    shell::WaylandSurface,
};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_surface;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

impl App {
    // ── ввод ────────────────────────────────────────────────────────────────
    pub(crate) fn zone_at(&self, sid: u32, x: f64, y: f64) -> Option<Zone> {
        let zones = if sid >= LOCK_BASE {
            self.lock_surfs.get((sid - LOCK_BASE) as usize).map(|l| &l.zones)
        } else {
            self.surfs.get(&sid).map(|s| &s.zones)
        }?;
        zones.iter().rev().find(|z| z.r.contains(x, y)).cloned()
    }

    pub(crate) fn set_cursor(&mut self, c: Cur) {
        let shape = match c {
            Cur::Default => Shape::Default,
            Cur::Pointer => Shape::Pointer,
            Cur::Grab => Shape::Grabbing,
            Cur::Text => Shape::Text,
            Cur::Resize => Shape::SeResize,
        };
        if self.cursor_now == Some(shape) {
            return;
        }
        self.cursor_now = Some(shape);
        if let Some(d) = &self.cursor_dev {
            d.set_shape(self.enter_serial, shape);
        }
    }

    pub(crate) fn surf_of(&self, s: &wl_surface::WlSurface) -> Option<u32> {
        if let Some((i, _)) = self.surfs.iter().find(|(_, x)| x.layer.wl_surface() == s) {
            return Some(*i);
        }
        self.lock_surfs.iter().position(|l| l.s.wl_surface() == s).map(|i| LOCK_BASE + i as u32)
    }

    pub(crate) fn mark(&mut self, sid: u32) {
        if sid >= LOCK_BASE {
            if let Some(l) = self.lock_surfs.get_mut((sid - LOCK_BASE) as usize) {
                l.dirty = true;
            }
        } else if let Some(s) = self.surfs.get_mut(&sid) {
            s.dirty = true;
        }
    }

    pub fn surf_kind(&self, sid: u32) -> Option<SKind> {
        self.surfs.get(&sid).map(|s| s.kind.clone())
    }

    pub(crate) fn on_pointer(&mut self, e: &PointerEvent) {
        let Some(sid) = self.surf_of(&e.surface) else { return };
        let (x, y) = e.position;
        match e.kind {
            PointerEventKind::Enter { serial } => {
                match self.surf_kind(sid) {
                    Some(SKind::Dock | SKind::DockEdge) => self.dock_hover(true),
                    Some(SKind::SideEdge) => {
                        let out = self.surfs.get(&sid).map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out());
                        if self.st.set.sidebar_hover_empty
                            && !self.st.locked
                            && !self.st.popup_is("sidebar")
                            && self.st.closing_popup.is_none()
                            && self.st.modal.is_none()
                            && !crate::sidebar::hover_cooling()
                            && !self.st.niri.output_has_windows(&out)
                        {
                            self.open_popup("sidebar", &out, (0, 0));
                        }
                    }
                    Some(SKind::Menu) => {}
                    _ if self.st.dock_hover && self.st.menu.is_none() => self.dock_hover(false),
                    _ => {}
                }
                self.enter_serial = serial;
                self.cursor_now = None;
                self.ptr = Some((sid, x, y));
                let c = self.zone_at(sid, x, y).map(|z| z.cur).unwrap_or(Cur::Default);
                self.set_cursor(c);
                self.mark(sid);
                if let Some(SKind::Notifs) = self.surf_kind(sid) {
                    self.st.notifs.hover = true;
                }
            }
            PointerEventKind::Leave { .. } => {
                if matches!(self.surf_kind(sid), Some(SKind::Dock | SKind::DockEdge)) {
                    self.dock_hover(false);
                }
                if self.surf_kind(sid) == Some(SKind::Desktop) && crate::sidebar::desktop_marquee_end(sid) {
                    self.mark(sid);
                }
                if self.ptr.map(|p| p.0) == Some(sid) {
                    self.ptr = None;
                }
                self.mark(sid);
                if let Some(SKind::Notifs) = self.surf_kind(sid) {
                    self.st.notifs.hover = false;
                    self.st.notifs.resume();
                }
            }
            PointerEventKind::Motion { .. } => {
                let before = self.ptr.and_then(|p| if p.0 == sid { self.zone_at(sid, p.1, p.2) } else { None });
                self.ptr = Some((sid, x, y));
                if crate::launcher::carousel_drag_motion(&self.st, x as f32)
                    || crate::launcher::float_drag_motion(&mut self.st, x as f32, y as f32)
                {
                    self.set_cursor(Cur::Grab);
                    self.mark(sid);
                    return;
                }
                if crate::sidebar::desktop_marquee_motion(sid, x.round() as i32, y.round() as i32) {
                    self.mark(sid);
                    return;
                }
                if self.press.is_some() {
                    self.on_drag(x, y);
                    return;
                }
                let after = self.zone_at(sid, x, y);
                let c = after.as_ref().map(|z| z.cur).unwrap_or(Cur::Default);
                self.set_cursor(c);
                if before.as_ref().map(|z| (&z.act, z.r)) != after.as_ref().map(|z| (&z.act, z.r)) {
                    self.mark(sid);
                    if let Some(z) = &after {
                        self.on_hover(&z.act);
                    }
                }
            }
            PointerEventKind::Press { button, .. } => {
                self.ptr = Some((sid, x, y));
                if self.surf_kind(sid) == Some(SKind::Desktop) {
                    self.close_popup();
                    self.close_menu();
                    if button == 0x111 {
                        let out = self.surfs.get(&sid).map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out());
                        self.open_desktop_menu(&out, x.round() as i32, y.round() as i32);
                    } else if button == 0x110 {
                        crate::sidebar::desktop_marquee_start(sid, x.round() as i32, y.round() as i32);
                        self.mark(sid);
                    }
                    return;
                }
                if button == 0x111 && self.surf_kind(sid) == Some(SKind::Popup) && self.st.popup_is("sidebar") {
                    let z = self.zone_at(sid, x, y);
                    if !matches!(z.as_ref().map(|z| &z.act), Some(Act::NotifClick(_))) {
                        let (sx, sy) = self.surfs.get(&sid).map(|s| s.applied).unwrap_or((0, 0));
                        let out = self.surfs.get(&sid).map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out());
                        self.open_sidebar_menu(&out, sx + x.round() as i32, sy + y.round() as i32);
                        return;
                    }
                }
                if button == 0x110 && matches!(self.surf_kind(sid), Some(SKind::Modal)) {
                    if crate::launcher::carousel_drag_press(&self.st, x as f32, y as f32)
                        || crate::launcher::float_drag_press(&self.st, x as f32, y as f32)
                    {
                        self.mark(sid);
                    }
                }
                let z = self.zone_at(sid, x, y);
                let (sx, sy) = self.surfs.get(&sid).map(|s| s.applied).unwrap_or((0, 0));
                if let Some(z) = z {
                    // тащим от того места, где поверхность реально стоит
                    let start = (sx, sy);
                    self.press = Some(Press { sid, act: z.act.clone(), button, x, y, zone: z.r, ax: x + sx as f64, ay: y + sy as f64, moved: false, start, origin: (sx, sy) });
                    if z.act.is_drag() && button == 0x110 {
                        self.on_drag(x, y);
                    }
                    if z.act.is_drag() {
                        self.set_cursor(if matches!(z.act, Act::TSize(_)) { Cur::Resize } else { Cur::Grab });
                    }
                } else {
                    // клик мимо панели — по затемнению или ловцу: закрыть
                    match self.surf_kind(sid) {
                        Some(SKind::Dim) if self.st.modal == Some(Modal::Walls) => self.walls_back(),
                        // щелчок мимо мастера не закрывает его: сначала вопрос
                        Some(SKind::Dim) if self.st.welcome.is_some() => self.welcome_ask(),
                        Some(SKind::Dim) if self.st.modal == Some(Modal::Settings) => {
                            let near = self
                                .surfs
                                .iter()
                                .find(|(_, s)| s.kind == SKind::Modal && !s.closing)
                                .map(|(&msid, ms)| {
                                    let (ow, oh) = self.output_size(&ms.output);
                                    let (mx, my) = self
                                        .modal_at
                                        .filter(|m| m.0 == msid)
                                        .map(|m| m.1)
                                        .unwrap_or(((ow - ms.w) / 2, (oh - ms.h) / 2));
                                    let rise = crate::render::rise_of(&SKind::Modal, &self.st.set);
                                    let mh = (ms.h - rise).max(1);
                                    crate::settings::in_safe_click_radius(&self.st, ms.w, mh, x - mx as f64, y - my as f64)
                                })
                                .unwrap_or(false);
                            if !near {
                                self.close_modal();
                            }
                        }
                        Some(SKind::Dim) => self.close_modal(),
                        Some(SKind::Catcher) => {
                            self.close_popup();
                            self.close_menu();
                        }
                        _ => {}
                    }
                }
                self.mark(sid);
            }
            PointerEventKind::Release { button, .. } => {
                if button == 0x110 && crate::sidebar::desktop_marquee_end(sid) {
                    self.mark(sid);
                    return;
                }
                if button == 0x110
                    && (crate::launcher::carousel_drag_release(&self.st)
                        || crate::launcher::float_drag_release(&mut self.st))
                {
                    self.press = None;
                    self.set_cursor(Cur::Default);
                    self.mark(sid);
                    return;
                }
                let p = self.press.take();
                self.mark(sid);
                if let Some(p) = p {
                    if p.act.is_drag() {
                        self.on_drag_end(&p);
                        if p.moved {
                            return;
                        }
                    }
                    let z = self.zone_at(sid, x, y);
                    if z.map(|z| z.act == p.act).unwrap_or(false) && p.button == button {
                        let double = matches!(&self.last_click, Some((a, t)) if *a == p.act && t.elapsed() < Duration::from_millis(350));
                        self.last_click = Some((p.act.clone(), Instant::now()));
                        self.on_click(p.act, button, sid, p.zone, double);
                    }
                }
            }
            PointerEventKind::Axis { vertical, horizontal, .. } => {
                let d = if vertical.discrete != 0 { vertical.discrete as f64 } else if vertical.value120 != 0 { vertical.value120 as f64 / 120.0 } else { vertical.absolute / 15.0 };
                let dh = if horizontal.discrete != 0 { horizontal.discrete as f64 } else if horizontal.value120 != 0 { horizontal.value120 as f64 / 120.0 } else { horizontal.absolute / 15.0 };
                let is_discrete = vertical.discrete != 0 || horizontal.discrete != 0;
                if d.abs() < 0.01 && dh.abs() < 0.01 {
                    return;
                }
                if matches!(self.surf_kind(sid), Some(SKind::Modal))
                    && crate::launcher::float_wheel_scroll(&mut self.st, x as f32, y as f32, d as f32, dh as f32, is_discrete)
                {
                    self.mark(sid);
                    return;
                }
                if d.abs() < 0.01 {
                    return;
                }
                if matches!(self.surf_kind(sid), Some(SKind::Modal)) {
                    let step = if d > 0.0 { 1 } else { -1 };
                    if crate::launcher::quick_wheel_scroll(&mut self.st, x as f32, y as f32, step) {
                        self.st.launcher.sync_preview(self.tx.clone());
                        self.mark(sid);
                        return;
                    }
                    if crate::launcher::filter_pill_scroll(&self.st, x as f32, y as f32, step)
                        || crate::launcher::carousel_wheel_scroll(&self.st, x as f32, y as f32, step)
                    {
                        self.mark(sid);
                        return;
                    }
                }
                if let Some(z) = self.zone_at(sid, x, y) {
                    let d = if d > 0.0 { 1 } else { -1 };
                    // окно настроек: колесо листает вкладку, если есть куда (ползунки и числа под
                    // курсором не меняются сами, пока листаешь); листать нечего — как раньше
                    let settings = self.st.modal == Some(crate::app::Modal::Settings) && self.surfs.get(&sid).is_some_and(|s| s.kind == SKind::Modal);
                    if settings && matches!(z.act, Act::SSideScroll | Act::STab(_)) {
                        self.settings_side_scroll(d);
                    } else if !(settings && self.settings_scroll(d)) {
                        self.on_wheel(z.act, d);
                    }
                }
            }
        }
    }

    pub(crate) fn on_drag(&mut self, x: f64, y: f64) {
        if let Some((sid, true)) = self.press.as_mut().map(|p| {
            let is_sb = matches!(p.act, Act::LPage(_));
            if is_sb && (x - p.x).abs() + (y - p.y).abs() > 3.0 {
                p.moved = true;
            }
            (p.sid, is_sb)
        }) {
            if matches!(self.surf_kind(sid), Some(SKind::Modal))
                && crate::launcher::quick_scrollbar_scrub(&mut self.st, y as f32)
            {
                self.st.launcher.sync_preview(self.tx.clone());
                self.mark(sid);
                return;
            }
        }
        let Some(p) = self.press.as_mut() else { return };
        if (x - p.x).abs() + (y - p.y).abs() > 3.0 {
            p.moved = true;
        }
        let sid = p.sid;
        let act = p.act.clone();
        let zone = p.zone;
        let (sx, sy) = p.origin;
        let ax = x + sx as f64;
        let ay = y + sy as f64;
        let (dx, dy) = (ax - p.ax, ay - p.ay);
        let start = p.start;
        let frac = ((x - zone.x as f64) / zone.w.max(1) as f64).clamp(0.0, 1.0) as f32;
        match act {
            Act::SSlider(key, from, to, seg) => {
                let f = (frac * seg as f32).ceil() / seg as f32;
                self.slider_set(key, from + f * (to - from));
            }
            Act::VolSlider => audio::set_volume(frac as f64 * 1.0),
            // панель управления: ползунки стоят, клетки снизу вверх
            Act::CtlVol | Act::CtlBright => {
                let fy = (1.0 - (y - zone.y as f64) / zone.h.max(1) as f64).clamp(0.0, 1.0) as f32;
                self.control_drag(&act, fy);
            }
            Act::SideVol => self.control_drag(&Act::CtlVol, frac),
            Act::SideBright => self.control_drag(&Act::CtlBright, frac),
            Act::SidePaletteDrag => {
                if p.moved && p.button == 0x110 {
                    crate::sidebar::palette_drag_update(dy.round() as i32);
                    self.mark(sid);
                }
                return;
            }
            Act::SideEditDrag(id) => {
                if p.moved && p.button == 0x110 {
                    crate::sidebar::edit_drag_update(id, p.x.round() as i32, x.round() as i32, y.round() as i32);
                    self.mark(sid);
                }
                return;
            }
            Act::SideDrag => {
                if p.moved && p.button == 0x110 && self.st.set.sidebar_drag_close {
                    let w = self.surfs.get(&sid).map(|s| crate::sidebar::panel_w(s.w)).unwrap_or(430);
                    crate::sidebar::drag_update(dx, w);
                    self.mark(sid);
                }
                return;
            }
            Act::SideGalleryScroll(slot) => {
                if p.moved {
                    if crate::sidebar::gallery_is_adjusting(slot) {
                        if let Some(path) = self.side_gallery_current_path(slot) {
                            let saved = self
                                .st
                                .set
                                .sidebar_gallery_focus
                                .get(&path)
                                .map(|&[fx, fy]| (fx, fy))
                                .unwrap_or((0.50, 0.28));
                            crate::sidebar::gallery_pan_update(slot, &path, dx, dy, zone.w - 2, zone.h - 2, saved);
                            self.mark(sid);
                        }
                    } else if crate::sidebar::gallery_list(&self.st.set, slot).len() > 1 {
                        crate::sidebar::gallery_drag_update(slot, dx, zone.w);
                        self.mark(sid);
                    }
                }
                return;
            }
            Act::MicSlider => audio::set_mic(frac as f64),
            Act::AppVol(i) => audio::set_stream(i, frac as f64),
            Act::MediaSeek => {
                // остальные карточки плеера догонят при отпускании (on_drag_end)
                if self.st.seek != Some(frac) {
                    self.st.seek = Some(frac);
                    self.mark(sid);
                }
            }
            Act::TDrag(win) => {
                if p.moved {
                    self.title_drag(win, sid, start, dx, dy);
                }
                return;
            }
            Act::TSize(win) => {
                if p.moved {
                    self.grip_drag(win, sid, start, dx, dy);
                }
                return;
            }
            Act::MDrag => {
                if p.moved {
                    self.modal_drag(sid, dx, dy);
                }
                return;
            }
            Act::SModDrag(..) | Act::SModNew(_) => {
                if p.moved {
                    let press = (p.x, p.y);
                    self.bar_drag(&act, zone, press, x, y);
                }
                return;
            }
            Act::LFloat(slot) => {
                if p.button == 0x110 {
                    let (px, py) = (p.x, p.y);
                    self.launcher_drag(false, slot, px, py, x, y);
                }
                return;
            }
            Act::LFolderApp(idx) => {
                if p.button == 0x110 {
                    let (px, py) = (p.x, p.y);
                    self.launcher_drag(true, idx, px, py, x, y);
                }
                return;
            }
            Act::DispDrag(i) => {
                if p.moved {
                    self.disp_drag(i, dx, dy);
                }
                return;
            }
            Act::BarIslandDrag(iid) | Act::BarIslandMod(iid, _) => {
                if p.moved && self.st.editing {
                    self.bar_island_drag_move(sid, iid, start, dx, dy);
                }
                return;
            }
            Act::WDrag(id) => {
                if p.moved && self.st.editing {
                    let (nx, ny) = ((start.0 as f64 + dx).round() as i32, (start.1 as f64 + dy).round() as i32);
                    let Some((out, ww, wh)) = self.surfs.get(&sid).map(|s| (s.output.clone(), s.w, s.h)) else { return };
                    let (ow, oh) = self.output_size(&out);
                    // Shift — без магнитов, по 2 px; иначе видимая часть липнет к краям, кресту, барам,
                    // соседям и сетке (widgets::snap)
                    let (nx, ny, cross) = if self.mods.shift {
                        (nx / 2 * 2, ny / 2 * 2, (false, false))
                    } else {
                        use crate::widgets::{visible, RISE};
                        let v = visible(nx, ny, ww, wh);
                        let (bt, br, bb, bl) = self.bar_reserve(&out);
                        let (bars, bars_x) = ([bt, oh - bb], [bl, ow - br]);
                        let others: Vec<crate::gfx::R> = self.surfs.iter().filter(|(k, s)| **k != sid && matches!(s.kind, SKind::Widget(_)) && !s.closing && s.output == out).map(|(_, s)| visible(s.margin.0, s.margin.1, s.w, s.h)).collect();
                        let (vx, vy, cross) = crate::widgets::snap(v.x, v.y, v.w, v.h, ow, oh, &bars, &bars_x, &others);
                        (vx, vy - RISE, cross)
                    };
                    let (x0, x1, y0, y1) = self.widget_bounds(&out, ww, wh);
                    let (nx, ny) = (nx.clamp(x0, x1), ny.clamp(y0, y1));
                    if self.st.snap_cross != cross {
                        self.st.snap_cross = cross;
                        self.dirty(&SKind::EditGrid);
                    }
                    if let Some(w) = self.st.set.widget_mut(id) {
                        w.x = nx;
                        w.y = ny;
                    }
                    // двигаем только эту поверхность, без перерисовки и без записи настроек
                    self.move_surface(sid, nx, ny);
                }
                return;
            }
            _ => {}
        }
        self.mark(sid);
    }

    /// сдвинуть поверхность; положение считается применённым, когда композитор ответит на sync
    pub fn move_surface(&mut self, sid: u32, x: i32, y: i32) {
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        if s.margin == (x, y) {
            return;
        }
        s.layer.set_margin(y, 0, 0, x);
        s.margin = (x, y);
        s.layer.commit();
        self.conn.display().sync(&self.qh, (sid, x, y));
    }

    pub(crate) fn on_drag_end(&mut self, p: &Press) {
        if let Act::TDrag(win) | Act::TSize(win) = p.act {
            self.title_drag_end(win);
        }
        if let Act::MDrag = p.act {
            self.mdrag = None;
        }
        if let Act::SidePaletteDrag = p.act {
            crate::sidebar::palette_drag_end();
            self.dirty(&SKind::Popup);
        }
        if let Act::SideEditDrag(_) = p.act {
            match crate::sidebar::edit_drag_finish() {
                crate::sidebar::EditDrop::Place(id, drop_idx, from_sidebar) => self.side_edit_drop(id, drop_idx, from_sidebar),
                crate::sidebar::EditDrop::Remove(id) => self.side_edit_remove(id),
                crate::sidebar::EditDrop::Cancel => self.dirty(&SKind::Popup),
            }
        }
        if let Act::SideDrag = p.act {
            if p.moved && self.st.set.sidebar_drag_close {
                let w = self.surfs.get(&p.sid).map(|s| crate::sidebar::panel_w(s.w)).unwrap_or(430);
                if crate::sidebar::drag_finish(w) {
                    self.close_popup();
                } else {
                    self.dirty(&SKind::Popup);
                }
            }
        }
        if let Act::SideGalleryScroll(slot) = p.act {
            if crate::sidebar::gallery_is_adjusting(slot) {
                if let Some((path, focus)) = crate::sidebar::gallery_pan_finish(slot) {
                    self.st.set.sidebar_gallery_focus.insert(path, focus);
                    self.settings_changed();
                    self.dirty(&SKind::Popup);
                }
            } else {
                let len = crate::sidebar::gallery_list(&self.st.set, slot).len();
                let step = crate::sidebar::gallery_drag_finish(slot, p.zone.w, len);
                if step != 0 {
                    self.side_gallery_step(slot, step);
                } else {
                    self.dirty(&SKind::Popup);
                }
            }
        }
        if let Act::SSlider("pixel_level", ..) = p.act {
            self.look_apply();
        }
        if let Act::DispDrag(_) = p.act {
            self.disp_drag_end();
        }
        if matches!(p.act, Act::SModDrag(..) | Act::SModNew(_)) {
            self.bar_drop();
        }
        if let Act::LFloat(slot) = p.act {
            self.launcher_drag_end(false, slot, p.moved, p.button, p.zone);
        }
        if let Act::LFolderApp(idx) = p.act {
            self.launcher_drag_end(true, idx, p.moved, p.button, p.zone);
        }
        if let (Act::MediaSeek, Some(f)) = (&p.act, self.st.seek.take()) {
            // одна перемотка на отпускание, а не процесс playerctl на каждое движение
            let m = &mut self.st.media;
            if m.length > 0.0 {
                m.pos = f as f64 * m.length;
                m.at = Instant::now();
                crate::media::seek(&m.inst, m.pos);
            }
            self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
        }
        if let Act::SSlider(..) = p.act {
            // ползунок отпустили: теперь пересчитать обои (если это был их ползунок)
            self.sync_wall();
        }
        if let Act::BarIslandDrag(iid) | Act::BarIslandMod(iid, _) = &p.act {
            if p.moved && self.st.editing {
                self.bar_island_drag_end(p.sid, *iid);
            }
        }
        if let Act::WDrag(_) = p.act {
            // виджет переставили: обои под ним другие; крест гаснет
            self.widget_contrast();
            if self.st.snap_cross != (false, false) {
                self.st.snap_cross = (false, false);
                self.dirty(&SKind::EditGrid);
            }
        }
    }

    pub(crate) fn on_hover(&mut self, a: &Act) {
        match a {
            Act::LRun(i) | Act::LFloat(i) => {
                if self.st.launcher.drag.is_none() && self.st.launcher.cur != *i {
                    self.st.launcher.cur = *i;
                }
            }
            Act::LFolderApp(i) => {
                if self.st.launcher.drag.is_none() && self.st.launcher.folder_cur != *i {
                    self.st.launcher.folder_cur = *i;
                }
            }
            Act::PowerDo(i) => self.st.power_cur = *i,
            Act::Menu(i) => {
                if let Some(m) = self.st.menu.as_mut() {
                    m.cur = Some(*i);
                }
            }
            _ => {}
        }
    }

    // ── клавиатура ──────────────────────────────────────────────────────────
    pub(crate) fn on_key(&mut self, e: &KeyEvent) {
        if self.st.locked {
            self.lock_key(e);
            return;
        }
        let Some(sid) = self.kb_surf else { return };
        match self.surf_kind(sid) {
            Some(SKind::Modal) => match self.st.modal {
                Some(Modal::Launcher) => self.launcher_key(e),
                Some(Modal::Power) => self.power_key(e),
                Some(Modal::Settings) => self.settings_key(e),
                Some(Modal::Reply) => self.reply_key(e),
                Some(Modal::Walls) => self.walls_key(e),
                None => {}
            },
            Some(SKind::Popup) => self.popup_key(e),
            Some(SKind::Menu) => self.menu_key(e),
            Some(SKind::Widget(_)) => self.widget_key(e),
            Some(SKind::EditBar) => {
                if e.keysym == Keysym::Escape && crate::widgets::edit_widgets_open() {
                    self.set_edit_widgets_open(false);
                } else if matches!(e.keysym, Keysym::Escape | Keysym::Return) {
                    self.set_editing(false);
                }
            }
            _ => {}
        }
        self.mark(sid);
    }

    /// общая правка поля: true — клавиша поглощена
    pub fn edit_field(f: &mut Field, e: &KeyEvent, mods: &Modifiers) -> bool {
        match e.keysym {
            Keysym::BackSpace => f.backspace(mods.ctrl),
            Keysym::Delete => f.delete(),
            Keysym::Left => f.left(),
            Keysym::Right => f.right(),
            Keysym::Home => f.home(),
            Keysym::End => f.end(),
            _ => {
                if mods.ctrl {
                    // Ctrl+A/U/V — и в русской раскладке (по положению), и в AZERTY/Dvorak (по букве)
                    match crate::keys::latin_letter(e) {
                        Some('U') => f.clear(),
                        Some('A') => f.select_all(),
                        Some('V') => {
                            if let Some(t) = yami_px::ui::paste() {
                                f.insert(&t);
                            }
                        }
                        _ => return false,
                    }
                    return true;
                }
                match &e.utf8 {
                    Some(s) if !s.is_empty() && !s.chars().any(|c| c.is_control()) => f.insert(s),
                    _ => return false,
                }
            }
        }
        true
    }
}
