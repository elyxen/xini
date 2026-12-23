// Клики и колесо: зона под курсором → действие. ЛКМ — основное, ПКМ — меню / второе,
// СКМ — третье (закрыть окно, свернуть). Колесо — громкость, столы, месяцы.

use crate::app::{App, Modal, SKind};
use crate::gfx::R;
use crate::ui::Act;
use crate::{audio, net};

const LMB: u32 = 0x110;
const RMB: u32 = 0x111;
const MMB: u32 = 0x112;

impl App {
    /// откуда открывать всплывашку: центр зоны в координатах монитора
    fn anchor(&self, sid: u32, zone: R) -> (String, i32, i32) {
        let s = self.surfs.get(&sid);
        let out = s.map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out());
        let (mx, my) = s.map(|s| s.margin).unwrap_or((0, 0));
        (out, mx + zone.x + zone.w / 2, my + zone.bottom())
    }

    /// куда ставить меню у элемента бара (окно стола, значок трея): под ним у верхнего, над нижним
    /// (open_menu прижмёт), сбоку — у бокового; ax, ay — из anchor
    fn bar_menu_at(&self, out: &str, zone: R, ax: i32, ay: i32) -> (i32, i32) {
        let (_, br, _, bl) = self.bar_reserve(out);
        if bl > 0 {
            (bl + 4, ay - zone.h)
        } else if br > 0 {
            (i32::MAX / 2, ay - zone.h)
        } else if crate::bar::low(&self.st.set) {
            (ax - 20, ay)
        } else {
            (ax - 20, self.bar_bottom(out) + 2)
        }
    }

    pub fn on_click(&mut self, a: Act, button: u32, sid: u32, zone: R, double: bool) {
        let kind = self.surf_kind(sid);
        // клик мимо всплывашки/меню
        if kind == Some(SKind::Catcher) {
            self.close_popup();
            self.close_menu();
            return;
        }
        if self.settings_click(&a) {
            return;
        }
        let (out, ax, ay) = self.anchor(sid, zone);
        match a {
            Act::Block => {
                if self.st.field_focus.is_some() && kind != Some(SKind::Modal) {
                    self.st.field_focus = None;
                }
            }
            Act::CloseModal => {
                // крестик мастера не закрывает его сразу: нечаянный щелчок не должен стоить настройки
                if self.st.welcome.is_some() {
                    self.welcome_ask();
                } else {
                    self.close_modal();
                }
            }
            // ── выбор обоев ─────────────────────────────────────────────────
            Act::WallPick(i) => self.walls_pick(i),
            Act::WallsBack => self.walls_back(),
            Act::WallsDir => self.walls_ask(true),
            Act::WallsFile => self.walls_ask(false),
            // ── бар ─────────────────────────────────────────────────────────
            Act::Launcher => self.toggle_modal(Modal::Launcher, button == RMB),
            Act::Plug(cmd) => App::sh(&cmd),
            Act::NightToggle => self.night_toggle(),
            Act::ReplySend => self.reply_send(),
            Act::Power => self.toggle_modal(Modal::Power, false),
            Act::Settings => self.toggle_modal(Modal::Settings, false),
            Act::Curtain => self.curtain_cmd(""),
            Act::Ws(id) => {
                if let Some(ws) = self.st.niri.ws.iter().find(|w| w.id == id).cloned() {
                    self.st.niri.focus_ws(&ws);
                }
            }
            Act::Task(id) => match button {
                RMB => {
                    let (x, y) = if matches!(kind, Some(SKind::Bar | SKind::BarIsland(_))) { self.bar_menu_at(&out, zone, ax, ay) } else { (ax - 20, ay + 2) };
                    self.open_window_menu(id, &out, x, y)
                }
                MMB => self.st.niri.close_window(id),
                _ => self.st.niri.toggle_minimize(id),
            },
            Act::Tray(svc) => {
                let Some(it) = self.st.tray.iter().find(|t| t.service == svc) else { return };
                let (bus, path, menu, is_menu) = (it.bus.clone(), it.path.clone(), it.menu.clone(), it.is_menu);
                // меню программы: под значком в баре или под её строкой во всплывашке трея
                let in_popup = kind == Some(SKind::Popup);
                self.tray_anchor = Some(if in_popup {
                    (out.clone(), ax - zone.w / 2 + 8, ay + 2)
                } else {
                    let (x, y) = self.bar_menu_at(&out, zone, ax, ay);
                    (out.clone(), x, y)
                });
                if button == RMB || (button == LMB && is_menu) {
                    if !menu.is_empty() {
                        crate::dbus::tray_menu(&svc, &bus, &menu, self.tx.clone());
                    } else {
                        crate::dbus::tray_call(&bus, &path, "ContextMenu", ax, ay);
                    }
                } else {
                    crate::dbus::tray_call(&bus, &path, if button == MMB { "SecondaryActivate" } else { "Activate" }, ax, ay);
                    // программа открыла окно: всплывашка трея своё сделала
                    if in_popup {
                        self.close_popup();
                    }
                }
            }
            Act::Mode => self.ipc("stacking"),
            Act::Kb => self.st.niri.act(serde_json::json!({"SwitchLayout": {"layout": "Next"}})),
            Act::Popup(k) => match (k, button) {
                ("sound", RMB) => audio::toggle_mute(),
                ("sound", MMB) => App::spawn(&["pavucontrol".into()]),
                // музыка: ПКМ — пауза/играть, СКМ — следующий трек
                ("media", RMB) => self.media_ctl("play-pause"),
                ("media", MMB) => self.media_ctl("next"),
                ("net", RMB) | ("bt", RMB) => App::spawn(&[if k == "net" { "nm-connection-editor" } else { "blueman-manager" }.into()]),
                ("cal", RMB) => {
                    self.st.set.dnd = !self.st.set.dnd;
                    self.settings_changed();
                }
                ("sys", RMB) => self.open_sysmon(),
                ("profile", RMB) => self.prof_step(1),
                _ => {
                    self.open_popup(k, &out, (ax, ay - zone.h / 2));
                    if matches!(k, "media" | "sound") {
                        self.lyrics_want();
                    }
                }
            },
            // ── лаунчер и питание ───────────────────────────────────────────
            Act::LRun(i) => {
                if button == RMB {
                    self.launcher_pin(i);
                } else {
                    self.launcher_run(i);
                }
            }
            Act::LSelect(i) => {
                if self.st.launcher.cur == i {
                    crate::launcher::stop_yt_preview();
                    self.launcher_run(i);
                } else {
                    self.st.launcher.cur = i;
                    self.st.launcher.keep_visible();
                    self.st.launcher.sync_preview(self.tx.clone());
                    self.dirty(&SKind::Modal);
                }
            }
            Act::LPrevPlay => {
                self.st.launcher.toggle_cur_preview();
                self.dirty(&SKind::Modal);
            }
            Act::LTab(clip) => self.toggle_modal(Modal::Launcher, clip),
            Act::LPin(i) => self.launcher_pin(i),
            Act::LDel(i) => self.launcher_del(i),
            Act::LWipe => self.launcher_wipe(),
            Act::LStar(slot, stars) => {
                crate::launcher::toggle_card_star(&self.st, slot + 0usize, stars + 0u8);
            }
            Act::LFilter(fidx) => {
                if self.st.launcher.quick {
                    crate::launcher::select_quick_pill(&mut self.st, fidx);
                } else {
                    crate::launcher::select_carousel_filter(fidx);
                }
            }
            Act::LPage(p) => {
                if self.st.launcher.quick {
                    crate::launcher::quick_scrollbar_jump(&mut self.st, p);
                    self.st.launcher.sync_preview(self.tx.clone());
                    self.dirty(&SKind::Modal);
                } else {
                    let n = self.st.launcher.items.len();
                    if n > 0 {
                        let per = crate::launcher::page_size(&self.st);
                        self.st.launcher.cur = (p * per).min(n - 1);
                        self.dirty(&SKind::Modal);
                    }
                }
            }
            Act::LFloat(i) => {
                if button == RMB {
                    self.launcher_float_rmb(i);
                } else {
                    self.launcher_run(i);
                }
            }
            Act::LFolderClose => self.launcher_folder_close(),
            Act::LFolderName => self.launcher_folder_edit_name(),
            Act::LFolderUngroup => self.launcher_folder_ungroup(),
            Act::LFolderApp(i) => {
                if button == RMB {
                    self.launcher_folder_remove(i);
                } else {
                    self.launcher_folder_run(i);
                }
            }
            Act::PowerDo(i) => self.power_do(i),
            // ── меню ────────────────────────────────────────────────────────
            Act::Menu(i) => self.menu_pick(i),
            Act::MenuBack => self.menu_pick(0),
            // ── всплывашки ──────────────────────────────────────────────────
            Act::CalMonth(d) => {
                self.st.cal_month = if d == 0 { 0 } else { self.st.cal_month + d };
            }
            Act::VolSlider | Act::MicSlider | Act::AppVol(_) | Act::CtlVol | Act::CtlBright | Act::SideVol | Act::SideBright | Act::SideNotifScroll | Act::SidePaletteDrag => {}
            Act::SideCaffeine => {
                crate::sidebar::toggle_caffeine();
                self.dirty(&SKind::Popup);
            }
            Act::SideUsageReset => {
                crate::usage::reset();
                self.dirty(&SKind::Popup);
            }
            Act::SideEditToggle => {
                crate::sidebar::edit_toggle();
                self.resize_popup();
                self.dirty(&SKind::Popup);
            }
            Act::SideGalMenuToggle => {
                crate::sidebar::gal_menu_toggle();
                self.dirty(&SKind::Popup);
            }
            Act::SideGalAddPage(page) => {
                self.side_gallery_add_to_page(page);
            }
            Act::SideGalDel(slot) => {
                self.side_gallery_remove_slot(slot);
            }
            Act::SideBg | Act::SideDrag => {
                if button == RMB {
                    let (mx, my) = match self.ptr {
                        Some((p, px, py)) if p == sid => {
                            let (sx, sy) = self.surfs.get(&sid).map(|s| s.applied).unwrap_or((0, 0));
                            (sx + px.round() as i32, sy + py.round() as i32)
                        }
                        _ => (ax, ay),
                    };
                    self.open_sidebar_menu(&out, mx, my);
                }
            }
            Act::SideEditDrag(id) => {
                if button == RMB {
                    let (mx, my) = match self.ptr {
                        Some((p, px, py)) if p == sid => {
                            let (sx, sy) = self.surfs.get(&sid).map(|s| s.applied).unwrap_or((0, 0));
                            (sx + px.round() as i32, sy + py.round() as i32)
                        }
                        _ => (ax, ay),
                    };
                    self.open_sidebar_menu(&out, mx, my);
                } else {
                    self.side_mod_toggle(id);
                }
            }
            Act::SideGalleryPreset(slot, preset) => {
                self.side_gallery_apply_preset(slot, preset);
            }
            Act::SideControlsToggle => {
                crate::sidebar::toggle_controls();
                self.dirty(&SKind::Popup);
            }
            Act::SideTab(tab) => {
                crate::sidebar::set_tab(tab);
                self.dirty(&SKind::Popup);
            }
            Act::SideGalleryAdd(slot) => self.side_gallery_pick(slot, false),
            Act::SideGalleryAddDir(slot) => self.side_gallery_pick(slot, true),
            Act::SideGalleryStep(slot, step) => self.side_gallery_step(slot, step),
            Act::SideGalleryDel(slot) => self.side_gallery_del(slot),
            Act::SideGalleryFit(slot) => {
                if let Some(f) = crate::sidebar::gallery_fit_mut(&mut self.st.set, slot) {
                    *f = !*f;
                    self.settings_changed();
                    self.dirty(&SKind::Popup);
                }
            }
            Act::SidePageScroll => {}
            Act::SideGalleryAdjust(slot) => self.side_gallery_adjust_toggle(slot),
            Act::SideGalleryResetFocus(slot) => self.side_gallery_reset_focus(slot),
            Act::SideGalleryEnablePage(page) => self.side_gallery_enable_on_page(page),
            Act::SideGalleryScroll(_) => {}
            Act::SideShot => self.ipc("screenshot area"),
            Act::GameModeToggle => self.toggle_game_mode(),
            Act::DnsSet(id) => {
                crate::dns::apply_async(id);
                self.dirty(&SKind::Popup);
            }
            Act::GpuModeSet(m) => self.set_gpu_mode(m, true),
            Act::SideClose => self.close_popup(),
            Act::BarBg => match button {
                RMB => {
                    // у бокового бара панель встаёт напротив щелчка, а не у начала бара
                    let at = match self.ptr {
                        // зона фона — весь бар: точка щелчка = её угол + место мыши в ней
                        Some((p, x, y)) if p == sid => (ax - zone.w / 2 - zone.x + x as i32, ay - zone.bottom() + y as i32),
                        _ => (ax, ay - zone.h / 2),
                    };
                    self.toggle_control(&out, at)
                }
                _ => self.close_popup(),
            },
            Act::LockNow => {
                self.close_popup();
                self.lock_now();
            }
            Act::VolMute => audio::toggle_mute(),
            Act::MicMute => audio::toggle_mic(),
            Act::AppMute(i) => audio::mute_stream(i),
            Act::Sink(name) => audio::set_sink(&name),
            Act::SinkPort(sink, port) => audio::set_port(&sink, &port),
            Act::Source(name) => audio::set_source(&name),
            Act::MediaPlay => self.media_ctl("play-pause"),
            Act::MediaNext => self.media_ctl("next"),
            Act::MediaPrev => self.media_ctl("previous"),
            // шапка всплывашки музыки: ЛКМ — следующий плеер, ПКМ — прошлый
            Act::MediaPlayer => self.media_step(if button == RMB { -1 } else { 1 }),
            Act::MediaView => self.media_view_next(),
            Act::XiniPlayer(inst) => {
                if button == RMB {
                    crate::xini_sound::toggle_quit_target(&inst);
                    self.dirty_where(|k| matches!(k, crate::app::SKind::Popup));
                } else {
                    crate::xini_sound::clear_quit_target();
                    self.st.media_pick = inst;
                    self.media_pick_sync();
                }
            }
            Act::XiniQuit(inst) => {
                crate::xini_sound::clear_quit_target();
                crate::media::quit(&inst);
                    self.dirty_where(|k| matches!(k, crate::app::SKind::Popup));
            }
            Act::XiniShuffle => {
                crate::xini_sound::toggle_shuffle();
                crate::media::shuffle_toggle(&self.st.media.inst);
            }
            Act::XiniLoop => {
                let mode = crate::xini_sound::cycle_loop();
                crate::media::set_loop(&self.st.media.inst, mode);
            }
            Act::XiniPanel(p) => crate::xini_sound::toggle_panel(p),
            Act::XiniVizMode(m) => crate::xini_sound::set_viz_mode(m),
            Act::XiniLyrics => {
                crate::xini_sound::toggle_lyrics_mode();
                self.lyrics_want();
            }
            Act::XiniSearch => crate::xini_sound::toggle_search_mode(),
            Act::XiniSearchField | Act::XiniSearchScroll => {}
            Act::XiniSearchGo => crate::xini_sound::trigger_search_now(),
            Act::XiniSearchClear => crate::xini_sound::clear_search(),
            Act::XiniSearchPlay(i) => {
                if button == RMB {
                    crate::xini_sound::queue_result(i);
                } else {
                    crate::xini_sound::play_result(i);
                }
            }
            Act::XiniSearchQueue(i) => crate::xini_sound::queue_result(i),
            Act::XiniLyricsSeek(idx) => {
                if let Some(line) = self.st.lyrics.lines.get(idx) {
                    if line.at >= 0.0 {
                        let t = line.at.max(0.0);
                        self.st.media.pos = t;
                        self.st.media.at = std::time::Instant::now();
                        crate::media::seek(&self.st.media.inst, t);
                        crate::xini_sound::on_lyrics_seek(idx, t);
                    }
                }
            }
            Act::XiniLyricsTranslate => crate::xini_sound::toggle_lyrics_translate(),
            Act::XiniLyricsDancer => crate::xini_sound::cycle_lyrics_dancer(),
            Act::XiniStreamStep(idx, d) => {
                if let Some(s) = self.st.audio.streams.iter().find(|s| s.idx == idx) {
                    audio::set_stream(idx, (s.vol + d as f64 / 100.0).clamp(0.0, 1.5));
                }
            }
            Act::Wifi(on) => net::wifi_cmd(vec!["radio".into(), "wifi".into(), if on { "on" } else { "off" }.into()], self.tx.clone(), self.st.net.clone()),
            Act::WifiNet(ssid) => self.wifi_connect(&ssid),
            Act::WifiBand(ssid) => self.wifi_toggle_band(&ssid),
            Act::WifiDisconnect(ssid) => self.wifi_disconnect(&ssid),
            Act::WifiRescan => {
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::app::Msg::Net(net::query_wifi(true)));
                });
            }
            Act::NetEditor => {
                crate::popups::toggle_net_saved_view();
                self.st.wifi_target.clear();
                self.st.field_focus = None;
                net::refresh_wifi(self.tx.clone());
                self.resize_popup();
                self.dirty(&SKind::Popup);
            }
            Act::NetUp(uuid) => net::wifi_cmd(vec!["connection".into(), "up".into(), "uuid".into(), uuid], self.tx.clone(), self.st.net.clone()),
            Act::NetDown(uuid) => net::wifi_cmd(vec!["connection".into(), "down".into(), "uuid".into(), uuid], self.tx.clone(), self.st.net.clone()),
            Act::NetAuto(uuid, on) => net::wifi_cmd(
                vec![
                    "connection".into(),
                    "modify".into(),
                    "uuid".into(),
                    uuid,
                    "connection.autoconnect".into(),
                    if on { "yes" } else { "no" }.into(),
                ],
                self.tx.clone(),
                self.st.net.clone(),
            ),
            Act::NetForget(uuid) => net::wifi_cmd(vec!["connection".into(), "delete".into(), "uuid".into(), uuid], self.tx.clone(), self.st.net.clone()),
            Act::NetScroll => {}
            Act::BtManager => {
                self.close_popup();
                App::open_tool(&["blueman-manager", "overskride"], &["bluetoothctl"]);
            }
            Act::BtPower(on) => net::bt_power(&self.st.bt.adapter.clone(), on, self.tx.clone()),
            Act::BtDev(path) => {
                let Some(d) = self.st.bt.devices.iter().find(|d| d.path == path).cloned() else { return };
                net::bt_toggle_dev(d, self.tx.clone(), self.st.bt.clone());
            }
            Act::BtScan => net::bt_scan(&self.st.bt.adapter.clone(), self.tx.clone()),
            Act::BtForget(path) => net::bt_forget(&self.st.bt.adapter.clone(), &path, self.tx.clone(), self.st.bt.clone()),
            Act::CastStop(id) => self.st.niri.act(serde_json::json!({"StopCast": {"session_id": id}})),
            Act::CastPick => self.cast_pick(),
            Act::OpenTab(tab) => {
                self.close_popup();
                if tab == "bar" {
                    self.st.bar_ed.look = true;
                }
                self.open_settings_tab(tab);
            }
            Act::BtSettings => {
                self.close_popup();
                self.open_settings_tab("bt");
            }
            Act::Dnd => {
                self.st.set.dnd = !self.st.set.dnd;
                self.settings_changed();
            }
            Act::NotifClear => {
                for id in self.st.notifs.history.iter().map(|n| n.id).collect::<Vec<_>>() {
                    crate::dbus::notif_closed(id, 2);
                }
                self.st.notifs.history.clear();
                self.st.notifs.popups.clear();
                self.st.notifs.leaving.clear();
                self.sync_notifs();
                self.resize_popup();
            }
            Act::NotifDel(id) => {
                self.st.notifs.remove(id, kind == Some(SKind::Popup));
                crate::dbus::notif_closed(id, 2);
                self.sync_notifs();
            }
            Act::NotifAct(id, key) if key == "inline-reply" => self.reply_open(id),
            Act::NotifAct(id, key) => {
                if !self.update_note_action(id) {
                    crate::dbus::notif_action(id, &key);
                }
                self.st.notifs.remove(id, false);
                crate::dbus::notif_closed(id, 2);
                self.sync_notifs();
            }
            Act::NotifClick(id) => {
                if button == RMB {
                    self.st.notifs.remove(id, false);
                    crate::dbus::notif_closed(id, 2);
                    self.sync_notifs();
                } else {
                    self.notif_click(id, true);
                    if kind == Some(SKind::Popup) {
                        self.close_popup();
                    }
                }
            }
            Act::DockItem(i) => self.dock_click(i, button, sid, zone),
            Act::DockLauncher => self.toggle_modal(Modal::Launcher, button == RMB),
            Act::DockTrash => self.dock_trash_click(button, sid, zone),
            Act::Pavu => {
                self.close_all();
                App::spawn(&["pavucontrol".into()]);
            }
            Act::SysMon => {
                self.close_all();
                self.open_sysmon();
            }
            // ── заголовки окон ──────────────────────────────────────────────
            Act::TDrag(id) => match button {
                RMB => self.open_window_menu(id, &out, ax - zone.w / 2 + 40, ay + 2),
                MMB => self.st.niri.close_window(id),
                _ => {
                    if double {
                        self.window_op(id, "maximize");
                    } else {
                        self.st.niri.act(serde_json::json!({"FocusWindow": {"id": id}}));
                    }
                }
            },
            Act::TSize(id) => self.st.niri.act(serde_json::json!({"FocusWindow": {"id": id}})),
            Act::TMin(id) => self.st.niri.minimize(id),
            Act::TMax(id) => self.window_op(id, "maximize"),
            Act::TClose(id) => self.st.niri.close_window(id),
            // ── виджеты ─────────────────────────────────────────────────────
            Act::WDrag(id) | Act::WMenu(id) => {
                if button == RMB || matches!(a, Act::WMenu(_)) {
                    self.open_widget_menu(id);
                }
            }
            Act::EditDone => self.set_editing(false),
            Act::BarEditMod(m) => {
                if double && button == LMB && self.st.editing {
                    self.bar_detach_module(&m, ax - zone.w / 2);
                }
            }
            Act::BarIslandMod(iid, m) => {
                if button == RMB && self.st.editing {
                    self.bar_island_reset_pad(iid);
                } else if double && button == LMB && self.st.editing {
                    self.bar_island_double_click(iid, &m);
                }
            }
            Act::BarIslandDrag(iid) => {
                if button == RMB && self.st.editing {
                    self.bar_island_reset_pad(iid);
                } else if double && button == LMB && self.st.editing {
                    self.bar_island_join_to_main(iid);
                }
            }
            Act::EditWidgets => self.set_edit_widgets_open(!crate::widgets::edit_widgets_open()),
            Act::EditAddWidget(k) => self.add_desktop_widget(k),
            Act::EditSidebar => {
                self.set_editing(false);
                let out = self.focus_out();
                if !self.st.popup_is("sidebar") {
                    self.open_popup("sidebar", &out, (0, 0));
                }
                crate::sidebar::set_edit_mode(true);
                self.resize_popup();
                self.dirty(&SKind::Popup);
            }
            Act::LockField => {}
            Act::Prof(p) => self.prof_set(p),
            Act::Disp(_) | Act::DispSel(_) | Act::DispDrag(_) => self.disp_click(&a),
            _ => {}
        }
        self.dirty_all();
    }

    pub fn on_wheel(&mut self, a: Act, d: i32) {
        let up = d < 0;
        match a {
            Act::Popup("sound" | "media") | Act::VolSlider | Act::VolMute => audio::step_volume(if up { 1 } else { -1 }),
            Act::XiniSearchScroll | Act::XiniSearchPlay(_) | Act::XiniSearchQueue(_) => {
                crate::xini_sound::search_wheel(d);
                self.dirty(&SKind::Popup);
            }
            Act::WallPick(_) | Act::WallsScroll => self.walls_scroll(if up { -1 } else { 1 }),
            // ползунки панели управления: шаг 5 %
            Act::CtlVol | Act::SideVol => audio::step_volume(if up { 1 } else { -1 }),
            Act::CtlBright | Act::SideBright => {
                if let Some(v) = self.st.bright {
                    self.control_drag(&Act::CtlBright, (v + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0));
                }
            }
            Act::MicSlider | Act::MicMute => {
                let v = (self.st.audio.mic + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                audio::set_mic(v);
            }
            Act::AppVol(i) | Act::AppMute(i) => {
                if let Some(s) = self.st.audio.streams.iter().find(|s| s.idx == i) {
                    audio::set_stream(i, (s.vol + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0));
                }
            }
            Act::KeyScroll | Act::KeyRec(_) | Act::KeyReset(_) | Act::KeyDel(_) => self.keys_wheel(d),
            Act::Ws(_) => {
                self.st.niri.act(if up { serde_json::json!({"FocusWorkspaceUp": {}}) } else { serde_json::json!({"FocusWorkspaceDown": {}}) });
            }
            Act::DockItem(i) => self.dock_wheel(i, up),
            Act::Popup("profile") | Act::Prof(_) => self.prof_step(if up { -1 } else { 1 }),
            Act::Kb => self.st.niri.act(serde_json::json!({"SwitchLayout": {"layout": if up { "Prev" } else { "Next" }}})),
            Act::NetScroll | Act::NetUp(_) | Act::NetDown(_) | Act::NetAuto(..) | Act::NetForget(_) => {
                crate::popups::net_saved_wheel(d, self.st.net.saved.len());
                self.dirty(&SKind::Popup);
            }
            Act::SideNotifScroll | Act::NotifClick(_) | Act::NotifDel(_) => {
                crate::sidebar::notif_wheel(d, self.st.notifs.history.len());
                self.dirty(&SKind::Popup);
            }
            Act::SidePageScroll | Act::SideGalleryEnablePage(_) => {
                crate::sidebar::page_wheel(d);
                self.dirty(&SKind::Popup);
            }
            Act::SideGalleryScroll(slot)
            | Act::SideGalleryStep(slot, _)
            | Act::SideGalleryFit(slot)
            | Act::SideGalleryAdjust(slot)
            | Act::SideGalleryResetFocus(slot)
            | Act::SideGalleryAdd(slot)
            | Act::SideGalleryAddDir(slot)
            | Act::SideGalleryDel(slot) => {
                if crate::sidebar::page_is_scrollable() && !crate::sidebar::gallery_is_adjusting(slot) {
                    crate::sidebar::page_wheel(d);
                    self.dirty(&SKind::Popup);
                } else if !crate::sidebar::gallery_is_adjusting(slot) {
                    self.side_gallery_step(slot, if up { -1 } else { 1 });
                }
            }
            Act::CalMonth(_) | Act::Popup("cal") => {
                self.st.cal_month += if up { -1 } else { 1 };
                self.dirty(&SKind::Popup);
            }
            Act::LRun(_) | Act::LSelect(_) | Act::LFloat(_) | Act::LStar(_, _) | Act::LFilter(_) | Act::LPage(_) => {
                if self.st.launcher.open_folder.is_some() {
                    return;
                }
                let n = self.st.launcher.items.len();
                if n > 0 {
                    if crate::launcher::is_grid(&self.st) {
                        let per = crate::launcher::page_size(&self.st);
                        let page = self.st.launcher.cur / per;
                        let pages = n.div_ceil(per);
                        let next = if up {
                            page.saturating_sub(1)
                        } else {
                            (page + 1).min(pages.saturating_sub(1))
                        };
                        self.st.launcher.cur = (next * per).min(n - 1);
                    } else {
                        let c = self.st.launcher.cur as i32 + if up { -1 } else { 1 };
                        self.st.launcher.cur = c.clamp(0, n as i32 - 1) as usize;
                        self.st.launcher.keep_visible();
                    }
                    self.st.launcher.sync_preview(self.tx.clone());
                    self.dirty(&SKind::Modal);
                }
            }
            Act::Tray(svc) => {
                if let Some(it) = self.st.tray.iter().find(|t| t.service == svc) {
                    crate::dbus::tray_call(&it.bus, &it.path, "Scroll", if up { -120 } else { 120 }, 0);
                }
            }
            Act::SSlider(key, from, to, seg) => {
                let cur = crate::prefs::settings_get_f32(&self.st.set, key);
                let step = (to - from) / seg as f32;
                self.slider_set(key, (cur + if up { step } else { -step }).clamp(from, to));
            }
            Act::BarIslandDrag(iid) | Act::BarIslandMod(iid, _) => {
                if self.st.editing {
                    self.bar_island_step_pad(iid, if up { 1 } else { -1 });
                }
            }
            Act::SNum(k, _) => {
                self.st.set.step_num(k, if up { 1 } else { -1 });
                self.settings_changed();
            }
            _ => {}
        }
    }

    /// первая найденная графическая программа, иначе текстовая в терминале: на чистой системе
    /// nm-connection-editor и blueman часто не стоят, а nmtui и bluetoothctl идут с сервисами
    fn open_tool(gui: &[&str], tui: &[&str]) -> bool {
        if let Some(g) = gui.iter().find(|b| crate::doctor::which(b)) {
            App::spawn(&[g.to_string()]);
            return true;
        }
        let Some(bin) = tui.iter().find(|b| crate::doctor::which(b)) else { return false };
        let v = crate::launcher::in_term(vec![bin.to_string()]);
        App::spawn(&v);
        true
    }

    fn open_sysmon(&self) {
        if !App::open_tool(&[], &["btop", "htop"]) {
            App::spawn(&["plasma-systemmonitor".into()]);
        }
    }
}

