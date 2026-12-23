#![allow(dead_code)]
// Всплывашки бара (ЛКМ по модулю): календарь + история уведомлений, звук (выход, микрофон,
// громкость программ), музыка (обложка, кнопки, перемотка, эквалайзер), сеть (график ↓↑, Wi-Fi),
// bluetooth, система, трей (trayMode = arrow: значки программ списком).
// Клик мимо — закрыть (ловец кликов в app.rs), Esc — тоже.

use crate::app::{App, SKind, State};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use crate::widgets;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

/// виды всплывашек: `popup KIND`, `yami open KIND`, shot
pub const KINDS: &[&str] = &["cal", "sound", "media", "net", "bt", "sys", "profile", "tray", "weather", "privacy", "control", "sidebar", "gpuproc"];

impl State {
    /// открыта всплывашка этого вида
    pub fn popup_is(&self, kind: &str) -> bool {
        self.popup.as_ref().is_some_and(|p| p.kind == kind)
    }
}

/// открытая всплывашка рисует плеер (время, полоса позиции)
pub fn shows_player(st: &State) -> bool {
    st.popup_is("media") || (st.popup_is("sound") && sound_media(st))
}

/// открытая всплывашка рисует эквалайзер (ему нужен захват звука)
pub fn shows_viz(st: &State) -> bool {
    st.popup_is("media") || st.popup_is("sound")
}

/// вид всплывашки музыки (#13); текста у трека нет — обложка
pub fn media_view(st: &State) -> &str {
    let v = st.set.media_view.as_str();
    match v {
        "lyrics" | "both" if lyrics_none(st) => "cover",
        "lyrics" | "both" | "minimal" => v,
        _ => "cover",
    }
}

/// текст хотели показать, искали и не нашли
fn lyrics_none(st: &State) -> bool {
    matches!(st.set.media_view.as_str(), "lyrics" | "both") && st.lyrics.done && st.lyrics.lines.is_empty() && !st.media.title.is_empty()
}

/// высота строк текста песни: в виде «текст» и в виде «обложка и текст»
const LYR_TALL: i32 = 232;
const LYR_SHORT: i32 = 160;

pub fn size(kind: &str, st: &State) -> (i32, i32) {
    match kind {
        "cal" => (660, 372),
        "sound" => crate::xini_sound::size(),
        "media" => crate::xini_sound::size(),
        "net" => {
            let msg = if st.net.msg.is_empty() { 0 } else { 24 };
            if net_saved_view() {
                let rows = st.net.saved.len().clamp(1, 8) as i32;
                (420, 44 + msg + rows * 34 + 46)
            } else {
                let wifi = if st.net.wifi_present { 40 + msg + if st.net.wifi_on { st.net.nets.len().min(8) as i32 * 28 + if st.wifi_target.is_empty() { 0 } else { 44 } } else { 0 } } else { 0 };
                (420, 44 + 24 + st.net.active.len().max(1) as i32 * 22 + 130 + wifi + 50)
            }
        }
        "privacy" => (380, crate::privacy::popup_h(st)),
        "gpuproc" => (410, crate::gpuproc::popup_h(st)),
        "control" => crate::control::size(st),
        "sidebar" => crate::sidebar::size(st),
        "bt" => (410, 44 + 40 + if st.bt.msg.is_empty() { 0 } else { 24 } + if st.bt.powered { st.bt.devices.len().clamp(1, 8) as i32 * 36 } else { 30 } + 50),
        "sys" => (440, 44 + 4 * 74 + 40 + 50),
        "tray" => (300, 66 + tray_items(st).count().clamp(1, 12) as i32 * 32),
        // погода: шапка, сейчас, пять дней, строка о свежести; без города — подсказка
        "weather" => match crate::weather::ready(st) {
            Some(w) => (360, 44 + 36 + 70 + if w.days.is_empty() { 0 } else { 76 } + 4),
            None => (340, 44 + 36 + 40),
        },
        "profile" => (340, 44 + if st.sys.bat.is_some() { 40 } else { 0 } + if st.prof.present { 36 * 3 + if st.prof.degraded.is_empty() { 0 } else { 26 } } else { 60 } + 30),
        _ => (300, 200),
    }
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(p) = &st.popup else { return };
    draw_inner(ui, st, p.kind, w, h);
}

pub fn draw_closing(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(p) = &st.closing_popup else { return };
    draw_inner(ui, st, p.kind, w, h);
    ui.zones.clear();
}

thread_local! {
    static NET_ANIM_H: std::cell::Cell<(f32, f32, std::time::Instant, bool)> =
        std::cell::Cell::new((0.0, 0.0, std::time::Instant::now(), false));
}

pub fn reset_net_anim(h: i32) {
    NET_ANIM_H.with(|c| c.set((h as f32, 0.0, std::time::Instant::now(), true)));
}

