// Сеть и bluetooth для всплывашек: Wi-Fi через nmcli, bluetooth через BlueZ по системной
// шине (один запрос GetManagedObjects, дальше — по сигналам).

use crate::app::Msg;
use calloop::channel::Sender;
use std::collections::HashMap;
use std::process::Command;
use std::sync::OnceLock;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

#[derive(Clone, Default, Debug)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub active: bool,
    pub known: bool,
    /// SECURITY из nmcli: «WPA2», «WPA2 WPA3», «WPA2 802.1X», «WEP», «OWE»…
    pub sec: String,
    /// сохранённый профиль этой сети: uuid и key-mgmt (wpa-psk, sae, wpa-eap, none)
    pub uuid: String,
    pub mgmt: String,
    /// Frequency in MHz (e.g. 2412, 5180, 6055)
    pub freq: u32,
    pub has_2g: bool,
    pub has_5g: bool,
    /// Saved NetworkManager `802-11-wireless.band` (`a`, `bg`, or empty for auto)
    pub band_pref: String,
}

impl WifiNet {
    pub fn is_5g_display(&self) -> bool {
        if self.active {
            self.freq >= 4900
        } else if self.band_pref == "a" && self.has_5g {
            true
        } else if self.band_pref == "bg" && self.has_2g {
            false
        } else {
            self.freq >= 4900
        }
    }
    pub fn band_label(&self) -> &'static str {
        if self.active && self.freq >= 5925 {
            "6G"
        } else if self.is_5g_display() {
            "5G"
        } else if self.freq > 0 || self.has_2g {
            "2.4G"
        } else {
            ""
        }
    }
    pub fn dual_band(&self) -> bool {
        self.has_2g && self.has_5g
    }
}

#[derive(Clone, Default, Debug)]
pub struct SavedConn {
    pub uuid: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
    pub autoconnect: bool,
}

#[derive(Clone, Default, Debug)]
pub struct NetState {
    pub loaded: bool,
    pub wifi_present: bool,
    pub wifi_on: bool,
    pub nets: Vec<WifiNet>,
    pub active: Vec<(String, String, String)>,
    pub saved: Vec<SavedConn>,
    pub busy: bool,
    pub msg: String,
    /// сети не хватило пароля: всплывашка открывает под ней поле
    pub ask: String,
}

/// nmcli всегда по-английски: разбираем его слова («enabled», «Secrets were required»),
/// а на русской системе он бы ответил по-русски
fn nm() -> Command {
    let mut c = Command::new("nmcli");
    c.env("LC_ALL", "C").env("LANG", "C");
    c
}

fn nmcli(args: &[&str]) -> String {
    nm().args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default()
}

/// разбор `nmcli -t`: двоеточия внутри полей экранированы обратной чертой
fn fields(l: &str) -> Vec<String> {
    let mut v = vec![String::new()];
    let mut esc = false;
    for c in l.chars() {
        if esc {
            v.last_mut().unwrap().push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ':' {
            v.push(String::new());
        } else {
            v.last_mut().unwrap().push(c);
        }
    }
    v
}

/// сохранённые Wi-Fi профили: ssid → (uuid, key-mgmt). Имя профиля не обязано совпадать с SSID
/// («Дом 1», переименованный), поэтому SSID спрашиваем у самих профилей — одним вызовом
fn known_wifi() -> HashMap<String, (String, String, String)> {
    let uuids: Vec<String> = nmcli(&["-t", "-f", "UUID,TYPE", "connection", "show"]).lines().map(fields).filter(|f| f.get(1).is_some_and(|t| t == "802-11-wireless")).map(|f| f[0].clone()).collect();
    let mut out = HashMap::new();
    if uuids.is_empty() {
        return out;
    }
    let mut args: Vec<&str> = vec!["-t", "-f", "connection.uuid,802-11-wireless.ssid,802-11-wireless-security.key-mgmt,802-11-wireless.band", "connection", "show"];
    args.extend(uuids.iter().map(|u| u.as_str()));
    let (mut uuid, mut ssid, mut mgmt, mut band) = (String::new(), String::new(), String::new(), String::new());
    let mut flush = |u: &mut String, s: &mut String, m: &mut String, b: &mut String| {
        if !u.is_empty() && !s.is_empty() {
            let bclean = if b == "--" { String::new() } else { std::mem::take(b) };
            out.entry(std::mem::take(s)).or_insert((std::mem::take(u), std::mem::take(m), bclean));
        }
        u.clear();
        s.clear();
        m.clear();
        b.clear();
    };
    for l in nmcli(&args).lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.replace("\\:", ":").replace("\\\\", "\\");
        match k {
            "connection.uuid" => {
                flush(&mut uuid, &mut ssid, &mut mgmt, &mut band);
                uuid = v;
            }
            "802-11-wireless.ssid" => ssid = v,
            "802-11-wireless-security.key-mgmt" => mgmt = v,
            "802-11-wireless.band" => band = v,
            _ => {}
        }
    }
    flush(&mut uuid, &mut ssid, &mut mgmt, &mut band);
    out
}

