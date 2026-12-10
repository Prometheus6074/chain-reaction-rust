//! The web's colourblind icons (Lucide, 24x24, stroke only), parsed from their SVG path data at
//! start-up and drawn as vector lines. Supports the SVG subset those icons use.
use macroquad::prelude::*;
use std::sync::OnceLock;

type Poly = Vec<(f32, f32)>;

/// Same strings as CB_ICONS in chain-reaction.js (slot 0..7: rocket, droplet, leaf, zap, ghost, snowflake, flame, biohazard).
const SVG: [&str; 8] = [
    r#"<path d="M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z"/><path d="m12 15-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z"/><path d="M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0"/><path d="M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5"/>"#,
    r#"<path d="M12 22a7 7 0 0 0 7-7c0-2-1-3.9-3-5.5s-3.5-4-4-6.5c-.5 2.5-2 4.9-4 6.5C6 11.1 5 13 5 15a7 7 0 0 0 7 7z"/>"#,
    r#"<path d="M11 20A7 7 0 0 1 9.8 6.1C15.5 5 17 4.48 19 2c1 2 2 4.18 2 8 0 5.5-4.78 10-10 10z"/><path d="M2 21c0-3 1.85-5.36 5.08-6C9.5 14.52 12 13 13 12"/>"#,
    r#"<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>"#,
    r#"<path d="M9 10h.01"/><path d="M15 10h.01"/><path d="M12 2a8 8 0 0 0-8 8v12l3-3 2.5 2.5L12 19l2.5 2.5L17 19l3 3V10a8 8 0 0 0-8-8z"/>"#,
    r#"<line x1="2" x2="22" y1="12" y2="12"/><line x1="12" x2="12" y1="2" y2="22"/><path d="m20 16-4-4 4-4"/><path d="m4 8 4 4-4 4"/><path d="m16 4-4 4-4-4"/><path d="m8 20 4-4 4 4"/>"#,
    r#"<path d="M8.5 14.5A2.5 2.5 0 0 0 11 12c0-1.38-.5-2-1-3-1.072-2.143-.224-4.054 2-6 .5 2.5 2 4.9 4 6.5 2 1.6 3 3.5 3 5.5a7 7 0 1 1-14 0c0-1.153.433-2.294 1-3a2.5 2.5 0 0 0 2.5 2.5z"/>"#,
    r#"<circle cx="12" cy="11.9" r="2"/><path d="M6.7 3.4c-.9 2.5 0 5.2 2.2 6.7C6.5 9 3.7 9.6 2 11.6"/><path d="m8.9 10.1 1.4.8"/><path d="M17.3 3.4c.9 2.5 0 5.2-2.2 6.7 2.4-1.2 5.2-.6 6.9 1.5"/><path d="m15.1 10.1-1.4.8"/><path d="M16.7 20.8c-2.6-.4-4.6-2.6-4.7-5.3-.2 2.6-2.1 4.8-4.7 5.2"/><path d="M12 13.9v1.6"/><path d="M13.5 5.4c-1-.2-2-.2-3 0"/><path d="M17 16.4c.7-.7 1.2-1.6 1.5-2.5"/><path d="M5.5 13.9c.3.9.8 1.8 1.5 2.5"/>"#,
];

/// The web's .pc-crown (Lucide "crown", stroke 2): leader marker on the player card.
const CROWN: &str = r#"<path d="M11.562 3.266a.5.5 0 0 1 .876 0L15.39 8.87a1 1 0 0 0 1.516.294L21.183 5.5a.5.5 0 0 1 .798.519l-2.834 10.246a1 1 0 0 1-.956.734H5.81a1 1 0 0 1-.957-.734L2.02 6.02a.5.5 0 0 1 .798-.519l4.276 3.664a1 1 0 0 0 1.516-.294z"/><path d="M5 21h14"/>"#;

/// Value of an attribute like  name="..."  inside one tag.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let s = tag.find(&key)? + key.len();
    let e = tag[s..].find('"')?;
    Some(&tag[s..s + e])
}
fn num(tag: &str, name: &str) -> f32 { attr(tag, name).and_then(|v| v.parse().ok()).unwrap_or(0.) }

