//! Nuclear Reaction roster overlay (8 character cards + legend) and the ability demo modal
//! (5x5 before/after grid, Activate / Reset) from the web version. Data lives in roster_data.rs.
use crate::roster_data::{Demo, DEMOS, ROSTER, T};
use crate::ui::{button, card, col, draw_face, draw_spaced, draw_text, measure_text, rrect, rrect_lines, spaced_c, spaced_width, Face, DIM, TEXT};
use macroquad::prelude::*;
use std::f32::consts::PI;

const HEAD: f32 = 48.;
const FOOT: f32 = 34.;
// orb offsets in % of a demo cell, per orb count 1..=3 (web ROSTER_ORB_POS)
const ORBS: [&[(f32, f32)]; 4] = [&[], &[(0., 0.)], &[(-22., -13.), (22., 13.)], &[(-18., -23.), (22., -4.), (-7., 26.)]];

#[derive(Default)]
pub struct Roster { pub open: bool, scroll: f32, demo: Option<Open>, snap: Option<Texture2D>, snap_t: f64, was_open: bool, t0: f64 } // snap: the blurred page behind the modal
struct Open { ci: usize, di: usize, t_act: Option<f64> }

fn wrap(text: &str, size: u16, maxw: f32) -> Vec<String> {
    let mut out = vec![];
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let t = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if !cur.is_empty() && measure_text(&t, None, size, 1.).width > maxw { out.push(std::mem::take(&mut cur)); cur = word.to_string(); } else { cur = t; }
        }
        out.push(cur);
    }
    out
}
fn hit(x: f32, y: f32, w: f32, h: f32) -> bool { let (mx, my) = mouse_position(); mx >= x && mx <= x + w && my >= y && my <= y + h }
fn press() -> bool { is_mouse_button_pressed(MouseButton::Left) }
fn mix(a: u32, over: u32, t: f32) -> Color {
    let (a, o) = (col(a, 1.), col(over, 1.));
    Color::new(a.r + (o.r - a.r) * t, a.g + (o.g - a.g) * t, a.b + (o.b - a.b) * t, 1.)
}
fn ability_h(desc: &str, tw: f32) -> f32 { 30. + wrap(desc, 12, tw).len() as f32 * 14. + 12. }