fn draw_inner(ui: &mut Ui, st: &State, kind: &'static str, w: i32, h: i32) {
    // Attached full-height right-edge drawer: flush to display right, top, and bottom edges
    if kind == "sidebar" {
        let t = ui.t;
        let editing = crate::sidebar::edit_mode();
        let sx = crate::sidebar::EDIT_PALETTE_W + crate::sidebar::EDIT_PALETTE_GAP;
        let sw = (w - sx).max(200);
        let anim_on = st.set.animations && !st.set.lite;
        let (edit_k, edit_anim) = crate::sidebar::edit_anim_eval(anim_on, st.set.anim_speed);
        if edit_anim {
            ui.anim = true;
        }

        if edit_k > 0.005 {
            let (py, ph) = crate::sidebar::palette_rect_y_h(h);
            let pr = R::new(0, py, crate::sidebar::EDIT_PALETTE_W, ph);
            let removing = crate::sidebar::edit_is_removing();
            let slide_x = ((1.0 - edit_k) * sx as f32).round() as i32;
            let clip_r = R::new(0, 0, sx, h);
            let (ox0, op0) = (ui.cv.ox, ui.cv.opacity);
            let z0 = ui.zones.len();
            ui.cv.push_clip(clip_r);
            ui.cv.ox = ox0 + slide_x;
            ui.cv.opacity = op0 * (edit_k * 1.35).clamp(0.0, 1.0);
            ui.cv.rounded_fill(pr, 6, if removing { t.blood.alpha(0.32).lerp(t.glass_bg(), 0.72) } else { t.glass_bg() });
            let vis_w = (sx - slide_x).clamp(0, pr.w);
            if edit_k >= 0.12 && vis_w >= 16 {
                ui.cv.blur_rect(R::new(pr.x, pr.y, vis_w, pr.h), 6);
            }
            ui.cv.rounded_outline(pr, 6, if removing { 2 } else { 1 }, if removing { t.ember } else { t.red.alpha(0.85) });
            ui.zone(pr, Act::Block, Cur::Default);
            let pbody = R::new(pr.x + 12, pr.y + 10, (pr.w - 24).max(120), (pr.h - 20).max(120));
            crate::sidebar::draw_palette(ui, st, pbody);
            ui.cv.ox = ox0;
            ui.cv.opacity = op0;
            ui.cv.pop_clip();
            if !editing {
                ui.zones.truncate(z0);
            }
        }

        let fr = R::new(sx, 0, sw, h);
        ui.cv.fill(fr, t.glass_bg());
        ui.cv.blur_rect(fr, 0);
        ui.cv.fill(R::new(sx, 0, 1, h), t.border);
        ui.cv.fill(R::new(sx + 1, 0, 2, h), t.red.alpha(0.85));
        if st.set.sidebar_drag_close && !editing {
            ui.zone(fr, Act::SideDrag, Cur::Default);
            let grip = R::new(sx, 0, 14, h);
            let ghov = ui.hover(grip);
            ui.cv.rounded_fill(
                R::new(sx + 5, h / 2 - 26, 3, 52),
                2,
                if ghov { t.red } else { t.border.alpha(0.85) },
            );
            ui.zone(grip, Act::SideDrag, Cur::Grab);
        } else {
            ui.zone(fr, Act::SideBg, Cur::Default);
        }
        let body = R::new(sx + 20, 16, (sw - 38).max(120), (h - 32).max(120));
        crate::sidebar::draw(ui, st, body);
        if editing {
            crate::sidebar::draw_drag_ghost(ui, st);
        }
        return;
    }
    let (fy, anim_h) = if kind == "net" && st.set.animations && !st.set.lite {
        let cur = NET_ANIM_H.with(|c| {
            let (mut ch, mut vel, last, init) = c.get();
            let now = std::time::Instant::now();
            let tgt = h as f32;
            if !init || ch <= 0.0 {
                ch = tgt;
                vel = 0.0;
            } else {
                let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.045);
                let delta = tgt - ch;
                if delta.abs() < 0.6 && vel.abs() < 2.0 {
                    ch = tgt;
                    vel = 0.0;
                } else {
                    let sp = st.set.anim_speed.clamp(0.25, 2.5);
                    let k = 280.0 / (sp * sp);
                    let d = 32.0 / sp;
                    vel += (k * delta - d * vel) * dt;
                    ch = (ch + vel * dt).clamp(120.0, tgt.max(ch));
                    ui.anim = true;
                }
            }
            c.set((ch, vel, now, true));
            ch.round() as i32
        });
        let ah = cur.clamp(120, h);
        let y0 = if st.set.bar_pos == "bottom" { (h - ah).max(0) } else { 0 };
        (y0, ah)
    } else {
        (0, h)
    };
    let fr = R::new(0, fy, w - 6, (anim_h - 6).max(40));
    ui.frame(fr, true);
    // «язычок» к модулю бара
    let t = ui.t;
    if kind == "sidebar" {
        ui.cv.fill(R::new(fr.right() - 2, fy + 2, 2, (fr.h - 4).max(0)), t.red);
    } else {
        ui.cv.fill(R::new(2, fy, fr.w - 4, 2), t.red);
    }
    let clip_r = R::new(16, fy + 12, fr.w - 32, (fr.h - 24).max(0));
    let body = R::new(16, fy + 12, fr.w - 32, (h - 30).max(0));
    if kind == "net" && anim_h < h {
        ui.cv.push_clip(clip_r);
    }
    match kind {
        "cal" => cal(ui, st, body),
        "sound" => crate::xini_sound::draw(ui, st, body),
        "media" => crate::xini_sound::draw(ui, st, body),
        "net" => net(ui, st, body),
        "bt" => bt(ui, st, body),
        "privacy" => crate::privacy::popup(ui, st, body),
        "gpuproc" => crate::gpuproc::popup(ui, st, body),
        "control" => crate::control::draw(ui, st, body),
        "sidebar" => crate::sidebar::draw(ui, st, body),
        "sys" => sys(ui, st, body),
        "profile" => profile(ui, st, body),
        "tray" => tray(ui, st, body),
        "weather" => weather(ui, st, body),
        _ => {}
    }
    if kind == "net" && anim_h < h {
        ui.cv.pop_clip();
    }
}

pub(crate) fn head(ui: &mut Ui, r: R, icon: &str, title: &str, sub: &str) -> i32 {
    let t = ui.t;
    ui.cv.icon(icon, r.x, r.y + 3, 2, t.red);
    let w = ui.text_in(PX, R::new(r.x + 22, r.y, r.w - 22, 20), title, t.text);
    if !sub.is_empty() {
        ui.text_in(PX, R::new(r.x + 30 + w, r.y, r.w - 40 - w, 20), sub, t.text_faint);
    }
    ui.cv.fill(R::new(r.x, r.y + 26, r.w, 1), t.border);
    r.y + 36
}

// ── погода (#6) ─────────────────────────────────────────────────────────────
fn weather(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = head(ui, b, "cloud", "погода", "");
    let Some(w) = crate::weather::ready(st) else {
        // города нет, ответа ещё нет или ошибка
        let msg = crate::weather::status(st, "город — в настройках → службы → сеть");
        ui.wrap(PX, R::new(b.x, y, b.w, 40), &msg, if st.weather.err.is_empty() { t.text_dim } else { t.ember }, 2);
        return;
    };
    // место — как его назвал Open-Meteo, справа в шапке
    ui.cv.text_right(ui.f, PX, R::new(b.x, b.y, b.w, 20), &w.place, t.text_faint);
    ui.cv.icon(crate::weather::icon(w.code, w.day), b.x, y + 4, 6, t.red);
    let face = crate::font::px(48);
    let tw = ui.cv.text(ui.f, face, b.x + 56, y, &crate::weather::deg(w.temp), t.text_hi);
    let tx = b.x + 56 + tw + 16;
    ui.text_in(PX, R::new(tx, y, b.right() - tx, 16), crate::weather::text(w.code), t.text);
    let unit = if st.set.weather_units == "f" { "mph" } else { crate::i18n::tr("км/ч") };
    let lines = [
        crate::tf!("ощущается {}", "feels like {}", "sensação térmica {}", crate::weather::deg(w.feels)),
        crate::tf!("влажность {}%", "humidity {}%", "umidade {}%", w.hum.round() as i32),
        crate::tf!("ветер {} {}", "wind {} {}", "vento {} {}", w.wind.round() as i32, unit),
    ];
    for (i, l) in lines.iter().enumerate() {
        ui.cv.text_in(ui.f, PX, R::new(tx, y + 17 + i as i32 * 17, b.right() - tx, 16), l, if i == 0 { t.text_dim } else { t.text_faint });
    }
    y += 70;
    if !w.days.is_empty() {
        ui.cv.fill(R::new(b.x, y, b.w, 1), t.border);
        y += 8;
        let cw = b.w / w.days.len() as i32;
        for (i, d) in w.days.iter().enumerate() {
            let c = R::new(b.x + i as i32 * cw, y, cw, 60);
            ui.text_center(PX, R::new(c.x, c.y, c.w, 16), crate::weather::day_name(i, d), if i == 0 { t.text } else { t.text_dim });
            ui.cv.icon(crate::weather::icon(d.code, true), c.x + c.w / 2 - 7, c.y + 22, 2, t.red);
            let hl = format!("{} {}", crate::weather::deg(d.hi), crate::weather::deg(d.lo));
            ui.cv.text_center(ui.f, PX, R::new(c.x, c.y + 42, c.w, 16), &hl, t.text_dim);
        }
        y += 68;
    }
    let age = (crate::clock::unix_now().saturating_sub(w.at) / 60) as i32;
    let foot = if !st.weather.err.is_empty() { st.weather.err.clone() } else { crate::tf!("open-meteo.com · {} мин назад", "open-meteo.com · {} min ago", "open-meteo.com · há {} min", age) };
    ui.cv.text_in(ui.f, PX, R::new(b.x, y, b.w, 18), &foot, if st.weather.err.is_empty() { t.text_faint } else { t.ember });
}