pub fn query_wifi(rescan: bool) -> NetState {
    let mut s = NetState { loaded: true, ..Default::default() };
    s.wifi_on = nmcli(&["-t", "-f", "WIFI", "general"]).trim() == "enabled";
    s.wifi_present = nmcli(&["-t", "-f", "TYPE", "device"]).lines().any(|l| l == "wifi");
    for l in nmcli(&["-t", "-f", "NAME,TYPE,DEVICE", "connection", "show", "--active"]).lines() {
        let f = fields(l);
        if f.len() >= 3 && f[1] != "loopback" {
            let kind = match f[1].as_str() {
                "802-3-ethernet" => "кабель",
                "802-11-wireless" => "wi-fi",
                "wireguard" | "vpn" => "vpn",
                "bridge" => "мост",
                x => x,
            };
            s.active.push((f[0].clone(), kind.to_string(), f[2].clone()));
        }
    }
    if s.wifi_present && s.wifi_on {
        let known = known_wifi();
        let list = nmcli(&["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY,FREQ", "device", "wifi", "list", "--rescan", if rescan { "yes" } else { "no" }]);
        let mut seen: HashMap<String, usize> = HashMap::new();
        for l in list.lines() {
            let f = fields(l);
            if f.len() < 4 || f[1].is_empty() {
                continue;
            }
            let sec = if f[3] == "--" { String::new() } else { f[3].trim().to_string() };
            let freq = f.get(4).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let is_5g = freq >= 4900;
            let is_2g = freq > 0 && freq < 3000;
            let (uuid, mgmt, band_pref) = known.get(&f[1]).cloned().unwrap_or_default();
            let n = WifiNet {
                active: f[0] == "*",
                ssid: f[1].clone(),
                signal: f[2].parse().unwrap_or(0),
                secure: !sec.is_empty() && sec != "OWE",
                known: !uuid.is_empty(),
                sec,
                uuid,
                mgmt,
                freq,
                has_2g: is_2g,
                has_5g: is_5g,
                band_pref,
            };
            if let Some(&i) = seen.get(&n.ssid) {
                let prev_2g = s.nets[i].has_2g;
                let prev_5g = s.nets[i].has_5g;
                if n.active || (!s.nets[i].active && n.signal > s.nets[i].signal) {
                    s.nets[i] = n;
                }
                s.nets[i].has_2g |= prev_2g || is_2g;
                s.nets[i].has_5g |= prev_5g || is_5g;
            } else {
                seen.insert(n.ssid.clone(), s.nets.len());
                s.nets.push(n);
            }
        }
        s.nets.sort_by(|a, b| b.active.cmp(&a.active).then(b.known.cmp(&a.known)).then(b.signal.cmp(&a.signal)));
        s.nets.truncate(12);
    }
    for l in nmcli(&["-t", "-f", "UUID,NAME,TYPE,ACTIVE,AUTOCONNECT", "connection", "show"]).lines() {
        let f = fields(l);
        if f.len() < 5 || f[0].is_empty() || f[1].is_empty() || f[2] == "loopback" {
            continue;
        }
        let kind = match f[2].as_str() {
            "802-11-wireless" => "wi-fi",
            "802-3-ethernet" => "eth",
            "wireguard" | "vpn" => "vpn",
            "bridge" => "bridge",
            "bluetooth" => "bt",
            x => x,
        };
        s.saved.push(SavedConn {
            uuid: f[0].clone(),
            name: f[1].clone(),
            kind: kind.to_string(),
            active: f[3] == "yes",
            autoconnect: f[4] == "yes",
        });
    }
    s.saved.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.autoconnect.cmp(&a.autoconnect))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    s.saved.truncate(24);
    s
}

pub fn refresh_wifi(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Net(query_wifi(false)));
    });
}

/// короткая причина из stderr nmcli (последняя строка без «Error:»)
fn nm_err(e: &str) -> String {
    let l = e.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("не вышло");
    let l = l.trim().trim_start_matches("Error:").trim();
    let l = l.rsplit_once("failed: ").map(|(_, r)| r).unwrap_or(l);
    l.chars().take(60).collect()
}

/// нехватка секрета: пароль не сохранён, сохранён у агента (KWallet живой сессии) или неверный
fn needs_secret(e: &str) -> bool {
    ["Secrets were required", "no-secrets", "No secrets", "802-11-wireless-security", "password"].iter().any(|k| e.contains(k))
}

/// радио Wi-Fi и «отключиться»: команды без секретов
pub fn wifi_cmd(args: Vec<String>, tx: Sender<Msg>, mut cur: NetState) {
    cur.busy = true;
    cur.msg = String::new();
    cur.ask.clear();
    let _ = tx.send(Msg::Net(cur));
    std::thread::spawn(move || {
        let o = nm().args(&args).output();
        let mut s = query_wifi(false);
        if let Ok(o) = o {
            if !o.status.success() {
                s.msg = nm_err(&String::from_utf8_lossy(&o.stderr));
            }
        }
        let _ = tx.send(Msg::Net(s));
    });
}

/// key-mgmt новой сети по её SECURITY: WPA1/2 (и переходный WPA2+WPA3) — wpa-psk, только WPA3 — sae
/// Switch a saved Wi-Fi profile between 5 GHz (`a`) and 2.4 GHz (`bg`), reconnecting if active.
/// If reconnecting on the requested band fails, automatically rolls back to auto (`""`) so Wi-Fi stays up.
pub fn wifi_switch_band(uuid: String, ssid: String, band: String, reconnect: bool, tx: Sender<Msg>, mut cur: NetState) {
    let lbl = if band == "a" { "5G" } else { "2.4G" };
    cur.busy = true;
    cur.msg = format!("Switching {ssid} to {lbl}…");
    cur.ask.clear();
    let _ = tx.send(Msg::Net(cur));
    std::thread::spawn(move || {
        let (key, val) = if uuid.is_empty() { ("id", ssid.as_str()) } else { ("uuid", uuid.as_str()) };
        let mut err_msg = String::new();
        match nm().args(["connection", "modify", key, val, "802-11-wireless.band", band.as_str()]).output() {
            Ok(o) if o.status.success() => {
                if reconnect {
                    match nm().args(["connection", "up", key, val]).output() {
                        Ok(up) if up.status.success() => {}
                        _ => {
                            // Target band unavailable on this AP: roll back to auto and reconnect
                            let _ = nm().args(["connection", "modify", key, val, "802-11-wireless.band", ""]).output();
                            let _ = nm().args(["connection", "up", key, val]).output();
                            err_msg = format!("{lbl} unavailable on {ssid} — kept auto");
                        }
                    }
                }
            }
            Ok(o) => err_msg = nm_err(&String::from_utf8_lossy(&o.stderr)),
            Err(_) => err_msg = "nmcli not found".into(),
        }
        let mut s = query_wifi(false);
        if !err_msg.is_empty() {
            s.msg = err_msg;
        }
        let _ = tx.send(Msg::Net(s));
    });
}

fn mgmt_of(sec: &str) -> &'static str {
    if sec.contains("802.1X") {
        "wpa-eap"
    } else if sec.contains("WPA1") || sec.contains("WPA2") {
        "wpa-psk"
    } else if sec.contains("WPA3") {
        "sae"
    } else if sec.contains("WEP") {
        "none"
    } else {
        ""
    }
}

/// пароль в профиль — по D-Bus (Settings.Connection.Update2), а не аргументом nmcli: командную
/// строку видят все процессы системы. Флаги 0 — пароль хранит NetworkManager, а не агент
/// (KWallet и подобные, которых в сеансе yami нет)
fn nm_set_secret(uuid: &str, wep: bool, pass: &str) -> Result<(), String> {
    let e = |x: zbus::Error| x.to_string();
    let c = system().ok_or("нет системной шины")?;
    let st = Proxy::new(&c, "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager/Settings", "org.freedesktop.NetworkManager.Settings").map_err(e)?;
    let path: OwnedObjectPath = st.call("GetConnectionByUuid", &(uuid,)).map_err(e)?;
    let con = Proxy::new(&c, "org.freedesktop.NetworkManager", path, "org.freedesktop.NetworkManager.Settings.Connection").map_err(e)?;
    let mut set: HashMap<String, HashMap<String, OwnedValue>> = con.call("GetSettings", &()).map_err(e)?;
    let sec = set.entry("802-11-wireless-security".into()).or_default();
    let (key, flags) = if wep { ("wep-key0", "wep-key-flags") } else { ("psk", "psk-flags") };
    sec.insert(key.into(), OwnedValue::try_from(Value::from(pass)).map_err(|x| x.to_string())?);
    sec.insert(flags.into(), OwnedValue::from(0u32));
    if wep {
        // 1 — ключ (10/26 hex или 5/13 символов), не парольная фраза
        sec.insert("wep-key-type".into(), OwnedValue::from(1u32));
    }
    // 0x1 — сохранить на диск
    let _: HashMap<String, OwnedValue> = con.call("Update2", &(set, 1u32, HashMap::<String, Value>::new())).map_err(e)?;
    Ok(())
}

