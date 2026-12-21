// Настройки: рисование простых вкладок (цвет, виджеты, вид, система, док, окна, скриншоты,
// о программе). Вкладки побольше — в своих файлах (bartab, fonttab, games, keys, displays,
// agents, updtab, wall); клики всех вкладок — setclick.rs.

use crate::app::State;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, C, R};
use crate::settings::{num_btn, opt_btn, title};
use crate::theme::{parse_hex, PRESETS, WHITE};
use crate::ui::{Act, Cur, Tone, Ui};
use crate::widgets::{self, name_of, ANIMS, COLORS, KINDS, SIZES, SOURCES, STYLES};

pub(crate) fn tab_color(ui: &mut Ui, st: &State, b: R) {
    if ui.cv.slab_buttons && st.color_page == 0 {
        return tab_color_studio(ui, st, b);
    }
    let t = ui.t;
    let s = &st.set;
    // три раздела: палитра, свои темы (#8), программы в цветах палитры (#17)
    // кнопки разделов справа налево, каждая по своей надписи (по-английски она короче)
    let mut x = b.right();
    for (i, (name, icon, act)) in [("палитра", "drop", "color_page_pal"), ("темы", "grid", "color_page_themes"), ("программы", "term", "color_page_apps")].into_iter().enumerate().rev() {
        let bw = ui.w(PX, name) + 36;
        x -= bw;
        ui.button(R::new(x, b.y - 3, bw, 22), name, icon, Tone::Ghost, st.color_page == i as u8, true, Act::SCycle(act));
        x -= 6;
    }
    let tw = x - b.x - 6;
    match st.color_page {
        1 => return crate::themetab::tab(ui, st, b, tw),
        2 => return app_themes(ui, st, b, tw),
        _ => {}
    }
    let mut y = title(ui, b.x, b.y, tw, "палитра — красит весь райс");
    let cw = (b.w - 6 * 8) / 7;
    for (i, p) in PRESETS.iter().enumerate() {
        let r = R::new(b.x + i as i32 * (cw + 8), y, cw, 64);
        let sel = s.accent.is_empty() && s.palette == p.id;
        let hov = ui.hover(r);
        ui.cv.pxbox(r, &BoxStyle::new(if sel { t.selection } else { t.surface }, if sel { t.ember } else if hov { t.red } else { t.border }).bevel(true).shadow(2));
        let sw = R::new(r.x + 8, r.y + 8, r.w - 16, 26);
        let c = C(0xff000000 | p.accent);
        ui.cv.pxbox(sw, &BoxStyle::new(c, c.lerp(WHITE, 0.3)).bevel(true));
        ui.text_center(PX, R::new(r.x, r.y + 38, r.w, 22), p.name, if sel { t.text_hi } else { t.text_dim });
        ui.zone(r, Act::SPreset(i), Cur::Pointer);
    }
    y += 76;
    // палитра из обоев (#26): акцент из картинки, от него фон, панели, рамки и 16 цветов терминала;
    // та же галочка, что во вкладке «обои», пресет её снимает
    let ph = if s.wall_skwd && s.wall_skwd_colors { "палитру ведёт skwd-wall" } else { "акцент из картинки, с новыми обоями — заново" };
    ui.toggle(R::new(b.x, y, b.w, 40), "палитра из обоев", ph, s.wall_accent, Act::SWall("accent"));
    y += 50;
    // схема (#31): какой тон картинки брать и насколько его довести
    if s.wall_accent && !(s.wall_skwd && s.wall_skwd_colors) {
        let name = crate::wall::SCHEMES.iter().find(|x| x.0 == s.wall_scheme).map_or("тональная", |x| x.1);
        opt_btn(ui, R::new(b.x, y, b.w, 26), "схема палитры из обоев", name, Act::SWall("scheme"));
        y += 34;
    }
    y = title(ui, b.x, y, b.w, "свой цвет");
    let ok = parse_hex(&st.hex.text).is_some();
    let focused = st.field_focus == Some("hex");
    ui.field(R::new(b.x, y, 200, 30), &st.hex, "#rrggbb", focused, false, Act::SField("hex"));
    if let Some(h) = parse_hex(&st.hex.text) {
        let c = C(0xff000000 | h);
        ui.cv.pxbox(R::new(b.x + 210, y, 30, 30), &BoxStyle::new(c, t.border).bevel(true));
    }
    ui.button(R::new(b.x + 250, y + 2, 110, 26), "применить", "check", Tone::Primary, false, ok, Act::SCycle("hex_apply"));
    ui.text_in(PX, R::new(b.x + 370, y, b.w - 370, 30), if s.wall_accent { "сейчас: из обоев" } else if s.accent.is_empty() { "сейчас: пресет" } else { "сейчас: свой" }, t.text_faint);
    y += 36;
    // #33: при палитре из обоев свой цвет без этой строки казался бы пропавшим
    if s.wall_accent {
        ui.text_in(PX, R::new(b.x, y, b.w, 18), "свой цвет или пресет снимут палитру из обоев", t.text_faint);
        y += 22;
    }
    y += 10;
    y = title(ui, b.x, y, b.w, "оттенки");
    // по два ползунка в ряд: цвет фона слева, прозрачность справа
    let hw = (b.w - 24) / 2;
    let (lx, rx) = (b.x, b.x + hw + 24);
    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    ui.slider(R::new(lx, y, hw, 40), "насыщенность фона", s.tint / 2.0, &format!("{:.1}", s.tint), 12, Act::SSlider("tint", 0.0, 2.0, 20));
    ui.slider(R::new(rx, y, hw, 40), "плотность панелей", (s.glass - 0.15) / 0.85, &pct(s.glass), 12, Act::SSlider("glass", 0.15, 1.0, 17));
    y += 50;
    ui.slider(R::new(lx, y, hw, 40), "яркость панелей", s.lift, &pct(s.lift), 12, Act::SSlider("lift", 0.0, 1.0, 20));
    ui.slider(R::new(rx, y, hw, 40), "карточки и графики", (s.inner - 0.2) / 0.8, &pct(s.inner), 12, Act::SSlider("inner", 0.2, 1.0, 16));
    y += 50;
    ui.slider(R::new(lx, y, hw, 40), "затемнение под меню", s.dim / 0.8, &pct(s.dim), 12, Act::SSlider("dim", 0.0, 0.8, 16));
    // тема: тёмная или светлая — та же палитра, весь райс вместе с шеллом
    ui.text_in(PX, R::new(rx, y, hw, 20), "тема", t.text);
    let bw = (hw - 8) / 2;
    ui.button(R::new(rx, y + 20, bw, 24), "тёмная", "moon", Tone::Plain, !s.light, true, Act::SCycle("theme_dark"));
    ui.button(R::new(rx + bw + 8, y + 20, bw, 24), "светлая", "sun", Tone::Plain, s.light, true, Act::SCycle("theme_light"));
    y += 54;
    // образец
    let r = R::new(b.x, y, b.w, 52);
    ui.cv.pxbox(r, &BoxStyle::new(t.glass_panel(), t.border));
    let mut x = r.x + 10;
    for c in [t.bg, t.panel, t.surface, t.surface_hi, t.border, t.dim, t.blood, t.red, t.glow, t.ember, t.text_dim, t.text] {
        ui.cv.pxbox(R::new(x, r.y + 10, 26, r.h - 20), &BoxStyle::new(c, t.border));
        x += 32;
    }
    y += 62;
    y = title(ui, b.x, y, b.w, "Lyrics color");
    ui.toggle(R::new(lx, y, hw, 40), "Default pink", "Sakura pink (#FF94B8)", !s.lyrics_accent, Act::SBool("lyrics_pink"));
    ui.toggle(R::new(rx, y, hw, 40), "Accent sync", "Follow shell palette accent", s.lyrics_accent, Act::SBool("lyrics_accent"));
}