// ── календарь ───────────────────────────────────────────────────────────────
fn cal(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let now = crate::clock::local_now();
    let face = font::px(32);
    ui.text(face, b.x, b.y - 2, &format!("{:02}:{:02}", now.hour, now.min), t.text);
    let date = yami_px::i18n::long_date(crate::i18n::tr(crate::clock::RU_DAY_FULL[now.wday as usize]), now.day as u32, (now.mon - 1) as usize, crate::i18n::tr(crate::clock::RU_MON[(now.mon - 1) as usize]));
    ui.text_in(PX, R::new(b.x, b.y + 34, 300, 20), &date, t.text_dim);
    let cr = R::new(b.x, b.y + 66, 290, b.h - 66);
    widgets::calendar(ui, st, cr, st.cal_month, t.red, true);
    // уведомления
    let nx = b.x + 310;
    ui.cv.fill(R::new(nx - 10, b.y, 1, b.h), t.border);
    let nr = R::new(nx, b.y, b.right() - nx, b.h);
    let n = st.notifs.history.len();
    let sub = if n == 0 { String::new() } else { format!("{n}") };
    ui.cv.icon(if st.set.dnd { "bellx" } else { "bell" }, nr.x, nr.y + 3, 2, t.red);
    // кнопки по ширине своих надписей (в других языках они длиннее), заголовок — в остатке;
    // не влез — остаётся одно число: колокольчик и так говорит, что это уведомления
    let (cw, dw) = (ui.w(PX, "очистить") + 16, ui.w(PX, "не беспокоить") + 16);
    let (cx, dx) = (nr.right() - cw, nr.right() - cw - 4 - dw);
    let title = crate::tf!("уведомления {sub}", "notifications {sub}", "notificações {sub}").trim_end().to_string();
    let tw = dx - 6 - (nr.x + 22);
    let title = if ui.w(PX, &title) <= tw { title } else { sub };
    ui.text_in(PX, R::new(nr.x + 22, nr.y, tw.max(0), 20), &title, t.text);
    ui.button(R::new(dx, nr.y - 2, dw, 24), "не беспокоить", "", Tone::Ghost, st.set.dnd, true, Act::Dnd);
    ui.button(R::new(cx, nr.y - 2, cw, 24), "очистить", "", Tone::Ghost, false, n > 0, Act::NotifClear);
    ui.cv.fill(R::new(nr.x, nr.y + 26, nr.w, 1), t.border);
    let mut y = nr.y + 34;
    if n == 0 {
        ui.text_center(PX, R::new(nr.x, y + 60, nr.w, 20), "тихо. ничего нового", t.text_faint);
        ui.cv.icon_in("bell", R::new(nr.x, y + 20, nr.w, 30), 3, t.border);
        return;
    }
    ui.cv.push_clip(R::new(nr.x, y, nr.w, nr.bottom() - y));
    for note in &st.notifs.history {
        if y > nr.bottom() {
            break;
        }
        let ch = if note.body.is_empty() { 52 } else { 70 };
        let r = R::new(nr.x, y, nr.w, ch);
        let hov = ui.hover(r);
        ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if note.critical { t.ember } else { t.border }));
        ui.zone(r, Act::NotifClick(note.id), Cur::Pointer);
        let mut x = r.x + 8;
        if !note.icon.is_empty() {
            let icon = note.icon.clone();
            ui.app_icon(&icon, x, r.y + 6, 16, 1.0);
            x += 22;
        }
        let app = if note.app.is_empty() { "система".to_string() } else { note.app.to_lowercase() };
        let aw = ui.text_in(PX, R::new(x, r.y + 4, r.w / 2, 18), &app, t.red);
        ui.text_in(PX, R::new(x + aw + 8, r.y + 4, 60, 18), &note.time, t.text_faint);
        ui.ghost(R::new(r.right() - 24, r.y + 4, 20, 18), "close", Act::NotifDel(note.id));
        ui.text_in(PX, R::new(r.x + 8, r.y + 26, r.w - 16, 18), &note.summary, t.text);
        if !note.body.is_empty() {
            ui.text_in(PX, R::new(r.x + 8, r.y + 46, r.w - 16, 18), &note.body.replace('\n', " "), t.text_dim);
        }
        y += ch + 6;
    }
    ui.cv.pop_clip();
}