/// подключиться к сети. Известная — поднять её профиль (с новым паролем, если дали); новая открытая —
/// `device wifi connect`; новая с паролем — профиль без секрета, секрет по D-Bus, затем подъём.
/// Не хватило пароля — `ask` открывает поле под сетью; профиль, созданный этой попыткой, удаляется
pub fn wifi_connect(n: WifiNet, pass: Option<String>, tx: Sender<Msg>, mut cur: NetState) {
    cur.busy = true;
    cur.msg = "подключаюсь…".into();
    cur.ask.clear();
    let _ = tx.send(Msg::Net(cur));
    std::thread::spawn(move || {
        let done = |msg: String, ask: bool| {
            let mut s = query_wifi(false);
            s.msg = msg;
            if ask {
                s.ask = n.ssid.clone();
            }
            let _ = tx.send(Msg::Net(s));
        };
        let mgmt = if n.known { n.mgmt.clone() } else { mgmt_of(&n.sec).to_string() };
        if mgmt == "wpa-eap" {
            // логин и пароль, сертификаты — это редактору подключений
            return done("сеть с учётной записью: «все подключения»".into(), false);
        }
        if !n.known && (mgmt.is_empty() || !n.secure) {
            let o = nm().args(["-w", "40", "device", "wifi", "connect", &n.ssid]).output();
            return match o {
                Ok(o) if o.status.success() => done(String::new(), false),
                Ok(o) => done(nm_err(&String::from_utf8_lossy(&o.stderr)), false),
                Err(_) => done("nmcli не найден".into(), false),
            };
        }
        // WPA: 8–63 символа (или 64 hex); короче NetworkManager не примет — скажем сразу
        if let Some(p) = pass.as_ref().filter(|p| !p.is_empty()) {
            if mgmt != "none" && !(8..=64).contains(&p.chars().count()) {
                return done("пароль — от 8 до 63 символов".into(), true);
            }
        }
        let mut created = false;
        let uuid = if n.known {
            n.uuid.clone()
        } else {
            if pass.as_ref().is_none_or(|p| p.is_empty()) {
                return done("нужен пароль".into(), true);
            }
            let mut a = vec!["-t", "connection", "add", "type", "wifi", "con-name", &n.ssid, "ssid", &n.ssid, "wifi-sec.key-mgmt", &mgmt];
            a.extend(if mgmt == "none" { ["wifi-sec.wep-key-flags", "0"] } else { ["wifi-sec.psk-flags", "0"] });
            let out = nm().args(&a).output();
            let txt = out.as_ref().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            // «Connection 'X' (uuid) successfully added.»
            let Some(u) = txt.rsplit_once('(').and_then(|(_, r)| r.split_once(')')).map(|(u, _)| u.to_string()) else {
                return done(out.map(|o| nm_err(&String::from_utf8_lossy(&o.stderr))).unwrap_or_else(|_| "nmcli не найден".into()), false);
            };
            created = true;
            u
        };
        if let Some(p) = pass.as_ref().filter(|p| !p.is_empty()) {
            if let Err(e) = nm_set_secret(&uuid, mgmt == "none", p) {
                if created {
                    let _ = nm().args(["connection", "delete", "uuid", &uuid]).output();
                }
                return done(e.chars().take(60).collect(), false);
            }
        }
        let o = nm().args(["-w", "40", "connection", "up", "uuid", &uuid]).output();
        match o {
            Ok(o) if o.status.success() => done(String::new(), false),
            Ok(o) => {
                let e = String::from_utf8_lossy(&o.stderr).to_string();
                if created {
                    let _ = nm().args(["connection", "delete", "uuid", &uuid]).output();
                }
                if needs_secret(&e) {
                    done(if pass.is_some() { "неверный пароль" } else { "нужен пароль" }.into(), true)
                } else {
                    done(nm_err(&e), false)
                }
            }
            Err(_) => done("nmcli не найден".into(), false),
        }
    });
}

// ── bluetooth ───────────────────────────────────────────────────────────────
#[derive(Clone, Default, Debug)]
pub struct BtDev {
    pub path: String,
    pub name: String,
    pub icon: String,
    pub connected: bool,
    pub paired: bool,
    /// доверенное: BlueZ пускает его без вопросов, шелл переподключает (btReconnect)
    pub trusted: bool,
    pub battery: Option<u8>,
}

impl BtDev {
    /// значок по классу устройства из BlueZ (Icon: audio-headset, input-mouse, phone…)
    pub fn icon7(&self) -> &'static str {
        match self.icon.as_str() {
            i if i.contains("audio") || i.contains("headset") || i.contains("headphone") => "music",
            i if i.contains("input") || i.contains("keyboard") || i.contains("mouse") || i.contains("gaming") => "grid",
            i if i.contains("phone") => "bell",
            _ => "bt",
        }
    }

    /// его стоит переподключать само: наушники, колонки, клавиатуры, мыши, а не телефоны и компьютеры,
    /// которые подключаются сами, когда им нужно
    pub fn reconnectable(&self) -> bool {
        self.paired && self.trusted && !self.connected && !self.icon.contains("phone") && !self.icon.contains("computer")
    }
}

#[derive(Clone, Default, Debug)]
pub struct BtState {
    pub present: bool,
    pub powered: bool,
    pub discovering: bool,
    pub adapter: String,
    pub devices: Vec<BtDev>,
    /// что не вышло в последний раз (сопряжение, подключение)
    pub msg: String,
    /// устройство, с которым сейчас идёт сопряжение или подключение
    pub busy: String,
    /// состояние пришло от действия пользователя (а не от сигнала BlueZ): msg и busy — его
    pub op: bool,
}

static SYS: OnceLock<Connection> = OnceLock::new();