impl Roster {
    /// Draws the whole overlay for this frame; sets `open = false` when closed.
    /// Layout follows the web page: hero, "how it works" strip, 4-column (2 when narrow) character grid, legend footer.
    pub fn frame(&mut self, now: f64, w: f32, h: f32) {
        if is_key_pressed(KeyCode::Escape) { if self.demo.is_some() { self.demo = None; } else { self.open = false; return; } }
        if self.open && !self.was_open { self.t0 = now; } // the cards fade up each time the page opens
        self.was_open = self.open;
        let free = self.demo.is_none();
        let fresh = |s: &Self| free && s.demo.is_some(); // the modal opened by this very click
        let (bg, line, dim) = (col(0x0a0a0c, 1.), Color::new(1., 1., 1., 0.07), Color::new(1., 1., 1., 0.25));
        draw_rectangle(0., 0., w, h, bg);
        let (ncol, pad) = if w >= 1100. { (4, 34.) } else { (2, 20.) };
        let cw = (w - 2. * pad) / ncol as f32;
        let tw = cw - 28. - 30.; // description width
        let cell_h = |ci: usize| 62. + ROSTER[ci].abilities.iter().map(|a| ability_h(a.desc, tw)).sum::<f32>();
        let nrows = 8 / ncol;
        let row_h: Vec<f32> = (0..nrows).map(|r| (0..ncol).map(|k| cell_h(r * ncol + k)).fold(0., f32::max)).collect();
        let (hero_h, strip_h) = (190., 44.);
        let content_h = hero_h + strip_h + 20. + row_h.iter().sum::<f32>() + 28.;
        let view_h = h - HEAD - FOOT;
        let wheel = mouse_wheel().1;
        if free && wheel != 0. { self.scroll -= wheel.signum() * 48.; }
        self.scroll = self.scroll.clamp(0., (content_h - view_h).max(0.));
        let top = HEAD - self.scroll;

        // hero
        draw_spaced(Face::Mono, "CHAIN REACTION - GAME MODE", pad, top + 44., 10., 0.2, dim);
        draw_face(Face::Bold, "Nuclear Reaction", pad, top + 96., 44., col(0xe8e6f0, 1.));
        draw_text("Character Roster", pad, top + 134., 28., Color::new(1., 1., 1., 0.5));
        draw_spaced(Face::Mono, "- 8 CHARACTERS     - 24 ABILITIES     - CLICK ANY ABILITY TO SEE IT ON A GRID", pad, top + 168., 10., 0.12, dim);
        // how-it-works strip
        let sy = top + hero_h;
        draw_rectangle(0., sy, w, strip_h, col(0x0d0d10, 1.));
        draw_line(0., sy, w, sy, 1., line); draw_line(0., sy + strip_h, w, sy + strip_h, 1., line);
        let mut sx = pad;
        for t in ["Fill your meter by chaining explosions", "Click your player card at 100% to activate", "Each use advances to the next ability"] {
            draw_circle(sx + 3., sy + strip_h / 2., 3., Color::new(1., 1., 1., 0.3));
            draw_text(t, sx + 14., sy + strip_h / 2. + 4., 12., col(0x8a8a96, 1.));
            sx += 14. + measure_text(t, None, 12, 1.).width + 28.;
        }

        // character grid
        let gy = sy + strip_h + 20.;
        draw_rectangle(0., gy - 20., w, content_h, col(0x121214, 1.));
        let mut opened = None;
        let up = crate::ui::bezier(crate::ui::EASE, ((now - self.t0) / 0.4).clamp(0., 1.) as f32); // .char-card: fadeUp 400ms
        let mut ry = gy + 16. * (1. - up);
        for r in 0..nrows {
            for k in 0..ncol {
                let ci = r * ncol + k;
                let (c, x, y) = (&ROSTER[ci], pad + k as f32 * cw, ry);
                draw_rectangle(x + 0.5, y, cw - 1., row_h[r] - 1., col(0x0a0a0d, 1.));
                draw_circle(x + 20., y + 30., 4., col(c.color, 1.));
                draw_face(Face::Bold, c.name, x + 34., y + 36., 18., col(c.color, 1.));
                draw_spaced(Face::Mono, &c.label.to_uppercase(), x + 34., y + 52., 8., 0.2, dim);
                let idx = format!("0{}", ci + 1);
                draw_face(Face::Bold, &idx, x + cw - 16. - spaced_width(Face::Bold, &idx, 28., 0.), y + 42., 28., Color::new(1., 1., 1., 0.1));
                draw_line(x, y + 62., x + cw, y + 62., 1., line);
                let mut ay = y + 62.;
                for (ai, a) in c.abilities.iter().enumerate() {
                    let ah = ability_h(a.desc, tw);
                    let (_, my) = mouse_position();
                    let over = free && hit(x, ay, cw, ah) && my > HEAD && my < h - FOOT;
                    if over { draw_rectangle(x, ay, cw, ah, col(c.color, 0.06)); if press() { opened = DEMOS.iter().position(|d| d.id == a.id).map(|di| (ci, di)); } }
                    if ai > 0 { draw_line(x, ay, x + cw, ay, 1., line); }
                    draw_text(&format!("0{}", ai + 1), x + 16., ay + 22., 10., col(c.color, 0.6));
                    draw_spaced(Face::Bold, &a.name.to_uppercase(), x + 38., ay + 22., 11., 0.06, WHITE);
                    for (li, l) in wrap(a.desc, 12, tw).iter().enumerate() { draw_text(l, x + 38., ay + 38. + li as f32 * 14., 12., col(0x7a7a86, 1.)); }
                    let (cx, cy) = (x + cw - 16., ay + ah / 2.);
                    let cc = if over { col(c.color, 1.) } else { Color::new(1., 1., 1., 0.25) };
                    draw_line(cx - 2., cy - 4., cx + 2., cy, 1.5, cc); draw_line(cx + 2., cy, cx - 2., cy + 4., 1.5, cc);
                    ay += ah;
                }
            }
            ry += row_h[r];
        }
        if up < 1. { draw_rectangle(0., gy - 20., w, content_h + 16., col(0x121214, 1. - up)); } // the cards fade in with their slide
        if let Some((ci, di)) = opened { self.demo = Some(Open { ci, di, t_act: None }); self.snap = None; }

        // fixed top bar and footer
        draw_rectangle(0., 0., w, HEAD, col(0x0c0c10, 1.));
        draw_line(0., HEAD, w, HEAD, 1., line);
        draw_spaced(Face::Bold, "NUCLEAR REACTION - ROSTER", pad, HEAD / 2. + 4., 11., 0.2, col(0xcc44ff, 1.));
        let (bx, by) = (w - pad - 32., 8.);
        let hv = hit(bx, by, 32., 32.);
        rrect_lines(bx, by, 32., 32., 6., 1., if hv { Color::new(1., 1., 1., 0.3) } else { line });
        for s in [-1., 1.] { draw_line(bx + 11., by + 16. - 5. * s, bx + 21., by + 16. + 5. * s, 1.5, if hv { WHITE } else { dim }); }
        if free && hv && press() { self.open = false; }
        draw_rectangle(0., h - FOOT, w, FOOT, col(0x0c0c10, 1.));
        draw_line(0., h - FOOT, w, h - FOOT, 1., line);
        let fy = h - FOOT / 2. + 4.;
        if w >= 900. { draw_spaced(Face::Mono, "NUCLEAR REACTION MODE - ABILITIES CYCLE 1 > 2 > 3 > 1", pad, fy, 9., 0.1, dim); }
        let mut lx = w - pad;
        for c in ROSTER.iter().rev() {
            lx -= spaced_width(Face::Mono, &c.name.to_uppercase(), 9., 0.08);
            draw_spaced(Face::Mono, &c.name.to_uppercase(), lx, fy, 9., 0.08, dim);
            lx -= 10.; draw_circle(lx, fy - 3., 3., col(c.color, 1.)); lx -= 14.;
        }

        if self.demo.is_some() { let just_opened = fresh(self); self.draw_demo(now, w, h, just_opened); }
    }

