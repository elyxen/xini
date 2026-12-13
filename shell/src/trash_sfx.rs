// Trash sound effects (KDE Dolphin style) + live trash state via Linux inotify.
// Zero idle CPU: blocks in poll() on ~/.local/share/Trash/files and wakes only on trash changes.
// Sound lookup order:
//   1. ~/.config/yami/sounds/trash-{empty,put}.{oga,ogg,wav,mp3,flac}
//   2. System sound themes (KDE Ocean / Oxygen / Freedesktop / Yaru)
//   3. Built-in DSP-synthesized paper-crumple / bin-drop WAV cached in $XDG_RUNTIME_DIR (tmpfs)

use crate::app::Msg;
use calloop::channel::Sender;
use std::collections::HashSet;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static ENABLED: AtomicBool = AtomicBool::new(true);
static LAST_PLAY: Mutex<Option<Instant>> = Mutex::new(None);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

#[derive(Clone, Copy)]
enum SfxKind {
    Put,
    Empty,
}

fn trash_dirs() -> (PathBuf, PathBuf) {
    let root = crate::config::data_dir().join("Trash");
    (root.join("files"), root.join("info"))
}

fn list_entries(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Start the 0%-idle-CPU inotify watcher thread for `~/.local/share/Trash/files`.
pub fn spawn(tx: Sender<Msg>) {
    let _ = std::thread::Builder::new().name("trash-sfx".into()).spawn(move || {
        watch(tx);
    });
}

fn add_watch(fd: i32, dir: &Path) -> i32 {
    let Ok(c) = CString::new(dir.as_os_str().as_encoded_bytes()) else {
        return -1;
    };
    let mask = libc::IN_CREATE
        | libc::IN_MOVED_TO
        | libc::IN_DELETE
        | libc::IN_MOVED_FROM
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;
    // SAFETY: fd is our private inotify descriptor and c is NUL-terminated.
    unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask) }
}