/// одно подключение к системной шине на весь шелл (bluez, polkit, профили питания)
pub fn system() -> Option<Connection> {
    static INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = INIT.lock().ok()?;
    if let Some(c) = SYS.get() {
        return Some(c.clone());
    }
    let c = Connection::system().ok()?;
    let _ = SYS.set(c.clone());
    Some(c)
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// Extract and normalize a 6-byte Bluetooth MAC (`AA:BB:CC:DD:EE:FF`, `AA_BB_CC_DD_EE_FF`,
/// or `aa-bb-cc-dd-ee-ff`) into lowercase 12-hex-char form (`aabbccddeeff`) for matching
/// across BlueZ, UPower, and Linux sysfs.
fn bt_norm_mac(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 17 {
        return None;
    }
    for i in 0..=bytes.len() - 17 {
        let sep = bytes[i + 2];
        if !matches!(sep, b':' | b'_' | b'-') {
            continue;
        }
        let mut ok = true;
        for g in 0..6 {
            let p = i + g * 3;
            if !bytes[p].is_ascii_hexdigit() || !bytes[p + 1].is_ascii_hexdigit() {
                ok = false;
                break;
            }
            if g < 5 && bytes[p + 2] != sep {
                ok = false;
                break;
            }
        }
        if ok {
            let mut out = String::with_capacity(12);
            for g in 0..6 {
                let p = i + g * 3;
                out.push((bytes[p] as char).to_ascii_lowercase());
                out.push((bytes[p + 1] as char).to_ascii_lowercase());
            }
            return Some(out);
        }
    }
    None
}

/// Query UPower on the existing system D-Bus for Bluetooth peripheral battery percentages
/// (handles HID mice, keyboards, controllers, and headsets where BlueZ `Battery1` is absent).
fn upower_bt_batteries(c: &Connection) -> (HashMap<String, u8>, HashMap<String, u8>) {
    let mut by_mac = HashMap::new();
    let mut by_name = HashMap::new();
    let Ok(up) = Proxy::new(c, "org.freedesktop.UPower", "/org/freedesktop/UPower", "org.freedesktop.UPower") else {
        return (by_mac, by_name);
    };
    let Ok(m) = up.call_method("EnumerateDevices", &()) else {
        return (by_mac, by_name);
    };
    let Ok(paths) = m.body().deserialize::<Vec<OwnedObjectPath>>() else {
        return (by_mac, by_name);
    };
    for path in paths {
        let Ok(props_p) = Proxy::new(c, "org.freedesktop.UPower", path.as_str(), "org.freedesktop.DBus.Properties") else {
            continue;
        };
        let Ok(pm) = props_p.call_method("GetAll", &("org.freedesktop.UPower.Device",)) else {
            continue;
        };
        let Ok(props) = pm.body().deserialize::<HashMap<String, OwnedValue>>() else {
            continue;
        };
        let power_supply = matches!(props.get("PowerSupply").map(|v| &**v), Some(Value::Bool(true)));
        if power_supply {
            continue;
        }
        let present = !matches!(props.get("IsPresent").map(|v| &**v), Some(Value::Bool(false)));
        if !present {
            continue;
        }
        let pct_f = match props.get("Percentage").map(|v| &**v) {
            Some(Value::F64(x)) if x.is_finite() && *x > 0.0 => Some(x.round().clamp(0.0, 100.0) as u8),
            _ => None,
        };
        let level_pct = match props.get("BatteryLevel").map(|v| &**v) {
            Some(Value::U32(3)) => Some(10u8),
            Some(Value::U32(4)) => Some(55u8),
            Some(Value::U32(6)) => Some(80u8),
            Some(Value::U32(7)) => Some(100u8),
            _ => None,
        };
        let Some(pct) = pct_f.or(level_pct) else {
            continue;
        };
        let get_str = |k: &str| match props.get(k).map(|v| &**v) {
            Some(Value::Str(x)) => x.to_string(),
            _ => String::new(),
        };
        let native = get_str("NativePath");
        let serial = get_str("Serial");
        let model = get_str("Model");
        if let Some(mac) = bt_norm_mac(&serial).or_else(|| bt_norm_mac(&native)).or_else(|| bt_norm_mac(path.as_str())) {
            by_mac.insert(mac, pct);
        }
        let m_low = model.trim().to_ascii_lowercase();
        if !m_low.is_empty() {
            by_name.insert(m_low, pct);
        }
    }
    (by_mac, by_name)
}

/// Fallback scan of `/sys/class/power_supply/*` for kernel HID/Bluetooth peripheral batteries.
fn sysfs_bt_batteries() -> HashMap<String, u8> {
    let mut by_mac = HashMap::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") else {
        return by_mac;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let dir_name = ent.file_name();
        let name_s = dir_name.to_string_lossy();
        let Some(mac) = bt_norm_mac(&name_s) else {
            continue;
        };
        if let Ok(cap_s) = std::fs::read_to_string(p.join("capacity")) {
            if let Ok(pct) = cap_s.trim().parse::<u8>() {
                by_mac.insert(mac, pct.min(100));
            }
        }
    }
    by_mac
}

// ── Native Rust Sony MDR v1/v2 RFCOMM battery reader (async, full SDP + retry, zero blocking) ──
const AF_BLUETOOTH: libc::c_int = 31;
const BTPROTO_L2CAP: libc::c_int = 0;
const BTPROTO_RFCOMM: libc::c_int = 3;
const SONY_MDR_V2_UUIDS: [&str; 2] = [
    "956c7b26-d49a-4ba8-b03f-b17d393cb6e2",
    "956c7b26-b496-4447-ad7b-3a47900d8c86",
];
const SONY_MDR_V1_UUIDS: [&str; 2] = [
    "96cc203e-5068-46ad-b32d-e316f5e069ba",
    "96cc203e-50f8-4944-9c22-edcb48f6216f",
];
const GATT_BAT_LEVEL_UUID: &str = "00002a19-0000-1000-8000-00805f9b34fb";

#[repr(C)]
struct SockAddrRc {
    rc_family: libc::sa_family_t,
    rc_bdaddr: [u8; 6],
    rc_channel: u8,
}

#[repr(C)]
struct SockAddrL2 {
    l2_family: libc::sa_family_t,
    l2_psm: u16,
    l2_bdaddr: [u8; 6],
    l2_cid: u16,
    l2_bdaddr_type: u8,
}

struct BtFd(libc::c_int);

impl Drop for BtFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

struct SonyBatEntry {
    pct: Option<u8>,
    ch: u8,
    at: std::time::Instant,
    in_flight: bool,
}