    fn draw_demo(&mut self, now: f64, w: f32, h: f32, just_opened: bool) {
        let o = self.demo.as_ref().unwrap();
        let (c, d): (_, &Demo) = (&ROSTER[o.ci], &DEMOS[o.di]);
        let ability = c.abilities.iter().find(|a| a.id == d.id).unwrap();
        if self.snap.is_none() { self.snap = Some(crate::ui::capture_blur(10.)); self.snap_t = now; } // web: backdrop-filter blur(10px)
        let fade = ((now - self.snap_t) / 0.2).clamp(0., 1.) as f32; // .demo-overlay: opacity 200ms
        if let Some(t) = &self.snap { draw_texture_ex(t, 0., 0., Color::new(1., 1., 1., fade), DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() }); }
        draw_rectangle(0., 0., w, h, Color::new(0., 0., 0., 0.7 * fade));
        let (bw, bh) = (460f32.min(w - 20.), 640f32.min(h - 20.));
        let (bx, by) = (w / 2. - bw / 2., h / 2. - bh / 2.);
        card(bx, by, bw, bh);
        let accent = c.color;
        draw_spaced(Face::Bold, &ability.name.to_uppercase(), bx + 22., by + 38., 20., 0.1, col(accent, 1.));
        draw_spaced(Face::Mono, &format!("{}  -  {}", c.name, c.label).to_uppercase(), bx + 22., by + 58., 11., 0.16, col(DIM, 1.));
        let close = button("X", bx + bw - 54., by + 16., 36., 36., GRAY);

        let active = o.t_act.is_some();
        let (badge, bcol) = if active { ("AFTER", accent) } else { ("BEFORE", DIM) };
        draw_spaced(Face::Mono, "BOARD STATE", bx + 22., by + 94., 11., 0.2, col(DIM, 1.));
        rrect(bx + bw - 22. - 70., by + 80., 70., 22., 6., col(bcol, if active { 0.18 } else { 0.12 }));
        spaced_c(Face::Mono, badge, bx + bw - 22. - 35., by + 95., 11., 0.12, col(bcol, 1.));