// ── звук ────────────────────────────────────────────────────────────────────
fn sound(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let a = &st.audio;
    let sink = a.sinks.iter().find(|s| s.name == a.sink).map(|s| crate::audio::label(&st.set, s)).unwrap_or_default();
    let mut y = head(ui, b, "speaker", "звук", &sink);
    // выход
    ui.button(R::new(b.x, y + 18, 26, 22), "", if a.muted { "mute" } else { "speaker" }, Tone::Ghost, a.muted, true, Act::VolMute);
    let v = if a.muted { "тишина".to_string() } else { format!("{:.0}%", a.volume * 100.0) };
    ui.slider(R::new(b.x + 34, y, b.w - 34, 40), "громкость", a.volume.min(1.0) as f32, &v, 20, Act::VolSlider);
    y += 50;
    y = devices(ui, st, b, y, "выход", &a.sinks, &a.sink, Act::Sink);
    // разъём того же выхода: колонки сзади или наушники спереди
    if let Some(s) = sink_ports(st) {
        let rows: Vec<(&str, String)> = s.ports.iter().map(|p| (p.name.as_str(), p.desc.clone())).collect();
        y = pick(ui, b, y, "разъём", &rows, &s.port, |p| Act::SinkPort(s.name.clone(), p));
    }
    // микрофон
    ui.button(R::new(b.x, y + 18, 26, 22), "", if a.mic_muted { "mute" } else { "mic" }, Tone::Ghost, a.mic_muted, true, Act::MicMute);
    let mv = if a.mic_muted { "выкл".to_string() } else { format!("{:.0}%", a.mic * 100.0) };
    ui.slider(R::new(b.x + 34, y, b.w - 34, 40), "микрофон", a.mic.min(1.0) as f32, &mv, 20, Act::MicSlider);
    y += 54;
    y = devices(ui, st, b, y, "вход", &a.sources, &a.source, Act::Source);
    // программы
    if !a.streams.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "программы", t.text_dim);
        y += 26;
        for s in a.streams.iter().take(6) {
            let icon = crate::icons::icon_for(&st.apps, &s.icon.to_lowercase());
            ui.app_icon(&icon, b.x + 4, y + 20, 16, if s.muted { 0.4 } else { 1.0 });
            let label = if s.title.is_empty() || s.title == s.app { s.app.clone() } else { format!("{} — {}", s.app, s.title) };
            let v = if s.muted { "тихо".to_string() } else { format!("{:.0}%", s.vol * 100.0) };
            ui.slider(R::new(b.x + 34, y, b.w - 34 - 30, 40), &label, s.vol.min(1.0) as f32, &v, 20, Act::AppVol(s.idx));
            ui.ghost(R::new(b.right() - 24, y + 18, 24, 22), if s.muted { "mute" } else { "speaker" }, Act::AppMute(s.idx));
            y += 46;
        }
    }
    // музыка — здесь, только если ей больше негде быть (бар по умолчанию без `media`)
    if sound_media(st) {
        ui.cv.fill(R::new(b.x, y, b.w, 1), t.border);
        y += 10;
        widgets::media_card(ui, st, R::new(b.x, y, b.w, 150), &st.set.media_viz, t.red, true, true);
    }
    ui.button(R::new(b.x, b.bottom() - 28, b.w, 28), "микшер pavucontrol", "speaker", Tone::Plain, false, true, Act::Pavu);
}

/// выбор устройства (выход или микрофон), когда их больше одного
fn devices(ui: &mut Ui, st: &State, b: R, y: i32, title: &str, list: &[crate::audio::Dev], cur: &str, act: fn(String) -> Act) -> i32 {
    let rows: Vec<(&str, String)> = list.iter().map(|d| (d.name.as_str(), crate::audio::label(&st.set, d))).collect();
    pick(ui, b, y, title, &rows, cur, act)
}

/// выход по умолчанию, когда у него есть из чего выбрать разъём
fn sink_ports(st: &State) -> Option<&crate::audio::Dev> {
    st.audio.sinks.iter().find(|s| s.name == st.audio.sink).filter(|s| s.ports.len() > 1)
}

/// список «одно из» (имя, подпись), когда строк больше одной: не больше пяти
fn pick(ui: &mut Ui, b: R, mut y: i32, title: &str, rows: &[(&str, String)], cur: &str, act: impl Fn(String) -> Act) -> i32 {
    if rows.len() < 2 {
        return y;
    }
    let t = ui.t;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), title, t.text_dim);
    y += 24;
    for (name, label) in rows.iter().take(5) {
        let on = *name == cur;
        let r = R::new(b.x, y, b.w, 24);
        ui.button(r, "", "", Tone::Ghost, on, true, act(name.to_string()));
        ui.cv.fill(R::new(r.x + 8, r.cy() - 3, 6, 6), if on { t.ember } else { t.border });
        ui.text_in(PX, R::new(r.x + 22, r.y, r.w - 26, r.h), label, if on { t.text_hi } else { t.text });
        y += 26;
    }
    y + 6
}

/// плеер во всплывашке звука: что-то играет, а модуля `media` в баре и виджета музыки нет (#10
/// развёл их, но у бара по умолчанию плеер был только здесь)
pub fn sound_media(st: &State) -> bool {
    !st.media.title.is_empty() && !st.set.media_placed()
}

// ── музыка ──────────────────────────────────────────────────────────────────
// модуль `media`: только плеер; громкость — у модуля звука (#10)
fn media(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let m = &st.media;
    let view = media_view(st);
    // шапка: справа — какой вид (щелчок — следующий), между — имя плеера
    let name = crate::widgets::name_of(crate::config::MEDIA_VIEWS, &st.set.media_view);
    let bw = ui.w(PX, name) + 20;
    let mut y = head(ui, b, "music", "музыка", "");
    let tw = ui.w(PX, "музыка");
    let nr = R::new(b.x + 30 + tw, b.y, b.w - bw - 40 - tw, 20);
    let n = st.players.len();
    if n > 1 {
        // плееров несколько: имя — переключатель (ЛКМ — следующий, ПКМ — прошлый), «2/3» — который (#24)
        let k = st.players.iter().position(|p| p.inst == m.inst).map_or(1, |i| i + 1);
        let label = format!("{} {k}/{n}", m.player);
        let lw = (ui.w(PX, &label) + 16).min(nr.w);
        ui.button(R::new(nr.x - 8, b.y - 2, lw, 22), &label, "", Tone::Ghost, false, true, Act::MediaPlayer);
    } else {
        ui.cv.text_in(ui.f, PX, nr, &m.player, t.text_faint);
    }
    ui.button(R::new(b.right() - bw, b.y - 2, bw, 22), name, "", Tone::Ghost, false, true, Act::MediaView);
    // обложка с эквалайзером; без эквалайзера и в остальных видах — строка плеера высотой в обложку
    let viz = if view == "cover" { st.set.media_viz.as_str() } else { "off" };
    let art = matches!(view, "cover" | "both");
    if viz != "off" {
        widgets::media_card(ui, st, R::new(b.x, y, b.w, 150), viz, t.red, true, art);
        y += 156;
    } else {
        widgets::media_card(ui, st, R::new(b.x, y, b.w, 94), "off", t.red, true, art);
        y += 70;
    }
    if m.length > 0.0 {
        // время: где сейчас (или куда тянут) и сколько всего
        let at = st.seek.map(|f| f as f64 * m.length).unwrap_or(m.now_pos());
        ui.cv.text_in(ui.f, PX, R::new(b.x, y, b.w / 2, 20), &yami_px::clock(at), if st.seek.is_some() { t.red } else { t.text_dim });
        ui.cv.text_right(ui.f, PX, R::new(b.x, y, b.w, 20), &yami_px::clock(m.length), t.text_faint);
        y += 24;
    }
    match view {
        "lyrics" => lyrics(ui, st, R::new(b.x, y, b.w, LYR_TALL)),
        "both" => lyrics(ui, st, R::new(b.x, y, b.w, LYR_SHORT)),
        _ if lyrics_none(st) => {
            ui.text_in(PX, R::new(b.x, y, b.w, 20), "текста не нашлось", t.text_faint);
        }
        _ => {}
    }
}