fn tab_color_studio(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let is_glass = ui.cv.slab_glass;
    let card_bg = if is_glass {
        if t.light { C::hex(0xffffff).alpha(0.26) } else { t.panel.alpha((t.glass * 0.46).clamp(0.16, 0.42)) }
    } else if t.light {
        C::hex(0xfcfbf8)
    } else {
        t.panel
    };
    let card_bd = if is_glass {
        if t.light { C::hex(0x000000).alpha(0.14) } else { C::hex(0xffffff).alpha(0.16) }
    } else if t.light {
        C::hex(0xe2ddd4)
    } else {
        t.border
    };
    let well_bg = if is_glass {
        if t.light { C::hex(0x000000).alpha(0.08) } else { C::hex(0x000000).alpha(0.24) }
    } else if t.light {
        C::hex(0xebe7df)
    } else {
        t.code_bg
    };
    let well_bd = if is_glass {
        if t.light { C::hex(0x000000).alpha(0.14) } else { C::hex(0xffffff).alpha(0.16) }
    } else if t.light {
        C::hex(0xdad4c9)
    } else {
        t.border
    };
    let pad = 20;

    // ── CARD 1: PALETTE — RECOLOURS THE WHOLE RICE (Full-Width Bento Card) ──
    let show_scheme = s.wall_accent && !(s.wall_skwd && s.wall_skwd_colors);
    let top_h = 166 + if show_scheme { 38 } else { 0 };
    let card1 = R::new(b.x, b.y, b.w, top_h);
    ui.cv.tactile_card(card1, 6, card_bg, card_bd, t.light);

    let c1_x = card1.x + pad;
    let c1_w = card1.w - pad * 2;
    let hdr_y = card1.y + 16;

    let segs: [(&str, &str, &str); 3] = [
        ("палитра", "drop", "color_page_pal"),
        ("темы", "grid", "color_page_themes"),
        ("программы", "term", "color_page_apps"),
    ];
    let seg_ws: [i32; 3] = [
        ui.w(PX, segs[0].0) + 34,
        ui.w(PX, segs[1].0) + 34,
        ui.w(PX, segs[2].0) + 34,
    ];
    let tray_w = seg_ws[0] + seg_ws[1] + seg_ws[2] + 16;
    let tray = R::new(card1.right() - pad - tray_w, hdr_y - 4, tray_w, 30);
    ui.cv.tactile_well(tray, 4, well_bg, well_bd, t.light);
    let mut sx = tray.x + 4;
    for (i, ((name, icon, act), sw)) in segs.iter().zip(seg_ws.iter()).enumerate() {
        let sr = R::new(sx, tray.y + 3, *sw, tray.h - 6);
        let sel = st.color_page == i as u8;
        let hov = ui.hover(sr);
        let down = hov && ui.down;
        if sel {
            if is_glass {
                let sbg = if t.light { C::hex(0xffffff).alpha(0.52) } else { t.surface_hi.lerp(C::hex(0xffffff), 0.12).alpha(0.32) };
                ui.cv.glass_slab(sr, 4, sbg, t.red.alpha(0.75), down);
            } else {
                let sbg = if t.light { C::hex(0xffffff) } else { t.surface_hi };
                ui.cv.slab_3d(sr, 4, sbg, down);
            }
        } else if hov {
            let hbg = if is_glass { C::hex(0xffffff).alpha(if t.light { 0.24 } else { 0.08 }) } else { card_bg.alpha(0.55) };
            ui.cv.rounded_fill(sr, 4, hbg);
        }
        let fg = if sel || hov { t.text_hi } else { t.text_dim };
        let (dx, dy) = if sel && down { (-1, 2) } else { (0, 0) };
        let tw = ui.w(PX, name);
        let total = 14 + 6 + tw;
        let ix = sr.x + (sr.w - total) / 2 + dx;
        ui.cv.icon(icon, ix, sr.cy() - 7 + dy, 2, if sel { t.red } else { fg });
        ui.text_in(PX, R::new(ix + 20, sr.y + dy, tw + 4, sr.h), name, fg);
        ui.zone(sr, Act::SCycle(act), Cur::Pointer);
        sx += *sw + 4;
    }

    let hdr_lbl = crate::i18n::tr("палитра — красит весь райс").to_uppercase();
    ui.cv.text_in(ui.f, PX, R::new(c1_x, hdr_y, (tray.x - c1_x - 14).max(120), 22), &hdr_lbl, t.text_dim);

    // ── 7 Compact Horizontal 3D Matte Color Slabs (40px tall, modern 4px squared corners) ─
    let pal_y = card1.y + 52;
    let gap = 12;
    let cw = (c1_w - 6 * gap) / 7;
    let ch = 40;
    for (i, p) in PRESETS.iter().enumerate() {
        let r = R::new(c1_x + i as i32 * (cw + gap), pal_y, cw, ch);
        let sel = s.accent.is_empty() && s.palette == p.id;
        let hov = ui.hover(r);
        let down = hov && ui.down;
        let col = C(0xff000000 | p.accent);
        let face = if hov && !down { col.lerp(WHITE, 0.08) } else { col };
        if sel {
            // Crisp raised white outline bezel around the active preset slab
            let outer = R::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6);
            ui.cv.slab_3d(outer, 5, C::hex(0xffffff), down);
            let (dx, dy) = if down { (-1, 2) } else { (0, 0) };
            let ir = R::new(r.x + dx, r.y + dy, r.w, r.h);
            ui.cv.rounded_fill(ir, 3, face);
            ui.cv.rounded_outline(ir, 3, 1, face.lerp(C::hex(0x000000), 0.22));
            let fg = if crate::theme::lightness(face) > 0.54 { C::hex(0x1f1c18) } else { C::hex(0xfaf8f4) };
            ui.text_center(PX, ir, p.name, fg);
            let dot_y = outer.bottom() + 4;
            let start_x = r.x + r.w / 2 - 14;
            for k in 0..5 {
                let c = if k == 2 { col } else { t.text_faint.alpha(0.65) };
                ui.cv.rounded_fill(R::new(start_x + k * 6, dot_y, 4, 4), 1, c);
            }
        } else {
            ui.cv.slab_3d(r, 4, face, down);
            let fg = if crate::theme::lightness(face) > 0.54 { C::hex(0x1f1c18) } else { C::hex(0xfaf8f4) };
            let (dx, dy) = if down { (-1, 2) } else { (0, 0) };
            ui.text_center(PX, R::new(r.x + dx, r.y + dy, r.w, r.h), p.name, fg);
        }
        ui.zone(r, Act::SPreset(i), Cur::Pointer);
    }

    // ── Wallpaper Palette Strip (bottom of Card 1) ──────────────────────────
    let wp_r = R::new(c1_x, pal_y + ch + 18, c1_w, 38);
    let wp_hov = ui.hover(wp_r);
    let wp_bg = if is_glass {
        if t.light {
            C::hex(0xffffff).alpha(if wp_hov { 0.34 } else { 0.20 })
        } else {
            C::hex(0xffffff).alpha(if wp_hov { 0.11 } else { 0.06 })
        }
    } else if t.light {
        if wp_hov { C::hex(0xfaf8f3) } else { C::hex(0xf5f2eb) }
    } else if wp_hov {
        t.surface_hi
    } else {
        t.surface
    };
    ui.cv.tactile_well(wp_r, 4, wp_bg, card_bd, t.light);
    let ph = if s.wall_skwd && s.wall_skwd_colors {
        crate::i18n::tr("палитру ведёт skwd-wall")
    } else {
        crate::i18n::tr("акцент из картинки, с новыми обоями — заново")
    };
    let wp_lead = crate::i18n::tr("палитра из обоев");
    yami_px::ui::probe_record(wp_lead, ph, wp_r.y);
    let wp_txt = format!("{}  ·  {}", wp_lead, ph);
    if s.wall_accent {
        ui.cv.icon("check", wp_r.x + 12, wp_r.cy() - 7, 2, if t.light { t.text_hi } else { t.red });
    } else {
        ui.cv.rounded_fill(R::new(wp_r.x + 16, wp_r.cy() - 3, 6, 6), 3, t.text_faint);
    }
    ui.cv.text_in(ui.f, PX, R::new(wp_r.x + 34, wp_r.y, wp_r.w - 94, wp_r.h), &wp_txt, if s.wall_accent || wp_hov { t.text_hi } else { t.text_dim });
    ui.cv.pill_switch(R::new(wp_r.right() - 52, wp_r.cy() - 11, 40, 22), s.wall_accent, t.red, t.light);
    ui.zone(wp_r, Act::SWall("accent"), Cur::Pointer);

    if show_scheme {
        let name = crate::wall::SCHEMES.iter().find(|x| x.0 == s.wall_scheme).map_or("тональная", |x| x.1);
        opt_btn(ui, R::new(c1_x, wp_r.bottom() + 10, c1_w, 28), "схема палитры из обоев", name, Act::SWall("scheme"));
    }

    // ── BOTTOM TWO-COLUMN BENTO SPLIT: TONES (Left) | CUSTOM COLOR & THEME (Right) ─
    let row_y = card1.bottom() + 16;
    let col_gap = 16;
    let left_w = ((b.w - col_gap) * 52) / 100;
    let right_w = b.w - col_gap - left_w;
    let bot_h = 382;

    // ── LEFT CARD: TONES ────────────────────────────────────────────────────
    let c_left = R::new(b.x, row_y, left_w, bot_h);
    ui.cv.tactile_card(c_left, 6, card_bg, card_bd, t.light);
    let lx = c_left.x + pad;
    let lw = c_left.w - pad * 2;
    let mut ly = c_left.y + 18;
    ui.cv.icon("drop", lx, ly + 2, 2, if t.light { t.text_faint } else { t.red });
    let tones_hdr = crate::i18n::tr("оттенки").to_uppercase();
    ui.cv.text_in(ui.f, PX, R::new(lx + 20, ly, lw - 20, 20), &tones_hdr, t.text_dim);
    ly += 34;

    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    ui.slider(R::new(lx, ly, lw, 44), "насыщенность фона", s.tint / 2.0, &format!("{:.1}", s.tint), 12, Act::SSlider("tint", 0.0, 2.0, 20));
    ly += 53;
    ui.slider(R::new(lx, ly, lw, 44), "плотность панелей", (s.glass - 0.15) / 0.85, &pct(s.glass), 12, Act::SSlider("glass", 0.15, 1.0, 17));
    ly += 53;
    ui.slider(R::new(lx, ly, lw, 44), "яркость панелей", s.lift, &pct(s.lift), 12, Act::SSlider("lift", 0.0, 1.0, 20));
    ly += 53;
    ui.slider(R::new(lx, ly, lw, 44), "затемнение под меню", s.dim / 0.8, &pct(s.dim), 12, Act::SSlider("dim", 0.0, 0.8, 16));
    ly += 53;
    ui.slider(R::new(lx, ly, lw, 44), "карточки и графики", (s.inner - 0.2) / 0.8, &pct(s.inner), 12, Act::SSlider("inner", 0.2, 1.0, 16));

    // Bottom tactile square palette chip row inside Left Card (matching image_3e3a3e.png)
    let chip_y = c_left.bottom() - 40;
    let live_t = st.t;
    let chips = [live_t.bg, live_t.panel, live_t.surface, live_t.surface_hi, live_t.border, live_t.dim, live_t.blood, live_t.red, live_t.ember, live_t.text];
    let mut cx = lx + 2;
    for (idx, c) in chips.into_iter().enumerate() {
        if cx + 24 > lx + lw {
            break;
        }
        ui.cv.swatch_chip(R::new(cx, chip_y, 24, 24), c, idx == 7, t.light);
        cx += 31;
    }

    // ── RIGHT CARD: CUSTOM COLOR & THEME ────────────────────────────────────
    let c_right = R::new(c_left.right() + col_gap, row_y, right_w, bot_h);
    ui.cv.tactile_card(c_right, 6, card_bg, card_bd, t.light);
    let rx = c_right.x + pad;
    let rw = c_right.w - pad * 2;
    let mut ry = c_right.y + 18;
    ui.cv.text_in(ui.f, PX, R::new(rx, ry, rw, 20), "CUSTOM COLOR & THEME", t.text_dim);
    ry += 30;

    // Sub-section 1: custom color
    ui.text_in(PX, R::new(rx, ry, rw, 18), "свой цвет", t.text_hi);
    ry += 24;
    let ok = parse_hex(&st.hex.text).is_some();
    let focused = st.field_focus == Some("hex");
    let field_w = (rw * 34 / 100).clamp(112, 156);
    ui.field(R::new(rx, ry, field_w, 32), &st.hex, "#rrggbb", focused, false, Act::SField("hex"));
    let preview_c = parse_hex(&st.hex.text).map(|h| C(0xff000000 | h)).unwrap_or(live_t.red);
    let sw_r = R::new(rx + field_w + 12, ry + 3, 26, 26);
    ui.cv.swatch_chip(sw_r, preview_c, true, t.light);
    let apply_x = sw_r.right() + 12;
    let apply_w = 96;
    ui.button(R::new(apply_x, ry + 1, apply_w, 30), "применить", "check", Tone::Primary, false, ok, Act::SCycle("hex_apply"));
    let st_x = apply_x + apply_w + 10;
    if st_x + 48 < rx + rw {
        let now_lbl = if s.wall_accent {
            "сейчас: из обоев"
        } else if s.accent.is_empty() {
            "сейчас: пресет"
        } else {
            "сейчас: свой"
        };
        ui.text_in(PX, R::new(st_x, ry, rx + rw - st_x, 32), now_lbl, t.text_faint);
    }
    ry += 46;

    // Sub-section 2: theme (modern squared recessed tray; white active slab in Light, accent slab in Dark)
    yami_px::ui::probe_record(crate::i18n::tr("тема"), "Dark / Light", ry);
    ui.text_in(PX, R::new(rx, ry, rw, 18), "тема", t.text_hi);
    ry += 24;
    let th_tray = R::new(rx, ry, rw, 36);
    ui.cv.tactile_well(th_tray, 4, well_bg, well_bd, t.light);
    let half_w = (th_tray.w - 10) / 2;
    for (idx, (lbl, icon, active, act)) in [
        ("тёмная", "moon", !s.light, Act::SCycle("theme_dark")),
        ("светлая", "sun", s.light, Act::SCycle("theme_light")),
    ]
    .into_iter()
    .enumerate()
    {
        let br = R::new(th_tray.x + 4 + idx as i32 * (half_w + 2), th_tray.y + 4, half_w, th_tray.h - 8);
        let hov = ui.hover(br);
        let down = hov && ui.down;
        let active_bg = if t.light { C::hex(0xffffff) } else { t.red };
        if active {
            ui.cv.slab_3d(br, 4, active_bg, down);
        } else if hov {
            ui.cv.rounded_fill(br, 4, card_bg.alpha(0.45));
        }
        let fg = if active {
            if crate::theme::lightness(active_bg) > 0.52 { C::hex(0x1f1c18) } else { C::hex(0xfaf8f4) }
        } else if hov {
            t.text_hi
        } else {
            t.text_dim
        };
        let (dx, dy) = if active && down { (-1, 2) } else { (0, 0) };
        let tw = ui.w(PX, lbl);
        let total = 14 + 7 + tw;
        let ix = br.x + (br.w - total) / 2 + dx;
        ui.cv.icon(icon, ix, br.cy() - 7 + dy, 2, fg);
        ui.text_in(PX, R::new(ix + 21, br.y + dy, tw + 4, br.h), lbl, fg);
        ui.zone(br, act, Cur::Pointer);
    }
    ry += 50;

    // Sub-section 3: lyrics color (two stacked modern squared tactile cards)
    yami_px::ui::probe_record("Lyrics color", "Default pink / Accent sync", ry);
    ui.text_in(PX, R::new(rx, ry, rw, 18), "Lyrics color", t.text_hi);
    ry += 24;
    for (sel, title_s, sub_s, act) in [
        (!s.lyrics_accent, "Default pink", "Sakura pink (#FF94B8)", Act::SBool("lyrics_pink")),
        (s.lyrics_accent, "Accent sync", "Follow shell palette accent", Act::SBool("lyrics_accent")),
    ] {
        yami_px::ui::probe_record(title_s, sub_s, ry);
        let lr = R::new(rx, ry, rw, 50);
        let hov = ui.hover(lr);
        let down = hov && ui.down;
        if sel {
            if is_glass {
                let face = if t.light { C::hex(0xffffff).alpha(0.46) } else { t.surface_hi.lerp(C::hex(0xffffff), 0.10).alpha(0.28) };
                ui.cv.glass_slab(lr, 4, face, t.red.alpha(0.75), down);
            } else {
                let face = if t.light { C::hex(0xffffff) } else { t.surface_hi };
                ui.cv.slab_3d(lr, 4, face, down);
            }
            ui.cv.icon("check", lr.x + 12, lr.y + 10, 2, if t.light && !is_glass { t.text_hi } else { t.red });
        } else {
            let face = if is_glass {
                if t.light {
                    C::hex(0xffffff).alpha(if hov { 0.30 } else { 0.16 })
                } else {
                    C::hex(0x000000).alpha(if hov { 0.18 } else { 0.24 })
                }
            } else if t.light {
                if hov { C::hex(0xfaf8f3) } else { C::hex(0xf4f1ea) }
            } else if hov {
                t.surface_hi
            } else {
                t.surface
            };
            ui.cv.tactile_well(lr, 4, face, card_bd, t.light);
            ui.cv.rounded_fill(R::new(lr.x + 16, lr.y + 15, 5, 5), 1, t.text_faint);
        }
        let (dx, dy) = if sel && down { (-1, 2) } else { (0, 0) };
        ui.text_in(PX, R::new(lr.x + 34 + dx, lr.y + 7 + dy, lr.w - 44, 18), title_s, if sel || hov { t.text_hi } else { t.text });
        ui.text_in(PX, R::new(lr.x + 34 + dx, lr.y + 26 + dy, lr.w - 44, 16), sub_s, t.text_faint);
        ui.zone(lr, act, Cur::Pointer);
        ry += 58;
    }

    // 7 Sculpted Square Accent Swatch Chips inside Right Card (matching image_3e3a3e.png + thick white outline on active)
    let rchip_y = c_right.bottom() - 40;
    let pink = C::hex(0xff94b8);
    let rchips = [
        pink,
        live_t.red,
        live_t.dim.lerp(C::hex(0x8c7b72), 0.45),
        live_t.blood.lerp(C::hex(0x8e5d56), 0.35),
        live_t.dim.lerp(C::hex(0x7c665d), 0.45),
        live_t.surface_hi.lerp(C::hex(0x5b554e), 0.60),
        C::hex(0x282725),
    ];
    let mut rcx = rx + 2;
    for (idx, c) in rchips.into_iter().enumerate() {
        if rcx + 24 > rx + rw {
            break;
        }
        let cr = R::new(rcx, rchip_y, 24, 24);
        let active_outline = (idx == 0 && !s.lyrics_accent) || (idx == 1 && s.lyrics_accent);
        ui.cv.swatch_chip(cr, c, active_outline, t.light);
        if idx == 0 {
            ui.zone(cr, Act::SBool("lyrics_pink"), Cur::Pointer);
        } else if idx == 1 {
            ui.zone(cr, Act::SBool("lyrics_accent"), Cur::Pointer);
        }
        rcx += 33;
    }
    ui.cv.reach = ui.cv.reach.max(c_left.bottom());
}

