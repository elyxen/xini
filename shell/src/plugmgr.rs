// External plugin manager: scans ~/.config/yami/plugins/<id>/plugin.json,
// maintains the live theme contract (~/.cache/yami/theme.json), manages autostart daemons,
// dual-binary settings studios, plugins.kdl hotkeys, and Settings -> Desktop -> Plugins.

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::title;
use crate::ui::{Act, Tone, Ui};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub kind: String,
    pub exec: String,
    pub args: Vec<String>,
    pub settings_exec: String,
    pub settings_args: Vec<String>,
    pub icon: String,
    pub hotkey: String,
    pub settings_hotkey: String,
    pub autostart: bool,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct PluginEntry {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    pub resolved_exec: Option<PathBuf>,
    pub resolved_settings_exec: Option<PathBuf>,
}

#[derive(Default)]
pub struct PlugMgr {
    pub list: Vec<PluginEntry>,
    daemons: HashMap<String, Child>,
}

impl Drop for PlugMgr {
    fn drop(&mut self) {
        for (_, mut child) in self.daemons.drain() {
            unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM) };
            let _ = child.try_wait();
        }
    }
}

pub fn theme_contract_path() -> PathBuf {
    yami_px::paths::cache_dir().join("yami").join("theme.json")
}

pub fn write_theme_contract(s: &crate::config::Settings, t: &crate::theme::Theme) {
    let v = serde_json::json!({
        "version": 1,
        "light": t.light,
        "palette": s.palette,
        "accent": t.red.hex_str(),
        "deep": t.blood.hex_str(),
        "bright": t.ember.hex_str(),
        "bg": t.bg.hex_str(),
        "panel": t.panel.hex_str(),
        "surface": t.surface.hex_str(),
        "surfaceHi": t.surface_hi.hex_str(),
        "border": t.border.hex_str(),
        "text": t.text.hex_str(),
        "textDim": t.text_dim.hex_str(),
        "textFaint": t.text_faint.hex_str(),
        "textHi": t.text_hi.hex_str(),
        "ok": t.ok.hex_str(),
        "warn": t.warn.hex_str(),
        "corners": s.corners,
        "radius": s.radius,
        "ipcSock": crate::ipc::path().to_string_lossy(),
    });
    let body = serde_json::to_string_pretty(&v).unwrap_or_default() + "\n";
    let p = theme_contract_path();
    if std::fs::read_to_string(&p).ok().as_deref() != Some(body.as_str()) {
        if let Some(par) = p.parent() {
            let _ = std::fs::create_dir_all(par);
        }
        let _ = crate::config::write_atomic(&p, &body);
    }
}

fn is_exec(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
}

fn resolve_exec(dir: &Path, raw: &str) -> Option<PathBuf> {
    let exec = raw.trim();
    if exec.is_empty() {
        return None;
    }
    if Path::new(exec).components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let local_cand = if exec.starts_with('/') { PathBuf::from(exec) } else { dir.join(exec) };
    if is_exec(&local_cand) {
        return Some(local_cand);
    }
    if !exec.contains('/') {
        let bin_cand = yami_px::paths::home().join(".local/bin").join(exec);
        if is_exec(&bin_cand) {
            return Some(bin_cand);
        }
        return yami_px::paths::find_exe(exec);
    }
    None
}

fn apply_plugin_env(cmd: &mut Command, entry: &PluginEntry, t: &crate::theme::Theme) {
    cmd.env("YAMI_IPC_SOCK", crate::ipc::path())
        .env("YAMI_THEME_JSON", theme_contract_path())
        .env("YAMI_PLUGIN_DIR", &entry.dir)
        .env("YAMI_PLUGIN_ID", &entry.id)
        .env("YAMI_LIGHT", if t.light { "1" } else { "0" })
        .env("YAMI_ACCENT", t.red.hex_str());
    for (k, v) in &entry.manifest.env {
        if !k.is_empty() && !k.contains('=') && !k.contains('\0') {
            cmd.env(k, v);
        }
    }
}

/// Returns `(id, title, hotkey, is_settings)` for every enabled plugin binding.
pub fn enabled_hotkeys(set: &crate::config::Settings) -> Vec<(String, String, String, bool)> {
    if set.plugins_enabled.is_empty() {
        return Vec::new();
    }
    let mut pm = PlugMgr::default();
    pm.reload();
    let mut out = Vec::new();
    for e in std::mem::take(&mut pm.list) {
        if !set.plugins_enabled.iter().any(|x| x == &e.id) {
            continue;
        }
        let hk = e.manifest.hotkey.trim();
        if e.resolved_exec.is_some() && !hk.is_empty() {
            out.push((e.id.clone(), e.manifest.name.clone(), hk.to_string(), false));
        }
        let shk = e.manifest.settings_hotkey.trim();
        if e.resolved_settings_exec.is_some() && !shk.is_empty() {
            out.push((
                e.id.clone(),
                format!("{} Settings", e.manifest.name),
                shk.to_string(),
                true,
            ));
        }
    }
    out
}

