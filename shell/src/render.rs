// Рисование поверхностей шелла: каждая грязная поверхность рисуется заново в логическом холсте,
// при дробном масштабе увеличивается без сглаживания в буфер, размытие и ввод — регионами.
// Кадр, совпавший с уже отданным, композитору не отдаётся (frame_hash).

use crate::app::*;
use crate::gfx::{Canvas, R};
use crate::theme::CLEAR;
use crate::ui::Ui;
use smithay_client_toolkit::{compositor::Region, shell::WaylandSurface, shm::slot::SlotPool};
use std::time::Instant;
use wayland_client::protocol::wl_shm;

impl App {
    // ── рисование ───────────────────────────────────────────────────────────
    pub fn flush(&mut self) {
        // окно на весь экран (игра): что под ним, не рисуем — останется грязным до выхода из него
        let covered = if self.st.game.fullscreen { Some(self.focus_out()) } else { None };
        // всплывашка перерисовывается — значит, её данные поменялись, и размер (строки сетей, устройств,
        // программ трея, время трека) мог тоже; resize_popup ничего не делает, если он тот же
        if self.surfs.values().any(|s| s.kind == SKind::Popup && s.dirty && !s.closing) {
            self.resize_popup();
        }
        let under = |s: &Surf| {
            !s.closing
                && ((covered.as_deref() == Some(s.output.as_str())
                    && matches!(s.kind, SKind::Bar | SKind::BarIsland(_) | SKind::Widget(_) | SKind::Dock | SKind::Wall | SKind::Title(_) | SKind::Grip(_)))
                    || (!self.st.editing && matches!(s.kind, SKind::Widget(_)) && self.st.niri.output_has_windows(&s.output)))
        };
        let mut ids: Vec<u32> = self.surfs.iter().filter(|(_, s)| s.dirty && s.configured && !s.frame_pending && !under(s)).map(|(i, _)| *i).collect();
        // обои отложены в копии (wall_park): поверхность обоев ждёт полную картинку, шторка
        // рисуется сразу (её видят зрители) и станет чёткой, когда та придёт
        if self.st.wall_parked && ids.iter().any(|i| matches!(self.surfs[i].kind, SKind::Wall | SKind::Curtain)) {
            self.wall_need();
            ids.retain(|i| self.surfs[i].kind != SKind::Wall);
        }
        for id in ids {
            self.draw(id);
        }
        for i in 0..self.lock_surfs.len() {
            if self.lock_surfs[i].dirty {
                self.draw_lock(i);
            }
        }
        self.save_settings_if_changed();
        let _ = self.conn.flush();
    }

