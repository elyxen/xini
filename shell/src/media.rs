// Музыка: `playerctl -a -F metadata` сообщает о смене трека и паузе каждого плеера, список
// живых плееров — сигналы шины (NameOwnerChanged имён org.mpris.MediaPlayer2.*), без опроса.
// Показан и управляется один (`App::media_pick_sync`): выбранный в шапке всплывашки, пока жив, иначе
// заигравший последним (#24: вкладка YouTube на паузе не заслоняет Spotify). Обложка скачивается
// один раз и пикселизуется под стиль. Кнопки — playerctl -p <плеер> play-pause / next / previous.

use crate::app::{App, Msg, SKind};
use calloop::channel::Sender;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct MediaState {
    /// имя на шине без «org.mpris.MediaPlayer2.» (firefox.instance_1_61): для `playerctl -p`
    pub inst: String,
    pub player: String,
    pub status: String,
    pub artist: String,
    pub title: String,
    pub art: String,
    pub length: f64,
    pub pos: f64,
    pub at: Instant,
    /// с каких пор играет: из играющих показан заигравший последним
    pub played: Option<Instant>,
}

impl Default for MediaState {
    fn default() -> Self {
        MediaState { inst: String::new(), player: String::new(), status: String::new(), artist: String::new(), title: String::new(), art: String::new(), length: 0.0, pos: 0.0, at: Instant::now(), played: None }
    }
}

impl MediaState {
    pub fn playing(&self) -> bool {
        self.status == "Playing"
    }
    /// позиция сейчас, с; пока играет — идёт сама
    pub fn now_pos(&self) -> f64 {
        let p = if self.playing() { self.pos + self.at.elapsed().as_secs_f64() } else { self.pos };
        if self.length > 0.0 {
            p.min(self.length)
        } else {
            p
        }
    }
}

pub fn viz_wanted(on: bool) {
    crate::audio::viz_wanted(on);
}

/// команда плееру inst (play-pause, next, position 12.5…) в своей нити; пустой — тому, кого выберет playerctl
fn playerctl(inst: &str, args: Vec<String>) {
    let mut c = Command::new("playerctl");
    if !inst.is_empty() {
        c.args(["-p", inst]);
    }
    c.args(args).stdout(Stdio::null()).stderr(Stdio::null());
    std::thread::spawn(move || {
        let _ = c.status();
    });
}

pub fn ctl(inst: &str, cmd: &str) {
    playerctl(inst, vec![cmd.into()]);
}

/// перемотать на позицию, с (плеер без CanSeek просто не послушается)
pub fn seek(inst: &str, secs: f64) {
    playerctl(inst, vec!["position".into(), format!("{:.2}", secs.max(0.0))]);
}

pub fn shuffle_toggle(inst: &str) {
    playerctl(inst, vec!["shuffle".into(), "Toggle".into()]);
}

pub fn set_loop(inst: &str, mode: &str) {
    playerctl(inst, vec!["loop".into(), mode.into()]);
}

