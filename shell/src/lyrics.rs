// Тексты песен для всплывашки музыки (#13). Откуда, по порядку: сам плеер (MPRIS xesam:asText),
// файл .lrc или .txt рядом с треком (xesam:url), кеш, LRCLIB (lrclib.net) — только если разрешено
// (службы → «тексты песен из сети»). Ответ сети кешируется в ~/.cache/yami/lyrics, «не нашлось» —
// тоже, на неделю. В памяти — только текст текущего трека. LRC с метками времени — построчно,
// звучащая строка подсвечена; без меток — простым текстом.

use crate::app::Msg;
use crate::media::MediaState;
use calloop::channel::Sender;
use std::path::PathBuf;
use std::process::Command;

/// текст длиннее — не текст песни (и не держим его в памяти)
const MAX_TEXT: u64 = 256 << 10;
const MAX_LINES: usize = 2000;

pub struct Line {
    /// секунда трека; у простого текста — -1
    pub at: f64,
    pub text: String,
}

#[derive(Default)]
pub struct Lyrics {
    /// трек, к которому текст: исполнитель \t название
    pub key: String,
    pub lines: Vec<Line>,
    /// у строк есть время (LRC)
    pub synced: bool,
    /// поиск закончен; lines пуст — текста нет
    pub done: bool,
    /// строка, с которой всплывашка нарисована последний раз (tick перерисует на следующей)
    pub shown: Option<usize>,
}

pub fn key(m: &MediaState) -> String {
    format!("{}\t{}", m.artist.trim(), m.title.trim())
}

impl Lyrics {
    /// строка, что звучит на позиции pos (с); у простого текста — нет
    pub fn now(&self, pos: f64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines.iter().rposition(|l| l.at <= pos + 0.15)
    }
    /// через сколько секунд сменится строка (у простого текста — никогда)
    pub fn next_in(&self, pos: f64) -> Option<f64> {
        if !self.synced {
            return None;
        }
        self.lines.iter().map(|l| l.at - 0.15 - pos).find(|d| *d > 0.0)
    }
}

/// разбор: LRC ([мм:сс.xx] строка; меток у строки бывает несколько, теги [ar:…] пропускаются,
/// [offset:±мс] сдвигает всё) или простой текст
pub fn parse(text: &str) -> (Vec<Line>, bool) {
    let mut out: Vec<Line> = vec![];
    let mut offset = 0.0;
    let mut synced = false;
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = vec![];
        let mut meta = false;
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else { break };
            let tag = &r[..end];
            match stamp(tag) {
                Some(t) => times.push(t),
                None if times.is_empty() && tag.contains(':') => {
                    if let Some(v) = tag.strip_prefix("offset:") {
                        offset = v.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
                    }
                    meta = true;
                    break;
                }
                None => break,
            }
            rest = r[end + 1..].trim_start();
        }
        if meta {
            continue;
        }
        if !times.is_empty() {
            synced = true;
            for t in times {
                out.push(Line { at: t, text: tidy(rest) });
            }
        } else {
            out.push(Line { at: -1.0, text: tidy(raw) });
        }
        if out.len() >= MAX_LINES {
            break;
        }
    }
    if synced {
        // LRC: строки без меток (заголовки) не нужны; положительный offset — текст раньше
        out.retain(|l| l.at >= 0.0);
        for l in out.iter_mut() {
            l.at = (l.at - offset).max(0.0);
        }
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    // пустые строки (в LRC — проигрыши): подряд — одна, по краям не нужны
    out.dedup_by(|b, a| a.text.is_empty() && b.text.is_empty());
    if out.first().is_some_and(|l| l.text.is_empty()) {
        out.remove(0);
    }
    if out.last().is_some_and(|l| l.text.is_empty()) {
        out.pop();
    }
    (out, synced)
}