static SONY_BAT_CACHE: OnceLock<std::sync::Mutex<HashMap<String, SonyBatEntry>>> = OnceLock::new();
static BT_TX: OnceLock<Sender<Msg>> = OnceLock::new();
static BT_OP_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn bt_clear_op() {
    BT_OP_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn sony_bat_cache() -> &'static std::sync::Mutex<HashMap<String, SonyBatEntry>> {
    SONY_BAT_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub fn bt_is_probing(path: &str) -> bool {
    let Some(mac) = bt_norm_mac(path) else { return false };
    sony_bat_cache()
        .lock()
        .ok()
        .and_then(|g| g.get(&mac).map(|e| e.in_flight && e.pct.is_none()))
        .unwrap_or(false)
}

fn strip_le_prefix(name: &str) -> Option<&str> {
    let t = name.trim();
    if t.len() > 3 {
        let b = t.as_bytes();
        if (b[0] == b'L' || b[0] == b'l')
            && (b[1] == b'E' || b[1] == b'e')
            && matches!(b[2], b'_' | b'-' | b' ')
        {
            let rest = t[3..].trim();
            if !rest.is_empty() {
                return Some(rest);
            }
        }
    }
    None
}

fn bt_mac_to_bdaddr(norm_mac: &str) -> Option<[u8; 6]> {
    if norm_mac.len() != 12 {
        return None;
    }
    let mut out = [0u8; 6];
    for i in 0..6 {
        let byte = u8::from_str_radix(&norm_mac[i * 2..i * 2 + 2], 16).ok()?;
        out[5 - i] = byte;
    }
    Some(out)
}

fn uuid_str_to_bytes(s: &str) -> Option<[u8; 16]> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn sdp_resolve_rfcomm_channel(bdaddr: [u8; 6], uuid: [u8; 16]) -> Option<u8> {
    let fd = unsafe {
        libc::socket(
            AF_BLUETOOTH,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            BTPROTO_L2CAP,
        )
    };
    if fd < 0 {
        return None;
    }
    let sock = BtFd(fd);
    let addr = SockAddrL2 {
        l2_family: AF_BLUETOOTH as libc::sa_family_t,
        l2_psm: 1u16.to_le(),
        l2_bdaddr: bdaddr,
        l2_cid: 0,
        l2_bdaddr_type: 0,
    };
    let r = unsafe {
        libc::connect(
            sock.0,
            &addr as *const SockAddrL2 as *const libc::sockaddr,
            std::mem::size_of::<SockAddrL2>() as libc::socklen_t,
        )
    };
    if r < 0 {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if err != libc::EINPROGRESS {
            return None;
        }
        let mut pfd = libc::pollfd {
            fd: sock.0,
            events: libc::POLLOUT,
            revents: 0,
        };
        if unsafe { libc::poll(&mut pfd, 1, 900) } <= 0 {
            return None;
        }
        let mut so_err: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let g = unsafe {
            libc::getsockopt(
                sock.0,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                &mut so_err as *mut _ as *mut libc::c_void,
                &mut len,
            )
        };
        if g < 0 || so_err != 0 {
            return None;
        }
    }

    let mut pdu = Vec::with_capacity(32);
    pdu.extend_from_slice(&[0x06, 0x00, 0x01, 0x00, 0x1B, 0x35, 0x11, 0x1C]);
    pdu.extend_from_slice(&uuid);
    pdu.extend_from_slice(&[0x04, 0x00, 0x35, 0x03, 0x09, 0x00, 0x04, 0x00]);
    if !bt_write_all(sock.0, &pdu) {
        return None;
    }

    let mut pfd = libc::pollfd {
        fd: sock.0,
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut pfd, 1, 900) } <= 0 {
        return None;
    }
    let mut resp = [0u8; 1024];
    let n = unsafe { libc::read(sock.0, resp.as_mut_ptr() as *mut libc::c_void, resp.len()) };
    if n < 12 {
        return None;
    }
    let slice = &resp[..n as usize];
    if slice[0] != 0x07 {
        return None;
    }
    for i in 7..slice.len().saturating_sub(4) {
        if slice[i] == 0x19 && slice[i + 1] == 0x00 && slice[i + 2] == 0x03 && slice[i + 3] == 0x08 {
            let ch = slice[i + 4];
            if (1..=30).contains(&ch) {
                return Some(ch);
            }
        }
    }
    None
}

fn mdr_pack(pkt_type: u8, seq: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut body = Vec::with_capacity(7 + payload.len());
    body.push(pkt_type);
    body.push(seq);
    body.extend_from_slice(&len.to_be_bytes());
    body.extend_from_slice(payload);
    let csum = body.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    body.push(csum);

    let mut frame = Vec::with_capacity(body.len() + 6);
    frame.push(0x3E);
    for b in body {
        if matches!(b, 0x3C..=0x3E) {
            frame.push(0x3D);
            frame.push(b - 0x10);
        } else {
            frame.push(b);
        }
    }
    frame.push(0x3C);
    frame
}

fn mdr_extract_frame(buf: &mut Vec<u8>) -> Option<(u8, u8, Vec<u8>)> {
    loop {
        let start = buf.iter().position(|&b| b == 0x3E)?;
        if start > 0 {
            buf.drain(..start);
        }
        let end = buf.iter().skip(1).position(|&b| b == 0x3C).map(|p| p + 1)?;
        let raw: Vec<u8> = buf.drain(..=end).collect();
        let inner = &raw[1..raw.len() - 1];
        let mut unesc = Vec::with_capacity(inner.len());
        let mut i = 0;
        let mut ok = true;
        while i < inner.len() {
            if inner[i] == 0x3D {
                if i + 1 >= inner.len() {
                    ok = false;
                    break;
                }
                unesc.push(inner[i + 1].wrapping_add(0x10));
                i += 2;
            } else {
                unesc.push(inner[i]);
                i += 1;
            }
        }
        if !ok || unesc.len() < 7 {
            continue;
        }
        let pkt_type = unesc[0];
        let seq = unesc[1];
        let plen = u32::from_be_bytes([unesc[2], unesc[3], unesc[4], unesc[5]]) as usize;
        if unesc.len() != 6 + plen + 1 {
            continue;
        }
        let calc = unesc[..6 + plen].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        if calc != unesc[6 + plen] {
            continue;
        }
        return Some((pkt_type, seq, unesc[6..6 + plen].to_vec()));
    }
}

fn rfcomm_connect(bdaddr: [u8; 6], channel: u8, timeout_ms: i32) -> Option<BtFd> {
    let fd = unsafe {
        libc::socket(
            AF_BLUETOOTH,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            BTPROTO_RFCOMM,
        )
    };
    if fd < 0 {
        return None;
    }
    let guard = BtFd(fd);
    let addr = SockAddrRc {
        rc_family: AF_BLUETOOTH as libc::sa_family_t,
        rc_bdaddr: bdaddr,
        rc_channel: channel,
    };
    let r = unsafe {
        libc::connect(
            guard.0,
            &addr as *const SockAddrRc as *const libc::sockaddr,
            std::mem::size_of::<SockAddrRc>() as libc::socklen_t,
        )
    };
    if r < 0 {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if err != libc::EINPROGRESS {
            return None;
        }
        let mut pfd = libc::pollfd {
            fd: guard.0,
            events: libc::POLLOUT,
            revents: 0,
        };
        if unsafe { libc::poll(&mut pfd, 1, timeout_ms) } <= 0 {
            return None;
        }
        let mut so_err: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let g = unsafe {
            libc::getsockopt(
                guard.0,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                &mut so_err as *mut _ as *mut libc::c_void,
                &mut len,
            )
        };
        if g < 0 || so_err != 0 {
            return None;
        }
    }
    Some(guard)
}