struct Scan<'a> { b: &'a [u8], i: usize }
impl<'a> Scan<'a> {
    fn skip(&mut self) { while self.i < self.b.len() && (self.b[self.i] == b' ' || self.b[self.i] == b',' || self.b[self.i] == b'\n') { self.i += 1; } }
    fn peek_is_num(&mut self) -> bool { self.skip(); self.i < self.b.len() && (self.b[self.i].is_ascii_digit() || matches!(self.b[self.i], b'-' | b'+' | b'.')) }
    fn number(&mut self) -> f32 {
        self.skip();
        let s = self.i;
        if self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+') { self.i += 1; }
        let mut dot = false;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c.is_ascii_digit() { self.i += 1; }
            else if c == b'.' && !dot { dot = true; self.i += 1; }
            else { break; }
        }
        std::str::from_utf8(&self.b[s..self.i]).unwrap().parse().unwrap_or(0.)
    }
    fn flag(&mut self) -> bool { self.skip(); let f = self.b[self.i] == b'1'; self.i += 1; f }
}

fn cubic(p: &mut Poly, a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) {
    for k in 1..=14 {
        let t = k as f32 / 14.; let u = 1. - t;
        p.push((u * u * u * a.0 + 3. * u * u * t * b.0 + 3. * u * t * t * c.0 + t * t * t * d.0,
                u * u * u * a.1 + 3. * u * u * t * b.1 + 3. * u * t * t * c.1 + t * t * t * d.1));
    }
}
fn quad(p: &mut Poly, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
    for k in 1..=10 { let t = k as f32 / 10.; let u = 1. - t; p.push((u * u * a.0 + 2. * u * t * b.0 + t * t * c.0, u * u * a.1 + 2. * u * t * b.1 + t * t * c.1)); }
}
/// SVG elliptical arc (endpoint form) flattened into points.
fn arc(p: &mut Poly, from: (f32, f32), mut rx: f32, mut ry: f32, rot_deg: f32, large: bool, sweep: bool, to: (f32, f32)) {
    if rx == 0. || ry == 0. || from == to { p.push(to); return; }
    rx = rx.abs(); ry = ry.abs();
    let phi = rot_deg.to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let (dx, dy) = ((from.0 - to.0) / 2., (from.1 - to.1) / 2.);
    let (x1, y1) = (cp * dx + sp * dy, -sp * dx + cp * dy);
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1. { let s = lam.sqrt(); rx *= s; ry *= s; }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = (num / den).max(0.).sqrt();
    if large == sweep { co = -co; }
    let (cxp, cyp) = (co * rx * y1 / ry, -co * ry * x1 / rx);
    let (cx, cy) = (cp * cxp - sp * cyp + (from.0 + to.0) / 2., sp * cxp + cp * cyp + (from.1 + to.1) / 2.);
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| { let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy); a };
    let th1 = ang(1., 0., (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dth = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dth > 0. { dth -= std::f32::consts::TAU; }
    if sweep && dth < 0. { dth += std::f32::consts::TAU; }
    let n = ((dth.abs() / 0.15).ceil() as usize).max(2);
    for k in 1..=n {
        let t = th1 + dth * k as f32 / n as f32;
        let (ex, ey) = (rx * t.cos(), ry * t.sin());
        p.push((cp * ex - sp * ey + cx, sp * ex + cp * ey + cy));
    }
    *p.last_mut().unwrap() = to; // land exactly on the endpoint
}

fn parse_path(d: &str) -> Vec<Poly> {
    let mut out: Vec<Poly> = vec![];
    let mut s = Scan { b: d.as_bytes(), i: 0 };
    let (mut cur, mut start) = ((0f32, 0f32), (0f32, 0f32));
    let mut last_ctl: Option<(f32, f32)> = None; // for S / T reflection
    let mut cmd = b'M';
    let mut poly: Poly = vec![];
    loop {
        s.skip();
        if s.i >= s.b.len() { break; }
        if s.b[s.i].is_ascii_alphabetic() { cmd = s.b[s.i]; s.i += 1; }
        else if !s.peek_is_num() { break; }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { cur } else { (0., 0.) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                if poly.len() > 1 { out.push(std::mem::take(&mut poly)); } else { poly.clear(); }
                let p = (s.number() + ox, s.number() + oy);
                cur = p; start = p; poly.push(p); last_ctl = None;
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => { let p = (s.number() + ox, s.number() + oy); poly.push(p); cur = p; last_ctl = None; }
            b'H' => { let p = (s.number() + ox, cur.1); poly.push(p); cur = p; last_ctl = None; }
            b'V' => { let p = (cur.0, s.number() + oy); poly.push(p); cur = p; last_ctl = None; }
            b'C' => {
                let (a, b, e) = ((s.number() + ox, s.number() + oy), (s.number() + ox, s.number() + oy), (s.number() + ox, s.number() + oy));
                cubic(&mut poly, cur, a, b, e); cur = e; last_ctl = Some(b);
            }
            b'S' => {
                let a = last_ctl.map_or(cur, |c| (2. * cur.0 - c.0, 2. * cur.1 - c.1));
                let (b, e) = ((s.number() + ox, s.number() + oy), (s.number() + ox, s.number() + oy));
                cubic(&mut poly, cur, a, b, e); cur = e; last_ctl = Some(b);
            }
            b'Q' => { let (b, e) = ((s.number() + ox, s.number() + oy), (s.number() + ox, s.number() + oy)); quad(&mut poly, cur, b, e); cur = e; last_ctl = Some(b); }
            b'T' => {
                let b = last_ctl.map_or(cur, |c| (2. * cur.0 - c.0, 2. * cur.1 - c.1));
                let e = (s.number() + ox, s.number() + oy); quad(&mut poly, cur, b, e); cur = e; last_ctl = Some(b);
            }
            b'A' => {
                let (rx, ry, rot) = (s.number(), s.number(), s.number());
                let (large, sweep) = (s.flag(), s.flag());
                let e = (s.number() + ox, s.number() + oy);
                arc(&mut poly, cur, rx, ry, rot, large, sweep, e); cur = e; last_ctl = None;
            }
            b'Z' => { poly.push(start); cur = start; last_ctl = None; out.push(std::mem::take(&mut poly)); poly.push(cur); }
            _ => break,
        }
    }
    if poly.len() > 1 { out.push(poly); }
    out
}

fn parse_svg(svg: &str) -> Vec<Poly> {
    let mut out = vec![];
    for tag in svg.split('<').filter(|t| !t.is_empty()) {
        let tag = format!(" {tag}");
        let name = tag.trim_start().split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        match name {
            "path" => if let Some(d) = attr(&tag, "d") { out.extend(parse_path(d)); },
            "line" => out.push(vec![(num(&tag, "x1"), num(&tag, "y1")), (num(&tag, "x2"), num(&tag, "y2"))]),
            "circle" => {
                let (cx, cy, r) = (num(&tag, "cx"), num(&tag, "cy"), num(&tag, "r"));
                out.push((0..=32).map(|k| { let a = k as f32 / 32. * std::f32::consts::TAU; (cx + r * a.cos(), cy + r * a.sin()) }).collect());
            }
            _ => {}
        }
    }
    out
}

fn icons() -> &'static Vec<Vec<Poly>> {
    static I: OnceLock<Vec<Vec<Poly>>> = OnceLock::new();
    I.get_or_init(|| SVG.iter().map(|s| parse_svg(s)).collect())
}

