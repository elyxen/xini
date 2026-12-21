// 1-click 4-preset DNS switcher (Auto / Cloudflare / Google / AdGuard) with live nmcli +
// resolvectl switching, opportunistic DNS-over-TLS, and zero idle CPU / background polling.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct DnsState {
    pub active: String,
    pub iface: String,
    pub conn: String,
    pub busy: bool,
    pub err: String,
}

impl Default for DnsState {
    fn default() -> Self {
        Self {
            active: "auto".into(),
            iface: String::new(),
            conn: String::new(),
            busy: false,
            err: String::new(),
        }
    }
}

struct Preset {
    id: &'static str,
    v4: &'static [&'static str],
    v6: &'static [&'static str],
}

const PRESETS: &[Preset] = &[
    Preset {
        id: "auto",
        v4: &[],
        v6: &[],
    },
    Preset {
        id: "cloudflare",
        v4: &["1.1.1.1", "1.0.0.1"],
        v6: &["2606:4700:4700::1111", "2606:4700:4700::1001"],
    },
    Preset {
        id: "google",
        v4: &["8.8.8.8", "8.8.4.4"],
        v6: &["2001:4860:4860::8888", "2001:4860:4860::8844"],
    },
    Preset {
        id: "adguard",
        v4: &["94.140.14.14", "94.140.15.15"],
        v6: &["2a10:50c0::ad1:ff", "2a10:50c0::ad2:ff"],
    },
];

static STATE: OnceLock<Mutex<DnsState>> = OnceLock::new();
static DIRTY: AtomicBool = AtomicBool::new(false);
static REFRESHING: AtomicBool = AtomicBool::new(false);

fn state_mtx() -> &'static Mutex<DnsState> {
    STATE.get_or_init(|| Mutex::new(DnsState::default()))
}

pub fn snapshot() -> DnsState {
    state_mtx().lock().unwrap().clone()
}

pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::AcqRel)
}

fn active_link() -> Option<(String, String)> {
    let out = Command::new("nmcli")
        .args(["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev", "status"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fallback: Option<(String, String)> = None;
    for line in text.lines() {
        let mut parts = line.splitn(4, ':');
        let dev = parts.next().unwrap_or("").trim();
        let kind = parts.next().unwrap_or("").trim();
        let st = parts.next().unwrap_or("").trim();
        let conn = parts.next().unwrap_or("").trim();
        if st != "connected" || dev.is_empty() || conn.is_empty() || conn == "--" {
            continue;
        }
        if kind == "wifi" || kind == "ethernet" {
            return Some((dev.to_string(), conn.to_string()));
        }
        if fallback.is_none() && kind != "loopback" && kind != "bridge" && kind != "tun" {
            fallback = Some((dev.to_string(), conn.to_string()));
        }
    }
    fallback
}

fn detect_preset(iface: &str) -> String {
    let out = Command::new("resolvectl").args(["dns", iface]).output();
    let Ok(out) = out else { return "auto".into() };
    let txt = String::from_utf8_lossy(&out.stdout);
    if txt.contains("1.1.1.1") || txt.contains("1.0.0.1") {
        "cloudflare".into()
    } else if txt.contains("8.8.8.8") || txt.contains("8.8.4.4") {
        "google".into()
    } else if txt.contains("94.140.14.14") || txt.contains("94.140.15.15") {
        "adguard".into()
    } else {
        "auto".into()
    }
}

/// On-demand refresh called ONLY when the sidebar opens (no background polling).
pub fn refresh_async() {
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("yami-dns-read".into())
        .spawn(|| {
            if let Some((iface, conn)) = active_link() {
                let active = detect_preset(&iface);
                let mut g = state_mtx().lock().unwrap();
                if !g.busy {
                    g.active = active;
                    g.iface = iface;
                    g.conn = conn;
                    g.err.clear();
                    DIRTY.store(true, Ordering::Release);
                }
            } else {
                let mut g = state_mtx().lock().unwrap();
                if !g.busy {
                    g.iface.clear();
                    g.conn.clear();
                    DIRTY.store(true, Ordering::Release);
                }
            }
            REFRESHING.store(false, Ordering::Release);
        });
}

fn run_ok(bin: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("{bin}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("{bin} exited {}", out.status)
        } else {
            err
        })
    }
}

/// Apply a DNS preset live (~50ms, zero Wi-Fi disconnect) and persist via NetworkManager.
pub fn apply_async(preset_id: &'static str) {
    let Some(preset) = PRESETS.iter().find(|p| p.id == preset_id) else {
        return;
    };
    {
        let mut g = state_mtx().lock().unwrap();
        g.active = preset.id.to_string();
        g.busy = true;
        g.err.clear();
        DIRTY.store(true, Ordering::Release);
    }

    let _ = std::thread::Builder::new()
        .name("yami-dns-apply".into())
        .spawn(move || {
            let Some((iface, conn)) = active_link() else {
                let mut g = state_mtx().lock().unwrap();
                g.busy = false;
                g.err = "No active network".into();
                DIRTY.store(true, Ordering::Release);
                return;
            };

            let res: Result<(), String> = if preset.id == "auto" {
                let _ = run_ok(
                    "nmcli",
                    &[
                        "connection",
                        "modify",
                        &conn,
                        "ipv4.ignore-auto-dns",
                        "no",
                        "ipv4.dns",
                        "",
                        "ipv6.ignore-auto-dns",
                        "no",
                        "ipv6.dns",
                        "",
                        "connection.dns-over-tls",
                        "-1",
                    ],
                );
                let r = run_ok("resolvectl", &["revert", &iface]);
                let _ = run_ok("resolvectl", &["flush-caches"]);
                r
            } else {
                let v4_join = preset.v4.join(" ");
                let v6_join = preset.v6.join(" ");
                let _ = run_ok(
                    "nmcli",
                    &[
                        "connection",
                        "modify",
                        &conn,
                        "ipv4.ignore-auto-dns",
                        "yes",
                        "ipv4.dns",
                        &v4_join,
                        "ipv6.ignore-auto-dns",
                        "yes",
                        "ipv6.dns",
                        &v6_join,
                        "connection.dns-over-tls",
                        "1",
                    ],
                );
                let mut dns_args: Vec<&str> = Vec::with_capacity(2 + preset.v4.len() + preset.v6.len());
                dns_args.push("dns");
                dns_args.push(&iface);
                dns_args.extend_from_slice(preset.v4);
                dns_args.extend_from_slice(preset.v6);
                let r = run_ok("resolvectl", &dns_args)
                    .and_then(|_| run_ok("resolvectl", &["domain", &iface, "~."]))
                    .and_then(|_| run_ok("resolvectl", &["dnsovertls", &iface, "opportunistic"]));
                let _ = run_ok("resolvectl", &["flush-caches"]);
                r
            };

            let detected = detect_preset(&iface);
            let mut g = state_mtx().lock().unwrap();
            g.iface = iface;
            g.conn = conn;
            g.busy = false;
            match res {
                Ok(()) => {
                    g.active = detected;
                    g.err.clear();
                }
                Err(e) => {
                    g.active = detected;
                    g.err = e;
                }
            }
            DIRTY.store(true, Ordering::Release);
        });
}