/// текст песни: с метками времени — звучащая строка в акценте и держится на трети высоты,
/// спетые — тусклее; простой текст листается вместе с треком
fn lyrics(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let ly = &st.lyrics;
    ui.cv.fill(R::new(r.x, r.y, r.w, 1), t.border);
    let r = R::new(r.x, r.y + 8, r.w, r.h - 12);
    if !ly.done {
        ui.text_in(PX, R::new(r.x, r.y, r.w, 20), "ищу текст…", t.text_faint);
        return;
    }
    // строки по ширине: (номер строки текста, кусок); текст — как есть, без перевода
    let lh = ui.f.line(PX) + 6;
    let mut rows: Vec<(usize, String)> = vec![];
    for (i, l) in ly.lines.iter().enumerate() {
        // пустая строка (проигрыш) — один пустой ряд: wrap("") сам отдаёт [""]
        for part in ui.f.wrap(PX, &l.text, r.w - 8, 3) {
            rows.push((i, part));
        }
    }
    let vis = (r.h / lh).max(1) as usize;
    let pos = st.media.now_pos();
    let cur = ly.now(pos);
    let first = match cur {
        Some(c) => rows.iter().position(|(i, _)| *i == c).unwrap_or(0).saturating_sub(vis / 3),
        None if ly.synced => 0,
        None => {
            let k = if st.media.length > 0.0 { (pos / st.media.length).clamp(0.0, 1.0) } else { 0.0 };
            (rows.len().saturating_sub(vis) as f64 * k) as usize
        }
    };
    let first = first.min(rows.len().saturating_sub(vis));
    ui.cv.push_clip(r);
    for (k, (i, s)) in rows.iter().skip(first).take(vis).enumerate() {
        let c = match cur {
            Some(c) if *i == c => t.red,
            Some(c) if *i < c => t.text_faint,
            _ => t.text_dim,
        };
        // звучит проигрыш: на месте строки — многоточие
        let s = if s.is_empty() && cur == Some(*i) { "…" } else { s.as_str() };
        ui.cv.text_in(ui.f, PX, R::new(r.x + 4, r.y + k as i32 * lh, r.w - 8, lh), s, c);
    }
    ui.cv.pop_clip();
}

// ── трей ────────────────────────────────────────────────────────────────────
// trayMode = arrow: в баре одна стрелка, программы — здесь. ЛКМ, ПКМ, СКМ и колесо — как у значка
// в баре; меню программы открывается под её строкой
pub fn tray_items(st: &State) -> impl Iterator<Item = &crate::dbus::TrayItem> {
    // сеть показывает модуль `net`: апплет сети в трее её повторял бы (#16)
    let net = st.set.on_bar("net");
    st.tray.iter().filter(move |i| i.status != "Passive" && !(net && i.net_applet()))
}

fn tray(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let n = tray_items(st).count();
    let mut y = head(ui, b, "menu", "трей", &n.to_string());
    if n == 0 {
        ui.text_in(PX, R::new(b.x, y, b.w, 28), "в трее никого", t.text_faint);
        return;
    }
    for it in tray_items(st).take(12) {
        let r = R::new(b.x, y, b.w, 28);
        ui.button(r, "", "", Tone::Ghost, false, true, Act::Tray(it.service.clone()));
        crate::bar::tray_icon(ui, it, r.x + 6, r.cy() - 8, st.set.tray_pixel);
        // имя даёт сама программа: как есть, без перевода
        let name = if it.title.is_empty() { it.icon.as_str() } else { it.title.as_str() };
        let name = if name.is_empty() { it.service.as_str() } else { name };
        let hov = ui.hover(r);
        ui.cv.text_in(ui.f, PX, R::new(r.x + 30, r.y, r.w - 46, r.h), name, if hov { t.text_hi } else { t.text });
        if it.status == "NeedsAttention" {
            ui.cv.fill(R::new(r.right() - 12, r.cy() - 2, 4, 4), t.ember);
        }
        y += 32;
    }
}

// ── сеть ────────────────────────────────────────────────────────────────────
thread_local! {
    static NET_SAVED_VIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NET_SAVED_SCROLL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn net_saved_view() -> bool {
    NET_SAVED_VIEW.with(|c| c.get())
}

pub fn toggle_net_saved_view() {
    NET_SAVED_VIEW.with(|c| c.set(!c.get()));
    NET_SAVED_SCROLL.with(|c| c.set(0));
}

pub fn reset_net_saved_view() {
    NET_SAVED_VIEW.with(|c| c.set(false));
    NET_SAVED_SCROLL.with(|c| c.set(0));
}

pub fn net_saved_wheel(d: i32, total: usize) {
    let max_sc = total.saturating_sub(8);
    NET_SAVED_SCROLL.with(|c| {
        let cur = c.get() as isize + d as isize;
        c.set(cur.clamp(0, max_sc as isize) as usize);
    });
}

fn net_saved_panel(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let total = st.net.saved.len();
    let sub = if st.net.busy {
        "updating…".to_string()
    } else {
        format!("{total} saved")
    };
    let mut y = head(ui, b, "net", "Saved connections", &sub);

    if !st.net.msg.is_empty() {
        let c = if st.net.busy { t.text_dim } else { t.warn };
        ui.text_in(PX, R::new(b.x, y - 4, b.w, 20), &st.net.msg, c);
        y += 24;
    }

    let list_h = (b.bottom() - 34 - y).max(34);
    let list_r = R::new(b.x, y, b.w, list_h);
    ui.zone(list_r, Act::NetScroll, Cur::Default);

    if st.net.saved.is_empty() {
        ui.text_in(
            PX,
            R::new(b.x + 6, y + 6, b.w - 12, 22),
            if st.net.loaded { "No saved connections found" } else { "Loading profiles…" },
            t.text_faint,
        );
    } else {
        let vis = 8usize;
        let max_sc = total.saturating_sub(vis);
        let scroll = NET_SAVED_SCROLL.with(|c| {
            let s = c.get().min(max_sc);
            c.set(s);
            s
        });
        for c in st.net.saved.iter().skip(scroll).take(vis) {
            if y + 30 > b.bottom() - 34 {
                break;
            }
            let r = R::new(b.x, y, b.w, 30);
            let bd = if c.active { t.ember.alpha(0.80) } else { t.border.alpha(0.75) };
            ui.cv.pxbox(r, &BoxStyle::new(if c.active { t.selection.alpha(0.55) } else { t.surface }, bd));

            // Status dot
            ui.cv.rounded_fill(
                R::new(r.x + 8, r.y + 11, 8, 8),
                4,
                if c.active { t.ok } else { t.border },
            );

            // Right-side controls: [Conn/Off] [Auto] [Trash]
            let del_r = R::new(r.right() - 28, r.y + 4, 24, 22);
            let auto_r = R::new(del_r.x - 52, r.y + 4, 48, 22);
            let act_r = R::new(auto_r.x - 58, r.y + 4, 54, 22);

            let name_x = r.x + 22;
            let kind_w = ui.f.width(PX, &c.kind) + 8;
            let name_w = (act_r.x - name_x - kind_w - 8).max(48);
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(name_x, r.y, name_w, r.h),
                &c.name,
                if c.active { t.text_hi } else { t.text },
            );
            ui.cv.text_right(
                ui.f,
                PX,
                R::new(act_r.x - kind_w - 4, r.y, kind_w, r.h),
                &c.kind,
                t.text_faint,
            );

            if c.active {
                ui.button(act_r, "Off", "", Tone::Danger, false, !st.net.busy, Act::NetDown(c.uuid.clone()));
            } else {
                ui.button(act_r, "Conn", "", Tone::Ghost, false, !st.net.busy, Act::NetUp(c.uuid.clone()));
            }
            ui.button(
                auto_r,
                "Auto",
                "",
                if c.autoconnect { Tone::Plain } else { Tone::Ghost },
                c.autoconnect,
                !st.net.busy,
                Act::NetAuto(c.uuid.clone(), !c.autoconnect),
            );
            ui.button(
                del_r,
                "",
                "trash",
                Tone::Danger,
                false,
                !st.net.busy,
                Act::NetForget(c.uuid.clone()),
            );

            y += 34;
        }
        if total > vis {
            let track_h = list_h.max(24);
            let th = (track_h * vis as i32 / total as i32).max(16);
            let ty = list_r.y + (track_h - th) * scroll as i32 / max_sc.max(1) as i32;
            ui.cv.fill(R::new(list_r.right() - 2, ty, 2, th), t.red.alpha(0.75));
        }
    }

    ui.button(
        R::new(b.x, b.bottom() - 28, b.w, 28),
        "Back to Wi-Fi",
        "left",
        Tone::Plain,
        false,
        true,
        Act::NetEditor,
    );
}

