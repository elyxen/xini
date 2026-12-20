// Графика в shm-буфер. В пиксельном стиле — только целые пиксели, без сглаживания; что меняется
// в других стилях (углы, тени, значки), решает style.rs.
// Буфер — ARGB8888 с предумноженной альфой (как ждёт wl_shm), цвет C — обычный 0xAARRGGBB.

use crate::font::{Fonts, Face};
use crate::style::{Corners, Shadow, Style};
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct C(pub u32);

impl C {
    pub const fn hex(rgb: u32) -> C {
        C(0xff000000 | rgb)
    }
    pub fn from_f(r: f32, g: f32, b: f32) -> C {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        C(0xff000000 | q(r) << 16 | q(g) << 8 | q(b))
    }
    pub fn a(self) -> u32 {
        self.0 >> 24
    }
    pub fn rgbf(self) -> (f32, f32, f32) {
        (((self.0 >> 16) & 255) as f32 / 255.0, ((self.0 >> 8) & 255) as f32 / 255.0, (self.0 & 255) as f32 / 255.0)
    }
    pub fn alpha(self, a: f32) -> C {
        C(self.0 & 0xffffff | ((a.clamp(0.0, 1.0) * 255.0).round() as u32) << 24)
    }
    /// умножить прозрачность
    pub fn fade(self, k: f32) -> C {
        C(self.0 & 0xffffff | ((self.a() as f32 * k.clamp(0.0, 1.0)).round() as u32) << 24)
    }
    pub fn lerp(self, o: C, t: f32) -> C {
        let t = t.clamp(0.0, 1.0);
        let ch = |s: u32| {
            let a = ((self.0 >> s) & 255) as f32;
            let b = ((o.0 >> s) & 255) as f32;
            ((a + (b - a) * t).round() as u32) << s
        };
        C(ch(24) | ch(16) | ch(8) | ch(0))
    }
    pub fn hex_str(self) -> String {
        format!("#{:06x}", self.0 & 0xffffff)
    }
    /// предумноженное значение для буфера
    pub fn premul(self) -> u32 {
        let a = self.a();
        if a == 255 {
            return self.0;
        }
        let m = |s: u32| (((self.0 >> s) & 255) * a + 127) / 255;
        a << 24 | m(16) << 16 | m(8) << 8 | m(0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl R {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> R {
        R { x, y, w, h }
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x as f64 && py >= self.y as f64 && px < (self.x + self.w) as f64 && py < (self.y + self.h) as f64
    }
    pub fn inset(&self, d: i32) -> R {
        R::new(self.x + d, self.y + d, (self.w - 2 * d).max(0), (self.h - 2 * d).max(0))
    }
    pub fn inter(&self, o: &R) -> R {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        R::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
    pub fn empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// Готовая картинка: предумноженные ARGB-пиксели
#[derive(Clone)]
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    pub ox: i32,
    pub oy: i32,
    clip: R,
    clips: Vec<R>,
    /// общая прозрачность (ступенчатое появление панелей)
    pub opacity: f32,
    /// где под поверхностью размывать фон: только сами стеклянные панели, без полей под тенью
    pub blur: Vec<R>,
    /// самый нижний край зон Ui с последнего сброса (до обрезки): так окно с прокруткой узнаёт,
    /// сколько содержимого нарисовала вкладка
    pub reach: i32,
    /// цвет жёсткой тени (из темы, set_shade)
    pub shade: C,
    /// тень у букв (виджеты прямо на обоях): каждая буква сначала этим цветом на «пиксель
    /// шрифта» ниже и правее
    pub text_shade: Option<C>,
    /// углы, тени, значки (style.rs)
    pub style: Style,
    /// tactile borderless 3D matte slab controls (Settings)
    pub slab_buttons: bool,
    /// translucent frosted-glass variant of tactile controls (Classic Glass Settings)
    pub slab_glass: bool,
}

/// проверка вёрстки для `shot --fit`: где лёг каждый текст (координаты буфера), под какой
/// обрезкой, в каком буфере и обрезан ли он многоточием или по числу строк
#[derive(Clone, Debug)]
pub struct Laid {
    pub r: R,
    pub clip: R,
    pub buf: usize,
    pub s: String,
    pub cut: bool,
    /// у обрезанного: сколько букв влезло (без многоточия)
    pub fit: usize,
    /// слой: диалог или фишка в руке поверх страницы начинают новый, тексты разных слоёв друг другу не мешают
    pub layer: u32,
}
static LAYER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static WATCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAID: std::sync::Mutex<Vec<Laid>> = std::sync::Mutex::new(Vec::new());

/// начать (или бросить) запись текстов; в обычной работе выключено и стоит один atomic load
pub fn watch_text(on: bool) {
    WATCH.store(on, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut l) = LAID.lock() {
        l.clear();
    }
}
pub fn take_text() -> Vec<Laid> {
    LAID.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}
/// дальше рисуется поверх уже нарисованного (диалог, перетаскиваемое): для проверки вёрстки это не наложение
pub fn text_layer() {
    LAYER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `shot --fit`: что не так с надписями, нарисованными с прошлого вызова: обрезана многоточием или по
/// числу строк, вылезла за свой клип, налезла на другую надпись того же слоя (тень той же строки — не наложение)
pub fn fit_report() -> Vec<String> {
    let laid = take_text();
    let vis: Vec<(R, &Laid)> = laid.iter().map(|l| (l.r.inter(&l.clip), l)).filter(|(r, _)| r.w > 0 && r.h > 0).collect();
    let mut out = vec![];
    for (_, l) in &vis {
        if l.cut && (l.s.contains("~/") || l.s.starts_with('/')) {
            // длинный путь и должен сокращаться многоточием
        } else if l.cut {
            out.push(format!("cut «{}» (fits {} of {})", l.s, l.fit, l.s.chars().count()));
        } else if l.r.x < l.clip.x || l.r.right() > l.clip.right() {
            out.push(format!("past the edge «{}»", l.s));
        }
    }
    // наложение считается по буквам, не по строке: у строки сверху и снизу поля, две строки подряд
    // (имя и подпись под ним) задевают друг друга только ими
    let ink = |r: &R| R::new(r.x, r.y + r.h / 4, r.w, r.h - r.h / 4 * 2);
    for (i, (ra, a)) in vis.iter().enumerate() {
        for (rb, b) in &vis[i + 1..] {
            if a.buf != b.buf || a.layer != b.layer || a.s == b.s {
                continue;
            }
            let o = ink(ra).inter(&ink(rb));
            if o.w >= 2 && o.h >= 3 {
                out.push(format!("overlap «{}» × «{}»", a.s, b.s));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}
/// последний записанный текст — обрезанная часть строки s
fn laid_cut(s: &str) {
    if !WATCH.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Ok(mut l) = LAID.lock() {
        if let Some(x) = l.last_mut() {
            x.cut = true;
            x.fit = x.s.chars().filter(|c| *c != '…').count();
            x.s = s.to_string();
        }
    }
}

/// цвет тени для всех новых холстов процесса: тема одна на процесс, а холстов много
static SHADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0xb4000000);

pub fn set_shade(c: C) {
    SHADE.store(c.0, std::sync::atomic::Ordering::Relaxed);
}

/// узор проявления панелей (настройки → вид → эффекты)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reveal {
    /// матрица Байера 4×4 — исходный вид
    Dither,
    /// строки через одну, как развёртка старого экрана
    Scan,
    /// случайные клетки
    Noise,
    /// диагональ из угла со ступенчатым краем
    Wipe,
    /// Байер, но клетки вдвое крупнее
    Blocks,
    /// плавно, по прозрачности (не пиксельные стили)
    Fade,
    /// сразу, без проявления
    Off,
}

impl Reveal {
    pub const ALL: [(&'static str, Reveal); 5] = [("dither", Reveal::Dither), ("scan", Reveal::Scan), ("noise", Reveal::Noise), ("wipe", Reveal::Wipe), ("blocks", Reveal::Blocks)];
    /// ALL — то, что предлагают настройки шелла; здесь ещё и то, что можно задать в style.json
    const ANY: [(&'static str, Reveal); 7] = [("dither", Reveal::Dither), ("scan", Reveal::Scan), ("noise", Reveal::Noise), ("wipe", Reveal::Wipe), ("blocks", Reveal::Blocks), ("fade", Reveal::Fade), ("none", Reveal::Off)];
    pub fn from_id(s: &str) -> Reveal {
        Reveal::ANY.iter().find(|(id, _)| *id == s).map(|x| x.1).unwrap_or(Reveal::Dither)
    }
}

static REVEAL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static GRAIN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// узор и крупность клеток проявления для всего процесса; grain — множитель клетки (1–4)
pub fn set_reveal(r: Reveal, grain: i32) {
    let i = Reveal::ANY.iter().position(|x| x.1 == r).unwrap_or(0) as u8;
    REVEAL.store(i, std::sync::atomic::Ordering::Relaxed);
    GRAIN.store(grain.clamp(1, 4) as u8, std::sync::atomic::Ordering::Relaxed);
}

fn reveal() -> (Reveal, i32) {
    let i = REVEAL.load(std::sync::atomic::Ordering::Relaxed) as usize;
    let r = Reveal::ANY.get(i).map(|x| x.1).unwrap_or(Reveal::Dither);
    (r, GRAIN.load(std::sync::atomic::Ordering::Relaxed) as i32)
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// порядок строк при развёртке: через одну, потом в промежутки (как чересстрочный кадр)
const SCAN: [u8; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];

/// дешёвый хеш клетки: шум без генератора случайных чисел, одинаковый в каждом кадре
#[inline]
fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 12)
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u32], w: i32, h: i32) -> Canvas<'a> {
        Canvas { buf, w, h, ox: 0, oy: 0, clip: R::new(0, 0, w, h), clips: vec![], opacity: 1.0, blur: vec![], reach: 0, shade: C(SHADE.load(std::sync::atomic::Ordering::Relaxed)), text_shade: None, style: crate::style::current(), slab_buttons: false, slab_glass: false }
    }

    /// проявление панели: при k клетка видна, если её порог ниже k. Узор — из настроек
    /// (set_reveal): Байер, строки, шум, диагональ или крупные блоки
    pub fn dissolve(&mut self, k: f32, cell: i32) {
        let r = R::new(-self.ox, -self.oy, self.w, self.h);
        self.dissolve_rect(r, k, cell);
    }

    /// то же проявление, но только внутри r (появление отдельных значков, меню внутри окна)
    pub fn dissolve_rect(&mut self, r: R, k: f32, cell: i32) {
        let (style, grain) = reveal();
        self.dissolve_rect_as(r, k, cell, style, grain);
    }

    /// проявление своим узором (у каждой панели шелла он может быть свой); grain — крупность 1–4
    pub fn dissolve_as(&mut self, k: f32, cell: i32, style: Reveal, grain: i32) {
        let r = R::new(-self.ox, -self.oy, self.w, self.h);
        self.dissolve_rect_as(r, k, cell, style, grain);
    }

    /// то же внутри r (карточки уведомлений, образцы во вкладке анимаций)
    pub fn dissolve_rect_as(&mut self, r: R, k: f32, cell: i32, style: Reveal, grain: i32) {
        let grain = grain.clamp(1, 4) * if style == Reveal::Blocks { 2 } else { 1 };
        if k >= 1.0 {
            return;
        }
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&R::new(0, 0, self.w, self.h));
        if r.empty() {
            return;
        }
        if style == Reveal::Off {
            return;
        }
        if style == Reveal::Fade {
            let m = (k.clamp(0.0, 1.0) * 256.0) as u32;
            for y in r.y..r.bottom() {
                let row = (y * self.w + r.x) as usize;
                for p in &mut self.buf[row..row + r.w as usize] {
                    let v = *p;
                    let rb = (((v & 0x00ff_00ff) * m) >> 8) & 0x00ff_00ff;
                    let ag = (((v >> 8 & 0x00ff_00ff) * m) >> 8) & 0x00ff_00ff;
                    *p = ag << 8 | rb;
                }
            }
            return;
        }
        let cell = (cell * grain).max(1);
        // порог клетки в 0..256; клетка видна, если порог < lvl
        let lvl = (k.clamp(0.0, 1.0) * 256.0) as i32;
        // три способа, по замерам самый быстрый для своего узора (tools: шелл ~0.2–0.3 мс на
        // панель 780×560): Байер — поштучно по таблице, строки и диагональ — отрезками нулей
        // (сплошные куски), шум — маской без ветвлений
        if matches!(style, Reveal::Dither | Reveal::Blocks) {
            // четыре строки узора на всю ширину — заранее, чтобы в цикле не делить на клетку
            let l = lvl / 16;
            let pat: Vec<Vec<bool>> = (0..4).map(|by| (0..r.w).map(|i| BAYER[by][((i / cell) & 3) as usize] as i32 >= l).collect()).collect();
            let w = self.w;
            for y in r.y..r.bottom() {
                let hide = &pat[(((y - r.y) / cell) & 3) as usize];
                let row = (y * w + r.x) as usize;
                for (p, &h) in self.buf[row..row + r.w as usize].iter_mut().zip(hide) {
                    if h {
                        *p = 0;
                    }
                }
            }
            return;
        }
        let (cols, rows) = ((r.w + cell - 1) / cell, (r.h + cell - 1) / cell);
        let span = (cols + rows).max(1);
        let th = |cx: i32, cy: i32| match style {
            Reveal::Scan => SCAN[(cy & 15) as usize] as i32 * 16,
            Reveal::Noise => (hash(cx, cy) & 255) as i32,
            // диагональ сверху-слева, край — ступенями Байера
            _ => ((cx + cy) * 200 / span) + BAYER[(cy & 3) as usize][(cx & 3) as usize] as i32 * 3,
        };
        if style == Reveal::Noise {
            let mut keep = vec![0u32; r.w as usize];
            for y in r.y..r.bottom() {
                let ly = y - r.y;
                if ly % cell == 0 {
                    for cx in 0..cols {
                        let m = if th(cx, ly / cell) >= lvl { 0 } else { u32::MAX };
                        keep[(cx * cell) as usize..((cx + 1) * cell).min(r.w) as usize].fill(m);
                    }
                }
                let row = (y * self.w + r.x) as usize;
                for (p, &m) in self.buf[row..row + r.w as usize].iter_mut().zip(&keep) {
                    *p &= m;
                }
            }
            return;
        }
        let mut runs: Vec<(usize, usize)> = Vec::with_capacity(cols as usize);
        for y in r.y..r.bottom() {
            let ly = y - r.y;
            if ly % cell == 0 {
                runs.clear();
                for cx in 0..cols {
                    if th(cx, ly / cell) >= lvl {
                        let (a, b) = ((cx * cell) as usize, ((cx + 1) * cell).min(r.w) as usize);
                        match runs.last_mut() {
                            Some(last) if last.1 == a => last.1 = b,
                            _ => runs.push((a, b)),
                        }
                    }
                }
            }
            let row = (y * self.w + r.x) as usize;
            let line = &mut self.buf[row..row + r.w as usize];
            for &(a, b) in &runs {
                line[a..b].fill(0);
            }
        }
    }

    /// строки развёртки: каждая вторая строка темнее на долю k (только где что-то нарисовано;
    /// предумноженный цвет — множим каналы, альфу не трогаем)
    pub fn scanlines(&mut self, k: f32) {
        let m = ((1.0 - k.clamp(0.0, 1.0)) * 256.0) as u32;
        for y in (1..self.h).step_by(2) {
            let row = (y * self.w) as usize;
            for p in &mut self.buf[row..row + self.w as usize] {
                let v = *p;
                if v >> 24 == 0 {
                    continue;
                }
                let rb = (((v & 0x00ff_00ff) * m) >> 8) & 0x00ff_00ff;
                let g = (((v & 0x0000_ff00) * m) >> 8) & 0x0000_ff00;
                *p = (v & 0xff00_0000) | rb | g;
            }
        }
    }

    /// пунктир по контуру («бегущие муравьи»): phase сдвигает штрихи
    pub fn ants(&mut self, r: R, c: C, dash: i32, phase: i32) {
        let d = dash.max(1);
        let on = |i: i32| ((i + phase).rem_euclid(2 * d)) < d;
        for i in 0..r.w {
            if on(i) {
                self.fill(R::new(r.x + i, r.y, 1, 1), c);
            }
            if on(i + r.h) {
                self.fill(R::new(r.right() - 1 - i, r.bottom() - 1, 1, 1), c);
            }
        }
        for j in 0..r.h {
            if on(j + r.w) {
                self.fill(R::new(r.right() - 1, r.y + j, 1, 1), c);
            }
            if on(j) {
                self.fill(R::new(r.x, r.bottom() - 1 - j, 1, 1), c);
            }
        }
    }

    pub fn clear(&mut self, c: C) {
        let v = c.premul();
        self.buf.fill(v);
    }

    pub fn push_clip(&mut self, r: R) {
        self.clips.push(self.clip);
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        self.clip = self.clip.inter(&r);
    }
    /// текущая обрезка в координатах буфера (как у зон Ui)
    pub fn clip_rect(&self) -> R {
        self.clip
    }
    pub fn pop_clip(&mut self) {
        if let Some(c) = self.clips.pop() {
            self.clip = c;
        }
    }

    #[inline]
    fn blend_at(&mut self, i: usize, src: u32) {
        self.buf[i] = over(self.buf[i], src);
    }

    fn eff(&self, c: C) -> u32 {
        if self.opacity >= 1.0 {
            c.premul()
        } else {
            c.fade(self.opacity).premul()
        }
    }

    pub fn fill(&mut self, r: R, c: C) {
        if c.a() == 0 {
            return;
        }
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&self.clip);
        if r.empty() {
            return;
        }
        let src = self.eff(c);
        let w = self.w as usize;
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            if src >> 24 == 255 {
                self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(src);
            } else {
                for x in r.x..r.x + r.w {
                    self.blend_at(row + x as usize, src);
                }
            }
        }
    }

    /// заменить пиксели (без смешивания) — «дырка» в прозрачность
    pub fn set(&mut self, r: R, c: C) {
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&self.clip);
        if r.empty() {
            return;
        }
        let src = c.premul();
        let w = self.w as usize;
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(src);
        }
    }

    /// пиксель с готовой (уже предумноженной) альфой — для текста и картинок
    #[inline]
    fn put(&mut self, x: i32, y: i32, src: u32) {
        let x = x + self.ox;
        let y = y + self.oy;
        if x < self.clip.x || y < self.clip.y || x >= self.clip.x + self.clip.w || y >= self.clip.y + self.clip.h {
            return;
        }
        let i = y as usize * self.w as usize + x as usize;
        self.blend_at(i, src);
    }

    pub fn outline(&mut self, r: R, c: C, s: i32) {
        self.fill(R::new(r.x, r.y, r.w, s), c);
        self.fill(R::new(r.x, r.bottom() - s, r.w, s), c);
        self.fill(R::new(r.x, r.y + s, s, r.h - 2 * s), c);
        self.fill(R::new(r.right() - s, r.y + s, s, r.h - 2 * s), c);
    }

    /// прямоугольник со срезанными углами (px.rs notched_fill)
    pub fn notched(&mut self, r: R, n: i32, c: C) {
        match self.style.corners {
            Corners::Square => return self.fill(r, c),
            Corners::Round => return self.rounded(r, self.rad(r, n), c),
            Corners::Notch => {}
        }
        if r.w <= 2 * n || r.h <= 2 * n {
            self.fill(r, c);
            return;
        }
        self.fill(R::new(r.x + n, r.y, r.w - 2 * n, r.h), c);
        self.fill(R::new(r.x, r.y + n, n, r.h - 2 * n), c);
        self.fill(R::new(r.right() - n, r.y + n, n, r.h - 2 * n), c);
    }

    /// фаска a без фаски b: жёсткая тень только там, где её не закрывает панель. Под полупрозрачным
    /// стеклом тень иначе просвечивает второй рамкой со сдвигом (#16)
    pub fn notched_minus(&mut self, a: R, b: R, n: i32, c: C) {
        let n = if self.style.corners == Corners::Square { 0 } else { n };
        let span = |r: R, y: i32| -> Option<(i32, i32)> {
            if y < r.y || y >= r.bottom() {
                return None;
            }
            let cut = r.w > 2 * n && r.h > 2 * n && (y < r.y + n || y >= r.bottom() - n);
            Some(if cut { (r.x + n, r.right() - n) } else { (r.x, r.right()) })
        };
        // полосы, внутри которых обе строки не меняются
        let mut ys = [a.y, a.y + n, a.bottom() - n, a.bottom(), b.y, b.y + n, b.bottom() - n, b.bottom()].map(|y| y.clamp(a.y, a.bottom()));
        ys.sort_unstable();
        for w in ys.windows(2) {
            let (y0, y1) = (w[0], w[1]);
            let Some((a0, a1)) = span(a, y0).filter(|_| y1 > y0) else { continue };
            match span(b, y0) {
                Some((b0, b1)) if b0 < a1 && b1 > a0 => {
                    if b0 > a0 {
                        self.fill(R::new(a0, y0, b0 - a0, y1 - y0), c);
                    }
                    if b1 < a1 {
                        self.fill(R::new(b1, y0, a1 - b1, y1 - y0), c);
                    }
                }
                _ => self.fill(R::new(a0, y0, a1 - a0, y1 - y0), c),
            }
        }
    }

    /// размыть фон под r (углы с фаской n остаются чистыми)
    pub fn blur_rect(&mut self, r: R, n: i32) {
        if self.clip.empty() {
            return;
        }
        let rad = self.rad(r, n);
        let n = if self.style.corners == Corners::Square { 0 } else { n };
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        if self.blur.iter().any(|b| b.x <= r.x && b.y <= r.y && b.right() >= r.right() && b.bottom() >= r.bottom()) {
            return;
        }
        if self.style.corners == Corners::Round && rad > 0 {
            // скругление лесенкой: размытие не вылезает за углы
            self.blur.push(R::new(r.x, r.y + rad, r.w, r.h - 2 * rad));
            for j in 0..rad {
                let d = rad as f32 - 0.5 - j as f32;
                let cut = rad - ((rad * rad) as f32 - d * d).max(0.0).sqrt().round() as i32;
                self.blur.push(R::new(r.x + cut, r.y + j, r.w - 2 * cut, 1));
                self.blur.push(R::new(r.x + cut, r.bottom() - 1 - j, r.w - 2 * cut, 1));
            }
        } else if n > 0 {
            self.blur.push(R::new(r.x, r.y + n, r.w, r.h - 2 * n));
            self.blur.push(R::new(r.x + n, r.y, r.w - 2 * n, r.h));
        } else {
            self.blur.push(r);
        }
    }

    /// радиус скругления для фаски n: мелкие элементы круглятся меньше панелей
    fn rad(&self, r: R, n: i32) -> i32 {
        if self.style.corners != Corners::Round || n <= 0 {
            return 0;
        }
        (self.style.radius as i32 * n / 2).min(r.w / 2).min(r.h / 2).max(0)
    }

    /// скруглённый прямоугольник со сглаженными углами
    fn rounded(&mut self, r: R, rad: i32, c: C) {
        if rad <= 0 {
            return self.fill(r, c);
        }
        self.fill(R::new(r.x, r.y + rad, r.w, r.h - 2 * rad), c);
        self.fill(R::new(r.x + rad, r.y, r.w - 2 * rad, rad), c);
        self.fill(R::new(r.x + rad, r.bottom() - rad, r.w - 2 * rad, rad), c);
        self.round_corners(r, rad, 0, c);
    }

    /// четыре угла: кольцо между радиусами rad и inner (0 — сплошной угол)
    fn round_corners(&mut self, r: R, rad: i32, inner: i32, c: C) {
        let src = self.eff(c);
        for j in 0..rad {
            for i in 0..rad {
                let (dx, dy) = (rad as f32 - i as f32 - 0.5, rad as f32 - j as f32 - 0.5);
                let d = (dx * dx + dy * dy).sqrt();
                let mut cov = (rad as f32 - d + 0.5).clamp(0.0, 1.0);
                if inner > 0 {
                    cov -= (inner as f32 - d + 0.5).clamp(0.0, 1.0);
                }
                if cov <= 0.0 {
                    continue;
                }
                let p = if cov >= 1.0 { src } else { scale_premul(src, cov) };
                self.put(r.x + i, r.y + j, p);
                self.put(r.right() - 1 - i, r.y + j, p);
                self.put(r.x + i, r.bottom() - 1 - j, p);
                self.put(r.right() - 1 - i, r.bottom() - 1 - j, p);
            }
        }
    }

    /// размытая тень: кольца наружу от панели, под самой панелью её нет (стекло не темнеет)
    fn soft_shadow(&mut self, r: R, rad: i32, spread: i32) {
        let c = self.shade;
        for i in 1..=spread {
            let k = (spread - i + 1) as f32 / spread as f32;
            let ring = c.fade(0.55 * k * k);
            let o = R::new(r.x - i, r.y - i, r.w + 2 * i, r.h + 2 * i);
            self.round_ring(o, rad + i, 1, ring);
        }
    }

    /// контур толщиной s со скруглёнными углами
    fn round_ring(&mut self, r: R, rad: i32, s: i32, c: C) {
        self.fill(R::new(r.x + rad, r.y, r.w - 2 * rad, s), c);
        self.fill(R::new(r.x + rad, r.bottom() - s, r.w - 2 * rad, s), c);
        self.fill(R::new(r.x, r.y + rad, s, r.h - 2 * rad), c);
        self.fill(R::new(r.right() - s, r.y + rad, s, r.h - 2 * rad), c);
        self.round_corners(r, rad, rad - s, c);
    }

    pub fn pxbox(&mut self, r: R, st: &BoxStyle) {
        if self.clip.empty() {
            return;
        }
        if self.style.corners != Corners::Notch || self.style.shadow != Shadow::Hard {
            return self.box_styled(r, st);
        }
        let n = st.notch;
        // стеклянная панель с тенью — верхний уровень, под ней размытие
        if st.shadow > 0 && st.fill.a() < 255 {
            self.blur_rect(r, n);
        }
        if st.shadow > 0 && !st.pressed {
            self.notched_minus(R::new(r.x + st.shadow, r.y + st.shadow, r.w, r.h), r, n, self.shade);
        }
        self.notched(r, n, st.fill);
        if st.bevel {
            let hi = st.fill.lerp(C(0xffffffff), if st.pressed { 0.0 } else { 0.22 });
            let lo = st.fill.lerp(C(0xff000000), if st.pressed { 0.1 } else { 0.45 });
            self.fill(R::new(r.x + n, r.y, r.w - 2 * n, 1), hi);
            self.fill(R::new(r.x, r.y + n, 1, r.h - 2 * n), hi);
            self.fill(R::new(r.x + n, r.bottom() - 1, r.w - 2 * n, 1), lo);
            self.fill(R::new(r.right() - 1, r.y + n, 1, r.h - 2 * n), lo);
        }
        let s = st.stroke;
        if s > 0 && st.outline.a() > 0 {
            let o = st.outline;
            self.fill(R::new(r.x + n, r.y, r.w - 2 * n, s), o);
            self.fill(R::new(r.x + n, r.bottom() - s, r.w - 2 * n, s), o);
            self.fill(R::new(r.x, r.y + n, s, r.h - 2 * n), o);
            self.fill(R::new(r.right() - s, r.y + n, s, r.h - 2 * n), o);
            if n > s {
                let k = n - s;
                self.fill(R::new(r.x + s, r.y + s, k, k), o);
                self.fill(R::new(r.right() - n, r.y + s, k, k), o);
                self.fill(R::new(r.x + s, r.bottom() - n, k, k), o);
                self.fill(R::new(r.right() - n, r.bottom() - n, k, k), o);
            }
        }
    }

    /// pxbox не пиксельных стилей: те же стекло и обводка, а углы и тень — из стиля
    fn box_styled(&mut self, r: R, st: &BoxStyle) {
        let n = if self.style.corners == Corners::Square { 0 } else { st.notch };
        let rad = self.rad(r, n);
        if st.shadow > 0 && st.fill.a() < 255 {
            self.blur_rect(r, n);
        }
        if st.shadow > 0 && !st.pressed {
            match self.style.shadow {
                Shadow::Hard => self.notched_minus(R::new(r.x + st.shadow, r.y + st.shadow, r.w, r.h), r, n, self.shade),
                Shadow::Soft => self.soft_shadow(r, rad, st.shadow * 3),
                Shadow::Off => {}
            }
        }
        self.notched(r, n, st.fill);
        if st.bevel && self.style.bevel {
            let hi = st.fill.lerp(C(0xffffffff), if st.pressed { 0.0 } else { 0.22 });
            let lo = st.fill.lerp(C(0xff000000), if st.pressed { 0.1 } else { 0.45 });
            let m = n.max(rad);
            self.fill(R::new(r.x + m, r.y, r.w - 2 * m, 1), hi);
            self.fill(R::new(r.x, r.y + m, 1, r.h - 2 * m), hi);
            self.fill(R::new(r.x + m, r.bottom() - 1, r.w - 2 * m, 1), lo);
            self.fill(R::new(r.right() - 1, r.y + m, 1, r.h - 2 * m), lo);
        }
        let s = st.stroke;
        if s > 0 && st.outline.a() > 0 {
            match self.style.corners {
                Corners::Round if rad > s => self.round_ring(r, rad, s, st.outline),
                Corners::Notch => {
                    let o = st.outline;
                    self.fill(R::new(r.x + n, r.y, r.w - 2 * n, s), o);
                    self.fill(R::new(r.x + n, r.bottom() - s, r.w - 2 * n, s), o);
                    self.fill(R::new(r.x, r.y + n, s, r.h - 2 * n), o);
                    self.fill(R::new(r.right() - s, r.y + n, s, r.h - 2 * n), o);
                    if n > s {
                        let k = n - s;
                        self.fill(R::new(r.x + s, r.y + s, k, k), o);
                        self.fill(R::new(r.right() - n, r.y + s, k, k), o);
                        self.fill(R::new(r.x + s, r.bottom() - n, k, k), o);
                        self.fill(R::new(r.right() - n, r.bottom() - n, k, k), o);
                    }
                }
                _ => self.outline(r, st.outline, s),
            }
        }
    }

    /// иконка 7×7 из битмапа клетками cell (в сглаженных стилях — со скруглением)
    pub fn icon(&mut self, name: &str, x: i32, y: i32, cell: i32, c: C) {
        if self.clip.empty() {
            return;
        }
        if self.style.modern_icons {
            let src = self.eff(c);
            let size = 7 * cell.max(1);
            let drawn = crate::modern_icons::with_glyph(name, cell, |cov| {
                if cov.len() != (size * size) as usize {
                    return;
                }
                for j in 0..size {
                    for i in 0..size {
                        let v = cov[(j * size + i) as usize];
                        if v > 0 {
                            self.put(x + i, y + j, if v == 255 { src } else { scale_premul(src, v as f32 / 255.0) });
                        }
                    }
                }
            });
            if drawn {
                return;
            }
            return self.icon_smooth(name, x, y, cell, c);
        }
        if self.style.smooth {
            return self.icon_smooth(name, x, y, cell, c);
        }
        if let Some(rows) = icon7(name) {
            for (j, row) in rows.iter().enumerate() {
                for (i, ch) in row.bytes().enumerate() {
                    if ch == b'#' {
                        self.fill(R::new(x + i as i32 * cell, y + j as i32 * cell, cell, cell), c);
                    }
                }
            }
        }
    }
    fn icon_smooth(&mut self, name: &str, x: i32, y: i32, cell: i32, c: C) {
        let src = self.eff(c);
        let size = 7 * cell;
        ICONS.with(|m| {
            let mut m = m.borrow_mut();
            let key = (name.to_string(), cell);
            let cov = m.entry(key).or_insert_with(|| icon7(name).map(|rows| smooth_glyph(rows, cell)).unwrap_or_default());
            if cov.len() != (size * size) as usize {
                return;
            }
            for j in 0..size {
                for i in 0..size {
                    let v = cov[(j * size + i) as usize];
                    if v > 0 {
                        self.put(x + i, y + j, if v == 255 { src } else { scale_premul(src, v as f32 / 255.0) });
                    }
                }
            }
        });
    }

    /// батарейка клетками, как значки icon7: корпус 10×7 с фасками и «пипкой» (11 клеток в ширину),
    /// внутри 6 столбиков заряда; погасшие — цветом `empty`. frac > 0 зажигает хотя бы один
    pub fn battery(&mut self, x: i32, y: i32, cell: i32, frac: f32, body: C, fill: C, empty: C) {
        if self.style.modern_icons {
            let bw = 10 * cell;
            let bh = 7 * cell;
            let t = (cell / 2).max(1);
            // Smooth rounded battery body + terminal nub in the exact same 11×7 cell footprint
            let r = R::new(x, y, bw, bh);
            self.fill(R::new(r.x + 2, r.y, r.w - 4, t), body);
            self.fill(R::new(r.x + 2, r.bottom() - t, r.w - 4, t), body);
            self.fill(R::new(r.x, r.y + 2, t, r.h - 4), body);
            self.fill(R::new(r.right() - t, r.y + 2, t, r.h - 4), body);
            // Corner anti-alias pixels
            for (cx, cy) in [
                (r.x + 1, r.y + 1),
                (r.right() - 2, r.y + 1),
                (r.x + 1, r.bottom() - 2),
                (r.right() - 2, r.bottom() - 2),
            ] {
                self.fill(R::new(cx, cy, t, t), body);
            }
            // Terminal nub
            let nub_h = (bh - 4 * cell / 2).max(3 * cell);
            self.fill(R::new(r.right() + 1, r.y + (bh - nub_h) / 2, cell.max(2), nub_h), body);
            // Inner background + proportional fill bar
            let pad = t + 2;
            let inner = R::new(r.x + pad, r.y + pad, (r.w - pad * 2).max(1), (r.h - pad * 2).max(1));
            self.fill(inner, empty);
            let fw = if frac <= 0.0 {
                0
            } else {
                ((inner.w as f32 * frac.clamp(0.0, 1.0)).round() as i32).max(2).min(inner.w)
            };
            if fw > 0 {
                self.fill(R::new(inner.x, inner.y, fw, inner.h), fill);
            }
            return;
        }
        let c = |i: i32, j: i32, w: i32, h: i32| R::new(x + i * cell, y + j * cell, w * cell, h * cell);
        for r in [c(1, 0, 8, 1), c(1, 6, 8, 1), c(0, 1, 1, 5), c(9, 1, 1, 5), c(10, 2, 1, 3)] {
            self.fill(r, body);
        }
        let lit = if frac <= 0.0 { 0 } else { ((frac.min(1.0) * 6.0).ceil() as i32).max(1) };
        for k in 0..6 {
            self.fill(c(2 + k, 2, 1, 3), if k < lit { fill } else { empty });
        }
    }
    /// 4-tile launcher icon with accented top-left tile in modern vector style
    pub fn icon_launcher_grid(&mut self, x: i32, y: i32, cell: i32, accent: C, rest: C) {
        let cell = cell.max(1);
        let size = 7 * cell;
        let blit_glyph = |this: &mut Self, name: &str, col: C| -> bool {
            let src = this.eff(col);
            crate::modern_icons::with_glyph(name, cell, |cov| {
                if cov.len() != (size * size) as usize {
                    return;
                }
                for j in 0..size {
                    for i in 0..size {
                        let v = cov[(j * size + i) as usize];
                        if v > 0 {
                            this.put(x + i, y + j, if v == 255 { src } else { scale_premul(src, v as f32 / 255.0) });
                        }
                    }
                }
            })
        };
        let tl_ok = blit_glyph(self, "launcher_tl", accent);
        let rest_ok = blit_glyph(self, "launcher_rest", rest);
        if !tl_ok || !rest_ok {
            self.icon("grid", x, y, cell, rest);
        }
    }

    /// иконка по центру прямоугольника
    pub fn icon_in(&mut self, name: &str, r: R, cell: i32, c: C) {
        let s = 7 * cell;
        self.icon(name, r.x + (r.w - s) / 2, r.y + (r.h - s) / 2, cell, c);
    }

    pub fn image(&mut self, img: &Img, x: i32, y: i32, k: f32) {
        if self.clip.empty() {
            return;
        }
        let k = k * self.opacity;
        for j in 0..img.h {
            for i in 0..img.w {
                let p = img.px[(j * img.w + i) as usize];
                if p >> 24 == 0 {
                    continue;
                }
                let p = if k >= 1.0 { p } else { scale_premul(p, k) };
                self.put(x + i, y + j, p);
            }
        }
    }

    /// public rounded rectangle fill (independent of global corner style)
    pub fn rounded_fill(&mut self, r: R, rad: i32, c: C) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        self.rounded(r, rad, c);
    }

