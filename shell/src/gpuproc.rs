// GPU usage & process monitor (`gpuproc` bar module + popup):
// - Intel iGPU (Blue #4EA1FF): hardware busy % (RC6 residency delta / DRM fdinfo fallback),
//   iGPU memory used / total / free / %, and per-app % + memory via pure sysfs + `/proc/<pid>/fdinfo`.
// - NVIDIA dGPU (Green #4ADE80): strictly zero-wakeup for D3cold! Reads PCI `power/runtime_status`
//   and `power_state` first; NEVER runs `nvidia-smi` when suspended OR when no app holds `/dev/nvidia*`
//   so RTD3 idle countdown is never reset. When actively used, shows GPU load %, VRAM used/total/free/%,
//   temperature, and per-app load % + VRAM MiB.

use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::ui::{Act, Cur, Ui};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const INTEL_BLUE: C = C::hex(0x4EA1FF);
pub const NVIDIA_GREEN: C = C::hex(0x4ADE80);

#[derive(Clone, Debug, Default)]
pub struct GpuProcEntry {
    pub name: String,
    pub count: usize,
    pub pid: u32,
    pub pct: f32,
    pub mem_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct GpuProcSnapshot {
    pub has_intel: bool,
    pub has_nvidia: bool,
    pub nv_d3cold: bool,
    pub nv_power_state: String,
    pub intel_load_pct: f32,
    pub intel_used_bytes: Option<u64>,
    pub intel_total_bytes: Option<u64>,
    pub intel_free_bytes: Option<u64>,
    pub intel_mem_label: String,
    pub nv_load_pct: f32,
    pub nv_temp_c: Option<u32>,
    pub nv_used_bytes: Option<u64>,
    pub nv_total_bytes: Option<u64>,
    pub nv_free_bytes: Option<u64>,
    pub intel_procs: Vec<GpuProcEntry>,
    pub nvidia_procs: Vec<GpuProcEntry>,
}

#[derive(Default)]
struct ScanHistory {
    prev_at: Option<Instant>,
    prev_rc6_ms: Option<u64>,
    prev_client_ns: HashMap<(u32, u64), u64>,
    cached_nv_total: Option<u64>,
}

struct GpuState {
    snap: GpuProcSnapshot,
    hist: ScanHistory,
    last_scan: Option<Instant>,
    dirty: bool,
}

static STATE: OnceLock<Mutex<GpuState>> = OnceLock::new();
static SCANNING: AtomicBool = AtomicBool::new(false);

fn state_mtx() -> &'static Mutex<GpuState> {
    STATE.get_or_init(|| {
        Mutex::new(GpuState {
            snap: GpuProcSnapshot::default(),
            hist: ScanHistory::default(),
            last_scan: None,
            dirty: false,
        })
    })
}

pub fn snapshot() -> GpuProcSnapshot {
    state_mtx().lock().unwrap().snap.clone()
}

/// Returns `true` once after a background scan completes so tick.rs can refresh Bar/Popup cleanly.
pub fn take_dirty() -> bool {
    let mut g = state_mtx().lock().unwrap();
    let d = g.dirty;
    g.dirty = false;
    d
}

/// Trigger a non-blocking background `/proc` + sysfs scan if stale (or `force == true`).
pub fn maybe_scan(force: bool) {
    let stale = {
        let g = state_mtx().lock().unwrap();
        force
            || g.last_scan
                .map(|t| t.elapsed().as_secs_f32() >= 2.0)
                .unwrap_or(true)
    };
    if !stale || SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("gpuproc-scan".into())
        .spawn(move || {
            let prev = {
                let mut g = state_mtx().lock().unwrap();
                std::mem::take(&mut g.hist)
            };
            let (snap, next_hist) = scan_now(prev);
            {
                let mut g = state_mtx().lock().unwrap();
                g.snap = snap;
                g.hist = next_hist;
                g.last_scan = Some(Instant::now());
                g.dirty = true;
            }
            SCANNING.store(false, Ordering::Release);
        });
}

fn read_trim(p: &Path) -> String {
    fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn read_u64(p: &Path) -> Option<u64> {
    fs::read_to_string(p).ok()?.trim().parse::<u64>().ok()
}

fn fmt_mem(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.1}G", mib / 1024.0)
    } else if mib >= 1.0 {
        format!("{:.0}M", mib)
    } else if bytes > 0 {
        format!("{}K", bytes / 1024)
    } else {
        "0M".into()
    }
}

fn parse_size_bytes(val_str: &str) -> Option<u64> {
    let mut it = val_str.split_whitespace();
    let num = it.next()?.parse::<u64>().ok()?;
    let unit = it.next().unwrap_or("B");
    let mult = match unit {
        "KiB" | "KB" | "kB" => 1024,
        "MiB" | "MB" => 1024 * 1024,
        "GiB" | "GB" => 1024 * 1024 * 1024,
        _ => 1,
    };
    Some(num.saturating_mul(mult))
}

fn drm_nodes_for_pci(pci_dir: &Path) -> (Vec<String>, Vec<String>) {
    let mut nodes = Vec::new();
    let mut cards = Vec::new();
    let drm_dir = pci_dir.join("drm");
    if let Ok(rd) = fs::read_dir(&drm_dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with("card") || name.starts_with("renderD") {
                nodes.push(format!("/dev/dri/{name}"));
                if name.starts_with("card") {
                    cards.push(name);
                }
            }
        }
    }
    (nodes, cards)
}