fn net(ui: &mut Ui, st: &State, b: R) {
    if net_saved_view() {
        net_saved_panel(ui, st, b);
        return;
    }
    let t = ui.t;
    let s = &st.sys;
    let sub = if s.online { s.ip.clone() } else { "нет сети".to_string() };
    let mut y = head(ui, b, "net", "сеть", &sub);
    if st.net.active.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), if st.net.loaded { "не подключено" } else { "смотрю…" }, t.text_faint);
        y += 22;
    }
    for (name, kind, dev) in &st.net.active {
        ui.cv.fill(R::new(b.x, y + 7, 6, 6), t.ok);
        ui.text_in(PX, R::new(b.x + 14, y, b.w - 120, 20), name, t.text);
        ui.text_right(PX, R::new(b.x, y, b.w, 20), &format!("{kind} · {dev}"), t.text_faint);
        y += 22;
    }
    y += 6;
    // ↓↑ график
    let full = s.h_rx.max().max(s.h_tx.max()).max(64.0 * 1024.0);
    let rx: Vec<f32> = s.h_rx.tail(120).iter().map(|v| v / full).collect();
    let tx: Vec<f32> = s.h_tx.tail(120).iter().map(|v| v / full).collect();
    let w1 = ui.text_in(PX, R::new(b.x, y, 160, 20), &crate::tf!("↓ {}/с", "↓ {}/s", "↓ {}/s", crate::sys::rate(s.rx)), t.red);
    ui.text_in(PX, R::new(b.x + w1 + 16, y, 160, 20), &crate::tf!("↑ {}/с", "↑ {}/s", "↑ {}/s", crate::sys::rate(s.tx)), t.text_dim);
    ui.text_right(PX, R::new(b.x, y, b.w, 20), &crate::tf!("пик {}/с", "peak {}/s", "pico {}/s", crate::sys::rate(full as f64)), t.text_faint);
    y += 24;
    let gr = R::new(b.x, y, b.w, 90);
    ui.cv.pxbox(gr, &BoxStyle::new(t.code_bg, t.border));
    widgets::graph(ui, gr.inset(6), &rx, "line", "scroll", st.sys_phase(), t.red, Some((&tx, t.text_dim)));
    y += 100;
    // Wi-Fi
    if st.net.wifi_present {
        ui.toggle(R::new(b.x, y, 140, 26), "wi-fi", "", st.net.wifi_on, Act::Wifi(!st.net.wifi_on));
        if st.net.wifi_on {
            ui.button(R::new(b.right() - 110, y, 110, 24), "искать", "search", Tone::Ghost, false, !st.net.busy, Act::WifiRescan);
        }
        y += 34;
        if !st.net.msg.is_empty() {
            let c = if st.net.busy { t.text_dim } else { t.warn };
            ui.text_in(PX, R::new(b.x, y - 4, b.w, 20), &st.net.msg, c);
            y += 24;
        }
        if st.net.wifi_on {
            for n in st.net.nets.iter().take(8) {
                let disc_w = if n.active { 30 } else { 0 };
                let r = R::new(b.x, y, b.w - disc_w, 26);
                ui.button(r, "", "", Tone::Ghost, n.active, !st.net.busy, Act::WifiNet(n.ssid.clone()));
                if n.active {
                    let dr = R::new(b.right() - 26, y, 26, 26);
                    ui.button(dr, "", "close", Tone::Danger, false, !st.net.busy, Act::WifiDisconnect(n.ssid.clone()));
                }
                // сила сигнала — 4 столбика
                for k in 0..4 {
                    let on = n.signal as i32 > k * 25;
                    ui.cv.fill(R::new(r.x + 6 + k * 4, r.y + 18 - k * 3, 3, 3 + k * 3), if on { if n.active { t.ember } else { t.red } } else { t.border });
                }
                let band_lbl = n.band_label();
                let has_badge = !band_lbl.is_empty();
                let ssid_right_pad = if has_badge { 114 } else { 90 };
                ui.text_in(PX, R::new(r.x + 30, r.y, (r.w - ssid_right_pad).max(40), r.h), &n.ssid, if n.active { t.text_hi } else { t.text });
                if has_badge {
                    let bw = 34_i32;
                    let br = R::new(r.right() - 44 - bw, r.y + 4, bw, 18);
                    let is_5g = n.is_5g_display();
                    let can_switch = !st.net.busy && (n.active || (n.known && n.dual_band()));
                    let bhov = can_switch && ui.hover(br);
                    let locked = !n.band_pref.is_empty();
                    let bcol = if is_5g { t.ember } else { t.text_dim };
                    let bfill = if bhov {
                        t.surface_hi
                    } else if is_5g {
                        t.ember.alpha(if n.active { 0.18 } else { 0.11 })
                    } else {
                        t.surface.alpha(0.75)
                    };
                    let bbd = if bhov {
                        t.ember
                    } else if is_5g {
                        t.ember.alpha(if locked || n.active { 0.72 } else { 0.42 })
                    } else {
                        t.border.alpha(if locked { 0.90 } else { 0.65 })
                    };
                    ui.cv.rounded_fill(br, 5, bfill);
                    ui.cv.rounded_outline(br, 5, 1, bbd);
                    ui.cv.text_center(ui.f, PX, br, band_lbl, if bhov { t.text_hi } else { bcol });
                    if can_switch {
                        ui.zone(br, Act::WifiBand(n.ssid.clone()), Cur::Pointer);
                    }
                }
                if n.secure {
                    ui.cv.icon("lock", r.right() - 40, r.cy() - 7, 2, if n.known { t.text_dim } else { t.text_faint });
                }
                ui.text_right(PX, R::new(r.x, r.y, r.w - 4, r.h), &format!("{}", n.signal), t.text_faint);
                y += 28;
                if st.wifi_target == n.ssid {
                    let focused = st.field_focus == Some("wifi");
                    ui.field(R::new(b.x + 30, y, b.w - 130, 30), &st.wifi_pass, "пароль", focused, true, Act::SField("wifi"));
                    ui.button(R::new(b.right() - 92, y + 2, 92, 26), "войти", "check", Tone::Primary, false, true, Act::WifiNet(n.ssid.clone()));
                    y += 44;
                }
            }
        }
    }
    ui.button(R::new(b.x, b.bottom() - 28, b.w, 28), "все подключения", "gear", Tone::Plain, false, true, Act::NetEditor);
}