/// чужие программы в цветах палитры (themeApps, #17): каждую можно выключить — тогда yami её не трогает
/// (у kitty уходит наша строка include); шелл, экран входа, рамки niri и свои шаблоны — всегда
fn app_themes(ui: &mut Ui, st: &State, b: R, tw: i32) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, tw, "программы в цветах палитры");
    for (i, (id, name, hint)) in crate::config::THEME_APPS.iter().enumerate() {
        let on = s.theme_apps.iter().any(|a| a == id);
        let x = if i % 2 == 0 { b.x } else { b.x + half + 20 };
        ui.toggle(R::new(x, y, half, 40), name, hint, on, Act::SThemeApp(id));
        if i % 2 == 1 {
            y += 46;
        }
    }
    if crate::config::THEME_APPS.len() % 2 == 1 {
        y += 46;
    }
    // #31: Nautilus и другие приложения libadwaita — в своём виде, остальной GTK — в палитре
    if s.theme_apps.iter().any(|a| a == "gtk") {
        ui.toggle(R::new(b.x, y, b.w, 40), "GTK 4 тоже", "libadwaita: Nautilus, приложения GNOME; выкл — их собственный вид", s.theme_gtk4, Act::SBool("theme_gtk4"));
        y += 46;
    }
    ui.wrap(PX, R::new(b.x, y, b.w, 40), "выключенную программу yami не трогает; всегда в палитре: шелл, экран входа, рамки niri, свои шаблоны. Курсор — окна → курсор", t.text_faint, 2);
    y += 48;
    // свой конфиг fastfetch, своя палитра starship (#27): yami их не перезаписывает и говорит об этом
    for n in crate::restyle::app_notes(&st.restyle) {
        ui.wrap(PX, R::new(b.x, y, b.w, 40), &n, t.text_dim, 2);
        y += 40;
    }
    y += 6;
    y = title(ui, b.x, y, b.w, "свои шаблоны");
    let help = "файл в ~/.config/yami/templates — конфиг программы, где цвета записаны как {{accent}}, {{bg}}, {{text}}, {{color1}}… (.strip — без #, .rgb — r, g, b). Строка «yami-output: ~/путь» — куда писать, «yami-reload: USR1 программа» — кому сказать перечитать. Изменённый руками файл не перезаписывается, шаблон с неизвестным цветом не пишется; правка в папке шаблонов применяется сама.";
    ui.wrap(PX, R::new(b.x, y, b.w, 120), help, t.text_dim, 6);
    y += 124;
    ui.button(R::new(b.x, y, 220, 28), "папка шаблонов", "folder", Tone::Plain, false, true, Act::SCycle("templates_open"));
    ui.button(R::new(b.x + 230, y, 220, 28), "перекрасить сейчас", "reboot", Tone::Plain, false, true, Act::SCycle("theme_rerun"));
    y += 40;
    // что вышло у каждого шаблона в последний раз (restyle.json)
    y = crate::restyle::draw(ui, st, b, y);
    // готовые шаблоны (#31): вшиты в шелл, «добавить» кладёт копию к своим
    y = title(ui, b.x, y + 6, b.w, "готовые шаблоны");
    ui.wrap(PX, R::new(b.x, y, b.w, 40), "для программ, которых yami не знает: копия ляжет к твоим шаблонам, а программе нужна одна строка справа", t.text_dim, 2);
    y += 44;
    for (i, (file, name, hint, _)) in crate::catalog::ALL.iter().enumerate() {
        let have = st.restyle.tpls.iter().any(|tp| tp.file == *file);
        ui.cv.text_in(ui.f, PX, R::new(b.x, y, 110, 30), name, if have { t.text_dim } else { t.text });
        ui.cv.text_in(ui.f, PX, R::new(b.x + 116, y, b.w - 116 - 140, 30), hint, t.text_faint);
        ui.button(R::new(b.right() - 130, y + 2, 130, 26), if have { "добавлен" } else { "добавить" }, if have { "check" } else { "plus" }, Tone::Plain, have, !have, Act::STplAdd(i));
        y += 32;
    }
}

