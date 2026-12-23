// Тик шелла: раз в секунду (100 мс, пока что-то движется) — часы, датчики, батарея, файл
// настроек, обновления; таймеры простоя (замок, гашение экрана).

use crate::app::*;
use crate::clock::local_now;
use crate::proc::reap_inherited;
use std::time::{Duration, Instant};

impl App {
    // ── тик: часы, датчики, файл настроек ───────────────────────────────────
    pub(crate) fn tick_interval(&self) -> Duration {
        let fast = !self.st.notifs.popups.is_empty() || self.st.osd.is_some() || self.st.field_focus.is_some() || self.st.locked || self.st.modal == Some(Modal::Launcher);
        let fast = fast || self.st.upd.busy.is_some() || self.st.dock_leave.is_some() || !self.st.dock_bounce.is_empty() || self.st.popup_is("sidebar");
        let yt_marquee = self.st.modal == Some(Modal::Launcher) && self.st.launcher.is_yt_list();
        let ms = if yt_marquee { 33 } else if fast { 100 } else { 1000 };
        // текст песни с метками: следующий тик — к смене строки, а не через секунду
        let next = self.lyrics_live().then(|| self.st.lyrics.next_in(self.st.media.now_pos())).flatten().map(|s| (s * 1000.0) as u64 + 20);
        Duration::from_millis(next.map_or(ms, |n| n.min(ms).max(33)))
    }

    /// всплывашка показывает текст песни с метками времени, и трек играет
    fn lyrics_live(&self) -> bool {
        let widget_on = self.st.set.widgets.iter().any(|w| w.on && w.kind == "lyrics");
        let popup_on = (self.st.popup_is("media") || self.st.popup_is("sound"))
            && (crate::xini_sound::lyrics_mode() || matches!(crate::popups::media_view(&self.st), "lyrics" | "both"));
        self.st.lyrics.synced && self.st.media.playing() && (widget_on || popup_on)
    }

    /// батарея садится: одно уведомление на 10% и одно на 5%, пока не поставят на зарядку
    pub(crate) fn bat_check(&mut self) {
        let Some(b) = self.st.sys.bat else { return };
        if b.charging || b.plugged {
            self.st.bat_warn = 0;
            return;
        }
        let lvl = if b.pct <= 5 { 2 } else if b.pct <= 10 { 1 } else { 0 };
        if lvl > self.st.bat_warn {
            self.st.bat_warn = lvl;
            let left = b.mins.map(|m| crate::tf!("осталось {} мин", "{} min left", "faltam {} min", m)).unwrap_or_default();
            self.toast_note(&crate::tf!("батарея {}%", "battery {}%", "bateria {}%", b.pct), if left.is_empty() { "подключи зарядку" } else { &left });
        }
    }