        // 5x5 grid
        let (gap, cs) = (3., ((bw - 44. - 12.) / 5.).min(66.));
        let gw = cs * 5. + gap * 4.;
        let (gx, gy) = (bx + bw / 2. - gw / 2., by + 112.);
        let shown = match (&o.t_act, d.banner, &d.after) { (Some(_), None, Some(a)) => a, _ => &d.before };
        let age = o.t_act.map_or(9., |t| (now - t) as f32);
        for r in 0..5 {
            for k in 0..5 {
                let (x, y) = (gx + k as f32 * (cs + gap), gy + r as f32 * (cs + gap));
                let (owner, n, flag) = shown[r][k];
                let hl = match d.target { T::None => false, T::Row(t) => r == t, T::Col(t) => k == t, T::Cell(a, b) => r == a && k == b, T::Area2(a, b) => (r == a || r == a + 1) && (k == b || k == b + 1), T::Area3(a, b) => r.abs_diff(a) <= 1 && k.abs_diff(b) <= 1, T::Two(a, b, e, f) => (r == a && k == b) || (r == e && k == f) };
                let mut bg = match owner { 0 => mix(0x0d0d14, accent, 0.14), 1 => mix(0x0d0d14, 0xc84646, if hl { 0.24 } else { 0.13 }), _ => col(0x0d0d14, 1.) };
                let mut ring = if hl { Some(col(accent, 1.)) } else { None };
                match flag {
                    'f' | 'w' => { bg = mix(0x0d0d14, 0x00afd7, 0.15); ring = Some(col(if flag == 'f' { 0x00ccff } else { 0x00ddff }, 0.9)); }
                    'i' => { bg = mix(0x0d0d14, 0xff6432, 0.17); ring = Some(col(0xff6633, 1.)); }
                    's' => { bg = mix(0x0d0d14, 0xffcc00, 0.11); ring = Some(col(0xffcc00, 0.85)); }
                    _ => {}
                }
                let bg = crate::ui::anim_color(0xC000 + (r * 5 + k) as u64 * 4, bg, 0.3, crate::ui::EASE); // .demo-cell: background 300ms
                rrect(x, y, cs, cs, 5., bg);
                rrect_lines(x, y, cs, cs, 5., 1.5, ring.unwrap_or(col(0x1e1e3a, 1.)));
                if flag == 'n' || flag == 'e' { draw_circle(x + cs - 9., y + 9., 3.5, col(if flag == 'n' { 0x1fd97a } else { 0xff8844 }, 1.)); }
                if owner >= 0 && n > 0 {
                    let oc = if owner == 0 { accent } else { 0xe05555 };
                    // cells that differ from "before" pop when the ability fires (web cellPop)
                    let pop = if active && d.before[r][k] != shown[r][k] && age < 0.36 { 1. + 0.3 * (PI * age / 0.36).sin() } else { 1. };
                    for &(dx, dy) in ORBS[n.min(3) as usize] {
                        let (ox, oy, rad) = (x + cs / 2. + dx / 100. * cs, y + cs / 2. + dy / 100. * cs, cs * 0.13 * pop);
                        draw_circle(ox, oy, rad + 3., col(oc, 0.2));
                        draw_circle(ox, oy, rad, col(oc, 1.));
                    }
                }
            }
        }
        if let (Some(_), Some(b)) = (o.t_act, d.banner) {
            draw_rectangle(gx, gy, gw, gw, Color::new(0.03, 0.03, 0.06, 0.78));
            let lines: Vec<&str> = b.split('\n').collect();
            for (i, l) in lines.iter().enumerate() {
                spaced_c(if i == 0 { Face::Bold } else { Face::Mono }, &l.to_uppercase(), gx + gw / 2., gy + gw / 2. - 8. + i as f32 * 26., if i == 0 { 15. } else { 12. }, 0.1, col(if i == 0 { accent } else { TEXT }, 1.));
            }
        }

        // legend + note
        let ly = gy + gw + 22.;
        draw_circle(bx + 30., ly - 4., 6., col(accent, 0.85));
        draw_text("You", bx + 44., ly, 14., col(DIM, 1.));
        draw_circle(bx + 100., ly - 4., 6., col(0xdc4646, 0.7));
        draw_text("Enemy", bx + 114., ly, 14., col(DIM, 1.));
        let lines = wrap(d.note, 14, bw - 64.);
        let ny = ly + 16.;
        draw_rectangle(bx + 22., ny, 2., lines.len() as f32 * 17. + 6., col(accent, 1.));
        for (i, l) in lines.iter().enumerate() { draw_text(l, bx + 34., ny + 15. + i as f32 * 17., 14., col(TEXT, 1.)); }

        // controls
        let cy = by + bh - 64.;
        let can = !active && (d.after.is_some() || d.banner.is_some());
        let (act, reset) = (button("Activate", bx + 22., cy, (bw - 56.) * 0.6, 44., if can { col(accent, 1.) } else { GRAY }), button("Reset", bx + 22. + (bw - 56.) * 0.6 + 12., cy, (bw - 56.) * 0.4, 44., GRAY));
        // the click that opened the modal must not also hit its backdrop, X, Activate or Reset
        let (outside, close, act, reset) = (!just_opened && press() && !hit(bx, by, bw, bh), close && !just_opened, act && !just_opened, reset && !just_opened);
        let o = self.demo.as_mut().unwrap();
        if act && can { o.t_act = Some(now); }
        if reset { o.t_act = None; }
        if close || outside { self.demo = None; self.snap = None; }
    }
}