    /// public rounded rectangle outline
    pub fn rounded_outline(&mut self, r: R, rad: i32, s: i32, c: C) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        if rad <= s {
            self.outline(r, c, s);
        } else {
            self.round_ring(r, rad, s, c);
        }
    }

    /// tactile 3D matte slab:
    /// 1. 3-pass cheap soft directional cast shadow at (x - 2, y + 3)
    /// 2. solid 2-3px extruded bottom/left wall darkened from the face's own color
    /// 3. completely flat matte top face at (x, y) — zero border on colored/dark slabs;
    ///    light ceramic slabs (#ffffff on light cards) get a subtle hairline so they never vanish
    /// When pressed, shifts top face by (-1, +2) flush onto the extruded wall and shrinks shadow.
    pub fn slab_3d(&mut self, r: R, rad: i32, face: C, pressed: bool) {
        if r.empty() || face.a() == 0 {
            return;
        }
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let light_face = crate::theme::lightness(face) > 0.78;
        // Pass 1: short, soft directional cast shadow (3 stacked alpha passes, zero Gaussian blur)
        if pressed {
            self.rounded_fill(R::new(r.x - 2, r.y + 3, r.w, r.h), rad, C(if light_face { 0x18000000 } else { 0x1e000000 }));
        } else if light_face {
            self.rounded_fill(R::new(r.x - 4, r.y + 5, r.w + 4, r.h + 3), rad + 2, C(0x0b000000));
            self.rounded_fill(R::new(r.x - 3, r.y + 4, r.w + 2, r.h + 2), rad + 1, C(0x18000000));
            self.rounded_fill(R::new(r.x - 2, r.y + 3, r.w, r.h), rad, C(0x2a000000));
        } else {
            self.rounded_fill(R::new(r.x - 4, r.y + 4, r.w + 3, r.h + 3), rad + 2, C(0x0e000000));
            self.rounded_fill(R::new(r.x - 3, r.y + 3, r.w + 2, r.h + 2), rad + 1, C(0x1e000000));
            self.rounded_fill(R::new(r.x - 2, r.y + 3, r.w, r.h), rad, C(0x34000000));
        }
        // Pass 2: visible physical thickness (extruded side wall darkened from face color)
        let wall = if light_face {
            face.lerp(C::hex(0x948c7f), 0.40)
        } else {
            face.lerp(C::hex(0x000000), 0.42)
        };
        self.rounded_fill(R::new(r.x - 1, r.y + 2, r.w, r.h), rad, wall);
        // Pass 3: sculpted matte top face with subtle top-edge light catch
        let (dx, dy) = if pressed { (-1, 2) } else { (0, 0) };
        let top_r = R::new(r.x + dx, r.y + dy, r.w, r.h);
        self.rounded_fill(top_r, rad, face);
        if light_face {
            // Subtle warm-stone ceramic rim so white-on-white tiles/thumbs pop sharply
            self.rounded_outline(top_r, rad, 1, C::hex(0xd9d3c8));
        } else {
            // Crisp matte rim on dark neutral slabs + gentle top-edge specular catch for real depth
            if crate::theme::lightness(face) < 0.34 {
                self.rounded_outline(top_r, rad, 1, face.lerp(C::hex(0xffffff), 0.11));
            }
            if top_r.w > rad * 2 + 4 {
                self.fill(R::new(top_r.x + rad, top_r.y + 1, top_r.w - rad * 2, 1), face.lerp(C::hex(0xffffff), 0.16));
            }
        }
    }

    /// translucent frosted-glass slab (zero opaque shadow or extruded wall bleeding through the glass)
    pub fn glass_slab(&mut self, r: R, rad: i32, face: C, border: C, pressed: bool) {
        if r.empty() {
            return;
        }
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let dy = if pressed { 1 } else { 0 };
        let top_r = R::new(r.x, r.y + dy, r.w, r.h);
        self.rounded_fill(top_r, rad, face);
        if border.a() > 0 {
            self.rounded_outline(top_r, rad, 1, border);
        }
        if top_r.w > rad * 2 + 4 {
            let light_face = crate::theme::lightness(face) > 0.65;
            let sheen = if light_face { C(0x48ffffff) } else { C(0x24ffffff) };
            self.fill(R::new(top_r.x + rad, top_r.y + 1, top_r.w - rad * 2, 1), sheen);
            if !pressed {
                self.fill(R::new(top_r.x + rad, top_r.bottom(), top_r.w - rad * 2, 1), C(0x22000000));
            }
        }
    }

    /// elevated tactile Bento card (molded warm alabaster ceramic / velvety tinted matte dark slab / clean frosted glass)
    pub fn tactile_card(&mut self, r: R, rad: i32, face: C, border: C, light: bool) {
        if r.empty() {
            return;
        }
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        if !self.slab_glass {
            if light {
                self.rounded_fill(R::new(r.x - 1, r.y + 5, r.w + 2, r.h), rad + 2, C(0x09000000));
                self.rounded_fill(R::new(r.x, r.y + 3, r.w, r.h), rad + 1, C(0x12000000));
                self.rounded_fill(R::new(r.x, r.y + 2, r.w, r.h), rad, C(0x18000000));
            } else {
                self.rounded_fill(R::new(r.x - 2, r.y + 6, r.w + 4, r.h + 1), rad + 2, C(0x18000000));
                self.rounded_fill(R::new(r.x - 1, r.y + 4, r.w + 2, r.h), rad + 1, C(0x2a000000));
                self.rounded_fill(R::new(r.x, r.y + 2, r.w, r.h), rad, C(0x3a000000));
            }
        }
        self.rounded_fill(r, rad, face);
        if border.a() > 0 {
            self.rounded_outline(r, rad, 1, border);
        }
        if r.w > rad * 2 + 4 {
            let sheen = if self.slab_glass {
                if light { C(0x52ffffff) } else { C(0x22ffffff) }
            } else if light {
                C(0xc8ffffff)
            } else {
                C(0x1effffff)
            };
            self.fill(R::new(r.x + rad, r.y + 1, r.w - rad * 2, 1), sheen);
        }
    }

    /// soft recessed groove / tray (segmented switch housing, slider track, recessed input)
    pub fn tactile_well(&mut self, r: R, rad: i32, fill: C, border: C, light: bool) {
        if r.empty() {
            return;
        }
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        self.rounded_fill(r, rad, fill);
        if r.w > rad * 2 + 2 && r.h > 4 {
            let top_sh = if self.slab_glass {
                if light { 0x16000000 } else { 0x22000000 }
            } else if light {
                0x20000000
            } else {
                0x38000000
            };
            let bot_hi = if self.slab_glass {
                if light { 0x42ffffff } else { 0x18ffffff }
            } else if light {
                0x78ffffff
            } else {
                0x12ffffff
            };
            self.fill(R::new(r.x + rad, r.y + 1, r.w - rad * 2, 1), C(top_sh));
            self.fill(R::new(r.x + rad, r.bottom() - 2, r.w - rad * 2, 1), C(bot_hi));
        }
        if border.a() > 0 {
            self.rounded_outline(r, rad, 1, border);
        }
    }

    /// modern squared tactile toggle switch (4px squared recessed track + 3px squared 3D ceramic block thumb).
    /// In Classic Glass mode (slab_glass), OFF toggles use frosted translucent glass so they blend naturally
    /// with the glass window, while ON toggles keep their crisp vibrant accent fill.
    pub fn pill_switch(&mut self, r: R, on: bool, accent: C, light: bool) {
        if r.empty() {
            return;
        }
        let track_rad = 4;
        let knob_rad = 3;
        let (track_fill, track_bd) = if on {
            (accent, accent.lerp(C::hex(0x000000), 0.16))
        } else if self.slab_glass {
            if light {
                (C::hex(0xffffff).alpha(0.30), C::hex(0x000000).alpha(0.18))
            } else {
                (C::hex(0xffffff).alpha(0.11), C::hex(0xffffff).alpha(0.24))
            }
        } else if light {
            (C::hex(0xe0dcd3), C::hex(0xcac3b6))
        } else {
            (C::hex(0x1b1b20), C::hex(0x34343e))
        };
        self.tactile_well(r, track_rad, track_fill, track_bd, light);
        let pad = 3;
        let kh = (r.h - pad * 2).max(8);
        let kw = kh;
        let kx = if on { r.right() - pad - kw } else { r.x + pad };
        let ky = r.y + pad;
        let knob = R::new(kx, ky, kw, kh);
        let knob_face = if light { C::hex(0xffffff) } else { C::hex(0xf2efe8) };
        self.rounded_fill(R::new(knob.x - 1, knob.y + 2, knob.w, knob.h), knob_rad, C(0x28000000));
        self.rounded_fill(R::new(knob.x, knob.y + 1, knob.w, knob.h), knob_rad, knob_face.lerp(C::hex(0x8e877c), 0.34));
        self.rounded_fill(knob, knob_rad, knob_face);
        if light {
            self.rounded_outline(knob, knob_rad, 1, C::hex(0xd4cdc1));
        }
    }

    /// tactile 3D square accent swatch chip:
    /// - Unselected: crisp square 3D tile (rad=4) with soft drop shadow, darker extruded bottom wall,
    ///   subtle dark perimeter lip, and soft top inner highlight.
    /// - Selected (`white_outline = true`): raised thick pure-white (#ffffff) 3D ceramic outer frame
    ///   around the inlaid color square with soft cast shadow.
    pub fn swatch_chip(&mut self, r: R, col: C, white_outline: bool, light: bool) {
        if r.empty() {
            return;
        }
        let rad = 4;
        if white_outline {
            let outer = R::new(r.x - 2, r.y - 2, r.w + 4, r.h + 4);
            let orad = 5;
            // Soft cast shadow under the raised white frame
            self.rounded_fill(R::new(outer.x - 1, outer.y + 4, outer.w + 2, outer.h), orad + 1, C(if light { 0x10000000 } else { 0x26000000 }));
            self.rounded_fill(R::new(outer.x, outer.y + 2, outer.w, outer.h), orad, C(if light { 0x1d000000 } else { 0x3a000000 }));
            // Extruded bottom thickness of the white ceramic bezel
            let wall = if light { C::hex(0xd6d0c5) } else { C::hex(0xb0aca4) };
            self.rounded_fill(R::new(outer.x, outer.y + 1, outer.w, outer.h), orad, wall);
            // Bright pure-white outer frame
            self.rounded_fill(outer, orad, C::hex(0xffffff));
            if light {
                self.rounded_outline(outer, orad, 1, C::hex(0xe2ddd4));
            }
            // Inlaid color square inside the 4px white border
            let inner = outer.inset(4);
            let irad = 3;
            self.rounded_fill(inner, irad, col);
            let rim = col.lerp(C::hex(0x000000), 0.24);
            self.rounded_outline(inner, irad, 1, rim);
            if inner.w > 8 {
                self.fill(R::new(inner.x + 3, inner.y + 1, inner.w - 6, 1), col.lerp(C::hex(0xffffff), 0.22));
            }
            return;
        }
        // Regular sculpted 3D square swatch chip
        self.rounded_fill(R::new(r.x - 1, r.y + 3, r.w + 2, r.h), rad + 1, C(if light { 0x0e000000 } else { 0x22000000 }));
        self.rounded_fill(R::new(r.x, r.y + 2, r.w, r.h), rad, C(if light { 0x1c000000 } else { 0x36000000 }));
        let wall = col.lerp(C::hex(0x000000), 0.34);
        self.rounded_fill(R::new(r.x, r.y + 1, r.w, r.h), rad, wall);
        self.rounded_fill(r, rad, col);
        let light_col = crate::theme::lightness(col) > 0.78;
        let edge = if light_col {
            col.lerp(C::hex(0x8e877c), 0.32)
        } else {
            col.lerp(C::hex(0x000000), 0.22)
        };
        self.rounded_outline(r, rad, 1, edge);
        if r.w > 8 {
            self.fill(R::new(r.x + 3, r.y + 1, r.w - 6, 1), col.lerp(C::hex(0xffffff), if light_col { 0.35 } else { 0.18 }));
        }
    }

    /// subtle recessed top-left inner shadow so a wallpaper cutout reads as physically inset
    pub fn recessed_cutout_shadow(&mut self, inner: R) {
        if inner.empty() {
            return;
        }
        for (i, a) in [(0, 0x56000000u32), (1, 0x38000000), (2, 0x20000000), (3, 0x10000000), (4, 0x07000000)] {
            if i < inner.h {
                self.fill(R::new(inner.x, inner.y + i, inner.w, 1), C(a));
            }
            if i < inner.w && i < 4 {
                self.fill(R::new(inner.x + i, inner.y, 1, inner.h), C(a));
            }
        }
        self.fill(R::new(inner.x, inner.bottom() - 1, inner.w, 1), C(0x1cffffff));
        self.fill(R::new(inner.right() - 1, inner.y, 1, inner.h), C(0x14ffffff));
    }

    /// непрозрачная картинка 1:1 — построчным копированием (замороженный экран)
    pub fn blit(&mut self, img: &Img, x: i32, y: i32) {
        let x = x + self.ox;
        let y = y + self.oy;
        let c = self.clip.inter(&R::new(x, y, img.w, img.h));
        if c.empty() {
            return;
        }
        let w = self.w as usize;
        for row in c.y..c.bottom() {
            let sy = (row - y) as usize;
            let sx = (c.x - x) as usize;
            let src = &img.px[sy * img.w as usize + sx..sy * img.w as usize + sx + c.w as usize];
            let d = row as usize * w + c.x as usize;
            self.buf[d..d + c.w as usize].copy_from_slice(src);
        }
    }

    /// картинка, растянутая без сглаживания в прямоугольник (обои, обложки)
    pub fn image_scaled(&mut self, img: &Img, r: R, k: f32) {
        if self.clip.empty() || img.w == 0 || img.h == 0 || r.empty() {
            return;
        }
        let k = k * self.opacity;
        for j in 0..r.h {
            let sy = (j as i64 * img.h as i64 / r.h as i64) as i32;
            for i in 0..r.w {
                let sx = (i as i64 * img.w as i64 / r.w as i64) as i32;
                let p = img.px[(sy * img.w + sx) as usize];
                if p >> 24 == 0 {
                    continue;
                }
                let p = if k >= 1.0 { p } else { scale_premul(p, k) };
                self.put(r.x + i, r.y + j, p);
            }
        }
    }

    /// картинка ближайшим соседом на r без смешивания и прозрачности (обои на весь экран):
    /// строка картинки пересчитывается один раз, её повтор — копия готовой строки, при равной
    /// ширине — копия строки целиком. На 1080p это ~1 мс против ~10 у image_scaled
    pub fn image_fast(&mut self, img: &Img, r: R) {
        if img.w <= 0 || img.h <= 0 || r.empty() || img.px.len() < (img.w as usize) * (img.h as usize) {
            return;
        }
        let o = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        let d = o.inter(&self.clip);
        if d.empty() {
            return;
        }
        let (w, n, iw) = (self.w as usize, d.w as usize, img.w as usize);
        let same = img.w == o.w;
        let xs: Vec<usize> = if same { vec![] } else { (d.x..d.right()).map(|x| (((x - o.x) as i64 * img.w as i64 / o.w as i64) as usize).min(iw - 1)).collect() };
        let mut prev: Option<(i32, usize)> = None;
        for y in d.y..d.bottom() {
            let sy = (((y - o.y) as i64 * img.h as i64 / o.h as i64) as i32).clamp(0, img.h - 1);
            let row = y as usize * w + d.x as usize;
            if let Some((py, prow)) = prev.filter(|p| p.0 == sy) {
                self.buf.copy_within(prow..prow + n, row);
                prev = Some((py, row));
                continue;
            }
            let src = &img.px[sy as usize * iw..(sy as usize + 1) * iw];
            if same {
                let a = (d.x - o.x) as usize;
                self.buf[row..row + n].copy_from_slice(&src[a..a + n]);
            } else {
                for (p, &sx) in self.buf[row..row + n].iter_mut().zip(&xs) {
                    *p = src[sx];
                }
            }
            prev = Some((sy, row));
        }
    }

    // ── текст ───────────────────────────────────────────────────────────────
    /// строка от левого края; y — верх строки высотой face.line(). Возвращает ширину.
    pub fn text(&mut self, fonts: &mut Fonts, face: Face, x: i32, y: i32, s: &str, c: C) -> i32 {
        if let Some(sh) = self.text_shade {
            // сдвиг — на «пиксель» шрифта: у Tiny5 это 1/8 кегля, у мелкого текста — 1 px
            let d = (fonts.line(face) / 16).max(1);
            self.glyphs(fonts, face, x + d, y + d, s, sh);
        }
        let w = self.glyphs(fonts, face, x, y, s, c);
        if WATCH.load(std::sync::atomic::Ordering::Relaxed) && w > 0 {
            let r = R::new(x + self.ox, y + self.oy, w, fonts.line(face));
            if let Ok(mut l) = LAID.lock() {
                l.push(Laid { r, clip: self.clip, buf: self.buf.as_ptr() as usize, s: s.to_string(), cut: false, fit: 0, layer: LAYER.load(std::sync::atomic::Ordering::Relaxed) });
            }
        }
        w
    }

    fn glyphs(&mut self, fonts: &mut Fonts, face: Face, x: i32, y: i32, s: &str, c: C) -> i32 {
        if self.clip.empty() {
            return fonts.width(face, s);
        }
        let col = self.eff(c);
        let mut pen = x;
        let base = y + fonts.ascent(face);
        for ch in s.chars() {
            if ch == '\n' {
                continue;
            }
            let g = fonts.glyph(face, ch);
            if let Some(g) = g {
                let gx = pen + g.left;
                let gy = base + g.top;
                for j in 0..g.h {
                    for i in 0..g.w {
                        let cov = g.cov[(j * g.w + i) as usize];
                        if cov == 0 {
                            continue;
                        }
                        let p = if cov == 255 { col } else { scale_premul(col, cov as f32 / 255.0) };
                        self.put(gx + i, gy + j, p);
                    }
                }
                pen += g.adv;
            }
        }
        pen - x
    }

    /// текст, отцентрированный по вертикали в r; обрезается многоточием по ширине r
    pub fn text_in(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        let y = r.y + (r.h - fonts.line(face)) / 2;
        if fonts.width(face, s) <= r.w {
            self.text(fonts, face, r.x, y, s, c)
        } else {
            let e = fonts.elide(face, s, r.w);
            let w = self.text(fonts, face, r.x, y, &e, c);
            laid_cut(s);
            w
        }
    }
    pub fn text_center(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        let w = fonts.width(face, s).min(r.w);
        self.text_in(fonts, face, R::new(r.x + (r.w - w) / 2, r.y, w, r.h), s, c)
    }
    pub fn text_right(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        let w = fonts.width(face, s).min(r.w);
        self.text_in(fonts, face, R::new(r.right() - w, r.y, w, r.h), s, c)
    }
    /// перенос по словам; возвращает высоту
    pub fn text_wrap(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C, max_lines: usize) -> i32 {
        let lines = fonts.wrap(face, s, r.w, max_lines);
        let lh = fonts.line(face) + 2;
        for (i, l) in lines.iter().enumerate() {
            self.text(fonts, face, r.x, r.y + i as i32 * lh, l, c);
        }
        // не влезло в max_lines: хвост пропал
        let solid = |t: &str| t.chars().filter(|c| !c.is_whitespace()).count();
        if WATCH.load(std::sync::atomic::Ordering::Relaxed) && lines.iter().map(|l| solid(l)).sum::<usize>() < solid(s) {
            laid_cut(s);
        }
        lines.len() as i32 * lh
    }

    // ── составные элементы ───────────────────────────────────────────────
    /// шапка окна: матовая полоса и линия снизу
    pub fn header(&mut self, t: &Theme, r: R) {
        self.blur_rect(r, 0);
        self.fill(r, t.glass_panel());
        self.fill(R::new(r.x, r.bottom() - 1, r.w, 1), t.border);
    }

    /// сегментная шкала с блеском сверху; пустые клетки видны
    pub fn gauge(&mut self, r: R, segments: i32, value: f32, c: C, empty: C, gap: i32) {
        let v = value.clamp(0.0, 1.0);
        if !self.style.cells {
            self.notched(r, 2, empty);
            let fw = (r.w as f32 * v).round() as i32;
            if fw > 0 {
                self.notched(R::new(r.x, r.y, fw, r.h), 2, c);
            }
            return;
        }
        let cw = r.w / segments.max(1);
        for i in 0..segments {
            let x = r.x + i * cw;
            let cell = R::new(x, r.y, cw - gap, r.h);
            self.fill(cell, empty);
            let amount = (v * segments as f32 - i as f32).clamp(0.0, 1.0);
            let fw = (cell.w as f32 * amount).round() as i32;
            if fw > 0 {
                self.fill(R::new(x, r.y, fw, r.h), c);
                self.fill(R::new(x, r.y, fw, 1), c.lerp(C(0xffffffff), 0.35));
            }
        }
    }

    /// пунктирный разделитель бара
    pub fn sep(&mut self, x: i32, cy: i32, c: C) {
        for i in 0..4 {
            self.fill(R::new(x, cy - 8 + i * 4, 2, 2), c);
        }
    }
}