fn bt_write_all(fd: libc::c_int, data: &[u8]) -> bool {
    let mut off = 0;
    while off < data.len() {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        if unsafe { libc::poll(&mut pfd, 1, 500) } <= 0 {
            return false;
        }
        let n = unsafe {
            libc::write(
                fd,
                data[off..].as_ptr() as *const libc::c_void,
                data.len() - off,
            )
        };
        if n <= 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

fn mdr_parse_battery(payload: &[u8]) -> Option<u8> {
    if payload.len() < 3 {
        return None;
    }
    match payload[0] {
        0x23 | 0x25 | 0x11 | 0x13 => match payload[1] {
            0x00 | 0x01 | 0x08 | 0x0A => (payload[2] <= 100).then_some(payload[2]),
            0x02 | 0x0B if payload.len() >= 5 => {
                let l = (payload[2] > 0 && payload[2] <= 100).then_some(payload[2]);
                let r = (payload[4] > 0 && payload[4] <= 100).then_some(payload[4]);
                match (l, r) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                }
            }
            _ => None,
        },
        _ => None,
    }
}

fn mdr_exchange(
    fd: libc::c_int,
    rx: &mut Vec<u8>,
    tx_seq: &mut u8,
    pkt_type: u8,
    payload: &[u8],
    expect_cmd: Option<u8>,
    wait_ms_total: u64,
) -> (Option<u8>, bool) {
    let req = mdr_pack(pkt_type, *tx_seq, payload);
    if !bt_write_all(fd, &req) {
        return (None, false);
    }
    let mut got_ack = false;
    let mut got_expected = false;
    let mut tmp = [0u8; 256];
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms_total);
    while let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let w = rem.as_millis().clamp(1, wait_ms_total as u128) as i32;
        let pr = unsafe { libc::poll(&mut pfd, 1, w) };
        if pr <= 0 {
            break;
        }
        let n = unsafe { libc::read(fd, tmp.as_mut_ptr() as *mut libc::c_void, tmp.len()) };
        if n <= 0 {
            return (None, false);
        }
        rx.extend_from_slice(&tmp[..n as usize]);
        while let Some((rtype, rseq, rpay)) = mdr_extract_frame(rx) {
            if rtype == 0x01 {
                *tx_seq = rseq & 1;
                got_ack = true;
            } else if rtype == 0x0C || rtype == 0x0E {
                let ack = mdr_pack(0x01, 1u8.wrapping_sub(rseq & 1), &[]);
                let _ = bt_write_all(fd, &ack);
                if let Some(pct) = mdr_parse_battery(&rpay) {
                    return (Some(pct), true);
                }
                if let Some(exp) = expect_cmd {
                    if rpay.first().copied() == Some(exp) {
                        got_expected = true;
                    }
                }
            }
        }
        if got_ack && got_expected {
            break;
        }
    }
    if !got_ack {
        *tx_seq ^= 1;
    }
    (None, got_ack || got_expected)
}

fn sony_query_on_channel(bdaddr: [u8; 6], channel: u8, proto: u8) -> Option<u8> {
    let sock = rfcomm_connect(bdaddr, channel, 1200)?;
    let mut rx = Vec::with_capacity(512);
    let mut tx_seq = 0u8;

    let (early_bat, _) = mdr_exchange(sock.0, &mut rx, &mut tx_seq, 0x0C, &[0x00, 0x00], Some(0x01), 900);
    if early_bat.is_some() {
        return early_bat;
    }

    let queries: &[(u8, &[u8])] = if proto == 2 {
        &[
            (0x0C, &[0x22, 0x00]),
            (0x0C, &[0x22, 0x01]),
            (0x0C, &[0x22, 0x02]),
            (0x0E, &[0x22, 0x00]),
        ]
    } else {
        &[(0x0C, &[0x10, 0x00]), (0x0C, &[0x10, 0x01])]
    };

    for &(ptype, pay) in queries {
        let (bat, alive) = mdr_exchange(sock.0, &mut rx, &mut tx_seq, ptype, pay, None, 700);
        if bat.is_some() {
            return bat;
        }
        if !alive {
            break;
        }
    }
    None
}

fn sony_probe_once(bdaddr: [u8; 6], cached_ch: u8, uuid_s: &str, proto: u8) -> (Option<u8>, u8) {
    let mut channels = Vec::with_capacity(8);
    if cached_ch > 0 {
        channels.push(cached_ch);
    } else if let Some(ub) = uuid_str_to_bytes(uuid_s) {
        if let Some(sdp_ch) = sdp_resolve_rfcomm_channel(bdaddr, ub) {
            channels.push(sdp_ch);
        }
    }
    for &c in &[9u8, 18u8, 10u8, 21u8, 22u8, 8u8] {
        if !channels.contains(&c) {
            channels.push(c);
        }
    }
    for ch in channels {
        if let Some(pct) = sony_query_on_channel(bdaddr, ch, proto) {
            return (Some(pct), ch);
        }
    }
    (None, cached_ch)
}

/// Instant non-blocking cache lookup for Sony MDR v1/v2 battery.
/// Runs full SDP + RFCOMM handshake (with 1 automatic post-connect retry) on a background thread.
fn sony_mdr_battery(norm_mac: &str, proto: u8, uuid_str: &str) -> Option<u8> {
    if proto == 0 {
        return None;
    }
    let (prev_pct, cached_ch, should_spawn) = match sony_bat_cache().lock() {
        Ok(mut g) => {
            if let Some(e) = g.get_mut(norm_mac) {
                let ttl = if e.pct.is_some() { 45 } else { 5 };
                if e.in_flight || e.at.elapsed().as_secs() < ttl {
                    (e.pct, e.ch, false)
                } else {
                    e.in_flight = true;
                    (e.pct, e.ch, true)
                }
            } else {
                g.insert(
                    norm_mac.to_string(),
                    SonyBatEntry {
                        pct: None,
                        ch: 0,
                        at: std::time::Instant::now(),
                        in_flight: true,
                    },
                );
                (None, 0, true)
            }
        }
        Err(_) => return None,
    };

    if should_spawn {
        let mac_s = norm_mac.to_string();
        let uuid_s = uuid_str.to_string();
        let _ = std::thread::Builder::new()
            .name("sony-mdr".into())
            .spawn(move || {
                let mut found = None;
                let mut used_ch = cached_ch;
                if let Some(bdaddr) = bt_mac_to_bdaddr(&mac_s) {
                    let (p1, c1) = sony_probe_once(bdaddr, cached_ch, &uuid_s, proto);
                    found = p1;
                    used_ch = c1;
                    // Headphones often need ~1s right after Connect before RFCOMM MDR accepts
                    if found.is_none() {
                        std::thread::sleep(std::time::Duration::from_millis(1100));
                        let (p2, c2) = sony_probe_once(bdaddr, used_ch, &uuid_s, proto);
                        found = p2;
                        used_ch = c2;
                    }
                }
                if let Ok(mut g) = sony_bat_cache().lock() {
                    if let Some(e) = g.get_mut(&mac_s) {
                        e.pct = found.or(e.pct);
                        if used_ch > 0 {
                            e.ch = used_ch;
                        }
                        e.at = std::time::Instant::now();
                        e.in_flight = false;
                    }
                }
                if let Some(tx) = BT_TX.get() {
                    let _ = tx.send(Msg::Bt(query_bt()));
                }
            });
    }
    prev_pct
}