/// Parses the icon table now instead of on the first draw.
pub fn warm() { icons(); }

/// Draw slot's icon centred at (cx, cy), `size` px square (the 24-unit viewBox), stroke 1.5 units, round caps.
pub fn draw(slot: usize, cx: f32, cy: f32, size: f32, color: Color) { stroke(&icons()[slot % 8], cx, cy, size, color, 1.5); }

/// The leader's crown, same vector as the web (stroke 2 units).
pub fn draw_crown(cx: f32, cy: f32, size: f32, color: Color) {
    static C: OnceLock<Vec<Poly>> = OnceLock::new();
    stroke(C.get_or_init(|| parse_svg(CROWN)), cx, cy, size, color, 2.);
}

fn stroke(polys: &[Poly], cx: f32, cy: f32, size: f32, color: Color, units: f32) {
    let k = size / 24.;
    let (ox, oy) = (cx - size / 2., cy - size / 2.);
    let thick = (units * k).max(1.2);
    let glow = Color::new(color.r, color.g, color.b, color.a * 0.18);
    for pass in 0..2 {
        let (c, t) = if pass == 0 { (glow, thick * 2.6) } else { (color, thick) };
        for poly in polys {
            for w in poly.windows(2) {
                draw_line(ox + w[0].0 * k, oy + w[0].1 * k, ox + w[1].0 * k, oy + w[1].1 * k, t, c);
            }
            if pass == 0 { continue; } // glow: plain thick lines are enough
            // round caps at the ends and round joins only where the stroke turns sharply (cheap)
            let n = poly.len();
            for (i, p) in poly.iter().enumerate() {
                let sharp = if i == 0 || i == n - 1 { true } else {
                    let (a, b) = ((p.0 - poly[i - 1].0, p.1 - poly[i - 1].1), (poly[i + 1].0 - p.0, poly[i + 1].1 - p.1));
                    let (la, lb) = ((a.0 * a.0 + a.1 * a.1).sqrt(), (b.0 * b.0 + b.1 * b.1).sqrt());
                    la > 1e-4 && lb > 1e-4 && (a.0 * b.0 + a.1 * b.1) / (la * lb) < 0.95
                };
                if sharp { draw_circle(ox + p.0 * k, oy + p.1 * k, t / 2., c); }
            }
        }
    }
}