/// строка как есть, только без управляющих символов (табуляция — пробел): шрифту их не нарисовать
fn tidy(s: &str) -> String {
    s.trim().chars().filter_map(|c| match c {
        '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }).collect()
}

/// «мм:сс», «мм:сс.xx», «мм:сс:xx» → секунды
fn stamp(tag: &str) -> Option<f64> {
    let (m, s) = tag.split_once(':')?;
    if m.is_empty() || !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let s = match s.split_once(':') {
        Some((a, b)) => format!("{a}.{b}"),
        None => s.to_string(),
    };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
}

/// найти текст в своей нити → Msg::Lyrics; net — LRCLIB → SimpMusic → NetEase → Lyrics.ovh
pub fn fetch(m: &MediaState, net: bool, tx: Sender<Msg>) {
    let key = key(m);
    let (player, artist, title, art, len) = (m.player.clone(), m.artist.clone(), m.title.clone(), m.art.clone(), m.length);
    std::thread::spawn(move || {
        let text = from_player(&player, "xesam:asText").or_else(|| from_file(&player)).or_else(|| match cached(&key) {
            Some(hit) => hit,
            // промах всех источников — в кеш на неделю; нет сети — не запоминаем
            None if net => {
                let vid = extract_yt_vid(&art)
                    .or_else(|| from_player(&player, "xesam:url").as_deref().and_then(extract_yt_vid));
                from_net_with_vid(&artist, &title, len, vid.as_deref())
                    .inspect(|t| store(&key, t.as_deref()))
                    .ok()
                    .flatten()
            }
            None => None,
        });
        let (lines, synced) = text.map(|t| parse(&t)).unwrap_or_default();
        let _ = tx.send(Msg::Lyrics(Lyrics { key, lines, synced, done: true, shown: None }));
    });
}

/// поле метаданных плеера, как есть (текст бывает многострочным — отдельным вызовом, не в -F)
fn from_player(player: &str, field: &str) -> Option<String> {
    let mut c = Command::new("playerctl");
    if !player.is_empty() {
        c.args(["-p", player]);
    }
    let o = c.args(["metadata", field]).stderr(std::process::Stdio::null()).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty() && s.len() as u64 <= MAX_TEXT).then_some(s)
}

/// «трек.lrc» или «трек.txt» рядом с файлом, который играет
fn from_file(player: &str) -> Option<String> {
    let url = from_player(player, "xesam:url")?;
    let p = yami_px::icons::uri_path(&url)?;
    ["lrc", "txt"].iter().find_map(|e| yami_px::paths::read_capped(&p.with_extension(e), MAX_TEXT)).map(|b| String::from_utf8_lossy(&b).into_owned()).filter(|s| !s.trim().is_empty())
}

fn cache_dir() -> PathBuf {
    yami_px::paths::cache_dir().join("yami/lyrics")
}

fn cache_file(key: &str) -> PathBuf {
    // FNV-1a: имя файла из исполнителя и названия, без них самих в пути
    let h = yami_px::fnv(yami_px::FNV0, key.as_bytes());
    cache_dir().join(format!("{h:016x}.lrc"))
}

/// Some(Some) — текст есть, Some(None) — недавно искали и не нашли, None — не искали
fn cached(key: &str) -> Option<Option<String>> {
    let p = cache_file(key);
    let m = std::fs::metadata(&p).ok()?;
    if m.len() == 0 {
        let fresh = m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() < 7 * 86400);
        return fresh.then_some(None);
    }
    let b = yami_px::paths::read_capped(&p, MAX_TEXT)?;
    Some(Some(String::from_utf8_lossy(&b).into_owned()))
}

fn store(key: &str, text: Option<&str>) {
    static TIDY: std::sync::Once = std::sync::Once::new();
    let d = cache_dir();
    TIDY.call_once(|| yami_px::paths::tidy(&d, 365, 8 << 20));
    let _ = yami_px::paths::write_atomic(&cache_file(key), text.unwrap_or(""));
}