/// src поверх d (оба предумножены)
#[inline]
pub fn over(d: u32, src: u32) -> u32 {
    let sa = src >> 24;
    if sa == 255 {
        return src;
    }
    if sa == 0 {
        return d;
    }
    let inv = 255 - sa;
    let ch = |s: u32| {
        let sv = (src >> s) & 255;
        let dv = (d >> s) & 255;
        ((sv + (dv * inv + 127) / 255).min(255)) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

#[inline]
pub fn scale_premul(p: u32, k: f32) -> u32 {
    let m = |s: u32| ((((p >> s) & 255) as f32 * k).round() as u32).min(255) << s;
    m(24) | m(16) | m(8) | m(0)
}

thread_local! {
    /// сглаженные значки: (имя, клетка) → покрытие; значков в интерфейсе десятки
    static ICONS: std::cell::RefCell<std::collections::HashMap<(String, i32), Vec<u8>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// битмап 7×7 → сглаженное покрытие: маска с запасом, размытие и порог (углы круглятся), затем
/// усреднение до размера значка
fn smooth_glyph(rows: &[&str; 7], cell: i32) -> Vec<u8> {
    const OVER: i32 = 4;
    let cell = cell.max(1);
    let n = 7 * cell * OVER;
    let mut mask = vec![0u8; (n * n) as usize];
    for (j, row) in rows.iter().enumerate() {
        for (i, ch) in row.bytes().enumerate() {
            if ch != b'#' {
                continue;
            }
            let (x0, y0) = (i as i32 * cell * OVER, j as i32 * cell * OVER);
            for y in y0..y0 + cell * OVER {
                let a = (y * n + x0) as usize;
                mask[a..a + (cell * OVER) as usize].fill(1);
            }
        }
    }
    // сумма по окну (две суммы по осям: окно размером с треть клетки)
    let rad = (cell * OVER / 3).max(1);
    let wide = 2 * rad + 1;
    let mut acc = vec![0u32; ((n + 1) * (n + 1)) as usize];
    for y in 0..n {
        let mut line = 0u32;
        for x in 0..n {
            line += mask[(y * n + x) as usize] as u32;
            acc[((y + 1) * (n + 1) + x + 1) as usize] = acc[(y * (n + 1) + x + 1) as usize] + line;
        }
    }
    let area = |x0: i32, y0: i32, x1: i32, y1: i32| -> u32 {
        let (x0, y0, x1, y1) = (x0.clamp(0, n), y0.clamp(0, n), x1.clamp(0, n), y1.clamp(0, n));
        let at = |x: i32, y: i32| acc[(y * (n + 1) + x) as usize];
        at(x1, y1) + at(x0, y0) - at(x0, y1) - at(x1, y0)
    };
    let size = 7 * cell;
    let mut out = vec![0u8; (size * size) as usize];
    for j in 0..size {
        for i in 0..size {
            let mut hit = 0;
            for sy in 0..OVER {
                for sx in 0..OVER {
                    let (px, py) = (i * OVER + sx, j * OVER + sy);
                    if area(px - rad, py - rad, px - rad + wide, py - rad + wide) * 2 >= (wide * wide) as u32 {
                        hit += 1;
                    }
                }
            }
            out[(j * size + i) as usize] = (hit * 255 / (OVER * OVER)) as u8;
        }
    }
    out
}

#[derive(Clone, Copy)]
pub struct BoxStyle {
    pub fill: C,
    pub outline: C,
    pub notch: i32,
    pub stroke: i32,
    pub shadow: i32,
    pub bevel: bool,
    pub pressed: bool,
}

impl BoxStyle {
    pub fn new(fill: C, outline: C) -> BoxStyle {
        BoxStyle { fill, outline, notch: 2, stroke: 1, shadow: 0, bevel: false, pressed: false }
    }
    pub fn shadow(mut self, s: i32) -> Self {
        self.shadow = s;
        self
    }
    pub fn bevel(mut self, b: bool) -> Self {
        self.bevel = b;
        self
    }
    pub fn pressed(mut self, b: bool) -> Self {
        self.pressed = b;
        self
    }
}

/// иконки 7×7 (px.rs Icon)
pub fn icon7(name: &str) -> Option<&'static [&'static str; 7]> {
    Some(match name {
        "keys" => &[".......", "#######", "#.#.#.#", "#######", "##...##", "#######", "......."],
        "copy" => &["####...", "#..#...", "#.####.", "#.#..#.", "###..#.", "..#..#.", "..####."],
        "send" => &["#......", "###....", "#####..", "#######", "#####..", "###....", "#......"],
        "stop" => &[".......", ".#####.", ".#####.", ".#####.", ".#####.", ".#####.", "......."],
        "plus" => &["...#...", "...#...", "...#...", "#######", "...#...", "...#...", "...#..."],
        "gear" => &["#.###.#", ".#####.", "##...##", "##...##", "##...##", ".#####.", "#.###.#"],
        "close" => &["#.....#", ".#...#.", "..#.#..", "...#...", "..#.#..", ".#...#.", "#.....#"],
        "max" => &["#######", "#######", "#.....#", "#.....#", "#.....#", "#.....#", "#######"],
        "restore" => &["..#####", "..#...#", "#####.#", "#####.#", "#...###", "#...#..", "#####.."],
        "min" => &[".......", ".......", ".......", ".......", ".......", "#######", "#######"],
        "search" => &[".###...", "#...#..", "#...#..", "#...#..", ".####..", "....##.", ".....##"],
        "down" => &["...#...", "...#...", "...#...", "#..#..#", ".#.#.#.", "..###..", "...#..."],
        "up" => &["...#...", "..###..", ".#.#.#.", "#..#..#", "...#...", "...#...", "...#..."],
        "left" => &["...#...", "..#....", ".#.....", "#######", ".#.....", "..#....", "...#..."],
        "right" => &["...#...", "....#..", ".....#.", "#######", ".....#.", "....#..", "...#..."],
        "check" => &["......#", ".....##", "#...##.", "##.##..", ".###...", "..#....", "......."],
        "folder" => &["###....", "#..####", "#.....#", "#.....#", "#.....#", "#######", "......."],
        "trash" => &["..###..", "#######", ".#.#.#.", ".#.#.#.", ".#.#.#.", ".#.#.#.", "..###.."],
        "pin" => &["..###..", ".#####.", ".#####.", "..###..", "...#...", "...#...", "...#..."],
        "drop" => &["...#...", "..###..", ".#####.", ".##.##.", "##.####", "#######", ".#####."],
        "image" => &["#######", "#.....#", "#.#...#", "#...#.#", "#..####", "#.#####", "#######"],
        "power" => &["...#...", ".#.#.#.", "#..#..#", "#.....#", "#.....#", ".#...#.", "..###.."],
        "user" => &["..###..", "..###..", "..###..", ".......", ".#####.", "#######", "#######"],
        "bolt" => &["....##.", "...##..", "..##...", ".#####.", "...##..", "..##...", ".##...."],
        "leaf" => &["....###", "..#####", ".###..#", ".##..##", "#.#.##.", "#..##..", "#......"],
        "gauge" => &[".......", "..###..", ".#...#.", "#..#..#", "#.#...#", "#.....#", "#######"],
        "lock" => &["..###..", ".#...#.", ".#...#.", "#######", "###.###", "###.###", "#######"],
        "speaker" => &["...#...", "..##.#.", "####..#", "####..#", "####..#", "..##.#.", "...#..."],
        "mute" => &["...#...", "..##...", "####.#.", "####..#", "####.#.", "..##...", "...#..."],
        "mic" => &["..###..", "..###..", "..###..", "#.###.#", ".#####.", "...#...", "..###.."],
        "float" => &["####...", "#..#...", "#.#####", "###...#", "..#...#", "..#...#", "..#####"],
        "tile" => &["###.###", "#.#.#.#", "#.#.#.#", "#.#.#.#", "#.#.#.#", "#.#.#.#", "###.###"],
        "moon" => &["..###..", ".##....", "##.....", "##.....", "##.....", ".##...#", "..####."],
        "sun" => &["...#...", ".#...#.", "..###..", "#.###.#", "..###..", ".#...#.", "...#..."],
        "calc" => &["#######", "#.....#", "#######", "#.#.#.#", "#######", "#.#.#.#", "#######"],
        "qr" => &["###.###", "#.#.#.#", "###.###", ".......", "###.#.#", "#.#..#.", "###.#.#"],
        "term" => &[".......", "#......", ".#.....", "..#....", ".#.....", "#..###.", "......."],
        "reboot" => &["..####.", ".#...##", "#...###", "#......", "#.....#", ".#...#.", "..###.."],
        "exit" => &["####...", "#......", "#...#..", "#.#####", "#...#..", "#......", "####..."],
        "top" => &["#######", ".......", "...#...", "..###..", ".#.#.#.", "...#...", "...#..."],
        "shade" => &["#######", "#######", ".......", ".......", ".......", ".......", "......."],
        "sticky" => &["..####.", "..#..#.", "####.#.", "#..###.", "#..#...", "####...", "......."],
        "wifi" => &[".#####.", "#.....#", "..###..", ".#...#.", "...#...", "..#.#..", "...#..."],
        "net" => &["...#...", "..###..", ".#.#.#.", "...#...", "...#...", "...#...", "#######"],
        // погода (weather.rs): облако, солнце за облаком, дождь, снег, гроза, туман
        "cloud" => &[".......", "..##...", ".####..", ".#####.", "#######", "#######", "......."],
        "cloudsun" => &["#.#....", ".##....", "#..##..", "..####.", ".######", "#######", "......."],
        "rain" => &["..##...", ".####..", "#######", "#######", ".......", "#.#.#..", ".#.#.#."],
        "snow" => &["..##...", ".####..", "#######", ".......", "#..#..#", ".......", ".#..#.."],
        "storm" => &["..##...", ".####..", "#######", "...#...", "..##...", "...#...", "..#...."],
        "fog" => &[".......", "#####..", ".......", ".######", ".......", "#####..", "......."],
        // проводная сеть: узел и два компьютера (модуль `net` бара)
        "lan" => &["..###..", "..###..", "...#...", ".#####.", ".#...#.", "###.###", "###.###"],
        "bt" => &["...##..", "#..#.#.", ".#.#.#.", "..##...", ".#.#.#.", "#..#.#.", "...##.."],
        "play" => &[".#.....", ".##....", ".###...", ".####..", ".###...", ".##....", ".#....."],
        "pause" => &[".##.##.", ".##.##.", ".##.##.", ".##.##.", ".##.##.", ".##.##.", ".##.##."],
        "next" => &["#...#.#", "##..#.#", "###.#.#", "####..#", "###.#.#", "##..#.#", "#...#.#"],
        "prev" => &["#.#...#", "#.#..##", "#.#.###", "#..####", "#.#.###", "#.#..##", "#.#...#"],
        "bell" => &["...#...", "..###..", ".#####.", ".#####.", ".#####.", "#######", "...#..."],
        "bellx" => &["#..#...", ".####..", ".##.##.", ".###.#.", ".####.#", "#######", "...#..."],
        "cpu" => &[".#.#.#.", "#######", ".#...#.", "##.#.##", ".#...#.", "#######", ".#.#.#."],
        "temp" => &["..##...", "..#.#..", "..##...", "..#.#..", ".####..", "######.", ".####.."],
        "ram" => &["#######", "#.#.#.#", "#.#.#.#", "#######", ".#.#.#.", ".#.#.#.", "......."],
        "clock" => &["..###..", ".#.#.#.", "#..#..#", "#..##.#", "#.....#", ".#...#.", "..###.."],
        "cal" => &["#.#.#.#", "#######", "#.....#", "#.#.#.#", "#.....#", "#.#.#.#", "#######"],
        "grid" => &["##.##..", "##.##..", ".......", "##.##..", "##.##..", ".......", "......."],
        "drag" => &["#.#.#.#", ".......", "#.#.#.#", ".......", "#.#.#.#", ".......", "#.#.#.#"],
        "eye" => &[".......", "..###..", ".#...#.", "#..#..#", ".#...#.", "..###..", "......."],
        "gamepad" => &[".......", ".#####.", "#.#.##.", "###..##", "#.#....", ".#####.", "......."],
        "coffee" => &["..#.#..", ".......", ".#####.", ".#...##", ".#...##", ".#####.", "..###.."],
        "music" => &["..####.", "..#..#.", "..#..#.", "..#..#.", "###.###", "###.###", "......."],
        "about" => &[".#####.", "#.....#", "#.#.#.#", "#.....#", ".#.#.#.", "..###..", "......."],
        "chart" => &["......#", ".....##", "...#.##", "..##.##", "#.##.##", "#.##.##", "#######"],
        "menu" => &["#######", ".......", "#######", ".......", "#######", ".......", "......."],
        "dots" => &[".......", ".......", ".......", "#..#..#", ".......", ".......", "......."],
        // скриншотер
        "camera" => &[".......", "..##...", "#######", "#..#..#", "#.#.#.#", "#..#..#", "#######"],
        "cursor" => &["#......", "##.....", "###....", "####...", "#####..", "##.....", "#.#...."],
        "pen" => &[".....##", "....###", "...###.", "..###..", ".###...", "##.....", "#......"],
        "rect" => &[".......", "#######", "#.....#", "#.....#", "#.....#", "#######", "......."],
        "arrow" => &["...####", ".....##", "....#.#", "...#..#", "..#....", ".#.....", "#......"],
        "marker" => &[".......", ".......", "#######", "#######", "#######", ".......", "......."],
        "mosaic" => &["##..##.", "##..##.", "..##..#", "..##..#", "##..##.", "##..##.", "..##..#"],
        "count" => &[".#####.", "##.#.##", "#..#..#", "##.#.##", "#..#..#", "##...##", ".#####."],
        "text" => &["#######", "#..#..#", "...#...", "...#...", "...#...", "...#...", "..###.."],
        "window" => &["#######", "#######", "#.....#", "#.....#", "#.....#", "#.....#", "#######"],
        "screen" => &["#######", "#.....#", "#.....#", "#.....#", "#######", "...#...", "..###.."],
        "timer" => &["..###..", "...#...", ".#####.", "#..#..#", "#..##.#", "#.....#", ".#####."],
        // просмотрщик
        "rotl" => &[".####..", "#....#.", "#.....#", "###...#", ".#....#", "......#", "..####."],
        "rotr" => &["..####.", ".#....#", "#.....#", "#...###", "#....#.", "#......", ".####.."],
        "fliph" => &["...#...", "#..#..#", "##.#.##", "####.##", "##.#.##", "#..#..#", "...#..."],
        "fit" => &["##...##", "#.....#", "..###..", "..###..", "..###..", "#.....#", "##...##"],
        "one" => &["...#...", "..##...", "...#...", "...#...", "...#...", "...#...", "..###.."],
        "full" => &["###.###", "#.....#", "#.....#", ".......", "#.....#", "#.....#", "###.###"],
        "zoomin" => &[".###...", "#.#.#..", "#####..", "#.#.#..", ".####..", "....##.", ".....##"],
        "zoomout" => &[".###...", "#...#..", "#####..", "#...#..", ".####..", "....##.", ".....##"],
        "crop" => &[".#.....", ".######", ".#...#.", ".#...#.", ".#...#.", "######.", ".....#."],
        "save" => &["######.", "#....##", "#.....#", "#######", "#.###.#", "#.###.#", "#######"],
        "slides" => &["#######", "#.....#", "#.#...#", "#.##..#", "#.#...#", "#.....#", "#######"],
        "redo" => &["...#...", "....#..", "#######", "....#..", "...#...", ".......", "......."],
        "home" => &["...#...", "..###..", ".#####.", "#######", ".#...#.", ".#.#.#.", ".#####."],
        _ => return None,
    })
}

/// grim -t ppm: P6, ширина, высота, 255, RGB
fn parse_ppm(b: &[u8]) -> Option<Img> {
    let mut fields = vec![];
    let mut i = 0;
    while fields.len() < 4 && i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) == Some(&b'#') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let s = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&b[s..i]).to_string());
    }
    i += 1;
    if fields.first().map(|f| f != "P6").unwrap_or(true) {
        return None;
    }
    let w: i32 = fields.get(1)?.parse().ok()?;
    let h: i32 = fields.get(2)?.parse().ok()?;
    let data = b.get(i..i + (w * h * 3) as usize)?;
    let px = data.chunks_exact(3).map(|p| 0xff000000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
    Some(Img { w, h, px })
}