/// Read Intel iGPU hardware RC6/idle residency counter (ms) purely from sysfs (zero root, zero wakeups).
fn read_intel_rc6_ms(intel_pci_dirs: &[PathBuf], intel_cards: &[String]) -> Option<u64> {
    for dir in intel_pci_dirs {
        for rel in [
            "tile0/gt0/gtidle/idle_residency_ms",
            "gt/gt0/rc6_residency_ms",
            "power/rc6_residency_ms",
        ] {
            if let Some(v) = read_u64(&dir.join(rel)) {
                return Some(v);
            }
        }
    }
    for card in intel_cards {
        let base = PathBuf::from("/sys/class/drm").join(card);
        for rel in [
            "gt/gt0/rc6_residency_ms",
            "power/rc6_residency_ms",
            "device/tile0/gt0/gtidle/idle_residency_ms",
        ] {
            if let Some(v) = read_u64(&base.join(rel)) {
                return Some(v);
            }
        }
    }
    None
}

fn read_sys_meminfo() -> (Option<u64>, Option<u64>) {
    let mut total_kib = None;
    let mut avail_kib = None;
    if let Ok(s) = fs::read_to_string("/proc/meminfo") {
        for line in s.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kib = rest.split_whitespace().next().and_then(|n| n.parse::<u64>().ok());
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kib = rest.split_whitespace().next().and_then(|n| n.parse::<u64>().ok());
            }
        }
    }
    (total_kib.map(|k| k * 1024), avail_kib.map(|k| k * 1024))
}

/// Parse `/proc/<pid>/fdinfo/<fd>` for DRM client id, cumulative engine ns, and resident memory bytes.
fn parse_drm_fdinfo(fdinfo_path: &Path) -> Option<(u64, u64, u64)> {
    let txt = fs::read_to_string(fdinfo_path).ok()?;
    let mut client_id: Option<u64> = None;
    let mut engine_ns: u64 = 0;
    let mut resident_bytes: u64 = 0;
    let mut fallback_mem_bytes: u64 = 0;
    for line in txt.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k == "drm-client-id" {
            client_id = v.parse::<u64>().ok();
        } else if k.starts_with("drm-engine-") {
            if let Some(ns_str) = v.strip_suffix("ns").map(str::trim) {
                if let Ok(ns) = ns_str.parse::<u64>() {
                    engine_ns = engine_ns.saturating_add(ns);
                }
            }
        } else if k.starts_with("drm-resident-") {
            if let Some(b) = parse_size_bytes(v) {
                resident_bytes = resident_bytes.saturating_add(b);
            }
        } else if k.starts_with("drm-memory-") || k.starts_with("drm-total-") {
            if let Some(b) = parse_size_bytes(v) {
                fallback_mem_bytes = fallback_mem_bytes.saturating_add(b);
            }
        }
    }
    let cid = client_id.unwrap_or(0);
    let mem = if resident_bytes > 0 { resident_bytes } else { fallback_mem_bytes };
    Some((cid, engine_ns, mem))
}

/// Query NVIDIA GPU utilization %, VRAM used/total, temp, and per-PID stats.
/// MUST ONLY be called when `!nv_d3cold && !nv_procs.is_empty()` so D3cold/RTD3 is never woken or reset.
fn query_nvidia_active() -> (f32, Option<u64>, Option<u64>, Option<u32>, HashMap<u32, (f32, u64)>) {
    let mut load = 0.0_f32;
    let mut used = None;
    let mut total = None;
    let mut temp = None;

    if let Ok(o) = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu", "--format=csv,noheader,nounits"])
        .output()
    {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            if let Some(line) = s.lines().next() {
                let parts: Vec<&str> = line.split(',').map(str::trim).collect();
                if parts.len() >= 4 {
                    load = parts[0].parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
                    used = parts[1].parse::<u64>().ok().map(|m| m * 1024 * 1024);
                    total = parts[2].parse::<u64>().ok().map(|m| m * 1024 * 1024);
                    temp = parts[3].parse::<u32>().ok();
                }
            }
        }
    }

    // Per-PID compute + graphics GPU % and VRAM MiB via `nvidia-smi pmon -c 1 -s um`
    let mut per_pid: HashMap<u32, (f32, u64)> = HashMap::new();
    if let Ok(o) = std::process::Command::new("nvidia-smi")
        .args(["pmon", "-c", "1", "-s", "um"])
        .output()
    {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            for line in s.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = trimmed.split_whitespace().collect();
                // Format: gpu pid type sm mem enc dec jpg ofa fb command (fb is col[len-2] or col[9])
                if cols.len() >= 6 {
                    if let Ok(pid) = cols[1].parse::<u32>() {
                        let sm = cols[3].parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
                        let fb_mib = cols[cols.len() - 2].parse::<u64>().unwrap_or(0);
                        let e = per_pid.entry(pid).or_insert((0.0, 0));
                        e.0 = (e.0 + sm).clamp(0.0, 100.0);
                        e.1 = e.1.saturating_add(fb_mib * 1024 * 1024);
                    }
                }
            }
        }
    }

    (load, used, total, temp, per_pid)
}

