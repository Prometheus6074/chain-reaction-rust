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
/// Intro loading bar: dim track, red-to-blue fill with a soft glow, percent label underneath.
pub fn loading_bar(cx: f32, cy: f32, w: f32, p: f32) {
    let (h, x, p) = (6., cx - w / 2., p.clamp(0., 1.));
    rrect(x, cy - h / 2., w, h, h / 2., col(BORDER, 1.));
    if p > 0. {
        let fw = (w * p).max(h);
        rrect_grad(x, cy - h / 2., fw, h, h / 2., col(0xff3355, 1.), col(0x2a7fff, 1.));
        glow(x, cy - h / 2., fw, h, h / 2., col(PURPLE, 0.5), 8.);
    }
    spaced_c(Face::Mono, &format!("LOADING {}%", (p * 100.) as u32), cx, cy + 28., 12., 0.3, col(DIM, 1.));
}

// ---- warm-up: glyphs and textures that would otherwise be built on first use (a hitch the first time a screen opens) ----
// (face, smallest size, largest size) covering the sizes the screens draw at; Black is only the logo, so letters and digits.
const WARM: [(Face, u16, u16); 3] = [(Face::Mono, 8, 36), (Face::Bold, 8, 44), (Face::Black, 24, 64)];
pub fn glyph_jobs() -> usize { WARM.iter().map(|&(_, a, b)| (b - a + 1) as usize).sum() }
/// Rasterises one (face, size) job, `i` < glyph_jobs().
pub fn warm_glyphs(mut i: usize) {
    for (face, a, b) in WARM {
        let n = (b - a + 1) as usize;
        if i >= n { i -= n; continue; }
        let chars: Vec<char> = if matches!(face, Face::Black) { (' '..='Z').filter(|c| !c.is_ascii_punctuation()).collect() } else { (' '..='~').chain("·×–—…→−".chars()).collect() };
        with_font(face, |f| if let Some(f) = f { f.populate_font_cache(&chars, a + i as u16) });
        return;
    }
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
fn rr_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Vec2> { rr_points_sel(x, y, w, h, r, [true; 4]) }
/// Rounded rectangle outline where `sel` picks which corners are rounded: top-right, bottom-right, bottom-left, top-left.
fn rr_points_sel(x: f32, y: f32, w: f32, h: f32, r: f32, sel: [bool; 4]) -> Vec<Vec2> {
    let r = r.min(w / 2.).min(h / 2.);
    let mut p = Vec::with_capacity(28);
    for (i, (cx, cy, a0, kx, ky)) in [(x + w - r, y + r, -PI / 2., x + w, y), (x + w - r, y + h - r, 0., x + w, y + h), (x + r, y + h - r, PI / 2., x, y + h), (x + r, y + r, PI, x, y)].into_iter().enumerate() {
        if sel[i] { for k in 0..=6 { let a = a0 + k as f32 / 6. * PI / 2.; p.push(vec2(cx + r * a.cos(), cy + r * a.sin())); } } else { p.push(vec2(kx, ky)); }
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
/// CSS gradients blend in premultiplied colour, so a faint accent fading into a solid dark tint stays dark instead of going bright.
fn grad_at(c0: Color, c1: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    let a = c0.a + (c1.a - c0.a) * t;
    if a <= 0.0001 { return Color::new(c0.r, c0.g, c0.b, 0.); }
    let m = |p: f32, q: f32| (p * c0.a + (q * c1.a - p * c0.a) * t) / a;
    Color::new(m(c0.r, c1.r), m(c0.g, c1.g), m(c0.b, c1.b), a)
}
fn rrect_grad(x: f32, y: f32, w: f32, h: f32, r: f32, c0: Color, c1: Color) { rrect_grad_sel(x, y, w, h, r, [true; 4], c0, c1) }
/// 135 degree gradient (top-left to bottom-right) in a rounded rectangle; `sel` as in rr_points_sel.
fn rrect_grad_sel(x: f32, y: f32, w: f32, h: f32, r: f32, sel: [bool; 4], c0: Color, c1: Color) {
    let at = |p: Vec2| grad_at(c0, c1, ((p.x - x) + (p.y - y)) / (w + h));
    let pts = rr_points_sel(x, y, w, h, r, sel);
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
fn disc_key(blur: f32, r: f32) -> i32 { ((blur / 2. / r) * 20.).round().max(1.) as i32 } // textures are shared per 0.05 of sigma / radius
/// Builds the glows of the fixed (blur, radius) call sites up front.
pub fn warm_discs() {
    DISCS.with(|d| for (blur, r) in [(60., 28.), (30., 28.), (14., 28.), (4., 7.), (6., 7.), (12., 21.)] {
        let k = disc_key(blur, r);
        d.borrow_mut().entry(k).or_insert_with(|| disc_texture(k as f32 / 20.));
    });
}
/// CSS `box-shadow: 0 0 blur spread colour` around a circle of radius r (the circle itself is not cleared).
pub fn disc_glow(cx: f32, cy: f32, r: f32, c: Color, blur: f32, spread: f32) {
    let r = r + spread;
    let key = disc_key(blur, r);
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

// ---- CSS-style transitions: a value that glides to its target over a duration along a cubic-bezier curve ----
pub const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.]; // CSS `ease`, the default
pub const EASE_OUT: [f32; 4] = [0., 0., 0.58, 1.];
pub const OVERSHOOT: [f32; 4] = [0.34, 1.56, 0.64, 1.]; // springs past the target, then settles
pub const SMOOTH_OUT: [f32; 4] = [0.22, 1., 0.36, 1.];
pub const FAST_IN: [f32; 4] = [0.4, 0., 1., 1.];
/// CSS cubic-bezier timing function: progress p (0..1 of the time) to progress of the value.
pub fn bezier(c: [f32; 4], p: f32) -> f32 {
    let cubic = |a: f32, b: f32, t: f32| 3. * a * (1. - t) * (1. - t) * t + 3. * b * (1. - t) * t * t + t * t * t;
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..24 { let mid = (lo + hi) / 2.; if cubic(c[0], c[2], mid) < p { lo = mid } else { hi = mid } }
    cubic(c[1], c[3], (lo + hi) / 2.)
}
#[derive(Clone, Copy)]
struct Tr { from: f32, to: f32, t0: f64, last: f64 }
thread_local! { static LAST_TIMED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }
thread_local! { static ANIMS: std::cell::RefCell<std::collections::HashMap<u64, Tr>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
/// The value stored under `key`, moving toward `target` over `dur` seconds along `curve`. A new key starts at its target
/// (a widget appearing does not animate), and so does one that was not drawn for half a second.
pub fn anim(key: u64, target: f32, dur: f32, curve: [f32; 4]) -> f32 {
    let now = get_time();
    ANIMS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 600 { m.retain(|_, e| now - e.last < 5.); }
        let e = m.entry(key).or_insert(Tr { from: target, to: target, t0: now, last: now });
        if now - e.last > 0.5 { *e = Tr { from: target, to: target, t0: now, last: now }; }
        e.last = now;
        let at = |e: &Tr| e.from + (e.to - e.from) * bezier(curve, (((now - e.t0) as f32) / dur.max(0.001)).clamp(0., 1.));
        if (e.to - target).abs() > 1e-4 { let v = at(e); *e = Tr { from: v, to: target, t0: now, last: now }; }
        at(e)
    })
}
fn wkey(salt: u64, x: f32, y: f32, w: f32, h: f32) -> u64 {
    let q = |v: f32| v.round() as i64 as u64;
    salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ q(x) ^ q(y).rotate_left(16) ^ q(w).rotate_left(32) ^ q(h).rotate_left(48)
}
/// 0..1 hover progress of the widget at this rect (the web's `transition: all .2s` on hover).
fn hover_t(x: f32, y: f32, w: f32, h: f32, hv: bool, dur: f32) -> f32 { anim(wkey(1, x, y, w, h), hv as u8 as f32, dur, EASE) }
/// `anim` for a colour: the four channels glide together (keys `key..key+4`).
pub fn anim_color(key: u64, target: Color, dur: f32, curve: [f32; 4]) -> Color {
    Color::new(anim(key, target.r, dur, curve), anim(key + 1, target.g, dur, curve), anim(key + 2, target.b, dur, curve), anim(key + 3, target.a, dur, curve))
}
fn lerpc(a: Color, b: Color, t: f32) -> Color { Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a.a + (b.a - a.a) * t) }
fn lerpf(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

/// GRAY = quiet ghost button; WHITE = the purple primary (web .start-btn); any other colour = primary in that colour.
pub fn button(label: &str, x: f32, y: f32, w: f32, h: f32, c: Color) -> bool {
    let hv = hot(x, y, w, h);
    let t = hover_t(x, y, w, h, hv, if c == GRAY { 0.18 } else { 0.2 });
    if c == GRAY {
        rrect_lines(x, y, w, h, 7., 1.5, lerpc(col(BORDER, 1.), col(DIM, 1.), t));
        let s = label.to_uppercase();
        let sz = fit(Face::Mono, &s, (h * 0.42).min(24.), 0.08, w - 16.);
        spaced_c(Face::Mono, &s, x + w / 2., y + h / 2. + sz * 0.33, sz, 0.08, lerpc(col(DIM, 1.), col(TEXT, 1.), t));
    } else {
        let (a, b, accent) = if c == WHITE { (col(0xff3355, 1.), col(PURPLE, 1.), col(PURPLE, 1.)) } else { (c, c, c) };
        let al = lerpf(0.133, 0.2, t);
        rrect_grad(x, y, w, h, 9., Color::new(a.r, a.g, a.b, al), Color::new(b.r, b.g, b.b, al));
        if t > 0.01 { shadow(x, y, w, h, Color::new(accent.r, accent.g, accent.b, 0.27 * t), 20., 0.); }
        rrect_lines(x, y, w, h, 9., 1.5, Color::new(accent.r, accent.g, accent.b, lerpf(0.47, 1., t)));
        let s = label.to_uppercase();
        let sz = fit(Face::Bold, &s, (h * 0.34).min(20.), 0.14, w - 20.);
        spaced_c(Face::Bold, &s, x + w / 2., y + h / 2. + sz * 0.36, sz, 0.14, accent);
    }
    clicked(x, y, w, h)
}

/// Ghost button that turns red when `danger` is set (the web's .confirm-danger on New Game's second tap).
pub fn button_danger(label: &str, x: f32, y: f32, w: f32, h: f32, danger: bool) -> bool {
    let hv = hot(x, y, w, h);
    let (t, d) = (hover_t(x, y, w, h, hv, 0.18), anim(wkey(4, x, y, w, h), danger as u8 as f32, 0.15, EASE));
    let red = col(0xff3355, 1.);
    if d > 0.01 { rrect(x, y, w, h, 7., col(0xff3355, 0x18 as f32 / 255. * d)); }
    rrect_lines(x, y, w, h, 7., 1.5, lerpc(lerpc(col(BORDER, 1.), col(DIM, 1.), t), red, d));
    let s = label.to_uppercase();
    let sz = fit(Face::Mono, &s, (h * 0.42).min(24.), 0.08, w - 16.);
    spaced_c(Face::Mono, &s, x + w / 2., y + h / 2. + sz * 0.33, sz, 0.08, lerpc(lerpc(col(DIM, 1.), col(TEXT, 1.), t), red, d));
    clicked(x, y, w, h)
}

/// A web `start-btn` colour variant: a 135 degree gradient from a faint accent to a dark tint (and its hover state).
pub struct Grad { pub accent: u32, pub rest: Color, pub hover: Color, pub end: Color, pub hover_end: Color }
fn grad(accent: u32, rest: Color, hover: Color, end: Color) -> Grad { Grad { accent, rest, hover, end, hover_end: end } }
pub fn grad_green() -> Grad { grad(0x1fd97a, col(0x1fd97a, 0x11 as f32 / 255.), col(0x1fd97a, 0x22 as f32 / 255.), col(0x0a3322, 1.)) } // .sandbox-btn, .ol-join-start
pub fn grad_yellow() -> Grad { grad(0xffcc00, col(0xffcc00, 0x11 as f32 / 255.), col(0xffcc00, 0x22 as f32 / 255.), col(0x2a1a00, 1.)) } // .timed-btn, .ol-random-start
pub fn grad_blue() -> Grad { grad(0x2a7fff, col(0x1a1a40, 1.), col(0x2a7fff, 0x1a as f32 / 255.), col(0x0f0f2a, 1.)) } // .online-btn
pub fn grad_purple() -> Grad { Grad { accent: PURPLE, rest: col(0xff3355, 0.133), hover: col(0xff3355, 0.2), end: col(0xcc44ff, 0.133), hover_end: col(0xcc44ff, 0.2) } } // plain .start-btn
/// Button drawn with one of the gradient variants above.
pub fn button_grad(label: &str, x: f32, y: f32, w: f32, h: f32, g: &Grad) -> bool {
    let t = hover_t(x, y, w, h, hot(x, y, w, h), 0.2);
    rrect_grad(x, y, w, h, 9., lerpc(g.rest, g.hover, t), lerpc(g.end, g.hover_end, t));
    if t > 0.01 { shadow(x, y, w, h, col(g.accent, 0.2 * t), 18., 0.); }
    rrect_lines(x, y, w, h, 9., 1.5, col(g.accent, lerpf(0.333, 1., t)));
    let s = label.to_uppercase();
    let sz = fit(Face::Bold, &s, (h * 0.34).min(20.), 0.14, w - 20.);
    spaced_c(Face::Bold, &s, x + w / 2., y + h / 2. + sz * 0.36, sz, 0.14, col(g.accent, 1.));
    clicked(x, y, w, h)
}

/// Option chip (web .pill): grid size, player count, timed length.
pub fn pill(label: &str, x: f32, y: f32, w: f32, h: f32, active: bool) -> bool {
    let t = hover_t(x, y, w, h, hot(x, y, w, h), 0.15);
    let ta = anim(wkey(2, x, y, w, h), active as u8 as f32, 0.15, EASE); // the web's `transition: all` also glides between active and idle
    let bg = ta * 0.133 + (1. - ta) * t * 0.05;
    if bg > 0.002 { rrect(x, y, w, h, 7., col(0x9933ff, bg)); }
    if ta > 0.01 { shadow(x, y, w, h, col(PURPLE, 0.27 * ta), 10., 0.); }
    rrect_lines(x, y, w, h, 7., 1.5, lerpc(lerpc(col(BORDER, 1.), col(0x9933ff, 0.4), t), col(PURPLE, 1.), ta));
    let sz = fit(Face::Mono, label, (h * 0.5).min(24.), 0., w - 8.);
    let tc = lerpc(lerpc(col(DIM, 1.), col(TEXT, 1.), t), col(PURPLE, 1.), ta);
    text_c(label, x + w / 2., y + h / 2. + sz * 0.3, sz, tc);
    clicked(x, y, w, h)
}

/// 40x22 switch; returns true when clicked (the caller flips its own flag).
pub fn toggle(x: f32, y: f32, on: bool) -> bool {
    let (w, h) = (40., 22.);
    let t = anim(wkey(3, x, y, w, h), on as u8 as f32, 0.2, EASE); // .s-toggle: knob and colours glide over 0.2 s
    rrect(x, y, w, h, 11., lerpc(Color::new(1., 1., 1., 0.1), col(PURPLE, 0.3), t));
    rrect_lines(x, y, w, h, 11., 1.5, lerpc(col(BORDER, 1.), col(PURPLE, 0.53), t));
    draw_circle(x + 10. + 18. * t, y + h / 2., 7., lerpc(col(DIM, 1.), col(PURPLE, 1.), t));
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
    // web: each side button is 36 % of the row (25 % when both are open) and springs open over 0.32 s while fading in over 0.22 s
    let both = timed.is_some() && sandbox;
    let frac = |on: bool| if !on { 0. } else if both { 0.25 } else { 0.36 };
    let (tw, sw) = (anim(9001, frac(timed.is_some()) * w, 0.32, OVERSHOOT).max(0.), anim(9002, frac(sandbox) * w, 0.32, OVERSHOOT).max(0.));
    let (ta, sa) = (anim(9003, timed.is_some() as u8 as f32, 0.22, EASE), anim(9004, sandbox as u8 as f32, 0.22, EASE));
    if let Some(t) = timed { LAST_TIMED.with(|l| *l.borrow_mut() = t.to_string()); }
    let mid = (w - tw - sw).max(40.);
    let seg = |label: &str, sx: f32, sw_: f32, g: Grad, round_l: bool, round_r: bool, dim: bool, op: f32| -> bool {
        if sw_ < 1. || op < 0.01 { return false; }
        let t = hover_t(sx, y, sw_, h, hot(sx, y, sw_, h) && !dim, 0.2);
        let fade = |c: Color| Color::new(c.r, c.g, c.b, c.a * op);
        rrect_grad_sel(sx, y, sw_, h, 9., [round_r, round_r, round_l, round_l], fade(lerpc(g.rest, g.hover, t)), fade(lerpc(g.end, g.hover_end, t)));
        if sw_ > 30. {
            let s = label.to_uppercase();
            let sz = fit(Face::Bold, &s, 14., 0.14, sw_ - 12.);
            spaced_c(Face::Bold, &s, sx + sw_ / 2., y + h / 2. + sz * 0.36, sz, 0.14, col(g.accent, (if dim { 0.3 } else { 1. }) * op));
        }
        clicked(sx, y, sw_, h)
    };
    let tl = timed.map(|t| t.to_string()).unwrap_or_else(|| LAST_TIMED.with(|l| l.borrow().clone()));
    let a = seg(&tl, x, tw, grad_yellow(), true, false, false, ta) && timed.is_some();
    let b = seg("Start Game", x + tw, mid, grad_purple(), tw < 1., sw < 1., !ok, 1.);
    let c = seg("Sandbox", x + tw + mid, sw, grad_green(), false, true, false, sa) && sandbox;
    rrect_lines(x, y, w, h, 9., 1.5, col(PURPLE, if ok { 0.47 } else { 0.25 }));
    if tw > 1. { draw_line(x + tw, y + 1., x + tw, y + h - 1., 1., col(PURPLE, 0.35 * ta)); }
    if sw > 1. { draw_line(x + tw + mid, y + 1., x + tw + mid, y + h - 1., 1., col(PURPLE, 0.35 * sa)); }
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
    fn gradients_blend_like_css_premultiplied() {
        let (red, purple) = (col(0xff3355, 0.133), col(0xcc44ff, 0.133));
        let m = grad_at(red, purple, 0.5); // equal alphas: a plain blend
        assert!((m.a - 0.133).abs() < 1e-6 && (m.r - (red.r + purple.r) / 2.).abs() < 1e-6);
        let (faint, dark) = (col(0x1fd97a, 0.067), col(0x0a3322, 1.));
        let mid = grad_at(faint, dark, 0.5);
        assert!((mid.a - 0.5335).abs() < 1e-3 && (mid.g - dark.g).abs() < 0.1, "stays close to the dark tint, not halfway to the accent");
        let end = grad_at(faint, dark, 1.);
        assert!((end.r - dark.r).abs() < 1e-6 && (end.a - 1.).abs() < 1e-6);
        assert_eq!(grad_at(col(0x123456, 0.), col(0x123456, 0.), 0.5).a, 0.);
    }

    #[test]
    fn css_curves_start_at_zero_end_at_one_and_overshoot_when_asked() {
        for c in [EASE, EASE_OUT, OVERSHOOT, SMOOTH_OUT, FAST_IN] { assert!(bezier(c, 0.).abs() < 1e-3 && (bezier(c, 1.) - 1.).abs() < 1e-3); }
        assert!((bezier([0., 0., 1., 1.], 0.37) - 0.37).abs() < 1e-3, "linear");
        assert!((bezier(EASE, 0.5) - 0.8024).abs() < 0.01, "CSS ease is 0.80 at the halfway mark");
        assert!((0..100).any(|i| bezier(OVERSHOOT, i as f32 / 100.) > 1.05), "the spring goes past 1");
        assert!((0..100).all(|i| bezier(EASE, i as f32 / 100.) <= 1.0001), "ease never overshoots");
        assert!(bezier(FAST_IN, 0.5) < 0.5 && bezier(SMOOTH_OUT, 0.5) > 0.5);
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