pub fn write_plugins_kdl(set: &crate::config::Settings) {
    let dir = crate::dirs::niri_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("plugins.kdl");
    let binds = enabled_hotkeys(set);
    let mut lines = vec![
        "// yami: enabled plugin keybindings (managed by yami-shell, do not edit).".to_string(),
    ];
    let mut used: Vec<String> = Vec::new();
    let mut active: Vec<String> = Vec::new();
    for (id, name, key, is_settings) in binds {
        if !crate::keys::key_ok(&key)
            || !crate::plugins::name_ok(&id)
            || used.iter().any(|u| crate::keys::same_key(u, &key))
        {
            continue;
        }
        used.push(key.clone());
        let title = crate::keys::kdl_str(&name);
        let pid = crate::keys::kdl_str(&id);
        if is_settings {
            active.push(format!(
                "    {key} repeat=false hotkey-overlay-title={title} {{ spawn \"yami-shell\" \"msg\" \"plugin\" {pid} \"settings\"; }}"
            ));
        } else {
            active.push(format!(
                "    {key} repeat=false hotkey-overlay-title={title} {{ spawn \"yami-shell\" \"msg\" \"plugin\" {pid}; }}"
            ));
        }
    }
    if !active.is_empty() {
        lines.push("binds {".to_string());
        lines.extend(active);
        lines.push("}".to_string());
    }
    let text = lines.join("\n") + "\n";
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let _ = crate::config::write_atomic(&path, &text);
    }
}

impl PlugMgr {
    pub fn is_daemon_running(&self, id: &str) -> bool {
        self.daemons.contains_key(id)
    }

    pub fn reload(&mut self) {
        let root = crate::dirs::plugins_dir();
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&root) else {
            self.list = out;
            return;
        };
        for ent in rd.flatten() {
            let dir = ent.path();
            if !dir.is_dir() {
                continue;
            }
            let Some(folder) = ent.file_name().to_str().map(str::to_string) else { continue };
            if !crate::plugins::name_ok(&folder) {
                continue;
            }
            let mp = dir.join("plugin.json");
            let Ok(raw) = std::fs::read_to_string(&mp) else { continue };
            let Ok(mut m) = serde_json::from_str::<PluginManifest>(&raw) else { continue };
            let id = if crate::plugins::name_ok(&m.id) { m.id.clone() } else { folder };
            m.id = id.clone();
            if m.name.trim().is_empty() {
                m.name = id.clone();
            }
            if m.kind.trim().is_empty() {
                m.kind = "tool".into();
            }
            if m.icon.trim().is_empty() || crate::gfx::icon7(&m.icon).is_none() {
                m.icon = "bolt".into();
            }
            let resolved_exec = resolve_exec(&dir, &m.exec);
            let resolved_settings_exec = resolve_exec(&dir, &m.settings_exec);
            out.push(PluginEntry {
                id,
                dir,
                manifest: m,
                resolved_exec,
                resolved_settings_exec,
            });
        }
        out.sort_by(|a, b| a.manifest.name.to_lowercase().cmp(&b.manifest.name.to_lowercase()));
        self.list = out;
    }

    pub fn sync_daemons(&mut self, enabled: &[String], t: &crate::theme::Theme) {
        self.daemons.retain(|_, ch| matches!(ch.try_wait(), Ok(None)));
        let want: Vec<PluginEntry> = self
            .list
            .iter()
            .filter(|e| e.manifest.autostart && enabled.iter().any(|x| x == &e.id))
            .cloned()
            .collect();
        let gone: Vec<String> = self
            .daemons
            .keys()
            .filter(|id| !want.iter().any(|e| &e.id == *id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(mut ch) = self.daemons.remove(&id) {
                unsafe { libc::kill(-(ch.id() as i32), libc::SIGTERM) };
                let _ = ch.try_wait();
            }
        }
        for e in want {
            if self.daemons.contains_key(&e.id) {
                continue;
            }
            let Some(exe) = &e.resolved_exec else { continue };
            let mut cmd = Command::new(exe);
            cmd.args(&e.manifest.args)
                .current_dir(&e.dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0);
            apply_plugin_env(&mut cmd, &e, t);
            crate::proc::owned(&mut cmd);
            if let Ok(ch) = cmd.spawn() {
                self.daemons.insert(e.id.clone(), ch);
            }
        }
    }
}