fn clean_appimage_stem(raw: &str) -> Option<String> {
    let fname = Path::new(raw).file_name()?.to_string_lossy();
    let stem = fname
        .strip_suffix(".AppImage")
        .or_else(|| fname.strip_suffix(".appimage"))
        .unwrap_or(&fname);
    let base = stem.split(['-', '_']).next().unwrap_or(stem).trim();
    if !base.is_empty() && !base.eq_ignore_ascii_case("apprun") {
        Some(base.to_string())
    } else if !stem.is_empty() && !stem.eq_ignore_ascii_case("apprun") {
        Some(stem.to_string())
    } else {
        None
    }
}

fn desktop_name_in_dir(dir: &Path) -> Option<String> {
    let rd = fs::read_dir(dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
            if let Ok(txt) = fs::read_to_string(&p) {
                for line in txt.lines() {
                    if let Some(name) = line.strip_prefix("Name=") {
                        let name = name.trim();
                        if !name.is_empty() {
                            return Some(name.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

fn name_from_appdir(appdir: &Path) -> Option<String> {
    if let Some(n) = desktop_name_in_dir(appdir) {
        return Some(n);
    }
    let fname = appdir.file_name()?.to_string_lossy();
    if let Some(rest) = fname.strip_prefix(".mount_") {
        let stripped = if rest.len() > 6 { &rest[..rest.len() - 6] } else { rest };
        let clean = stripped.trim_end_matches(['-', '_', '.']);
        if !clean.is_empty() {
            return Some(clean.to_string());
        }
    }
    let dir_name = if fname == "squashfs-root" {
        appdir.parent()?.file_name()?.to_string_lossy()
    } else {
        fname
    };
    if !dir_name.is_empty() && !matches!(dir_name.as_ref(), "usr" | "bin" | "opt" | "lib" | "tmp") {
        Some(dir_name.to_string())
    } else {
        None
    }
}

/// Resolve a friendly app name for `/proc/<pid>`, fixing AppImages whose `/proc/<pid>/comm`
/// is literally `AppRun` or `AppRun.wrapped` by checking `APPDIR/*.desktop`, `APPIMAGE`, `cmdline`, and `exe`.
fn resolve_proc_name(proc_dir: &Path, pid: u32) -> String {
    let comm = read_trim(&proc_dir.join("comm"));
    let low = comm.to_ascii_lowercase();
    let is_apprun = low.is_empty() || low == "apprun" || low.starts_with("apprun.") || low.starts_with("apprun-");
    if !is_apprun {
        return comm;
    }

    // 1) Check `/proc/<pid>/environ` for APPDIR (*.desktop Name=) or APPIMAGE filename
    if let Ok(raw_env) = fs::read(proc_dir.join("environ")) {
        let mut appimage_val: Option<String> = None;
        let mut appdir_val: Option<String> = None;
        let mut argv0_val: Option<String> = None;
        for entry in raw_env.split(|&b| b == 0) {
            if let Ok(s) = std::str::from_utf8(entry) {
                if let Some(v) = s.strip_prefix("APPDIR=") {
                    appdir_val = Some(v.to_string());
                } else if let Some(v) = s.strip_prefix("APPIMAGE=") {
                    appimage_val = Some(v.to_string());
                } else if let Some(v) = s.strip_prefix("ARGV0=") {
                    argv0_val = Some(v.to_string());
                }
            }
        }
        if let Some(ref ad) = appdir_val {
            if let Some(n) = name_from_appdir(Path::new(ad)) {
                return n;
            }
        }
        if let Some(ref ai) = appimage_val {
            if let Some(n) = clean_appimage_stem(ai) {
                return n;
            }
        }
        if let Some(ref a0) = argv0_val {
            if let Some(n) = clean_appimage_stem(a0) {
                return n;
            }
        }
    }

    // 2) Check `/proc/<pid>/cmdline` argv[0] (works for extracted AppImages without APPIMAGE env)
    if let Ok(raw_cmd) = fs::read(proc_dir.join("cmdline")) {
        if let Some(arg0_bytes) = raw_cmd.split(|&b| b == 0).next() {
            if let Ok(arg0) = std::str::from_utf8(arg0_bytes) {
                let p = Path::new(arg0);
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    let fl = fname.to_ascii_lowercase();
                    if fl == "apprun" || fl.starts_with("apprun.") || fl.starts_with("apprun-") {
                        if let Some(parent) = p.parent() {
                            if let Some(n) = name_from_appdir(parent) {
                                return n;
                            }
                        }
                    } else if let Some(n) = clean_appimage_stem(arg0) {
                        return n;
                    }
                }
            }
        }
    }

    // 3) Check `/proc/<pid>/exe` symlink target
    if let Ok(exe) = fs::read_link(proc_dir.join("exe")) {
        if let Some(fname) = exe.file_name().and_then(|s| s.to_str()) {
            let fl = fname.to_ascii_lowercase();
            if !fl.starts_with("apprun") && !fl.is_empty() {
                return fname.to_string();
            }
        }
        if let Some(parent) = exe.parent() {
            if let Some(n) = name_from_appdir(parent) {
                return n;
            }
        }
    }

    if comm.is_empty() { format!("pid {pid}") } else { comm }
}


/// Idle compositor / system daemons that hold `/dev/nvidia*` for HDMI hotplug readiness
/// without actively rendering on the dGPU. Ignoring them for background `nvidia-smi`
/// polling lets the RTX 5050 enter D3cold (0W) automatically when HDMI is unplugged.
fn is_idle_compositor_proc(name: &str) -> bool {
    matches!(
        name,
        "niri" | "Xwayland" | "nvidia-powerd" | "systemd-logind" | "systemd"
    )
}

fn scan_now(mut hist: ScanHistory) -> (GpuProcSnapshot, ScanHistory) {
    let now = Instant::now();
    let dt_secs = hist
        .prev_at
        .map(|t| now.duration_since(t).as_secs_f64())
        .unwrap_or(0.0);
    let dt_ns = dt_secs * 1_000_000_000.0;
    let dt_ms = dt_secs * 1000.0;

    let mut snap = GpuProcSnapshot::default();
    let mut intel_nodes: HashSet<String> = HashSet::new();
    let mut nv_nodes: HashSet<String> = HashSet::new();
    let mut nv_pci_dir: Option<PathBuf> = None;
    let mut intel_pci_dirs: Vec<PathBuf> = Vec::new();
    let mut intel_cards: Vec<String> = Vec::new();

    if let Ok(rd) = fs::read_dir("/sys/bus/pci/devices") {
        for ent in rd.flatten() {
            let dir = ent.path();
            let class = read_trim(&dir.join("class"));
            if !class.starts_with("0x03") {
                continue;
            }
            let vendor = read_trim(&dir.join("vendor")).to_lowercase();
            if vendor == "0x8086" {
                snap.has_intel = true;
                let (nodes, cards) = drm_nodes_for_pci(&dir);
                for n in nodes {
                    intel_nodes.insert(n);
                }
                intel_cards.extend(cards);
                intel_pci_dirs.push(dir);
            } else if vendor == "0x10de" {
                snap.has_nvidia = true;
                let (nodes, _) = drm_nodes_for_pci(&dir);
                for n in nodes {
                    nv_nodes.insert(n);
                }
                nv_pci_dir = Some(dir);
            }
        }
    }

    // Strictly zero-wakeup power state check for NVIDIA dGPU
    if let Some(ref dir) = nv_pci_dir {
        let rt = read_trim(&dir.join("power/runtime_status"));
        let ps = read_trim(&dir.join("power_state"));
        snap.nv_power_state = if !ps.is_empty() { ps.clone() } else { rt.clone() };
        snap.nv_d3cold = rt == "suspended" || ps.eq_ignore_ascii_case("D3cold");
    }

    let check_nv = snap.has_nvidia && !snap.nv_d3cold;

    // Scan `/proc/<pid>/fd` + Intel `/proc/<pid>/fdinfo/<fd>` (pure procfs, zero dGPU wakeup)
    let mut new_client_ns: HashMap<(u32, u64), u64> = HashMap::new();
    let mut intel_map: BTreeMap<String, GpuProcEntry> = BTreeMap::new();
    let mut nv_pids: Vec<(u32, String)> = Vec::new();
    let mut intel_drm_mem_total: u64 = 0;
    let mut intel_fdinfo_pct_sum: f32 = 0.0;

    if let Ok(rd) = fs::read_dir("/proc") {
        for ent in rd.flatten() {
            let fname = ent.file_name();
            let Some(pid) = fname.to_string_lossy().parse::<u32>().ok() else {
                continue;
            };
            let fd_dir = ent.path().join("fd");
            let Ok(fds) = fs::read_dir(&fd_dir) else {
                continue;
            };
            let mut uses_intel = false;
            let mut uses_nv = false;
            let mut seen_clients: HashSet<u64> = HashSet::new();
            let mut proc_intel_pct = 0.0_f32;
            let mut proc_intel_mem: u64 = 0;

            for fd in fds.flatten() {
                let Ok(target) = fs::read_link(fd.path()) else {
                    continue;
                };
                let tstr = target.to_string_lossy();
                if intel_nodes.contains(tstr.as_ref()) {
                    uses_intel = true;
                    let fd_name = fd.file_name();
                    let fdinfo_p = ent.path().join("fdinfo").join(&fd_name);
                    if let Some((cid, eng_ns, mem_b)) = parse_drm_fdinfo(&fdinfo_p) {
                        if seen_clients.insert(cid) {
                            if eng_ns > 0 {
                                if let Some(&prev_ns) = hist.prev_client_ns.get(&(pid, cid)) {
                                    if eng_ns >= prev_ns && dt_ns >= 100_000_000.0 {
                                        let pct = (((eng_ns - prev_ns) as f64 / dt_ns) * 100.0)
                                            .clamp(0.0, 100.0) as f32;
                                        proc_intel_pct = (proc_intel_pct + pct).clamp(0.0, 100.0);
                                    }
                                }
                                new_client_ns.insert((pid, cid), eng_ns);
                            }
                            proc_intel_mem = proc_intel_mem.saturating_add(mem_b);
                        }
                    }
                } else if check_nv && !uses_nv {
                    if nv_nodes.contains(tstr.as_ref()) || tstr.starts_with("/dev/nvidia") {
                        uses_nv = true;
                    }
                }
            }
            if !uses_intel && !uses_nv {
                continue;
            }
            let name = resolve_proc_name(&ent.path(), pid);
            if uses_intel {
                intel_drm_mem_total = intel_drm_mem_total.saturating_add(proc_intel_mem);
                intel_fdinfo_pct_sum += proc_intel_pct;
                let e = intel_map.entry(name.clone()).or_insert_with(|| GpuProcEntry {
                    name: name.clone(),
                    count: 0,
                    pid,
                    pct: 0.0,
                    mem_bytes: 0,
                });
                e.count += 1;
                e.pct = (e.pct + proc_intel_pct).clamp(0.0, 100.0);
                e.mem_bytes = e.mem_bytes.saturating_add(proc_intel_mem);
            }
            if uses_nv {
                nv_pids.push((pid, name));
            }
        }
    }

    // Intel overall hardware load % via RC6 idle residency delta (fallback: sum of DRM fdinfo %)
    let cur_rc6 = read_intel_rc6_ms(&intel_pci_dirs, &intel_cards);
    let rc6_load = match (cur_rc6, hist.prev_rc6_ms) {
        (Some(cur), Some(prev)) if cur >= prev && dt_ms >= 100.0 => {
            let idle = ((cur - prev) as f64 / dt_ms).clamp(0.0, 1.0);
            Some(((1.0 - idle) * 100.0).clamp(0.0, 100.0) as f32)
        }
        _ => None,
    };
    snap.intel_load_pct = rc6_load
        .unwrap_or_else(|| intel_fdinfo_pct_sum.clamp(0.0, 100.0));

    // Intel iGPU memory used / total / free (sysfs VRAM -> DRM fdinfo resident pool -> shared RAM)
    let mut sysfs_used = None;
    let mut sysfs_total = None;
    for dir in &intel_pci_dirs {
        sysfs_used = sysfs_used
            .or_else(|| read_u64(&dir.join("mem_info_vram_used")))
            .or_else(|| read_u64(&dir.join("mem_info_vis_vram_used")));
        sysfs_total = sysfs_total
            .or_else(|| read_u64(&dir.join("mem_info_vram_total")))
            .or_else(|| read_u64(&dir.join("mem_info_vis_vram_total")));
    }
    let (sys_total, sys_avail) = read_sys_meminfo();
    if let (Some(u), Some(t)) = (sysfs_used, sysfs_total) {
        snap.intel_used_bytes = Some(u);
        snap.intel_total_bytes = Some(t);
        snap.intel_free_bytes = Some(t.saturating_sub(u));
        snap.intel_mem_label = "VRAM".into();
    } else if intel_drm_mem_total > 0 {
        let pool_total = sys_total.map(|t| t / 2);
        let pool_free = match (pool_total, sys_avail) {
            (Some(pt), Some(av)) => Some(pt.saturating_sub(intel_drm_mem_total).min(av)),
            (Some(pt), None) => Some(pt.saturating_sub(intel_drm_mem_total)),
            _ => None,
        };
        snap.intel_used_bytes = Some(intel_drm_mem_total);
        snap.intel_total_bytes = pool_total;
        snap.intel_free_bytes = pool_free;
        snap.intel_mem_label = "GPU Mem".into();
    } else if let (Some(t), Some(av)) = (sys_total, sys_avail) {
        snap.intel_used_bytes = Some(t.saturating_sub(av));
        snap.intel_total_bytes = Some(t);
        snap.intel_free_bytes = Some(av);
        snap.intel_mem_label = "Shared".into();
    }

    // NVIDIA dGPU metrics: ONLY query nvidia-smi when awake AND at least 1 process holds the dGPU!
    let mut nv_map: BTreeMap<String, GpuProcEntry> = BTreeMap::new();
    if snap.has_nvidia {
        if !snap.nv_d3cold && nv_pids.iter().any(|p| !is_idle_compositor_proc(&p.1)) {
            let (load, used, total, temp, per_pid) = query_nvidia_active();
            snap.nv_load_pct = load;
            snap.nv_temp_c = temp;
            snap.nv_used_bytes = used;
            if total.is_some() {
                hist.cached_nv_total = total;
            }
            let tot = total.or(hist.cached_nv_total);
            snap.nv_total_bytes = tot;
            snap.nv_free_bytes = match (used, tot) {
                (Some(u), Some(t)) => Some(t.saturating_sub(u)),
                _ => None,
            };
            for (pid, name) in nv_pids {
                let (ppct, pmem) = per_pid.get(&pid).copied().unwrap_or((0.0, 0));
                let e = nv_map.entry(name.clone()).or_insert_with(|| GpuProcEntry {
                    name,
                    count: 0,
                    pid,
                    pct: 0.0,
                    mem_bytes: 0,
                });
                e.count += 1;
                e.pct = (e.pct + ppct).clamp(0.0, 100.0);
                e.mem_bytes = e.mem_bytes.saturating_add(pmem);
            }
        } else if snap.nv_d3cold {
            snap.nv_load_pct = 0.0;
            snap.nv_used_bytes = Some(0);
            snap.nv_total_bytes = hist.cached_nv_total;
            snap.nv_free_bytes = hist.cached_nv_total;
        } else {
            // Awake with 0 user apps: do NOT run nvidia-smi so RTD3 can sleep back to D3cold!
            snap.nv_load_pct = 0.0;
            snap.nv_used_bytes = Some(0);
            snap.nv_total_bytes = hist.cached_nv_total;
            snap.nv_free_bytes = hist.cached_nv_total;
        }
    }

    let mut intel_procs: Vec<GpuProcEntry> = intel_map.into_values().collect();
    intel_procs.sort_by(|a, b| {
        b.pct
            .partial_cmp(&a.pct)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.mem_bytes.cmp(&a.mem_bytes))
            .then(a.name.cmp(&b.name))
    });
    let mut nvidia_procs: Vec<GpuProcEntry> = nv_map.into_values().collect();
    nvidia_procs.sort_by(|a, b| {
        b.pct
            .partial_cmp(&a.pct)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.mem_bytes.cmp(&a.mem_bytes))
            .then(a.name.cmp(&b.name))
    });

    snap.intel_procs = intel_procs;
    snap.nvidia_procs = nvidia_procs;

    hist.prev_at = Some(now);
    hist.prev_rc6_ms = cur_rc6;
    hist.prev_client_ns = new_client_ns;
    (snap, hist)
}

fn draw_meter_bar(ui: &mut Ui, r: R, frac: f32, col: C, track: C) {
    let rad = (r.h / 2).max(2);
    ui.cv.rounded_fill(r, rad, track);
    let fill_w = ((r.w as f32 * frac.clamp(0.0, 1.0)).round() as i32).min(r.w);
    if fill_w > 0 {
        ui.cv.rounded_fill(R::new(r.x, r.y, fill_w.max(rad * 2).min(r.w), r.h), rad, col);
    }
}

/// Horizontal bar module: blue Intel iGPU % pill + green NVIDIA dGPU % pill (only when active).
pub fn bar(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    maybe_scan(false);
    let snap = snapshot();
    let i_lbl = format!("IGPU {:.0}%", snap.intel_load_pct.round());
    let show_nv = snap.has_nvidia && !snap.nv_d3cold;
    let nv_lbl = format!("NV {:.0}%", snap.nv_load_pct.round());

    let iw = ui.f.width(PX, &i_lbl) + 12;
    let nw = if show_nv { ui.f.width(PX, &nv_lbl) + 12 } else { 0 };
    let gap = if show_nv { 6 } else { 0 };
    let total_w = iw + gap + nw;

    if !measure {
        let full_r = R::new(x - 2, 0, total_w + 4, h - 1);
        let hov = ui.hover(full_r) || st.popup_is("gpuproc");
        let py = (h - 20) / 2;

        let ir = R::new(x, py, iw, 20);
        ui.cv.rounded_fill(ir, 5, INTEL_BLUE.alpha(if hov { 0.24 } else { 0.14 }));
        ui.cv.rounded_outline(ir, 5, 1, INTEL_BLUE.alpha(if hov { 0.90 } else { 0.55 }));
        ui.cv.text_center(ui.f, PX, ir, &i_lbl, INTEL_BLUE);

        if show_nv {
            let nr = R::new(ir.right() + gap, py, nw, 20);
            ui.cv.rounded_fill(nr, 5, NVIDIA_GREEN.alpha(if hov { 0.24 } else { 0.14 }));
            ui.cv.rounded_outline(nr, 5, 1, NVIDIA_GREEN.alpha(if hov { 0.90 } else { 0.55 }));
            ui.cv.text_center(ui.f, PX, nr, &nv_lbl, NVIDIA_GREEN);
        }
        ui.zone(full_r, Act::Popup("gpuproc"), Cur::Pointer);
    }
    total_w
}

/// Vertical bar module: stacked blue Intel % + green NVIDIA % (when awake).
pub fn vbar(ui: &mut Ui, st: &State, x: i32, w: i32, y: i32, measure: bool) -> i32 {
    maybe_scan(false);
    let snap = snapshot();
    let show_nv = snap.has_nvidia && !snap.nv_d3cold;
    let total_h = if show_nv { 42 } else { 20 };
    if !measure {
        let full_r = R::new(x, y - 2, w, total_h + 4);
        let hov = ui.hover(full_r) || st.popup_is("gpuproc");
        let i_lbl = format!("{:.0}%", snap.intel_load_pct.round());
        let ir = R::new(x + 2, y, w - 4, 18);
        ui.cv.rounded_fill(ir, 4, INTEL_BLUE.alpha(if hov { 0.24 } else { 0.14 }));
        ui.cv.rounded_outline(ir, 4, 1, INTEL_BLUE.alpha(0.65));
        ui.cv.text_center(ui.f, PX, ir, &i_lbl, INTEL_BLUE);
        if show_nv {
            let n_lbl = format!("{:.0}%", snap.nv_load_pct.round());
            let nr = R::new(x + 2, y + 22, w - 4, 18);
            ui.cv.rounded_fill(nr, 4, NVIDIA_GREEN.alpha(if hov { 0.24 } else { 0.14 }));
            ui.cv.rounded_outline(nr, 4, 1, NVIDIA_GREEN.alpha(0.65));
            ui.cv.text_center(ui.f, PX, nr, &n_lbl, NVIDIA_GREEN);
        }
        ui.zone(full_r, Act::Popup("gpuproc"), Cur::Pointer);
    }
    total_h
}

pub fn popup_h(_st: &State) -> i32 {
    let snap = snapshot();
    let intel_rows = snap.intel_procs.len().clamp(1, 8) as i32;
    let nv_rows = if !snap.has_nvidia {
        0
    } else if snap.nv_d3cold || snap.nvidia_procs.is_empty() {
        1
    } else {
        snap.nvidia_procs.len().clamp(1, 6) as i32
    };
    // Header(44) + Intel(hdr 28 + load 28 + mem 28 + rows*26) + gap(12) + NV(hdr 28 + load 28 + mem 28 + rows*26) + pad(16)
    let intel_sec = 28 + 28 + 28 + intel_rows * 26;
    let nv_sec = if snap.has_nvidia { 12 + 28 + 28 + 28 + nv_rows * 26 } else { 0 };
    44 + intel_sec + nv_sec + 18
}

pub fn popup(ui: &mut Ui, _st: &State, b: R) {
    maybe_scan(false);
    let snap = snapshot();
    let t = ui.t;
    let sub = if !snap.has_nvidia {
        "Intel iGPU".to_string()
    } else if snap.nv_d3cold {
        "dGPU D3cold · 0W".to_string()
    } else {
        "dGPU active".to_string()
    };
    let mut y = crate::popups::head(ui, b, "screen", "GPU Monitor", &sub);

    // ── Intel iGPU Section (Blue) ───────────────────────────────────────────
    let i_hdr = R::new(b.x, y, b.w, 24);
    ui.cv.rounded_fill(i_hdr, 6, INTEL_BLUE.alpha(0.14));
    ui.cv.rounded_outline(i_hdr, 6, 1, INTEL_BLUE.alpha(0.55));
    ui.cv.rounded_fill(R::new(i_hdr.x + 8, i_hdr.y + 8, 8, 8), 4, INTEL_BLUE);
    ui.cv.text_in(ui.f, PX, R::new(i_hdr.x + 22, i_hdr.y, i_hdr.w - 130, i_hdr.h), "INTEL iGPU", INTEL_BLUE);
    let i_hdr_r = format!("{:.0}% · {} apps", snap.intel_load_pct.round(), snap.intel_procs.len());
    ui.cv.text_right(ui.f, PX, R::new(i_hdr.right() - 120, i_hdr.y, 112, i_hdr.h), &i_hdr_r, INTEL_BLUE);
    y += 28;

    // Intel GPU Utilization % + bar
    let i_load_txt = format!("Usage: {:.0}%", snap.intel_load_pct.round());
    let i_free_pct = (100.0 - snap.intel_load_pct).clamp(0.0, 100.0);
    let i_idle_txt = format!("{:.0}% free", i_free_pct.round());
    ui.cv.text_in(ui.f, PX, R::new(b.x + 4, y, b.w - 90, 15), &i_load_txt, t.text);
    ui.cv.text_right(ui.f, PX, R::new(b.right() - 86, y, 82, 15), &i_idle_txt, INTEL_BLUE.alpha(0.85));
    draw_meter_bar(ui, R::new(b.x + 4, y + 18, b.w - 8, 5), snap.intel_load_pct / 100.0, INTEL_BLUE, t.surface_hi);
    y += 28;

    // Intel GPU Memory Used / Total / Free / % + bar
    let (i_mem_l, i_mem_r, i_mem_frac) = match (snap.intel_used_bytes, snap.intel_total_bytes, snap.intel_free_bytes) {
        (Some(u), Some(tot), Some(fr)) if tot > 0 => {
            let pct = (u as f32 / tot as f32).clamp(0.0, 1.0);
            (
                format!("{}: {} / {} ({:.0}%)", snap.intel_mem_label, fmt_mem(u), fmt_mem(tot), pct * 100.0),
                format!("{} free", fmt_mem(fr)),
                pct,
            )
        }
        _ => (format!("{}: n/a", snap.intel_mem_label), String::new(), 0.0),
    };
    ui.cv.text_in(ui.f, PX, R::new(b.x + 4, y, b.w - 96, 15), &i_mem_l, t.text_dim);
    ui.cv.text_right(ui.f, PX, R::new(b.right() - 92, y, 88, 15), &i_mem_r, INTEL_BLUE.alpha(0.90));
    draw_meter_bar(ui, R::new(b.x + 4, y + 18, b.w - 8, 5), i_mem_frac, INTEL_BLUE.alpha(0.85), t.surface_hi);
    y += 28;

    if snap.intel_procs.is_empty() {
        ui.cv.text_in(ui.f, PX, R::new(b.x + 10, y, b.w - 20, 22), "No active Intel iGPU apps", t.text_faint);
        y += 26;
    } else {
        for p in snap.intel_procs.iter().take(8) {
            let rr = R::new(b.x, y, b.w, 24);
            ui.cv.pxbox(rr, &BoxStyle::new(t.surface, INTEL_BLUE.alpha(0.28)));
            ui.cv.fill(R::new(rr.x, rr.y + 3, 2, rr.h - 6), INTEL_BLUE);
            let stat = if p.pct >= 0.5 && p.mem_bytes > 0 {
                format!("{:.0}% · {}", p.pct.round(), fmt_mem(p.mem_bytes))
            } else if p.mem_bytes > 0 {
                fmt_mem(p.mem_bytes)
            } else if p.pct >= 0.5 {
                format!("{:.0}%", p.pct.round())
            } else if p.count > 1 {
                format!("×{}", p.count)
            } else {
                format!("pid {}", p.pid)
            };
            ui.cv.text_in(ui.f, PX, R::new(rr.x + 10, rr.y, rr.w - 118, rr.h), &p.name, t.text_hi);
            ui.cv.text_right(ui.f, PX, R::new(rr.right() - 106, rr.y, 98, rr.h), &stat, INTEL_BLUE);
            y += 26;
        }
    }

    // ── NVIDIA dGPU Section (Green, strictly zero-wakeup for D3cold) ────────
    if snap.has_nvidia {
        y += 12;
        let n_hdr = R::new(b.x, y, b.w, 24);
        let n_alpha = if snap.nv_d3cold { 0.08 } else { 0.14 };
        ui.cv.rounded_fill(n_hdr, 6, NVIDIA_GREEN.alpha(n_alpha));
        ui.cv.rounded_outline(n_hdr, 6, 1, NVIDIA_GREEN.alpha(if snap.nv_d3cold { 0.35 } else { 0.65 }));
        ui.cv.rounded_fill(
            R::new(n_hdr.x + 8, n_hdr.y + 8, 8, 8),
            4,
            NVIDIA_GREEN.alpha(if snap.nv_d3cold { 0.45 } else { 1.0 }),
        );
        ui.cv.text_in(ui.f, PX, R::new(n_hdr.x + 22, n_hdr.y, n_hdr.w - 140, n_hdr.h), "NVIDIA dGPU", NVIDIA_GREEN);
        let n_tag = if snap.nv_d3cold {
            "D3cold · 0W".to_string()
        } else if let Some(tc) = snap.nv_temp_c {
            format!("{:.0}% · {tc}°C", snap.nv_load_pct.round())
        } else {
            format!("{:.0}% · {} apps", snap.nv_load_pct.round(), snap.nvidia_procs.len())
        };
        ui.cv.text_right(ui.f, PX, R::new(n_hdr.right() - 128, n_hdr.y, 120, n_hdr.h), &n_tag, NVIDIA_GREEN);
        y += 28;

        // NVIDIA GPU Utilization % + bar
        let n_load_l = if snap.nv_d3cold {
            "Usage: 0% (D3cold asleep)".to_string()
        } else {
            format!("Usage: {:.0}%", snap.nv_load_pct.round())
        };
        let n_load_r = format!("{:.0}% free", (100.0 - snap.nv_load_pct).clamp(0.0, 100.0).round());
        ui.cv.text_in(ui.f, PX, R::new(b.x + 4, y, b.w - 90, 15), &n_load_l, t.text);
        ui.cv.text_right(ui.f, PX, R::new(b.right() - 86, y, 82, 15), &n_load_r, NVIDIA_GREEN.alpha(0.85));
        draw_meter_bar(ui, R::new(b.x + 4, y + 18, b.w - 8, 5), snap.nv_load_pct / 100.0, NVIDIA_GREEN, t.surface_hi);
        y += 28;

        // NVIDIA VRAM Used / Total / Free / % + bar
        let (n_mem_l, n_mem_r, n_mem_frac) = match (snap.nv_used_bytes, snap.nv_total_bytes, snap.nv_free_bytes) {
            (Some(u), Some(tot), Some(fr)) if tot > 0 => {
                let pct = (u as f32 / tot as f32).clamp(0.0, 1.0);
                (
                    format!("VRAM: {} / {} ({:.0}%)", fmt_mem(u), fmt_mem(tot), pct * 100.0),
                    format!("{} free", fmt_mem(fr)),
                    pct,
                )
            }
            _ => (
                if snap.nv_d3cold {
                    "VRAM: 0M used (asleep · 0W)".to_string()
                } else {
                    "VRAM: idle (no active apps)".to_string()
                },
                "100% free".to_string(),
                0.0,
            ),
        };
        ui.cv.text_in(ui.f, PX, R::new(b.x + 4, y, b.w - 96, 15), &n_mem_l, t.text_dim);
        ui.cv.text_right(ui.f, PX, R::new(b.right() - 92, y, 88, 15), &n_mem_r, NVIDIA_GREEN.alpha(0.90));
        draw_meter_bar(ui, R::new(b.x + 4, y + 18, b.w - 8, 5), n_mem_frac, NVIDIA_GREEN.alpha(0.85), t.surface_hi);
        y += 28;

        if snap.nv_d3cold {
            let rr = R::new(b.x, y, b.w, 24);
            ui.cv.pxbox(rr, &BoxStyle::new(t.surface, NVIDIA_GREEN.alpha(0.20)));
            ui.cv.text_in(ui.f, PX, R::new(rr.x + 10, rr.y, rr.w - 20, rr.h), "Suspended (D3cold) — kept asleep (0W)", t.text_dim);
        } else if snap.nvidia_procs.is_empty() {
            let rr = R::new(b.x, y, b.w, 24);
            ui.cv.pxbox(rr, &BoxStyle::new(t.surface, NVIDIA_GREEN.alpha(0.25)));
            ui.cv.text_in(ui.f, PX, R::new(rr.x + 10, rr.y, rr.w - 20, rr.h), "Awake (idle — letting RTD3 sleep)", t.text_dim);
        } else {
            for p in snap.nvidia_procs.iter().take(6) {
                let rr = R::new(b.x, y, b.w, 24);
                ui.cv.pxbox(rr, &BoxStyle::new(t.surface, NVIDIA_GREEN.alpha(0.35)));
                ui.cv.fill(R::new(rr.x, rr.y + 3, 2, rr.h - 6), NVIDIA_GREEN);
                let stat = if p.pct >= 0.5 && p.mem_bytes > 0 {
                    format!("{:.0}% · {}", p.pct.round(), fmt_mem(p.mem_bytes))
                } else if p.mem_bytes > 0 {
                    fmt_mem(p.mem_bytes)
                } else if p.pct >= 0.5 {
                    format!("{:.0}%", p.pct.round())
                } else if p.count > 1 {
                    format!("×{}", p.count)
                } else {
                    format!("pid {}", p.pid)
                };
                ui.cv.text_in(ui.f, PX, R::new(rr.x + 10, rr.y, rr.w - 118, rr.h), &p.name, t.text_hi);
                ui.cv.text_right(ui.f, PX, R::new(rr.right() - 106, rr.y, 98, rr.h), &stat, NVIDIA_GREEN);
                y += 26;
            }
        }
    }
}