pub(crate) fn tab_widgets(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let y0 = title(ui, b.x, b.y, b.w, "виджеты рабочего стола");
    // список слева
    let lw = 200;
    let mut y = y0;
    for w in &s.widgets {
        let r = R::new(b.x, y, lw, 28);
        let sel = st.sel_widget == w.id;
        ui.button(r, "", "", Tone::Ghost, sel, true, Act::SWidgetSel(w.id));
        let c = if w.on { t.ok } else { t.text_faint };
        ui.cv.fill(R::new(r.x + 8, r.cy() - 3, 6, 6), c);
        let extra = if w.kind == "graph" { format!(" · {}", crate::i18n::tr(name_of(SOURCES, &w.source))) } else { String::new() };
        ui.text_in(PX, R::new(r.x + 22, r.y, r.w - 26, r.h), &format!("{}{}", crate::i18n::tr(name_of(KINDS, &w.kind)), extra), if sel { t.text_hi } else if w.on { t.text } else { t.text_faint });
        y += 30;
    }
    y += 8;
    ui.text_in(PX, R::new(b.x, y, lw, 20), "добавить:", t.text_dim);
    y += 22;
    for (i, (k, n)) in KINDS.iter().enumerate() {
        let r = R::new(b.x + (i as i32 % 2) * (lw / 2 + 2), y + (i as i32 / 2) * 28, lw / 2 - 2, 24);
        ui.button(r, n, "", Tone::Plain, false, true, Act::SWidgetAdd(k));
    }
    // параметры справа
    let px = b.x + lw + 20;
    let pw = b.right() - px;
    let Some(w) = s.widgets.iter().find(|w| w.id == st.sel_widget) else {
        ui.text_in(PX, R::new(px, y0, pw, 20), "выбери виджет слева", t.text_faint);
        return;
    };
    let id = w.id;
    let mut y = y0;
    ui.toggle(R::new(px, y, pw, 26), "показывать", "", w.on, Act::SWidgetOpt(id, "on"));
    y += 34;
    let row = |ui: &mut Ui, y: &mut i32, label: &str, val: &str, key: &'static str| {
        opt_btn(ui, R::new(px, *y, pw, 26), label, val, Act::SWidgetOpt(id, key));
        *y += 30;
    };
    match w.kind.as_str() {
        "graph" => {
            row(ui, &mut y, "источник", name_of(SOURCES, &w.source), "source");
            row(ui, &mut y, "вид графика", name_of(STYLES, &w.style), "style");
            row(ui, &mut y, "анимация", name_of(ANIMS, &w.anim), "anim");
        }
        "net" => {
            row(ui, &mut y, "вид графика", name_of(STYLES, &w.style), "style");
            row(ui, &mut y, "анимация", name_of(ANIMS, &w.anim), "anim");
        }
        "media" => row(ui, &mut y, "эквалайзер", name_of(STYLES, &w.style), "style"),
        "script" => {
            // имя файла — как есть, не переводится
            opt_btn(ui, R::new(px, y, pw, 26), "скрипт", if w.source.is_empty() { "—" } else { &w.source }, Act::SWidgetOpt(id, "source"));
            y += 30;
            if crate::plugins::scripts().is_empty() {
                ui.wrap(crate::font::PX, R::new(px, y, pw, 40), "положи исполняемый скрипт в ~/.config/yami/scripts (как модуль бара)", t.text_faint, 2);
                y += 40;
            }
        }
        _ => {}
    }
    row(ui, &mut y, "размер", name_of(SIZES, &w.size), "size");
    row(ui, &mut y, "цвет", name_of(COLORS, &w.color), "color");
    y += 4;
    ui.toggle(R::new(px, y, if w.kind == "clock" { pw / 3 } else { pw / 2 }, 26), "подложка", "", w.frame, Act::SWidgetOpt(id, "frame"));
    if matches!(w.kind.as_str(), "graph" | "net" | "media") {
        ui.toggle(R::new(px + pw / 2, y, pw / 2, 26), "подпись", "", w.label, Act::SWidgetOpt(id, "label"));
    }
    if w.kind == "clock" {
        ui.toggle(R::new(px + pw / 3, y, pw / 3, 26), "секунды", "", w.seconds, Act::SWidgetOpt(id, "seconds"));
        ui.toggle(R::new(px + pw * 2 / 3, y, pw / 3, 26), "дата", "", w.date, Act::SWidgetOpt(id, "date"));
    }
    y += 40;
    // живое превью графика
    if matches!(w.kind.as_str(), "graph" | "net") {
        let r = R::new(px, y, pw, 70);
        ui.cv.pxbox(r, &BoxStyle::new(t.code_bg, t.border));
        let (ser, full) = if w.kind == "net" { (&st.sys.h_rx, st.sys.h_rx.max().max(65536.0)) } else { st.sys.series(&w.source) };
        let data: Vec<f32> = ser.tail(160).iter().map(|v| v / full).collect();
        widgets::graph(ui, r.inset(6), &data, &w.style, &w.anim, st.sys_phase(), widgets::color(&t, &w.color), None);
        y += 80;
    }
    let bw = (pw - 12) / 3;
    ui.button(R::new(px, y, bw, 28), "расставить", "drag", Tone::Primary, false, true, Act::SEdit);
    ui.button(R::new(px + bw + 6, y, bw, 28), "на место", "reboot", Tone::Plain, false, true, Act::SResetPos);
    ui.button(R::new(px + 2 * (bw + 6), y, bw, 28), "убрать", "trash", Tone::Danger, false, true, Act::SWidgetDel(id));
    y += 44;
    // для всех виджетов без подложки: читаемы на любых обоях
    y = title(ui, px, y, pw, "без подложки");
    ui.toggle(R::new(px, y, pw, 40), "в тон обоям", "на светлом — тёмный текст с тенью", s.widget_contrast, Act::SBool("widget_contrast"));
}

