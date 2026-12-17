// External plugin manager: scans ~/.config/yami/plugins/<id>/plugin.json,
// maintains the live theme contract (~/.cache/yami/theme.json), manages autostart daemons,
// dual-binary settings studios, plugins.kdl hotkeys, per-plugin detail pages,
// single-instance locked startup animation, and Settings -> Desktop -> Plugins.

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::title;
use crate::ui::{Act, Cur, Tone, Ui};
use serde::Deserialize;
use std::cell::RefCell;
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
    /// plugin provides a startup animation managed inside its own detail page (single-instance)
    pub startup_anim: bool,
    /// default startup command for this plugin (falls back to env + exec + args if empty)
    pub startup_cmd: String,
    /// opt-in/out of Niri frosted blur rule (defaults to true for regular plugins, false for startupAnim overlays)
    pub blur: Option<bool>,
    /// optional Niri window-rule opacity for opaque plugin windows (e.g. 0.88)
    pub opacity: Option<f32>,
    /// optional Wayland app-id override for Niri window-rule matching
    pub app_id: String,
    /// optional layer-shell namespace override for Niri layer-rule matching
    pub namespace: String,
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
    pub selected: Option<String>,
    /// false = locked by default so startup command cannot be accidentally erased
    pub startup_cmd_unlocked: bool,
    daemons: HashMap<String, Child>,
    startup_child: RefCell<Option<Child>>,
}

impl Drop for PlugMgr {
    fn drop(&mut self) {
        for (_, mut child) in self.daemons.drain() {
            unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM) };
            let _ = child.try_wait();
        }
        self.stop_startup_child();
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
        "glass": s.glass,
        "blurShell": s.blur_on(),
        "lite": s.lite,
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
    let expanded = if let Some(rest) = exec.strip_prefix("~/") {
        yami_px::paths::home().join(rest)
    } else if exec.starts_with('/') {
        PathBuf::from(exec)
    } else {
        dir.join(exec)
    };
    if is_exec(&expanded) {
        return Some(expanded);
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

fn format_plugin_cmd(entry: &PluginEntry) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !entry.manifest.env.is_empty() {
        parts.push("env".into());
        for (k, v) in &entry.manifest.env {
            if !k.is_empty() && !k.contains('=') && !k.contains('\0') {
                parts.push(format!("{k}={v}"));
            }
        }
    }
    if let Some(exe) = &entry.resolved_exec {
        parts.push(exe.to_string_lossy().into_owned());
    } else if !entry.manifest.exec.trim().is_empty() {
        parts.push(entry.manifest.exec.trim().to_string());
    }
    for a in &entry.manifest.args {
        parts.push(a.clone());
    }
    parts.join(" ")
}

pub fn default_startup_cmd(entry: &PluginEntry) -> String {
    let custom = entry.manifest.startup_cmd.trim();
    if !custom.is_empty() {
        return custom.to_string();
    }
    format_plugin_cmd(entry)
}

fn effective_startup_cmd(saved: &str, entry: &PluginEntry) -> String {
    let s = saved.trim();
    if s.is_empty() {
        default_startup_cmd(entry)
    } else {
        s.to_string()
    }
}

/// Extract the target executable basename from a shell command (skipping leading `env K=V` tokens).
fn binary_name_from_cmd(cmd: &str) -> Option<String> {
    let mut saw_env = false;
    for tok in cmd.split_whitespace() {
        let t = tok.trim_matches(|c| c == '"' || c == '\'');
        if t.is_empty() {
            continue;
        }
        if t == "env" && !saw_env {
            saw_env = true;
            continue;
        }
        if t.contains('=') && !t.starts_with('/') && !t.starts_with('~') && !t.starts_with('.') {
            continue;
        }
        let base = Path::new(t).file_name()?.to_str()?;
        if !base.is_empty() {
            return Some(base.to_string());
        }
    }
    None
}

fn binary_names_for(entry: &PluginEntry, cmd: &str) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(b) = binary_name_from_cmd(cmd) {
        names.push(b);
    }
    if let Some(exe) = &entry.resolved_exec {
        if let Some(b) = exe.file_name().and_then(|s| s.to_str()) {
            if !b.is_empty() && !names.iter().any(|x| x == b) {
                names.push(b.to_string());
            }
        }
    }
    if let Some(b) = binary_name_from_cmd(&entry.manifest.startup_cmd) {
        if !names.iter().any(|x| x == &b) {
            names.push(b);
        }
    }
    names
}

