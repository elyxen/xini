// Daily focused-app screen time tracker for the Sidebar "App Usage" module.
// Tracks the focused Niri window at 1 Hz (skipping lock screen), rolls over at midnight,
// and saves lazily to ~/.local/state/yami/app-usage.json.

use crate::clock::local_now;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct UsageDisk {
    day: String,
    total_secs: u64,
    apps: BTreeMap<String, u64>,
}

struct UsageStore {
    disk: UsageDisk,
    active_app: String,
    dirty_ticks: u32,
}

#[derive(Clone, Default)]
pub struct UsageSnapshot {
    pub total_secs: u64,
    pub active_app: String,
    pub top: Vec<(String, u64)>,
}

static STORE: OnceLock<Mutex<UsageStore>> = OnceLock::new();

fn today_key() -> String {
    let tm = local_now();
    format!("{:04}-{:02}-{:02}", tm.year, tm.mon, tm.day)
}

fn data_path() -> PathBuf {
    yami_px::paths::state_dir().join("app-usage.json")
}

fn load_disk() -> UsageDisk {
    let today = today_key();
    let p = data_path();
    if let Ok(txt) = std::fs::read_to_string(&p) {
        if let Ok(d) = serde_json::from_str::<UsageDisk>(&txt) {
            if d.day == today {
                return d;
            }
        }
    }
    UsageDisk {
        day: today,
        total_secs: 0,
        apps: BTreeMap::new(),
    }
}

fn save_disk(d: &UsageDisk) {
    let p = data_path();
    let tmp = p.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_string(d) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

fn store() -> &'static Mutex<UsageStore> {
    STORE.get_or_init(|| {
        Mutex::new(UsageStore {
            disk: load_disk(),
            active_app: String::new(),
            dirty_ticks: 0,
        })
    })
}

fn normalize_id(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    s.chars().take(64).collect()
}

pub fn tick(focused: Option<&str>) {
    let Ok(mut st) = store().lock() else { return };
    let today = today_key();
    if st.disk.day != today {
        st.disk.day = today;
        st.disk.total_secs = 0;
        st.disk.apps.clear();
        st.dirty_ticks = 30;
    }
    let id = focused.map(normalize_id).unwrap_or_default();
    st.active_app = id.clone();
    if !id.is_empty() {
        st.disk.total_secs = st.disk.total_secs.saturating_add(1);
        *st.disk.apps.entry(id).or_insert(0) += 1;
        st.dirty_ticks += 1;
    }
    if st.dirty_ticks >= 30 {
        save_disk(&st.disk);
        st.dirty_ticks = 0;
    }
}

pub fn reset() {
    let Ok(mut st) = store().lock() else { return };
    st.disk.day = today_key();
    st.disk.total_secs = 0;
    st.disk.apps.clear();
    st.dirty_ticks = 0;
    save_disk(&st.disk);
}

pub fn snapshot(limit: usize) -> UsageSnapshot {
    let Ok(st) = store().lock() else {
        return UsageSnapshot::default();
    };
    let mut list: Vec<(String, u64)> = st
        .disk
        .apps
        .iter()
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.truncate(limit);
    UsageSnapshot {
        total_secs: st.disk.total_secs,
        active_app: st.active_app.clone(),
        top: list,
    }
}

pub fn pretty_name(app_id: &str) -> String {
    let base = app_id.rsplit('.').next().unwrap_or(app_id).trim();
    let base = base.strip_suffix("-desktop").unwrap_or(base);
    let base = base.strip_suffix(".desktop").unwrap_or(base);
    let mut chars = base.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "App".to_string(),
    }
}

pub fn fmt_dur(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m:02}m")
        }
    }
}