/// пиксельность одним ползунком: 0 — гладко, 1 — мягче, 2 — только yami, 3 — всё пиксельное (по умолчанию)
pub(crate) const PIXEL_LEVELS: [&str; 4] = ["гладко", "мягче", "только yami", "всё пиксельное"];

/// где сейчас ползунок пиксельности: по шрифтам, значкам и курсору (свои сочетания — ближайшее)
pub(crate) fn pixel_level(s: &crate::config::Settings) -> usize {
    let smooth = |f: &str| !f.is_empty() && !font::is_pixel_family(f);
    if smooth(&s.font_shell) {
        0
    } else if !s.icon_pixel || smooth(&s.font_files) || smooth(&s.font_view) {
        1
    } else if smooth(&s.font_ui) {
        2
    } else {
        3
    }
}

pub(crate) fn tab_look(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    // стиль — общий для шелла и всех модулей (style.json); свой у модуля — style.<модуль>.json
    let mut y = title(ui, b.x, b.y, b.w, "стиль всех модулей");
    opt_btn(ui, R::new(b.x, y, half, 26), "стиль", if s.preset == "plain" { "нейтральный" } else { "пиксельный" }, Act::SCycle("preset"));
    opt_btn(ui, R::new(b.x + half + 20, y, half, 26), "углы", corners_name(&s.corners), Act::SCycle("corners"));
    y += 34;
    opt_btn(ui, R::new(b.x, y, half, 26), "тень", shadow_name(&s.shadow), Act::SCycle("shadow"));
    let rad = if s.radius < 0 { "как у стиля".to_string() } else { format!("{} px", s.radius) };
    opt_btn(ui, R::new(b.x + half + 20, y, half, 26), "радиус углов", &rad, Act::SCycle("radius"));
    y += 34;
    let is_drawer = s.launcher_layout == "drawer";
    opt_btn(
        ui,
        R::new(b.x, y, if is_drawer { half } else { b.w }, 26),
        "меню программ",
        match s.launcher_layout.as_str() {
            "float" => "Floating",
            "drawer" => "Drawer",
            _ => "List",
        },
        Act::SCycle("launcher_layout"),
    );
    if is_drawer {
        opt_btn(
            ui,
            R::new(b.x + half + 20, y, half, 26),
            "Drawer rows",
            &format!("{}", s.drawer_rows.clamp(2, 4)),
            Act::SCycle("drawer_rows"),
        );
        y += 34;
        ui.toggle(
            R::new(b.x, y, b.w, 36),
            "карточки в док-меню",
            "анимированные карточки приложений с названием и описанием (выкл — значки)",
            s.drawer_cards,
            Act::SBool("drawer_cards"),
        );
        y += 42;
        if s.drawer_cards {
            opt_btn(
                ui,
                R::new(b.x, y, b.w, 26),
                "Drawer layout",
                if s.drawer_layout == 0 { "Cartridge" } else { "Card" },
                Act::SCycle("drawer_layout"),
            );
            y += 34;
        }
    } else {
        y += 34;
    }
    ui.toggle(
        R::new(b.x, y, b.w, 36),
        "Quick Launcher",
        "Keyboard-first slanted launcher bar (default Alt+Space)",
        s.quick_launcher,
        Act::SBool("quick_launcher"),
    );
    y += 42;
    if s.quick_launcher {
        let ql_key = crate::keys::BINDS
            .iter()
            .find(|kb| kb.id == "quick-launcher")
            .map(|kb| crate::keys::key_of(s, kb))
            .unwrap_or_else(|| "Alt+Space".to_string());
        let ql_val = if ql_key.is_empty() { "None" } else { ql_key.as_str() };
        opt_btn(
            ui,
            R::new(b.x, y, b.w, 26),
            "Quick Launcher key",
            ql_val,
            Act::KeyRec("quick-launcher".to_string()),
        );
        y += 34;
        let dd_open = QL_STYLE_DD.with(|c| c.get());
        let ql_style_lbl = if s.quick_launcher_style == "classic" {
            "Classic"
        } else {
            "Slant Box"
        };
        let dd_r = R::new(b.x, y, b.w, 28);
        let dd_hov = ui.hover(dd_r);
        let t = ui.t;
        ui.cv.rounded_fill(dd_r, 4, if dd_open || dd_hov { t.surface_hi } else { t.surface });
        ui.cv.rounded_outline(dd_r, 4, 1, if dd_open || dd_hov { t.red } else { t.border });
        ui.text_in(PX, R::new(dd_r.x + 10, dd_r.y, dd_r.w / 2, dd_r.h), "Quick Launcher layout", t.text_dim);
        ui.cv.text_right(ui.f, PX, R::new(dd_r.x, dd_r.y, dd_r.w - 26, dd_r.h), ql_style_lbl, t.text_hi);
        ui.cv.icon(if dd_open { "up" } else { "down" }, dd_r.right() - 20, dd_r.cy() - 7, 2, t.red);
        ui.zone(dd_r, Act::SCycle("ql_style_dd"), Cur::Pointer);
        y += 32;
        if dd_open {
            let menu_h = 2 * 34 + 8;
            let mr = R::new(b.x, y, b.w, menu_h);
            ui.cv.rounded_fill(mr, 4, t.code_bg);
            ui.cv.rounded_outline(mr, 4, 1, t.red.alpha(0.75));
            let opts: [(&str, &str, &str, &str); 2] = [
                ("slantbox", "Slant Box", "Fast rounded slanted boxes with crisp borders", "ql_style_slantbox"),
                ("classic", "Classic", "Sharp slanted cards with capsule filter pills", "ql_style_classic"),
            ];
            for (oi, (id, name, desc, act_k)) in opts.into_iter().enumerate() {
                let ir = R::new(mr.x + 4, mr.y + 4 + oi as i32 * 34, mr.w - 8, 30);
                let sel = s.quick_launcher_style == id;
                let ihov = ui.hover(ir);
                ui.cv.rounded_fill(
                    ir,
                    4,
                    if sel {
                        t.red.alpha(0.18)
                    } else if ihov {
                        t.surface_hi
                    } else {
                        t.surface.alpha(0.65)
                    },
                );
                if sel || ihov {
                    ui.cv.rounded_outline(ir, 4, 1, if sel { t.red } else { t.border });
                }
                if sel {
                    ui.cv.icon("check", ir.x + 8, ir.cy() - 7, 2, t.red);
                }
                let nw = ui.cv.text_in(
                    ui.f,
                    PX,
                    R::new(ir.x + 28, ir.y, 110, ir.h),
                    name,
                    if sel || ihov { t.text_hi } else { t.text },
                );
                let dx = ir.x + 36 + nw;
                let dw = (ir.right() - dx - 8).max(0);
                if dw > 40 {
                    ui.cv.text_in(ui.f, PX, R::new(dx, ir.y, dw, ir.h), desc, t.text_dim);
                }
                ui.zone(ir, Act::SCycle(act_k), Cur::Pointer);
            }
            y += menu_h + 6;
        } else {
            y += 2;
        }
        if s.quick_launcher_style == "classic" {
            ui.toggle(
                R::new(b.x, y, b.w, 36),
                "Classic slant filter pills",
                "Use slanted pill boxes for the filter bar below Search",
                s.quick_launcher_classic_slant_pills,
                Act::SBool("quick_launcher_classic_slant_pills"),
            );
            y += 42;
        }
        ui.toggle(
            R::new(b.x, y, b.w, 36),
            "Quick Launcher blur",
            "Frosted glass blur behind the slanted Quick Launcher panels",
            s.quick_launcher_blur,
            Act::SBool("quick_launcher_blur"),
        );
        y += 42;
        ui.toggle(
            R::new(b.x, y, b.w, 36),
            "Quick Launcher skwd accent",
            "Tint Quick Launcher accents with live skwd-wall color (off = monochrome)",
            s.quick_launcher_accent,
            Act::SBool("quick_launcher_accent"),
        );
        y += 42;
    }
        let dim_lbl = if s.launcher_dim <= 0.005 { "Off".to_string() } else { format!("{:.0}%", s.launcher_dim * 100.0) };
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "Launcher dim",
        s.launcher_dim / 0.9,
        &dim_lbl,
        18,
        Act::SSlider("launcher_dim", 0.0, 0.9, 18),
    );
    y += 48;
    // пиксельность и лёгкий режим — первыми: их ищут, когда стиль надоел или стол тормозит
    y = title(ui, b.x, y, b.w, "пиксельность и нагрузка");
    let lvl = pixel_level(s);
    ui.slider(R::new(b.x, y, half, 40), "пиксельность", lvl as f32 / 3.0, PIXEL_LEVELS[lvl], 4, Act::SSlider("pixel_level", 0.0, 3.0, 3));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "лёгкий режим", "без размытия и анимаций", s.lite, Act::SBool("lite"));
    y += 48;
    // размытие рисует niri (ext-background-effect), каждый кадр
    ui.toggle(R::new(b.x, y, half, 26), "размытие под панелями", "", s.blur_shell, Act::SBool("blur_shell"));
    ui.toggle(R::new(b.x + half + 20, y, half, 26), "размытие под терминалами", "", s.blur_term, Act::SBool("blur_term"));
    y += 38;
    // анимации — своя вкладка (animtab.rs); развёртка — только шелл
    ui.toggle(R::new(b.x, y, b.w, 26), "строки развёртки на панелях шелла (как на старом мониторе)", "", s.scanlines, Act::SBool("scanlines"));
    y += 38;
    ui.toggle(R::new(b.x, y, b.w, 40), "Modern UI icons", "Clean vector wifi, battery, volume & bar icons (off = pixel)", s.modern_icons, Act::SBool("modern_icons"));
    y += 46;
    ui.toggle(R::new(b.x, y, half, 40), "New Settings UI", "Tactile Studio + Sub-tabs (off = classic 800x600)", s.settings_modern, Act::SBool("settings_modern"));
    let pm = match s.settings_paper_mode.as_str() {
        "black" => "Matte Black Studio",
        "glass" => "Classic Glass",
        _ => "Alabaster White Studio",
    };
    opt_btn(ui, R::new(b.x + half + 20, y + 6, half, 28), "Settings surface", pm, Act::SCycle("settings_paper_mode"));
    y += 46;
    if s.settings_modern {
        let tm = match s.settings_tabs_mode.as_str() {
            "left" => "Drop left",
            "right" => "Drop right (push)",
            _ => "Inline sub-tabs",
        };
        opt_btn(ui, R::new(b.x, y, b.w, 28), "Settings tabs", tm, Act::SCycle("settings_tabs_mode"));
        y += 38;
    }
    y = title(ui, b.x, y, b.w, "значки программ");
    y = crate::iconsets::draw_icons(ui, st, b, y);
    y = title(ui, b.x, y, b.w, "курсор");
    crate::iconsets::draw_cursors(ui, st, b, y);
}