impl App {
    pub fn launch_plugin(&mut self, id: &str) {
        if !self.st.plugmgr.list.iter().any(|e| e.id == id) {
            self.st.plugmgr.reload();
        }
        let Some(entry) = self.st.plugmgr.list.iter().find(|e| e.id == id).cloned() else {
            self.toast_note("плагин не найден", id);
            return;
        };
        if !self.st.set.plugins_enabled.iter().any(|x| x == id) {
            self.toast_note("плагин выключен", "включи его в Настройки → Рабочий стол → Плагины");
            return;
        }
        let Some(exe) = &entry.resolved_exec else {
            self.toast_note("файл плагина не найден", &entry.manifest.exec);
            return;
        };
        write_theme_contract(&self.st.set, &self.st.t);
        if entry.manifest.autostart {
            self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
            return;
        }
        if entry.manifest.kind == "overlay" {
            self.close_all();
        }
        let mut cmd = Command::new("setsid");
        cmd.arg("-f")
            .arg(exe)
            .args(&entry.manifest.args)
            .current_dir(&entry.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_plugin_env(&mut cmd, &entry, &self.st.t);
        let _ = cmd.status();
    }

    pub fn launch_plugin_settings(&mut self, id: &str) {
        if !self.st.plugmgr.list.iter().any(|e| e.id == id) {
            self.st.plugmgr.reload();
        }
        let Some(entry) = self.st.plugmgr.list.iter().find(|e| e.id == id).cloned() else {
            self.toast_note("плагин не найден", id);
            return;
        };
        if !self.st.set.plugins_enabled.iter().any(|x| x == id) {
            self.toast_note("плагин выключен", "включи его в Настройки → Рабочий стол → Плагины");
            return;
        }
        let Some(exe) = &entry.resolved_settings_exec else {
            self.toast_note("файл плагина не найден", &entry.manifest.settings_exec);
            return;
        };
        write_theme_contract(&self.st.set, &self.st.t);
        if entry.manifest.autostart {
            self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
        }
        let mut cmd = Command::new("setsid");
        cmd.arg("-f")
            .arg(exe)
            .args(&entry.manifest.settings_args)
            .current_dir(&entry.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_plugin_env(&mut cmd, &entry, &self.st.t);
        let _ = cmd.status();
    }

    pub fn plugmgr_click(&mut self, a: &Act) -> bool {
        match a {
            Act::SPlugToggle(id) => {
                if let Some(pos) = self.st.set.plugins_enabled.iter().position(|x| x == id) {
                    self.st.set.plugins_enabled.remove(pos);
                } else {
                    self.st.set.plugins_enabled.push(id.clone());
                }
                self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
                crate::plugmgr::write_plugins_kdl(&self.st.set);
                self.save_now();
                self.dirty(&SKind::Modal);
                true
            }
            Act::SPlugRun(id) => {
                self.launch_plugin(id);
                true
            }
            Act::SPlugSettings(id) => {
                self.launch_plugin_settings(id);
                true
            }
            Act::SCycle("plugins_reload") => {
                self.st.plugmgr.reload();
                self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
                crate::plugmgr::write_plugins_kdl(&self.st.set);
                self.dirty(&SKind::Modal);
                true
            }
            Act::SCycle("plugins_dir") => {
                let d = crate::dirs::plugins_dir();
                let _ = std::fs::create_dir_all(&d);
                App::open_dir(d.to_string_lossy().into_owned());
                true
            }
            _ => false,
        }
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut rx = b.right();
    let rel_w = ui.w(PX, "обновить") + 32;
    rx -= rel_w;
    ui.button(R::new(rx, b.y - 3, rel_w, 22), "обновить", "reboot", Tone::Ghost, false, true, Act::SCycle("plugins_reload"));
    rx -= 6;
    let dir_w = ui.w(PX, "открыть папку") + 32;
    rx -= dir_w;
    ui.button(R::new(rx, b.y - 3, dir_w, 22), "открыть папку", "folder", Tone::Ghost, false, true, Act::SCycle("plugins_dir"));

    let mut y = title(ui, b.x, b.y, (rx - b.x - 8).max(80), "плагины");
    ui.text_in(PX, R::new(b.x, y, b.w, 18), "~/.config/yami/plugins  ·  ~/.cache/yami/theme.json", t.text_faint);
    y += 26;

    if st.plugmgr.list.is_empty() {
        let card = R::new(b.x, y + 4, b.w, 128);
        ui.cv.pxbox(card, &BoxStyle::new(t.surface, t.border));
        ui.cv.icon("bolt", card.x + card.w / 2 - 7, card.y + 26, 2, t.text_faint);
        ui.text_center(PX, R::new(card.x + 12, card.y + 54, card.w - 24, 22), "плагинов пока нет", t.text_dim);
        ui.text_center(PX, R::new(card.x + 12, card.y + 80, card.w - 24, 20), "положи plugin.json в ~/.config/yami/plugins/<имя>/", t.text_faint);
        return;
    }

    for entry in &st.plugmgr.list {
        let m = &entry.manifest;
        let enabled = st.set.plugins_enabled.iter().any(|x| x == &entry.id);
        let has_bin = entry.resolved_exec.is_some();
        let has_studio = entry.resolved_settings_exec.is_some();
        let live = m.autostart && st.plugmgr.is_daemon_running(&entry.id);
        let card = R::new(b.x, y, b.w, 78);
        ui.cv.pxbox(card, &BoxStyle::new(t.surface, if enabled { t.red } else { t.border }));

        // Left icon well
        let ic_box = R::new(card.x + 12, card.y + 22, 34, 34);
        ui.cv.pxbox(ic_box, &BoxStyle::new(t.code_bg, if live { t.ok } else if enabled { t.red } else { t.border }));
        ui.cv.icon_in(&m.icon, ic_box, 2, if live { t.ok } else if enabled { t.red } else { t.text_dim });

        // Right buttons: On/Off + Studio (if settingsExec) + Run (if not autostart)
        let mut right_x = card.right() - 12;
        let tog_w = 64;
        right_x -= tog_w;
        ui.button(
            R::new(right_x, card.y + 25, tog_w, 28),
            if enabled { "вкл" } else { "выкл" },
            "",
            if enabled { Tone::Primary } else { Tone::Plain },
            enabled,
            true,
            Act::SPlugToggle(entry.id.clone()),
        );

        if has_studio {
            let st_w = ui.w(PX, "студия") + 28;
            right_x -= 8 + st_w;
            ui.button(
                R::new(right_x, card.y + 25, st_w, 28),
                "студия",
                "gear",
                Tone::Plain,
                false,
                enabled,
                Act::SPlugSettings(entry.id.clone()),
            );
        }

        if !m.autostart {
            let run_w = ui.w(PX, "запустить") + 28;
            right_x -= 8 + run_w;
            ui.button(
                R::new(right_x, card.y + 25, run_w, 28),
                "запустить",
                "play",
                Tone::Plain,
                false,
                enabled && has_bin,
                Act::SPlugRun(entry.id.clone()),
            );
        }

        // Text & badges column
        let tx = ic_box.right() + 12;
        let tw = (right_x - tx - 12).max(80);
        let mut bx = tx;
        let nw = ui.w(PX, &m.name).min(tw);
        ui.text_in(PX, R::new(bx, card.y + 12, nw + 4, 22), &m.name, if enabled { t.text_hi } else { t.text });
        bx += nw + 10;

        if !m.version.is_empty() && bx + 36 < tx + tw {
            let vtag = format!("v{}", m.version.trim_start_matches('v'));
            let vw = ui.w(PX, &vtag);
            ui.text_in(PX, R::new(bx, card.y + 13, vw + 4, 20), &vtag, t.text_faint);
            bx += vw + 10;
        }
        let kw = ui.w(PX, &m.kind) + 12;
        if bx + kw < tx + tw {
            let kr = R::new(bx, card.y + 13, kw, 18);
            ui.cv.pxbox(kr, &BoxStyle::new(t.code_bg, t.border));
            ui.text_center(PX, kr, &m.kind, t.text_dim);
            bx += kw + 6;
        }
        if live {
            let lw = ui.w(PX, "LIVE") + 12;
            if bx + lw < tx + tw {
                let lr = R::new(bx, card.y + 13, lw, 18);
                ui.cv.pxbox(lr, &BoxStyle::new(t.code_bg, t.ok));
                ui.text_center(PX, lr, "LIVE", t.ok);
                bx += lw + 6;
            }
        }
        let show_hk = if !m.hotkey.is_empty() {
            m.hotkey.as_str()
        } else {
            m.settings_hotkey.as_str()
        };
        if !show_hk.is_empty() {
            let hw = ui.w(PX, show_hk) + 12;
            if bx + hw < tx + tw {
                let hr = R::new(bx, card.y + 13, hw, 18);
                ui.cv.pxbox(hr, &BoxStyle::new(t.code_bg, t.border));
                ui.text_center(PX, hr, show_hk, t.text_faint);
            }
        }

        let sub = if !has_bin {
            format!("{} ({})", crate::i18n::tr("файл не найден"), m.exec)
        } else if !m.author.is_empty() && !m.description.is_empty() {
            format!("{}  ·  {}", m.description, m.author)
        } else if !m.description.is_empty() {
            m.description.clone()
        } else {
            m.exec.clone()
        };
        ui.text_in(PX, R::new(tx, card.y + 42, tw, 22), &sub, if has_bin { t.text_dim } else { t.warn });
        y += card.h + 10;
    }
}