pub fn quit(inst: &str) {
    if inst.is_empty() {
        return;
    }
    let inst_s = inst.to_string();
    let dest = format!("{MPRIS}{inst}");
    std::thread::spawn(move || {
        let mut alive_after_quit = true;
        if let Ok(c) = zbus::blocking::Connection::session() {
            let _ = c.call_method(
                Some(dest.as_str()),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2"),
                "Quit",
                &(),
            );
            std::thread::sleep(std::time::Duration::from_millis(120));
            alive_after_quit = zbus::blocking::fdo::DBusProxy::new(&c)
                .ok()
                .and_then(|p| p.list_names().ok())
                .map(|names| names.iter().any(|n| n.as_str() == dest))
                .unwrap_or(true);
        }

        if !alive_after_quit {
            return;
        }

        // Fallback when CanQuit is false (e.g. Sonora, Firefox/Zen)
        let _ = Command::new("playerctl")
            .args(["-p", &inst_s, "stop"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let pid = Command::new("busctl")
            .args([
                "--user",
                "call",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                "s",
                &dest,
            ])
            .output()
            .ok()
            .and_then(|o| {
                let s = String::from_utf8_lossy(&o.stdout);
                s.split_whitespace().last().and_then(|tok| tok.parse::<u32>().ok())
            });

        if let Some(p) = pid {
            if p > 1 {
                let _ = Command::new("kill")
                    .args(["-TERM", &p.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    });
}

const MPRIS: &str = "org.mpris.MediaPlayer2.";
const MEDIA_FMT: &str = "{{playerInstance}}\t{{playerName}}\t{{status}}\t{{artist}}\t{{title}}\t{{mpris:artUrl}}\t{{mpris:length}}\t{{position}}";

fn is_browser_player(player: &str) -> bool {
    let lo = player.to_ascii_lowercase();
    matches!(
        lo.as_str(),
        "firefox" | "chromium" | "chrome" | "brave" | "zen" | "helium" | "vivaldi" | "edge" | "opera"
    ) || lo.starts_with("firefox.")
        || lo.starts_with("chromium.")
}

fn parse_media_line(l: &str) -> Option<MediaState> {
    let f: Vec<&str> = l.split("\t").collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("").to_string();
    let inst = g(0);
    let player = g(1);
    if inst.is_empty() || inst == "playerctld" || player == "playerctld" {
        return None;
    }
    Some(MediaState {
        inst,
        player,
        status: g(2),
        artist: g(3),
        title: g(4),
        art: g(5),
        length: g(6).parse::<f64>().unwrap_or(0.0) / 1e6,
        pos: g(7).parse::<f64>().unwrap_or(0.0) / 1e6,
        at: Instant::now(),
        played: None,
    })
}

fn seed_one_player(inst: &str, tx: &Sender<Msg>) {
    if inst.is_empty() || inst == "playerctld" {
        return;
    }
    if let Ok(out) = Command::new("playerctl")
        .args(["-p", inst, "metadata", "--format", MEDIA_FMT])
        .stderr(Stdio::null())
        .output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(m) = parse_media_line(line) {
                let _ = tx.send(Msg::Media(m));
            }
        }
    }
}

fn seed_all_players(tx: &Sender<Msg>) {
    let Ok(out) = Command::new("playerctl")
        .args(["-l"])
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };
    for inst in String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "playerctld")
    {
        seed_one_player(inst, tx);
    }
}

fn watch_players(tx: Sender<Msg>) {
    use zbus::blocking::{fdo::DBusProxy, Connection, MessageIterator};
    let Ok(c) = Connection::session() else { return };
    let list = |c: &Connection| -> Vec<String> {
        DBusProxy::new(c)
            .ok()
            .and_then(|p| p.list_names().ok())
            .unwrap_or_default()
            .iter()
            .filter_map(|n| n.as_str().strip_prefix(MPRIS).map(String::from))
            .filter(|n| n != "playerctld")
            .collect()
    };
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg0ns(MPRIS.trim_end_matches(".")));
    let Ok(rule) = rule.map(|b| b.build()) else { return };
    let Ok(it) = MessageIterator::for_match_rule(rule, &c, Some(16)) else { return };
    let mut prev = list(&c);
    let _ = tx.send(Msg::Players(prev.clone()));
    for m in it {
        if m.is_err() {
            continue;
        }
        let cur = list(&c);
        let added: Vec<String> = cur.iter().filter(|n| !prev.contains(n)).cloned().collect();
        prev = cur.clone();
        if tx.send(Msg::Players(cur)).is_err() {
            return;
        }
        if !added.is_empty() {
            let tx2 = tx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(250));
                for inst in added {
                    seed_one_player(&inst, &tx2);
                }
            });
        }
    }
}

pub fn spawn(tx: Sender<Msg>) {
    let t = tx.clone();
    std::thread::Builder::new().name("mpris".into()).spawn(move || watch_players(t)).ok();
    std::thread::Builder::new()
        .name("media".into())
        .spawn(move || loop {
            seed_all_players(&tx);
            let Ok(mut c) = crate::proc::owned(
                Command::new("playerctl")
                    .args(["-a", "-F", "--ignore-player=playerctld", "metadata", "--format", MEDIA_FMT])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null()),
            )
            .spawn() else {
                std::thread::sleep(std::time::Duration::from_secs(30));
                continue;
            };
            let Some(out) = c.stdout.take() else {
                let _ = c.kill();
                let _ = c.wait();
                continue;
            };
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if let Some(m) = parse_media_line(&l) {
                    let _ = tx.send(Msg::Media(m));
                } else if l.trim().is_empty() {
                    let _ = tx.send(Msg::Media(MediaState::default()));
                }
            }
            let _ = c.wait();
            let _ = tx.send(Msg::Media(MediaState::default()));
            std::thread::sleep(std::time::Duration::from_secs(3));
        })
        .ok();
}