fn pids_matching_binary(bin_name: &str) -> Vec<i32> {
    let me = std::process::id() as i32;
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return out };
    for ent in rd.flatten() {
        let Some(name) = ent.file_name().to_str().map(str::to_string) else { continue };
        let Ok(pid) = name.parse::<i32>() else { continue };
        if pid <= 1 || pid == me {
            continue;
        }
        let comm_ok = std::fs::read_to_string(ent.path().join("comm"))
            .map(|s| s.trim() == bin_name)
            .unwrap_or(false);
        let exe_ok = !comm_ok
            && std::fs::read_link(ent.path().join("exe"))
                .ok()
                .and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
                .is_some_and(|f| f == bin_name);
        if comm_ok || exe_ok {
            out.push(pid);
        }
    }
    out
}

fn kill_matching_binaries(names: &[String]) {
    let mut pids = Vec::new();
    for name in names {
        for pid in pids_matching_binary(name) {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    if pids.is_empty() {
        return;
    }
    for &pid in &pids {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    for _ in 0..25 {
        let alive = names.iter().any(|n| !pids_matching_binary(n).is_empty());
        if !alive {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for name in names {
        for pid in pids_matching_binary(name) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

/// Effective hotkey for a plugin (or its Studio settings binary): `set.binds` override or manifest default.
pub fn plugin_bind_key(set: &crate::config::Settings, id: &str, is_settings: bool, default_key: &str) -> String {
    let bind_id = if is_settings {
        format!("plug:{id}:settings")
    } else {
        format!("plug:{id}")
    };
    set.binds
        .get(&bind_id)
        .cloned()
        .unwrap_or_else(|| default_key.trim().to_string())
}

/// All bindable rows for installed plugins: `(bind_id, label, default_key, current_key, enabled)`.
pub fn bind_rows(list: &[PluginEntry], set: &crate::config::Settings) -> Vec<(String, String, String, String, bool)> {
    let mut out = Vec::new();
    for e in list {
        let enabled = set.plugins_enabled.iter().any(|x| x == &e.id);
        let suffix = if enabled {
            String::new()
        } else {
            format!(" ({})", crate::i18n::tr("выкл"))
        };
        if e.resolved_exec.is_some() || !e.manifest.startup_cmd.trim().is_empty() {
            let def = e.manifest.hotkey.trim().to_string();
            let cur = plugin_bind_key(set, &e.id, false, &def);
            out.push((
                format!("plug:{}", e.id),
                format!("{}{}", e.manifest.name, suffix),
                def,
                cur,
                enabled,
            ));
        }
        if e.resolved_settings_exec.is_some() {
            let def = e.manifest.settings_hotkey.trim().to_string();
            let cur = plugin_bind_key(set, &e.id, true, &def);
            out.push((
                format!("plug:{}:settings", e.id),
                format!("{} · {}{}", e.manifest.name, crate::i18n::tr("студия"), suffix),
                def,
                cur,
                enabled,
            ));
        }
    }
    out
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
        let hk = plugin_bind_key(set, &e.id, false, &e.manifest.hotkey);
        let hk = hk.trim();
        if (e.resolved_exec.is_some() || !e.manifest.startup_cmd.trim().is_empty()) && !hk.is_empty() {
            out.push((e.id.clone(), e.manifest.name.clone(), hk.to_string(), false));
        }
        let shk = plugin_bind_key(set, &e.id, true, &e.manifest.settings_hotkey);
        let shk = shk.trim();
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

fn plug_regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn push_match_pat(dst: &mut Vec<String>, raw: &str) {
    let s = raw.trim();
    if s.is_empty() || s.contains('"') || s.contains('\n') || s.contains('\r') {
        return;
    }
    let pat = match s.strip_suffix('*') {
        Some("") => return,
        Some(p) => format!("^{}", plug_regex_escape(p)),
        None => format!("^{}$", plug_regex_escape(s)),
    };
    if !dst.contains(&pat) {
        dst.push(pat);
    }
}

/// Generates Niri `window-rule` and `layer-rule` blur blocks for enabled external plugins
/// (written to ~/.config/yami/niri/rules.kdl via Settings::fx_kdl).
/// Automatically disabled when `blurShell` is off or `lite` mode is on, and automatically
/// skips `startupAnim: true` overlay models unless explicitly opted in with `"blur": true`.
pub fn blur_rules_kdl(set: &crate::config::Settings, l: &mut Vec<String>) {
    if !set.blur_on() {
        return;
    }
    let mut pm = PlugMgr::default();
    pm.reload();
    let mut win_pats: Vec<String> = vec!["^yami-plugin-".into()];
    let mut layer_pats: Vec<String> = vec!["^yami-plugin-".into()];
    let mut op_rules: Vec<(String, f32)> = Vec::new();

    for e in &pm.list {
        if !set.plugins_enabled.iter().any(|x| x == &e.id) {
            continue;
        }
        let want_blur = e.manifest.blur.unwrap_or(!e.manifest.startup_anim);
        if !want_blur {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        if !e.manifest.app_id.trim().is_empty() {
            names.push(e.manifest.app_id.trim().to_string());
        }
        names.push(e.id.clone());
        if let Some(exe) = &e.resolved_exec {
            if let Some(b) = exe.file_name().and_then(|s| s.to_str()) {
                names.push(b.to_string());
            }
        }
        if let Some(exe) = &e.resolved_settings_exec {
            if let Some(b) = exe.file_name().and_then(|s| s.to_str()) {
                names.push(b.to_string());
            }
        }
        for n in &names {
            push_match_pat(&mut win_pats, n);
        }
        if !e.manifest.namespace.trim().is_empty() {
            push_match_pat(&mut layer_pats, &e.manifest.namespace);
        } else {
            for n in &names {
                push_match_pat(&mut layer_pats, n);
            }
        }
        if let Some(op) = e.manifest.opacity {
            if op.is_finite() {
                let op = op.clamp(0.2, 1.0);
                let target = if !e.manifest.app_id.trim().is_empty() {
                    e.manifest.app_id.trim()
                } else {
                    e.id.as_str()
                };
                let pat = format!("^{}$", plug_regex_escape(target));
                op_rules.push((pat, op));
            }
        }
    }

    l.push("// frosted glass blur for enabled external plugins (settings -> look / plugins)".into());
    l.push("window-rule {".into());
    for pat in &win_pats {
        l.push(format!("    match app-id=r#\"{pat}\"#"));
    }
    l.push("    background-effect { blur true; }".into());
    l.push("}".into());
    l.push(String::new());

    l.push("layer-rule {".into());
    for pat in &layer_pats {
        l.push(format!("    match namespace=r#\"{pat}\"#"));
    }
    l.push("    background-effect { blur true; }".into());
    l.push("}".into());
    l.push(String::new());

    for (pat, op) in op_rules {
        l.push("window-rule {".into());
        l.push(format!("    match app-id=r#\"{pat}\"#"));
        l.push(format!("    opacity {op:.2}"));
        l.push("}".into());
        l.push(String::new());
    }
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

    pub fn is_startup_anim_running(&self) -> bool {
        let mut slot = self.startup_child.borrow_mut();
        if let Some(ch) = slot.as_mut() {
            if matches!(ch.try_wait(), Ok(None)) {
                return true;
            }
            *slot = None;
        }
        false
    }

    pub fn is_entry_live(&self, entry: &PluginEntry, saved_cmd: &str) -> bool {
        if entry.manifest.startup_anim {
            if self.is_startup_anim_running() {
                return true;
            }
            let cmd = effective_startup_cmd(saved_cmd, entry);
            return binary_names_for(entry, &cmd).iter().any(|b| !pids_matching_binary(b).is_empty());
        }
        entry.manifest.autostart && self.is_daemon_running(&entry.id)
    }

    pub fn stop_startup_child(&self) {
        if let Some(mut ch) = self.startup_child.borrow_mut().take() {
            unsafe { libc::kill(-(ch.id() as i32), libc::SIGTERM) };
            for _ in 0..15 {
                if !matches!(ch.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            unsafe { libc::kill(-(ch.id() as i32), libc::SIGKILL) };
            let _ = ch.try_wait();
        }
    }

    pub fn stop_startup_anim_for(&self, entry: &PluginEntry, cmd: &str) {
        self.stop_startup_child();
        let names = binary_names_for(entry, cmd);
        kill_matching_binaries(&names);
    }

    /// Single-instance launcher: kills any existing instance of the model first so duplicate models never run.
    pub fn spawn_startup_anim_single(&self, entry: &PluginEntry, raw_cmd: &str, t: &crate::theme::Theme) -> bool {
        let cmd_str = effective_startup_cmd(raw_cmd, entry);
        if cmd_str.trim().is_empty() {
            return false;
        }
        // Guarantee single instance: stop tracked child + any orphan matching the binary
        self.stop_startup_anim_for(entry, &cmd_str);
        let mut cmd = Command::new("sh");
        cmd.arg("-lc")
            .arg(&cmd_str)
            .current_dir(&entry.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        apply_plugin_env(&mut cmd, entry, t);
        crate::proc::owned(&mut cmd);
        if let Ok(ch) = cmd.spawn() {
            *self.startup_child.borrow_mut() = Some(ch);
            return true;
        }
        false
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
        if let Some(sel) = &self.selected {
            if !out.iter().any(|e| &e.id == sel) {
                self.selected = None;
                self.startup_cmd_unlocked = false;
            }
        }
        self.list = out;
    }

    pub fn sync_daemons(&mut self, enabled: &[String], t: &crate::theme::Theme) {
        self.daemons.retain(|_, ch| matches!(ch.try_wait(), Ok(None)));
        // Plugins with `startup_anim: true` are managed exclusively as single-instance startup models
        // so sync_daemons NEVER spawns a duplicate second model.
        let want: Vec<PluginEntry> = self
            .list
            .iter()
            .filter(|e| e.manifest.autostart && !e.manifest.startup_anim && enabled.iter().any(|x| x == &e.id))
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
    fn selected_startup_plugin(&self) -> Option<PluginEntry> {
        if let Some(sel) = self.st.plugmgr.selected.as_deref() {
            if let Some(e) = self.st.plugmgr.list.iter().find(|e| e.id == sel && e.manifest.startup_anim) {
                return Some(e.clone());
            }
        }
        self.st.plugmgr.list.iter().find(|e| e.manifest.startup_anim).cloned()
    }

    fn enabled_startup_plugin(&self) -> Option<PluginEntry> {
        self.st
            .plugmgr
            .list
            .iter()
            .find(|e| e.manifest.startup_anim && self.st.set.plugins_enabled.iter().any(|x| x == &e.id))
            .cloned()
    }

    /// Runs once on fresh shell startup / reboot ONLY if the startup-animation plugin is ON AND startupAnim is ON.
    pub fn maybe_start_startup_anim(&mut self) {
        let Some(entry) = self.enabled_startup_plugin() else {
            // Plugin is OFF: ensure nothing runs on startup
            for e in self.st.plugmgr.list.iter().filter(|e| e.manifest.startup_anim) {
                let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, e);
                self.st.plugmgr.stop_startup_anim_for(e, &cmd);
            }
            return;
        };
        if !self.st.set.startup_anim {
            return;
        }
        let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
        if self.st.set.startup_anim_cmd.trim().is_empty() && !cmd.is_empty() {
            self.st.set.startup_anim_cmd = cmd.clone();
            self.save_now();
        }
        write_theme_contract(&self.st.set, &self.st.t);
        self.st.plugmgr.spawn_startup_anim_single(&entry, &cmd, &self.st.t);
    }

    pub fn toggle_startup_anim(&mut self) {
        let Some(entry) = self.selected_startup_plugin() else {
            self.st.set.startup_anim = false;
            return;
        };
        let enabled = self.st.set.plugins_enabled.iter().any(|x| x == &entry.id);
        if !enabled {
            // Plugin is OFF -> strictly disabled; cannot turn on startup animation
            self.st.set.startup_anim = false;
            let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
            self.st.plugmgr.stop_startup_anim_for(&entry, &cmd);
            self.toast_note("плагин выключен", "сначала включи плагин");
            return;
        }
        self.st.set.startup_anim = !self.st.set.startup_anim;
        let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
        if !self.st.set.startup_anim {
            self.st.plugmgr.stop_startup_anim_for(&entry, &cmd);
        } else if self.st.set.startup_anim_cmd.trim().is_empty() && !cmd.is_empty() {
            self.st.set.startup_anim_cmd = cmd;
        }
    }

    pub fn test_startup_anim(&mut self) {
        let Some(entry) = self.selected_startup_plugin() else {
            return;
        };
        if !self.st.set.plugins_enabled.iter().any(|x| x == &entry.id) {
            self.toast_note("плагин выключен", "сначала включи плагин");
            return;
        }
        if !self.st.set.startup_anim {
            return;
        }
        if self.st.plugmgr.startup_cmd_unlocked {
            let typed = self.st.startup_anim_field.text.trim().to_string();
            let final_cmd = if typed.is_empty() { default_startup_cmd(&entry) } else { typed };
            self.st.set.startup_anim_cmd = final_cmd.clone();
            self.st.startup_anim_field.set(&final_cmd);
            self.st.plugmgr.startup_cmd_unlocked = false;
            self.st.field_focus = None;
            self.save_now();
        }
        let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
        if cmd.is_empty() {
            self.toast_note("анимация запуска", "укажи команду запуска");
            return;
        }
        write_theme_contract(&self.st.set, &self.st.t);
        if !self.st.plugmgr.spawn_startup_anim_single(&entry, &cmd, &self.st.t) {
            self.toast_note("анимация запуска", "не удалось запустить команду");
        }
    }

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
        write_theme_contract(&self.st.set, &self.st.t);
        // Single-instance path for startup-animation plugins (never spawns a duplicate model)
        if entry.manifest.startup_anim {
            let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
            self.st.plugmgr.spawn_startup_anim_single(&entry, &cmd, &self.st.t);
            return;
        }
        let Some(exe) = &entry.resolved_exec else {
            self.toast_note("файл плагина не найден", &entry.manifest.exec);
            return;
        };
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
        if entry.manifest.autostart && !entry.manifest.startup_anim {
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
            Act::SPlugOpen(id) => {
                self.st.plugmgr.selected = Some(id.clone());
                self.st.plugmgr.startup_cmd_unlocked = false;
                self.st.sscroll = (0, "plugins");
                self.st.field_focus = None;
                self.dirty(&SKind::Modal);
                true
            }
            Act::SPlugToggle(id) => {
                let turned_on = if let Some(pos) = self.st.set.plugins_enabled.iter().position(|x| x == id) {
                    self.st.set.plugins_enabled.remove(pos);
                    false
                } else {
                    self.st.set.plugins_enabled.push(id.clone());
                    true
                };
                if let Some(entry) = self.st.plugmgr.list.iter().find(|e| &e.id == id).cloned() {
                    if entry.manifest.startup_anim {
                        let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
                        if !turned_on {
                            // Plugin turned OFF -> kill running model immediately, lock command, block startup & test
                            self.st.plugmgr.stop_startup_anim_for(&entry, &cmd);
                            self.st.plugmgr.startup_cmd_unlocked = false;
                            self.st.field_focus = None;
                        } else {
                            if self.st.set.startup_anim_cmd.trim().is_empty() && !cmd.is_empty() {
                                self.st.set.startup_anim_cmd = cmd.clone();
                            }
                            if self.st.set.startup_anim {
                                write_theme_contract(&self.st.set, &self.st.t);
                                self.st.plugmgr.spawn_startup_anim_single(&entry, &cmd, &self.st.t);
                            }
                        }
                    }
                }
                self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
                crate::plugmgr::write_plugins_kdl(&self.st.set);
                self.write_fx();
                self.save_now();
                self.dirty(&SKind::Modal);
                true
            }
            Act::SPlugRun(id) => {
                self.launch_plugin(id);
                self.dirty(&SKind::Modal);
                true
            }
            Act::SPlugSettings(id) => {
                self.launch_plugin_settings(id);
                true
            }
            Act::SCycle("plugins_back") => {
                self.st.plugmgr.selected = None;
                self.st.plugmgr.startup_cmd_unlocked = false;
                self.st.sscroll = (0, "plugins");
                self.st.field_focus = None;
                self.dirty(&SKind::Modal);
                true
            }
            Act::SCycle("plugins_reload") => {
                self.st.plugmgr.reload();
                self.st.plugmgr.sync_daemons(&self.st.set.plugins_enabled, &self.st.t);
                crate::plugmgr::write_plugins_kdl(&self.st.set);
                self.write_fx();
                self.dirty(&SKind::Modal);
                true
            }
            Act::SCycle("plugins_dir") => {
                let d = crate::dirs::plugins_dir();
                let _ = std::fs::create_dir_all(&d);
                App::open_dir(d.to_string_lossy().into_owned());
                true
            }
            Act::SCycle("startup_anim_unlock") => {
                if let Some(entry) = self.selected_startup_plugin() {
                    if !self.st.set.plugins_enabled.iter().any(|x| x == &entry.id) {
                        self.toast_note("плагин выключен", "сначала включи плагин");
                        return true;
                    }
                    let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
                    self.st.startup_anim_field.set(&cmd);
                    self.st.plugmgr.startup_cmd_unlocked = true;
                    self.st.field_focus = Some("startup_anim_cmd");
                    self.dirty(&SKind::Modal);
                }
                true
            }
            Act::SCycle("startup_anim_apply") => {
                let typed = self.st.startup_anim_field.text.trim().to_string();
                let final_cmd = if typed.is_empty() {
                    // Empty / cleared -> automatically restore default command!
                    self.selected_startup_plugin()
                        .map(|e| default_startup_cmd(&e))
                        .unwrap_or_default()
                } else {
                    typed
                };
                self.st.set.startup_anim_cmd = final_cmd.clone();
                self.st.startup_anim_field.set(&final_cmd);
                self.st.plugmgr.startup_cmd_unlocked = false;
                self.st.field_focus = None;
                self.settings_changed();
                self.save_now();
                self.dirty(&SKind::Modal);
                true
            }
            Act::SCycle("startup_anim_reset") => {
                if let Some(entry) = self.selected_startup_plugin() {
                    let def = default_startup_cmd(&entry);
                    self.st.set.startup_anim_cmd = def.clone();
                    self.st.startup_anim_field.set(&def);
                    self.st.plugmgr.startup_cmd_unlocked = false;
                    self.st.field_focus = None;
                    self.settings_changed();
                    self.save_now();
                    self.dirty(&SKind::Modal);
                }
                true
            }
            Act::SCycle("startup_anim_test") => {
                self.test_startup_anim();
                self.dirty(&SKind::Modal);
                true
            }
            Act::SCycle("startup_anim_stop") => {
                if let Some(entry) = self.selected_startup_plugin() {
                    let cmd = effective_startup_cmd(&self.st.set.startup_anim_cmd, &entry);
                    self.st.plugmgr.stop_startup_anim_for(&entry, &cmd);
                } else {
                    self.st.plugmgr.stop_startup_child();
                }
                self.dirty(&SKind::Modal);
                true
            }
            _ => false,
        }
    }
}

fn draw_plug_card(ui: &mut Ui, r: R, border: crate::gfx::C) {
    let t = ui.t;
    if ui.cv.slab_glass {
        let bg = if t.light {
            crate::gfx::C::hex(0xffffff).alpha(0.28)
        } else {
            t.panel.alpha((t.glass * 0.46).clamp(0.18, 0.44))
        };
        ui.cv.tactile_card(r, 6, bg, border, t.light);
    } else {
        ui.cv.pxbox(r, &BoxStyle::new(t.surface, border));
    }
}

fn draw_plug_well(ui: &mut Ui, r: R, border: crate::gfx::C) {
    let t = ui.t;
    if ui.cv.slab_glass {
        let bg = if t.light {
            crate::gfx::C::hex(0x000000).alpha(0.08)
        } else {
            crate::gfx::C::hex(0x000000).alpha(0.24)
        };
        ui.cv.rounded_fill(r, 4, bg);
        ui.cv.rounded_outline(r, 4, 1, border);
    } else {
        ui.cv.pxbox(r, &BoxStyle::new(t.code_bg, border));
    }
}

fn draw_startup_anim_section(ui: &mut Ui, st: &State, b: R, mut y: i32, entry: &PluginEntry, enabled: bool) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let active_startup = enabled && s.startup_anim;
    let running = enabled && st.plugmgr.is_entry_live(entry, &s.startup_anim_cmd);
    let unlocked = enabled && st.plugmgr.startup_cmd_unlocked;
    let eff_cmd = effective_startup_cmd(&s.startup_anim_cmd, entry);

    y = title(ui, b.x, y, b.w, "анимация запуска");
    let card_h = if !enabled {
        76
    } else if active_startup {
        142
    } else {
        102
    };
    let card = R::new(b.x, y, b.w, card_h);
    draw_plug_card(ui, card, if active_startup { t.red } else { t.border });

    let ix = card.x + 14;
    let iw = card.w - 28;
    let mut cy = card.y + 10;

    if !enabled {
        ui.toggle(
            R::new(ix, cy, iw, 34),
            "анимация запуска",
            "выключено (плагин отключён)",
            false,
            Act::SBool("startup_anim"),
        );
        ui.text_in(
            PX,
            R::new(ix, cy + 40, iw, 18),
            "включи плагин выше, чтобы включить запуск при старте и тест",
            t.warn,
        );
        return y + card_h + 14;
    }

    // Row 1: Toggle ON/OFF (+ LIVE badge if running)
    let tog_w = if running { iw - 60 } else { iw };
    ui.toggle(
        R::new(ix, cy, tog_w, 36),
        "анимация запуска",
        "запускать модель при старте / перезагрузке",
        s.startup_anim,
        Act::SBool("startup_anim"),
    );
    if running {
        let lr = R::new(card.right() - 64, cy + 9, 50, 18);
        draw_plug_well(ui, lr, t.ok);
        ui.text_center(PX, lr, "LIVE", t.ok);
    }
    cy += 42;

    // Row 2: Locked command view by default; Unlock -> editable field (empty + Enter restores default!)
    if !unlocked {
        let btn_w = (ui.w(PX, "разблок.") + 30).max(94);
        let box_w = (iw - btn_w - 8).max(140);
        let cmd_box = R::new(ix, cy, box_w, 28);
        draw_plug_well(ui, cmd_box, t.border);
        ui.cv.icon("lock", cmd_box.x + 8, cmd_box.y + 7, 2, t.text_faint);
        ui.text_in(
            PX,
            R::new(cmd_box.x + 28, cmd_box.y + 4, (cmd_box.w - 34).max(40), 20),
            &eff_cmd,
            t.text_dim,
        );
        ui.button(
            R::new(ix + box_w + 8, cy, btn_w, 28),
            "разблок.",
            "lock",
            Tone::Ghost,
            false,
            true,
            Act::SCycle("startup_anim_unlock"),
        );
    } else {
        let reset_w = (ui.w(PX, "сброс") + 28).max(78);
        let save_w = (ui.w(PX, "сохранить") + 28).max(86);
        let field_w = (iw - save_w - reset_w - 16).max(120);
        let focused = st.field_focus == Some("startup_anim_cmd");
        ui.field(
            R::new(ix, cy, field_w, 28),
            &st.startup_anim_field,
            "пусто + Enter — вернуть по умолчанию",
            focused,
            false,
            Act::SField("startup_anim_cmd"),
        );
        ui.button(
            R::new(ix + field_w + 8, cy, save_w, 28),
            "сохранить",
            "lock",
            Tone::Primary,
            false,
            true,
            Act::SCycle("startup_anim_apply"),
        );
        ui.button(
            R::new(ix + field_w + save_w + 16, cy, reset_w, 28),
            "сброс",
            "reboot",
            Tone::Ghost,
            false,
            true,
            Act::SCycle("startup_anim_reset"),
        );
    }
    cy += 38;

    // Row 3: Shown ONLY when Startup Animation is ON -> Test (+ Stop if running)
    if active_startup {
        let test_w = (ui.w(PX, "тест") + 32).max(90);
        ui.button(
            R::new(ix, cy, test_w, 28),
            "тест",
            "play",
            Tone::Primary,
            false,
            !eff_cmd.trim().is_empty(),
            Act::SCycle("startup_anim_test"),
        );
        if running {
            let stop_w = (ui.w(PX, "стоп") + 32).max(84);
            ui.button(
                R::new(ix + test_w + 8, cy, stop_w, 28),
                "стоп",
                "stop",
                Tone::Danger,
                false,
                true,
                Act::SCycle("startup_anim_stop"),
            );
        }
    }

    y + card_h + 14
}

fn draw_plugin_detail(ui: &mut Ui, st: &State, b: R, entry: &PluginEntry) {
    let t = ui.t;
    let m = &entry.manifest;
    let enabled = st.set.plugins_enabled.iter().any(|x| x == &entry.id);
    let has_bin = entry.resolved_exec.is_some() || !m.startup_cmd.trim().is_empty();
    let has_studio = entry.resolved_settings_exec.is_some();
    let live = enabled && st.plugmgr.is_entry_live(entry, &st.set.startup_anim_cmd);

    // Top bar: Back + Plugin name
    let back_w = (ui.w(PX, "назад") + 30).max(74);
    ui.button(
        R::new(b.x, b.y - 3, back_w, 24),
        "назад",
        "left",
        Tone::Ghost,
        false,
        true,
        Act::SCycle("plugins_back"),
    );
    let mut y = title(ui, b.x + back_w + 10, b.y, (b.w - back_w - 10).max(100), &m.name);

    // Detail summary card
    let card = R::new(b.x, y, b.w, 134);
    draw_plug_card(ui, card, if enabled { t.red } else { t.border });

    let ic_box = R::new(card.x + 14, card.y + 16, 40, 40);
    draw_plug_well(ui, ic_box, if live { t.ok } else if enabled { t.red } else { t.border });
    ui.cv.icon_in(&m.icon, ic_box, 2, if live { t.ok } else if enabled { t.red } else { t.text_dim });

    let tx = ic_box.right() + 14;
    let tw = (card.right() - tx - 14).max(100);
    let mut bx = tx;
    let nw = ui.w(PX, &m.name).min(tw);
    ui.text_in(PX, R::new(bx, card.y + 14, nw + 4, 22), &m.name, t.text_hi);
    bx += nw + 10;

    if !m.version.is_empty() && bx + 36 < tx + tw {
        let vtag = format!("v{}", m.version.trim_start_matches('v'));
        let vw = ui.w(PX, &vtag);
        ui.text_in(PX, R::new(bx, card.y + 15, vw + 4, 20), &vtag, t.text_faint);
        bx += vw + 10;
    }
    let kw = ui.w(PX, &m.kind) + 12;
    if bx + kw < tx + tw {
        let kr = R::new(bx, card.y + 15, kw, 18);
        draw_plug_well(ui, kr, t.border);
        ui.text_center(PX, kr, &m.kind, t.text_dim);
        bx += kw + 6;
    }
    if live {
        let lw = ui.w(PX, "LIVE") + 12;
        if bx + lw < tx + tw {
            let lr = R::new(bx, card.y + 15, lw, 18);
            draw_plug_well(ui, lr, t.ok);
            ui.text_center(PX, lr, "LIVE", t.ok);
        }
    }

    let desc = if !m.description.is_empty() {
        m.description.as_str()
    } else if !m.author.is_empty() {
        m.author.as_str()
    } else {
        m.exec.as_str()
    };
    ui.text_in(PX, R::new(tx, card.y + 40, tw, 20), desc, t.text_dim);

    let exe_line = if let Some(p) = &entry.resolved_exec {
        p.to_string_lossy().into_owned()
    } else if !m.startup_cmd.trim().is_empty() {
        m.startup_cmd.clone()
    } else {
        format!("{} ({})", crate::i18n::tr("файл не найден"), m.exec)
    };
    ui.text_in(PX, R::new(card.x + 14, card.y + 68, card.w - 28, 18), &exe_line, if has_bin { t.text_faint } else { t.warn });

    // Action row inside plugin detail card
    let ay = card.y + 94;
    let mut ax = card.x + 14;
    let tog_w = 72;
    ui.button(
        R::new(ax, ay, tog_w, 28),
        if enabled { "вкл" } else { "выкл" },
        "",
        if enabled { Tone::Primary } else { Tone::Plain },
        enabled,
        true,
        Act::SPlugToggle(entry.id.clone()),
    );
    ax += tog_w + 8;

    if has_studio {
        let st_w = ui.w(PX, "студия") + 28;
        ui.button(
            R::new(ax, ay, st_w, 28),
            "студия",
            "gear",
            Tone::Plain,
            false,
            enabled,
            Act::SPlugSettings(entry.id.clone()),
        );
        ax += st_w + 8;
    }

    if !m.autostart && !m.startup_anim {
        let run_w = ui.w(PX, "запустить") + 28;
        ui.button(
            R::new(ax, ay, run_w, 28),
            "запустить",
            "play",
            Tone::Plain,
            false,
            enabled && has_bin,
            Act::SPlugRun(entry.id.clone()),
        );
    }

    y += card.h + 18;
    // Startup Animation section ONLY appears inside plugins that declare `startupAnim: true`
    if m.startup_anim {
        draw_startup_anim_section(ui, st, b, y, entry, enabled);
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    if let Some(sel) = st.plugmgr.selected.as_deref() {
        if let Some(entry) = st.plugmgr.list.iter().find(|e| e.id == sel) {
            draw_plugin_detail(ui, st, b, entry);
            return;
        }
    }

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
        let card = R::new(b.x, y + 4, b.w, 120);
        draw_plug_card(ui, card, t.border);
        ui.cv.icon("bolt", card.x + card.w / 2 - 7, card.y + 22, 2, t.text_faint);
        ui.text_center(PX, R::new(card.x + 12, card.y + 50, card.w - 24, 22), "плагинов пока нет", t.text_dim);
        ui.text_center(PX, R::new(card.x + 12, card.y + 76, card.w - 24, 20), "положи plugin.json в ~/.config/yami/plugins/<имя>/", t.text_faint);
        return;
    }

    for entry in &st.plugmgr.list {
        let m = &entry.manifest;
        let enabled = st.set.plugins_enabled.iter().any(|x| x == &entry.id);
        let has_bin = entry.resolved_exec.is_some() || !m.startup_cmd.trim().is_empty();
        let has_studio = entry.resolved_settings_exec.is_some();
        let live = enabled && st.plugmgr.is_entry_live(entry, &st.set.startup_anim_cmd);
        let card = R::new(b.x, y, b.w, 78);
        let hov_card = ui.hover(card);
        let bd = if enabled { t.red } else if hov_card { t.ember } else { t.border };
        draw_plug_card(ui, card, bd);
        ui.zone(card, Act::SPlugOpen(entry.id.clone()), Cur::Pointer);

        // Left icon well
        let ic_box = R::new(card.x + 12, card.y + 22, 34, 34);
        draw_plug_well(ui, ic_box, if live { t.ok } else if enabled { t.red } else { t.border });
        ui.cv.icon_in(&m.icon, ic_box, 2, if live { t.ok } else if enabled { t.red } else { t.text_dim });

        // Right buttons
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

        if !m.autostart && !m.startup_anim {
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
        ui.text_in(PX, R::new(bx, card.y + 12, nw + 4, 22), &m.name, if enabled || hov_card { t.text_hi } else { t.text });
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
            draw_plug_well(ui, kr, t.border);
            ui.text_center(PX, kr, &m.kind, t.text_dim);
            bx += kw + 6;
        }
        if live {
            let lw = ui.w(PX, "LIVE") + 12;
            if bx + lw < tx + tw {
                let lr = R::new(bx, card.y + 13, lw, 18);
                draw_plug_well(ui, lr, t.ok);
                ui.text_center(PX, lr, "LIVE", t.ok);
                bx += lw + 6;
            }
        }
        let eff_hk = plugin_bind_key(&st.set, &entry.id, false, &m.hotkey);
        let eff_shk = plugin_bind_key(&st.set, &entry.id, true, &m.settings_hotkey);
        let show_hk = if !eff_hk.trim().is_empty() {
            eff_hk.trim()
        } else {
            eff_shk.trim()
        };
        if !show_hk.is_empty() {
            let hw = ui.w(PX, show_hk) + 12;
            if bx + hw < tx + tw {
                let hr = R::new(bx, card.y + 13, hw, 18);
                draw_plug_well(ui, hr, t.border);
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