/// исполнитель и название без приписок видео и каналов: «(Official Video)», «[HD]», « - Topic»;
/// у видео без исполнителя он часто в названии: «Исполнитель - Песня»
fn clean(artist: &str, title: &str) -> (String, String) {
    let strip = |s: &str| {
        let mut o = String::new();
        let mut depth = 0;
        for ch in s.chars() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = (depth - 1).max(0),
                _ if depth == 0 => o.push(ch),
                _ => {}
            }
        }
        o.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut a = artist.trim().trim_end_matches(" - Topic").to_string();
    let mut t = strip(title);
    if a.is_empty() {
        if let Some((x, y)) = t.split_once(" - ") {
            (a, t) = (x.trim().to_string(), y.trim().to_string());
        }
    }
    (a, t)
}

fn extract_yt_vid(s: &str) -> Option<String> {
    let t = s.trim();
    for needle in ["v=", "youtu.be/", "/vi/", "/shorts/", "/embed/"] {
        if let Some(pos) = t.find(needle) {
            let cand: String = t[pos + needle.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if cand.len() == 11 {
                return Some(cand);
            }
        }
    }
    None
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn http_json(url: &str, q: &[(&str, String)], extra_args: &[&str]) -> Result<Option<serde_json::Value>, ()> {
    let o = crate::proc::curl_get(8, 2_000_000, url, q)
        .args(extra_args)
        .args(["-w", "\n%{http_code}"])
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|_| ())?;
    let n = o.stdout.iter().rposition(|b| *b == b'\n').ok_or(())?;
    match (o.status.success(), &o.stdout[n + 1..]) {
        (true, b"200") => Ok(serde_json::from_slice(&o.stdout[..n]).ok()),
        (true, b"404") => Ok(None),
        _ => Err(()),
    }
}

fn json_text(v: &serde_json::Value, k: &str) -> Option<String> {
    v[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.len() as u64 <= MAX_TEXT)
        .map(String::from)
}

fn meta_fits(nt: &str, na: &str, len: f64, xt: &str, xa: &str, dur: f64) -> bool {
    let (xt, xa) = (norm(xt), norm(xa));
    let title_ok = !xt.is_empty() && (xt.contains(nt) || nt.contains(&xt));
    let artist_ok = na.is_empty() || (!xa.is_empty() && (xa.contains(na) || na.contains(&xa)));
    title_ok && (artist_ok || xt == nt) && (len <= 0.0 || dur <= 0.0 || (dur - len).abs() < 15.0)
}

/// Multi-provider fallback chain:
/// 1. LRCLIB (lrclib.net) — synced LRC / plain
/// 2. SimpMusic (api-lyrics.simpmusic.org) — YouTube videoId + search synced LRC / plain
/// 3. NetEase Cloud Music (music.163.com) — synced LRC
/// 4. Lyrics.ovh (api.lyrics.ovh) — plain text fallback
fn from_net(artist: &str, title: &str, len: f64) -> Result<Option<String>, ()> {
    from_net_with_vid(artist, title, len, None)
}

fn from_net_with_vid(artist: &str, title: &str, len: f64, vid: Option<&str>) -> Result<Option<String>, ()> {
    let (a, t) = clean(artist, title);
    if t.is_empty() {
        return Ok(None);
    }
    let (nt, na) = (norm(&t), norm(&a));
    let query = format!("{a} {t}").trim().to_string();
    let mut any_ok = false;
    let mut best_plain: Option<String> = None;

    // ── 1. LRCLIB (primary synced + plain) ──────────────────────────────────
    let mut q = vec![("artist_name", a.clone()), ("track_name", t.clone())];
    if len > 0.0 {
        q.push(("duration", format!("{}", len.round() as i64)));
    }
    if let Ok(opt) = http_json("https://lrclib.net/api/get", &q, &[]) {
        any_ok = true;
        if let Some(v) = opt {
            if let Some(s) = json_text(&v, "syncedLyrics") {
                return Ok(Some(s));
            }
            if best_plain.is_none() {
                best_plain = json_text(&v, "plainLyrics");
            }
        }
    }
    if let Ok(opt) = http_json("https://lrclib.net/api/search", &[("q", query.clone())], &[]) {
        any_ok = true;
        if let Some(list) = opt.as_ref().and_then(|v| v.as_array()) {
            let good: Vec<&serde_json::Value> = list
                .iter()
                .filter(|x| {
                    meta_fits(
                        &nt,
                        &na,
                        len,
                        x["trackName"].as_str().unwrap_or(""),
                        x["artistName"].as_str().unwrap_or(""),
                        x["duration"].as_f64().unwrap_or(0.0),
                    )
                })
                .collect();
            if let Some(s) = good.iter().find_map(|x| json_text(x, "syncedLyrics")) {
                return Ok(Some(s));
            }
            if best_plain.is_none() {
                best_plain = good.iter().find_map(|x| json_text(x, "plainLyrics"));
            }
        }
    }

    // ── 2. SimpMusic Lyrics (videoId direct lookup, then metadata search) ───
    if let Some(v_id) = vid {
        let url = format!("https://api-lyrics.simpmusic.org/v1/{v_id}");
        if let Ok(opt) = http_json(&url, &[], &[]) {
            any_ok = true;
            if let Some(arr) = opt.as_ref().and_then(|v| v["data"].as_array()) {
                if let Some(s) = arr.iter().find_map(|x| json_text(x, "syncedLyrics")) {
                    return Ok(Some(s));
                }
                if best_plain.is_none() {
                    best_plain = arr
                        .iter()
                        .find_map(|x| json_text(x, "plainLyric").or_else(|| json_text(x, "plainLyrics")));
                }
            }
        }
    }
    if let Ok(opt) = http_json(
        "https://api-lyrics.simpmusic.org/v1/search",
        &[("q", query.clone()), ("limit", "6".into())],
        &[],
    ) {
        any_ok = true;
        if let Some(arr) = opt.as_ref().and_then(|v| v["data"].as_array()) {
            let good: Vec<&serde_json::Value> = arr
                .iter()
                .filter(|x| {
                    meta_fits(
                        &nt,
                        &na,
                        len,
                        x["songTitle"].as_str().or(x["title"].as_str()).unwrap_or(""),
                        x["artistName"].as_str().or(x["artist"].as_str()).unwrap_or(""),
                        x["durationSeconds"].as_f64().or(x["duration"].as_f64()).unwrap_or(0.0),
                    )
                })
                .collect();
            if let Some(s) = good.iter().find_map(|x| json_text(x, "syncedLyrics")) {
                return Ok(Some(s));
            }
            if best_plain.is_none() {
                best_plain = good
                    .iter()
                    .find_map(|x| json_text(x, "plainLyric").or_else(|| json_text(x, "plainLyrics")));
            }
        }
    }

    // ── 3. NetEase Cloud Music (huge global synced LRC catalog) ─────────────
    let ne_hdrs = ["-H", "Referer: https://music.163.com/", "-A", "Mozilla/5.0"];
    if let Ok(opt) = http_json(
        "https://music.163.com/api/search/get",
        &[("s", query.clone()), ("type", "1".into()), ("limit", "6".into())],
        &ne_hdrs,
    ) {
        any_ok = true;
        if let Some(songs) = opt.as_ref().and_then(|v| v["result"]["songs"].as_array()) {
            let matched_ids: Vec<u64> = songs
                .iter()
                .filter(|s| {
                    let st = s["name"].as_str().unwrap_or("");
                    let sa: String = s["artists"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(" "))
                        .unwrap_or_default();
                    let sd = s["duration"].as_f64().unwrap_or(0.0) / 1000.0;
                    meta_fits(&nt, &na, len, st, &sa, sd)
                })
                .filter_map(|s| s["id"].as_u64())
                .take(2)
                .collect();
            for sid in matched_ids {
                if let Ok(Some(lv)) = http_json(
                    "https://music.163.com/api/song/lyric",
                    &[
                        ("os", "osx".into()),
                        ("id", sid.to_string()),
                        ("lv", "-1".into()),
                        ("kv", "-1".into()),
                        ("tv", "-1".into()),
                    ],
                    &ne_hdrs,
                ) {
                    if let Some(lrc) = json_text(&lv["lrc"], "lyric") {
                        // Skip NetEase instrumental notices
                        if lrc.contains("纯音乐") && lrc.lines().count() <= 3 {
                            continue;
                        }
                        let (parsed, is_synced) = parse(&lrc);
                        if is_synced && !parsed.is_empty() {
                            return Ok(Some(lrc));
                        }
                        if best_plain.is_none() && !parsed.is_empty() {
                            best_plain = Some(lrc);
                        }
                    }
                }
            }
        }
    }

    // ── 4. Plain text fallback (best plain from above, else Lyrics.ovh) ─────
    if best_plain.is_some() {
        return Ok(best_plain);
    }
    if !a.is_empty() {
        let ovh_url = format!("https://api.lyrics.ovh/v1/{}/{}", pct_encode(&a), pct_encode(&t));
        if let Ok(opt) = http_json(&ovh_url, &[], &[]) {
            any_ok = true;
            if let Some(raw) = opt.as_ref().and_then(|v| json_text(v, "lyrics")) {
                // Lyrics.ovh occasionally prepends a "Paroles de la chanson ..." header line
                let cleaned = match raw.split_once('\n') {
                    Some((first, rest)) if first.to_ascii_lowercase().starts_with("paroles de la chanson") => {
                        rest.trim().to_string()
                    }
                    _ => raw,
                };
                if !cleaned.trim().is_empty() {
                    return Ok(Some(cleaned));
                }
            }
        }
    }

    if any_ok {
        Ok(None)
    } else {
        Err(())
    }
}

/// для сравнения названий: только буквы и цифры, строчные
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_and_plain() {
        let (l, s) = parse("[ar:Someone]\n[offset:+500]\n[00:01.00]one\n[00:03.50][00:10.00]two\n[01:02:30]three\n");
        assert!(s);
        let v: Vec<(f64, &str)> = l.iter().map(|x| (x.at, x.text.as_str())).collect();
        assert_eq!(v, vec![(0.5, "one"), (3.0, "two"), (9.5, "two"), (61.8, "three")]);
        let ly = Lyrics { key: String::new(), lines: l, synced: true, done: true, shown: None };
        assert_eq!(ly.now(0.0), None);
        assert_eq!(ly.now(3.2), Some(1));
        assert!((ly.next_in(3.2).unwrap() - 6.15).abs() < 1e-9);
        let (l, s) = parse("\n\nfirst\n\n\nsecond\n\n");
        assert!(!s);
        assert_eq!(l.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["first", "", "second"]);
        // скобки в простом тексте — не метки
        let (l, s) = parse("[Chorus]\nla la");
        assert!(!s);
        assert_eq!(l.len(), 2);
        // проигрыши LRC: подряд — один, по краям — прочь; табуляция — пробел
        let (l, _) = parse("[00:01.00]\n[00:02.00]a\tb\n[00:03.00]\n[00:04.00] \n[00:05.00]c\n[00:06.00]\n");
        assert_eq!(l.iter().map(|x| (x.at, x.text.as_str())).collect::<Vec<_>>(), vec![(2.0, "a b"), (3.0, ""), (5.0, "c")]);
    }

    /// живой запрос к lrclib.net: `cargo test -p yami-shell lyrics -- --ignored`
    #[test]
    #[ignore]
    fn lrclib_live() {
        let t = from_net("Kino", "Gruppa krovi (Remastered)", 282.0).expect("lrclib answers").expect("lrclib");
        assert!(t.lines().count() > 10);
        let t = from_net("", "Kino - Gruppa krovi [HD]", 0.0).expect("lrclib answers").expect("lrclib search");
        assert!(!parse(&t).0.is_empty());
        // нет такой песни — ответ «нет», а не сбой: такой промах кешируется
        assert_eq!(from_net("zzqx no such band", "zzqx no such song 9137", 77.0), Ok(None));
    }

    #[test]
    fn cleans_video_titles() {
        assert_eq!(clean("", "Artist - Song (Official Video) [HD]"), ("Artist".into(), "Song".into()));
        assert_eq!(clean("Band - Topic", "Song"), ("Band".into(), "Song".into()));
        assert_eq!(clean("Band", "Song (Remastered 2011)"), ("Band".into(), "Song".into()));
    }
}