/// снимок монитора через grim (скриншотер, шторка трансляций)
pub fn grab_output(out: &str) -> Option<Img> {
    let o = std::process::Command::new("grim").args(["-o", out, "-t", "ppm", "-"]).output().ok()?;
    if !o.status.success() {
        return None;
    }
    parse_ppm(&o.stdout)
}

/// Размер буфера в физических пикселях для логического w×h при масштабе вывода `scale`
/// (1.0, 1.25, 2.0 — из wp_fractional_scale, preferred_scale / 120).
pub fn phys(w: i32, h: i32, scale: f64) -> (i32, i32) {
    (((w as f64) * scale).round().max(1.0) as i32, ((h as f64) * scale).round().max(1.0) as i32)
}

/// Пиксельно-точное увеличение (ближайший сосед) логического холста src (w×h) в буфер dst
/// (pw×ph): на 4K с масштабом 2 каждый пиксель шелла — ровно 2×2, без мыла от
/// билинейного растяжения композитором. Дробный масштаб даёт чуть неровные клетки, но чётко.
pub fn upscale(src: &[u32], w: i32, h: i32, dst: &mut [u32], pw: i32, ph: i32) {
    if crate::style::current().smooth {
        return upscale_smooth(src, w, h, dst, pw, ph);
    }
    let (w, h, pw, ph) = (w as usize, h as usize, pw as usize, ph as usize);
    if w == 0 || h == 0 || src.len() < w * h || dst.len() < pw * ph {
        return;
    }
    if pw % w == 0 && ph % h == 0 && pw / w == ph / h {
        // целый масштаб: строку растянуть один раз, потом копировать
        let k = pw / w;
        for y in 0..h {
            let row = &src[y * w..y * w + w];
            let first = y * k * pw;
            {
                let out = &mut dst[first..first + pw];
                for (x, &p) in row.iter().enumerate() {
                    out[x * k..x * k + k].fill(p);
                }
            }
            for r in 1..k {
                dst.copy_within(first..first + pw, first + r * pw);
            }
        }
        return;
    }
    let xs: Vec<usize> = (0..pw).map(|x| (x * w / pw).min(w - 1)).collect();
    let mut last = usize::MAX;
    for y in 0..ph {
        let sy = (y * h / ph).min(h - 1);
        let out = y * pw;
        if sy == last {
            dst.copy_within(out - pw..out, out);
            continue;
        }
        last = sy;
        let row = &src[sy * w..sy * w + w];
        for (x, &sx) in xs.iter().enumerate() {
            dst[out + x] = row[sx];
        }
    }
}

