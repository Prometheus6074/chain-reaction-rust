//! Fonts and the shared widgets (card, buttons, pill, toggle, slider, gradient logo, background blobs)
//! in the web version's look. Colours are the web's CSS variables.
use macroquad::prelude::*;
use std::cell::OnceCell;
use std::f32::consts::{PI, SQRT_2, TAU};

pub fn col(hex: u32, a: f32) -> Color {
    Color::new(((hex >> 16) & 255) as f32 / 255., ((hex >> 8) & 255) as f32 / 255., (hex & 255) as f32 / 255., a)
}
pub const PURPLE: u32 = 0xcc44ff;
pub const CARD: u32 = 0x13132a;
pub const BORDER: u32 = 0x1e1e3a;
pub const DIM: u32 = 0x44446a;
pub const TEXT: u32 = 0xd0d0f0;

// ---- fonts: Share Tech Mono for body text, Orbitron for titles and buttons ----
struct Fonts { mono: Font, bold: Font, black: Font }
thread_local! { static FONTS: OnceCell<Fonts> = const { OnceCell::new() }; }

#[derive(Clone, Copy)]
pub enum Face { Mono, Bold, Black }

/// Call once after the window exists.
pub fn init() {
    let load = |b: &[u8]| load_ttf_font_from_bytes(b).expect("embedded font");
    FONTS.with(|f| { let _ = f.set(Fonts {
        mono: load(include_bytes!("../assets/fonts/ShareTechMono-Regular.ttf")),
        bold: load(include_bytes!("../assets/fonts/Orbitron-Bold.ttf")),
        black: load(include_bytes!("../assets/fonts/Orbitron-Black.ttf")),
    }); });
}
fn with_font<R>(face: Face, f: impl FnOnce(Option<&Font>) -> R) -> R {
    FONTS.with(|c| f(c.get().map(|x| match face { Face::Mono => &x.mono, Face::Bold => &x.bold, Face::Black => &x.black })))
}
pub fn draw_face(face: Face, text: &str, x: f32, y: f32, size: f32, color: Color) {
    with_font(face, |font| { macroquad::text::draw_text_ex(text, x, y, TextParams { font, font_size: size as u16, color, ..Default::default() }); });
}
pub fn measure_face(face: Face, text: &str, size: f32) -> TextDimensions {
    with_font(face, |font| macroquad::text::measure_text(text, font, size as u16, 1.0))
}
// Same signatures as macroquad's, so existing call sites pick up the mono font by importing these instead.
pub fn draw_text(text: &str, x: f32, y: f32, size: f32, color: Color) { draw_face(Face::Mono, text, x, y, size, color) }
pub fn measure_text(text: &str, _font: Option<&Font>, size: u16, _scale: f32) -> TextDimensions { measure_face(Face::Mono, text, size as f32) }
pub fn text_c(s: &str, x: f32, y: f32, size: f32, c: Color) { draw_text(s, x - measure_text(s, None, size as u16, 1.).width / 2., y, size, c) }

fn advance(face: Face, c: char, size: f32, em: f32) -> f32 { measure_face(face, &c.to_string(), size).width.max(size * 0.3) + size * em }
/// Width of letter-spaced text (no trailing gap).
pub fn spaced_width(face: Face, s: &str, size: f32, em: f32) -> f32 { s.chars().map(|c| advance(face, c, size, em)).sum::<f32>() - size * em }
pub fn draw_spaced(face: Face, s: &str, x: f32, y: f32, size: f32, em: f32, color: Color) {
    let mut x = x;
    for c in s.chars() { draw_face(face, &c.to_string(), x, y, size, color); x += advance(face, c, size, em); }
}
pub fn spaced_c(face: Face, s: &str, cx: f32, y: f32, size: f32, em: f32, color: Color) {
    draw_spaced(face, s, cx - spaced_width(face, s, size, em) / 2., y, size, em, color)
}
/// Largest size <= `size` whose spaced text fits `maxw`.
fn fit(face: Face, s: &str, mut size: f32, em: f32, maxw: f32) -> f32 {
    while size > 8. && spaced_width(face, s, size, em) > maxw { size -= 1.; }
    size
}
/// Screen title in Orbitron.
pub fn title(s: &str, cx: f32, y: f32, size: f32) { spaced_c(Face::Bold, &s.to_uppercase(), cx, y, size, 0.12, col(TEXT, 1.)) }

/// The web's logo: Orbitron Black, red -> purple -> blue across the letters, soft purple glow.
pub fn logo(text: &str, cx: f32, baseline: f32, size: f32, alpha: f32, glow: bool) {
    let ws: Vec<f32> = text.chars().map(|c| advance(Face::Black, c, size, 0.12)).collect();
    let x0 = cx - (ws.iter().sum::<f32>() - size * 0.12) / 2.;
    if glow { text_halo(x0, baseline - size * 0.72, ws.iter().sum::<f32>() - size * 0.12, size * 0.72, col(0x9933ff, 0x55 as f32 / 255. * alpha), size * 0.54); } // drop-shadow(0 0 28px #9933ff55)
    let n = (text.chars().count() as f32 - 1.).max(1.);
    let mut x = x0;
    for (i, c) in text.chars().enumerate() {
        let k = i as f32 / n;
        let (a, b, t) = if k < 0.5 { ((0xff, 0x33, 0x55), (0xcc, 0x44, 0xff), k * 2.) } else { ((0xcc, 0x44, 0xff), (0x2a, 0x7f, 0xff), (k - 0.5) * 2.) };
        let mix = |p: i32, q: i32| (p as f32 + (q - p) as f32 * t) / 255.;
        draw_face(Face::Black, &c.to_string(), x, baseline, size, Color::new(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2), alpha));
        x += ws[i];
    }
}

