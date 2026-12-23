// Открытие и закрытие панелей шелла: модальные (лаунчер, питание, настройки, пароль, выбор
// экрана, ответ), всплывашки бара и пиксельное меню.

use crate::app::*;
use crate::gfx::R;
use crate::icons::{self};
use crate::{launcher, menu, net, popups};

use smithay_client_toolkit::shell::{
    wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    WaylandSurface,
};

impl App {
    // ── модальные панели: лаунчер, питание, настройки ───────────────────────
    /// лаунчер с уже набранным запросом (`msg launcher ТЕКСТ`: `?тема`, `/отчёт`, `>htop`); открытый
    /// не закрывается, запрос в нём заменяется
    pub fn launcher_with(&mut self, q: &str) {
        if self.st.modal != Some(Modal::Launcher) || self.st.launcher.clip {
            self.toggle_modal(Modal::Launcher, false);
        }
        if self.st.modal != Some(Modal::Launcher) {
            return;
        }
        self.st.launcher.field.set(q);
        self.launcher_typed();
        self.dirty(&SKind::Modal);
    }

    pub fn toggle_quick_launcher(&mut self) {
        if self.st.locked || !self.st.set.quick_launcher {
            return;
        }
        let same = self.st.modal == Some(Modal::Launcher) && self.st.launcher.quick;
        self.close_all();
        if same {
            return;
        }
        let stale: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| matches!(s.kind, SKind::Modal | SKind::Dim))
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            self.destroy(id);
        }
        self.st.closing_modal = None;
        crate::launcher::set_was_drawer(false);
        crate::launcher::set_was_quick(false);
        let out = self.focus_out();
        let (w, h) = crate::launcher::QUICK_SIZE;
        self.st.modal = Some(Modal::Launcher);
        self.st.apps = icons::load_apps();
        self.st.launcher.quick = true;
        self.st.launcher.use_folders = false;
        self.st.launcher.open(false, &self.st.apps, &self.st.niri.wins);
        let r = crate::render::rise_of(&SKind::Modal, &self.st.set);
        self.mk(SKind::Dim, &out, Layer::Overlay, "yami-dim", Anchor::all(), (0, 0), (0, 0, 0, 0), -1, KeyboardInteractivity::None);
        self.mk(SKind::Modal, &out, Layer::Overlay, "yami-quick-launcher", Anchor::empty(), (w, h + r), (0, 0, 0, 0), -1, KeyboardInteractivity::Exclusive);
    }

    pub fn toggle_modal(&mut self, m: Modal, clip: bool) {
        if self.st.locked {
            return;
        }
        let same = self.st.modal == Some(m) && (m != Modal::Launcher || (self.st.launcher.clip == clip && !self.st.launcher.quick));
        if self.st.modal.is_some() && !same && m == Modal::Launcher && self.st.modal == Some(Modal::Launcher) && !self.st.launcher.quick {
            // переключение программы ↔ буфер без закрытия
            self.st.launcher.use_folders = self.st.set.launcher_layout == "float";
            self.st.launcher.set_mode(clip, &self.st.apps, &self.st.niri.wins);
            if clip {
                launcher::load_clip(self.tx.clone());
            }
            self.dirty(&SKind::Modal);
            return;
        }
        // та же клавиша при открытом мастере: спросить, а не закрыть молча
        if same && m == Modal::Settings && self.st.welcome.is_some() {
            self.welcome_ask();
            return;
        }
        self.close_all();
        if same {
            return;
        }
        let stale: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| matches!(s.kind, SKind::Modal | SKind::Dim))
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            self.destroy(id);
        }
        self.st.closing_modal = None;
        crate::launcher::set_was_drawer(false);
        crate::launcher::set_was_quick(false);
        let out = self.focus_out();
        let (w, h) = match m {
            Modal::Launcher => launcher::size_for(&self.st.set, clip),
            Modal::Power => crate::power::SIZE,
            Modal::Settings => {
                let (ow, oh) = self.output_size(&out);
                crate::settings::size_for_output(&self.st.set, ow, oh)
            }
            Modal::Reply => crate::reply::SIZE,
            Modal::Walls => crate::walls::SIZE,
        };
        self.st.modal = Some(m);
        match m {
            Modal::Launcher => {
                self.st.apps = icons::load_apps();
                self.st.launcher.quick = false;
                self.st.launcher.use_folders = self.st.set.launcher_layout == "float";
                self.st.launcher.open(clip, &self.st.apps, &self.st.niri.wins);
                if clip {
                    launcher::load_clip(self.tx.clone());
                }
            }
            Modal::Power => self.st.power_cur = 0,
            Modal::Reply | Modal::Walls => {}
            Modal::Settings => {
                self.st.mods_here = crate::welcome::Here::probe();
                if self.st.set.settings_modern {
                    self.settings_home_load(false);
                }
                self.tab_probe();
                self.st.hex.set(&self.st.set.accent.clone());
                if self.st.sel_widget == 0 {
                    self.st.sel_widget = self.st.set.widgets.first().map(|w| w.id).unwrap_or(0);
                }
            }
        }
        let full_grid = m == Modal::Launcher && !clip && matches!(self.st.set.launcher_layout.as_str(), "float" | "drawer");
        let (layer, anchor, size, excl) = if full_grid {
            (Layer::Top, Anchor::all(), (0, 0), 0)
        } else {
            let r = crate::render::rise_of(&SKind::Modal, &self.st.set);
            (Layer::Overlay, Anchor::empty(), (w, h + r), -1)
        };
        let (dim_layer, dim_excl) = if full_grid { (Layer::Top, 0) } else { (Layer::Overlay, -1) };
        self.mk(SKind::Dim, &out, dim_layer, "yami-dim", Anchor::all(), (0, 0), (0, 0, 0, 0), dim_excl, KeyboardInteractivity::None);
        self.mk(SKind::Modal, &out, layer, match m {
            Modal::Launcher => "yami-launcher",
            Modal::Power => "yami-power",
            Modal::Settings => "yami-settings",
            Modal::Reply => "yami-reply",
            Modal::Walls => "yami-walls",
        }, anchor, size, (0, 0, 0, 0), excl, KeyboardInteractivity::Exclusive);
        // мастер, который закрыли не пройдя: настройки возвращают в него
        if m == Modal::Settings {
            self.welcome_unpark();
        }
    }

    /// тащим настройки за заголовок: окно открывается по центру (без якоря), при первом сдвиге
    /// получает якорь сверху слева и дальше едет полями. Заголовок не уходит за край экрана
    pub fn modal_drag(&mut self, sid: u32, dx: f64, dy: f64) {
        let Some((w, h, out)) = self.surfs.get(&sid).map(|s| (s.w, s.h, s.output.clone())) else { return };
        let (ow, oh) = self.output_size(&out);
        let at = self.modal_at.filter(|m| m.0 == sid).map(|m| m.1);
        let start = *self.mdrag.get_or_insert(at.unwrap_or(((ow - w) / 2, (oh - h) / 2)));
        let nx = (start.0 + dx.round() as i32).clamp(80 - w, ow - 80);
        let ny = (start.1 + dy.round() as i32).clamp(0, (oh - 40).max(0));
        if at.is_none() {
            if let Some(s) = self.surfs.get(&sid) {
                s.layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            }
        }
        self.modal_at = Some((sid, (nx, ny)));
        self.move_surface(sid, nx, ny);
    }

    /// все клавиши — шеллу (запись сочетания): niri не ловит свои бинды, пока фокус у настроек
    pub fn inhibit_shortcuts(&mut self, on: bool) {
        if let Some(i) = self.ksi.take() {
            i.destroy();
        }
        if !on {
            return;
        }
        let surf = self.surfs.values().find(|s| s.kind == SKind::Modal).map(|s| s.layer.wl_surface().clone());
        let seat = self.seat.seats().next();
        if let (Some(mgr), Some(surf), Some(seat)) = (&self.ksi_mgr, surf, seat) {
            self.ksi = Some(mgr.inhibit_shortcuts(&surf, &seat, &self.qh, ()));
        }
    }

    pub fn finish_closing_modal(&mut self, m: Modal) {
        if self.st.modal == Some(m) {
            return;
        }
        match m {
            Modal::Walls => self.walls_free(),
            Modal::Settings => {
                self.sets_free();
                self.welcome_park();
                self.st.sfind.clear();
                self.st.sfind_idx.clear();
                self.st.srail_open = None;
                self.st.srail_scroll = 0;
                self.st.skbd_on = false;
                self.st.skbd_rect.set(None);
                self.st.skbd_anim = None;
                self.st.snav_open = None;
                self.st.snav_rect.set(None);
                self.st.snav_anim = None;
                self.st.snav_ci_anim = None;
                self.st.snav_bar_at.set(None);
                self.st.snav_hov.set((None, false));
                self.settings_home_free();
                if self.st.set.settings_modern {
                    self.st.stab = "home";
                }
            }
            Modal::Launcher => {
                self.st.launcher.thumbs_free();
            }
            _ => {}
        }
    }

    pub fn close_modal(&mut self) {
        let Some(closed) = self.st.modal.take() else {
            return;
        };
        if let Some(prev) = self.st.closing_modal.take() {
            self.finish_closing_modal(prev);
        }
        // следующее окно снова откроется по центру
        self.modal_at = None;
        self.keys_capture(None);
        self.st.field_focus = None;
        if closed == Modal::Launcher {
            crate::launcher::stop_yt_preview();
        }
        // код настроек и выбора обоев велик, а нужен изредка: через полминуты — из памяти
        if matches!(closed, Modal::Settings | Modal::Walls) {
            self.shed_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        }
        let smooth_close = self.st.set.smooth_anim() && self.st.set.anim_close;
        if smooth_close {
            self.st.closing_modal = Some(closed);
        } else {
            self.finish_closing_modal(closed);
        }
        self.close_kind(&SKind::Modal);
        self.close_kind(&SKind::Dim);
        self.sync_sidebar_edge();
        // если поверхность уже удалена (не анимируется), подчистить сразу
        if smooth_close && !self.surfs.values().any(|s| s.kind == SKind::Modal && s.closing) {
            if let Some(m) = self.st.closing_modal.take() {
                self.finish_closing_modal(m);
            }
        }
    }

    // ── всплывашки бара ─────────────────────────────────────────────────────
    /// всплывашка бара; at — точка на мониторе у модуля, который её открыл (x — середина у
    /// верхнего и нижнего бара, y — у бокового)
    pub fn open_popup(&mut self, kind: &'static str, out: &str, at: (i32, i32)) {
        let same = self.st.popup_is(kind);
        self.close_popup();
        self.close_menu();
        if same {
            return;
        }
        self.close_modal();
        self.st.popup = Some(Popup { kind, at: (out.to_string(), at.0, at.1) });
        self.lyrics_want();
        // модули бара рисуют, открыта ли их всплывашка (стрелка трея, календарь)
        self.dirty(&SKind::Bar);
        match kind {
            "net" => {
                popups::reset_net_saved_view();
                net::refresh_wifi(self.tx.clone());
            }
            "gpuproc" => crate::gpuproc::maybe_scan(true),
            "bt" => net::refresh_bt(self.tx.clone()),
            "profile" => crate::profile::refresh(None, self.tx.clone()),
            "sidebar" => {
                crate::sidebar::reset_scroll();
                crate::sidebar::drag_reset();
                crate::sidebar::reset_leave();
                crate::sidebar::reset_controls();
                crate::sidebar::reset_edit_mode();
                crate::dns::refresh_async();
                net::refresh_wifi(self.tx.clone());
                net::refresh_bt(self.tx.clone());
                crate::profile::refresh(None, self.tx.clone());
                crate::gpuproc::maybe_scan(true);
            }
            "cal" => self.st.cal_month = 0,
            _ => {}
        }
        self.viz_sync();
        let (w, h) = if kind == "sidebar" {
            let (ow, oh) = self.output_size(out);
            crate::sidebar::size_for_output(&self.st, ow, oh)
        } else {
            popups::size(kind, &self.st)
        };
        if kind == "net" {
            popups::reset_net_anim(h);
        }
        self.mk_catcher(out);
        let (x, top) = self.popup_place(out, at, w, h);
        let rise = if kind == "sidebar" { 0 } else { crate::render::rise_of(&SKind::Popup, &self.st.set) };
        let layer = if kind == "sidebar" { Layer::Overlay } else { Layer::Top };
        let id = self.mk(SKind::Popup, out, layer, "yami-popup", Anchor::TOP | Anchor::LEFT, (w, h + rise), (top, 0, 0, x), -1, KeyboardInteractivity::OnDemand);
        if let Some(s) = self.surfs.get_mut(&id) {
            s.margin = (x, top);
            s.applied = s.margin;
            if kind == "sidebar" {
                s.input = Some(crate::sidebar::edit_input_rects(w, h));
            }
        }
        self.sync_sidebar_edge();
    }

    /// левый верхний угол поверхности всплывашки w×h. Видимый край — в 6 px от бара (где бы он ни
    /// был); содержимое внутри поверхности опущено на высоту подъёма (12), поэтому сама поверхность
    /// выше на неё. Прибита к левому верхнему углу: от него меню трея ищет свою строку, а выросшая
    /// всплывашка (список сетей) встаёт заново, не уходя под нижний бар
    fn popup_place(&self, out: &str, at: (i32, i32), w: i32, h: i32) -> (i32, i32) {
        let (ow, oh) = self.output_size(out);
        let (bt, br, bb, bl) = self.bar_reserve(out);
        if self.st.popup_is("sidebar") {
            let x = (ow - br - w).max(0);
            return (x, 0);
        }
        let (x, y) = if bl > 0 || br > 0 {
            // боковой бар: рядом с ним, по высоте — напротив модуля
            let x = if bl > 0 { bl + 6 } else { ow - br - 6 - w };
            (x.max(0), (at.1 - h / 2).clamp(6, (oh - h - 6).max(6)))
        } else if bb > 0 {
            ((at.0 - w / 2).clamp(6, (ow - w - 6).max(6)), (oh - bb - 6 - h).max(0))
        } else {
            ((at.0 - w / 2).clamp(6, (ow - w - 6).max(6)), bt + 6)
        };
        let rise = crate::render::rise_of(&SKind::Popup, &self.st.set);
        if self.st.set.jelly_anim() {
            if self.st.set.bar_pos == "bottom" {
                (x, (y - rise).max(0))
            } else {
                (x, y.min((oh - h - rise).max(0)))
            }
        } else if self.st.set.smooth_anim() && self.st.set.bar_pos == "bottom" {
            (x, y.min((oh - h - rise).max(0)))
        } else {
            (x, (y - rise).max(0))
        }
    }

    pub fn resize_settings(&mut self) {
        if self.st.modal != Some(Modal::Settings) {
            return;
        }
        let out = self.focus_out();
        let (ow, oh) = self.output_size(&out);
        let (w, h) = crate::settings::size_for_output(&self.st.set, ow, oh);
        self.st.sscroll = (0, self.st.stab);
        self.st.stab_scroll = 0;
        self.st.skbd_rect.set(None);
        self.st.skbd_anim = None;
        self.st.snav_rect.set(None);
        self.st.snav_anim = None;
        self.st.snav_ci_anim = None;
        self.st.snav_hov.set((None, false));
        self.modal_at = None;
        for s in self.surfs.values_mut() {
            if s.kind == SKind::Modal && !s.closing {
                s.layer.set_anchor(Anchor::empty());
                s.layer.set_margin(0, 0, 0, 0);
                let rise = crate::render::rise_of(&SKind::Modal, &self.st.set);
                s.layer.set_size(w as u32, (h + rise) as u32);
                s.layer.commit();
                s.dirty = true;
            }
        }
    }

    pub fn resize_popup(&mut self) {
        let Some(p) = &self.st.popup else { return };
        let (w, h) = if p.kind == "sidebar" {
            let (ow, oh) = self.output_size(&p.at.0);
            crate::sidebar::size_for_output(&self.st, ow, oh)
        } else {
            popups::size(p.kind, &self.st)
        };
        let (out, ax, ay) = p.at.clone();
        let (x, top) = self.popup_place(&out, (ax, ay), w, h);
        for s in self.surfs.values_mut() {
            let rise = if p.kind == "sidebar" { 0 } else { crate::render::rise_of(&SKind::Popup, &self.st.set) };
            if s.kind == SKind::Popup && !s.closing && (s.w != w || s.h != h + rise || s.margin != (x, top)) {
                s.layer.set_size(w as u32, (h + rise) as u32);
                s.layer.set_margin(top, 0, 0, x);
                s.layer.commit();
                s.margin = (x, top);
                s.applied = s.margin;
            }
        }
    }

    pub fn close_popup(&mut self) {
        if let Some(p) = self.st.popup.take() {
            if p.kind == "sidebar" {
                crate::sidebar::mark_closed();
                crate::sidebar::set_edit_mode(false);
                crate::sidebar::reset_leave();
            }
            self.st.closing_popup = self.st.set.smooth_anim().then_some(p);
            self.dirty(&SKind::Bar);
            self.st.field_focus = None;
            self.close_kind(&SKind::Popup);
            if self.st.menu.is_none() {
                self.close_kind(&SKind::Catcher);
            }
            self.viz_sync();
            self.sync_sidebar_edge();
        }
    }

    /// прозрачный ловец кликов мимо всплывашки (бар остаётся живым)
    pub fn mk_catcher(&mut self, out: &str) {
        if self.find(&SKind::Catcher).is_empty() {
            let id = self.mk(SKind::Catcher, out, Layer::Top, "yami-catch", Anchor::all(), (0, 0), (0, 0, 0, 0), -1, KeyboardInteractivity::None);
            // ловит всё, кроме самого бара: бар живой, а поля вокруг плавающего — нет
            let (w, h) = self.output_size(out);
            let mut rs = vec![R::new(0, 0, w, h)];
            if let Some(b) = self.bar_rect(out) {
                rs = vec![R::new(0, 0, w, b.y), R::new(0, b.y, b.x, b.h), R::new(b.right(), b.y, w - b.right(), b.h), R::new(0, b.bottom(), w, h - b.bottom())];
                rs.retain(|r| r.w > 0 && r.h > 0);
            }
            if let Some(s) = self.surfs.get_mut(&id) {
                s.input = Some(rs);
            }
        }
    }

    // ── меню ────────────────────────────────────────────────────────────────
    pub fn open_menu(&mut self, m: menu::MenuState) {
        self.close_menu();
        let out = m.output.clone();
        let (w, h) = menu::size(&m, &mut self.res.fonts);
        let (ow, oh) = self.output_size(&out);
        // бар не закрываем, у какого бы края он ни был: меню из него встаёт рядом
        let (bt, br, bb, bl) = self.bar_reserve(&out);
        let x = m.x.clamp(4 + bl, (ow - w - 8 - br).max(4 + bl));
        let y = m.y.clamp(4.max(bt - 4), (oh - h - 8 - bb).max(4));
        self.st.menu = Some(m);
        self.mk_catcher(&out);
        let rise = crate::render::rise_of(&SKind::Menu, &self.st.set);
        let my = (y - rise + 4).max(0);
        self.mk(SKind::Menu, &out, Layer::Overlay, "yami-menu", Anchor::TOP | Anchor::LEFT, (w, h + rise), (my, 0, 0, x), -1, KeyboardInteractivity::OnDemand);
    }
    pub fn close_menu(&mut self) {
        if let Some(m) = self.st.menu.take() {
            self.st.closing_menu = self.st.set.smooth_anim().then_some(m);
            self.close_kind(&SKind::Menu);
            if self.st.popup.is_none() {
                self.close_kind(&SKind::Catcher);
            }
        }
    }
}