/// Увеличение билинейно: для сглаженных стилей, где ступеньки ближайшего соседа заметнее мягкости
fn upscale_smooth(src: &[u32], w: i32, h: i32, dst: &mut [u32], pw: i32, ph: i32) {
    let (w, h, pw, ph) = (w as usize, h as usize, pw as usize, ph as usize);
    if w == 0 || h == 0 || src.len() < w * h || dst.len() < pw * ph {
        return;
    }
    // индекс и дробь левого соседа для каждого столбца: считаются один раз на кадр
    let map = |n: usize, m: usize| -> Vec<(usize, usize, u32)> {
        (0..m)
            .map(|i| {
                let f = ((i as f32 + 0.5) * n as f32 / m as f32 - 0.5).clamp(0.0, (n - 1) as f32);
                let a = f as usize;
                (a, (a + 1).min(n - 1), ((f - a as f32) * 256.0) as u32)
            })
            .collect()
    };
    let (xs, ys) = (map(w, pw), map(h, ph));
    let mix = |a: u32, b: u32, t: u32| {
        let it = 256 - t;
        let rb = ((a & 0x00ff_00ff) * it + (b & 0x00ff_00ff) * t) >> 8 & 0x00ff_00ff;
        let ag = ((a >> 8 & 0x00ff_00ff) * it + (b >> 8 & 0x00ff_00ff) * t) >> 8 & 0x00ff_00ff;
        ag << 8 | rb
    };
    for (y, &(ya, yb, ty)) in ys.iter().enumerate() {
        let (ra, rb) = (&src[ya * w..ya * w + w], &src[yb * w..yb * w + w]);
        let out = &mut dst[y * pw..y * pw + pw];
        for (p, &(xa, xb, tx)) in out.iter_mut().zip(&xs) {
            *p = mix(mix(ra[xa], ra[xb], tx), mix(rb[xa], rb[xb], tx), ty);
        }
    }
}