/// 3 px dashes (6 on / 6 off) running around a cell's border, like the web's cbMarch animation.
pub fn marching_border(x: f32, y: f32, w: f32, h: f32, color: Color, phase: f32) {
    let (period, dash, th) = (12., 6., 3.);
    let seg = |from: f32, len: f32, off: f32, along_x: bool, at: f32| {
        let mut s = -period + off.rem_euclid(period);
        while s < len {
            let (a, b) = (s.max(0.), (s + dash).min(len));
            if b > a { if along_x { draw_rectangle(from + a, at, b - a, th, color) } else { draw_rectangle(at, from + a, th, b - a, color) } }
            s += period;
        }
    };
    seg(x, w, phase, true, y);                // top: moves right
    seg(x, w, -phase, true, y + h - th);      // bottom: moves left
    seg(y, h, phase, false, x);               // left: moves down
    seg(y, h, -phase, false, x + w - th);     // right: moves up
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eight_icons_parse_inside_the_viewbox() {
        for (i, polys) in icons().iter().enumerate() {
            assert!(!polys.is_empty(), "icon {i} has no strokes");
            for p in polys {
                for &(x, y) in p {
                    assert!(x.is_finite() && y.is_finite());
                    assert!((-0.5..=24.5).contains(&x) && (-0.5..=24.5).contains(&y), "icon {i} point ({x},{y}) outside the 24x24 box");
                }
            }
        }
        assert_eq!(icons()[3].len(), 1, "zap is one closed outline");
        assert_eq!(icons()[5].len(), 6, "snowflake: 2 lines + 4 chevrons");
        assert!(icons()[7].len() >= 10, "biohazard has a circle and many strokes");
    }

    #[test]
    fn arcs_land_on_their_endpoints_and_stay_on_the_circle() {
        let mut p = vec![(0., 0.)];
        arc(&mut p, (0., 0.), 5., 5., 0., false, true, (10., 0.)); // half circle, radius 5, centre (5,0)
        assert_eq!(*p.last().unwrap(), (10., 0.));
        for &(x, y) in &p { assert!((((x - 5.).powi(2) + y * y).sqrt() - 5.).abs() < 0.05, "({x},{y})"); }
        // sweep flag flips the side
        let mut q = vec![(0., 0.)];
        arc(&mut q, (0., 0.), 5., 5., 0., false, false, (10., 0.));
        assert!(p.iter().map(|a| a.1).sum::<f32>() * q.iter().map(|a| a.1).sum::<f32>() < 0., "opposite sides");
    }

    #[test]
    fn path_parser_handles_relative_and_compact_numbers() {
        let p = parse_path("M1 1h4v4H1z");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0], vec![(1., 1.), (5., 1.), (5., 5.), (1., 5.), (1., 1.)]);
        let q = parse_path("m2-1 .5.5");
        assert_eq!(q[0], vec![(2., -1.), (2.5, -0.5)]);
    }
}

#[cfg(test)]
mod ascii {
    use super::*;
    #[test]
    #[ignore]
    fn show_icons() {
        for slot in [0usize, 2, 3, 4, 7] {
            let n = 36usize; let mut g = vec![vec![' '; n * 2]; n];
            for poly in &icons()[slot] {
                for w in poly.windows(2) {
                    for k in 0..=40 { let t = k as f32 / 40.; let x = w[0].0 + (w[1].0 - w[0].0) * t; let y = w[0].1 + (w[1].1 - w[0].1) * t;
                        let (cx, cy) = ((x / 24. * (n * 2 - 1) as f32) as usize, (y / 24. * (n - 1) as f32) as usize);
                        if cy < n && cx < n * 2 { g[cy][cx] = '#'; } }
                }
            }
            println!("slot {slot}"); for r in g { println!("{}", r.iter().collect::<String>()); }
        }
    }
}

#[cfg(test)]
mod crown_tests {
    use super::*;
    #[test]
    fn crown_svg_parses_into_an_outline_and_a_base_line() {
        let polys = parse_svg(CROWN);
        assert!(polys.len() >= 2 && polys[0].len() > 10, "outline has curve points");
        assert_eq!(polys.last().unwrap().len(), 2, "the base is a plain line");
        let (minx, maxx) = polys.iter().flatten().fold((99f32, -99f32), |a, p| (a.0.min(p.0), a.1.max(p.0)));
        assert!(minx >= 1.5 && maxx <= 22.5, "stays inside the 24-unit viewBox: {minx}..{maxx}");
    }
}