    pub(crate) fn draw(&mut self, id: u32) {
        let Some(mut s) = self.surfs.remove(&id) else { return };
        s.dirty = false;
        if s.fresh {
            s.fresh = false;
            s.born = Instant::now();
        }
        // обои: пиксели нужны один раз
        let scaled = matches!(s.kind, SKind::Dim | SKind::Catcher) || (s.kind == SKind::Desktop && !crate::sidebar::desktop_marquee_active());
        let (bw, bh) = if scaled { (1, 1) } else { (s.w, s.h) };
        if bw <= 0 || bh <= 0 {
            self.surfs.insert(id, s);
            return;
        }
        // HiDPI: буфер в физических пикселях, холст — логический, потом увеличение
        let (pw, ph) = if scaled || s.viewport.is_none() || s.scale == 1.0 { (bw, bh) } else { crate::gfx::phys(bw, bh, s.scale) };
        let up = (pw, ph) != (bw, bh);
        let need = (pw * ph * 4) as usize;
        if s.pool.as_ref().map(|p| p.len() < need).unwrap_or(true) {
            s.pool = SlotPool::new(need * 2, &self.shm).ok();
        }
        let Some(pool) = s.pool.as_mut() else {
            self.surfs.insert(id, s);
            return;
        };
        let Ok((buffer, bytes)) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888) else {
            self.surfs.insert(id, s);
            return;
        };
        let (out_ptr, out_len) = (bytes.as_mut_ptr() as *mut u32, bytes.len() / 4);
        let mut scratch = std::mem::take(&mut self.scratch);
        let buf: &mut [u32] = if up {
            scratch.clear();
            scratch.resize((bw * bh) as usize, 0);
            &mut scratch
        } else {
            unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) }
        };
        let ptr = self.ptr.filter(|p| p.0 == id).map(|p| (p.1, p.2));
        let down = self.press.as_ref().map(|p| p.sid == id && p.button == 0x110).unwrap_or(false);
        let mut done_closing = false;
        let blur: Vec<R>;
        {
            let mut ui = Ui {
                cv: Canvas::new(buf, bw, bh),
                f: &mut self.res.fonts,
                ic: &mut self.res.icons,
                t: self.st.t,
                zones: vec![],
                ptr,
                down,
                anim: false,
                blink: self.st.blink,
                tr: crate::i18n::tr,
            };
            ui.cv.clear(CLEAR);
            let st = &self.st;
            // появление: два раздельных движка — Новые плавные (Default / Jelly) или Legacy (узоры)
            let smooth = st.set.smooth_anim();
            let jelly = st.set.jelly_anim();
            let group = anim_group(&s.kind);
            let style = yami_px::gfx::Reveal::from_id(st.set.reveal_for(group, s.closing));
            let rise = rise_of(&s.kind, &st.set);
            let moves = st.set.anims.get(group).map_or(true, |a| a.motion);
            if s.kind == SKind::Modal && !s.closing {
                crate::launcher::set_was_drawer(st.modal == Some(Modal::Launcher) && crate::launcher::is_drawer(st));
                crate::launcher::set_was_quick(st.modal == Some(Modal::Launcher) && crate::launcher::is_quick(st));
            }
            let is_quick_modal = s.kind == SKind::Modal
                && if s.closing {
                    (st.closing_modal == Some(Modal::Launcher) && crate::launcher::is_quick(st))
                        || (st.closing_modal.is_none() && crate::launcher::was_quick())
                } else {
                    st.modal == Some(Modal::Launcher) && crate::launcher::is_quick(st)
                };
            let is_drawer_modal = smooth
                && s.kind == SKind::Modal
                && if s.closing {
                    (st.closing_modal == Some(Modal::Launcher) && crate::launcher::is_drawer(st))
                        || (st.closing_modal.is_none() && crate::launcher::was_drawer())
                } else {
                    st.modal == Some(Modal::Launcher) && crate::launcher::is_drawer(st)
                };
            let is_float_modal = s.kind == SKind::Modal
                && !is_quick_modal
                && !is_drawer_modal
                && s.w > crate::launcher::SIZE.0 + 180
                && s.h > crate::launcher::SIZE.1 + 100
                && st.set.launcher_layout == "float"
                && !st.launcher.clip
                && if s.closing {
                    st.closing_modal == Some(Modal::Launcher)
                } else {
                    st.modal == Some(Modal::Launcher)
                };
            let is_sidebar_popup = s.kind == SKind::Popup
                && if s.closing {
                    st.closing_popup.as_ref().is_some_and(|p| p.kind == "sidebar")
                } else {
                    st.popup_is("sidebar")
                };
            let rise = if is_float_modal || is_sidebar_popup { 0 } else { rise };

            let (k, raw_t, finished) = if smooth {
                match s.kind {
                    SKind::Modal | SKind::Popup | SKind::Menu | SKind::Dim | SKind::Catcher | SKind::Osd | SKind::EditBar | SKind::Widget(_) | SKind::Dock | SKind::CurtainBadge => reveal_smooth(st, &s, group),
                    _ => (1.0, 1.0, true),
                }
            } else {
                match s.kind {
                    SKind::Modal | SKind::Popup | SKind::Menu | SKind::Dim | SKind::Catcher | SKind::Osd | SKind::EditBar | SKind::Widget(_) | SKind::Dock | SKind::CurtainBadge => {
                        let (k, fin) = reveal_of(st, &s, group);
                        (k, if fin { 1.0 } else { k }, fin)
                    }
                    _ => (1.0, 1.0, true),
                }
            };
            if !finished {
                ui.anim = true;
            }
            if s.closing && finished {
                done_closing = true;
            }

            let panel_alpha: f32;
            if is_quick_modal {
                let q_t = if !st.set.animations {
                    1.0_f32
                } else {
                    let base_ms = if s.closing { 190.0_f32 } else { 300.0_f32 };
                    let dur = (base_ms * st.set.anim_speed.max(0.1)).max(40.0);
                    (s.born.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)
                };
                if q_t < 1.0 {
                    ui.anim = true;
                    done_closing = false;
                } else if s.closing {
                    done_closing = true;
                    crate::launcher::set_was_quick(false);
                }
                crate::launcher::set_quick_anim(q_t, s.closing);
                panel_alpha = if s.closing {
                    (1.0 - q_t * q_t).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                ui.cv.opacity = panel_alpha;
                ui.cv.oy = 0;
            } else if is_drawer_modal {
                let d_t = if !moves {
                    1.0_f32
                } else {
                    let base_ms = if jelly {
                        if s.closing { 240.0_f32 } else { 440.0_f32 }
                    } else if s.closing {
                        210.0_f32
                    } else {
                        320.0_f32
                    };
                    let dur = (base_ms * st.set.anim_speed.max(0.1)).max(40.0);
                    (s.born.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)
                };
                if d_t < 1.0 {
                    ui.anim = true;
                    done_closing = false;
                } else if s.closing {
                    done_closing = true;
                    crate::launcher::set_was_drawer(false);
                }
                crate::launcher::set_drawer_anim(d_t, s.closing);
                panel_alpha = if s.closing {
                    (1.0 - d_t * d_t).clamp(0.0, 1.0)
                } else {
                    let a = (d_t * 1.45).min(1.0);
                    0.30 + 0.70 * (1.0 - (1.0 - a).powi(4))
                };
                ui.cv.opacity = 1.0;
                ui.cv.oy = 0;
            } else if is_float_modal {
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = if !st.set.animations || st.set.lite {
                    1.0
                } else if s.closing {
                    (1.0 - raw_t * raw_t).clamp(0.0, 1.0)
                } else {
                    let a = (raw_t * 1.45).min(1.0);
                    0.25 + 0.75 * (1.0 - (1.0 - a).powi(3))
                };
                ui.cv.opacity = panel_alpha;
                ui.cv.oy = if moves && st.set.animations && !st.set.lite {
                    ((1.0 - k) * 18.0).round().max(0.0) as i32
                } else {
                    0
                };
            } else if is_sidebar_popup {
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = 1.0;
                ui.cv.opacity = 1.0;
                ui.cv.oy = 0;
                let slide_w = crate::sidebar::panel_w(s.w);
                let (ox, snap_anim) = crate::sidebar::anim_ox(slide_w, k, s.closing, moves && st.set.anim());
                ui.cv.ox = ox;
                if snap_anim {
                    ui.anim = true;
                }
            } else if smooth && s.kind == SKind::Popup {
                // Bar-edge curtain unfurl/retract at full glass tint (opacity = 1.0):
                // in Jelly mode, bounces cleanly into the 18px overshoot headroom without clipping or bar overlap!
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = 1.0;
                ui.cv.opacity = 1.0;
                let ph = (s.h - rise).max(1);
                if !moves {
                    ui.cv.oy = if jelly && st.set.bar_pos == "bottom" { rise } else { 0 };
                } else if jelly {
                    match st.set.bar_pos.as_str() {
                        "bottom" => {
                            let d = ((1.0 - k) * ph as f32).round() as i32;
                            ui.cv.oy = (rise + d).max(0);
                        }
                        "left" => {
                            let d = ((1.0 - k) * s.w as f32).round() as i32;
                            ui.cv.ox = (-d).min(0);
                        }
                        "right" => {
                            let d = ((1.0 - k) * s.w as f32).round() as i32;
                            ui.cv.ox = d.max(0);
                        }
                        _ => {
                            let d = ((1.0 - k) * ph as f32).round() as i32;
                            ui.cv.oy = (-d).min(rise);
                        }
                    }
                } else {
                    match st.set.bar_pos.as_str() {
                        "bottom" => ui.cv.oy = ((1.0 - k) * s.h as f32).round() as i32,
                        "left" => ui.cv.ox = -((1.0 - k) * s.w as f32).round() as i32,
                        "right" => ui.cv.ox = ((1.0 - k) * s.w as f32).round() as i32,
                        _ => ui.cv.oy = -((1.0 - k) * s.h as f32).round() as i32,
                    }
                }
            } else if smooth && s.kind == SKind::Dock {
                // Edge slide at full glass tint; in Jelly mode overshoots smoothly into dock SPARE headroom
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = 1.0;
                ui.cv.opacity = 1.0;
                if !moves {
                    ui.cv.oy = rise;
                } else {
                    let travel = (st.set.dock_size + 36) as f32;
                    let off = ((1.0 - k) * travel).round() as i32;
                    let off = if jelly { off.max(-14) } else { off.max(0) };
                    match s.anchor_side.as_str() {
                        "top" => ui.cv.oy = (rise - off).max(0),
                        "left" => {
                            ui.cv.ox = -off;
                            ui.cv.oy = rise;
                        }
                        "right" => {
                            ui.cv.ox = off;
                            ui.cv.oy = rise;
                        }
                        _ => ui.cv.oy = rise + off,
                    }
                }
            } else if smooth {
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = if s.closing {
                    (1.0 - raw_t * raw_t).clamp(0.0, 1.0)
                } else {
                    let a = (raw_t * 1.35).min(1.0);
                    0.28 + 0.72 * (1.0 - (1.0 - a).powi(3))
                };
                ui.cv.opacity = panel_alpha;
                if jelly {
                    if !moves {
                        ui.cv.oy = if s.kind == SKind::Modal { 14 } else { rise / 2 };
                    } else if s.kind == SKind::Modal {
                        // Rest at oy=14 so +14px upward jelly overshoot never clips the top edge
                        let rest = 14;
                        let travel = (rise - rest) as f32;
                        ui.cv.oy = (rest + ((1.0 - k) * travel).round() as i32).clamp(0, rise);
                    } else {
                        // Menus & OSD rest centered in rise headroom so jelly bounce never clips
                        let rest = rise / 2;
                        ui.cv.oy = (rest - ((1.0 - k) * rest as f32).round() as i32).clamp(0, rise);
                    }
                } else if !moves {
                    ui.cv.oy = if s.kind == SKind::Modal { 0 } else { rise };
                } else if s.kind == SKind::Modal {
                    // Centered modals glide smoothly UP on open, DOWN on close
                    ui.cv.oy = ((1.0 - k) * rise as f32).round() as i32;
                } else {
                    // Menus & OSD glide cleanly
                    ui.cv.oy = rise - ((1.0 - k) * rise as f32).round() as i32;
                }
            } else {
                // Pure Legacy engine: zero smooth curves, zero jelly, zero drawer choreography
                crate::launcher::set_drawer_anim(1.0, false);
                panel_alpha = (0.35 + 0.65 * k).min(1.0);
                ui.cv.opacity = panel_alpha;
                ui.cv.oy = if moves { rise - ((1.0 - k) * rise as f32).round() as i32 } else { rise };
            }
            let (w, h) = (s.w, s.h - rise);
            match &s.kind {
                SKind::Wall => crate::wall::draw(&mut ui, st, w, h),
                SKind::Desktop => crate::sidebar::draw_desktop_marquee(&mut ui, st, w, h),
                SKind::Bar => {
                    crate::bar::set_main_bar_origin(s.margin);
                    crate::bar::draw(&mut ui, st, &s.output, w, h);
                }
                SKind::BarIsland(iid) => crate::bar::draw_island(&mut ui, st, &s.output, *iid, w, h),
                SKind::Dim => {
                    // затемнение цветом фона темы, а не чёрным: стол остаётся виден
                    let dm = if smooth && s.closing { st.closing_modal } else { st.modal };
                    let a = if dm == Some(crate::app::Modal::Launcher) {
                        st.set.launcher_dim
                    } else if matches!(dm, Some(crate::app::Modal::Settings | crate::app::Modal::Walls)) {
                        st.set.dim * 0.7
                    } else {
                        st.set.dim
                    };
                    ui.cv.opacity = 1.0;
                    ui.cv.oy = 0;
                    ui.cv.clear(st.t.bg.alpha(a * k));
                }
                SKind::Catcher => {}
                SKind::Modal => {
                    let modal = if smooth && s.closing { st.closing_modal } else { st.modal };
                    match modal {
                        Some(Modal::Launcher) => crate::launcher::draw(&mut ui, st, w, h),
                        Some(Modal::Power) => crate::power::draw(&mut ui, st, w, h),
                        Some(Modal::Settings) => crate::settings::draw(&mut ui, st, w, h),
                        Some(Modal::Reply) => crate::reply::draw(&mut ui, st, w, h),
                        Some(Modal::Walls) => crate::walls::draw(&mut ui, st, w, h),
                        None if is_drawer_modal || is_quick_modal => crate::launcher::draw(&mut ui, st, w, h),
                        None => {}
                    }
                    if s.closing {
                        ui.zones.clear();
                    }
                }
                SKind::Popup => {
                    if smooth && s.closing {
                        crate::popups::draw_closing(&mut ui, st, w, h);
                    } else {
                        crate::popups::draw(&mut ui, st, w, h);
                    }
                }
                SKind::Menu => {
                    if smooth && s.closing {
                        crate::menu::draw_closing(&mut ui, st, w, h);
                    } else {
                        crate::menu::draw(&mut ui, st, w, h);
                    }
                }
                SKind::Notifs => crate::notif::draw(&mut ui, st, w, h),
                SKind::Osd => crate::notif::draw_osd(&mut ui, st, w, h),
                SKind::Widget(wid) => crate::widgets::draw(&mut ui, st, *wid, w, h),
                SKind::Title(win) => crate::titles::draw(&mut ui, st, *win, w, h),
                SKind::Grip(win) => crate::titles::draw_grip(&mut ui, st, *win, w, h),
                SKind::EditBar => crate::widgets::draw_editbar(&mut ui, st, w, h),
                SKind::EditGrid => crate::widgets::draw_grid(&mut ui, st, w, h),
                SKind::Dock => crate::dock::draw(&mut ui, st, w, h),
                SKind::DockEdge | SKind::SideEdge => {}
                SKind::Curtain => crate::curtain::draw(&mut ui, st, &s.output, w, h),
                SKind::CurtainBadge => crate::curtain::draw_badge(&mut ui, w, h),
                SKind::Splash => crate::splash::draw(&mut ui, st, w, h),
            }
            if smooth && s.kind == SKind::Popup && !is_sidebar_popup && k < 0.999 && k > 0.02 {
                let (ox0, oy0) = (ui.cv.ox, ui.cv.oy);
                ui.cv.ox = 0;
                ui.cv.oy = 0;
                let edge = match st.set.bar_pos.as_str() {
                    "bottom" => R::new(2, (s.h - 2).max(0), (s.w - 10).max(0), 2),
                    "left" => R::new(0, 2, 2, (s.h - 10).max(0)),
                    "right" => R::new((s.w - 8).max(0), 2, 2, (s.h - 10).max(0)),
                    _ => R::new(2, 0, (s.w - 10).max(0), 2),
                };
                ui.cv.fill(edge, st.t.red);
                ui.cv.ox = ox0;
                ui.cv.oy = oy0;
            }
            // развёртка — только панели: не обои, не оверлей скриншота, не шторка
            if st.set.scanlines && !matches!(s.kind, SKind::Dim | SKind::Catcher | SKind::Wall | SKind::Desktop | SKind::EditGrid | SKind::Curtain | SKind::CurtainBadge | SKind::DockEdge | SKind::SideEdge | SKind::Title(_) | SKind::Grip(_)) {
                ui.cv.scanlines(if st.t.light { 0.06 } else { 0.22 });
            }
            // Узоры проявления (dither/scan/noise/wipe/blocks) — строго только в Legacy-режиме
            if !smooth && !is_quick_modal && !is_sidebar_popup && k < 1.0 && !matches!(s.kind, SKind::Dim | SKind::Catcher | SKind::Desktop) {
                ui.cv.dissolve_as(k, 2, style, st.set.reveal_grain);
            }
            // В новом плавном режиме размытие движется вместе с панелью от 1-го кадра открытия
            // и остаётся на ней во время закрытия, пока панель видима (panel_alpha >= 0.20),
            // исчезая лишь в самом конце затухания — без рывка и без висячего пятна.
            let blur_ok = if is_quick_modal {
                panel_alpha >= 0.20
            } else if smooth {
                panel_alpha >= 0.20
            } else {
                k >= 0.35
            };
            let allow_blur = if is_quick_modal {
                st.set.quick_blur_on()
            } else {
                st.set.blur_on()
            };
            let mut raw_blur = if !allow_blur || !blur_ok {
                vec![]
            } else if let SKind::Title(_) = s.kind {
                s.input.clone().unwrap_or_else(|| vec![R::new(0, 0, s.w, s.h)])
            } else if s.kind == SKind::Dim
                && (if smooth && s.closing { st.closing_modal } else { st.modal }) == Some(Modal::Launcher)
                && !st.launcher.clip
                && st.set.launcher_layout == "float"
                && st.set.launcher_dim > 0.005
            {
                vec![R::new(0, 0, s.w, s.h)]
            } else {
                std::mem::take(&mut ui.cv.blur)
            };
            let bounds = R::new(0, 0, s.w, s.h);
            for q in &mut raw_blur {
                *q = q.inter(&bounds);
            }
            raw_blur.retain(|q| !q.empty());
            blur = raw_blur;
            s.zones = std::mem::take(&mut ui.zones);
            s.anim = ui.anim;
            if is_sidebar_popup {
                s.input = if s.closing {
                    Some(vec![])
                } else {
                    Some(crate::sidebar::edit_input_rects(s.w, s.h))
                };
            } else if s.kind == SKind::Bar {
                s.input = crate::bar::main_bar_input_rects(&st.set);
            } else if let SKind::BarIsland(iid) = s.kind {
                s.input = if crate::bar::is_island_empty(iid) {
                    Some(vec![])
                } else {
                    None
                };
            }
        }
        // тот же кадр, что уже у композитора (часы без секунд, датчики не сдвинулись): не отдавать —
        // композитору нечего пересобирать. Обои, скриншот и шторка рисуются один раз и так
        let hash = if s.anim || done_closing || matches!(s.kind, SKind::Wall | SKind::Curtain) { 0 } else { frame_hash(buf, [s.w, s.h, pw, ph]) };
        if hash != 0 && hash == s.drawn && s.input == s.input_set && blur == s.blur_set {
            drop(buffer);
            self.scratch = if scratch.capacity() > 1 << 20 { Vec::new() } else { scratch };
            self.surfs.insert(id, s);
            return;
        }
        s.drawn = hash;
        if up {
            let dst = unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) };
            crate::gfx::upscale(&scratch, bw, bh, dst, pw, ph);
        }
        // большой холст (обои, скриншот) не держим
        self.scratch = if scratch.capacity() > 1 << 20 { Vec::new() } else { scratch };
        let surf = s.layer.wl_surface().clone();
        if let Some(vp) = &s.viewport {
            vp.set_destination(s.w.max(1), s.h.max(1));
        }
        surf.damage_buffer(0, 0, pw, ph);
        // поверхность ввода (заголовки окон: только видимые куски)
        if s.input != s.input_set {
            if let Ok(r) = Region::new(&self.compositor) {
                if let Some(rects) = &s.input {
                    for q in rects {
                        r.add(q.x, q.y, q.w, q.h);
                    }
                    surf.set_input_region(Some(r.wl_region()));
                } else {
                    surf.set_input_region(None);
                }
            }
            s.input_set = s.input.clone();
        }
        if blur != s.blur_set {
            if let Some(mgr) = &self.fx_mgr {
                let fx = s.fx.get_or_insert_with(|| mgr.get_background_effect(&surf, &self.qh, ()));
                if blur.is_empty() {
                    fx.set_blur_region(None);
                } else if let Ok(r) = Region::new(&self.compositor) {
                    for q in &blur {
                        r.add(q.x, q.y, q.w, q.h);
                    }
                    fx.set_blur_region(Some(r.wl_region()));
                }
            }
            s.blur_set = blur;
        }
        let desktop_drop_pool = s.kind == SKind::Desktop && !crate::sidebar::desktop_marquee_active() && s.pool.as_ref().map(|p| p.len() > 64).unwrap_or(false);
        let wants_frame = s.anim || s.kind == SKind::Wall || desktop_drop_pool;
        if wants_frame {
            surf.frame(&self.qh, surf.clone());
            s.frame_pending = true;
        }
        if let SKind::BarIsland(iid) = s.kind {
            if let Some((ax, ay)) = crate::bar::take_island_pos(iid) {
                if (ax, ay) != s.margin && !s.closing {
                    s.layer.set_margin(ay, 0, 0, ax);
                    s.margin = (ax, ay);
                    s.applied = (ax, ay);
                }
            }
        }
        let _ = buffer.attach_to(&surf);
        s.layer.commit();
        // обои и шторка рисуются один раз: буфер у композитора, свой не держим
        if matches!(s.kind, SKind::Wall | SKind::Curtain) || desktop_drop_pool {
            s.release_pool = true;
        }
        if done_closing {
            match s.kind {
                SKind::Modal => {
                    if let Some(m) = self.st.closing_modal.take() {
                        self.finish_closing_modal(m);
                    }
                }
                SKind::Popup => {
                    self.st.closing_popup = None;
                    self.sync_sidebar_edge();
                }
                SKind::Menu => self.st.closing_menu = None,
                _ => {}
            }
            return;
        }
        if let SKind::BarIsland(iid) = s.kind {
            if let Some(nw) = crate::bar::take_island_resize(iid) {
                if (nw - s.w).abs() > 1 && !s.closing {
                    let (ow, _) = self.output_size(&s.output);
                    let clamped_x = s.margin.0.clamp(0, (ow - nw).max(0));
                    if clamped_x != s.margin.0 {
                        s.layer.set_margin(s.margin.1, 0, 0, clamped_x);
                        s.margin.0 = clamped_x;
                        s.applied.0 = clamped_x;
                    }
                    s.layer.set_size(nw as u32, s.h as u32);
                    s.layer.commit();
                }
            }
        }
        let curtain = (s.kind == SKind::Curtain).then(|| s.output.clone());
        let is_splash = s.kind == SKind::Splash;
        self.surfs.insert(id, s);
        if let Some(out) = curtain {
            self.curtain_drawn(id, &out);
        }
        if is_splash && crate::splash::take_done() {
            for sid in self.find(&SKind::Splash) {
                self.destroy(sid);
            }
        }
    }
}