/// Наложить логический холст src (w×h, предумноженный ARGB, прозрачное — 0) поверх физического
/// буфера dst (pw×ph) с увеличением ближайшим соседом: интерфейс плеера поверх кадра видео,
/// который уже нарисован в полном разрешении. Прозрачные клетки пропускаются целиком.
pub fn overlay_up(src: &[u32], w: i32, h: i32, dst: &mut [u32], pw: i32, ph: i32) {
    let (w, h, pw, ph) = (w as usize, h as usize, pw as usize, ph as usize);
    if w == 0 || h == 0 || src.len() < w * h || dst.len() < pw * ph {
        return;
    }
    let xs: Vec<usize> = (0..pw).map(|x| (x * w / pw).min(w - 1)).collect();
    for y in 0..ph {
        let row = &src[(y * h / ph).min(h - 1) * w..][..w];
        if row.iter().all(|&p| p >> 24 == 0) {
            continue;
        }
        let out = &mut dst[y * pw..y * pw + pw];
        for (x, &sx) in xs.iter().enumerate() {
            let s = row[sx];
            let a = s >> 24;
            if a == 255 {
                out[x] = s;
            } else if a > 0 {
                let d = out[x];
                let inv = 255 - a;
                let ch = |sh: u32| (((s >> sh) & 255) + (((d >> sh) & 255) * inv + 127) / 255).min(255) << sh;
                out[x] = 0xff00_0000 | ch(16) | ch(8) | ch(0);
            }
        }
    }
}