/// обложка: файл или ссылка → 64×64 клетками по 2 px
/// net: обложки по сети разрешены (агенты → «обложки из сети»)
pub fn fetch_art(url: String, net: bool, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let data = if let Some(p) = url.strip_prefix("file://") {
            // путь даёт плеер: только обычный файл и не больше потолка (не /dev/zero)
            crate::icons::uri_path(&url).or_else(|| Some(p.into())).and_then(|p| yami_px::paths::read_capped(&p, crate::icons::MAX_FILE))
        } else if net && (url.starts_with("https://") || url.starts_with("http://")) {
            // только http(s) и при переадресации, размер с потолком, без чужих конфигов curl (-q)
            let max = crate::icons::MAX_FILE.to_string();
            Command::new("curl")
                .args(["-q", "-sfL", "--max-time", "8", "--max-redirs", "3", "--proto", "=http,https", "--proto-redir", "=https", "--max-filesize", &max, "--", &url])
                .output()
                .ok()
                .map(|o| o.stdout)
                .filter(|d| !d.is_empty() && d.len() as u64 <= crate::icons::MAX_FILE)
        } else {
            None
        };
        let img = data.and_then(|d| crate::icons::decode(&d, crate::icons::MAX_DECODE)).map(|i| {
            let rgba = i.to_rgba8();
            let side = rgba.width().min(rgba.height()).max(1);
            let cropped = image::imageops::crop_imm(
                &rgba,
                (rgba.width() - side) / 2,
                (rgba.height() - side) / 2,
                side,
                side,
            )
            .to_image();
            let art = image::imageops::resize(&cropped, 264, 264, image::imageops::FilterType::Triangle);
            crate::icons::from_rgba(&art)
        });
        let _ = tx.send(Msg::Art(url, img));
    });
}

/// новая строка плеера: «заиграл» — переход в Playing (не каждая смена трека); пауза метку не
/// стирает, иначе бар перепрыгнул бы на другой играющий и следующая play/pause ушла бы ему. true — заиграл
fn mark_played(old: Option<&MediaState>, m: &mut MediaState, now: Instant) -> bool {
    let started = m.playing() && !old.is_some_and(|o| o.playing());
    m.played = if started { Some(now) } else { old.and_then(|o| o.played) };
    started
}

/// кого показывать: выбранного руками, пока он жив; иначе того, кто заиграл последним; иначе
/// обновлённого последним
fn pick<'a>(ps: &'a [MediaState], picked: &str) -> Option<&'a MediaState> {
    ps.iter()
        .find(|p| !picked.is_empty() && p.inst == picked)
        .or_else(|| ps.iter().filter(|p| p.played.is_some()).max_by_key(|p| p.played))
        .or_else(|| ps.iter().filter(|p| !is_browser_player(&p.player)).max_by_key(|p| p.at))
        .or_else(|| ps.iter().max_by_key(|p| p.at))
}

impl App {
    /// строка плеера из playerctl: пустой inst — плееров не осталось
    pub fn media_got(&mut self, mut m: MediaState) {
        let ps = &mut self.st.players;
        if m.inst.is_empty() {
            ps.clear();
        } else {
            let old = ps.iter().position(|p| p.inst == m.inst);
            // заиграл другой плеер — ручной выбор отпускаем: показан тот, кого только что включили
            if mark_played(old.map(|i| &ps[i]), &mut m, Instant::now()) && m.inst != self.st.media_pick {
                self.st.media_pick.clear();
            }
            match old {
                Some(i) => ps[i] = m,
                None => ps.push(m),
            }
        }
        self.media_pick_sync();
    }

    /// список живых плееров с шины: ушедшие забываются (playerctl об уходе не всегда скажет)
    pub fn media_players(&mut self, live: Vec<String>) {
        self.st.players.retain(|p| live.contains(&p.inst));
        self.media_pick_sync();
    }

    /// следующий (d = 1) или прошлый (-1) плеер — выбран, пока жив (шапка всплывашки, `msg media player`)
    pub fn media_step(&mut self, d: i32) {
        let ps = &self.st.players;
        if ps.len() < 2 {
            return;
        }
        let n = ps.len() as i32;
        let i = ps.iter().position(|p| p.inst == self.st.media.inst).unwrap_or(0) as i32;
        self.st.media_pick = ps[(i + d).rem_euclid(n) as usize].inst.clone();
        self.media_pick_sync();
    }

    /// команда показанному плееру: кнопки, бар, медиаклавиши (`msg media …`)
    pub fn media_ctl(&self, cmd: &str) {
        ctl(&self.st.media.inst, cmd);
    }