/// отпечаток кадра: размер и пиксели (FNV по 64-битным словам — на бар ~30 мкс)
fn frame_hash(px: &[u32], dims: [i32; 4]) -> u64 {
    // FNV-1a по 8-байтным словам, а не по байтам: кадр — сотни килобайт, умножений в 8 раз меньше
    let mut h = yami_px::FNV0;
    let mut eat = |v: u64| h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3);
    for d in dims {
        eat(d as u32 as u64);
    }
    let mut it = px.chunks_exact(2);
    for c in &mut it {
        eat(c[0] as u64 | (c[1] as u64) << 32);
    }
    for c in it.remainder() {
        eat(*c as u64);
    }
    h | 1
}

/// группа анимаций поверхности (config::ANIM_GROUPS); шторка — как окна
pub fn anim_group(k: &SKind) -> &'static str {
    match k {
        SKind::Popup | SKind::Catcher => "popups",
        SKind::Menu => "menus",
        SKind::Osd => "notifs",
        SKind::Widget(_) | SKind::EditBar => "widgets",
        SKind::Dock => "dock",
        _ => "windows",
    }
}

pub fn reveal_of(st: &State, s: &Surf, group: &str) -> (f32, bool) {
    if !st.set.anim() || st.set.reveal_for(group, s.closing) == "none" {
        return (if s.closing { 0.0 } else { 1.0 }, true);
    }
    // закрытие быстрее открытия
    let dur = st.set.anim_ms(group) * if s.closing { 0.7 } else { 1.0 };
    let t = (s.born.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
    // открытие: быстро и мягко садится (ease-out cubic); закрытие: разгоняется (ease-in)
    let k = if s.closing { 1.0 - t * t } else { 1.0 - (1.0 - t).powi(3) };
    (k, t >= 1.0)
}

/// Damped spring for Jelly open: overshoots ~13% then settles cleanly to exact 1.0.
pub fn jelly_spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let decay = (-5.8 * t).exp();
    let raw = 1.0 - decay * (t * std::f32::consts::TAU * 1.45).cos();
    let end_fade = ((t - 0.86) / 0.14).clamp(0.0, 1.0);
    raw * (1.0 - end_fade) + end_fade
}