// ---- rounded rectangles (convex, so a triangle fan from the centre has no overlap) ----
fn rr_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Vec2> {
    let r = r.min(w / 2.).min(h / 2.);
    let mut p = Vec::with_capacity(28);
    for (cx, cy, a0) in [(x + w - r, y + r, -PI / 2.), (x + w - r, y + h - r, 0.), (x + r, y + h - r, PI / 2.), (x + r, y + r, PI)] {
        for k in 0..=6 { let a = a0 + k as f32 / 6. * PI / 2.; p.push(vec2(cx + r * a.cos(), cy + r * a.sin())); }
    }
    p
}
pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    let (p, m) = (rr_points(x, y, w, h, r), vec2(x + w / 2., y + h / 2.));
    for i in 0..p.len() { draw_triangle(m, p[i], p[(i + 1) % p.len()], c); }
}
pub fn rrect_lines(x: f32, y: f32, w: f32, h: f32, r: f32, th: f32, c: Color) {
    let p = rr_points(x, y, w, h, r);
    for i in 0..p.len() { let q = p[(i + 1) % p.len()]; draw_line(p[i].x, p[i].y, q.x, q.y, th, c); }
}
/// Diagonal (135deg) gradient fill from `c0` to `c1`.
fn rrect_grad(x: f32, y: f32, w: f32, h: f32, r: f32, c0: Color, c1: Color) {
    let at = |p: Vec2| { let t = ((p.x - x) + (p.y - y)) / (w + h); Color::new(c0.r + (c1.r - c0.r) * t, c0.g + (c1.g - c0.g) * t, c0.b + (c1.b - c0.b) * t, c0.a + (c1.a - c0.a) * t) };
    let pts = rr_points(x, y, w, h, r);
    let m = vec2(x + w / 2., y + h / 2.);
    let mut vertices = vec![Vertex::new(m.x, m.y, 0., 0., 0., at(m))];
    vertices.extend(pts.iter().map(|&p| Vertex::new(p.x, p.y, 0., 0., 0., at(p))));
    let n = pts.len() as u16;
    let indices = (0..n).flat_map(|i| [0, 1 + i, 1 + (i + 1) % n]).collect();
    draw_mesh(&Mesh { vertices, indices, texture: None });
}
/// box-shadow: 0 0 Npx colour, as a few fading outlines.
pub fn glow(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color, reach: f32) {
    for k in 1..=5 {
        let g = reach * k as f32 / 5.;
        rrect_lines(x - g, y - g, w + 2. * g, h + 2. * g, r + g, 2., Color::new(c.r, c.g, c.b, c.a * 0.5 * (1. - k as f32 / 6.)));
    }
}
// ---- soft light: CSS box-shadow / drop-shadow / blurred gradients, drawn smooth ----
fn erf(x: f32) -> f32 { // Abramowitz & Stegun 7.1.26
    let t = 1. / (1. + 0.3275911 * x.abs());
    let y = 1. - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * (-x * x).exp();
    y.copysign(x)
}
/// How much of the span [a, b] a gaussian of width `s` centred on p covers: one axis of a blurred rectangle.
fn span(p: f32, a: f32, b: f32, s: f32) -> f32 { (0.5 * (erf((p - a) / (s * SQRT_2)) - erf((p - b) / (s * SQRT_2)))).max(0.) }
/// Sorted grid lines: dense around each shadow edge, plus the box edges (so the box can be cut out).
fn axis(edges: [f32; 2], s: f32, lo: f32, hi: f32) -> Vec<f32> {
    let mut v: Vec<f32> = vec![lo, hi];
    for e in edges { for k in [-3., -2., -1.3, -0.6, 0., 0.6, 1.3, 2., 3.] { v.push(e + k * s); } }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    v
}
/// A grid of vertices coloured by `alpha(i, j)`; the GPU interpolates between them.
fn grid_mesh(xs: &[f32], ys: &[f32], c: Color, alpha: impl Fn(usize, usize) -> f32, skip: impl Fn(f32, f32) -> bool) {
    let nx = xs.len();
    let mut vertices = Vec::with_capacity(nx * ys.len());
    for j in 0..ys.len() { for i in 0..nx { vertices.push(Vertex::new(xs[i], ys[j], 0., 0., 0., Color::new(c.r, c.g, c.b, c.a * alpha(i, j)))); } }
    let mut indices: Vec<u16> = vec![];
    for j in 0..ys.len() - 1 { for i in 0..nx - 1 {
        if skip((xs[i] + xs[i + 1]) / 2., (ys[j] + ys[j + 1]) / 2.) { continue; }
        let a = (j * nx + i) as u16;
        indices.extend_from_slice(&[a, a + 1, a + nx as u16, a + 1, a + 1 + nx as u16, a + nx as u16]);
    } }
    draw_mesh(&Mesh { vertices, indices, texture: None });
}
/// CSS `box-shadow: ox oy blur spread colour`: a gaussian of sigma blur/2 around the box, which itself stays clear.
pub fn shadow_off(x: f32, y: f32, w: f32, h: f32, c: Color, blur: f32, spread: f32, ox: f32, oy: f32) {
    let s = (blur / 2.).max(0.5);
    let (ax, bx, ay, by) = (x - spread + ox, x + w + spread + ox, y - spread + oy, y + h + spread + oy);
    let (xs, ys) = (axis([ax, bx], s, x, x + w), axis([ay, by], s, y, y + h));
    let (gx, gy): (Vec<f32>, Vec<f32>) = (xs.iter().map(|&p| span(p, ax, bx, s)).collect(), ys.iter().map(|&p| span(p, ay, by, s)).collect());
    grid_mesh(&xs, &ys, c, |i, j| gx[i] * gy[j], |cx, cy| cx > x && cx < x + w && cy > y && cy < y + h);
}
pub fn shadow(x: f32, y: f32, w: f32, h: f32, c: Color, blur: f32, spread: f32) { shadow_off(x, y, w, h, c, blur, spread, 0., 0.) }
/// CSS `box-shadow: inset 0 0 blur spread colour`, drawn inside the box only.
pub fn shadow_inset(x: f32, y: f32, w: f32, h: f32, c: Color, blur: f32, spread: f32) {
    let s = (blur / 2.).max(0.5);
    let (ax, bx, ay, by) = (x + spread, x + w - spread, y + spread, y + h - spread);
    let keep = |v: Vec<f32>, lo: f32, hi: f32| -> Vec<f32> { v.into_iter().filter(|p| *p >= lo - 0.01 && *p <= hi + 0.01).collect() };
    let (xs, ys) = (keep(axis([ax, bx], s, x, x + w), x, x + w), keep(axis([ay, by], s, y, y + h), y, y + h));
    let (gx, gy): (Vec<f32>, Vec<f32>) = (xs.iter().map(|&p| span(p, ax, bx, s)).collect(), ys.iter().map(|&p| span(p, ay, by, s)).collect());
    grid_mesh(&xs, &ys, c, |i, j| 1. - gx[i] * gy[j], |_, _| false);
}
/// Glow behind a line of text (CSS text-shadow / drop-shadow): the text's box blurred by `sigma`, at about the text's ink density.
pub fn text_halo(x: f32, y: f32, w: f32, h: f32, c: Color, sigma: f32) {
    let (xs, ys) = (axis([x, x + w], sigma, x, x + w), axis([y, y + h], sigma, y, y + h));
    let (gx, gy): (Vec<f32>, Vec<f32>) = (xs.iter().map(|&p| span(p, x, x + w, sigma)).collect(), ys.iter().map(|&p| span(p, y, y + h, sigma)).collect());
    grid_mesh(&xs, &ys, Color::new(c.r, c.g, c.b, c.a * 0.5), |i, j| gx[i] * gy[j], |_, _| false);
}
/// CSS `radial-gradient(ellipse at center, colour 0%, transparent 70%)` over the window (farthest-corner ellipse).
pub fn ambient(c: u32, a: f32, w: f32, h: f32) {
    let (rx, ry) = (0.7 * SQRT_2 * w / 2., 0.7 * SQRT_2 * h / 2.);
    let mut vertices = vec![Vertex::new(w / 2., h / 2., 0., 0., 0., col(c, a))];
    for k in 0..64 { let an = k as f32 / 64. * TAU; vertices.push(Vertex::new(w / 2. + rx * an.cos(), h / 2. + ry * an.sin(), 0., 0., 0., col(c, 0.))); }
    let indices = (0..64u16).flat_map(|i| [0, 1 + i, 1 + (i + 1) % 64]).collect();
    draw_mesh(&Mesh { vertices, indices, texture: None });
}
const BLOB_N: usize = 160;
const BLOB_HALF: f32 = 1.7; // the sprite covers +-1.7 blob radii
thread_local! { static BLOB: std::cell::RefCell<Option<Texture2D>> = const { std::cell::RefCell::new(None) }; }
/// The web's blob: a radial gradient (full at the centre, clear at r) under `blur(70px)`, i.e. a gaussian of about 0.2 r.
fn blob_texture() -> Texture2D {
    let n = BLOB_N;
    let unit = 2. * BLOB_HALF / n as f32; // radii per texel
    let c = (n as f32 - 1.) / 2.;
    let mut a: Vec<f32> = (0..n * n).map(|i| { let (x, y) = ((i % n) as f32 - c, (i / n) as f32 - c); (1. - (x * x + y * y).sqrt() * unit).max(0.) }).collect();
    let sigma = 0.2 / unit;
    let k = (3. * sigma).ceil() as i32;
    let w: Vec<f32> = (-k..=k).map(|t| (-((t * t) as f32) / (2. * sigma * sigma)).exp()).collect();
    let sum: f32 = w.iter().sum();
    for horizontal in [true, false] {
        let mut out = vec![0f32; n * n];
        for y in 0..n { for x in 0..n {
            let mut acc = 0.;
            for (j, wt) in w.iter().enumerate() {
                let o = j as i32 - k;
                let (xx, yy) = if horizontal { (x as i32 + o, y as i32) } else { (x as i32, y as i32 + o) };
                if xx >= 0 && yy >= 0 && (xx as usize) < n && (yy as usize) < n { acc += a[yy as usize * n + xx as usize] * wt; }
            }
            out[y * n + x] = acc / sum;
        } }
        a = out;
    }
    let mut bytes = Vec::with_capacity(n * n * 4);
    for v in a { bytes.extend_from_slice(&[255, 255, 255, (v * 255.).round() as u8]); }
    let t = Texture2D::from_rgba8(n as u16, n as u16, &bytes);
    t.set_filter(FilterMode::Linear);
    t
}
/// A soft-edged disc blurred by a gaussian: `ratio` = sigma / radius. Returns the texture and how many radii it covers each side.
fn disc_texture(ratio: f32) -> (Texture2D, f32) {
    let n = 128usize;
    let half = 1. + 3. * ratio;
    let unit = 2. * half / n as f32; // radii per texel
    let c = (n as f32 - 1.) / 2.;
    let mut a: Vec<f32> = (0..n * n).map(|i| { let (x, y) = ((i % n) as f32 - c, (i / n) as f32 - c); ((1. - (x * x + y * y).sqrt() * unit) / unit + 0.5).clamp(0., 1.) }).collect();
    let sigma = (ratio / unit).max(0.3);
    let k = (3. * sigma).ceil() as i32;
    let w: Vec<f32> = (-k..=k).map(|t| (-((t * t) as f32) / (2. * sigma * sigma)).exp()).collect();
    let sum: f32 = w.iter().sum();
    for horizontal in [true, false] {
        let mut out = vec![0f32; n * n];
        for y in 0..n { for x in 0..n {
            let mut acc = 0.;
            for (j, wt) in w.iter().enumerate() {
                let o = j as i32 - k;
                let (xx, yy) = if horizontal { (x as i32 + o, y as i32) } else { (x as i32, y as i32 + o) };
                if xx >= 0 && yy >= 0 && (xx as usize) < n && (yy as usize) < n { acc += a[yy as usize * n + xx as usize] * wt; }
            }
            out[y * n + x] = acc / sum;
        } }
        a = out;
    }
    let mut bytes = Vec::with_capacity(n * n * 4);
    for v in a { bytes.extend_from_slice(&[255, 255, 255, (v * 255.).round() as u8]); }
    let t = Texture2D::from_rgba8(n as u16, n as u16, &bytes);
    t.set_filter(FilterMode::Linear);
    (t, half)
}
thread_local! { static DISCS: std::cell::RefCell<std::collections::HashMap<i32, (Texture2D, f32)>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
/// CSS `box-shadow: 0 0 blur spread colour` around a circle of radius r (the circle itself is not cleared).
pub fn disc_glow(cx: f32, cy: f32, r: f32, c: Color, blur: f32, spread: f32) {
    let r = r + spread;
    let key = ((blur / 2. / r) * 20.).round().max(1.) as i32; // textures are shared per 0.05 of sigma / radius
    DISCS.with(|d| {
        let mut d = d.borrow_mut();
        let (tex, half) = d.entry(key).or_insert_with(|| disc_texture(key as f32 / 20.));
        let side = r * 2. * *half;
        draw_texture_ex(tex, cx - side / 2., cy - side / 2., c, DrawTextureParams { dest_size: Some(vec2(side, side)), ..Default::default() });
    });
}
/// CSS `backdrop-filter: blur(sigma)` of whatever is on screen right now, as a texture to draw under an overlay.
/// It is a snapshot taken once when the overlay opens, so what is behind it holds still.
pub fn capture_blur(sigma: f32) -> Texture2D {
    let img = get_screen_data();
    let (iw, ih) = (img.width as usize, img.height as usize);
    let f = 4usize; // blur at quarter size
    let (w, h) = ((iw / f).max(1), (ih / f).max(1));
    let mut px = vec![[0f32; 3]; w * h];
    for y in 0..h { for x in 0..w {
        let mut acc = [0f32; 3];
        for dy in 0..f { for dx in 0..f {
            let (sx, sy) = ((x * f + dx).min(iw - 1), ih - 1 - (y * f + dy).min(ih - 1)); // the grab runs bottom-up
            let i = (sy * iw + sx) * 4;
            for k in 0..3 { acc[k] += img.bytes[i + k] as f32; }
        } }
        px[y * w + x] = [acc[0] / (f * f) as f32 / 255., acc[1] / (f * f) as f32 / 255., acc[2] / (f * f) as f32 / 255.];
    } }
    let sg = (sigma * w as f32 / screen_width()).max(0.5);
    let k = (3. * sg).ceil() as i32;
    let wts: Vec<f32> = (-k..=k).map(|t| (-((t * t) as f32) / (2. * sg * sg)).exp()).collect();
    let sum: f32 = wts.iter().sum();
    for horizontal in [true, false] {
        let mut out = vec![[0f32; 3]; w * h];
        for y in 0..h { for x in 0..w {
            let mut acc = [0f32; 3];
            for (j, wt) in wts.iter().enumerate() {
                let o = j as i32 - k;
                let (xx, yy) = if horizontal { ((x as i32 + o).clamp(0, w as i32 - 1), y as i32) } else { (x as i32, (y as i32 + o).clamp(0, h as i32 - 1)) };
                let q = px[yy as usize * w + xx as usize];
                for c in 0..3 { acc[c] += q[c] * wt; }
            }
            out[y * w + x] = [acc[0] / sum, acc[1] / sum, acc[2] / sum];
        } }
        px = out;
    }
    let mut bytes = Vec::with_capacity(w * h * 4);
    for q in px { bytes.extend_from_slice(&[(q[0] * 255.) as u8, (q[1] * 255.) as u8, (q[2] * 255.) as u8, 255]); }
    let t = Texture2D::from_rgba8(w as u16, h as u16, &bytes);
    t.set_filter(FilterMode::Linear);
    t
}
thread_local! { static MOUSE_DY: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) }; }
/// Screens drawn under a vertical camera shift (the centred lobby) tell the widgets, so hit-tests still line up.
pub fn set_mouse_dy(dy: f32) { MOUSE_DY.with(|c| c.set(dy)); }
/// Shadows macroquad's: the mouse position in the (possibly shifted) layout space.
pub fn mouse_position() -> (f32, f32) { let (x, y) = macroquad::prelude::mouse_position(); (x, y - MOUSE_DY.with(|c| c.get())) }
thread_local! { static BLOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// While an overlay is open, widgets drawn underneath ignore hover and clicks.
pub fn block_input(b: bool) { BLOCKED.with(|c| c.set(b)); }
fn hot(x: f32, y: f32, w: f32, h: f32) -> bool { let (mx, my) = mouse_position(); !BLOCKED.with(|c| c.get()) && mx >= x && mx <= x + w && my >= y && my <= y + h }
fn clicked(x: f32, y: f32, w: f32, h: f32) -> bool { hot(x, y, w, h) && is_mouse_button_pressed(MouseButton::Left) }

// ---- widgets ----
/// Panel like the web's .setup-box / settings card.
pub fn card(x: f32, y: f32, w: f32, h: f32) {
    rrect(x, y, w, h, 14., col(CARD, 1.));
    rrect_lines(x, y, w, h, 14., 1.5, col(BORDER, 1.));
}

/// GRAY = quiet ghost button; WHITE = the purple primary (web .start-btn); any other colour = primary in that colour.
pub fn button(label: &str, x: f32, y: f32, w: f32, h: f32, c: Color) -> bool {
    let hv = hot(x, y, w, h);
    if c == GRAY {
        rrect_lines(x, y, w, h, 7., 1.5, col(if hv { DIM } else { BORDER }, 1.));
        let s = label.to_uppercase();
        let sz = fit(Face::Mono, &s, (h * 0.42).min(24.), 0.08, w - 16.);
        spaced_c(Face::Mono, &s, x + w / 2., y + h / 2. + sz * 0.33, sz, 0.08, col(if hv { TEXT } else { DIM }, 1.));
    } else {
        let (a, b, accent) = if c == WHITE { (col(0xff3355, 1.), col(PURPLE, 1.), col(PURPLE, 1.)) } else { (c, c, c) };
        let al = if hv { 0.2 } else { 0.133 };
        rrect_grad(x, y, w, h, 9., Color::new(a.r, a.g, a.b, al), Color::new(b.r, b.g, b.b, al));
        if hv { shadow(x, y, w, h, Color::new(accent.r, accent.g, accent.b, 0.27), 20., 0.); }
        rrect_lines(x, y, w, h, 9., 1.5, Color::new(accent.r, accent.g, accent.b, if hv { 1. } else { 0.47 }));
        let s = label.to_uppercase();
        let sz = fit(Face::Bold, &s, (h * 0.34).min(20.), 0.14, w - 20.);
        spaced_c(Face::Bold, &s, x + w / 2., y + h / 2. + sz * 0.36, sz, 0.14, accent);
    }
    clicked(x, y, w, h)
}

/// Option chip (web .pill): grid size, player count, timed length.
pub fn pill(label: &str, x: f32, y: f32, w: f32, h: f32, active: bool) -> bool {
    let hv = hot(x, y, w, h);
    if active { rrect(x, y, w, h, 7., col(0x9933ff, 0.133)); shadow(x, y, w, h, col(PURPLE, 0.27), 10., 0.); }
    else if hv { rrect(x, y, w, h, 7., col(0x9933ff, 0.05)); }
    rrect_lines(x, y, w, h, 7., 1.5, if active { col(PURPLE, 1.) } else if hv { col(0x9933ff, 0.4) } else { col(BORDER, 1.) });
    let sz = fit(Face::Mono, label, (h * 0.5).min(24.), 0., w - 8.);
    let tc = if active { col(PURPLE, 1.) } else if hv { col(TEXT, 1.) } else { col(DIM, 1.) };
    text_c(label, x + w / 2., y + h / 2. + sz * 0.3, sz, tc);
    clicked(x, y, w, h)
}

/// 40x22 switch; returns true when clicked (the caller flips its own flag).
pub fn toggle(x: f32, y: f32, on: bool) -> bool {
    let (w, h) = (40., 22.);
    rrect(x, y, w, h, 11., if on { col(PURPLE, 0.3) } else { Color::new(1., 1., 1., 0.1) });
    rrect_lines(x, y, w, h, 11., 1.5, if on { col(PURPLE, 0.53) } else { col(BORDER, 1.) });
    draw_circle(x + 10. + if on { 18. } else { 0. }, y + h / 2., 7., if on { col(PURPLE, 1.) } else { col(DIM, 1.) });
    clicked(x, y, w, h)
}

/// Labelled slider 0..1 with a 0-100 readout.
pub fn slider(label: &str, x: f32, y: f32, w: f32, v: f32) -> f32 {
    draw_text(label, x, y, 24., col(TEXT, 1.));
    slider_at(x + 200., y - 8., w, v)
}

/// Bare track + knob + 0-100 readout, `ty` is the track's centre line.
pub fn slider_at(tx: f32, ty: f32, w: f32, v: f32) -> f32 {
    rrect(tx, ty - 1.5, w, 3., 1.5, col(BORDER, 1.));
    rrect(tx, ty - 1.5, (w * v).max(3.), 3., 1.5, col(PURPLE, 0.6));
    disc_glow(tx + w * v, ty, 7., col(PURPLE, 0.5), 6., 0.);
    draw_circle(tx + w * v, ty, 7., col(PURPLE, 1.));
    draw_text(&format!("{}", (v * 100.).round() as i32), tx + w + 16., ty + 5., 18., col(DIM, 1.));
    let (mx, my) = mouse_position();
    if !BLOCKED.with(|c| c.get()) && is_mouse_button_down(MouseButton::Left) && (my - ty).abs() < 16. && mx >= tx - 8. && mx <= tx + w + 8. { return ((mx - tx) / w).clamp(0., 1.); }
    v
}

/// The web's ambient background: five slow colour blobs (a stack of faint circles stands in for the blur).
pub fn blobs(now: f64, w: f32, h: f32) {
    let blobs: [(u32, f32, f32, f32, f32, f32); 5] = [(0xff3355, 0.15, 0.20, 0.38, 0.00018, 0.), (0x2a7fff, 0.78, 0.65, 0.44, 0.00014, 1.3), (0xcc44ff, 0.50, 0.42, 0.36, 0.00020, 2.6), (0x1fd97a, 0.85, 0.18, 0.30, 0.00016, 0.8), (0xffcc00, 0.10, 0.80, 0.32, 0.00012, 4.1)];
    for (c, bx, by, r, spd, ph) in blobs {
        let t = now as f32 * 1000. * spd;
        let (x, y) = (bx * w + (t + ph).sin() * 0.13 * w, by * h + (t * 0.7 + ph).cos() * 0.11 * h);
        let rad = r * w.min(h) * (1. + 0.06 * (t * 1.3 + ph).sin());
        BLOB.with(|b| {
            let mut b = b.borrow_mut();
            let tex = b.get_or_insert_with(blob_texture);
            let side = rad * 2. * BLOB_HALF;
            draw_texture_ex(tex, x - side / 2., y - side / 2., col(c, 0x28 as f32 / 255.), DrawTextureParams { dest_size: Some(vec2(side, side)), ..Default::default() });
        });
    }
}

/// Small line icons: 0 clock, 1 grid, 2 bolt, 3 globe, 5 note, 6 speaker, 7 monitor, 8 shake, 9 orb, 10 eye, 11 undo, 12 activity, 13 star, 14 padlock, 15 expand, 16 power; anything else is the gear.
pub fn mode_icon(kind: u8, cx: f32, cy: f32, c: Color) {
    let t = 1.5;
    match kind {
        0 => { draw_circle_lines(cx, cy, 6., t, c); draw_line(cx, cy, cx, cy - 3.5, t, c); draw_line(cx, cy, cx + 2.5, cy + 1.5, t, c); }
        1 => { draw_rectangle_lines(cx - 6., cy - 6., 12., 12., t, c); draw_line(cx - 6., cy, cx + 6., cy, t, c); draw_line(cx, cy - 6., cx, cy + 6., t, c); }
        2 => {
            let p = [(13., 2.), (3., 14.), (12., 14.), (11., 22.), (21., 10.), (12., 10.), (13., 2.)].map(|(x, y)| (cx + (x - 12.) * 0.5, cy + (y - 12.) * 0.5));
            for w in p.windows(2) { draw_line(w[0].0, w[0].1, w[1].0, w[1].1, t, c); }
        }
        3 => {
            draw_circle_lines(cx, cy, 7.5, t, c); draw_line(cx - 7.5, cy, cx + 7.5, cy, t, c);
            for k in 0..24 { let (a, b) = (k as f32 * TAU / 24., (k + 1) as f32 * TAU / 24.); draw_line(cx + 3. * a.cos(), cy + 7.5 * a.sin(), cx + 3. * b.cos(), cy + 7.5 * b.sin(), t, c); }
        }
        5 => { draw_circle_lines(cx - 2.5, cy + 4., 2.5, t, c); draw_line(cx, cy + 4., cx, cy - 6., t, c); draw_line(cx, cy - 6., cx + 5., cy - 3., t, c); }
        6 => {
            let p = [(-6., -2.), (-3., -2.), (1., -6.), (1., 6.), (-3., 2.), (-6., 2.), (-6., -2.)];
            for w in p.windows(2) { draw_line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, t, c); }
            draw_line(cx + 4., cy - 3., cx + 6., cy, t, c); draw_line(cx + 6., cy, cx + 4., cy + 3., t, c);
        }
        7 => { draw_rectangle_lines(cx - 7., cy - 6., 14., 9., t, c); draw_line(cx - 3., cy + 7., cx + 3., cy + 7., t, c); draw_line(cx, cy + 3., cx, cy + 7., t, c); }
        8 => { let p = [(-7., 0.), (-4., -5.), (0., 5.), (4., -5.), (7., 0.)]; for w in p.windows(2) { draw_line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, t, c); } }
        9 => { draw_circle_lines(cx, cy, 6., t, c); draw_circle(cx - 2., cy - 2., 1.5, c); }
        10 => {
            let p = [(-8., 0.), (-4., -4.), (4., -4.), (8., 0.), (4., 4.), (-4., 4.), (-8., 0.)];
            for w in p.windows(2) { draw_line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, t, c); }
            draw_circle_lines(cx, cy, 2., t, c);
        }
        11 => { // undo: arrow curving back
            let p = [(6., 5.), (6., -1.), (3., -5.), (-2., -5.), (-6., -1.)];
            for w in p.windows(2) { draw_line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, t, c); }
            draw_line(cx - 6., cy - 1., cx - 6., cy - 6., t, c); draw_line(cx - 6., cy - 1., cx - 1., cy - 1., t, c);
        }
        12 => { let p = [(-8., 0.), (-4., 0.), (-2., 6.), (2., -6.), (4., 0.), (8., 0.)]; for w in p.windows(2) { draw_line(cx + w[0].0, cy + w[0].1, cx + w[1].0, cy + w[1].1, t, c); } }
        13 => { // star
            let pt = |i: usize| { let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.; let r = if i % 2 == 0 { 7. } else { 3. }; (cx + r * a.cos(), cy + r * a.sin()) };
            for i in 0..10 { let (a, b) = (pt(i), pt((i + 1) % 10)); draw_line(a.0, a.1, b.0, b.1, t, c); }
        }
        14 => { // padlock
            draw_rectangle_lines(cx - 5., cy - 1., 10., 8., t, c);
            draw_line(cx - 3., cy - 1., cx - 3., cy - 4., t, c); draw_line(cx + 3., cy - 1., cx + 3., cy - 4., t, c); draw_line(cx - 3., cy - 5., cx + 3., cy - 5., t, c);
        }
        15 => { // expand: four corner brackets
            for (sx, sy) in [(-1f32, -1f32), (1., -1.), (-1., 1.), (1., 1.)] {
                draw_line(cx + sx * 7., cy + sy * 7., cx + sx * 3., cy + sy * 7., t, c);
                draw_line(cx + sx * 7., cy + sy * 7., cx + sx * 7., cy + sy * 3., t, c);
            }
        }
        16 => { // power
            draw_line(cx, cy - 7., cx, cy - 1., t, c);
            let pt = |d: f32| { let a = d.to_radians(); (cx + 6. * a.sin(), cy + 1. - 6. * a.cos()) };
            for k in 0..9 { let (a, b) = (pt(40. + k as f32 * 35.), pt(40. + (k + 1) as f32 * 35.)); draw_line(a.0, a.1, b.0, b.1, t, c); }
        }
        17 => { // chat bubble
            let p = [(-9., 9.), (-9., -7.), (-7., -9.), (7., -9.), (9., -7.), (9., 3.), (7., 5.), (-5., 5.), (-9., 9.)];
            for w in p.windows(2) { draw_line(cx + w[0].0 * 0.75, cy + w[0].1 * 0.75 - 1., cx + w[1].0 * 0.75, cy + w[1].1 * 0.75 - 1., t, c); }
        }
        _ => { // gear
            draw_circle_lines(cx, cy, 2.5, t, c); draw_circle_lines(cx, cy, 6., t, c);
            for k in 0..8 { let a = k as f32 * TAU / 8.; draw_line(cx + 6. * a.cos(), cy + 6. * a.sin(), cx + 8.5 * a.cos(), cy + 8.5 * a.sin(), 2.5, c); }
        }
    }
}