    /// показать того, кого выбирает `pick` (ушедший выбранный забывается)
    pub fn media_pick_sync(&mut self) {
        let ps = &self.st.players;
        if !ps.iter().any(|p| p.inst == self.st.media_pick) {
            self.st.media_pick.clear();
        }
        let cur = pick(ps, &self.st.media_pick).cloned().unwrap_or_default();
        if !cur.art.is_empty() && !self.st.art.contains_key(&cur.art) {
            // обложки прошлых треков не копим: за долгий вечер с плеером их были бы тысячи
            if self.st.art.len() >= 8 {
                let keep = self.st.media.art.clone();
                self.st.art.retain(|k, _| *k == keep);
            }
            self.st.art.insert(cur.art.clone(), None);
            fetch_art(cur.art.clone(), self.st.set.media_art_net, self.tx.clone());
        }
        self.st.media = cur;
        self.lyrics_want();
        self.viz_sync();
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup | SKind::Widget(_)));
    }

    /// эквалайзер где-то виден: захвату звука (parec) есть для кого работать
    pub fn media_visible(&self) -> bool {
        self.st.set.viz_placed() || crate::popups::shows_viz(&self.st)
    }

    /// захват звука для эквалайзера — пока тот где-то виден и музыка играет
    pub fn viz_sync(&self) {
        viz_wanted(self.media_visible() && self.st.media.playing());
    }

    /// вид всплывашки музыки — следующий по кругу (кнопка в её шапке)
    pub fn media_view_next(&mut self) {
        let s = &mut self.st.set;
        s.media_view = crate::settings::cycle(crate::config::MEDIA_VIEWS, &s.media_view).into();
        self.media_sync();
    }

    /// вид или эквалайзер поменялись: текст — если теперь нужен, захват звука — если эквалайзер виден
    pub fn media_sync(&mut self) {
        self.lyrics_want();
        self.viz_sync();
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar));
    }

    /// текст песни нужен (всплывашка музыки открыта в виде с текстом) и ещё не искался для этого трека
    pub fn lyrics_want(&mut self) {
        let widget_on = self.st.set.widgets.iter().any(|w| w.on && w.kind == "lyrics");
        let popup_on = (self.st.popup_is("media") || self.st.popup_is("sound"))
            && (crate::xini_sound::lyrics_mode() || matches!(self.st.set.media_view.as_str(), "lyrics" | "both"));
        let launcher_on = self.st.modal == Some(crate::app::Modal::Launcher) && self.st.launcher.is_yt_list();
        if (!widget_on && !popup_on && !launcher_on) || self.st.media.title.is_empty() {
            return;
        }
        let k = crate::lyrics::key(&self.st.media);
        if self.st.lyrics.key == k {
            return;
        }
        self.st.lyrics = crate::lyrics::Lyrics { key: k, ..Default::default() };
        crate::lyrics::fetch(&self.st.media, self.st.set.lyrics_net, self.tx.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn pl(inst: &str, status: &str) -> MediaState {
        MediaState { inst: inst.into(), status: status.into(), ..Default::default() }
    }
    // строка playerctl: как media_got, без App
    fn got(ps: &mut Vec<MediaState>, picked: &mut String, mut m: MediaState, now: Instant) {
        let old = ps.iter().position(|p| p.inst == m.inst);
        if mark_played(old.map(|i| &ps[i]), &mut m, now) && m.inst != *picked {
            picked.clear();
        }
        match old {
            Some(i) => ps[i] = m,
            None => ps.push(m),
        }
    }
    fn shown(ps: &[MediaState], picked: &str) -> String {
        pick(ps, picked).map(|p| p.inst.clone()).unwrap_or_default()
    }

    #[test]
    fn follows_the_last_to_start_and_keeps_it_paused() {
        let t = Instant::now();
        let (mut ps, mut picked) = (vec![], String::new());
        got(&mut ps, &mut picked, pl("spotify", "Playing"), t);
        got(&mut ps, &mut picked, pl("firefox", "Paused"), t + Duration::from_secs(1));
        assert_eq!(shown(&ps, &picked), "spotify", "a paused tab does not take over");
        got(&mut ps, &mut picked, pl("firefox", "Playing"), t + Duration::from_secs(2));
        assert_eq!(shown(&ps, &picked), "firefox", "the one started last");
        got(&mut ps, &mut picked, pl("firefox", "Paused"), t + Duration::from_secs(3));
        assert_eq!(shown(&ps, &picked), "firefox", "paused, it stays: play-pause resumes it");
        got(&mut ps, &mut picked, pl("spotify", "Playing"), t + Duration::from_secs(4));
        assert_eq!(shown(&ps, &picked), "firefox", "a new track of a player still playing is no start");
    }

    #[test]
    fn a_pick_lasts_until_another_starts() {
        let t = Instant::now();
        let (mut ps, mut picked) = (vec![], String::new());
        got(&mut ps, &mut picked, pl("spotify", "Playing"), t);
        got(&mut ps, &mut picked, pl("firefox", "Playing"), t + Duration::from_secs(1));
        picked = "spotify".into();
        assert_eq!(shown(&ps, &picked), "spotify");
        got(&mut ps, &mut picked, pl("firefox", "Paused"), t + Duration::from_secs(2));
        got(&mut ps, &mut picked, pl("firefox", "Playing"), t + Duration::from_secs(3));
        assert_eq!(shown(&ps, &picked), "firefox", "started again: shown");
        assert!(picked.is_empty());
        assert_eq!(shown(&[], ""), "");
    }
}