/// Playful anticipation bump then snappy tuck-away for Jelly close (1.0 -> ~1.06 -> 0.0).
pub fn jelly_close(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.45_f32;
    let c3 = c1 + 1.0;
    let back = c3 * t * t * t - c1 * t * t;
    (1.0 - back).clamp(0.0, 1.14)
}

/// Damped sine oscillation for Jelly squash-and-stretch (0.0 at t=0 and t=1).
pub fn jelly_wobble(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return 0.0;
    }
    let env = (-4.8 * t).exp() * (1.0 - t);
    env * (t * std::f32::consts::TAU * 1.85).sin()
}

pub fn rise_of(k: &SKind, s: &crate::config::Settings) -> i32 {
    if s.smooth_anim() {
        let jelly = s.jelly_anim();
        match k {
            SKind::Modal => 40,
            SKind::Popup => if jelly { 18 } else { 0 },
            SKind::Widget(_) => crate::widgets::RISE,
            SKind::Osd | SKind::EditBar | SKind::CurtainBadge => 24,
            SKind::Dock => 8,
            SKind::Menu => 20,
            _ => 0,
        }
    } else {
        match k {
            SKind::Modal | SKind::Popup => 12,
            SKind::Widget(_) => crate::widgets::RISE,
            SKind::Osd | SKind::EditBar | SKind::Dock | SKind::CurtainBadge => 8,
            SKind::Menu => 4,
            _ => 0,
        }
    }
}