fn corners_name(id: &str) -> &'static str {
    match id {
        "notch" => "срезанные",
        "round" => "скруглённые",
        "square" => "прямые",
        _ => "как у стиля",
    }
}

fn shadow_name(id: &str) -> &'static str {
    match id {
        "hard" => "жёсткая",
        "soft" => "мягкая",
        "none" => "нет",
        _ => "как у стиля",
    }
}

/// подпись узора проявления (gfx::Reveal)
pub(crate) fn reveal_name(id: &str) -> &'static str {
    match id {
        "fade" => "плавно",
        "none" => "сразу",
        "scan" => "развёртка",
        "noise" => "шум",
        "wipe" => "диагональ",
        "blocks" => "блоки",
        _ => "дизеринг",
    }
}

pub(crate) fn tab_system(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "простой");
    let mins = |m: u32| if m == 0 { "никогда".to_string() } else { crate::tf!("{m} мин", "{m} min", "{m} min") };
    ui.slider(R::new(lx, y, half, 40), "заблокировать через", s.lock_after as f32 / 60.0, &mins(s.lock_after), 12, Act::SSlider("lock_after", 0.0, 60.0, 20));
    ui.slider(R::new(rx, y, half, 40), "погасить экран через", s.screen_off_after as f32 / 60.0, &mins(s.screen_off_after), 12, Act::SSlider("screen_off_after", 0.0, 60.0, 20));
    y += 52;
    ui.toggle(R::new(lx, y, half, 40), "запирать перед сном", "крышка, suspend, таймер системы", s.lock_sleep, Act::SBool("lock_sleep"));
    y += 46;
    // ночной свет: wlsunset; по координатам — от заката до восхода, иначе по часам
    y = title(ui, b.x, y, b.w, "ночной свет: по солнцу или по часам");
    let has = crate::doctor::which("wlsunset");
    ui.toggle(R::new(lx, y, half, 40), "теплее вечером", if has { "wlsunset" } else { "нужен wlsunset" }, s.night, Act::SBool("night"));
    num_btn(ui, R::new(rx, y + 6, half, 26), "температура, K", s.num("night_temp"), "night_temp");
    y += 46;
    // координаты есть — по закату и восходу, часы тогда не нужны
    let gf = st.field_focus == Some("night_geo");
    let by_sun = crate::night::geo(&s.night_geo).is_some();
    ui.field(R::new(lx, y, half, 26), &st.geo_field, if s.night_geo.is_empty() { "широта, долгота — по солнцу" } else { &s.night_geo }, gf, false, Act::SField("night_geo"));
    if by_sun {
        ui.text_in(PX, R::new(rx + 8, y, half - 8, 26), "по закату и восходу", ui.t.text_faint);
    } else {
        let qw = (half - 8) / 2;
        num_btn(ui, R::new(rx, y, qw, 26), "с", s.num("night_on_h"), "night_on_h");
        num_btn(ui, R::new(rx + qw + 8, y, qw, 26), "до", s.num("night_off_h"), "night_off_h");
    }
    y += 40;
    y = title(ui, b.x, y, b.w, "язык и вход");
    // название языка — на нём самом (не переводится: opt_btn пропускает его через таблицу как есть)
    let lang = if s.lang.is_empty() { "авто" } else { yami_px::i18n::name(&s.lang) };
    opt_btn(ui, R::new(lx, y, half, 26), "язык", lang, Act::SCycle("lang"));
    ui.toggle(R::new(rx, y, half, 26), "вернуть программы при входе", "", s.session_restore, Act::SBool("session_restore"));
    y += 40;
    // конфиг niri — человека: yami только строка include в его начале, части включаются здесь
    y = title(ui, b.x, y, b.w, "niri: что приносит yami");
    let nl = &st.niri_link;
    let (state, c) = if nl.connected {
        (crate::tf!("подключён: {}", "connected: {}", "conectado: {}", yami_px::paths::pretty(&nl.path)), ui.t.ok)
    } else if nl.exists {
        (crate::tf!("не подключён к {}", "not in {}", "fora de {}", yami_px::paths::pretty(&nl.path)), ui.t.warn)
    } else {
        ("конфига niri пока нет".to_string(), ui.t.warn)
    };
    ui.text_in(PX, R::new(lx, y, half, 28), &state, c);
    if nl.connected {
        ui.button(R::new(rx, y, half, 28), "убрать строку yami", "close", Tone::Plain, false, true, Act::SCycle("niri_disconnect"));
    } else {
        ui.button(R::new(rx, y, half, 28), "подключить одной строкой", "plus", Tone::Primary, false, true, Act::SCycle("niri_connect"));
    }
    y += 34;
    if !st.niri_note.is_empty() {
        y += ui.wrap(PX, R::new(lx, y, b.w, 40), &st.niri_note, ui.t.text_dim, 3) + 6;
    }
    y = niri_parts(ui, st, b, y);
    y = title(ui, b.x, y, b.w, "быстро");
    let bw = (b.w - 18) / 4;
    for (i, (label, icon, act)) in [("заблокировать", "lock", Act::SCycle("do_lock")), ("микшер", "speaker", Act::Pavu), ("процессы", "cpu", Act::SysMon), ("перечитать", "reboot", Act::SCycle("reload"))].into_iter().enumerate() {
        ui.button(R::new(b.x + i as i32 * (bw + 6), y, bw, 28), label, icon, Tone::Plain, false, true, act);
    }
    y += 34;
    // для тех, кто правит руками: файл открывается в редакторе, справка — yami-shell config
    ui.button(R::new(b.x, y, bw * 2 + 6, 28), "файл настроек", "pen", Tone::Plain, false, true, Act::SCycle("open_config"));
    ui.text_in(PX, R::new(b.x + bw * 2 + 18, y, b.w - bw * 2 - 18, 28), "или: yami-shell config list", ui.t.text_faint);
}