fn query_bt() -> BtState {
    let mut s = BtState::default();
    let Some(c) = system() else { return s };
    let Ok(p) = Proxy::new(&c, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager") else { return s };
    let Ok(m) = p.call_method("GetManagedObjects", &()) else { return s };
    let Ok(objs) = m.body().deserialize::<Objects>() else { return s };
    let b = |m: &HashMap<String, OwnedValue>, k: &str| matches!(m.get(k).map(|v| &**v), Some(Value::Bool(true)));
    let st = |m: &HashMap<String, OwnedValue>, k: &str| match m.get(k).map(|v| &**v) {
        Some(Value::Str(x)) => x.to_string(),
        _ => String::new(),
    };
    let (up_mac, up_name) = upower_bt_batteries(&c);
    let sys_mac = sysfs_bt_batteries();

    // Collect BLE GATT Battery Level (0x2A19) values already present in GetManagedObjects (0 extra D-Bus calls)
    let mut gatt_bat: HashMap<String, u8> = HashMap::new();
    for (path, ifs) in &objs {
        if let Some(ch) = ifs.get("org.bluez.GattCharacteristic1") {
            if st(ch, "UUID").eq_ignore_ascii_case(GATT_BAT_LEVEL_UUID) {
                if let Some(Value::Array(arr)) = ch.get("Value").map(|v| &**v) {
                    if let Some(Value::U8(pct)) = arr.inner().first() {
                        if *pct <= 100 {
                            if let Some(mac) = bt_norm_mac(path.as_str()) {
                                gatt_bat.insert(mac, *pct);
                            }
                        }
                    }
                }
            }
        }
    }

    // Track classic (non-LE) device names and any battery reported on LE companion entries
    let mut classic_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut le_bat_by_base: HashMap<String, u8> = HashMap::new();
    for (path, ifs) in &objs {
        if let Some(d) = ifs.get("org.bluez.Device1") {
            let raw_name = { let n = st(d, "Alias"); if n.is_empty() { st(d, "Name") } else { n } };
            if raw_name.is_empty() {
                continue;
            }
            if let Some(base) = strip_le_prefix(&raw_name) {
                let mac = bt_norm_mac(&st(d, "Address")).or_else(|| bt_norm_mac(path.as_str()));
                let bat = ifs
                    .get("org.bluez.Battery1")
                    .and_then(|bt| match bt.get("Percentage").map(|v| &**v) {
                        Some(Value::U8(x)) => Some(*x),
                        _ => None,
                    })
                    .or_else(|| mac.as_ref().and_then(|m| gatt_bat.get(m).copied()));
                if let Some(pct) = bat {
                    le_bat_by_base.insert(base.to_ascii_lowercase(), pct);
                }
            } else {
                classic_names.insert(raw_name.trim().to_ascii_lowercase());
            }
        }
    }

    for (path, ifs) in &objs {
        if let Some(a) = ifs.get("org.bluez.Adapter1") {
            if s.adapter.is_empty() {
                s.present = true;
                s.adapter = path.to_string();
                s.powered = b(a, "Powered");
                s.discovering = b(a, "Discovering");
            }
        }
        if let Some(d) = ifs.get("org.bluez.Device1") {
            let raw_name = { let n = st(d, "Alias"); if n.is_empty() { st(d, "Name") } else { n } };
            if raw_name.is_empty() {
                continue;
            }
            let connected = b(d, "Connected");
            let paired = b(d, "Paired");

            // Hide duplicate `LE_*` / `LE-*` BLE companion entries (e.g. `LE_WH-CH720N`) and unpaired LE beacons
            let name = if let Some(base) = strip_le_prefix(&raw_name) {
                let base_low = base.to_ascii_lowercase();
                if classic_names.contains(&base_low) || (!paired && !connected) {
                    continue;
                }
                base.to_string()
            } else {
                raw_name
            };

            let mac = bt_norm_mac(&st(d, "Address")).or_else(|| bt_norm_mac(path.as_str()));
            if !connected {
                if let (Some(m), Ok(mut g)) = (mac.as_deref(), sony_bat_cache().lock()) {
                    g.remove(m);
                }
            }
            let (sony_proto, sony_uuid): (u8, &'static str) = if connected {
                match d.get("UUIDs").map(|v| &**v) {
                    Some(Value::Array(arr)) => {
                        let mut found = (0u8, "");
                        for u in arr.inner() {
                            if let Value::Str(us) = u {
                                if let Some(&v2u) = SONY_MDR_V2_UUIDS.iter().find(|&&cand| us.eq_ignore_ascii_case(cand)) {
                                    found = (2, v2u);
                                    break;
                                }
                                if found.0 == 0 {
                                    if let Some(&v1u) = SONY_MDR_V1_UUIDS.iter().find(|&&cand| us.eq_ignore_ascii_case(cand)) {
                                        found = (1, v1u);
                                    }
                                }
                            }
                        }
                        found
                    }
                    _ => (0, ""),
                }
            } else {
                (0, "")
            };
            let bluez_bat = ifs.get("org.bluez.Battery1").and_then(|bt| match bt.get("Percentage").map(|v| &**v) {
                Some(Value::U8(x)) => Some(*x),
                _ => None,
            });
            let name_low = name.trim().to_ascii_lowercase();
            let battery = bluez_bat
                .or_else(|| mac.as_ref().and_then(|m| gatt_bat.get(m).copied()))
                .or_else(|| mac.as_ref().and_then(|m| up_mac.get(m).copied()))
                .or_else(|| mac.as_ref().and_then(|m| sys_mac.get(m).copied()))
                .or_else(|| {
                    if connected {
                        le_bat_by_base.get(&name_low).copied().or_else(|| up_name.get(&name_low).copied())
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    if connected && sony_proto > 0 {
                        mac.as_deref().and_then(|m| sony_mdr_battery(m, sony_proto, sony_uuid))
                    } else {
                        None
                    }
                });
            s.devices.push(BtDev { path: path.to_string(), name, icon: st(d, "Icon"), connected, paired, trusted: b(d, "Trusted"), battery });
        }
    }
    s.devices.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name)));
    s
}