pub fn reveal_smooth(st: &State, s: &Surf, group: &str) -> (f32, f32, bool) {
    if !st.set.anim() {
        return (if s.closing { 0.0 } else { 1.0 }, 1.0, true);
    }
    let speed = st.set.anim_speed.max(0.1);
    let jelly = st.set.jelly_anim();
    if jelly {
        let dur = if s.closing {
            (st.set.anim_ms(group) * 1.05).max(210.0 * speed).max(40.0)
        } else {
            (st.set.anim_ms(group) * 1.75).max(360.0 * speed).max(40.0)
        };
        let raw = (s.born.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
        let k = if s.closing { jelly_close(raw) } else { jelly_spring(raw) };
        return (k, raw, raw >= 1.0);
    }
    let (dur, k_quint) = if s.kind == SKind::Popup {
        let d = if s.closing {
            (st.set.anim_ms(group) * 0.90).max(175.0 * speed).max(40.0)
        } else {
            (st.set.anim_ms(group) * 1.35).max(250.0 * speed).max(40.0)
        };
        (d, true)
    } else {
        let d = if s.closing {
            (st.set.anim_ms(group) * 0.85).max(150.0 * speed).max(40.0)
        } else {
            (st.set.anim_ms(group) * 1.25).max(200.0 * speed).max(40.0)
        };
        (d, false)
    };
    let raw = (s.born.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0);
    let k = if s.closing {
        if k_quint { 1.0 - raw.powi(3) } else { 1.0 - raw * raw }
    } else if k_quint {
        1.0 - (1.0 - raw).powi(5)
    } else {
        1.0 - (1.0 - raw).powi(4)
    };
    (k, raw, raw >= 1.0)
}