fn watch(tx: Sender<Msg>) {
    let (files_dir, info_dir) = trash_dirs();
    let _ = std::fs::create_dir_all(&files_dir);
    let _ = std::fs::create_dir_all(&info_dir);

    let mut prev = list_entries(&files_dir);
    let _ = tx.send(Msg::Trash(!prev.is_empty()));

    // SAFETY: private inotify fd owned solely by this thread.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let mut wd = add_watch(fd, &files_dir);
    let mut buf = [0u8; 4096];

    loop {
        if wd < 0 {
            std::thread::sleep(Duration::from_secs(5));
            let _ = std::fs::create_dir_all(&files_dir);
            wd = add_watch(fd, &files_dir);
            continue;
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let r = unsafe { libc::poll(&mut pfd, 1, -1) };
        if r < 0 {
            continue;
        }
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n <= 0 {
            continue;
        }
        // Coalesce multi-file trash or empty bursts into one crisp sound.
        std::thread::sleep(Duration::from_millis(95));
        let mut drain = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        while unsafe { libc::poll(&mut drain, 1, 0) } > 0 {
            let _ = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        }

        if !files_dir.exists() {
            let _ = std::fs::create_dir_all(&files_dir);
            wd = add_watch(fd, &files_dir);
        }

        let now = list_entries(&files_dir);
        let emptied = !prev.is_empty() && now.is_empty();
        let added = now.iter().any(|k| !prev.contains(k));

        if emptied {
            play_empty();
        } else if added {
            play_put();
        }

        if now.is_empty() != prev.is_empty() && tx.send(Msg::Trash(!now.is_empty())).is_err() {
            break;
        }
        prev = now;
    }

    unsafe { libc::close(fd) };
}

/// Safely empty `~/.local/share/Trash/{files,info}` in the background and play the Empty Trash SFX.
pub fn empty_trash(tx: Sender<Msg>) {
    let _ = std::thread::Builder::new().name("trash-empty".into()).spawn(move || {
        let (files_dir, info_dir) = trash_dirs();
        let had_items = !list_entries(&files_dir).is_empty();
        for dir in [&files_dir, &info_dir] {
            if !yami_px::trash::own_dir(dir) {
                continue;
            }
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if let Ok(md) = std::fs::symlink_metadata(&p) {
                    if md.is_dir() && !md.file_type().is_symlink() {
                        let _ = std::fs::remove_dir_all(&p);
                    } else {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
        }
        if had_items {
            play_empty();
        }
        let _ = tx.send(Msg::Trash(false));
    });
}

pub fn play_empty() {
    play(SfxKind::Empty);
}

pub fn play_put() {
    play(SfxKind::Put);
}

fn play(kind: SfxKind) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(mut guard) = LAST_PLAY.lock() {
        let now = Instant::now();
        if guard.is_some_and(|t| now.duration_since(t) < Duration::from_millis(260)) {
            return;
        }
        *guard = Some(now);
    }
    let _ = std::thread::Builder::new().name("trash-play".into()).spawn(move || {
        let Some(path) = resolve_sound(kind) else {
            return;
        };
        play_file(&path);
    });
}

fn resolve_sound(kind: SfxKind) -> Option<PathBuf> {
    let base = match kind {
        SfxKind::Empty => "trash-empty",
        SfxKind::Put => "trash-put",
    };

    // 1. User override in ~/.config/yami/sounds/
    let user_dir = crate::config::config_dir().join("yami/sounds");
    for ext in ["oga", "ogg", "wav", "mp3", "flac"] {
        let p = user_dir.join(format!("{base}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }

    // 2. KDE Plasma Ocean / Oxygen / Freedesktop / Yaru system sound themes
    let sys_candidates: &[&str] = match kind {
        SfxKind::Empty => &[
            "/usr/share/sounds/ocean/stereo/trash-empty.oga",
            "/usr/share/sounds/ocean/stereo/trash-empty.ogg",
            "/usr/share/sounds/oxygen/stereo/trash-empty.ogg",
            "/usr/share/sounds/freedesktop/stereo/trash-empty.oga",
            "/usr/share/sounds/freedesktop/stereo/trash-empty.ogg",
            "/usr/share/sounds/Yaru/stereo/trash-empty.oga",
        ],
        SfxKind::Put => &[
            "/usr/share/sounds/ocean/stereo/trash-put.oga",
            "/usr/share/sounds/ocean/stereo/trash-put.ogg",
            "/usr/share/sounds/freedesktop/stereo/trash-put.oga",
            "/usr/share/sounds/freedesktop/stereo/trash-put.ogg",
        ],
    };
    for c in sys_candidates {
        let p = Path::new(c);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }

    // 3. Synthesized KDE-Dolphin-style WAV cached in RAM ($XDG_RUNTIME_DIR)
    ensure_synth_wav(kind)
}

fn play_file(path: &Path) {
    let run = |bin: &str, extra: &[&str]| -> bool {
        if !crate::proc::have(bin) {
            return false;
        }
        Command::new(bin)
            .args(extra)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };

    if run("pw-play", &[]) || run("paplay", &[]) {
        return;
    }
    if path.extension().and_then(|e| e.to_str()) == Some("wav") && run("aplay", &["-q"]) {
        return;
    }
    let _ = run("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet"]);
}

fn ensure_synth_wav(kind: SfxKind) -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let name = match kind {
        SfxKind::Empty => "yami-sfx-trash-empty-v1.wav",
        SfxKind::Put => "yami-sfx-trash-put-v1.wav",
    };
    let path = dir.join(name);
    if path.is_file() {
        return Some(path);
    }
    let wav = match kind {
        SfxKind::Empty => synth_empty_wav(),
        SfxKind::Put => synth_put_wav(),
    };
    std::fs::write(&path, wav).ok()?;
    Some(path)
}

struct Rng(u32);
impl Rng {
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        ((x as f32) / (u32::MAX as f32)) * 2.0 - 1.0
    }
}

struct Biquad {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn new() -> Self {
        Self { x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    fn bandpass(&mut self, x: f32, sr: f32, freq: f32, q: f32) -> f32 {
        let f = freq.clamp(80.0, 12_000.0);
        let q = q.clamp(0.5, 4.0);
        let w0 = 2.0 * std::f32::consts::PI * f / sr;
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = alpha / a0;
        let b2 = -alpha / a0;
        let a1 = (-2.0 * w0.cos()) / a0;
        let a2 = (1.0 - alpha) / a0;
        let y = b0 * x + b2 * self.x2 - a1 * self.y1 - a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn lowpass(&mut self, x: f32, sr: f32, freq: f32, q: f32) -> f32 {
        let f = freq.clamp(80.0, 12_000.0);
        let q = q.clamp(0.5, 3.0);
        let w0 = 2.0 * std::f32::consts::PI * f / sr;
        let c = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = ((1.0 - c) * 0.5) / a0;
        let b1 = (1.0 - c) / a0;
        let b2 = b0;
        let a1 = (-2.0 * c) / a0;
        let a2 = (1.0 - alpha) / a0;
        let y = b0 * x + b1 * self.x1 + b2 * self.x2 - a1 * self.y1 - a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

fn grain_env(t: f32, start: f32, attack: f32, decay: f32) -> f32 {
    if t < start {
        return 0.0;
    }
    let dt = t - start;
    if dt < attack {
        dt / attack.max(1e-4)
    } else {
        (-(dt - attack) / decay.max(1e-4)).exp()
    }
}

/// KDE-Dolphin-style crisp paper-crumple + airy descending swoosh (~390 ms).
fn synth_empty_wav() -> Vec<u8> {
    const SR: u32 = 44_100;
    let n = (SR as f32 * 0.39) as usize;
    let mut rng = Rng(0x5A17_C391);
    let mut bp1 = Biquad::new();
    let mut bp2 = Biquad::new();
    let mut lp = Biquad::new();
    let mut phase = 0.0f32;
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SR as f32;
        let noise = rng.next_f32();

        // Staggered paper crinkle bursts
        let e1 = grain_env(t, 0.000, 0.005, 0.036) * 0.65
            + grain_env(t, 0.058, 0.006, 0.042) * 0.90
            + grain_env(t, 0.125, 0.007, 0.050) * 0.78
            + grain_env(t, 0.205, 0.009, 0.065) * 0.50;
        let crinkle = bp1.bandpass(noise, SR as f32, 2900.0 - 900.0 * (t / 0.39), 1.6) * e1 * 0.42
            + bp2.bandpass(noise, SR as f32, 4600.0 - 1500.0 * (t / 0.39), 2.0) * e1 * 0.22;

        // Airy downward swoosh
        let sw_env = grain_env(t, 0.030, 0.045, 0.115);
        let sw_freq = 2500.0 * (-4.2 * t).exp() + 420.0;
        let swoosh = lp.lowpass(noise, SR as f32, sw_freq, 0.9) * sw_env * 0.32;

        // Soft bin settle thump near the end
        let thump_env = grain_env(t, 0.225, 0.004, 0.040);
        let f_thump = 185.0 - 85.0 * ((t - 0.225).max(0.0) / 0.10).min(1.0);
        phase += 2.0 * std::f32::consts::PI * f_thump / SR as f32;
        let thump = phase.sin() * thump_env * 0.11;

        let fade = ((1.0 - (t - 0.34).max(0.0) / 0.05).clamp(0.0, 1.0)) * (t / 0.004).min(1.0);
        let out = (crinkle + swoosh + thump) * fade * 0.85;
        samples.push((out.clamp(-0.95, 0.95) * 32_767.0) as i16);
    }
    encode_wav(SR, &samples)
}

/// Tactile soft paper-flick + gentle bin-drop resonance (~175 ms).
fn synth_put_wav() -> Vec<u8> {
    const SR: u32 = 44_100;
    let n = (SR as f32 * 0.175) as usize;
    let mut rng = Rng(0xA419_77D3);
    let mut bp = Biquad::new();
    let mut phase = 0.0f32;
    let mut samples = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f32 / SR as f32;
        let noise = rng.next_f32();

        // Crisp paper flick + soft settle rustle
        let flick_env = grain_env(t, 0.000, 0.003, 0.024) + grain_env(t, 0.046, 0.006, 0.032) * 0.45;
        let paper = bp.bandpass(noise, SR as f32, 3100.0 - 900.0 * (t / 0.175), 1.5) * flick_env * 0.34;

        // Soft hollow bin plop
        let drop_env = grain_env(t, 0.026, 0.004, 0.042);
        let dt = (t - 0.026).max(0.0);
        let f_drop = 340.0 * (-9.5 * dt).exp() + 150.0;
        phase += 2.0 * std::f32::consts::PI * f_drop / SR as f32;
        let plop = phase.sin() * drop_env * 0.22;

        let fade = ((1.0 - (t - 0.145).max(0.0) / 0.03).clamp(0.0, 1.0)) * (t / 0.003).min(1.0);
        let out = (paper + plop) * fade * 0.85;
        samples.push((out.clamp(-0.95, 0.95) * 32_767.0) as i16);
    }
    encode_wav(SR, &samples)
}

fn encode_wav(sr: u32, samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}