// ── bluetooth ───────────────────────────────────────────────────────────────
fn bt(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.bt;
    let conn = s.devices.iter().filter(|d| d.connected).count();
    let head_bat = s.devices.iter().filter(|d| d.connected).filter_map(|d| d.battery).min();
    let sub = if !s.present {
        "нет адаптера".to_string()
    } else if conn > 0 {
        let c_txt = crate::tf!("подключено {conn}", "{conn} connected", "{conn} conectados");
        match head_bat {
            Some(p) => format!("{p}% · {c_txt}"),
            None => c_txt,
        }
    } else {
        String::new()
    };
    let mut y = head(ui, b, "bt", "bluetooth", &sub);
    if !s.present {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "адаптер не найден (bluez не запущен?)", t.text_faint);
        return;
    }
    ui.toggle(R::new(b.x, y, 160, 26), "включён", "", s.powered, Act::BtPower(!s.powered));
    if s.powered {
        ui.button(R::new(b.right() - 110, y, 110, 24), if s.discovering { "ищу…" } else { "искать" }, "search", Tone::Ghost, s.discovering, !s.discovering, Act::BtScan);
    }
    y += 36;
    if !s.msg.is_empty() {
        ui.text_in(PX, R::new(b.x, y - 4, b.w, 20), &s.msg, t.warn);
        y += 24;
    }
    if !s.powered {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "выключен", t.text_faint);
    } else if s.devices.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "устройств нет — нажми «искать»", t.text_faint);
    }
    if s.powered {
        for d in s.devices.iter().take(8) {
            let r = R::new(b.x, y, b.w, 32);
            ui.button(r, "", "", Tone::Ghost, d.connected, true, Act::BtDev(d.path.clone()));
            ui.cv.icon(d.icon7(), r.x + 8, r.cy() - 7, 2, if d.connected { t.ember } else { t.text_dim });

            let busy = s.busy == d.path;
            let st_raw = if busy {
                "подождите…"
            } else if d.connected {
                "подключено"
            } else if d.paired {
                "сопряжено"
            } else {
                "новое"
            };
            let st_tr = crate::i18n::tr(st_raw);
            let st_w = ui.f.width(PX, st_tr);
            let st_col = if busy {
                t.ember
            } else if d.connected {
                t.ok
            } else {
                t.text_faint
            };
            let mut rx = r.right() - 8;
            ui.cv.text_right(ui.f, PX, R::new(rx - st_w - 4, r.y, st_w + 4, r.h), st_tr, st_col);
            rx -= st_w + 10;

            // Visual battery teller pill (live % with battery meter, or muted N/A when connected without telemetry)
            if let Some(p) = d.battery {
                let col = if p <= 15 {
                    t.red
                } else if p <= 30 {
                    t.warn
                } else {
                    t.ok
                };
                let pct_s = format!("{p}%");
                let pct_w = ui.f.width(PX, &pct_s);
                let pw = 6 + 23 + 5 + pct_w + 6;
                let pr = R::new(rx - pw, r.cy() - 11, pw, 22);
                ui.cv.rounded_fill(pr, 4, col.alpha(0.14));
                ui.cv.rounded_outline(pr, 4, 1, col.alpha(0.42));
                ui.cv.battery(pr.x + 6, pr.cy() - 7, 2, p as f32 / 100.0, t.text_dim, col, t.surface_hi.lerp(t.border, 0.45));
                ui.cv.text_in(ui.f, PX, R::new(pr.x + 34, pr.y, pct_w + 2, pr.h), &pct_s, col);
                rx = pr.x - 8;
            } else if d.connected && crate::net::bt_is_probing(&d.path) {
                let pr_s = "…";
                let pr_w = ui.f.width(PX, pr_s);
                let pw = 6 + 23 + 5 + pr_w + 6;
                let pr = R::new(rx - pw, r.cy() - 11, pw, 22);
                ui.cv.rounded_fill(pr, 4, t.surface.alpha(0.85));
                ui.cv.rounded_outline(pr, 4, 1, t.border.alpha(0.65));
                ui.cv.battery(pr.x + 6, pr.cy() - 7, 2, 0.0, t.text_faint, t.text_faint, t.code_bg);
                ui.cv.text_in(ui.f, PX, R::new(pr.x + 34, pr.y, pr_w + 2, pr.h), pr_s, t.text_faint);
                rx = pr.x - 8;
            }

            let name_w = (rx - (r.x + 30)).max(60);
            ui.cv.text_in(ui.f, PX, R::new(r.x + 30, r.y, name_w, r.h), &d.name, if d.connected { t.text_hi } else { t.text });
            y += 36;
        }
    }
    ui.button(R::new(b.x, b.bottom() - 28, b.w, 28), "все устройства", "gear", Tone::Plain, false, true, Act::BtSettings);
}

// ── профиль питания ─────────────────────────────────────────────────────────
fn profile(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let p = &st.prof;
    // активный профиль — подсвечен в списке ниже: в шапке он только повторялся бы (и не влезал)
    let mut y = head(ui, b, p.icon(), "профиль питания", "");
    if let Some(bat) = st.sys.bat {
        // заряд, состояние и сколько осталось — то, что ноутбуку важнее профиля
        let col = if bat.charging || bat.plugged { t.ok } else if bat.pct <= 15 { t.ember } else { t.red };
        ui.cv.battery(b.x, y + 3, 2, bat.pct as f32 / 100.0, t.text_dim, col, t.surface_hi.lerp(t.border, 0.45));
        let state = if bat.charging { "заряжается" } else if bat.plugged { "от сети" } else { "от батареи" };
        let w = ui.text_in(PX, R::new(b.x + 30, y, 60, 20), &format!("{}%", bat.pct), t.text);
        ui.text_in(PX, R::new(b.x + 30 + w + 10, y, b.w - 140, 20), state, t.text_dim);
        if let Some(m) = bat.mins {
            let left = if m >= 60 { crate::tf!("{} ч {} мин", "{} h {} min", "{} h {} min", m / 60, m % 60) } else { crate::tf!("{} мин", "{} min", "{} min", m) };
            ui.text_right(PX, R::new(b.x, y, b.w, 20), &left, t.text_faint);
        }
        y += 40;
    }
    if !p.present {
        ui.wrap(PX, R::new(b.x, y, b.w, 60), "power-profiles-daemon не запущен: установи его и включи (systemctl enable --now power-profiles-daemon)", t.text_faint, 3);
        return;
    }
    for (k, icon, text) in crate::profile::KINDS {
        let have = p.list.iter().any(|l| l == k);
        let r = R::new(b.x, y, b.w, 30);
        let on = p.active == *k;
        ui.button(r, text, icon, Tone::Ghost, on, have, Act::Prof(k.to_string()));
        if on {
            ui.cv.icon("check", r.right() - 22, r.cy() - 7, 2, t.ember);
        }
        y += 36;
    }
    if !p.degraded.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), &crate::tf!("урезано: {}", "limited: {}", "limitado: {}", p.degraded), t.ember);
    }
}

