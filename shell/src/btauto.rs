// Automatic zero-idle-CPU Bluetooth audio setup & startup auto-reconnect for yami-shell.
// Runs once on a short-lived background thread at shell startup, then exits completely:
// 1. Ensures WirePlumber 0.5+ HQ Bluetooth config (~/.config/wireplumber/wireplumber.conf.d/51-yami-bt-hq.conf)
//    with LDAC HQ / aptX / SBC-XQ / AAC VBR 5, hardware volume, A2DP auto-connect, and no forced HFP downgrade.
// 2. Disables Wi-Fi power-save on active wireless connections to prevent Realtek/combo-chip BT audio stutter.
// 3. Auto-trusts all paired Bluetooth audio devices (so turning headphones ON always reconnects automatically)
//    and connects any powered-on paired audio device at startup.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static STARTED: AtomicBool = AtomicBool::new(false);

const WP_BT_HQ_CONF: &str = r#"# Managed by yami-shell (btauto.rs) — high-quality Bluetooth audio + auto-connect
monitor.bluez.properties = {
  bluez5.roles = [ a2dp_sink a2dp_source hfp_hf hsp_hs ]
  bluez5.codecs = [ ldac aptx_hd aptx sbc_xq aac sbc ]
  bluez5.enable-sbc-xq = true
  bluez5.enable-msbc = true
  bluez5.enable-hw-volume = true
  bluez5.hfphsp-backend = "native"
}

wireplumber.settings = {
  bluetooth.autoswitch-to-headset-profile = false
}

monitor.bluez.rules = [
  {
    matches = [
      { device.name = "~bluez_card.*" }
    ]
    actions = {
      update-props = {
        bluez5.auto-connect = [ a2dp_sink ]
        bluez5.a2dp.ldac.quality = "hq"
        bluez5.a2dp.aac.bitratemode = 5
      }
    }
  }
]
"#;

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn ensure_wireplumber_hq_conf() -> bool {
    let Some(home) = home_dir() else { return false };
    let dir = home.join(".config/wireplumber/wireplumber.conf.d");
    if fs::create_dir_all(&dir).is_err() {
        return false;
    }
    // Remove older device-specific file if user created one manually so rules do not conflict
    let legacy = dir.join("51-wh-ch720n-hq.conf");
    if legacy.exists() {
        let _ = fs::remove_file(&legacy);
    }
    let path = dir.join("51-yami-bt-hq.conf");
    if let Ok(existing) = fs::read_to_string(&path) {
        if existing == WP_BT_HQ_CONF {
            return false;
        }
    }
    if fs::write(&path, WP_BT_HQ_CONF).is_ok() {
        let _ = Command::new("systemctl")
            .args(["--user", "restart", "wireplumber"])
            .status();
        return true;
    }
    false
}

fn disable_wifi_powersave() {
    let Ok(out) = Command::new("nmcli")
        .args(["-t", "-f", "NAME,TYPE", "connection", "show", "--active"])
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let Some((name, kind)) = line.rsplit_once(':') else {
            continue;
        };
        if kind.trim() != "802-11-wireless" || name.trim().is_empty() {
            continue;
        }
        let cur = Command::new("nmcli")
            .args(["-g", "802-11-wireless.powersave", "connection", "show", name])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if cur != "2" && cur != "disable" {
            let _ = Command::new("nmcli")
                .args(["connection", "modify", name, "802-11-wireless.powersave", "2"])
                .status();
        }
    }
}

fn is_audio_device_info(info: &str) -> bool {
    let low = info.to_ascii_lowercase();
    low.contains("icon: audio-")
        || low.contains("0000110b-")
        || low.contains("audio sink")
        || low.contains("headset")
        || low.contains("headphone")
}

fn auto_trust_and_connect_audio() {
    let Ok(out) = Command::new("bluetoothctl")
        .args(["devices", "Paired"])
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let list = String::from_utf8_lossy(&out.stdout);
    let mut to_connect: Vec<String> = Vec::new();

    for line in list.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("Device") {
            continue;
        }
        let Some(mac) = parts.next() else { continue };
        if mac.len() != 17 || mac.matches(':').count() != 5 {
            continue;
        }
        let Ok(info_out) = Command::new("bluetoothctl").args(["info", mac]).output() else {
            continue;
        };
        let info = String::from_utf8_lossy(&info_out.stdout);
        if !is_audio_device_info(&info) {
            continue;
        }
        if info.contains("Trusted: no") {
            let _ = Command::new("bluetoothctl").args(["trust", mac]).status();
        }
        if info.contains("Connected: no") {
            to_connect.push(mac.to_string());
        }
    }

    if to_connect.is_empty() {
        return;
    }

    // Give bluetoothd + WirePlumber a moment to settle on cold login before connecting
    std::thread::sleep(Duration::from_millis(1500));

    for mac in to_connect {
        for attempt in 0..2 {
            let ok = Command::new("timeout")
                .args(["6", "bluetoothctl", "connect", &mac])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                break;
            }
            if attempt == 0 {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

/// Called once at `yami-shell` startup. Performs all setup off the main thread and exits.
pub fn init_startup() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("yami-bt-startup".into())
        .spawn(|| {
            ensure_wireplumber_hq_conf();
            disable_wifi_powersave();
            auto_trust_and_connect_audio();
        });
}

/// On-demand reconnect triggered via IPC (`yami-shell msg bt-reconnect`).
pub fn reconnect_async() {
    let _ = std::thread::Builder::new()
        .name("yami-bt-reconnect".into())
        .spawn(|| {
            auto_trust_and_connect_audio();
        });
}