/// части yami в конфиге niri (вкладка «система» и шаг первой настройки): каждая — свой include
pub(crate) fn niri_parts(ui: &mut Ui, st: &State, b: R, mut y: i32) -> i32 {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    for (i, (k, name, hint, on)) in [
        ("niri_look", "вид niri от yami", "ввод, окна, анимации", s.niri_look),
        ("niri_keys", "клавиши yami", "настройки → клавиши", s.niri_keys),
        ("niri_rules", "правила окон", "размытие, игры, плавающие окна", s.niri_rules),
        ("niri_colors", "цвета и курсор", "рамки окон в палитре", s.niri_colors),
        ("niri_screens", "экраны", "настройки → экраны", s.niri_screens),
    ]
    .into_iter()
    .enumerate()
    {
        let x = if i % 2 == 0 { lx } else { rx };
        ui.toggle(R::new(x, y, half, 40), name, hint, on, Act::SBool(k));
        if i % 2 == 1 {
            y += 46;
        }
    }
    y += 46;
    y += ui.wrap(PX, R::new(lx, y, b.w, 40), "что написано в config.kdl ниже строки yami — главнее любой части", ui.t.text_faint, 2) + 12;
    y
}

/// уведомления: как ведут себя карточки, где они и где громкость с яркостью
pub(crate) fn tab_notif(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "карточки");
    ui.toggle(R::new(lx, y, half, 40), "не беспокоить", "только срочные", s.dnd, Act::SBool("dnd"));
    ui.slider(R::new(rx, y, half, 40), "сколько висит", (s.notif_timeout as f32 - 2.0) / 28.0, &crate::tf!("{} с", "{} s", "{} s", s.notif_timeout), 12, Act::SSlider("notif_timeout", 2.0, 30.0, 14));
    y += 48;
    ui.toggle(R::new(lx, y, half, 40), "картинки в карточках", "значки и превью от программ", s.notif_images, Act::SBool("notif_images"));
    ui.toggle(R::new(rx, y, half, 40), "в записи и трансляциях", "выкл — зрители их не видят", s.notif_cast, Act::SBool("notif_cast"));
    y += 46;
    opt_btn(ui, R::new(lx, y, half, 26), "на экране сразу", &s.notif_max.to_string(), Act::SCycle("notif_max"));
    opt_btn(ui, R::new(rx, y, half, 26), "в истории", &s.notif_history.to_string(), Act::SCycle("notif_history"));
    y += 40;
    y = title(ui, b.x, y, b.w, "где на экране — щёлкни место на схеме");
    // две схемы экрана: углы карточек и места OSD; бар — у своего края, туда не встают
    let mh = crate::screenmap::draw(ui, st, R::new(lx + 6, y + 4, half - 12, 160), crate::screenmap::Pick::Notif);
    crate::screenmap::draw(ui, st, R::new(rx + 6, y + 4, half - 12, 160), crate::screenmap::Pick::Osd);
    y += mh + 8;
    opt_btn(ui, R::new(lx, y, half, 26), "карточки", crate::widgets::name_of(crate::notif::POS, &s.notif_pos), Act::SCycle("notif_pos"));
    opt_btn(ui, R::new(rx, y, half, 26), "громкость и яркость", crate::widgets::name_of(crate::notif::OSD_POS, &s.osd_pos), Act::SCycle("osd_pos"));
    y += 32;
    num_btn(ui, R::new(lx, y, half, 26), "от края", s.num("notif_offset"), "notif_offset");
    if s.osd_pos != "center" {
        num_btn(ui, R::new(rx, y, half, 26), "от края", s.num("osd_offset"), "osd_offset");
    }
    y += 36;
    // яркость: подсветка ноутбука (bright.rs), у настольного монитора её нет
    ui.toggle(R::new(rx, y, half, 40), "яркость на экране", "при смене подсветки ноутбука", s.osd_bright, Act::SBool("osd_bright"));
    y += 50;
    y = title(ui, b.x, y, b.w, "сервер");
    ui.toggle(R::new(lx, y, b.w, 40), "сервер уведомлений yami", "выкл — mako, dunst и т.п. (после перезапуска шелла)", s.agent_notif, Act::SBool("agent_notif"));
}