// ── система ─────────────────────────────────────────────────────────────────
fn sys(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.sys;
    let up = std::fs::read_to_string("/proc/uptime").ok().and_then(|x| x.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).unwrap_or(0.0) as u64;
    let mut y = head(ui, b, "cpu", "система", &crate::tf!("работает {} ч {} мин", "up {} h {} min", "em execução há {} h {} min", up / 3600, up / 60 % 60));
    let rows: [(&str, &str, String, &str); 4] = [
        ("cpu", "процессор", format!("{:.0}%", s.cpu * 100.0), "cpu"),
        ("ram", "память", crate::tf!("{:.1} / {:.0} ГБ", "{:.1} / {:.0} GB", "{:.1} / {:.0} GB", s.mem_used, s.mem_total), "ram"),
        ("temp", "температура", format!("{:.0}°C", s.temp), "temp"),
        ("temp", "видеокарта", if s.gpu_sleep { "сон".into() } else if s.gpu_temp > 0.0 { format!("{:.0}°C  {:.0}%", s.gpu_temp, s.gpu_load * 100.0) } else { "—".into() }, "gpu"),
    ];
    for (icon, label, val, src) in rows {
        ui.cv.icon(icon, b.x, y + 3, 2, t.red);
        ui.text_in(PX, R::new(b.x + 22, y, 200, 20), label, t.text_dim);
        ui.text_right(PX, R::new(b.x, y, b.w, 20), &val, t.text);
        let (ser, full) = s.series(src);
        let data: Vec<f32> = ser.tail(140).iter().map(|v| v / full).collect();
        let gr = R::new(b.x, y + 24, b.w, 42);
        widgets::graph(ui, gr, &data, "bars", "scroll", st.sys_phase(), if src == "temp" && s.temp > 80.0 { t.ember } else { t.red }, None);
        y += 74;
    }
    ui.text_in(PX, R::new(b.x, y, 140, 20), "диск /", t.text_dim);
    ui.cv.gauge(R::new(b.x + 90, y + 4, b.w - 150, 12), 24, s.disk, t.red, t.surface.lerp(t.border, 0.3), 2);
    ui.text_right(PX, R::new(b.x, y, b.w, 20), &format!("{:.0}%", s.disk * 100.0), t.text);
    ui.button(R::new(b.x, b.bottom() - 28, b.w, 28), "процессы", "cpu", Tone::Plain, false, true, Act::SysMon);
}

impl App {
    pub fn popup_key(&mut self, e: &KeyEvent) {
        if (self.st.popup_is("media") || self.st.popup_is("sound")) && crate::xini_sound::search_mode() {
            let mods = self.mods;
            if crate::xini_sound::on_key(e, &mods) {
                self.dirty(&SKind::Popup);
                return;
            }
        }
        if self.st.field_focus == Some("wifi") {
            match e.keysym {
                Keysym::Escape => {
                    self.st.field_focus = None;
                    self.st.wifi_target.clear();
                    self.resize_popup();
                }
                Keysym::Return | Keysym::KP_Enter => {
                    let ssid = self.st.wifi_target.clone();
                    self.wifi_connect(&ssid);
                }
                _ => {
                    let mods = self.mods;
                    App::edit_field(&mut self.st.wifi_pass, e, &mods);
                }
            }
            self.dirty(&SKind::Popup);
            return;
        }
        if e.keysym == Keysym::Escape {
            self.close_popup();
        }
    }

    /// щелчок по сети. Подключённая — отключить; новая с паролем — сначала поле; иначе пробуем,
    /// а если NetworkManager попросит пароль (не сохранён, лежал в KWallet живой сессии, сменили),
    /// поток вернёт `ask` и поле откроется само (app.rs, Msg::Net)
    pub fn wifi_disconnect(&mut self, ssid: &str) {
        if self.st.net.busy {
            return;
        }
        let Some(n) = self.st.net.nets.iter().find(|n| n.ssid == ssid && n.active).cloned() else {
            return;
        };
        let by = if n.uuid.is_empty() { ["id".to_string(), n.ssid.clone()] } else { ["uuid".to_string(), n.uuid.clone()] };
        crate::net::wifi_cmd(vec!["connection".into(), "down".into(), by[0].clone(), by[1].clone()], self.tx.clone(), self.st.net.clone());
    }

    pub fn wifi_toggle_band(&mut self, ssid: &str) {
        if self.st.net.busy {
            return;
        }
        let Some(n) = self.st.net.nets.iter().find(|n| n.ssid == ssid).cloned() else {
            return;
        };
        if !n.active && !n.known {
            return;
        }
        let next_band = if n.is_5g_display() { "bg" } else { "a" };
        crate::net::wifi_switch_band(n.uuid, n.ssid, next_band.into(), n.active, self.tx.clone(), self.st.net.clone());
    }

    pub fn wifi_connect(&mut self, ssid: &str) {
        if self.st.net.busy {
            return;
        }
        let Some(n) = self.st.net.nets.iter().find(|n| n.ssid == ssid).cloned() else { return };
        if n.active {
            // Already connected: ignore stray clicks so Wi-Fi is not accidentally disconnected
            return;
        }
        let typed = self.st.wifi_target == ssid && !self.st.wifi_pass.text.is_empty();
        if !n.known && n.secure && !typed && !n.sec.contains("802.1X") {
            self.st.wifi_target = ssid.to_string();
            self.st.wifi_pass.clear();
            self.st.field_focus = Some("wifi");
            self.resize_popup();
            self.dirty(&SKind::Popup);
            return;
        }
        let pass = typed.then(|| std::mem::take(&mut self.st.wifi_pass.text));
        self.st.wifi_target.clear();
        self.st.wifi_pass.clear();
        self.st.field_focus = None;
        crate::net::wifi_connect(n, pass, self.tx.clone(), self.st.net.clone());
        self.resize_popup();
    }
}