pub fn refresh_bt(tx: Sender<Msg>) {
    let _ = BT_TX.set(tx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Bt(query_bt()));
    });
}

pub fn spawn_bt(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("bluez".into())
        .spawn(move || {
            let _ = BT_TX.set(tx.clone());
            let Some(c) = system() else { return };
            let _ = tx.send(Msg::Bt(query_bt()));
            let Ok(rule) = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.bluez").map(|r| r.build()) else { return };
            let Ok(it) = MessageIterator::for_match_rule(rule, &c, Some(64)) else { return };
            let mut last = std::time::Instant::now();
            for m in it {
                if m.is_err() {
                    continue;
                }
                // пачки сигналов при поиске устройств — не чаще раза в 300 мс
                if last.elapsed().as_millis() < 300 {
                    continue;
                }
                last = std::time::Instant::now();
                let _ = tx.send(Msg::Bt(query_bt()));
            }
        })
        .ok();
}

pub fn bt_power(adapter: &str, on: bool, tx: Sender<Msg>) {
    let a = adapter.to_string();
    std::thread::spawn(move || {
        if let Some(c) = SYS.get() {
            if let Ok(p) = Proxy::new(c, "org.bluez", a, "org.freedesktop.DBus.Properties") {
                let _ = p.call_method("Set", &("org.bluez.Adapter1", "Powered", Value::from(on)));
            }
        }
        let _ = tx.send(Msg::Bt(BtState { op: true, ..query_bt() }));
    });
}

/// короткая причина ошибки BlueZ: org.bluez.Error.AuthenticationFailed → «AuthenticationFailed»
fn bt_err(e: &zbus::Error) -> String {
    let t = match e {
        zbus::Error::MethodError(name, desc, _) => desc.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| name.rsplit('.').next().unwrap_or("").to_string()),
        x => x.to_string(),
    };
    t.chars().take(60).collect()
}

/// подключить или отключить. Новое устройство сначала сопрягается (Pair) и становится доверенным
/// (Trusted: потом подключается само, без вопросов), иначе Connect у новых наушников не выходит
pub fn bt_toggle_dev(d: BtDev, tx: Sender<Msg>, mut cur: BtState) {
    let _ = BT_TX.set(tx.clone());
    if cur.busy == d.path {
        return;
    }
    let gen = BT_OP_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    cur.busy = d.path.clone();
    cur.msg.clear();
    cur.op = true;
    let _ = tx.send(Msg::Bt(cur));

    // Hard 12-second watchdog so "wait..." can never get stuck for minutes
    let tx_wd = tx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(12));
        if BT_OP_GEN.load(std::sync::atomic::Ordering::Relaxed) == gen {
            BT_OP_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut s = query_bt();
            s.msg = "Timed out".into();
            s.op = true;
            let _ = tx_wd.send(Msg::Bt(s));
        }
    });

    std::thread::spawn(move || {
        if d.connected {
            if let (Some(m), Ok(mut g)) = (bt_norm_mac(&d.path), sony_bat_cache().lock()) {
                g.remove(&m);
            }
        }
        let mut msg = String::new();
        if let Some(c) = system() {
            let run = || -> Result<(), zbus::Error> {
                let dev = Proxy::new(&c, "org.bluez", d.path.as_str(), "org.bluez.Device1")?;
                if d.connected {
                    return dev.call_method("Disconnect", &()).map(|_| ());
                }
                if !d.paired {
                    dev.call_method("Pair", &())?;
                    let props = Proxy::new(&c, "org.bluez", d.path.as_str(), "org.freedesktop.DBus.Properties")?;
                    let _ = props.call_method("Set", &("org.bluez.Device1", "Trusted", Value::from(true)));
                }
                dev.call_method("Connect", &()).map(|_| ())
            };
            if let Err(e) = run() {
                msg = bt_err(&e);
            }
        }
        BT_OP_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut s = query_bt();
        s.msg = msg;
        s.op = true;
        let _ = tx.send(Msg::Bt(s));
    });
}

pub fn bt_scan(adapter: &str, tx: Sender<Msg>) {
    let a = adapter.to_string();
    std::thread::spawn(move || {
        let Some(c) = SYS.get() else { return };
        let Ok(p) = Proxy::new(c, "org.bluez", a, "org.bluez.Adapter1") else { return };
        let _ = p.call_method("StartDiscovery", &());
        let _ = tx.send(Msg::Bt(BtState { op: true, ..query_bt() }));
        std::thread::sleep(std::time::Duration::from_secs(12));
        let _ = p.call_method("StopDiscovery", &());
        let _ = tx.send(Msg::Bt(query_bt()));
    });
}

/// забыть сопряжённое устройство (Adapter1.RemoveDevice): потом его можно сопрячь заново
pub fn bt_forget(adapter: &str, path: &str, tx: Sender<Msg>, mut cur: BtState) {
    cur.busy = path.to_string();
    cur.msg.clear();
    cur.op = true;
    let _ = tx.send(Msg::Bt(cur));
    let (a, d) = (adapter.to_string(), path.to_string());
    std::thread::spawn(move || {
        let mut msg = String::new();
        if let Some(c) = SYS.get() {
            let run = || -> Result<(), zbus::Error> {
                let p = Proxy::new(c, "org.bluez", a.as_str(), "org.bluez.Adapter1")?;
                let dev = zbus::zvariant::ObjectPath::try_from(d.as_str()).map_err(zbus::Error::from)?;
                p.call_method("RemoveDevice", &(dev,)).map(|_| ())
            };
            if let Err(e) = run() {
                msg = bt_err(&e);
            }
        }
        let mut s = query_bt();
        s.msg = msg;
        s.op = true;
        let _ = tx.send(Msg::Bt(s));
    });
}

/// переподключить сопряжённые доверенные устройства (наушники, клавиатуры…) по одному: когда
/// bluetooth включился. Выключенное устройство просто не ответит — это не ошибка, её не показываем
pub fn bt_reconnect(paths: Vec<String>, tx: Sender<Msg>) {
    if paths.is_empty() {
        return;
    }
    std::thread::Builder::new()
        .name("bt-reconnect".into())
        .spawn(move || {
            let Some(c) = SYS.get() else { return };
            for p in &paths {
                if let Ok(dev) = Proxy::new(c, "org.bluez", p.as_str(), "org.bluez.Device1") {
                    let _ = dev.call_method("Connect", &());
                }
            }
            let _ = tx.send(Msg::Bt(query_bt()));
        })
        .ok();
}