pub(crate) fn tab_dock(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "док");
    ui.toggle(R::new(b.x, y, half, 40), "показывать док", "закреплённое и открытые окна", s.dock, Act::SBool("dock"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "прыжок при запуске", "значок подскакивает ступенями", s.dock_bounce, Act::SBool("dock_bounce"));
    y += 46;
    ui.toggle(R::new(b.x, y, half, 40), "открытые программы", "не только закреплённые", s.dock_running, Act::SBool("dock_running"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "подписи", "имя или заголовок окна", s.dock_labels, Act::SBool("dock_labels"));
    y += 46;
    ui.toggle(R::new(b.x, y, half, 40), "кнопка программ", "в начале дока", s.dock_launcher, Act::SBool("dock_launcher"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "корзина", "в конце дока", s.dock_trash, Act::SBool("dock_trash"));
    y += 46;
    ui.toggle(R::new(b.x, y, b.w, 40), "Trash sound effects", "KDE Dolphin style on trash / empty", s.trash_sfx, Act::SBool("trash_sfx"));
    y += 48;
    let side = match s.dock_side.as_str() {
        "top" => "сверху",
        "left" => "слева",
        "right" => "справа",
        _ => "снизу",
    };
    let hide = match s.dock_hide.as_str() {
        "never" => "никогда (занимает место)",
        "always" => "всегда — выезжает у края",
        _ => "умно — виден на пустом столе",
    };
    opt_btn(ui, R::new(b.x, y, b.w, 26), "край экрана", side, Act::SCycle("dock_side"));
    y += 32;
    opt_btn(ui, R::new(b.x, y, b.w, 26), "прятать", hide, Act::SCycle("dock_hide"));
    y += 32;
    let anim = match s.dock_anim.as_str() {
        "wave" => "волна — соседи тоже растут",
        "lift" => "подъём без роста",
        "none" => "нет",
        _ => "рост и подъём",
    };
    opt_btn(ui, R::new(b.x, y, b.w, 26), "при наведении", anim, Act::SCycle("dock_anim"));
    y += 34;
    ui.slider(R::new(b.x, y, b.w, 40), "размер значков", (s.dock_size as f32 - 24.0) / 40.0, &format!("{} px", s.dock_size), 10, Act::SSlider("dock_size", 24.0, 64.0, 10));
    y += 50;
    y = title(ui, b.x, y, b.w, "закреплённые");
    let mut x = b.x;
    for id in s.dock_pins.iter() {
        let Some(a) = st.apps.iter().find(|a| &a.id == id) else { continue };
        let r = R::new(x, y, 30, 30);
        if x + 30 > b.right() {
            break;
        }
        let hov = ui.hover(r);
        ui.cv.pxbox(r, &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, if hov { t.red } else { t.border }));
        ui.app_icon(&a.icon, r.x + 3, r.y + 3, 24, 1.0);
        ui.zone(r, Act::DockPin(id.clone(), 0), Cur::Pointer);
        x += 36;
    }
    ui.text_in(PX, R::new(b.x, y + 36, b.w, 18), "щелчок — убрать · порядок и закрепление — ПКМ по значку в доке", t.text_faint);
}

pub(crate) fn tab_windows(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    // отступы, углы и рамка окон: niri gaps/struts и правила в rules.kdl (применяются сразу)
    let mut y = title(ui, b.x, b.y, b.w, "окна: отступы от краёв и между, углы, рамка");
    let cw = (b.w - 24) / 3;
    let col = |i: i32| b.x + i * (cw + 12);
    let nums = [("win_left", "слева"), ("win_right", "справа"), ("win_gap", "между"), ("win_top", "сверху"), ("win_bottom", "снизу"), ("win_radius", "углы"), ("win_border", "рамка окна")];
    for (i, (k, label)) in nums.into_iter().enumerate() {
        let i = i as i32;
        num_btn(ui, R::new(col(i % 3), y + i / 3 * 32, cw, 26), label, s.num(k), k);
    }
    let t = ui.t;
    let corners = if s.num("win_radius") == 0 { "углы прямые, как пиксели" } else { "игры и окна на весь экран — с прямыми углами" };
    ui.text_in(PX, R::new(col(1) + 4, y + 64, cw * 2 + 8, 26), corners, t.text_faint);
    y += 100;
    y = title(ui, b.x, y, b.w, "плавающие окна");
    ui.toggle(R::new(b.x, y, half, 40), "фото и видео", "Telegram, yami-view, mpv…", s.float_media, Act::SBool("float_media"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "картинка в картинке", "в правом нижнем углу", s.float_pip, Act::SBool("float_pip"));
    y += 46;
    ui.slider(R::new(b.x, y, half, 40), "ширина", (s.float_w - 0.3) / 0.65, &format!("{:.0}%", s.float_w * 100.0), 13, Act::SSlider("float_w", 0.3, 0.95, 13));
    ui.slider(R::new(b.x + half + 20, y, half, 40), "высота", (s.float_h - 0.3) / 0.65, &format!("{:.0}%", s.float_h * 100.0), 13, Act::SSlider("float_h", 0.3, 0.95, 13));
    y += 50;
    y = title(ui, b.x, y, b.w, "свои программы");
    let focused = st.field_focus == Some("float_apps");
    ui.field(R::new(b.x, y, b.w - 130, 30), &st.float_field, "app-id через запятую: org.telegram.desktop, imv", focused, false, Act::SField("float_apps"));
    ui.button(R::new(b.right() - 120, y + 2, 120, 26), "применить", "check", Tone::Primary, false, true, Act::SCycle("float_apply"));
    y += 40;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "app-id окна: niri msg windows · правила пишутся в ~/.config/yami/niri/rules.kdl", t.text_faint);
    y += 28;
    // castHide: зрители трансляций видят на месте этих программ чёрное (правило niri block-out-from)
    y = title(ui, b.x, y, b.w, "не показывать в трансляциях");
    let focused = st.field_focus == Some("cast_hide");
    ui.field(R::new(b.x, y, b.w - 300, 30), &st.cast_field, if s.cast_hide.is_empty() { "app-id через запятую" } else { &s.cast_hide }, focused, false, Act::SField("cast_hide"));
    ui.button(R::new(b.right() - 290, y + 2, 120, 26), "применить", "check", Tone::Primary, false, true, Act::SCycle("cast_apply"));
    ui.button(R::new(b.right() - 160, y + 2, 160, 26), "выбрать окно", "window", Tone::Plain, false, true, Act::CastPick);
    y += 40;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "зрители видят на их месте чёрное, у тебя на экране всё как обычно", t.text_faint);
    y += 28;
    y = title(ui, b.x, y, b.w, "режим «стол»");
    ui.toggle(R::new(b.x, y, half, 40), "окна плавают, как в DE", "Mod+Shift+Space — назад к ленте", s.stacking, Act::SBool("stacking"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "заголовки окон", "полоса с кнопками над окном", s.titlebars, Act::SBool("titlebars"));
}

pub(crate) fn tab_shots(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let c = &st.shot_cfg;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "куда");
    ui.toggle(R::new(b.x, y, half, 40), "в буфер обмена", "сразу вставляй куда угодно", c.copy, Act::SBool("shot_copy"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "в папку", "файл png с датой в имени", c.save, Act::SBool("shot_save"));
    y += 50;
    let focused = st.field_focus == Some("shot_dir");
    let shown = c.folder().display().to_string().replace(&crate::config::home().to_string_lossy().to_string(), "~");
    ui.field(R::new(b.x, y, b.w - 130, 30), &st.shot_field, &shown, focused, false, Act::SField("shot_dir"));
    ui.button(R::new(b.right() - 120, y + 2, 120, 26), "применить", "check", Tone::Primary, false, true, Act::SCycle("shot_dir_apply"));
    y += 46;
    y = title(ui, b.x, y, b.w, "оверлей");
    ui.toggle(R::new(b.x, y, half, 40), "лупа", "пиксели под мышью, ctrl+c — цвет", c.loupe, Act::SBool("shot_loupe"));
    ui.toggle(R::new(b.x + half + 20, y, half, 40), "уведомление", "с миниатюрой и кнопками", c.notify, Act::SBool("shot_notify"));
    y += 50;
    let d = crate::tf!("{} с", "{} s", "{} s", c.delay);
    opt_btn(ui, R::new(b.x, y, b.w, 26), "таймер (кнопка ◷ в оверлее)", &d, Act::SCycle("shot_delay"));
    y += 32;
    let conf = if c.confirm == "instant" { "сразу, как отпустил мышь" } else { "пробелом или enter" };
    opt_btn(ui, R::new(b.x, y, b.w, 26), "снимок", conf, Act::SCycle("shot_confirm"));
    y += 40;
    // шторка: зрители трансляции видят её, ты — экран (curtain.rs)
    y = title(ui, b.x, y, b.w, "скрыть экран в трансляции");
    opt_btn(ui, R::new(b.x, y, b.w, 26), "шторка", crate::curtain::style_name(&s.curtain_style), Act::SCycle("curtain_style"));
    y += 34;
    ui.slider(R::new(b.x, y, b.w, 40), "размер пикселей шторки", (s.curtain_cell as f32 - 8.0) / 56.0, &format!("{} px", s.curtain_cell), 14, Act::SSlider("curtain_cell", 8.0, 64.0, 14));
    y += 46;
    let t = ui.t;
    if !st.niri.cast_only {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "этот niri не умеет шторку: окна в трансляции станут чёрными", t.warn);
        y += 24;
    }
    y = title(ui, b.x, y, b.w, "клавиши");
    for (k, v) in [("print", "область · окно · экран"), ("mod+shift+h", "скрыть экран в трансляции"), ("в оверлее", "1–7 инструменты · tab режим · enter готово · ctrl+s файл")] {
        ui.text_in(PX, R::new(b.x, y, 130, 20), k, t.red);
        ui.text_in(PX, R::new(b.x + 140, y, b.w - 140, 20), v, t.text_dim);
        y += 22;
    }
}

pub(crate) fn tab_about(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = b.y;
    let face = font::px(32);
    crate::brand::draw_reveal_logo(ui, R::new(b.x, y, 42, 42), 1.0, true, st.set.animations && !st.set.lite);
    ui.text(face, b.x + 54, y + 4, "YAMI", t.red);
    y += 48;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), &crate::tf!("yami-shell {} — лёгкий Wayland-шелл для niri на Rust", "yami-shell {} — a lightweight Wayland shell for niri, written in Rust", "yami-shell {} — um shell Wayland leve para niri, escrito em Rust", env!("CARGO_PKG_VERSION")), t.text_dim);
    y += 34;
    let up = st.started.elapsed().as_secs();
    let rows = [
        ("память шелла", crate::tf!("{:.1} МБ", "{:.1} MB", "{:.1} MB", st.rss)),
        ("работает", crate::tf!("{} ч {} мин", "{} h {} min", "{} h {} min", up / 3600, up / 60 % 60)),
        ("niri", if st.niri.yami { "yami-niri (форк)".to_string() } else { "стоковый".to_string() }),
        ("окон", st.niri.wins.len().to_string()),
        ("уведомлений в истории", st.notifs.history.len().to_string()),
        ("настройки", "~/.config/yami/shell.json".to_string()),
        ("команды", "yami-shell msg launcher|power|settings|lock|…".to_string()),
    ];
    for (k, v) in rows {
        ui.text_in(PX, R::new(b.x, y, 200, 22), k, t.text_faint);
        ui.text_in(PX, R::new(b.x + 210, y, b.w - 210, 22), &v, t.text);
        y += 26;
    }
    y += 10;
    // шкала памяти: шелл против бюджета 64 МБ
    ui.cv.gauge(R::new(b.x, y, b.w, 12), 32, (st.rss / 64.0).min(1.0), t.red, t.surface.lerp(t.border, 0.3), 2);
    y += 30;
    let bw = (b.w - 12) / 2;
    ui.button(R::new(b.x, y, bw, 30), "первая настройка заново", "about", Tone::Plain, false, true, Act::SCycle("open_welcome"));
    ui.button(R::new(b.x + bw + 12, y, bw, 30), "модули: поставить или убрать", "gear", Tone::Primary, false, true, Act::SCycle("open_setup"));
}


std::thread_local! {
    static QL_STYLE_DD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn toggle_ql_style_dd() {
    QL_STYLE_DD.with(|c| c.set(!c.get()));
}

pub fn close_ql_style_dd() {
    QL_STYLE_DD.with(|c| c.set(false));
}