/// Square chevron button for steppers.
pub fn arrow_btn(x: f32, y: f32, s: f32, left: bool) -> bool {
    let hv = hot(x, y, s, s);
    rrect_lines(x, y, s, s, 6., 1.5, if hv { col(0x9933ff, 0.4) } else { col(BORDER, 1.) });
    let (cx, cy, d) = (x + s / 2., y + s / 2., if left { -1. } else { 1. });
    draw_triangle(vec2(cx + d * 4., cy), vec2(cx - d * 3., cy - 5.), vec2(cx - d * 3., cy + 5.), col(if hv { TEXT } else { DIM }, 1.));
    clicked(x, y, s, s)
}

fn mixc(a: u32, b: u32, t: f32) -> Color { let (a, b) = (col(a, 1.), col(b, 1.)); Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, 1.) }

/// Quiet bordered button with an icon (kind as in `mode_icon`) and an optional label: Roster, settings gear.
pub fn ghost_icon(kind: u8, label: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
    let hv = hot(x, y, w, h);
    let c = col(if hv { TEXT } else { DIM }, 1.);
    rrect_lines(x, y, w, h, 8., 1.5, col(if hv { DIM } else { BORDER }, 1.));
    if label.is_empty() { mode_icon(kind, x + w / 2., y + h / 2., c); }
    else {
        let tw = spaced_width(Face::Mono, label, 11., 0.1);
        let x0 = x + (w - tw - 20.) / 2.;
        mode_icon(kind, x0 + 7., y + h / 2., c);
        draw_spaced(Face::Mono, label, x0 + 20., y + h / 2. + 4., 11., 0.1, c);
    }
    clicked(x, y, w, h)
}