    pub(crate) fn tick(&mut self) {
        reap_inherited();
        let now = Instant::now();
        // старт позади (конфиги, темы значков, шрифты, все модули) или окно закрыто полминуты
        // назад: их код больше не исполняется — из памяти; нужное вернётся из кеша страниц
        if self.shed_at.is_some_and(|t| now >= t) && self.st.modal.is_none() && self.st.popup.is_none() {
            self.shed_at = None;
            yami_px::shed_code();
        }
        // текст песни: виджет на столе или всплывашка — подтянуть текст и перерисовать на смене строки
        if self.st.set.widgets.iter().any(|w| w.on && w.kind == "lyrics") {
            self.lyrics_want();
            if crate::xini_sound::desktop_lyrics_dirty(&self.st) {
                self.dirty_where(|k| matches!(k, SKind::Widget(_)));
            }
        }
        if self.lyrics_live() {
            let at = self.st.lyrics.now(self.st.media.now_pos());
            if at != self.st.lyrics.shown {
                self.st.lyrics.shown = at;
                self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
            }
        }
        if self.st.modal == Some(Modal::Launcher) && self.st.launcher.is_yt_list() {
            self.lyrics_want();
            self.dirty(&SKind::Modal);
        }
        // мигание курсора ввода — раз в полсекунды
        let blink = (self.st.started.elapsed().as_millis() / 500) % 2 == 0;
        if blink != self.st.blink {
            self.st.blink = blink;
            if self.st.field_focus.is_some() || self.st.locked || self.st.modal == Some(Modal::Launcher) {
                self.dirty(&SKind::Modal);
                self.dirty_where(|k| matches!(k, SKind::Widget(_) | SKind::Popup));
                for l in self.lock_surfs.iter_mut() {
                    l.dirty = true;
                }
            }
        }
        if now.duration_since(self.last_sample) >= Duration::from_millis(990) {
            self.last_sample = now;
            // игра на весь экран закрывает все бары: датчики видеокарты не нужны, а nvidia-smi раз в
            // 3 с под игрой — лишняя работа драйвера (рывки кадров)
            let fo = self.focus_out();
            let hidden = self.st.game.fullscreen && self.output_names().iter().all(|n| *n == fo || !self.bar_on(n));
            self.st.sys.want_gpu = self.st.sys.has_gpu && self.uses("gpu") && !hidden;
            self.st.sys.sample();
            let active_app = if self.st.locked {
                None
            } else {
                self.st.niri.wins.iter().find(|w| w.focused).map(|w| {
                    if !w.app_id.is_empty() {
                        w.app_id.as_str()
                    } else {
                        w.title.as_str()
                    }
                })
            };
            crate::usage::tick(active_app);
            self.weather_tick();
            self.wall_park();
            self.bat_check();
            // память видна только в настройках: не читать её каждую секунду зря
            if self.st.modal == Some(Modal::Settings) || self.st.rss == 0.0 {
                self.st.rss = crate::sys::self_mem_mb();
            }
            // вкладка скриншотов показывает файл yami-shot: он мог поменять его сам
            if self.st.modal == Some(Modal::Settings) && self.st.shot_cfg.fresh() {
                self.dirty(&SKind::Modal);
            }
            // плеер во всплывашке: время и полоса позиции идут (с эквалайзером их двигают его кадры)
            if crate::popups::shows_player(&self.st) && self.st.media.playing() && !crate::popups::shows_viz(&self.st) {
                self.dirty(&SKind::Popup);
            }
            if self.st.popup_is("gpuproc") || self.st.popup_is("sidebar") || self.st.set.on_bar("gpuproc") {
                crate::gpuproc::maybe_scan(false);
                if crate::gpuproc::take_dirty() {
                    self.dirty(&SKind::Bar);
                    if self.st.popup_is("gpuproc") || self.st.popup_is("sidebar") {
                        self.resize_popup();
                        self.dirty(&SKind::Popup);
                    }
                }
            }
            let lt = local_now();
            let sec_needed = self.st.set.clock_seconds || self.st.set.widgets.iter().any(|w| w.on && (w.kind == "clock" || w.kind == "graph" || w.kind == "net"));
            if sec_needed || lt.min != self.last_min {
                self.last_min = lt.min;
                self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Widget(_) | SKind::Popup));
                for l in self.lock_surfs.iter_mut() {
                    l.dirty = true;
                }
            } else {
                self.dirty(&SKind::Bar);
            }
            self.check_settings_file();
            self.need_tick();
            self.welcome_tick();
            self.skwd_tick();
            crate::games::keep_gpu_awake_tick(self.st.game.manual);
            // ночной свет упал сам — значок в баре гаснет
            let n = self.st.night.running();
            if n != self.st.night.on {
                self.st.night.on = n;
                self.dirty(&SKind::Bar);
            }
            if self.st.started.elapsed().as_secs() % 60 == 0 {
                self.update_tick();
            }
            if self.st.started.elapsed().as_secs() % 5 == 0 {
                self.session_tick();
                self.templates_tick();
            }
            // профиль могли сменить снаружи (powerprofilesctl, другой апплет)
            if self.st.started.elapsed().as_secs() % 15 == 0 && self.st.set.on_bar("profile") {
                crate::profile::refresh(None, self.tx.clone());
            }
        }
        // уведомления и всплывашка громкости гаснут сами
        self.update_log_tick();
        if self.notif_tick() {
            self.sync_notifs();
        }
        self.dock_tick();
        if self.st.popup_is("sidebar") && crate::dns::take_dirty() {
            self.dirty(&SKind::Popup);
        }
        self.sidebar_tick();
        self.sync_sidebar_edge();
        self.poll_zenith_wall_pick();
        self.disp_tick();
        if let Some((_, t)) = self.st.osd {
            if t.elapsed() > Duration::from_millis(1500) {
                self.st.osd = None;
                self.close_kind(&SKind::Osd);
            }
        }
    }

    pub(crate) fn uses(&self, src: &str) -> bool {
        let s = &self.st.set;
        s.widgets.iter().any(|w| w.on && w.kind == "graph" && w.source == src) || (src == "gpu" && (self.st.popup_is("sys") || s.on_bar("gpu")))
    }

    // ── простой: замок и гашение экрана ─────────────────────────────────────
    pub(crate) fn setup_idle(&mut self) {
        let cfg = (self.st.set.lock_after, self.st.set.screen_off_after);
        if cfg == self.idle_cfg && !self.idle_notes.is_empty() {
            return;
        }
        self.idle_cfg = cfg;
        for n in self.idle_notes.drain(..) {
            n.destroy();
        }
        let (Some(idle), Some(seat)) = (self.idle.clone(), self.seat.seats().next()) else { return };
        if cfg.0 > 0 {
            self.idle_notes.push(idle.get_idle_notification(cfg.0 * 60_000, &seat, &self.qh, 0));
        }
        if cfg.1 > 0 {
            self.idle_notes.push(idle.get_idle_notification(cfg.1 * 60_000, &seat, &self.qh, 1));
        }
    }
}