/// The web's merged start row: [timed | START GAME | sandbox] in one bordered pill. Pass `None` to hide a side segment.
/// Returns (timed clicked, start clicked, sandbox clicked).
pub fn start_row(x: f32, y: f32, w: f32, h: f32, timed: Option<&str>, ok: bool, sandbox: bool) -> (bool, bool, bool) {
    let (tw, sw) = (if timed.is_some() { 100. } else { 0. }, if sandbox { 110. } else { 0. });
    let mid = w - tw - sw;
    let seg = |label: &str, sx: f32, sw: f32, accent: u32, k: f32, round_l: bool, round_r: bool, dim: bool| -> bool {
        let hv = hot(sx, y, sw, h) && !dim;
        let bg = mixc(CARD, accent, if hv { k + 0.08 } else { k });
        rrect(sx, y, sw, h, 9., bg);
        if !round_l { draw_rectangle(sx, y, sw / 2., h, bg); }
        if !round_r { draw_rectangle(sx + sw / 2., y, sw / 2., h, bg); }
        let s = label.to_uppercase();
        let sz = fit(Face::Bold, &s, 14., 0.14, sw - 12.);
        spaced_c(Face::Bold, &s, sx + sw / 2., y + h / 2. + sz * 0.36, sz, 0.14, col(accent, if dim { 0.3 } else { 1. }));
        clicked(sx, y, sw, h)
    };
    let a = timed.map_or(false, |t| seg(t, x, tw, 0xffcc00, 0.1, true, false, false));
    let b = seg("Start Game", x + tw, mid, PURPLE, 0.14, timed.is_none(), !sandbox, !ok);
    let c = sandbox && seg("Sandbox", x + tw + mid, sw, 0x1fd97a, 0.1, false, true, false);
    rrect_lines(x, y, w, h, 9., 1.5, col(PURPLE, if ok { 0.47 } else { 0.25 }));
    for sx in [x + tw, x + tw + mid] { if (sx > x && tw > 0. && sx == x + tw) || (sandbox && sx == x + tw + mid) { draw_line(sx, y + 1., sx, y + h - 1., 1., col(PURPLE, 0.35)); } }
    (a, b && ok, c)
}

/// Segmented control (the settings Glow/Flat/Number picker); returns the clicked segment.
pub fn segmented(labels: &[&str], x: f32, y: f32, w: f32, h: f32, sel: usize) -> Option<usize> {
    let sw = w / labels.len() as f32;
    rrect(x, y, w, h, 7., col(0x0a0a16, 1.));
    rrect_lines(x, y, w, h, 7., 1.5, col(BORDER, 1.));
    let mut hit = None;
    for (i, l) in labels.iter().enumerate() {
        let sx = x + i as f32 * sw;
        if i == sel { rrect(sx + 2., y + 2., sw - 4., h - 4., 5., col(0x9933ff, 0.2)); }
        let tc = if i == sel { col(PURPLE, 1.) } else if hot(sx, y, sw, h) { col(TEXT, 1.) } else { col(DIM, 1.) };
        text_c(l, sx + sw / 2., y + h / 2. + 5., 16., tc);
        if clicked(sx, y, sw, h) { hit = Some(i); }
    }
    hit
}

#[cfg(test)]
mod soft_light_tests {
    use super::*;

    #[test]
    fn erf_matches_known_values() {
        assert!(erf(0.).abs() < 1e-6);
        assert!((erf(1.) - 0.842_700_8).abs() < 2e-4 && (erf(-1.) + 0.842_700_8).abs() < 2e-4);
        assert!((erf(3.) - 1.).abs() < 1e-3);
    }

    #[test]
    fn blurred_span_is_half_at_the_edge_and_full_deep_inside() {
        let s = 5.;
        assert!((span(0., 0., 100., s) - 0.5).abs() < 1e-3, "half coverage right on the edge");
        assert!((span(50., 0., 100., s) - 1.).abs() < 1e-3, "full coverage deep inside");
        assert!(span(-4. * s, 0., 100., s) < 0.001, "nothing four sigma outside");
        assert!(span(50., 40., 60., 50.) < 0.2, "a narrow box under a wide blur stays faint");
    }

    #[test]
    fn grid_lines_are_sorted_include_the_box_and_stay_small() {
        let v = axis([-2., 108.], 5., 0., 100.);
        assert!(v.windows(2).all(|w| w[0] < w[1]), "strictly increasing, no duplicates");
        assert!(v.contains(&0.) && v.contains(&100.), "the box edges are grid lines so the box can be cut out");
        assert!(v.len() <= 20, "a 20 x 20 grid fits u16 indices: {}", v.len());
        let tiny = axis([0., 7.], 3., 0., 7.); // a 7 px dot: the two edges' lines interleave
        assert!(tiny.windows(2).all(|w| w[0] < w[1]));
    }
}
