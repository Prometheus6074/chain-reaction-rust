#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // release build: no console window
mod ai;
mod game;
mod icons;
mod net;
mod nr;
mod online;
mod roster;
mod roster_data;
mod sound;
mod ui;

use game::{neighbors, Cell, Game};
use macroquad::prelude::*;
use net::{Cmd, Evt, Net, PALETTE};
use nr::{Ability, Flow, Target, Targeting, CHARS, METER_MAX};
use online::{deadline_from, load_into, serialize, timers_from, TURN_SECS};
use serde_json::Value;
use sound::Sfx;
use ui::{mouse_position, arrow_btn, blobs, button, card, col, draw_spaced, draw_text, glow, mode_icon, rrect, spaced_width, logo, measure_text, pill, rrect_lines, spaced_c, text_c, title, toggle, Face, DIM, TEXT};
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};

// ---- settings, saved as key=value lines in settings.txt ----
#[derive(Clone)]
struct Settings { music: f32, sfx: f32, low_gfx: bool, shake: bool, skin: u8, colorblind: bool, fullscreen: bool, name: String } // skin: 0 glow, 1 flat, 2 number
impl Settings {
    fn load() -> Self {
        let mut s = Settings { music: 0.5, sfx: 0.55, low_gfx: false, shake: true, skin: 0, colorblind: false, fullscreen: true, name: String::new() };
        for l in std::fs::read_to_string("settings.txt").unwrap_or_default().lines() {
            if let Some((k, v)) = l.split_once('=') {
                match k {
                    "music" => s.music = v.parse().unwrap_or(s.music).clamp(0., 1.),
                    "sfx" => s.sfx = v.parse().unwrap_or(s.sfx).clamp(0., 1.),
                    "low_gfx" => s.low_gfx = v == "true",
                    "shake" => s.shake = v == "true",
                    "skin" => s.skin = v.parse().unwrap_or(0).min(2),
                    "colorblind" => s.colorblind = v == "true",
                    "fullscreen" => s.fullscreen = v != "false",
                    "name" => s.name = v.trim().to_string(),
                    _ => {}
                }
            }
        }
        s
    }
    fn save(&self) {
        let _ = std::fs::write("settings.txt", format!("music={}\nsfx={}\nlow_gfx={}\nshake={}\nskin={}\ncolorblind={}\nfullscreen={}\nname={}\n", self.music, self.sfx, self.low_gfx, self.shake, self.skin, self.colorblind, self.fullscreen, self.name));
    }
}

const COLORS: [u32; 8] = [0xff3355, 0x2a7fff, 0x1fd97a, 0xffcc00, 0xcc44ff, 0x00ddff, 0xff6633, 0xaaff33];
const NAMES: [&str; 8] = ["Red", "Blue", "Green", "Yellow", "Purple", "Cyan", "Orange", "Lime"];
const FLY: f64 = 0.155; // same timings as the web version
const SETTLE: f64 = 0.05;
const BG: u32 = 0x080810;
// orb offsets for 1, 2, 3 orbs (from the web version, designed for ~56px cells)
const ORB_POS: [&[(f32, f32)]; 4] = [&[], &[(0., 0.)], &[(-6., -4.), (6., 4.)], &[(-5., -7.), (7., -1.), (-2., 8.)]];

fn conf() -> Conf {
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_owned())) { let _ = std::env::set_current_dir(d); } // settings.txt lives next to the exe, however it is launched
    Conf {
        window_title: "Chain Reaction".into(), window_width: 900, window_height: 820, fullscreen: Settings::load().fullscreen,
        icon: Some(macroquad::miniquad::conf::Icon { small: *include_bytes!("../assets/icon16.rgba"), medium: *include_bytes!("../assets/icon32.rgba"), big: *include_bytes!("../assets/icon64.rgba") }),
        ..Default::default()
    }
}

// ---- audio: looping tracks embedded in the exe, 0.6 s crossfade like the web version ----
const FADE: f64 = 0.6;
type Track = rodio::decoder::LoopedDecoder<std::io::Cursor<&'static [u8]>>;
const TRACKS: [(&str, &[u8]); 3] = [("menu", include_bytes!("../audio/menu.ogg")), ("singleplayer", include_bytes!("../audio/singleplayer.ogg")), ("multiplayer", include_bytes!("../audio/multiplayer.ogg"))];
fn open_track(track: &str) -> Result<Track, String> {
    let bytes = TRACKS.iter().find(|t| t.0 == track).ok_or("unknown track")?.1;
    rodio::Decoder::new_looped(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())
}
// tracks opened during the intro's loading bar, so the first play of each starts at once; a failed open is left for play() to report
thread_local! { static OPENED: std::cell::RefCell<std::collections::HashMap<&'static str, Track>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
struct Music {
    _stream: Option<rodio::OutputStream>, handle: Option<rodio::OutputStreamHandle>,
    cur: Option<(&'static str, Option<rodio::Sink>, f64)>, // track, its sink (None if it failed to load), start time
    old: Vec<(rodio::Sink, f32, f64)>,                      // fading out: sink, starting volume, start time
}
impl Music {
    fn new() -> Self {
        match rodio::OutputStream::try_default() {
            Ok((s, h)) => Music { _stream: Some(s), handle: Some(h), cur: None, old: vec![] },
            Err(e) => { eprintln!("no audio device: {e}"); Music { _stream: None, handle: None, cur: None, old: vec![] } }
        }
    }
    fn play(&mut self, track: &'static str, now: f64) {
        if self.cur.as_ref().map_or(false, |c| c.0 == track) { return; }
        if let Some((_, Some(s), _)) = self.cur.take() { let from = s.volume(); self.old.push((s, from, now)); }
        let Some(h) = &self.handle else { self.cur = Some((track, None, now)); return };
        let src = match OPENED.with(|o| o.borrow_mut().remove(track)) { Some(d) => Ok(d), None => open_track(track) };
        let sink = match (src, rodio::Sink::try_new(h)) {
            (Ok(src), Ok(sink)) => { sink.set_volume(0.); sink.append(src); Some(sink) }
            (Err(e), _) => { eprintln!("audio {track}: {e}"); None }
            (_, Err(e)) => { eprintln!("audio: {e}"); None }
        };
        self.cur = Some((track, sink, now)); // set even on failure so it isn't retried every frame
    }
    /// Call every frame: applies the crossfade and the music volume setting.
    fn tick(&mut self, now: f64, vol: f32) {
        if let Some((_, Some(s), t0)) = &self.cur { s.set_volume(vol * (((now - t0) / FADE) as f32).min(1.)); }
        self.old.retain(|(s, from, t0)| {
            let k = ((now - t0) / FADE) as f32;
            if k >= 1. { s.stop(); false } else { s.set_volume(from * (1. - k)); true }
        });
    }
}

// ---- intro screen: drifting colour blobs, an orb burst and the title ----
struct IntroOrb { x: f32, y: f32, vx: f32, vy: f32, r: f32, color: u32, born: f64, trail: Vec<(f32, f32)> }
struct Intro { t0: f64, orbs: Vec<IntroOrb>, leaving: Option<f64>, step: usize, shown: f32 } // step: load steps done; shown: the bar's eased progress
const LOAD_FIXED: usize = 3 + TRACKS.len();
fn load_total() -> usize { LOAD_FIXED + ui::glyph_jobs() }
/// One unit of start-up work: builds something that would otherwise be made the first time a screen needs it.
fn load_step(i: usize) {
    match i {
        0 => GLOW.with(|g| { g.borrow_mut().get_or_insert_with(glow_texture); }),
        1 => icons::warm(),
        2 => ui::warm_discs(),
        3..=5 => { let t = TRACKS[i - 3].0; if let Ok(d) = open_track(t) { OPENED.with(|o| o.borrow_mut().insert(t, d)); } }
        n => ui::warm_glyphs(n - LOAD_FIXED),
    }
}
impl Intro {
    fn new(now: f64, w: f32, h: f32) -> Self {
        let mut s = (now * 1e6) as u64 | 1;
        let mut rnd = move || { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s % 10_000) as f32 / 10_000. };
        let orbs = (0..26).map(|i| {
            let ang = i as f32 / 26. * std::f32::consts::TAU + rnd() * 0.4;
            let sp = 0.6 + rnd() * 1.4;
            IntroOrb { x: w / 2., y: h / 2., vx: ang.cos() * sp, vy: ang.sin() * sp, r: 7. + rnd() * 9., color: COLORS[i % 8], born: now + rnd() as f64 * 0.6, trail: vec![] }
        }).collect();
        Intro { t0: now, orbs, leaving: None, step: 0, shown: 0. }
    }
    /// Draws one frame; returns true when it has faded out and the menu should take over.
    fn frame(&mut self, now: f64, dt: f64, w: f32, h: f32) -> bool {
        let el = (now - self.t0) as f32;
        let step = (dt * 60.) as f32;
        for o in &mut self.orbs {
            if now < o.born { continue; }
            let a = (((now - o.born) / 0.4) as f32).min(1.);
            o.trail.push((o.x, o.y)); if o.trail.len() > 8 { o.trail.remove(0); }
            o.x += o.vx * step; o.y += o.vy * step; o.vy += 0.012 * step;
            let n = o.trail.len() as f32;
            for (i, &(tx, ty)) in o.trail.iter().enumerate() { draw_circle(tx, ty, o.r * 0.5, col(o.color, i as f32 / n * a * 0.22)); }
            draw_circle(o.x, o.y, o.r * 2.5, col(o.color, a * 0.10));
            draw_circle(o.x, o.y, o.r * 1.6, col(o.color, a * 0.22));
            draw_circle(o.x, o.y, o.r, col(o.color, a));
        }
        let fade_in = (el / 0.8).min(1.);
        let size = (w * 0.07).clamp(28., 64.);
        ui::logo("CHAIN REACTION", w / 2., h / 2. + size * 0.35, size, fade_in, true);
        let total = load_total();
        self.shown += (self.step as f32 / total as f32 - self.shown) * (dt as f32 * 10.).min(1.);
        let ready = self.step >= total && self.shown > 0.99; // the bar has finished filling
        let by = h / 2. + size * 0.35 + 46.;
        if !ready { ui::loading_bar(w / 2., by, (w * 0.5).clamp(180., 360.), self.shown * fade_in); }
        else if el > 1.0 { spaced_c(Face::Mono, "TAP TO START", w / 2., by + 6., 16., 0.3, col(DIM, 0.55 + 0.45 * (el * 2.).sin())); }
        if self.step < total { // work for ~8 ms a frame (at least one step) so the bar keeps moving
            let t = get_time();
            loop { load_step(self.step); self.step += 1; if self.step >= total || get_time() - t > 0.008 { break; } }
        }
        if ready && self.leaving.is_none() && el > 0.3 && (is_mouse_button_pressed(MouseButton::Left) || get_last_key_pressed().is_some()) { self.leaving = Some(now); }
        if let Some(t) = self.leaving {
            let k = (((now - t) / 0.4) as f32).min(1.);
            draw_rectangle(0., 0., w, h, col(BG, k));
            return k >= 1.;
        }
        false
    }
}

// ---- screens ----
impl Setup { fn fresh() -> Self { Setup { modes: [0; 8], order: vec![], rows: 8, cols: 8, custom: false, timed: 0, nuclear: false, nr_t: -10., grid_t: -10. } } }
struct Setup { modes: [u8; 8], order: Vec<usize>, rows: usize, cols: usize, custom: bool, timed: u32, nuclear: bool, nr_t: f64, grid_t: f64 } // timed: 0 off, else seconds per player // modes: 0 off, 1 human, 2 AI, 3 hard AI

#[derive(PartialEq, Clone, Copy)]
enum After { Move, Ability, TurnStart } // what ends the current chain: a move, an ability, or a start-of-round ignite
struct Tgt { ability: Ability, phase: u8, first: Option<(usize, usize)> }

enum Phase {
    Idle,
    Fly { before: Vec<Cell>, ex: Vec<(usize, usize, usize)>, t0: f64 },
    Settle { t0: f64 },
    Elim { p: usize, t0: f64 }, // timed-out player's orbs flash and implode
}
const ELIM: f64 = 0.6;
const AI_THINK: f64 = 0.9; // seconds an AI ability is announced before it fires

struct Play {
    g: Game,
    players: Vec<usize>, // slot index per player (colour)
    ai: Vec<u8>,         // 0 human, 2 AI, 3 hard
    phase: Phase,
    job: Option<Receiver<Option<ai::Action>>>,
    ai_pending: Option<(ai::Action, f64)>, // an AI ability announced on screen, fired at the given time
    ai_ready_at: f64,
    clocks: Vec<f64>, // seconds left per player; empty = untimed
    won_sfx: bool,
    online: Option<OnlineCtx>,
    inbox: VecDeque<Value>,   // remote states waiting for the board to be at rest
    discs: VecDeque<usize>,   // players who left
    remote_final: Option<Value>,
    mine: bool,               // the move being animated is ours: push the result when it settles
    last_move: Option<(usize, usize)>,
    pending_ability: Option<Value>, // sent with the next push so other clients can show the ability
    cmds: Vec<Cmd>,           // network commands for the main loop to send
    elim_push: bool,          // push the result when the current Elim animation ends
    chat: Vec<(String, u32, String, bool)>, // name, colour, text, system
    chat_open: bool, chat_unread: u32, chat_input: String, chat_focus: &'static str, chat_scroll: f32, chat_fs: f32,
    rematch: Value, my_vote: Option<bool>, vote_deadline: f64, left_during: bool,
    toast: (String, f64),
    block: Option<Rect>,      // screen area covered by the chat panel (ignore board clicks there)
    start_clock: f64,
    leave: bool,
    after: After,
    ambient: (u32, f32, f64),          // glow colour, strength, start time
    sandbox: bool,                     // Nuclear Reaction sandbox: meters pegged full, cards can cycle colour
    gain: Option<(usize, i32)>,        // live "+N" for the mover
    gain_commit: Option<(usize, i32, f64)>,
    orbs_before: i32,
    targeting: Option<Tgt>,
    won_at: f64,                     // win card pop-in start; -1 = game not over
    born: f64,                       // first drawn at (grid entrance animation); -1 = not yet
    left_side: Option<(String, u32, f64)>, // "X left the game" side panel: name, colour, shown at
    low: bool,                       // low graphics: skip the elimination animation
    shake: Option<(f64, bool)>,      // screen shake start time, large?
    flashes: Vec<(usize, f64, u32)>, // cell index, start time, colour: ability impact rings
    fx: Vec<Fx>, // abilities with their own web animation
    card_ctr: Vec<(f32, f32)>, // where each player card was drawn last frame (Blackout's bolt runs card to card)
    pops: Vec<(usize, f64, u32)>,    // exploding cells: brightness flash + ripple (as in the web version)
    pings: Vec<(usize, f64)>,        // cells that just received orbs: faint white flash
    seq: i64,
    deadline: f64,
    notice: String,
}

/// Ability visuals ported from the web. kind: 0 Carpet Bomb (row r), 1 Tidal Wave (column c), 2 Airstrike (cell r, c).
/// Kinds 3 Ignite (cell r, c), 4 Ember and 6 Corrode (2x2 from r, c), 5 Infect (cell r, c), 7 Overgrowth (3x3 around r, c),
/// 8 Creep, 9 Pandemic, 10 Undertow, 11 Riptide (these four have no target), 12 Permafrost (cell r, c and its neighbours),
/// 13 Absolute Zero, 14 Ice Wall, 15 Static Field (no target), 16 Phantom Step (destination r, c; pairs = source -> destination),
/// 17 its source cell flash, 18 Swap (pairs = the two cells), 19 Void Rift (2x2 from r, c; `cells` are the boosted ones), 20 Encircle,
/// 21 Detonation Wave, 22 Decay (flashes spread by distance from r, c), 23 Blackout (r = the player hit, c = the player who used it). `cells` are the ones that emit particles,
/// `flashes` the cells that flash (with their delay in seconds) for kinds 7-11, `pairs` the Undertow drains; `seed` makes the
/// sparks, drips and spores random but repeatable.
#[derive(Default)]
struct Fx { kind: u8, t0: f64, color: u32, r: usize, c: usize, cells: Vec<(usize, usize)>, seed: u64, flashes: Vec<(usize, usize, f32)>, pairs: Vec<((usize, usize), (usize, usize))> }

thread_local! { static LAST_HINT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }

fn rnd(seed: u64, i: u64) -> f32 {
    let mut z = seed.wrapping_add(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn ease_out(t: f32) -> f32 { 1. - (1. - t.clamp(0., 1.)).powi(2) }

/// Axis-aligned line clipped to (x0, y0, x1, y1), like the web's canvas edge.
fn clip_line(b: (f32, f32, f32, f32), x1: f32, y1: f32, x2: f32, y2: f32, th: f32, c: Color) {
    if x1.max(x2) < b.0 || x1.min(x2) > b.2 || y1.max(y2) < b.1 || y1.min(y2) > b.3 { return; }
    draw_line(x1.clamp(b.0, b.2), y1.clamp(b.1, b.3), x2.clamp(b.0, b.2), y2.clamp(b.1, b.3), th, c);
}

impl Fx {
    /// Blackout: how dark the hit player's card is (the web's `brightness` keyframes: 0.2, 0.05 at 40 %, back to 1 over 0.6 s).
    fn card_dark(&self, i: usize, now: f64) -> Option<f32> {
        let t = (now - self.t0) as f32 / 0.6;
        if self.kind != 23 || i != self.r || !(0. ..1.).contains(&t) { return None; }
        let b = if t < 0.4 { 0.2 + (0.05 - 0.2) * ease_out(t / 0.4) } else { 0.05 + (1. - 0.05) * ease_out((t - 0.4) / 0.6) };
        Some(1. - b)
    }
    /// Blackout: the darkness that sweeps over the game screen (0, 65 % at 25 %, 45 % at 60 %, 0 over 0.7 s).
    fn overlay_alpha(&self, now: f64) -> f32 {
        let t = (now - self.t0) as f32 / 0.7;
        if self.kind != 23 || !(0. ..1.).contains(&t) { return 0.; }
        if t < 0.25 { 0.65 * ease_out(t / 0.25) } else if t < 0.6 { 0.65 + (0.45 - 0.65) * ease_out((t - 0.25) / 0.35) } else { 0.45 * (1. - ease_out((t - 0.6) / 0.4)) }
    }
    /// Cells the single-cell flashes touch, with their start delay in seconds (the web's nrFlashCell delays).
    fn flash_cells(&self) -> Vec<(usize, usize, f32)> {
        match self.kind {
            3 | 5 => vec![(self.r, self.c, 0.)],
            4 | 6 => (0..4).map(|k| (self.r + k / 2, self.c + k % 2, (k / 2 + k % 2) as f32 * if self.kind == 4 { 0.06 } else { 0.04 })).collect(),
            7..=23 => self.flashes.clone(),
            _ => vec![],
        }
    }
    /// The web keyframes (nr-ignite-mark, nr-ember-mark, nr-infect-mark, nr-corrode) for cell (r, c): colour, background alpha,
    /// scale and whether the 2 px outline is still showing (it flips off halfway).
    fn flash(&self, r: usize, c: usize, now: f64) -> Option<(u32, f32, f32, bool)> {
        let delay = self.flash_cells().into_iter().find(|f| (f.0, f.1) == (r, c))?.2;
        let dur = match self.kind { 8 | 10 | 16 | 18 => 0.45, 12 => 0.6, 13 => 0.7, 17 => 0.4, 20 | 22 => 0.55, _ => 0.5 };
        let t = (now - self.t0) as f32 - delay;
        if !(0. ..dur).contains(&t) { return None; }
        let (t, e, lerp) = (t / dur, ease_out as fn(f32) -> f32, |a: f32, b: f32, k: f32| a + (b - a) * k);
        Some(match self.kind {
            3 => (0xff6633, if t < 0.5 { lerp(0.65, 0.35, e(t / 0.5)) } else { lerp(0.35, 0., e((t - 0.5) / 0.5)) }, lerp(1.1, 1., e(t)), false),
            4 => (0xff6633, lerp(0.35, 0., e(t)), 1., t < 0.5),
            5 => (0xaaff33, lerp(0.3, 0., e(t)), 1., t < 0.5),
            6 => (0xaaff33, lerp(0.55, 0., e(t)), lerp(0.92, 1., e(t)), false),
            7 => (0x1fd97a, lerp(0.5, 0., e(t)), lerp(1.1, 1., e(t)), false),
            8 => (0x1fd97a, lerp(0.6, 0., e(t)), 1., false),
            9 => (0x1fd97a, lerp(0.4, 0., e(t)), 1., false),
            10 => (0x2a7fff, lerp(0.5, 0., e(t)), lerp(0.9, 1., e(t)), false),
            11 => (0x2a7fff, lerp(0.6, 0., e(t)), lerp(1.06, 1., e(t)), false),
            12 => (0x00ddff, if t < 0.6 { lerp(0.65, 0.25, e(t / 0.6)) } else { lerp(0.25, 0., e((t - 0.6) / 0.4)) }, lerp(1.05, 1., e(t)), false),
            13 => (0x00b4ff, lerp(0.6, 0., e(t)), 1., false),
            14 => (0x00ddff, lerp(0.3, 0., e(t)), 1., t < 0.5),
            15 => (0xffcc00, lerp(0.3, 0., e(t)), 1., t < 0.5),
            16 => (0xcc44ff, lerp(0.7, 0., e(t)), lerp(0.7, 1., e(t)), false),
            17 => (0xcc44ff, lerp(0., 0.2, e(t)), 1., false),
            18 => (0xcc44ff, lerp(0.55, 0., e(t)), lerp(1.08, 1., e(t)), false),
            19 if self.cells.contains(&(r, c)) => (0xcc44ff, lerp(0.45, 0., e(t)), lerp(1.1, 1., e(t)), false),
            19 => (0xcc44ff, lerp(0.6, 0., e(t)), lerp(0.85, 1., e(t)), false),
            20 => (0xff6633, lerp(0.6, 0., e(t)), lerp(1.12, 1., e(t)), false),
            21 => (0xff3355, lerp(0.6, 0., e(t)), lerp(1.08, 1., e(t)), false),
            _ => (0xaaff33, lerp(0.5, 0., e(t)), 1., false),
        })
    }
    /// The cell background flash (web .nr-row-flash, .nr-col-flash, .nr-airstrike-target): colour and alpha for cell (r, c), if any.
    fn tint(&self, r: usize, c: usize, now: f64) -> Option<(u32, f32)> {
        let age = (now - self.t0) as f32;
        if self.kind >= 3 { return self.flash(r, c, now).map(|f| (f.0, f.1)); }
        if self.kind < 2 {
            let (hit, i, hex) = if self.kind == 0 { (r == self.r, c, 0xff3355) } else { (c == self.c, r, 0x2a7fff) };
            let t = (age - i as f32 * 0.03) / 0.55; // each cell starts 30 ms after the last
            return if hit && (0. ..1.).contains(&t) { Some((hex, 0.55 * (1. - ease_out(t)))) } else { None };
        }
        let t = age / 0.6;
        if (r, c) != (self.r, self.c) || !(0. ..1.).contains(&t) { return None; }
        Some((0xff3355, if t < 0.6 { 0.4 - 0.3 * ease_out(t / 0.6) } else { 0.1 * (1. - ease_out((t - 0.6) / 0.4)) }))
    }

    /// Canvas overlay (web nrCanvasAnim) and the Airstrike outline. `lines` is off in low graphics, where the web skips the canvas.
    fn draw(&self, now: f64, board: Rect, cs: f32, lines: bool, cards: &[(f32, f32)]) {
        let age = (now - self.t0) as f32;
        let big = (cs / 68.).max(1.);
        let b = (board.x - 8., board.y - 8., board.x + board.w + 8., board.y + board.h + 8.); // the web canvas covers the grid container
        let pc = |a: f32| col(self.color, a.clamp(0., 1.));
        let (cx, cy) = (board.x + (self.c as f32 + 0.5) * cs, board.y + (self.r as f32 + 0.5) * cs);
        if matches!(self.kind, 4 | 5 | 14 | 15) { // CSS outline: 2 px just inside the cell edge, for the first half of the flash
            let (rows, cols) = ((board.h / cs).round() as usize, (board.w / cs).round() as usize);
            for (r2, c2, _) in self.flash_cells() {
                if r2 >= rows || c2 >= cols { continue; }
                if let Some((hex, _, _, true)) = self.flash(r2, c2, now) { rrect_lines(board.x + c2 as f32 * cs + 2., board.y + r2 as f32 * cs + 2., cs - 4., cs - 4., 5., 2., col(hex, 1.)); }
            }
        }
        match self.kind {
            0 if lines => {
                let p = age / 0.48;
                if p >= 1. { return; }
                let (x0, x1) = (board.x, board.x + board.w);
                let sx = x0 + (x1 - x0) * (p * 1.6).min(1.);
                let a = (1. - p * 1.1).max(0.);
                draw_line(x0, cy, sx, cy, 2.5 * big, pc(a));
                draw_line((sx - cs * 0.6).max(x0), cy, sx, cy, 4. * big, pc(a * 1.4)); // bright leading tip
            }
            1 if lines => {
                let p = age / 0.55;
                if p >= 1. { return; }
                let (w, a) = (b.2 - b.0, (1. - p * 1.1).max(0.));
                for i in 0..3 {
                    let p2 = (p - i as f32 * 0.12).max(0.);
                    for x in [cx - w * p2 * 0.9, cx + w * p2 * 0.9] {
                        if x >= b.0 && x <= b.2 { draw_line(x, b.1, x, b.3, (2. - i as f32 * 0.5) * big, pc(a * (1. - i as f32 * 0.28))); }
                    }
                }
            }
            2 => {
                let t = age / 0.6; // CSS outline: 2 px red, offset -2 -> 6 over the first 60 %, then back towards 0 and gone halfway
                if t < 0.8 {
                    let off = if t < 0.6 { -2. + 8. * ease_out(t / 0.6) } else { 6. * (1. - ease_out((t - 0.6) / 0.4)) };
                    let d = off + 1.;
                    let (gx, gy, gs) = (cx - cs / 2. + 1., cy - cs / 2. + 1., cs - 2.);
                    rrect_lines(gx - d, gy - d, gs + 2. * d, gs + 2. * d, 5. + d.max(0.), 2., col(0xff3355, 1.));
                }
                let p = age / 0.55;
                if !lines || p >= 1. { return; }
                let (w, a) = (cs, (1. - p * 1.1).max(0.));
                let (arm, gap, tk) = (w * (2.8 - p * 2.3), w * 0.22, w * 0.35);
                for (x1, y1, x2, y2) in [(cx - arm - gap, cy, cx - gap, cy), (cx + gap, cy, cx + arm + gap, cy), (cx, cy - arm - gap, cx, cy - gap), (cx, cy + gap, cx, cy + arm + gap)] {
                    clip_line(b, x1, y1, x2, y2, 2.5 * big, pc(a));
                }
                for (kx, ky, sx, sy) in [(cx - gap, cy - gap, -1., -1.), (cx + gap, cy - gap, 1., -1.), (cx - gap, cy + gap, -1., 1.), (cx + gap, cy + gap, 1., 1.)] {
                    clip_line(b, kx, ky - sy * tk * 0.5, kx, ky, 2. * big, pc(a));
                    clip_line(b, kx, ky, kx + sx * tk * 0.5, ky, 2. * big, pc(a));
                }
                if p > 0.5 {
                    let rp = (p - 0.5) / 0.5;
                    let rad = w * 0.4 + w * 1.2 * rp;
                    let pt = |k: usize| { let an = k as f32 / 48. * std::f32::consts::TAU; (cx + rad * an.cos(), cy + rad * an.sin()) };
                    for k in 0..48 {
                        let ((x1, y1), (x2, y2)) = (pt(k), pt(k + 1));
                        if [x1, x2].iter().all(|x| *x >= b.0 && *x <= b.2) && [y1, y2].iter().all(|y| *y >= b.1 && *y <= b.3) { draw_line(x1, y1, x2, y2, 2.5 * big, pc(a * (1. - rp))); }
                    }
                }
            }
            3 if lines => { // sparks fly up from the cell and fall back
                let p = age / 0.5;
                if p >= 1. { return; }
                for i in 0..10u64 {
                    let (x0, vx, vy, r) = (cx + (rnd(self.seed, i * 4) - 0.5) * cs * 0.4, (rnd(self.seed, i * 4 + 1) - 0.5) * 22. * big, -(28. + rnd(self.seed, i * 4 + 2) * 30.) * big, (2. + rnd(self.seed, i * 4 + 3) * 1.5) * big);
                    draw_circle(x0 + vx * age, cy + vy * age + 60. * big * age * age, r * (1. - p * 0.6), pc((1. - p * 1.2).max(0.)));
                }
            }
            4 if lines => { // four flames rise from each of your cells
                let p = age / 0.55;
                if p >= 1. { return; }
                for &(r2, c2) in &self.cells {
                    let (x, y) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    for i in 0..4 {
                        let phase = (age * 2. + i as f32 * 0.4) % 1.;
                        draw_circle(x + (i as f32 - 1.5) * cs * 0.18, y - cs * 0.3 - phase * cs * 0.7, (1. - phase) * 3.5 * big, pc((1. - phase) * (1. - p * 1.1)));
                    }
                }
            }
            5 if lines => { // a dashed ring that pulses, with four dots circling it
                let p = age / 0.55;
                if p >= 1. { return; }
                let tau = std::f32::consts::TAU;
                let (r, a) = (cs * (0.35 + (p * std::f32::consts::PI * 3.).sin() * 0.15), (1. - p * 1.1).max(0.));
                let n = (tau * r / (6. * big)).floor().max(1.) as usize; // dashes: 3 on, 3 off
                for k in 0..n {
                    let (a0, a1) = (k as f32 * 6. * big / r, (k as f32 * 6. + 3.) * big / r);
                    draw_line(cx + r * a0.cos(), cy + r * a0.sin(), cx + r * a1.cos(), cy + r * a1.sin(), 1.8 * big, pc(a));
                }
                for i in 0..4 { let an = i as f32 / 4. * tau + p * tau; draw_circle(cx + an.cos() * r, cy + an.sin() * r, 2. * big, pc(a)); }
            }
            6 if lines => { // three drips fall from each enemy cell, with a little tail
                if age >= 0.65 { return; }
                for (j, &(r2, c2)) in self.cells.iter().enumerate() {
                    let (x0, y0) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    let (dr, dc) = ((r2 - self.r) as f32, (c2 - self.c) as f32);
                    for i in 0..3u64 {
                        let k = (j as u64 * 3 + i) * 3;
                        let (x, speed, r) = (x0 + (rnd(self.seed, k) - 0.5) * cs * 0.5, (45. + rnd(self.seed, k + 1) * 35.) * big, (2. + rnd(self.seed, k + 2) * 1.5) * big);
                        let lt = age - (i as f32 * 0.08 + dr * 0.06 + dc * 0.06);
                        if lt <= 0. { continue; }
                        let lp = (lt / 0.55).min(1.);
                        let (y, a, rad) = (y0 + speed * lt + 60. * big * lt * lt, (1. - lp * 1.1).max(0.), r * (1. + lp * 0.4));
                        draw_circle(x, y, rad, pc(a));
                        draw_triangle(vec2(x - rad * 0.5, y - rad), vec2(x + rad * 0.5, y - rad), vec2(x, y - rad * 3.5), pc(a));
                    }
                }
            }
            7 if lines => { // eight spores burst out of each of your cells in the area
                let p = age / 0.55;
                if p >= 1. { return; }
                for (j, &(r2, c2)) in self.cells.iter().enumerate() {
                    let (x0, y0) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    for i in 0..8u64 {
                        let k = (j as u64 * 8 + i) * 3;
                        let (an, sp, r) = (i as f32 / 8. * std::f32::consts::TAU + rnd(self.seed, k) * 0.4, (30. + rnd(self.seed, k + 1) * 25.) * big, (2. + rnd(self.seed, k + 2) * 1.5) * big);
                        draw_circle(x0 + an.cos() * sp * age, y0 + an.sin() * sp * age, r * (1. - p * 0.5), pc((1. - p * 1.3).max(0.)));
                    }
                }
            }
            9 if lines => { // seven dots burst out of each of your cells
                let p = age / 0.7;
                if p >= 1. { return; }
                for (j, &(r2, c2)) in self.cells.iter().enumerate() {
                    let (x0, y0) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    for i in 0..7u64 {
                        let k = (j as u64 * 7 + i) * 2;
                        let (an, sp, r) = (i as f32 / 7. * std::f32::consts::TAU, (38. + rnd(self.seed, k) * 28.) * big, (2.5 + rnd(self.seed, k + 1)) * big);
                        draw_circle(x0 + an.cos() * sp * age, y0 + an.sin() * sp * age, r * (1. - p * 0.5), pc((1. - p * 1.2).max(0.)));
                    }
                }
            }
            10 if lines => { // a dashed arc from each drained cell to the cell that takes the orb, with a dot travelling along it
                let p = age / 0.52;
                if p >= 1. { return; }
                let mid = |(r2, c2): (usize, usize)| (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                for &(from, to) in &self.pairs {
                    let ((sx, sy), (dx, dy)) = (mid(from), mid(to));
                    let (qx, qy) = ((sx + dx) / 2. + (dy - sy) * 0.35, (sy + dy) / 2. - (dx - sx) * 0.35);
                    let at = |t: f32| ((1. - t) * (1. - t) * sx + 2. * (1. - t) * t * qx + t * t * dx, (1. - t) * (1. - t) * sy + 2. * (1. - t) * t * qy + t * t * dy);
                    let (mut d, mut prev) = (0f32, (sx, sy));
                    for k in 1..=32 {
                        let q = at(k as f32 / 32.);
                        let len = (q.0 - prev.0).hypot(q.1 - prev.1);
                        if ((d / (4. * big)) as i32) % 2 == 0 { draw_line(prev.0, prev.1, q.0, q.1, 1.5 * big, pc((0.45 - p * 0.45).max(0.))); } // dashes: 4 on, 4 off
                        d += len; prev = q;
                    }
                    let (bx, by) = at((p * 1.4).min(1.));
                    draw_circle(bx, by, 3.5 * big, pc((1. - p * 1.1).max(0.)));
                }
            }
            11 if lines => { // three wave lines sweep in from each edge
                let p = age / 0.6;
                if p >= 1. { return; }
                let (w, h) = (b.2 - b.0, b.3 - b.1);
                for i in 0..3 {
                    let off = (p - i as f32 * 0.12) * 1.3;
                    if off <= 0. { continue; }
                    let a = pc(((1. - off) * 0.7).max(0.));
                    let (ty, lx) = (h * off * 0.5, w * off * 0.5);
                    draw_line(b.0, b.1 + ty, b.2, b.1 + ty, 1.8 * big, a);
                    draw_line(b.0, b.3 - ty, b.2, b.3 - ty, 1.8 * big, a);
                    draw_line(b.0 + lx, b.1, b.0 + lx, b.3, 1.8 * big, a);
                    draw_line(b.2 - lx, b.1, b.2 - lx, b.3, 1.8 * big, a);
                }
            }
            12 if lines => { // eight ice shards and a ring grow out of the target
                let p = age / 0.5;
                if p >= 1. { return; }
                let a = pc((1. - p * 1.1).max(0.));
                for i in 0..8 {
                    let (an, len) = (i as f32 / 8. * std::f32::consts::TAU, cs * 0.7 * p);
                    draw_line(cx, cy, cx + an.cos() * len, cy + an.sin() * len, (if i % 2 == 0 { 1.8 } else { 1. }) * big, a);
                }
                draw_circle_lines(cx, cy, cs * 0.55 * p, 1.2 * big, a);
            }
            13 if lines => { // sixteen spikes burst from the middle of the board
                let p = age / 0.7;
                if p >= 1. { return; }
                let (w, h) = (b.2 - b.0, b.3 - b.1);
                let (mx, my) = ((b.0 + b.2) / 2., (b.1 + b.3) / 2.);
                let (max_len, a) = (w.max(h) * 0.7 * p, pc((1. - p * 1.1).max(0.)));
                for i in 0..16 {
                    let an = i as f32 / 16. * std::f32::consts::TAU;
                    let len = max_len * (0.7 + 0.3 * if i % 2 == 0 { 1. } else { 0.65 });
                    draw_line(mx, my, mx + an.cos() * len, my + an.sin() * len, (if i % 2 == 0 { 2. } else { 1. }) * (1. - p * 0.6) * big, a);
                    if i % 2 == 0 { // a small cross-bar at 60 % of the spike
                        let (bx, by, bl) = (mx + an.cos() * len * 0.6, my + an.sin() * len * 0.6, len * 0.12);
                        draw_line(bx - an.sin() * bl, by + an.cos() * bl, bx + an.sin() * bl, by - an.cos() * bl, big, a);
                    }
                }
                draw_circle_lines(mx, my, w.max(h) * 0.06 * (1. + p), 1.5 * big, a);
            }
            14 if lines => { // a hexagon grows around each of your cells
                let p = age / 0.55;
                if p >= 1. { return; }
                let a = pc((p * std::f32::consts::PI).sin().max(0.) * 0.8);
                for &(r2, c2, _) in &self.flashes {
                    let (x, y, rad) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs, cs * (0.5 + p * 0.4));
                    let pt = |i: usize| { let an = i as f32 / 6. * std::f32::consts::TAU - std::f32::consts::PI / 6.; (x + an.cos() * rad, y + an.sin() * rad) };
                    for i in 0..6 { let ((x1, y1), (x2, y2)) = (pt(i), pt(i + 1)); draw_line(x1, y1, x2, y2, 1.5 * big, a); }
                }
            }
            15 if lines => { // electric arcs flicker between neighbouring cells of yours
                let p = age / 0.5;
                if p >= 1. { return; }
                let a = pc((p * std::f32::consts::PI).sin().max(0.) * 0.85);
                for (k, &(from, to)) in self.pairs.iter().enumerate() {
                    let mid = |(r2, c2): (usize, usize)| (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    let ((ax, ay), (bx, by)) = (mid(from), mid(to));
                    let jitter = (rnd(self.seed, k as u64) * 6. - 3.) * big;
                    let (qx, qy) = ((ax + bx) / 2. + jitter * (age * 1000. * 0.03).sin(), (ay + by) / 2. + jitter * (age * 1000. * 0.03).cos());
                    let at = |t: f32| ((1. - t) * (1. - t) * ax + 2. * (1. - t) * t * qx + t * t * bx, (1. - t) * (1. - t) * ay + 2. * (1. - t) * t * qy + t * t * by);
                    let mut prev = (ax, ay);
                    for i in 1..=12 { let q = at(i as f32 / 12.); draw_line(prev.0, prev.1, q.0, q.1, 1.2 * big, a); prev = q; }
                }
            }
            16 if lines => { // a ghost orb glides from the source to the destination, leaving a trail of 24 rings
                let mid = |(r2, c2): (usize, usize)| (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                let ((sx, sy), (dx, dy)) = (mid(self.pairs[0].0), mid(self.pairs[0].1));
                if age < 0.4 {
                    let p = (age / 0.28).min(1.);
                    let ease = p * p * (3. - 2. * p); // CSS ease-in-out
                    let (gx, gy, o) = (sx + (dx - sx) * ease, sy + (dy - sy) * ease, 1. - ease);
                    draw_circle(gx, gy, cs * 0.225, pc(0x55 as f32 / 255. * o));
                    draw_circle_lines(gx, gy, cs * 0.225, 1.5 * big, pc(o));
                }
                let p = age / 0.48;
                if p < 1. {
                    for i in 0..24 {
                        let t = i as f32 / 23.;
                        if p < t * 0.6 { continue; }
                        let lp = ((p - t * 0.6) / 0.4).min(1.);
                        draw_circle_lines(sx + (dx - sx) * t, sy + (dy - sy) * t, cs * 0.22 * (1. - t * 0.4) * (1. - lp * 0.5), 1.5 * big, pc(((1. - t * 0.65) * (1. - lp * 1.2)).max(0.)));
                    }
                }
            }
            18 if lines => { // two trails of 24 rings cross each other on curved paths
                let p = age / 0.5;
                if p >= 1. { return; }
                let mid = |(r2, c2): (usize, usize)| (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                let ((ax0, ay0), (bx0, by0)) = (mid(self.pairs[0].0), mid(self.pairs[0].1));
                for i in 0..24 {
                    let t = i as f32 / 23.;
                    if p < t * 0.6 { continue; }
                    let lp = ((p - t * 0.6) / 0.4).min(1.);
                    let ease = if t < 0.5 { 2. * t * t } else { -1. + (4. - 2. * t) * t };
                    let bend = (t * std::f32::consts::PI).sin() * 0.4;
                    let (ax, ay) = (ax0 + (bx0 - ax0) * ease + (by0 - ay0) * bend, ay0 + (by0 - ay0) * ease - (bx0 - ax0) * bend);
                    let (bx, by) = (bx0 + (ax0 - bx0) * ease - (ay0 - by0) * bend, by0 + (ay0 - by0) * ease + (ax0 - bx0) * bend);
                    let (a, r) = (((1. - t * 0.5) * (1. - lp * 1.2)).max(0.), cs * 0.2 * (1. - t * 0.3) * (1. - lp * 0.5));
                    draw_circle_lines(ax, ay, r, 1.5 * big, pc(a));
                    draw_circle_lines(bx, by, r, 1.5 * big, pc(a * 0.75));
                }
            }
            19 if lines => { // 28 particles spiral inward to the middle of the 2x2
                let p = age / 0.6;
                if p >= 1. { return; }
                let (vx, vy) = (board.x + (self.c as f32 + 1.) * cs, board.y + (self.r as f32 + 1.) * cs);
                for i in 0..28u64 {
                    let (an, spin, r) = (i as f32 / 28. * std::f32::consts::TAU, 2.5 + rnd(self.seed, i * 2) * 1.5, 2. + rnd(self.seed, i * 2 + 1) * 1.5);
                    let (cur, dist) = (an + age * spin, (1. - p * p) * 60. * big);
                    draw_circle(vx + cur.cos() * dist, vy + cur.sin() * dist, r * big * (1. - p * 0.6), pc((1. - p * 1.1).max(0.)));
                }
            }
            20 if lines => { // a fire ring closes in on each enemy cell with three or more of your cells around it
                let p = age / 0.65;
                if p >= 1. { return; }
                let tau = std::f32::consts::TAU;
                for &(r2, c2) in &self.cells {
                    let (x, y) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    let radius = cs * 1.4 - (cs * 1.4 - cs * 0.3) * p;
                    let a = if p < 0.8 { 1. } else { (1. - (p - 0.8) * 5.).max(0.) };
                    let sweep = (p * 1.4).min(1.) * tau;
                    let start = -std::f32::consts::FRAC_PI_2;
                    let n = ((sweep / tau) * 48.).ceil().max(1.) as usize;
                    for k in 0..n {
                        let (a0, a1) = (start + sweep * k as f32 / n as f32, start + sweep * (k + 1) as f32 / n as f32);
                        draw_line(x + radius * a0.cos(), y + radius * a0.sin(), x + radius * a1.cos(), y + radius * a1.sin(), (2.5 - p * 1.5) * big, pc(a));
                    }
                    draw_circle(x + radius * (start + sweep).cos(), y + radius * (start + sweep).sin(), 3. * big, pc(a * 0.9)); // ember at the arc's tip
                }
            }
            21 if lines => { // a double shockwave ring expands from each enemy cell one orb from exploding
                let p = age / 0.5;
                if p >= 1. { return; }
                let (radius, a) = (cs * 1.1 * p, (1. - p * 1.3).max(0.));
                for &(r2, c2) in &self.cells {
                    let (x, y) = (board.x + (c2 as f32 + 0.5) * cs, board.y + (r2 as f32 + 0.5) * cs);
                    draw_circle_lines(x, y, radius, 2.5 * (1. - p * 0.7) * big, pc(a));
                    draw_circle_lines(x, y, radius * 0.6, 1.5 * big, pc(a * 0.5));
                }
            }
            23 if lines => { // a jagged lightning bolt from your card to the card you hit, only in the first fifth of a second
                let p = age / 0.4;
                let (Some(&(sx, sy)), Some(&(dx, dy))) = (cards.get(self.c), cards.get(self.r)) else { return };
                if p > 0.5 { return; }
                let a = (1. - p * 2.5).max(0.);
                let mut pts = vec![(sx, sy)];
                for i in 1..8u64 { let t = i as f32 / 8.; pts.push((sx + (dx - sx) * t + (rnd(self.seed, i * 2) - 0.5) * 40. * big, sy + (dy - sy) * t + (rnd(self.seed, i * 2 + 1) - 0.5) * 40. * big)); }
                pts.push((dx, dy));
                for (w, c) in [(7., pc(a * 0.25)), (2.5, pc(a)), (1., Color::new(1., 1., 1., a * 0.6))] { // glow, bolt, white core
                    for q in pts.windows(2) { draw_line(q[0].0, q[0].1, q[1].0, q[1].1, w * big, c); }
                }
            }
            _ => {}
        }
    }
}

struct OnlineCtx { me: usize, uid: String, host: bool, names: Vec<String> }

impl Play {
    fn new(s: &Setup) -> Self {
        let mut g = Game::new(s.rows, s.cols, s.order.len());
        if s.nuclear { g.enable_nr(s.order.clone()); } // character = colour slot
        Play {
            g,
            players: s.order.clone(),
            ai: s.order.iter().map(|&i| s.modes[i]).map(|m| if m >= 2 { m } else { 0 }).collect(),
            phase: Phase::Idle, job: None, ai_ready_at: 0., ai_pending: None, won_sfx: false,
            online: None, inbox: VecDeque::new(), discs: VecDeque::new(), remote_final: None, mine: false,
            last_move: None, pending_ability: None, cmds: vec![], seq: 0, deadline: 0., notice: String::new(),
            elim_push: false, chat: vec![], chat_open: false, chat_unread: 0, chat_input: String::new(), chat_focus: "", chat_scroll: 0., chat_fs: 11.,
            rematch: Value::Null, my_vote: None, vote_deadline: 0., left_during: false, toast: (String::new(), 0.), block: None, start_clock: 0., leave: false, after: After::Move, ambient: (0, 0., -10.), sandbox: false, gain: None, gain_commit: None, orbs_before: 0, targeting: None, flashes: vec![], fx: vec![], card_ctr: vec![], won_at: -1., born: -1., left_side: None, low: false, shake: None, pops: vec![], pings: vec![],
            clocks: if s.timed > 0 { vec![s.timed as f64; s.order.len()] } else { vec![] },
        }
    }
    fn new_online(room: &Value, me: usize, uid: &str, host: bool, now: f64) -> Self {
        let cfg = &room["config"];
        let (rows, cols) = (cfg["rows"].as_u64().unwrap_or(8) as usize, cfg["cols"].as_u64().unwrap_or(8) as usize);
        let colors: Vec<usize> = net::items(&cfg["playerColors"]).iter().enumerate()
            .map(|(i, c)| PALETTE.iter().position(|p| Some(*p) == c.as_str()).unwrap_or(i)).collect();
        let n = net::items(&room["state"]["orbCount"]).len().max(colors.len()).max(2);
        let names: Vec<String> = (0..n).map(|i| net::items(&cfg["playerNames"]).get(i).and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| NAMES[i % 8].to_string())).collect();
        let mut g = Game::new(rows, cols, n);
        if cfg["nuclearMode"] == true {
            g.enable_nr((0..n).map(|i| colors.get(i).copied().unwrap_or(i)).collect());
        }
        load_into(&mut g, &room["state"]);
        let start_clock = cfg["timedSeconds"].as_f64().unwrap_or(60.);
        let clocks = if cfg["timedMode"] == true {
            timers_from(&room["state"]).unwrap_or_else(|| vec![cfg["timedSeconds"].as_f64().unwrap_or(60.); n])
        } else { vec![] };
        let chat = names.iter().map(|nm| (String::new(), 0xffffff, format!("{nm} joined the game."), true)).collect();
        Play {
            g, players: (0..n).map(|i| colors.get(i).copied().unwrap_or(i)).collect(), ai: vec![0; n],
            phase: Phase::Idle, job: None, ai_ready_at: 0., ai_pending: None, clocks, won_sfx: false,
            online: Some(OnlineCtx { me, uid: uid.to_string(), host, names }),
            inbox: VecDeque::new(), discs: VecDeque::new(), remote_final: None, mine: false,
            last_move: None, pending_ability: None, cmds: vec![], seq: room["state"]["moveSeq"].as_i64().unwrap_or(1),
            deadline: deadline_from(&room["state"], now), notice: String::new(),
            elim_push: false, chat, chat_open: false, chat_unread: 0, chat_input: String::new(), chat_focus: "", chat_scroll: 0., chat_fs: 11.,
            rematch: Value::Null, my_vote: None, vote_deadline: 0., left_during: false, toast: (String::new(), 0.), block: None, start_clock, leave: false, after: After::Move, ambient: (0, 0., -10.), sandbox: false, gain: None, gain_commit: None, orbs_before: 0, targeting: None, flashes: vec![], fx: vec![], card_ctr: vec![], won_at: -1., born: -1., left_side: None, low: false, shake: None, pops: vec![], pings: vec![],
        }
    }
    fn color(&self, p: usize) -> u32 { COLORS[self.players[p]] }
    fn my_turn(&self) -> bool { self.online.as_ref().map_or(true, |o| o.me == self.g.current) }
    fn push_state(&mut self, mv: Option<(usize, usize)>) {
        let ability = self.pending_ability.take();
        if let Some(o) = &self.online {
            self.seq += 1;
            self.cmds.push(Cmd::Push(serialize(&self.g, self.seq, &o.uid, mv, &self.clocks, ability.as_ref())));
        }
    }
    fn load_state(&mut self, d: &Value) {
        load_into(&mut self.g, d);
        if !self.clocks.is_empty() { if let Some(t) = timers_from(d) { if t.len() == self.clocks.len() { self.clocks = t; } } }
    }
    fn say(&mut self, text: String) { self.chat.push((String::new(), 0xffffff, text, true)); self.chat_scroll = 0.; if !self.chat_open { self.chat_unread += 1; } }
    fn toggle_chat(&mut self) {
        self.chat_open = !self.chat_open;
        if self.chat_open { self.chat_unread = 0; self.chat_scroll = 0.; }
        self.chat_focus = if self.chat_open { "chat" } else { "" };
    }
    /// The web's rematch overlay is up: we proposed or accepted and wait, or someone else proposed and we must answer.
    fn rematch_ui(&self) -> bool {
        self.online.is_some() && self.g.over && !self.left_during && (self.my_vote == Some(true)
            || (self.my_vote.is_none() && !self.rematch.is_null() && net::items(&self.rematch).iter().any(|x| x == "yes")))
    }

    // ---- rematch ----
    fn vote(&mut self, yes: bool) {
        if let Some(o) = &self.online { self.my_vote = Some(yes); self.cmds.push(Cmd::Vote { idx: o.me, yes }); }
    }
    fn on_rematch(&mut self, v: Value, now: f64) {
        let n = self.players.len();
        let votes: Vec<Value> = net::items(&v);
        let count = votes.iter().filter(|x| !x.is_null()).count();
        if let Some(i) = votes.iter().position(|x| x == "no") {
            let name = self.online.as_ref().map_or(String::new(), |o| o.names.get(i).cloned().unwrap_or_default());
            self.toast = (format!("{name} declined the rematch."), now + 3.5);
            self.cmds.push(Cmd::ClearRematch);
            self.rematch = Value::Null; self.my_vote = None; self.vote_deadline = 0.;
        } else if count >= n && count > 0 {
            self.cmds.push(Cmd::ClearRematch);
            self.rematch = Value::Null; self.my_vote = None; self.vote_deadline = 0.;
            if self.online.as_ref().map_or(false, |o| o.host) && self.g.over { self.do_rematch(now); }
        } else {
            if v.is_null() { self.my_vote = None; }
            else if self.vote_deadline == 0. { self.vote_deadline = now + 10.; }
            self.rematch = v;
        }
    }
    fn reset_board(&mut self, now: f64) {
        let (rows, cols, n) = (self.g.rows, self.g.cols, self.players.len());
        let chars = self.g.nr.as_ref().map(|nr| nr.chars.clone());
        self.g = Game::new(rows, cols, n);
        if let Some(c) = chars { self.g.enable_nr(c); }
        self.phase = Phase::Idle; self.won_sfx = false; self.inbox.clear(); self.discs.clear(); self.remote_final = None;
        self.mine = false; self.deadline = now + TURN_SECS; self.vote_deadline = 0.; self.my_vote = None; self.rematch = Value::Null;
        self.notice.clear();
    }
    fn do_rematch(&mut self, now: f64) { // host only
        let secs = self.clocks.first().map(|_| 0.).is_some();
        let _ = secs;
        self.reset_board(now);
        if !self.clocks.is_empty() { let full = self.start_clock; self.clocks = vec![full; self.players.len()]; }
        self.seq += 1;
        if let Some(o) = &self.online {
            let mut st = serialize(&self.g, self.seq, &o.uid, None, &self.clocks, None);
            st["rematch"] = Value::Bool(true);
            self.cmds.push(Cmd::Push(st));
        }
    }
    fn apply_rematch(&mut self, d: &Value, now: f64) { // guests
        self.reset_board(now);
        self.seq = self.seq.max(d["moveSeq"].as_i64().unwrap_or(0));
        self.load_state(d);
        self.deadline = deadline_from(d, now);
    }

    fn start_wave(&mut self, now: f64, sfx: &mut Sfx) {
        let before = self.g.grid.clone();
        match self.g.step() {
            Some(ex) => {
                sfx.explode();
                for &(r, c, o) in &ex {
                    self.pops.push((r * self.g.cols + c, now, COLORS[self.players[o.min(self.players.len() - 1)]]));
                    for (nr_, nc_) in neighbors(self.g.rows, self.g.cols, r, c) { self.pings.push((nr_ * self.g.cols + nc_, now)); }
                }
                let cur = self.g.current;
                self.ambient = (COLORS[self.players[cur]], (0.04 + (self.g.combo as f32 + ex.len() as f32) * 0.025).min(0.18), now);
                if self.after != After::TurnStart { self.gain = Some((cur, self.g.orbs[cur] - self.orbs_before)); }
                if self.g.combo >= 3 || ex.len() >= 4 { self.shake = Some((now, self.g.combo >= 6 || ex.len() >= 8)); } // web triggerShake
                self.phase = Phase::Fly { before, ex, t0: now }
            }
            None => {
                match self.after {
                    After::Move => self.g.end_turn(),
                    After::Ability => self.g.finish_ability_turn(),
                    After::TurnStart => { self.g.check_win(); }
                }
                // Nuclear Reaction: ignite marks can explode at the start of a round
                if self.after != After::TurnStart && self.g.nr.is_some() && !self.g.pending.is_empty() && !self.g.over {
                    self.after = After::TurnStart;
                    return self.start_wave(now, sfx);
                }
                self.after = After::Move;
                if let Some((p, g)) = self.gain.take() { if g > 0 { self.gain_commit = Some((p, g, now)); } }
                self.phase = Phase::Idle; self.ai_ready_at = now; self.deadline = now + TURN_SECS;
                if let Some(d) = self.remote_final.take() { // reconcile to the sender's final board, like the web client
                    self.load_state(&d);
                    self.deadline = deadline_from(&d, now);
                } else if self.mine {
                    let mv = self.last_move.take();
                    self.push_state(mv);
                }
                self.mine = false;
            }
        }
    }

    // ---- Nuclear Reaction: abilities ----
    /// Sandbox: give player `i` the next free colour (and so the next character, ability 1).
    fn cycle_color(&mut self, i: usize) {
        let mut n = (self.players[i] + 1) % 8;
        while self.players.iter().enumerate().any(|(j, &s)| j != i && s == n) { n = (n + 1) % 8; }
        self.players[i] = n;
        if let Some(nr) = &mut self.g.nr { nr.chars[i] = n; nr.ability_idx[i] = 0; }
    }
    fn card_click(&mut self, i: usize, now: f64, sfx: &mut Sfx) {
        if self.g.nr.is_none() || self.g.over || !matches!(self.phase, Phase::Idle) { return; }
        if let Some(t) = &self.targeting {
            if i == self.g.current { self.targeting = None; return; } // clicking your own card cancels
            if t.ability.targeting() == Targeting::Player && i != self.g.current && !self.g.eliminated[i] {
                let a = t.ability;
                self.targeting = None;
                self.run_ability(a, Target { player: Some(i), ..Default::default() }, now, sfx);
            }
            return;
        }
        if i != self.g.current || !self.my_turn() || self.ai[i] != 0 || !self.g.can_activate(i) { return; }
        let a = self.g.current_ability(i).unwrap();
        if a.targeting() == Targeting::None { self.run_ability(a, Target::default(), now, sfx); }
        else { self.targeting = Some(Tgt { ability: a, phase: 1, first: None }); }
    }

    /// Starts the web's dedicated animation for abilities that have one here; false = use the generic impact ring.
    /// `before` is the board as it was before the ability ran: like the web, who owned what then decides the flashes.
    fn add_fx(&mut self, a: Ability, t: Target, color: u32, who: usize, before: &[game::Cell], now: f64) -> bool {
        let (cell, second) = (t.cell, t.second);
        let (rows, cols) = (self.g.rows, self.g.cols);
        let kind: u8 = match a {
            Ability::CarpetBomb => 0, Ability::TidalWave => 1, Ability::Airstrike => 2,
            Ability::Ignite => 3, Ability::Ember => 4, Ability::Infect => 5, Ability::Corrode => 6, Ability::Overgrowth => 7,
            Ability::Creep => 8, Ability::Pandemic => 9, Ability::Undertow => 10, Ability::Riptide => 11,
            Ability::Permafrost => 12, Ability::AbsoluteZero => 13, Ability::IceWall => 14, Ability::StaticField => 15,
            Ability::PhantomStep => 16, Ability::Swap => 18, Ability::VoidRift => 19, Ability::Encircle => 20,
            Ability::DetonationWave => 21, Ability::Decay => 22, Ability::Blackout => 23,
            _ => return false,
        };
        if matches!(kind, 0..=7 | 12 | 16 | 18 | 19 | 22) && cell.is_none() { return false; }
        if kind == 23 && t.player.is_none() { return false; }
        if matches!(kind, 16 | 18) && second.is_none() { return false; }
        let (r, c) = if kind == 23 { (t.player.unwrap(), who) } else { cell.unwrap_or((0, 0)) };
        let owner = |r2: usize, c2: usize| before[r2 * cols + c2].owner;
        let mine = |r2: usize, c2: usize| owner(r2, c2) >= 0 && owner(r2, c2) as usize == who;
        let enemy = |r2: usize, c2: usize| owner(r2, c2) >= 0 && owner(r2, c2) as usize != who;
        let all: Vec<(usize, usize)> = (0..rows * cols).map(|i| (i / cols, i % cols)).collect();
        let own: Vec<(usize, usize)> = all.iter().copied().filter(|&(r2, c2)| mine(r2, c2)).collect();
        let dist = |r2: usize, c2: usize| own.iter().map(|&(a, b)| r2.abs_diff(a) + c2.abs_diff(b)).min().unwrap_or(999) as f32;
        let (mut cells, mut flashes, mut pairs) = (vec![], vec![], vec![]);
        match kind {
            // Ember flames rise from your cells in the 2x2, Corrode drips fall from the enemy ones
            4 | 6 => cells = (0..4).map(|k| (r + k / 2, c + k % 2)).filter(|&(r2, c2)| r2 < rows && c2 < cols && if kind == 4 { mine(r2, c2) } else { enemy(r2, c2) }).collect(),
            7 => {
                for (dr, dc) in (-1..=1).flat_map(|dr| (-1..=1).map(move |dc| (dr, dc))) {
                    let (r2, c2) = (r as i32 + dr, c as i32 + dc);
                    if r2 < 0 || c2 < 0 || r2 as usize >= rows || c2 as usize >= cols { continue; }
                    let (r2, c2) = (r2 as usize, c2 as usize);
                    flashes.push((r2, c2, ((dr as i32).abs() + (dc as i32).abs()) as f32 * 0.025));
                    if mine(r2, c2) { cells.push((r2, c2)); }
                }
                if cells.is_empty() { cells.push((r, c)); } // no cell of yours in the area: the spores start at the target
            }
            8 => for &(r2, c2) in &all { // empty cells and 1-orb enemy cells next to one of yours
                let o = before[r2 * cols + c2];
                if (o.owner == -1 || (enemy(r2, c2) && o.count == 1)) && game::neighbors(rows, cols, r2, c2).iter().any(|&(a, b)| mine(a, b)) { flashes.push((r2, c2, dist(r2, c2) * 0.04)); }
            },
            9 => { for &(r2, c2) in &all { if enemy(r2, c2) { flashes.push((r2, c2, dist(r2, c2) * 0.045)); } } cells = own.clone(); }
            10 => for &(r2, c2) in &all {
                let o = before[r2 * cols + c2];
                if !enemy(r2, c2) || o.count == 0 { continue; }
                let mut adj: Vec<(usize, usize)> = game::neighbors(rows, cols, r2, c2).into_iter().filter(|&(a, b)| mine(a, b)).collect();
                adj.sort_by_key(|&(a, b)| before[a * cols + b].count); // the weakest neighbour takes the orb (stable, like the web)
                if let Some(&to) = adj.first() { pairs.push(((r2, c2), to)); flashes.push((r2, c2, (r2 + c2) as f32 * 0.02)); }
            },
            12 => { // the target at once, its neighbours 80 ms later
                flashes.push((r, c, 0.));
                for (a, b) in game::neighbors(rows, cols, r, c) { flashes.push((a, b, 0.08)); }
            }
            13 => for &(r2, c2) in &all { // enemy cells one orb from exploding, rippling out from the middle of the board
                if enemy(r2, c2) && before[r2 * cols + c2].count as i32 >= game::crit(rows, cols, r2, c2) as i32 - 1 {
                    flashes.push((r2, c2, ((r2 as f32 - rows as f32 / 2.).abs() + (c2 as f32 - cols as f32 / 2.).abs()) * 0.04));
                }
            },
            14 | 15 => {
                for &(r2, c2) in &own { flashes.push((r2, c2, (r2 + c2) as f32 * 0.018)); }
                if kind == 15 { // one arc per pair of neighbouring cells of yours
                    for &(r2, c2) in &own { for (a, b) in game::neighbors(rows, cols, r2, c2) { if mine(a, b) && a * cols + b > r2 * cols + c2 { pairs.push(((r2, c2), (a, b))); } } }
                }
            }
            21 => for &(r2, c2) in &all { // enemy cells one orb from exploding
                if enemy(r2, c2) && before[r2 * cols + c2].count as i32 == game::crit(rows, cols, r2, c2) as i32 - 1 { flashes.push((r2, c2, (r2 + c2) as f32 * 0.018)); cells.push((r2, c2)); }
            },
            22 => { // spreads through the enemy cells touching the target, 55 ms per step
                let mut seen = vec![false; rows * cols];
                seen[r * cols + c] = true;
                flashes.push((r, c, 0.));
                let mut queue = std::collections::VecDeque::from([(r, c, 0u32)]);
                while let Some((a, b, d)) = queue.pop_front() {
                    for (na, nb) in game::neighbors(rows, cols, a, b) {
                        if seen[na * cols + nb] || !enemy(na, nb) { continue; }
                        seen[na * cols + nb] = true;
                        flashes.push((na, nb, (d + 1) as f32 * 0.055));
                        queue.push_back((na, nb, d + 1));
                    }
                }
            }
            16 | 18 => { // the source (second click) and the destination (first click)
                let (src, dst) = (second.unwrap(), (r, c));
                pairs.push((src, dst));
                if kind == 18 { flashes.push((src.0, src.1, 0.)); }
                flashes.push((dst.0, dst.1, 0.));
            }
            19 => for (dr, dc) in [(0, 0), (0, 1), (1, 0), (1, 1)] { // the 2x2: yours get a boost flash, the rest the erase flash
                let (r2, c2) = (r + dr, c + dc);
                if r2 >= rows || c2 >= cols { continue; }
                flashes.push((r2, c2, (dr + dc) as f32 * 0.04));
                if mine(r2, c2) { cells.push((r2, c2)); }
            },
            20 => {
                let n8 = |r2: usize, c2: usize| (-1i32..=1).flat_map(|dr| (-1i32..=1).map(move |dc| (dr, dc))).filter(|&(dr, dc)| (dr, dc) != (0, 0)).filter(|&(dr, dc)| {
                    let (a, b) = (r2 as i32 + dr, c2 as i32 + dc);
                    a >= 0 && b >= 0 && (a as usize) < rows && (b as usize) < cols && mine(a as usize, b as usize)
                }).count();
                for &(r2, c2) in &all {
                    if !enemy(r2, c2) { continue; }
                    let n = n8(r2, c2);
                    if n >= 1 { flashes.push((r2, c2, (r2 + c2) as f32 * 0.018)); }
                    if n >= 3 { cells.push((r2, c2)); }
                }
            }
            11 => {
                let edge = |f: &dyn Fn(usize) -> (usize, usize), n: usize| (0..n).any(|i| { let (a, b) = f(i); mine(a, b) });
                let (top, bot, left, right) = (edge(&|i| (0, i), cols), edge(&|i| (rows - 1, i), cols), edge(&|i| (i, 0), rows), edge(&|i| (i, cols - 1), rows));
                for &(r2, c2) in &all {
                    if (r2 == 0 && top) || (r2 == rows - 1 && bot) || (c2 == 0 && left) || (c2 == cols - 1 && right) { flashes.push((r2, c2, (r2 + c2) as f32 * 0.018)); }
                }
            }
            _ => {}
        }
        if kind == 16 { // the source cell fades out on its own timer
            let src = second.unwrap();
            self.fx.push(Fx { kind: 17, t0: now, color, flashes: vec![(src.0, src.1, 0.)], ..Default::default() });
        }
        self.fx.push(Fx { kind, t0: now, color, r, c, cells, seed: now.to_bits(), flashes, pairs });
        true
    }

    fn run_ability(&mut self, a: Ability, t: Target, now: f64, sfx: &mut Sfx) -> bool {
        let before = self.g.grid.clone();
        let cur = self.g.current;
        let Ok(flow) = self.g.activate(a, t) else { return false };
        sfx.ability(a);
        let c = COLORS[self.players[cur]];
        if !self.add_fx(a, t, c, cur, &before, now) {
            for (i, (b, a2)) in before.iter().zip(self.g.grid.iter()).enumerate() { if b != a2 { self.flashes.push((i, now, c)); } }
            if let Some((r, cc)) = t.cell { self.flashes.push((r * self.g.cols + cc, now, c)); }
        }
        self.orbs_before = self.g.orbs[cur];
        self.mine = self.online.is_some();
        self.last_move = None; // abilities are sent as state updates tagged with pendingAbility, not as moves
        self.pending_ability = Some(serde_json::json!({
            "playerIdx": cur, "abilId": a.id(),
            "target": match (t.cell, t.player) { (Some((r, c)), _) => serde_json::json!({ "r": r, "c": c }), (_, Some(p)) => serde_json::json!({ "targetPlayer": p }), _ => Value::Null },
            "secondTarget": t.second.map(|(r, c)| serde_json::json!({ "r": r, "c": c })),
        }));
        match flow {
            Flow::Chain => { self.after = After::Ability; self.start_wave(now, sfx); }
            Flow::Finish => { self.after = After::Ability; self.start_wave(now, sfx); } // no waves pending: goes straight to finishing
            Flow::KeepTurn => { self.deadline = now + TURN_SECS; self.mine = false; if self.online.is_some() { self.push_state(None); } }
        }
        true
    }

    fn target_click(&mut self, r: usize, c: usize, now: f64, sfx: &mut Sfx) {
        let Some(t) = &mut self.targeting else { return };
        let (a, phase) = (t.ability, t.phase);
        let cur = self.g.current;
        if a.targeting() == Targeting::Player || !self.g.target_valid(a, cur, phase, r, c) { return; }
        if matches!(a.targeting(), Targeting::Cell2Own | Targeting::Cell2Any) && phase == 1 {
            t.first = Some((r, c)); t.phase = 2;
            return;
        }
        let first = t.first;
        self.targeting = None;
        self.run_ability(a, Target { cell: Some((r, c)), second: first, player: None }, now, sfx);
    }

    fn play_move(&mut self, r: usize, c: usize, now: f64, sfx: &mut Sfx) -> bool {
        let before_orbs = self.g.orbs[self.g.current];
        if self.g.place(r, c) {
            self.orbs_before = before_orbs;
            self.mine = self.online.is_some() && self.remote_final.is_none();
            self.last_move = Some((r, c));
            if self.g.at(r, c).count < self.g.crit(r, c) { sfx.place(); }
            self.start_wave(now, sfx);
            true
        } else { false }
    }

    /// Carries out the AI's choice through the same paths a human click uses (animations, sounds, meter, turn flow).
    /// An illegal or missing action falls back to a plain orb, then to skipping the turn, so the AI can never get stuck.
    fn ai_act(&mut self, act: Option<ai::Action>, now: f64, sfx: &mut Sfx) {
        let done = match &act {
            Some(ai::Action::Place(r, c)) => self.play_move(*r, *c, now, sfx),
            Some(ai::Action::Ability(a, t)) => self.run_ability(*a, *t, now, sfx),
            None => false,
        };
        if done { return; }
        let cur = self.g.current;
        let fallback = if act.is_some() { ai::pick_move(&self.g, cur, false) } else { None };
        if let Some((r, c)) = fallback { if self.play_move(r, c, now, sfx) { return; } }
        if !self.g.over { self.g.end_turn(); self.ai_ready_at = now; self.deadline = now + TURN_SECS; } // nothing playable (all frozen): skip
    }

    fn update(&mut self, now: f64, dt: f64, board: Rect, sfx: &mut Sfx) {
        if self.sandbox { if let Some(nr) = &mut self.g.nr { for m in nr.meter.iter_mut() { *m = METER_MAX; } } }
        self.flashes.retain(|f| now - f.1 < 0.7);
        self.fx.retain(|f| now - f.t0 < 1.6); // Pandemic's far cells start up to 0.7 s late
        self.pops.retain(|f| now - f.1 < 0.4);
        self.pings.retain(|f| now - f.1 < 0.25);
        if self.g.over && !self.won_sfx && matches!(self.phase, Phase::Idle) { self.won_sfx = true; sfx.win(); }
        if self.online.is_some() && matches!(self.phase, Phase::Idle) && !self.g.over {
            if let Some(p) = self.discs.pop_front() {
                if !self.g.eliminated[p] { self.elim_push = self.online.as_ref().map_or(false, |o| o.host); self.phase = Phase::Elim { p, t0: now }; return; }
            } else if self.remote_final.is_none() {
                if let Some(d) = self.inbox.pop_front() {
                    self.seq = self.seq.max(d["moveSeq"].as_i64().unwrap_or(0));
                    let mv = (d["move"]["r"].as_u64(), d["move"]["c"].as_u64());
                    match mv {
                        (Some(r), Some(c)) if self.g.legal(r as usize, c as usize) => {
                            self.remote_final = Some(d);
                            self.play_move(r as usize, c as usize, now, sfx);
                        }
                        _ => {
                            let before = self.g.grid.clone();
                            self.load_state(&d);
                            self.deadline = deadline_from(&d, now);
                            if let Some(pi) = d["pendingAbility"]["playerIdx"].as_u64() {
                                if let Some(a) = nr::Ability::from_id(d["pendingAbility"]["abilId"].as_str().unwrap_or("")) { sfx.ability(a); }
                                let c = COLORS[self.players[(pi as usize).min(self.players.len() - 1)]];
                                let tc = match (d["pendingAbility"]["target"]["r"].as_u64(), d["pendingAbility"]["target"]["c"].as_u64()) { (Some(r), Some(cc)) => Some((r as usize, cc as usize)), _ => None };
                                let sc2 = match (d["pendingAbility"]["secondTarget"]["r"].as_u64(), d["pendingAbility"]["secondTarget"]["c"].as_u64()) { (Some(r), Some(cc)) => Some((r as usize, cc as usize)), _ => None };
                                let own_fx = nr::Ability::from_id(d["pendingAbility"]["abilId"].as_str().unwrap_or("")).map_or(false, |a| self.add_fx(a, Target { cell: tc, second: sc2, player: d["pendingAbility"]["target"]["targetPlayer"].as_u64().map(|x| x as usize) }, c, pi as usize, &before, now));
                                if !own_fx {
                                    for (i, (b, a2)) in before.iter().zip(self.g.grid.iter()).enumerate() { if b != a2 { self.flashes.push((i, now, c)); } }
                                    if let Some((r, cc)) = tc { self.flashes.push((r * self.g.cols + cc, now, c)); }
                                }
                                self.notice = format!("{} used {}", self.online.as_ref().map_or(String::new(), |o| o.names[(pi as usize).min(o.names.len() - 1)].clone()),
                                    nr::Ability::from_id(d["pendingAbility"]["abilId"].as_str().unwrap_or("")).map_or("an ability", |a| a.name()));
                            }
                        }
                    }
                    return;
                }
            }
            // 30 s turn limit: a random move is forced on our own turn (same as the web version)
            if self.my_turn() && now > self.deadline {
                let me = self.g.current;
                let cells: Vec<(usize, usize)> = (0..self.g.rows * self.g.cols).map(|i| (i / self.g.cols, i % self.g.cols)).collect();
                let owned: Vec<_> = cells.iter().copied().filter(|&(r, c)| self.g.at(r, c).owner == me as i8 && self.g.legal(r, c)).collect();
                let pool = if owned.is_empty() { cells.into_iter().filter(|&(r, c)| self.g.at(r, c).owner == -1 && self.g.legal(r, c)).collect() } else { owned };
                if !pool.is_empty() {
                    let (r, c) = pool[(now * 1000.) as usize % pool.len()];
                    let nm = NAMES[self.players[me]];
                    self.cmds.push(Cmd::Chat(serde_json::json!({ "system": true, "text": format!("{nm} ran out of time — move was forced.") })));
                    self.play_move(r, c, now, sfx);
                    return;
                }
            }
        }
        // clock runs for the current player while the board is at rest
        if !self.clocks.is_empty() && !self.g.over && matches!(self.phase, Phase::Idle) {
            let cur = self.g.current;
            self.clocks[cur] -= dt;
            if self.clocks[cur] <= 0. {
                self.clocks[cur] = 0.;
                // online: only the player whose clock ran out removes themselves, then pushes the result
                if self.online.as_ref().map_or(true, |o| o.me == cur) {
                    self.job = None; self.ai_pending = None; self.elim_push = self.online.is_some();
                    self.phase = Phase::Elim { p: cur, t0: now }; return;
                }
            }
        }
        match &self.phase {
            Phase::Elim { p, t0 } if now - t0 >= (if self.low { 0. } else { ELIM }) => {
                self.g.eliminate(*p);
                self.phase = Phase::Idle;
                self.ai_ready_at = now;
                self.deadline = now + TURN_SECS;
                if self.elim_push { self.push_state(None); }
                self.elim_push = false;
            }
            Phase::Fly { t0, .. } if now - t0 >= FLY => self.phase = Phase::Settle { t0: now },
            Phase::Settle { t0 } if now - t0 >= SETTLE => self.start_wave(now, sfx),
            Phase::Idle if !self.g.over => {
                let cur = self.g.current;
                if self.ai[cur] != 0 {
                    if self.ai_pending.as_ref().map_or(false, |p| now >= p.1) {
                        let act = self.ai_pending.take().map(|p| p.0);
                        self.ai_act(act, now, sfx);
                    } else if self.ai_pending.is_none() && self.job.is_none() && now >= self.ai_ready_at {
                        let (tx, rx) = channel();
                        let (g, hard) = (self.g.clone(), self.ai[cur] == 3);
                        std::thread::spawn(move || { let _ = tx.send(ai::pick_action(&g, cur, hard)); });
                        self.job = Some(rx);
                    }
                    if let Some(rx) = &self.job {
                        if let Ok(m) = rx.try_recv() {
                            self.job = None;
                            match m {
                                Some(ai::Action::Ability(a, t)) => { // announce it, think for a moment, then fire
                                    let who = self.g.nr.as_ref().map_or("", |n| CHARS[n.chars[cur] % 8].0);
                                    self.toast = (format!("{who} uses {}", a.name()), now + AI_THINK + 1.2);
                                    self.ai_pending = Some((ai::Action::Ability(a, t), now + AI_THINK));
                                }
                                m => self.ai_act(m, now, sfx),
                            }
                        }
                    }
                } else if self.my_turn() && is_mouse_button_pressed(MouseButton::Left) && !self.block.map_or(false, |b| b.contains(mouse_position().into())) {
                    let (mx, my) = mouse_position();
                    let cs = board.w / self.g.cols as f32;
                    if board.contains(vec2(mx, my)) {
                        let (c, r) = (((mx - board.x) / cs) as usize, ((my - board.y) / cs) as usize);
                        let (r, c) = (r.min(self.g.rows - 1), c.min(self.g.cols - 1));
                        if self.targeting.is_some() { self.target_click(r, c, now, sfx); } else { self.play_move(r, c, now, sfx); }
                    }
                }
            }
            _ => {}
        }
    }

    fn undo(&mut self) {
        if !matches!(self.phase, Phase::Idle) || self.job.is_some() || self.ai_pending.is_some() { return; }
        self.targeting = None;
        self.g.undo();
        while self.ai[self.g.current] != 0 && self.g.undo() {} // land on a human turn
        self.g.over = false;
    }

    /// The web's screen-shake keyframes (small 0.22 s / large 0.32 s), eased per segment; shared by grid and combo.
    fn shake_off(&self, now: f64, cs: f32, on: bool) -> (f32, f32) {
        const SM: [(f32, f32, f32); 6] = [(0., 0., 0.), (0.2, -3., 2.), (0.4, 3., -2.), (0.6, -2., -3.), (0.8, 2., 3.), (1., 0., 0.)];
        const LG: [(f32, f32, f32); 8] = [(0., 0., 0.), (0.15, -6., 4.), (0.3, 5., -5.), (0.45, -4., 6.), (0.6, 6., -3.), (0.75, -5., -4.), (0.9, 3., 5.), (1., 0., 0.)];
        let Some((t0, big)) = self.shake else { return (0., 0.) };
        let k = ((now - t0) / if big { 0.32 } else { 0.22 }) as f32;
        if !on || !(0. ..1.).contains(&k) { return (0., 0.); }
        let pts: &[(f32, f32, f32)] = if big { &LG[..] } else { &SM[..] };
        let i = pts.iter().rposition(|p| p.0 <= k).unwrap_or(0).min(pts.len() - 2);
        let (a, b) = (pts[i], pts[i + 1]);
        let u = ((k - a.0) / (b.0 - a.0)).clamp(0., 1.);
        let u = 1. - (1. - u) * (1. - u);
        let s = (cs / 40.).max(1.); // the web's px are for ~40 px cells
        ((a.1 + (b.1 - a.1) * u) * s, (a.2 + (b.2 - a.2) * u) * s)
    }

    fn draw(&self, now: f64, mut board: Rect, st: &Settings) {
        let g = &self.g;
        let (sx, sy) = self.shake_off(now, board.w / g.cols as f32, st.shake && !st.low_gfx);
        board.x += sx; board.y += sy;
        let cs = board.w / g.cols as f32;
        let shown: &Vec<Cell> = if let Phase::Fly { before, .. } = &self.phase { before } else { &g.grid };
        let cur = self.color(g.current);
        let (mut tint_cells, mut dim_cells): (Vec<(f32, f32, f32)>, Vec<(f32, f32, f32)>) = (vec![], vec![]);
        let mut pill_draws: Vec<(f32, f32, String, u32)> = vec![]; // NR status pills: centre x, top y, text, colour
        let mut orbs: Vec<(f32, f32, f32, u32, f32)> = vec![]; // drawn after every cell so glows aren't cut by neighbours
        rrect(board.x - 8., board.y - 8., board.w + 16., board.h + 16., 10., col(ui::CARD, 1.));
        rrect_lines(board.x - 8., board.y - 8., board.w + 16., board.h + 16., 10., 1.5, col(ui::BORDER, 1.));
        let (mx_, my_) = mouse_position();
        for r in 0..g.rows {
            for c in 0..g.cols {
                let (x, y) = (board.x + c as f32 * cs, board.y + r as f32 * cs);
                // web grid entrance: each cell scales/fades in 0.32 s, staggered by (r+c)*22 ms
                let et = if self.born < 0. || st.low_gfx { 1. } else { ((now - self.born) as f32 - (r + c) as f32 * 0.022) / 0.32 };
                if et < 1. {
                    if et > 0. { let e = 1. - (1. - et) * (1. - et); let s = 0.55 + 0.45 * e; let m = cs * (1. - s) / 2.; rrect(x + 1. + m, y + 1. + m, (cs - 2.) * s, (cs - 2.) * s, 5., col(0x090914, e)); }
                    continue;
                }
                let cell = shown[r * g.cols + c];
                let own = !g.over && cell.count > 0 && cell.owner >= 0 && cell.owner as usize == g.current;
                let hover = matches!(self.phase, Phase::Idle) && !g.over && mx_ >= x && mx_ < x + cs && my_ >= y && my_ < y + cs;
                // 2 px gap between cells, radius 5 (the web grid)
                let (gx, gy, gs) = (x + 1., y + 1., cs - 2.);
                let big = (cs / 68.).max(1.);
                if own && st.skin == 0 && !st.low_gfx { ui::shadow(gx, gy, gs, gs, col(cur, 1.), 10. * big, 2. * big); } // web: box-shadow 0 0 10px 2px, under the cell
                rrect(gx, gy, gs, gs, 5., col(if hover { 0x111125 } else { 0x090914 }, 1.));
                for f in &self.fx { if let Some((hex, a)) = f.tint(r, c, now) { // web CSS flash, under the orbs; Ignite and Corrode also pulse the cell's scale
                    let sc = f.flash(r, c, now).map_or(1., |x| x.2);
                    let k = gs * (1. - sc) / 2.;
                    rrect(gx + k, gy + k, gs * sc, gs * sc, 5. * sc, col(hex, a));
                } }
                if own {
                    let (b, cc) = (col(0x111122, 1.), col(cur, 1.));
                    rrect(gx, gy, gs, gs, 5., col(cur, 0.08));
                    if st.skin == 0 && !st.low_gfx { ui::shadow_inset(gx, gy, gs, gs, col(cur, 0.2), 8. * big, big); } // web: inset 0 0 8px 1px (flat skin and low graphics drop the glow)
                    rrect_lines(gx, gy, gs, gs, 5., 1.5, Color::new(b.r + (cc.r - b.r) * 0.6, b.g + (cc.g - b.g) * 0.6, b.b + (cc.b - b.b) * 0.6, 1.));
                } else {
                    rrect_lines(gx, gy, gs, gs, 5., 1.5, col(if hover { 0x1e1e40 } else { 0x111122 }, 1.));
                }
                if let Some(nr) = &g.nr {
                    let nc = nr.cells[r * g.cols + c];
                    let occ = cell.count > 0;
                    let mut top_pills: Vec<(String, u32)> = vec![];
                    if nc.frozen > 0 && occ { tint_cells.push((gx, gy, gs)); top_pills.push((if nc.frozen > 1 { format!("FRZ×{}", nc.frozen) } else { "FRZ".into() }, 0x00ddff)); }
                    if nc.infect >= 0 && occ { top_pills.push(("NFCT".into(), 0xaaff33)); }
                    if nc.backdraft >= 0 && occ && nc.backdraft as i32 == cell.owner as i32 { top_pills.push(("EMBR".into(), 0xff6633)); }
                    let psz = (cs * 0.16).clamp(8., 11.);
                    for (k, (t, hex)) in top_pills.into_iter().enumerate() { pill_draws.push((x + cs / 2., gy + 2. + k as f32 * (psz * 1.5 + 3.), t, hex)); }
                    if nc.ignite > 0 { pill_draws.push((x + cs / 2., gy + gs - 3. - psz * 1.5 - 2., format!("IGN×{}", nc.ignite), 0xff6633)); }
                }
                if let (Some(t), Phase::Idle) = (&self.targeting, &self.phase) {
                    if t.ability.targeting() != Targeting::Player {
                        if g.target_valid(t.ability, g.current, t.phase, r, c) { rrect_lines(gx + 1., gy + 1., gs - 2., gs - 2., 4., 2., Color::new(1., 1., 1., 0.7)); }
                        else { dim_cells.push((gx, gy, gs)); }
                    }
                    if t.first == Some((r, c)) { rrect(gx, gy, gs, gs, 5., col(0xffcc00, 0.13)); rrect_lines(gx + 1., gy + 1., gs - 2., gs - 2., 4., 2., col(0xffcc00, 1.)); }
                }
                let crit = g.crit(r, c);
                // like the web version: a cell at critical mass is drawn with what will remain after it explodes
                let count = if cell.count >= crit { cell.count - crit } else { cell.count };
                if count == 0 { continue; }
                let oc = self.color(cell.owner as usize);
                let (cx, cy) = (x + cs / 2., y + cs / 2.);
                let near_raw = count + 1 == crit; // one orb from exploding
                let near = near_raw && !st.low_gfx;
                let quiver = if near { 1.6 } else { 0.0 };
                let mut fade = 1.0;
                let mut scale = 1.0;
                if let Phase::Elim { p, t0 } = &self.phase {
                    if cell.owner as usize == *p {
                        let t = ((now - t0) / ELIM) as f32;
                        fade = if ((t * 8.) as i32) % 2 == 0 { 1.0 } else { 0.35 };
                        scale = 1. - t * t;
                    }
                }
                if st.colorblind {
                    // web colourblind mode: no orbs at all, just the player's icon (+ "xN" for 2 or more),
                    // breathing gently, and marching ants round a cell that is one orb from exploding
                    let t = now as f32;
                    let br = if st.low_gfx { 0. } else { pulse(t, 2.8, 0.) };
                    let (sc, al) = (scale * (1. + 0.12 * br), (0.72 + 0.28 * br) * fade);
                    let ccol = |a: f32| col(oc, a);
                    let slot = self.players[cell.owner as usize];
                    if count > 1 {
                        let isz = cs * 0.38 * sc;
                        let fs = (cs * 0.17 * sc).max(9.);
                        let label = format!("x{count}");
                        let lw = measure_text(&label, None, fs as u16, 1.).width;
                        let gw = isz + 2. + lw;
                        let gx = cx - gw / 2.;
                        icons::draw(slot, gx + isz / 2., cy, isz, ccol(al));
                        draw_text(&label, gx + isz + 2. + 1., cy + fs * 0.36 + 1., fs, ccol(al * 0.3));
                        draw_text(&label, gx + isz + 2., cy + fs * 0.36, fs, ccol(al));
                    } else {
                        icons::draw(slot, cx, cy, cs * 0.52 * sc, ccol(al));
                    }
                    if near_raw {
                        let phase = if st.low_gfx { 0. } else { (t / 0.4).fract() * 12. };
                        icons::marching_border(x, y, cs, cs, ccol(fade), phase);
                    }
                    continue;
                }
                if st.skin == 2 {
                    text_c(&count.to_string(), cx, cy + cs * 0.17, cs * 0.55 * scale, col(oc, fade));
                    continue;
                }
                let t = now as f32;
                // critical cells (one orb from exploding) shake hard; the web's 2.5 px is scaled up to our bigger cells
                let (sx, sy) = if near { let (a, b) = crit_shake(t); let s = (cs / 40.).max(1.); (a * s, b * s) } else { (0., 0.) };
                // the web spins the whole ring of orbs: 4 s per turn, 1.6 s when one orb from exploding
                let ang = if st.low_gfx { 0. } else { t * std::f32::consts::TAU / if near { 1.6 } else { 4.0 } };
                let (sn, cn) = ang.sin_cos();
                // web renderCell: orb = clamp(floor(cell*0.26), 7, 17) px; the offsets are fixed px, only shrunk to fit a small cell
                let big = (cs / 68.).max(1.); // the web never draws a cell above 68 px, so only past that do orbs and offsets grow with it
                let osz = (cs * 0.26).floor().max(7.).min(17. * big);
                let raw = ORB_POS[(count as usize).min(3)];
                let k = (((cs / 2. - osz / 2. - 2.).max(1.)) / (raw.iter().map(|p| p.0.hypot(p.1)).fold(0.001, f32::max) * big)).min(1.) * big;
                for (i, (dx, dy)) in raw.iter().enumerate() {
                    let (rx, ry) = (dx * cn - dy * sn, dx * sn + dy * cn);
                    let tt = now as f32 * 3.0 + (r * 7 + c * 3 + i) as f32; // the gentle drift every orb has
                    let (wx, wy) = if st.low_gfx || st.skin == 1 { (0., 0.) } else { (tt.sin() * (1.0 + quiver), (tt * 1.3).cos() * (1.0 + quiver)) };
                    let wob = if st.low_gfx || st.skin == 1 { 1. } else if near { 1. + 0.28 * pulse(t, 0.55, 0.) } else { 1. + 0.18 * pulse(t, 2.4, [0., 0.2, 0.4][i.min(2)]) };
                    orbs.push((cx + (rx + wx) * k + sx, cy + (ry + wy) * k + sy, osz / 2. * scale * wob, oc, fade));
                }
                if count > 3 { // the web's corner count once a cell holds more than three
                    let (s, fs) = (count.to_string(), (cs * 0.2).max(10.));
                    draw_spaced(Face::Bold, &s, x + cs - 4. - ui::spaced_width(Face::Bold, &s, fs, 0.), y + cs - 5., fs, 0., col(oc, fade));
                }
            }
        }
        for &(x, y, r, hex, a) in &orbs { orb(x, y, r, hex, a, st); }
        for &(x, y, s) in &tint_cells { rrect(x, y, s, s, 5., Color::new(0., 0.05, 0.12, 0.40)); rrect(x, y, s, s, 5., Color::new(0., 0.78, 1., 0.15)); } // web nr-frozen
        let psz = (cs * 0.16).clamp(8., 11.);
        for (cx, y, t, hex) in &pill_draws {
            let (pw, ph) = (ui::spaced_width(Face::Mono, t, psz, 0.05) + 8., psz * 1.5);
            rrect(cx - pw / 2., *y, pw, ph, 3., col(*hex, 0.22));
            rrect_lines(cx - pw / 2., *y, pw, ph, 3., 1., col(*hex, 0.5));
            draw_spaced(Face::Mono, t, cx - pw / 2. + 4., y + ph * 0.74, psz, 0.05, col(*hex, 1.));
        }
        for &(x, y, s) in &dim_cells { rrect(x, y, s, s, 5., col(ui::CARD, 0.65)); } // web nr-invalid: opacity .35
        for &(i, t0) in &self.pings { // cellping: faint white wash that fades in 0.2 s
            let k = 1. - ((now - t0) / 0.2) as f32;
            if k > 0. { draw_rectangle(board.x + (i % g.cols) as f32 * cs, board.y + (i / g.cols) as f32 * cs, cs, cs, Color::new(1., 1., 1., 0.10 * k)); }
        }
        for &(i, t0, c) in &self.pops {
            let (x, y) = (board.x + (i % g.cols) as f32 * cs, board.y + (i / g.cols) as f32 * cs);
            let age = (now - t0) as f32;
            if age < 0.22 { // cellpop: brightness 1 -> 2.5 (at 45 %) -> 1
                let u = age / 0.22;
                let f = if u < 0.45 { u / 0.45 } else { (1. - u) / 0.55 };
                draw_rectangle(x, y, cs, cs, Color::new(1., 1., 1., 0.30 * f));
            }
            if !st.low_gfx && age < 0.38 { // ripple: 45 % of the cell, grows to 4.5x while fading
                let u = age / 0.38;
                let e = 1. - (1. - u) * (1. - u);
                let rad = cs * 0.45 / 2. * 4.5 * e;
                draw_circle(x + cs / 2., y + cs / 2., rad, col(c, 0.27 * (1. - u)));
                draw_circle_lines(x + cs / 2., y + cs / 2., rad, 1.5, col(c, 1. - u));
            }
        }
        if let (Some(t), Phase::Idle) = (&self.targeting, &self.phase) {
            let (mx, my) = mouse_position();
            if board.contains(vec2(mx, my)) && t.ability.targeting() != Targeting::Player {
                let (hc, hr) = ((((mx - board.x) / cs) as usize).min(g.cols - 1), (((my - board.y) / cs) as usize).min(g.rows - 1));
                if g.target_valid(t.ability, g.current, t.phase, hr, hc) {
                    let hv = (hr, hc);
                    let (area, hexc): (Vec<(usize, usize)>, u32) = match t.ability { // web .nr-*-preview colours; other abilities have no area preview
                        Ability::CarpetBomb => ((0..g.cols).map(|c| (hr, c)).collect(), 0xff3355),
                        Ability::TidalWave => ((0..g.rows).map(|r| (r, hc)).collect(), 0x2a7fff),
                        Ability::Overgrowth => ((0..9).map(|k| (hr as i32 + k / 3 - 1, hc as i32 + k % 3 - 1)).filter(|&(r, c)| r >= 0 && c >= 0 && (r as usize) < g.rows && (c as usize) < g.cols).map(|(r, c)| (r as usize, c as usize)).collect(), 0x1fd97a),
                        Ability::VoidRift | Ability::Corrode | Ability::Ember => {
                            let hexc = match t.ability { Ability::VoidRift => 0xcc44ff, Ability::Corrode => 0xaaff33, _ => 0xff6633 };
                            ((0..4).map(|k| (hv.0 + k / 2, hv.1 + k % 2)).filter(|&(r, c)| r < g.rows && c < g.cols).collect(), hexc)
                        }
                        _ => (vec![], 0),
                    };
                    for (r, c) in area {
                        let (x, y) = (board.x + c as f32 * cs, board.y + r as f32 * cs);
                        draw_rectangle(x, y, cs, cs, col(hexc, 0.18));
                        draw_rectangle_lines(x + 1., y + 1., cs - 2., cs - 2., 2., col(hexc, 1.));
                    }
                }
            }
        }
        for f in &self.fx { f.draw(now, board, cs, !st.low_gfx, &self.card_ctr); }
        for &(i, t0, c) in self.flashes.iter().filter(|_| !st.low_gfx) {
            let age = ((now - t0) / 0.6) as f32;
            if age >= 1. { continue; }
            let (r, cc) = (i / g.cols, i % g.cols);
            let (x, y) = (board.x + (cc as f32 + 0.5) * cs, board.y + (r as f32 + 0.5) * cs);
            draw_circle_lines(x, y, cs * (0.2 + age * 0.9), 3., col(c, 1. - age));
        }
        if let Phase::Fly { ex, t0, .. } = &self.phase {
            let t = (((now - t0) / FLY) as f32).clamp(0., 1.);
            let e = 1. - (1. - t) * (1. - t); // ease-out
            for &(r, c, owner) in ex {
                let (sx, sy) = (board.x + (c as f32 + 0.5) * cs, board.y + (r as f32 + 0.5) * cs);
                for (nr, nc) in neighbors(g.rows, g.cols, r, c) {
                    let (dx, dy) = (board.x + (nc as f32 + 0.5) * cs, board.y + (nr as f32 + 0.5) * cs);
                    orb(sx + (dx - sx) * e, sy + (dy - sy) * e, (cs * 0.22).floor().max(6.).min(14. * (cs / 68.).max(1.)) / 2. * (1. + 0.25 * t), self.color(owner), 1.0, st); // web: 6-14 px, 1 -> 1.25
                }
            }
        }
    }
}

/// Small white icon on a player card (colourblind mode).
fn draw_icon(slot: usize, x: f32, y: f32, s: f32, a: f32) { icons::draw(slot, x, y, s * 2.2, Color::new(1., 1., 1., a)); }

/// The web's critShake keyframes: a 0.45 s loop through five jerks of up to 2.5 px, eased between points.
fn crit_shake(t: f32) -> (f32, f32) {
    const PTS: [(f32, f32); 6] = [(0., 0.), (-2.5, -1.5), (2., 1.), (-1.5, 2.), (1.5, -2.), (0., 0.)];
    let u = (t % 0.45) / 0.45 * 5.;
    let (i, f) = ((u as usize).min(4), u.fract());
    let e = f * f * (3. - 2. * f); // ease-in-out
    (PTS[i].0 + (PTS[i + 1].0 - PTS[i].0) * e, PTS[i].1 + (PTS[i + 1].1 - PTS[i].1) * e)
}

/// 0 -> 1 -> 0 once per `period`, eased like `ease-in-out` (the web's orb pulse).
fn pulse(t: f32, period: f32, offset: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * (t - offset) / period).cos()
}

const GLOW_N: usize = 96;     // glow sprite is GLOW_N texels across ...
const GLOW_HALF: f32 = 4.5;   // ... and covers +-4.5 orb diameters

/// Alpha of the web's four stacked orb shadows, `0 0 .9/2/4/6.5 x size`, alphas ff/dd/99/55 (the first
/// with 1 px spread). A CSS blur of b px is a gaussian of sigma b/2, so each shadow is the orb's disc
/// blurred that much, and they composite one over the other.
fn glow_alpha_map() -> Vec<f32> {
    let n = GLOW_N;
    let unit = 2. * GLOW_HALF / n as f32; // orb diameters per texel
    let c = (n as f32 - 1.) / 2.;
    let mut keep = vec![1f32; n * n];
    for (blur, alpha, spread) in [(0.9f32, 1.0f32, 0.04f32), (2., 0.867, 0.), (4., 0.6, 0.), (6.5, 0.333, 0.)] {
        let sigma = blur / 2. / unit; // in texels
        let mut a: Vec<f32> = (0..n * n).map(|i| {
            let (x, y) = ((i % n) as f32 - c, (i / n) as f32 - c);
            (((0.5 + spread) - (x * x + y * y).sqrt() * unit) / unit + 0.5).clamp(0., 1.) // the disc, soft-edged by one texel
        }).collect();
        let k = ((3. * sigma).ceil() as i32).max(1);
        let w: Vec<f32> = (-k..=k).map(|t| (-((t * t) as f32) / (2. * sigma * sigma)).exp()).collect();
        let sum: f32 = w.iter().sum();
        for horizontal in [true, false] { // separable blur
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
        for i in 0..n * n { keep[i] *= 1. - alpha * a[i]; }
    }
    keep.iter().map(|k| 1. - k).collect()
}

thread_local! { static GLOW: std::cell::RefCell<Option<Texture2D>> = const { std::cell::RefCell::new(None) }; }

fn glow_texture() -> Texture2D { // built once: a smooth radial sprite, tinted per orb
    let mut bytes = Vec::with_capacity(GLOW_N * GLOW_N * 4);
    for al in glow_alpha_map() { bytes.extend_from_slice(&[255, 255, 255, (al * 255.).round() as u8]); }
    let t = Texture2D::from_rgba8(GLOW_N as u16, GLOW_N as u16, &bytes);
    t.set_filter(FilterMode::Linear);
    t
}

fn orb(x: f32, y: f32, r: f32, hex: u32, a: f32, st: &Settings) {
    if st.skin == 0 && !st.low_gfx {
        GLOW.with(|g| {
            let mut g = g.borrow_mut();
            let tex = g.get_or_insert_with(glow_texture);
            let side = r * 2. * GLOW_HALF * 2.;
            draw_texture_ex(tex, x - side / 2., y - side / 2., col(hex, a), DrawTextureParams { dest_size: Some(vec2(side, side)), ..Default::default() });
        });
    }
    draw_circle(x, y, r, col(hex, a));
}

fn field(id: &'static str, label: &str, x: f32, y: f32, w: f32, buf: &mut String, focus: &mut &'static str, typed: &[char], max: usize, upper: bool) {
    let (mx, my) = mouse_position();
    let hot = mx >= x && mx <= x + w && my >= y && my <= y + 40.;
    if hot && is_mouse_button_pressed(MouseButton::Left) { *focus = id; }
    let on = *focus == id;
    if on {
        for &c in typed { if buf.chars().count() < max { buf.push(if upper { c.to_ascii_uppercase() } else { c }); } }
        if is_key_pressed(KeyCode::Backspace) { buf.pop(); }
    }
    draw_spaced(Face::Mono, &label.to_uppercase(), x, y - 10., 12., 0.2, col(DIM, 1.)); // web field-label
    rrect(x, y, w, 40., 9., col(0x0a0a16, 1.));
    rrect_lines(x, y, w, 40., 9., 1.5, ui::anim_color(0xC400 + (id.as_ptr() as u64 & 0xFFFFF) * 4, if on { col(0x9933ff, 0.8) } else { col(ui::BORDER, 1.) }, 0.18, ui::EASE)); // .18s focus fade
    let cursor = if on && (get_time() * 2.) as i64 % 2 == 0 { "|" } else { "" };
    let masked = label == "Password Required"; // the web's join password is type=password
    let ph = match (id, label) { ("name", _) => "Enter a name…", ("code", _) => "ABC123", ("pw", "Password Required") => "Enter room password", ("pw", _) => "Leave blank for public room", _ => "" };
    if buf.is_empty() { // shrink the placeholder to fit the box
        let mut sz = 22u16;
        while sz > 12 && measure_text(ph, None, sz, 1.).width > w - 24. { sz -= 1; }
        draw_text(ph, x + 12., y + 28., sz as f32, col(DIM, 0.6));
    }
    let shown = if masked { "*".repeat(buf.chars().count()) } else { buf.clone() };
    draw_text(&format!("{shown}{cursor}"), x + 12., y + 28., 26., WHITE);
}

#[derive(PartialEq, Clone, Copy)]
enum Stage { Name, Menu, Create, Join, Waiting }

struct OnlineUi {
    stage: Stage, focus: &'static str,
    code: String, pw: String, name: String,
    size: usize, players: usize, timed: u32, nuclear: bool,
    status: String, busy: bool, need_pw: bool, name_err: bool,
    toast: Option<(String, f64, f64)>, // text, shown at, seconds
    copied_at: f64,
    room: Value, room_code: String, slot: usize, host: bool,
}
impl OnlineUi {
    fn new(name: &str) -> Self {
        OnlineUi {
            stage: if name.is_empty() { Stage::Name } else { Stage::Menu }, focus: "",
            code: String::new(), pw: String::new(), name: name.to_string(), size: 8, players: 2, timed: 0, nuclear: false,
            status: String::new(), busy: false, need_pw: false, name_err: false, toast: None, copied_at: -10., room: Value::Null, room_code: String::new(), slot: 0, host: false,
        }
    }
}

/// Word wrap at a pixel size, breaking over-long words like CSS word-break: break-word.
fn wrap_px(face: Face, text: &str, size: f32, maxw: f32) -> Vec<String> {
    let mw = |s: &str| ui::measure_face(face, s, size).width;
    let mut lines = vec![]; let mut cur = String::new();
    for word in text.split_whitespace() {
        let t = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if mw(&t) <= maxw { cur = t; continue; }
        if !cur.is_empty() { lines.push(std::mem::take(&mut cur)); }
        for ch in word.chars() {
            let mut t = cur.clone(); t.push(ch);
            if mw(&t) > maxw && !cur.is_empty() { lines.push(std::mem::take(&mut cur)); }
            cur.push(ch);
        }
    }
    if !cur.is_empty() || lines.is_empty() { lines.push(cur); }
    lines
}

/// The web's .cr-toast (green box low on the screen, 0.3 s fade) for a toast that ends at `until`.
fn game_toast(msg: &str, until: f64, now: f64, cx: f32, h: f32) {
    let rem = (until - now) as f32;
    if rem <= 0. { return; }
    let a = ((3.5 - rem) / 0.3).clamp(0., 1.).min(rem / 0.3).min(1.);
    let tw = measure_text(msg, None, 18, 1.).width + 44.;
    let (tx, ty) = (cx - tw / 2., h - 100. + (1. - a) * 14.);
    ui::shadow(tx, ty, tw, 40., col(0x1fd97a, 0.133 * a), 24., 0.);
    rrect(tx, ty, tw, 40., 8., col(0x0f0f1e, a));
    rrect_lines(tx, ty, tw, 40., 8., 1., col(0x1fd97a, 0.47 * a));
    text_c(msg, cx, ty + 26., 18., col(0x1fd97a, a));
}

fn wrap(text: &str, size: u16, maxw: f32) -> Vec<String> {
    let mut lines = vec![]; let mut cur = String::new();
    for word in text.split_whitespace() {
        let t = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if measure_text(&t, None, size, 1.0).width > maxw && !cur.is_empty() { lines.push(std::mem::take(&mut cur)); cur = word.to_string(); } else { cur = t; }
    }
    if !cur.is_empty() || lines.is_empty() { lines.push(cur); }
    lines
}

fn hex_color(s: &str) -> Color { col(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xffffff), 1.) }

enum Screen { Intro(Box<Intro>), Menu, Game(Box<Play>), Online(Box<OnlineUi>) }

/// Web's NR-toggle text scramble: letters left of progress `p` are final, the rest cycle.
fn scramble(text: &str, p: f32, now: f64) -> String {
    const CH: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let (n, step) = (text.chars().count().max(1), (now / 0.04) as usize);
    text.chars().enumerate().map(|(i, c)| if p >= 1. || c == ' ' || (i as f32 / n as f32) < p { c } else { CH[(step * 31 + i * 17) % CH.len()] as char }).collect()
}

fn clock_text(s: f64) -> String { let t = s.ceil() as i32; format!("{}:{:02}", t / 60, t % 60) }

#[macroquad::main(conf)]
async fn main() {
    ui::init();
    let mut st = Settings::load();
    let mut music = Music::new();
    let mut sfx = Sfx::new(music.handle.clone(), st.sfx);
    let mut setup = Setup::fresh();
    let mut exit_ask = false; // main-menu "Exit game?" confirm
    let mut card_pop: Vec<(i32, f64)> = vec![]; // per player: last shown orb count + when it changed (count pop)
    let mut combo_vis = (0u32, 0u32, -10f64, -10f64); // combo side display: number, colour, last bump, last seen
    let (mut leave_ask, mut ng_at): (bool, Option<f64>) = (false, None); // back/Esc confirm; two-tap New Game
    let mut screen = Screen::Intro(Box::new(Intro::new(get_time(), screen_width(), screen_height())));
    let mut wanted: &'static str;
    let mut show_settings = false;
    let mut settings_t = 0f32; // slide-in progress of the settings panel
    let mut win_snap: Option<Texture2D> = None; // the blurred board behind the win overlay, grabbed once when it opens
    let mut roster = roster::Roster::default();
    let mut net: Option<Net> = None;

    loop {
        clear_background(col(BG, 1.));
        let (w, h) = (screen_width(), screen_height());
        let (now, dt) = (get_time(), get_frame_time() as f64);
        if !st.low_gfx { blobs(now, w, h); }
        let mut next: Option<Screen> = None;
        let mut typed: Vec<char> = vec![];
        while let Some(c) = get_char_pressed() { if !c.is_control() { typed.push(c); } }
        if is_key_pressed(KeyCode::F11) { st.fullscreen = !st.fullscreen; set_fullscreen(st.fullscreen); st.save(); }
        ui::block_input(show_settings || exit_ask || matches!(&screen, Screen::Game(p) if p.rematch_ui())); // the panel sits on top; the screen under it keeps running but ignores input
        if show_settings { typed.clear(); }
        wanted = match &screen { Screen::Game(p) if p.online.is_some() => "multiplayer", Screen::Game(_) => "singleplayer", _ => "menu" };

        // network events
        if let Some(n) = &net {
            while let Some(e) = n.poll() {
                match (e, &mut screen) {
                    (Evt::Joined { code, slot, host }, Screen::Online(u)) => { u.stage = Stage::Waiting; u.room_code = code; u.slot = slot; u.host = host; u.status.clear(); u.busy = false; }
                    (Evt::Err(msg), Screen::Online(u)) => {
                        u.busy = false;
                        if msg == net::NEEDS_PW && !u.need_pw { u.need_pw = true; u.status.clear(); u.focus = "pw"; } // first try: just reveal the field
                        else {
                            u.status = if msg == net::NEEDS_PW { "Incorrect password. Try again.".into() } else { msg };
                            if u.need_pw { u.pw.clear(); u.focus = "pw"; }
                        }
                    }
                    (Evt::Err(msg), Screen::Game(p)) => { if p.notice.is_empty() || p.notice.starts_with("connection") { p.notice = msg; } }
                    (Evt::Room(v), Screen::Online(u)) => {
                        let named = |r: &Value| net::items(&r["slots"]).iter().map(|s| s["name"].as_str().map(String::from)).collect::<Vec<_>>();
                        let (old, new) = (named(&u.room), named(&v));
                        if u.stage == Stage::Waiting {
                            for (i, nm) in old.iter().enumerate() {
                                if let (Some(nm), None) = (nm, new.get(i).cloned().flatten()) { if i != u.slot { u.toast = Some((format!("{nm} left the room."), now, 3.5)); } }
                            }
                        }
                        u.room = v;
                    }
                    (Evt::RoomGone, Screen::Online(u)) => { if u.stage == Stage::Waiting && !u.host { u.toast = Some(("Host left — the room has been closed.".into(), now, 4.)); } u.stage = Stage::Menu; u.status.clear(); }
                    (Evt::GameStart(room), Screen::Online(u)) => {
                        let mut p = Play::new_online(&room, u.slot, &n.uid, u.host, now);
                        p.chat_open = w >= 900.; // web: the chat is docked open on wide windows
                        next = Some(Screen::Game(Box::new(p)));
                    }
                    (Evt::State(v), Screen::Game(p)) => {
                        if v["rematch"] == true { p.apply_rematch(&v, now); } else { p.inbox.push_back(v); }
                    }
                    (Evt::Chat(msgs), Screen::Game(p)) => {
                        for mg in msgs {
                            let sys = mg["system"] == true;
                            let c = mg["color"].as_str().and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()).unwrap_or(0xffffff);
                            p.chat.push((mg["name"].as_str().unwrap_or("").to_string(), c, mg["text"].as_str().unwrap_or("").to_string(), sys));
                            if !p.chat_open { p.chat_unread += 1; sfx.ping(); }
                            p.chat_scroll = 0.; // web: scrollTop = scrollHeight on every new message
                        }
                        let extra = p.chat.len().saturating_sub(80); p.chat.drain(..extra);
                    }
                    (Evt::Rematch(v), Screen::Game(p)) => p.on_rematch(v, now),
                    (Evt::Disc(d), Screen::Game(p)) => {
                        let pi = d["playerIndex"].as_u64().unwrap_or(99) as usize;
                        if p.online.as_ref().map_or(false, |o| o.me != pi) && pi < p.players.len() {
                            let nm = d["name"].as_str().unwrap_or("A player").to_string();
                            p.left_side = Some((nm.clone(), p.color(pi), now));
                            p.say(format!("{nm} left the game."));
                            p.left_during = true; p.cmds.push(Cmd::ClearRematch); p.rematch = Value::Null; p.my_vote = None;
                            p.discs.push_back(pi);
                        }
                    }
                    _ => {}
                }
            }
        }

        let rt = ui::anim(0xB600, roster.open as u8 as f32, 0.36, ui::SMOOTH_OUT); // #roster-overlay: opacity 360ms, so it fades in and out
        if roster.open || rt > 0.01 {
            roster.frame(now, w, h);
            if rt < 0.99 { draw_rectangle(0., 0., w, h, col(0x0a0a0c, 1. - rt)); }
            music.play(wanted, now);
            music.tick(now, st.music);
            next_frame().await;
            continue;
        }

        match &mut screen {
            Screen::Intro(intro) => { if intro.frame(now, dt, w, h) { next = Some(Screen::Menu); } }
            Screen::Menu => {
                let oy = ((h - 800.) / 2.).max(0.); // centre the block vertically in tall windows, like the web
                let (x0, y0, iw) = (w / 2. - 240., 150. + oy, 408.);
                let ix = x0 + 36.;
                let dim = col(DIM, 1.);
                let first = if setup.nuclear { "NUCLEAR" } else { "CHAIN" };
                let p = ((now - setup.nr_t) / 0.4).clamp(0., 1.) as f32;
                logo(&format!("{} REACTION", scramble(first, p, now)), w / 2., 90. + oy, (w * 0.055).clamp(26., 52.), 1., !st.low_gfx);
                spaced_c(Face::Mono, "PASS AND PLAY", w / 2., 122. + oy, 14., 0.2, dim);
                card(x0, y0, 480., 592.);

                // ball picker: 4x2, off = greyed, on = glow + number / AI / H
                draw_spaced(Face::Mono, "TAP ONCE FOR PLAYER, TWICE FOR AI", ix, y0 + 44., 11., 0.22, dim);
                let gw = iw / 4.;
                for i in 0..8 {
                    let (bx, by) = (ix + gw * (i % 4) as f32 + gw / 2., y0 + 85. + 90. * (i / 4) as f32);
                    let m = setup.modes[i];
                    let hv = !exit_ask && (mouse_position().0 - bx).hypot(mouse_position().1 - by) < 30.;
                    let c = col(COLORS[i], 1.);
                    if m > 0 {
                        for (blur, a) in [(60., 0.4), (30., 1.), (14., 1.)] { ui::disc_glow(bx, by, 28., col(COLORS[i], a), blur, 0.); }
                        draw_circle(bx, by, 28., c);
                        let (t, sz) = match m { 1 => ((setup.order.iter().position(|&x| x == i).unwrap_or(0) + 1).to_string(), 22.), 2 => ("AI".to_string(), 14.), _ => ("H".to_string(), 14.) };
                        spaced_c(Face::Black, &t, bx, by + sz * 0.35, sz, 0., WHITE);
                        let ba = ui::anim(0xC500 + i as u64, (m >= 2) as u8 as f32, 0.15, ui::EASE); // .ai-badge: opacity .15s
                        if ba > 0.01 {
                            let bc = col(if m == 3 { 0xff3355 } else { 0xcc44ff }, ba);
                            draw_circle(bx + 20., by + 20., 9., col(0x1a1a2e, ba));
                            draw_circle_lines(bx + 20., by + 20., 9., 1.5, bc);
                            spaced_c(Face::Bold, "AI", bx + 20., by + 23.5, 9., 0., bc);
                        }
                    } else {
                        let (k, g) = (if hv { 0.6 } else { 0.35 }, 0.3 * c.r + 0.59 * c.g + 0.11 * c.b);
                        draw_circle(bx, by, 26., Color::new(g * k, g * k, g * k, 1.));
                    }
                    let name = if setup.nuclear { CHARS[i].0 } else { NAMES[i] };
                    let lp = ((now - setup.nr_t - i as f64 * 0.03) / 0.28).clamp(0., 1.) as f32;
                    let lc = match m { 1 => col(TEXT, 1.), 2 => col(0xcc44ff, 1.), 3 => col(0xff3355, 1.), _ => dim };
                    spaced_c(Face::Mono, &scramble(&name.to_uppercase(), lp, now), bx, by + 46., 11., 0.16, lc);
                    if hv && is_mouse_button_pressed(MouseButton::Left) {
                        let prev = m;
                        setup.modes[i] = (m + 1) % 4; // off, human, AI, hard AI (also in Nuclear Reaction)
                        if prev == 0 { setup.order.push(i) }
                        else if setup.modes[i] == 0 { setup.order.retain(|&x| x != i) }
                    }
                }

                // grid size: pills, or rows x cols steppers (4-16) with Custom Grid
                draw_spaced(Face::Mono, "GRID SIZE", ix, y0 + 262., 11., 0.22, dim);
                let py = y0 + 276.;
                let gdt = (now - setup.grid_t) as f32;
                let show_custom = if gdt < 0.14 { !setup.custom } else { setup.custom };
                if !show_custom {
                    let pw = (iw - 28.) / 5.;
                    for (k, s) in (6..=10).enumerate() {
                        if pill(&format!("{s}×{s}"), ix + k as f32 * (pw + 7.), py, pw, 38., setup.rows == s) { setup.rows = s; setup.cols = s; }
                    }
                } else {
                    let mut x = w / 2. - 136.;
                    for axis in 0..2 {
                        let v = if axis == 0 { &mut setup.rows } else { &mut setup.cols };
                        if arrow_btn(x, py + 4., 30., true) { *v = v.saturating_sub(1).max(4); }
                        text_c(&v.to_string(), x + 58., py + 27., 24., WHITE);
                        if arrow_btn(x + 86., py + 4., 30., false) { *v = (*v + 1).min(16); }
                        x += 116.;
                        if axis == 0 { text_c("×", x + 20., py + 26., 20., dim); x += 40.; }
                    }
                }

                let cover = if gdt < 0.14 { ui::bezier(ui::FAST_IN, gdt / 0.14) } else if gdt < 0.36 { 1. - ui::bezier(ui::SMOOTH_OUT, (gdt - 0.14) / 0.22) } else { 0. };
                if cover > 0.01 { draw_rectangle(ix - 6., py - 4., iw + 12., 48., col(ui::CARD, cover)); } // fades the row out and in (the scale part is skipped)

                // mode toggles
                for (k, label) in ["Timed Mode", "Custom Grid", "Nuclear Reaction"].into_iter().enumerate() {
                    let ry = y0 + 345. + 32. * k as f32;
                    let on = [setup.timed > 0, setup.custom, setup.nuclear][k];
                    mode_icon(k as u8, ix + 18., ry, dim);
                    draw_text(label, ix + 34., ry + 5., 16., dim);
                    if toggle(ix + iw - 52., ry - 11., on) {
                        match k {
                            0 => setup.timed = if on { 0 } else { 60 },
                            1 => { setup.custom = !on; setup.grid_t = now; if !on { setup.rows = 8; setup.cols = 8; } } // turning it off keeps the size, like the web
                            _ => { setup.nuclear = !on; setup.nr_t = now; }
                        }
                    }
                }

                // start row: [timed | start | sandbox] merged like the web
                let (sy, ok) = (y0 + 432., setup.order.len() >= 2);
                let tl = format!("{} min", setup.timed / 60);
                let (t, s, sb) = ui::start_row(ix, sy, iw, 50., if setup.timed > 0 { Some(tl.as_str()) } else { None }, ok, setup.nuclear);
                if t { setup.timed = match setup.timed { 60 => 180, 180 => 300, _ => 60 }; }
                if s { next = Some(Screen::Game(Box::new(Play::new(&setup)))); }
                if sb {
                    // Sandbox: all meters full, per-card colour cycling; defaults to Red + Blue when fewer than 2 are picked
                    if !ok { setup.modes = [0; 8]; setup.modes[0] = 1; setup.modes[1] = 1; setup.order = vec![0, 1]; }
                    let mut pl = Play::new(&setup); pl.sandbox = true; pl.ai.fill(0); // sandbox is human-only
                    next = Some(Screen::Game(Box::new(pl)));
                }

                // or + online
                let dy = y0 + 507.;
                draw_line(ix, dy, w / 2. - 24., dy, 1., col(0x1e1e3a, 1.));
                draw_line(w / 2. + 24., dy, ix + iw, dy, 1., col(0x1e1e3a, 1.));
                spaced_c(Face::Mono, "OR", w / 2., dy + 4., 11., 0.16, dim);
                let oy = y0 + 528.;
                if ui::button_grad("Online Multiplayer", ix, oy, iw, 46., &ui::grad_blue()) {
                    if net.is_none() { net = Some(Net::new()); }
                    next = Some(Screen::Online(Box::new(OnlineUi::new(&st.name))));
                }
                if ui::ghost_icon(2, "ROSTER", w / 2. - 120., y0 + 604., 100., 40.) { roster.open = true; }
                if ui::ghost_icon(4, "", w / 2. - 12., y0 + 604., 40., 40.) { show_settings = true; }
                if ui::ghost_icon(16, "EXIT", w / 2. + 36., y0 + 604., 84., 40.) { exit_ask = true; }
                if is_key_pressed(KeyCode::Escape) && !show_settings { exit_ask = !exit_ask; }
                if exit_ask {
                    ui::block_input(false);
                    draw_rectangle(0., 0., w, h, Color::new(8. / 255., 8. / 255., 16. / 255., 0.8));
                    let (mw, mh) = (380f32.min(w - 20.), 190.);
                    let (mx, my) = (w / 2. - mw / 2., h / 2. - mh / 2.);
                    ui::shadow(mx, my, mw, mh, col(0xff3355, 0.12), 24., 0.);
                    rrect(mx, my, mw, mh, 16., col(ui::CARD, 1.));
                    rrect_lines(mx, my, mw, mh, 16., 1.5, col(0xff3355, 0.4));
                    spaced_c(Face::Bold, "EXIT GAME?", w / 2., my + 52., 24., 0.1, col(TEXT, 1.));
                    text_c("Are you sure you want to quit?", w / 2., my + 86., 18., dim);
                    if button("Exit", w / 2. - 150., my + 114., 140., 48., col(0xff3355, 1.)) { st.save(); std::process::exit(0); }
                    if button("Stay", w / 2. + 10., my + 114., 140., 48., col(0x1fd97a, 1.)) { exit_ask = false; }
                }
                let tw = spaced_width(Face::Bold, "ONLINE MULTIPLAYER", (46. * 0.34f32).min(20.), 0.14);
                mode_icon(3, w / 2. - tw / 2. - 18., oy + 23., col(0x2a7fff, 1.));
            }
            Screen::Online(u) => {
                let n = net.as_ref().unwrap();
                let cx = w / 2.;
                let slots = net::items(&u.room["slots"]);
                let total = u.room["config"]["numPlayers"].as_u64().unwrap_or(2) as usize;
                let filled = slots.iter().filter(|s| !s.is_null()).count();
                let (head, sub) = match u.stage {
                    Stage::Create => ("Create Room", "Configure Your Game"),
                    Stage::Join => ("Join Room", "Enter a Code to Connect"),
                    Stage::Waiting => ("Waiting Room", if filled >= total { "Room is full — host can start" } else { "Waiting for players…" }),
                    _ => ("Online", "Online Multiplayer"),
                };
                // centre the whole lobby block vertically (layout below is authored from y = 62 down)
                let bottom = match u.stage {
                    Stage::Name => 404. + if u.name_err { 46. } else { 0. },
                    Stage::Menu => 554.,
                    Stage::Create => 632. + if u.timed > 0 { 42. } else { 0. },
                    Stage::Join => if u.need_pw { 500. } else { 420. },
                    Stage::Waiting => {
                        let step = if total > 5 { 44. } else { 52. };
                        let badges = (u.room["config"]["timedMode"] == true) as u8 + (u.room["config"]["nuclearMode"] == true) as u8;
                        304. + total as f32 * step + 28. + 36. * badges as f32 + 6. + if u.host { 62. } else { 44. } + 44.
                    }
                };
                let oy = ((h - (bottom - 62.)) / 2. - 62.).max(0.).round();
                // macroquad flips y again for screen cameras, so a positive zoom.y is what keeps y pointing down
                set_camera(&Camera2D { target: vec2(w / 2., h / 2. - oy), zoom: vec2(2. / w, 2. / h), ..Default::default() });
                ui::set_mouse_dy(oy);
                title(head, cx, 100., 44.);
                spaced_c(Face::Mono, &sub.to_uppercase(), cx, 130., 13., 0.2, col(DIM, 1.));
                if !u.status.is_empty() {
                    if u.busy { text_c(&u.status, cx, 168., 18., col(DIM, 1.)); }
                    else { // web .ol-error
                        let bw = (w - 40.).min(460.);
                        rrect(cx - bw / 2., 146., bw, 34., 7., col(0xff3355, 0.07));
                        rrect_lines(cx - bw / 2., 146., bw, 34., 7., 1., col(0xff3355, 0.2));
                        text_c(&u.status, cx, 169., 18., col(0xff3355, 1.));
                    }
                }
                let flabel = |s: &str, y: f32| spaced_c(Face::Mono, &s.to_uppercase(), cx, y, 12., 0.2, col(DIM, 1.));
                match u.stage {
                    Stage::Name => {
                        field("name", "Your Username", cx - 160., 230., 320., &mut u.name, &mut u.focus, &typed, 16, false);
                        if u.focus.is_empty() { u.focus = "name"; }
                        if button("Continue", cx - 80., 300., 160., 48., WHITE) {
                            if u.name.trim().is_empty() { u.name_err = true; }
                            else { st.name = u.name.trim().to_string(); st.save(); u.stage = Stage::Menu; u.status.clear(); u.name_err = false; }
                        }
                        let mut by = 360.;
                        if u.name_err { // inline error, like the web
                            rrect(cx - 160., by - 8., 320., 34., 7., col(0xff3355, 0.07)); rrect_lines(cx - 160., by - 8., 320., 34., 7., 1., col(0xff3355, 0.2));
                            text_c("Please enter a username.", cx, by + 15., 18., col(0xff3355, 1.)); by += 46.;
                        }
                        if button("Back", cx - 80., by, 160., 44., GRAY) { next = Some(Screen::Menu); }
                    }
                    Stage::Menu => {
                        text_c("Play with friends over the internet.", cx, 214., 18., col(DIM, 1.));
                        text_c("Share a room code to connect.", cx, 236., 18., col(DIM, 1.));
                        // "Playing as X [Change]"
                        let (l1, l2) = (measure_text("Playing as ", None, 20, 1.).width, measure_text(&st.name, None, 20, 1.).width);
                        let x0 = cx - (l1 + l2 + 12. + 70.) / 2.;
                        draw_text("Playing as ", x0, 276., 20., col(DIM, 1.));
                        draw_text(&st.name, x0 + l1, 276., 20., col(0xcc44ff, 1.));
                        if button("Change", x0 + l1 + l2 + 12., 258., 70., 26., GRAY) { u.stage = Stage::Name; u.focus = "name"; u.name = st.name.clone(); }
                        if button("Create room", cx - 130., 306., 260., 52., WHITE) { u.stage = Stage::Create; u.status.clear(); }
                        if ui::button_grad("Join with code", cx - 130., 372., 260., 52., &ui::grad_green()) { u.stage = Stage::Join; u.status.clear(); u.focus = "code"; u.need_pw = false; u.pw.clear(); }
                        if ui::button_grad(if u.busy { "Searching…" } else { "Join random room" }, cx - 130., 438., 260., 52., &ui::grad_yellow()) && !u.busy {
                            u.busy = true; u.status = "Searching for open rooms…".into();
                            n.send(Cmd::Random { name: st.name.clone() });
                        }
                        if button("Back", cx - 130., 510., 260., 44., GRAY) { next = Some(Screen::Menu); }
                    }
                    Stage::Create => {
                        flabel("Number of Players", 196.);
                        for k in 0..7 { if pill(&format!("{}", k + 2), cx - 224. + k as f32 * 64., 208., 56., 40., u.players == k + 2) { u.players = k + 2; } }
                        flabel("Grid Size", 276.);
                        for (k, s) in (6..=10).enumerate() { if pill(&format!("{s}×{s}"), cx - 215. + k as f32 * 88., 288., 80., 40., u.size == s) { u.size = s; } }
                        field("pw", "Room Password (optional)", cx - 160., 372., 320., &mut u.pw, &mut u.focus, &typed, 20, false);
                        let mut y = 436.;
                        mode_icon(0, cx - 150., y + 11., col(DIM, 1.)); draw_text("Timed Mode", cx - 134., y + 17., 20., col(TEXT, 1.));
                        if toggle(cx + 120., y, u.timed > 0) { u.timed = if u.timed > 0 { 0 } else { 60 }; }
                        if u.timed > 0 {
                            y += 38.;
                            draw_text("Time per player", cx - 134., y + 20., 14., col(DIM, 1.));
                            for (k, secs) in [60u32, 180, 300].iter().enumerate() { // right-aligned, clear of the label
                                if pill(&format!("{} min", secs / 60), cx + 160. - 3. * 56. + 4. + k as f32 * 56., y, 52., 30., u.timed == *secs) { u.timed = *secs; }
                            }
                            y += 4.;
                        }
                        y += 40.;
                        mode_icon(2, cx - 150., y + 11., col(DIM, 1.)); draw_text("Nuclear Reaction", cx - 134., y + 17., 20., col(TEXT, 1.));
                        if toggle(cx + 120., y, u.nuclear) { u.nuclear = !u.nuclear; }
                        y += 50.;
                        if button(if u.busy { "Creating…" } else { "Create Room" }, cx - 110., y, 220., 52., WHITE) && !u.busy {
                            u.busy = true;
                            n.send(Cmd::Create { rows: u.size, cols: u.size, players: u.players, timed: u.timed, nuclear: u.nuclear, name: st.name.clone(), password: u.pw.clone() });
                        }
                        if button("Back", cx - 110., y + 62., 220., 44., GRAY) { u.stage = Stage::Menu; u.status.clear(); }
                    }
                    Stage::Join => {
                        field("code", "Room Code", cx - 160., 230., 320., &mut u.code, &mut u.focus, &typed, 6, true);
                        if u.need_pw {
                            mode_icon(14, cx - 150., 296., col(DIM, 1.));
                            field("pw", "Password Required", cx - 160., 320., 320., &mut u.pw, &mut u.focus, &typed, 20, false);
                        }
                        let jy = if u.need_pw { 390. } else { 310. };
                        if button(if u.busy { "Joining…" } else { "Join Room" }, cx - 110., jy, 220., 52., WHITE) && !u.busy {
                            u.busy = true;
                            n.send(Cmd::Join { code: u.code.clone(), password: u.pw.clone(), name: st.name.clone() });
                        }
                        if button("Back", cx - 110., jy + 66., 220., 44., GRAY) { u.stage = Stage::Menu; u.status.clear(); }
                    }
                    Stage::Waiting => {
                        let mut prefix = 0;
                        while prefix < slots.len() && !slots[prefix].is_null() { prefix += 1; }
                        // room code: click to copy
                        flabel("Room code — share this with friends", 190.);
                        let (bw, bx, by0) = ((w - 40.).min(380.), cx - (w - 40.).min(380.) / 2., 202.);
                        let hov = { let (mx, my) = mouse_position(); mx >= bx && mx <= bx + bw && my >= by0 && my <= by0 + 60. };
                        if hov && !st.low_gfx { ui::shadow(bx, by0, bw, 60., col(0x2a7fff, 0.133), 14., 0.); } // web .ol-code-display:hover
                        rrect(bx, by0, bw, 60., 9., col(0x090918, 1.));
                        rrect_lines(bx, by0, bw, 60., 9., 1.5, if hov { col(0x2a7fff, 0.8) } else { col(0x2a7fff, 0.27) });
                        let ctw = spaced_width(Face::Black, &u.room_code, 32., 0.3);
                        if !st.low_gfx { ui::text_halo(bx + 20., by0 + 40. - 32. * 0.72, ctw, 32. * 0.72, col(0x2a7fff, 0x88 as f32 / 255.), 8.); } // text-shadow 0 0 16px #2a7fff88
                        draw_spaced(Face::Black, &u.room_code, bx + 20., by0 + 40., 32., 0.3, col(0x2a7fff, 1.));
                        if u.room["hasPassword"] == true { mode_icon(14, bx + 20. + spaced_width(Face::Black, &u.room_code, 32., 0.3) + 18., by0 + 28., col(DIM, 1.)); }
                        let copied = now - u.copied_at < 1.5;
                        let ct = if copied { "COPIED!" } else { "COPY" };
                        draw_spaced(Face::Mono, ct, bx + bw - 20. - spaced_width(Face::Mono, ct, 11., 0.18), by0 + 35., 11., 0.18, if hov || copied { col(0x2a7fff, 1.) } else { col(DIM, 1.) });
                        if hov && is_mouse_button_pressed(MouseButton::Left) { macroquad::miniquad::window::clipboard_set(&u.room_code); u.copied_at = now; }
                        // player list
                        flabel("Players", 290.);
                        let step = if total > 5 { 44. } else { 52. };
                        let (rx, rw, rh) = (cx - 190., 380f32.min(w - 20.), step - 8.);
                        for i in 0..total {
                            let y = 304. + i as f32 * step;
                            let slot = slots.get(i).filter(|s| !s.is_null());
                            let mine = slot.is_some() && i == u.slot;
                            let sc = slot.and_then(|s| s["color"].as_str()).map(hex_color).unwrap_or(col(DIM, 1.));
                            let sc = ui::anim_color(0xC300 + i as u64 * 4, sc, 0.2, ui::EASE); // .ol-slot-dot: .2s
                            let kb = 0xC200 + i as u64 * 8; // .ol-player-slot: all .25s
                            rrect(rx, y, rw, rh, 8., ui::anim_color(kb, if slot.is_some() { Color::new(0.035 + sc.r * 0.07, 0.035 + sc.g * 0.07, 0.078 + sc.b * 0.07, 1.) } else { col(0x090914, 1.) }, 0.25, ui::EASE));
                            rrect_lines(rx, y, rw, rh, 8., 1.5, ui::anim_color(kb + 4, if slot.is_some() { sc } else { col(ui::BORDER, 1.) }, 0.25, ui::EASE));
                            let (dx, dy) = (rx + 24., y + rh / 2.);
                            if slot.is_some() { draw_circle(dx, dy, 11., Color::new(sc.r, sc.g, sc.b, 0.18)); draw_circle(dx, dy, 6., sc); } else { draw_circle_lines(dx, dy, 6., 2., col(DIM, 1.)); }
                            let nm = slot.and_then(|s| s["name"].as_str()).map(String::from).unwrap_or_else(|| NAMES[i].to_string());
                            let suffix = if mine { "" } else if slot.is_some() { " — joined" } else { " — waiting…" };
                            draw_text(&format!("{nm}{suffix}"), rx + 44., dy + 7., 22., if slot.is_some() { sc } else { col(DIM, 1.) });
                            if mine {
                                let bcx = rx + rw - 24.; // colour button
                                let (mx, my) = mouse_position();
                                let over = (mx - bcx).hypot(my - dy) < 12.;
                                let r = if over { 11. } else { 9. };
                                ui::disc_glow(bcx, dy, r, Color::new(sc.r, sc.g, sc.b, 1.), 8., 0.);
                                draw_circle(bcx, dy, r, sc); draw_circle_lines(bcx, dy, r, 2., Color::new(1., 1., 1., 0.33));
                                if over && is_mouse_button_pressed(MouseButton::Left) { n.send(Cmd::CycleColor); }
                                let tw = spaced_width(Face::Bold, "YOU", 9., 0.14) + 12.;
                                let tx = bcx - 20. - tw;
                                rrect(tx, dy - 9., tw, 18., 4., col(0x2a7fff, 0.1)); rrect_lines(tx, dy - 9., tw, 18., 4., 1., col(0x2a7fff, 0.27));
                                draw_spaced(Face::Bold, "YOU", tx + 6., dy + 3., 9., 0.14, col(0x2a7fff, 1.));
                            }
                        }
                        let mut y = 304. + total as f32 * step + 14.;
                        spaced_c(Face::Bold, &format!("{filled} / {total} players joined").to_uppercase(), cx, y, 11., 0.18, col(DIM, 1.));
                        y += 14.;
                        let badge = |icon: u8, s: &str, hex: u32, y: f32| { // timed / nuclear pills
                            let bw = spaced_width(Face::Mono, s, 14., 0.04) + 50.;
                            rrect(cx - bw / 2., y, bw, 28., 14., col(hex, if hex == 0xffcc00 { 0.12 } else { 0.08 }));
                            rrect_lines(cx - bw / 2., y, bw, 28., 14., 1., col(hex, 0.35));
                            mode_icon(icon, cx - bw / 2. + 18., y + 14., col(hex, 1.));
                            draw_spaced(Face::Mono, s, cx - bw / 2. + 32., y + 19., 14., 0.04, col(hex, 1.));
                        };
                        if u.room["config"]["timedMode"] == true {
                            badge(0, &format!("Timed Mode · {} min per player", u.room["config"]["timedSeconds"].as_u64().unwrap_or(60) / 60), 0xffcc00, y); y += 36.;
                        }
                        if u.room["config"]["nuclearMode"] == true { badge(2, "Nuclear Reaction Mode", 0xcc44ff, y); y += 36.; }
                        y += 6.;
                        if u.host {
                            let ok = filled >= 2 && prefix == filled;
                            if button(if ok { "Start Game" } else if filled >= 2 { "Empty seat in the middle" } else { "Waiting for players" }, cx - 130., y, 260., 52., if ok { WHITE } else { GRAY }) && ok {
                                let timers = if u.room["config"]["timedMode"] == true { vec![u.room["config"]["timedSeconds"].as_f64().unwrap_or(60.); filled] } else { vec![] };
                                let mut g = Game::new(u.room["config"]["rows"].as_u64().unwrap_or(8) as usize, u.room["config"]["cols"].as_u64().unwrap_or(8) as usize, filled);
                                if u.room["config"]["nuclearMode"] == true {
                                    g.enable_nr((0..filled).map(|i| PALETTE.iter().position(|p| Some(*p) == slots[i]["color"].as_str()).unwrap_or(i)).collect());
                                }
                                let names = (0..filled).map(|i| slots[i]["name"].as_str().unwrap_or(NAMES[i]).to_string()).collect();
                                let colors = (0..filled).map(|i| slots[i]["color"].as_str().unwrap_or(PALETTE[i]).to_string()).collect();
                                n.send(Cmd::Start { count: filled, names, colors, state: serialize(&g, 1, &n.uid, None, &timers, None) });
                            }
                            y += 62.;
                        } else {
                            text_c("Waiting for host to start the game…", cx, y + 20., 18., col(DIM, 1.)); y += 44.;
                        }
                        if button("Leave Room", cx - 80., y, 160., 44., GRAY) {
                            n.send(Cmd::Leave { in_game: false, name: st.name.clone() });
                            u.stage = Stage::Menu; u.status.clear();
                        }
                    }
                }
                if is_key_pressed(KeyCode::Escape) && !show_settings {
                    if u.stage == Stage::Waiting { n.send(Cmd::Leave { in_game: false, name: st.name.clone() }); }
                    next = Some(Screen::Menu);
                }
                set_default_camera(); ui::set_mouse_dy(0.);
                // toast (web .host-left-toast): red box low on the screen, fades in and out
                if let Some((msg, t0, dur)) = &u.toast {
                    let age = (now - t0) as f32;
                    if age < *dur as f32 {
                        let a = (age / 0.25).min(1.).min(((*dur as f32 - age) / 0.25).max(0.));
                        let tw = measure_text(msg, None, 18, 1.).width + 44.;
                        let (tx, ty) = (cx - tw / 2., h - 100. + (1. - a) * 14.);
                        ui::shadow(tx, ty, tw, 40., col(0xff3355, 0.2 * a), 24., 0.);
                        rrect(tx, ty, tw, 40., 8., col(0x0f0f1e, a));
                        rrect_lines(tx, ty, tw, 40., 8., 1., col(0xff3355, 0.47 * a));
                        text_c(msg, cx, ty + 26., 18., col(0xff3355, a));
                    }
                }
            }
            Screen::Game(p) => {
                if !st.low_gfx {
                    let (acol, astr, at0) = p.ambient;
                    let age = (now - at0) as f32;
                    let k = if age < 0.4 { 1. } else { (1. - (age - 0.4) / 0.6).max(0.).powi(2) }; // web: holds 0.4 s, then a 0.6 s ease-out fade
                    if k > 0. && astr > 0. { ui::ambient(acol, astr * k, w, h); }
                }
                let nuke = p.g.nr.is_some();
                let base = if nuke { 190. } else { 150. };
                let badges = (!p.clocks.is_empty()) as u8 + nuke as u8;
                let tb = base + 36. + 16. * badges as f32; // below the turn banner and the mode badges
                let top = tb + if nuke { 26. } else { 0. } + if p.online.is_some() { 34. } else { 0. }; // + the always-reserved targeting bar / online hint + timer bar
                let (aw, ah) = ((w - 208.).max(200.) - 16., (h - top - 110.).max(200.) - 16.); // the free area (room left for the combo / "left the game" panels), less the card's 8 px padding all round
                let cs = (aw / p.g.cols as f32).min(ah / p.g.rows as f32); // square cells: the grid fills the area along whichever side runs out first
                let (bw, bh) = (cs * p.g.cols as f32, cs * p.g.rows as f32);
                let board = Rect::new((w - bw) / 2., top + 8. + (ah - bh) / 2., bw, bh); // centred in the free area
                if p.born < 0. { p.born = now; }
                p.low = st.low_gfx;
                p.update(now, dt, board, &mut sfx);
                if let Some(n) = &net { for c in p.cmds.drain(..) { n.send(c); } }

                let n = p.players.len() as f32;
                let sp = 120f32.min((w - 160.) / n); // fit 8 players on narrow windows
                let cw = (sp - 8.).clamp(60., 105.);   // web: cards are 64-105 px wide
                let (cy0, chh) = (22., if nuke { 152. } else { 112. });
                if card_pop.len() != p.players.len() { card_pop = (0..p.players.len()).map(|i| (p.g.orbs[i].max(0), -10.)).collect(); }
                let max_orbs = (0..p.players.len()).filter(|&j| !p.g.eliminated[j]).map(|j| p.g.orbs[j]).max().unwrap_or(0);
                let mut cycle = None; // sandbox colour change, applied after the cards are drawn
                for i in 0..p.players.len() {
                    let x = w / 2. - n * sp / 2. + sp / 2. + i as f32 * sp;
                    let (x0, pc) = (x - cw / 2., p.color(i));
                    let dead = p.g.eliminated[i];
                    let on_turn = i == p.g.current && !p.g.over && !dead;
                    let ready = !dead && p.g.nr.as_ref().map_or(false, |nr| nr.meter[i] >= METER_MAX);
                    let a = if dead { 0.12 } else { 1. };
                    let tint = |al: f32| if dead { col(0x888888, al) } else { col(pc, al) }; // dead cards go grey
                    let beat = pulse(now as f32, 1.8, 0.);
                    if on_turn && !st.low_gfx { glow(x0, cy0, cw, chh, 8., col(pc, 0.30 + 0.35 * beat), 10. + 12. * beat); }
                    rrect(x0, cy0, cw, chh, 8., col(0x0e0e1e, a));
                    if on_turn { rrect(x0, cy0, cw, chh, 8., col(pc, 0.12)); }
                    rrect_lines(x0, cy0, cw, chh, 8., 1.5, if on_turn { col(pc, 1.) } else { col(ui::BORDER, a) });
                    if ready && !st.low_gfx { let q = pulse(now as f32, 1.2, 0.); rrect_lines(x0 - 6. * q, cy0 - 6. * q, cw + 12. * q, chh + 12. * q, 8. + 6. * q, 2., col(pc, 0.27 * (1. - q))); }
                    // name (or the Nuclear Reaction character) + AI / Hard AI / You chips
                    let nm = match &p.g.nr { Some(nr) => CHARS[nr.chars[i] % 8].0.to_string(), None => NAMES[p.players[i]].to_string() }.to_uppercase();
                    let mut nsz = 11.;
                    while nsz > 7. && ui::spaced_width(Face::Bold, &nm, nsz, 0.1) > cw - 8. { nsz -= 1.; }
                    spaced_c(Face::Bold, &nm, x, cy0 + 18., nsz, 0.1, tint(a));
                    let mut chips: Vec<(&str, u32)> = vec![];
                    match p.ai[i] { 3 => chips.push(("HARD AI", 0xff3355)), 2 => chips.push(("AI", 0xcc44ff)), _ => {} }
                    if p.online.as_ref().map_or(false, |o| o.me == i) { chips.push(("YOU", 0x2a7fff)); }
                    let widths: Vec<f32> = chips.iter().map(|(t, _)| ui::spaced_width(Face::Bold, t, 8., 0.08) + 8.).collect();
                    let mut cx_ = x - (widths.iter().sum::<f32>() + 3. * chips.len().saturating_sub(1) as f32) / 2.;
                    for ((t, c), cwid) in chips.iter().zip(&widths) {
                        rrect(cx_, cy0 + 26., *cwid, 13., 3., col(*c, 0.13 * a));
                        rrect_lines(cx_, cy0 + 26., *cwid, 13., 3., 1., col(*c, 0.4 * a));
                        draw_spaced(Face::Bold, t, cx_ + 4., cy0 + 36., 8., 0.08, col(*c, a));
                        cx_ += cwid + 3.;
                    }
                    // orb count with a pop whenever it changes, "+N" gain badge, crown for the leader
                    let orbs_n = p.g.orbs[i].max(0);
                    if card_pop[i].0 != orbs_n { card_pop[i] = (orbs_n, now); }
                    let age = ((now - card_pop[i].1) / 0.38) as f32;
                    let sc = if age < 1. { 1. + 0.45 * if age < 0.4 { age / 0.4 } else { (1. - age) / 0.6 } } else { 1. };
                    let ctext = orbs_n.to_string();
                    text_c(&ctext, x, cy0 + 68., 26. * sc, col(0xffffff, a));
                    if st.colorblind { draw_icon(p.players[i], x - 30., cy0 + 58., 6., 0.9 * a); }
                    let gx_ = x + measure_text(&ctext, None, 26, 1.).width / 2. + 4.;
                    let gain_glow = |t: &str, y: f32, a: f32| { if !st.low_gfx { let gw = ui::spaced_width(Face::Bold, t, 12., 0.); for (sg, k) in [(7., 0.667), (4., 1.)] { ui::text_halo(gx_, y - 12. * 0.72, gw, 12. * 0.72, col(0x7fff7f, k * a), sg); } } };
                    if let Some((gp, gv)) = p.gain { if gp == i && gv > 0 { let t = format!("+{gv}"); gain_glow(&t, cy0 + 52., 1.); draw_spaced(Face::Bold, &t, gx_, cy0 + 52., 12., 0., col(0x7fff7f, 1.)); } }
                    if let Some((gp, gv, gt)) = p.gain_commit {
                        let ga = ((now - gt) / 0.55) as f32;
                        if gp == i && ga < 1. { let t = format!("+{gv}"); gain_glow(&t, cy0 + 52. - ga * 14., 1. - ga); draw_spaced(Face::Bold, &t, gx_, cy0 + 52. - ga * 14., 12., 0., col(0x7fff7f, 1. - ga)); }
                    }
                    spaced_c(Face::Mono, "ORBS", x, cy0 + 84., 10., 0.12, col(DIM, a));
                    if !dead && orbs_n > 0 && orbs_n == max_orbs {
                        // web .pc-crown: the Lucide crown, 8 px above and 6 px past the card's top-right corner
                        if !st.low_gfx { ui::disc_glow(x0 + cw + 6. - 9., cy0 - 8. + 9., 7., col(0xffcc00, 0.6), 4., 0.); }
                        icons::draw_crown(x0 + cw + 6. - 9., cy0 - 8. + 9., 18., col(0xffcc00, 1.));
                    }
                    if let Some(&s) = p.clocks.get(i) {
                        let blink = if s < 10. && !dead { 0.55 + 0.45 * pulse(now as f32, 0.8, 0.) } else { 1. };
                        let c = if s < 10. { col(0xff3355, a * blink) } else if s < 30. { col(0xffcc00, a) } else { tint(a) };
                        text_c(&clock_text(s), x, cy0 + 104., 18., c);
                    }
                    if let Some(nr) = &p.g.nr {
                        let bw = cw - 16.;
                        rrect(x - bw / 2., cy0 + 112., bw, 6., 3., col(0x222238, a));
                        let frac = ui::anim(0xB300 + i as u64, (nr.meter[i] as f32 / METER_MAX as f32).clamp(0., 1.), 0.3, ui::EASE); // .nr-meter-bar: width .3s ease
                        if frac > 0.04 { rrect(x - bw / 2., cy0 + 112., bw * frac, 6., 3., tint(a * if ready { 0.5 + 0.5 * pulse(now as f32, 1.2, 0.) } else { 1. })); }
                        if let Some(ab) = p.g.current_ability(i) { text_c(ab.name(), x, cy0 + 135., 12., if ready { tint(a) } else { col(0x8888aa, a) }); }
                        if nr.surge[i] > 0 && !dead { text_c(&format!("Surge ×{}", nr.surge[i]), x, cy0 + 148., 12., tint(a)); }
                        // card interaction
                        let (mx, my) = mouse_position();
                        let over_card = !show_settings && (mx - x).abs() < cw / 2. && my > cy0 && my < cy0 + chh;
                        let cyc = p.sandbox && !dead && arrow_btn(x + cw / 2. - 16., cy0 + 10., 16., false);
                        if cyc { cycle = Some(i); }
                        if over_card {
                            let (tw, th) = (320f32.min(w - 20.), 74.);
                            let tx = (x - tw / 2.).clamp(10., w - tw - 10.);
                            let ty = top + 6.;
                            let ab = p.g.current_ability(i);
                            // the web only shows the hint for a full meter on a human player, and not mid-targeting
                            if nr.meter[i] >= METER_MAX && p.ai[i] == 0 && p.targeting.is_none() {
                            draw_rectangle(tx, ty, tw, th, Color::new(0.04, 0.04, 0.09, 0.96));
                            draw_rectangle_lines(tx, ty, tw, th, 2., col(pc, 1.));
                            if let Some(ab) = ab {
                                draw_text(&format!("{} - {}", CHARS[nr.chars[i] % 8].0, ab.name()), tx + 10., ty + 20., 20., col(pc, 1.));
                                for (k, line) in wrap(ab.blurb(), 15, tw - 20.).iter().take(2).enumerate() { draw_text(line, tx + 10., ty + 40. + k as f32 * 16., 15., WHITE); }
                                draw_text(&format!("Meter {}%", nr.meter[i]), tx + 10., ty + th - 6., 14., GRAY);
                            }
                            }
                            if is_mouse_button_pressed(MouseButton::Left) && !cyc { p.card_click(i, now, &mut sfx); }
                        }
                        if let Some(t) = &p.targeting {
                            let q = pulse(now as f32, 1., 0.);
                            if t.ability.targeting() == Targeting::Player && i != p.g.current && !dead {
                                rrect_lines(x0 - 2., cy0 - 2., cw + 4., chh + 4., 10., 2., Color::new(1., 1., 1., 0.6));
                                rrect_lines(x0 - 2. - 6. * q, cy0 - 2. - 6. * q, cw + 4. + 12. * q, chh + 4. + 12. * q, 10. + 6. * q, 2., Color::new(1., 1., 1., 0.27 * (1. - q)));
                            }
                            if i == p.g.current { // web .nr-cancelling: red pulsing border, "Cancel Ability" over the card
                                rrect(x0, cy0, cw, chh, 8., Color::new(20. / 255., 4. / 255., 8. / 255., 0.82));
                                rrect_lines(x0, cy0, cw, chh, 8., 1.5, col(0xff3355, 0.55 + 0.45 * q));
                                spaced_c(Face::Bold, "CANCEL", x, cy0 + chh / 2. - 2., 11., 0.08, col(0xff3355, 1.));
                                spaced_c(Face::Bold, "ABILITY", x, cy0 + chh / 2. + 14., 11., 0.08, col(0xff3355, 1.));
                            }
                        }
                    }
                }
                p.card_ctr = (0..p.players.len()).map(|i| (w / 2. - n * sp / 2. + sp / 2. + i as f32 * sp, cy0 + chh / 2.)).collect();
                for (i, &(ccx, ccy)) in p.card_ctr.iter().enumerate() { // Blackout: the hit player's card goes dark
                    for f in &p.fx { if let Some(a) = f.card_dark(i, now) { rrect(ccx - cw / 2., ccy - chh / 2., cw, chh, 8., col(0, a)); } }
                }
                if let Some(i) = cycle { p.cycle_color(i); }
                p.draw(now, board, &st);
                // combo (web #combo-side): CHAIN / number / COMBO right of the grid; bumps on change, fades 1 s after the chain
                if p.g.combo > 0 && !p.g.over {
                    if combo_vis.0 != p.g.combo { combo_vis.2 = now; }
                    combo_vis.0 = p.g.combo; combo_vis.1 = p.color(p.g.current); combo_vis.3 = now;
                }
                let ca = if p.g.combo > 0 && !p.g.over { 1. } else { (1. - (now - combo_vis.3) as f32).clamp(0., 1.) };
                if ca > 0. && combo_vis.0 > 0 {
                    let (sx, sy) = p.shake_off(now, board.w / p.g.cols as f32, st.shake && !st.low_gfx); // shakes with the grid
                    let room = w - (board.x + board.w + 8.) >= 96.;
                    let cx = if room { board.x + board.w + 8. + 14. + 34. } else { board.x + board.w - 44. } + sx;
                    let cyy = board.y + board.h / 2. + sy;
                    let bage = ((now - combo_vis.2) / 0.3) as f32;
                    let bs = if bage < 1. { 1. + 0.42 * if bage < 0.45 { bage / 0.45 } else { (1. - bage) / 0.55 } } else { 1. };
                    let cc = ui::anim_color(0xB400, col(combo_vis.1, 1.), 0.15, ui::EASE); // #combo-num: color .15s
                    spaced_c(Face::Mono, "CHAIN", cx, cyy - 34., 10., 0.22, col(DIM, ca));
                    let (num, nsz) = (combo_vis.0.to_string(), 42. * bs);
                    let (ntw, nby) = (spaced_width(Face::Black, &num, nsz, 0.), cyy + 14. + 42. * (bs - 1.) * 0.35);
                    if !st.low_gfx { for (sg, a) in [(18., 0.333), (9., 0.6)] { ui::text_halo(cx - ntw / 2., nby - nsz * 0.72, ntw, nsz * 0.72, Color::new(cc.r, cc.g, cc.b, a * ca), sg); } }
                    spaced_c(Face::Black, &num, cx, nby, nsz, 0., Color::new(cc.r, cc.g, cc.b, ca));
                    spaced_c(Face::Bold, "COMBO", cx, cyy + 38., 11., 0.18, col(DIM, ca));
                }
                // "X left the game" side panel for 3.5 s, left of the grid
                if let Some((nm, lc, t0)) = &p.left_side {
                    let age = (now - t0) as f32;
                    if age < 3.5 {
                        let fa = if age < 0.3 { age / 0.3 } else if age > 3.2 { (3.5 - age) / 0.3 } else { 1. };
                        let cx = if board.x >= 96. { board.x - 8. - 14. - 36. } else { board.x + 48. };
                        let mut sz = 13.;
                        while sz > 8. && ui::spaced_width(Face::Bold, nm, sz, 0.) > 72. { sz -= 1.; }
                        let cyy = board.y + board.h / 2.;
                        if !st.low_gfx { let ntw = ui::spaced_width(Face::Bold, nm, sz, 0.); ui::text_halo(cx - ntw / 2., cyy - 6. - sz * 0.72, ntw, sz * 0.72, col(*lc, 0x88 as f32 / 255. * fa), 6.); }
                        spaced_c(Face::Bold, nm, cx, cyy - 6., sz, 0., col(*lc, fa));
                        spaced_c(Face::Mono, "LEFT THE", cx, cyy + 12., 10., 0.12, col(DIM, fa));
                        spaced_c(Face::Mono, "GAME", cx, cyy + 25., 10., 0.12, col(DIM, fa));
                    }
                }
                if let Some(o) = &p.online {
                    if !p.g.over {
                        let (cur, left) = (p.g.current, p.deadline - now);
                        let secs = left.max(0.).ceil() as i32;
                        let rs = tb + if nuke { 26. } else { 0. }; // region reserved under the badges
                        let mine = cur == o.me;
                        let (txt, c) = if mine { (format!("Your turn — {secs}s"), col(0x1fd97a, 1.)) } else { (format!("Waiting for {}… ({secs}s)", NAMES[p.players[cur]]), col(DIM, 1.)) };
                        let txt = txt.to_uppercase();
                        let tw = ui::spaced_width(Face::Mono, &txt, 12., 0.16) + if mine { 14. } else { 0. };
                        let x0 = w / 2. - tw / 2.;
                        if mine && !st.low_gfx { ui::text_halo(x0 + 14., rs + 12. - 12. * 0.72, tw - 14., 12. * 0.72, col(0x1fd97a, 0.4), 5.); }
                        if mine { draw_triangle(vec2(x0, rs + 3.), vec2(x0, rs + 11.), vec2(x0 + 8., rs + 7.), c); }
                        draw_spaced(Face::Mono, &txt, x0 + if mine { 14. } else { 0. }, rs + 12., 12., 0.16, c);
                        let (bw, bx, byy) = (320f32.min(w * 0.8), w / 2. - 320f32.min(w * 0.8) / 2., rs + 20.);
                        rrect(bx, byy, bw, 6., 3., Color::new(1., 1., 1., 0.08));
                        let frac = (left / TURN_SECS).clamp(0., 1.) as f32;
                        let urgent = left <= 10.;
                        let base = ui::anim_color(0xB200, if urgent { col(0xff3355, 1.) } else { col(p.color(cur), 1.) }, 0.4, ui::EASE); // #turn-timer-bar: background .4s
                        let bc = if urgent { Color::new(base.r, base.g, base.b, 0.75 + 0.25 * pulse(now as f32, 0.8, 0.)) } else { base };
                        if frac > 0.01 { if !st.low_gfx { ui::shadow(bx, byy, bw * frac, 6., col(TEXT, 1.), 6., 0.); } rrect(bx, byy, bw * frac, 6., 3., bc); }
                    }
                    for i in 0..p.players.len() {
                        let sp = 120f32.min((w - 160.) / p.players.len() as f32);
                        let x = w / 2. - p.players.len() as f32 * sp / 2. + sp / 2. + i as f32 * sp;
                        text_c(&o.names[i], x, 15., 12., col(p.color(i), 0.8));
                    }
                    if !p.notice.is_empty() { text_c(&p.notice, w / 2., h - 14., 22., col(0xffcc00, 1.)); }
                }

                // turn banner: "Name (AI) — Turn N" in the player's colour, or "Game Over"
                {
                    let cur = p.g.current;
                    let (s, bc) = if p.g.over { ("GAME OVER".to_string(), WHITE) } else {
                        let nm = p.online.as_ref().map_or(NAMES[p.players[cur]].to_string(), |o| o.names[cur].clone());
                        let ai = match p.ai[cur] { 3 => " (Hard AI)", 2 => " (AI)", _ => "" };
                        (format!("{nm}{ai} — Turn {}", p.g.turn + 1).to_uppercase(), col(p.color(cur), 1.))
                    };
                    let bc = ui::anim_color(0xB100, bc, 0.25, ui::EASE); // #turn-banner: all .25s, so the colour glides from player to player
                    let tw = ui::spaced_width(Face::Bold, &s, 14., 0.16);
                    let (bw, bh) = (tw + 40., 30.);
                    let (bx, byy) = (w / 2. - bw / 2., base + 2.);
                    if !p.g.over && !st.low_gfx { ui::text_halo(bx + 20., byy + bh / 2. + 5. - 14. * 0.72, tw, 14. * 0.72, Color::new(bc.r, bc.g, bc.b, 0x77 as f32 / 255.), 5.); }
                    rrect_lines(bx, byy, bw, bh, 15., 1.5, Color::new(bc.r, bc.g, bc.b, 0.67));
                    draw_spaced(Face::Bold, &s, bx + 20., byy + bh / 2. + 5., 14., 0.16, bc);
                    let mut by2 = byy + bh + 12.;
                    let mut badge = |icon: u8, s: &str, c: Color| {
                        let sw = ui::spaced_width(Face::Mono, s, 14., 0.03);
                        let x0 = w / 2. - (sw + 22.) / 2.;
                        mode_icon(icon, x0 + 7., by2 - 4., c);
                        draw_spaced(Face::Mono, s, x0 + 22., by2, 14., 0.03, c);
                        by2 += 16.;
                    };
                    if !p.clocks.is_empty() {
                        let secs = p.start_clock as u32;
                        let t = if secs % 60 == 0 { format!("{} min", secs / 60) } else { format!("{}m {}s", secs / 60, secs % 60) };
                        badge(0, &format!("Timed Mode · {t}/player"), col(0xffcc00, 0.75));
                    }
                    if nuke { badge(3, "Nuclear Reaction Mode", col(0xcc44ff, 0.75)); }
                }

                let by = board.y + board.h + 8. + 24.;
                let hint = if let (true, Some(t)) = (nuke, &p.targeting) { Some(t.ability.target_hint(t.phase).to_string()) } else { None }; // clicking your own card cancels (the card says so)
                let ha = ui::anim(0xB500, hint.is_some() as u8 as f32, 0.15, ui::EASE); // #nr-targeting-bar: opacity .15s, so the hint fades out with its last words
                if let Some(s) = &hint { LAST_HINT.with(|l| *l.borrow_mut() = s.clone()); }
                if ha > 0.01 {
                    let s = hint.unwrap_or_else(|| LAST_HINT.with(|l| l.borrow().clone()));
                    let bw = (measure_text(&s, None, 14, 1.).width + 28.).min(w - 20.);
                    rrect(w / 2. - bw / 2., tb, bw, 22., 6., Color::new(1., 1., 1., 0.07 * ha));
                    text_c(&s, w / 2., tb + 16., 14., col(DIM, ha));
                }
                if nuke && button("Roster", w / 2. - 55., by + 52., 110., 32., GRAY) { roster.open = true; }
                if nuke { mode_icon(2, w / 2. - 38., by + 68., col(DIM, 1.)); }
                for f in &p.fx { let a = f.overlay_alpha(now); if a > 0. { draw_rectangle(0., 0., w, h, col(0, a)); } } // Blackout: darkness sweeps over the game screen, under the chat panel
                if p.online.is_some() {
                    let live = !show_settings && !p.rematch_ui(); // the settings panel and the rematch overlay sit above the chat
                    let (mx, my) = mouse_position();
                    let click = live && is_mouse_button_pressed(MouseButton::Left);
                    if p.chat_open {
                        let (pw, top, bot) = (220f32, 44f32, h - 50.);
                        p.block = Some(Rect::new(0., 0., pw, h));
                        ui::shadow_off(0., 0., pw, h, col(0, 0.4), 24., 0., 4., 0.);
                        let (fs, tw) = (p.chat_fs, pw - 24.);
                        // messages are top-aligned; chat_scroll counts pixels scrolled up from the bottom
                        let hs: Vec<(Vec<String>, f32)> = p.chat.iter().map(|(_, _, t, sys)| {
                            let sz = if *sys { fs * 0.91 } else { fs };
                            let l = wrap_px(Face::Mono, t, sz, tw);
                            let hh = l.len() as f32 * sz * 1.4 + if *sys { 0. } else { fs * 0.82 * 1.25 + 2. };
                            (l, hh)
                        }).collect();
                        let total = 20. + hs.iter().map(|x| x.1).sum::<f32>() + 8. * hs.len().saturating_sub(1) as f32;
                        let view = bot - top;
                        let max_s = (total - view).max(0.);
                        let wy = mouse_wheel().1;
                        if live && wy != 0. && mx <= pw && my >= top && my <= bot { p.chat_scroll += wy.signum() * 48.; }
                        p.chat_scroll = p.chat_scroll.clamp(0., max_s);
                        for k in 0..6 { draw_rectangle(pw + k as f32 * 4., 0., 4., h, Color::new(0., 0., 0., 0.4 * (1. - k as f32 / 6.).powi(2))); }
                        draw_rectangle(0., 0., pw, h, col(0x0f0f1e, 1.));
                        let mut y = top + 10. - (max_s - p.chat_scroll);
                        for ((name, c, _, sys), (lines, hh)) in p.chat.iter().zip(&hs) {
                            if y + hh > top && y < bot {
                                let mut ly = y;
                                if !*sys { let nsz = fs * 0.82; draw_spaced(Face::Mono, &name.to_uppercase(), 12., ly + nsz, nsz, 0.1, col(*c, 1.)); ly += nsz * 1.25 + 2.; }
                                let sz = if *sys { fs * 0.91 } else { fs };
                                for l in lines { if ly + sz * 1.4 > top && ly < bot { draw_text(l, 12., ly + sz, sz, col(if *sys { DIM } else { TEXT }, 1.)); } ly += sz * 1.4; }
                            }
                            y += hh + 8.;
                        }
                        if max_s > 0. { let th = (view * view / total).max(16.); rrect(pw - 4., top + (view - th) * (1. - p.chat_scroll / max_s), 3., th, 1.5, col(ui::BORDER, 1.)); }
                        // header and input row are drawn over the message area so scrolled lines never spill into them
                        draw_rectangle(0., 0., pw, top, col(0x0f0f1e, 1.)); draw_line(0., top, pw, top, 1., col(ui::BORDER, 1.));
                        draw_rectangle(0., bot, pw, 50., col(0x0f0f1e, 1.)); draw_line(0., bot, pw, bot, 1., col(ui::BORDER, 1.));
                        draw_line(pw - 0.5, 0., pw - 0.5, h, 1., col(ui::BORDER, 1.));
                        draw_spaced(Face::Bold, "CHAT", 14., 27., 11., 0.18, col(TEXT, 1.));
                        for (x, plus) in [(137f32, false), (161., true)] { // A- / A+ (9-22 px)
                            let hv = live && mx >= x && mx <= x + 22. && my >= 12. && my <= 34.;
                            rrect_lines(x, 12., 22., 22., 4., 1., if hv { col(0xcc44ff, 0.4) } else { col(ui::BORDER, 1.) });
                            let c = col(if hv { TEXT } else { DIM }, 1.);
                            draw_line(x + 7., 23., x + 15., 23., 1.5, c);
                            if plus { draw_line(x + 11., 19., x + 11., 27., 1.5, c); }
                            if hv && click { p.chat_fs = (p.chat_fs + if plus { 1. } else { -1. }).clamp(9., 22.); }
                        }
                        let hv = live && mx >= 185. && mx <= 206. && my >= 12. && my <= 34.;
                        let c = col(if hv { TEXT } else { DIM }, 1.);
                        draw_line(191., 18.5, 200., 27.5, 1.5, c); draw_line(200., 18.5, 191., 27.5, 1.5, c);
                        if hv && click { p.toggle_chat(); }
                        let (ix, iy, iw, ih) = (12f32, bot + 10., pw - 24. - 6. - 36., 30f32);
                        if click { p.chat_focus = if mx >= ix && mx <= ix + iw && my >= iy && my <= iy + ih { "chat" } else { "" }; }
                        let mut buf = std::mem::take(&mut p.chat_input);
                        let focused = p.chat_focus == "chat";
                        if focused && live {
                            for &c in &typed { if buf.chars().count() < 120 { buf.push(c); } }
                            if is_key_pressed(KeyCode::Backspace) { buf.pop(); }
                        }
                        rrect(ix, iy, iw, ih, 6., col(ui::CARD, 1.));
                        rrect_lines(ix, iy, iw, ih, 6., 1., if focused { col(0xcc44ff, 0.4) } else { col(ui::BORDER, 1.) });
                        let caret = if focused && (get_time() * 2.) as i64 % 2 == 0 { "|" } else { "" };
                        let (fsz, base) = (p.chat_fs, iy + ih / 2. + p.chat_fs * 0.36); // the input follows A- / A+ like the messages
                        if buf.is_empty() { draw_text("Say something...", ix + 10., base, fsz, col(DIM, 1.)); if !caret.is_empty() { draw_text("|", ix + 10., base, fsz, col(TEXT, 1.)); } }
                        else {
                            let full = format!("{buf}{caret}");
                            let mut sh = full.as_str(); // show the tail when the text is wider than the box
                            while sh.chars().count() > 1 && ui::measure_face(Face::Mono, sh, fsz).width > iw - 20. { sh = &sh[sh.char_indices().nth(1).unwrap().0..]; }
                            draw_text(sh, ix + 10., base, fsz, col(TEXT, 1.));
                        }
                        let sx = ix + iw + 6.;
                        let hv = live && mx >= sx && mx <= sx + 36. && my >= iy && my <= iy + ih;
                        rrect(sx, iy, 36., ih, 6., col(0xcc44ff, if hv { 0.2 } else { 0.133 }));
                        rrect_lines(sx, iy, 36., ih, 6., 1., col(0xcc44ff, if hv { 1. } else { 0.4 }));
                        let (ax, ay, pc) = (sx + 18., iy + 15., col(0xcc44ff, 1.));
                        draw_line(ax - 5., ay, ax + 5., ay, 1.5, pc); draw_line(ax + 5., ay, ax + 1., ay - 4., 1.5, pc); draw_line(ax + 5., ay, ax + 1., ay + 4., 1.5, pc);
                        if (hv && click) || (focused && live && is_key_pressed(KeyCode::Enter)) {
                            if !buf.trim().is_empty() {
                                if let Some(o) = &p.online {
                                    p.cmds.push(Cmd::Chat(serde_json::json!({ "playerIndex": o.me, "name": o.names[o.me], "color": PALETTE[p.players[o.me]], "text": buf.trim(), "ts": (get_time() * 1000.) as i64 })));
                                }
                                buf.clear();
                            }
                        }
                        p.chat_input = buf;
                    } else { p.block = None; }
                    if w < 900. { // narrow windows: round floating toggle with the unread badge (web #chat-toggle-btn)
                        let (tx, ty) = (35., h - 93.);
                        ui::disc_glow(tx, ty + 2., 21., col(0, 0x55 as f32 / 255.), 12., 0.);
                        draw_circle(tx, ty, 21., col(0x0f0f1e, 1.)); draw_circle_lines(tx, ty, 21., 1., col(ui::BORDER, 1.));
                        mode_icon(17, tx, ty, col(DIM, 1.));
                        if p.chat_unread > 0 {
                            let s = if p.chat_unread > 9 { "9+".to_string() } else { p.chat_unread.to_string() };
                            let bw = (spaced_width(Face::Bold, &s, 8., 0.) + 6.).max(14.);
                            rrect(tx + 21. - 4. - bw, ty - 21. + 4., bw, 14., 7., col(0xff3355, 1.));
                            spaced_c(Face::Bold, &s, tx + 21. - 4. - bw / 2., ty - 21. + 4. + 10.5, 8., 0., WHITE);
                        }
                        if click && (mx - tx).hypot(my - ty) < 21. { p.toggle_chat(); }
                    }
                }
                let mut exit = false;
                // footer, same in every mode (web): undo / chat toggle, New Game (second tap within 3 s confirms), settings
                let online = p.online.is_some();
                if button("", w / 2. - 124., by, 44., 44., GRAY) { if online { p.toggle_chat(); } else { p.undo(); } }
                mode_icon(if online { 17 } else { 11 }, w / 2. - 102., by + 22., col(DIM, 1.));
                if online && p.chat_unread > 0 { let (dx, dy) = (w / 2. - 86.5, by + 6.5); draw_circle(dx, dy, 7., col(0xff3355, 0.3)); draw_circle(dx, dy, 3.5, col(0xff3355, 1.)); } // web #chat-icon-dot
                let sure = ng_at.map_or(false, |t| now - t < 3.);
                if ui::button_danger(if sure { "Confirm?" } else { "New Game" }, w / 2. - 70., by, 140., 44., sure) {
                    if sure { exit = true; } else { ng_at = Some(now); }
                }
                if button("", w / 2. + 80., by, 44., 44., GRAY) { show_settings = true; }
                mode_icon(4, w / 2. + 102., by + 22., col(DIM, 1.));
                if show_settings { p.block = Some(Rect::new(0., 0., w, h)); } else if p.online.is_none() { p.block = None; } // offline has no chat panel to reset it
                if is_key_pressed(KeyCode::Escape) && !show_settings {
                    if p.g.over && matches!(p.phase, Phase::Idle) { exit = true; } else { leave_ask = !leave_ask; }
                }
                if leave_ask {
                    p.block = Some(Rect::new(0., 0., w, h)); // no board clicks behind the dialog
                    draw_rectangle(0., 0., w, h, Color::new(0., 0., 0., 0.65));
                    text_c("Leave the game?", w / 2., h / 2. - 40., 36., WHITE);
                    text_c(if p.online.is_some() { "You will disconnect from the room." } else { "Your progress will be lost." }, w / 2., h / 2. - 6., 22., GRAY);
                    if button("Leave", w / 2. - 150., h / 2. + 20., 140., 48., col(0xff3355, 1.)) { exit = true; }
                    if button("Stay", w / 2. + 10., h / 2. + 20., 140., 48., GRAY) { leave_ask = false; }
                }
                if exit {
                    if p.online.is_some() { if let Some(n) = &net { n.send(Cmd::Leave { in_game: true, name: st.name.clone() }); } }
                    next = Some(Screen::Menu);
                }

                if !p.g.over { p.won_at = -1.; win_snap = None; }
                if p.g.over && matches!(p.phase, Phase::Idle) {
                    if p.won_at < 0. { p.won_at = now; }
                    let age = ((now - p.won_at) / 0.38) as f32;
                    let t = age.clamp(0., 1.);
                    if win_snap.is_none() && !st.low_gfx { win_snap = Some(ui::capture_blur(10.)); } // web: backdrop-filter blur(10px)
                    if let Some(sn) = &win_snap { draw_texture_ex(sn, 0., 0., Color::new(1., 1., 1., t), DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() }); }
                    draw_rectangle(0., 0., w, h, Color::new(8. / 255., 8. / 255., 16. / 255., 0.82 * t)); // dim backdrop
                    let wi = p.g.winner().unwrap_or(0);
                    let c = col(p.color(wi), 1.);
                    let wname = p.online.as_ref().map_or(NAMES[p.players[wi]].to_string(), |o| o.names[wi].clone());
                    let online = p.online.is_some();
                    let (cw, chh) = (380f32.min(w - 20.), 356.);
                    let ct = h / 2. - chh / 2.;
                    // card pops in: scale .55 -> 1 with a little overshoot (web popin .38 s)
                    let (c1, u) = (1.70158f32, t - 1.);
                    let sc = 0.55 + 0.45 * (1. + (c1 + 1.) * u * u * u + c1 * u * u);
                    let (pw_, ph_) = (cw * sc, chh * sc);
                    let (ax, ay) = (w / 2. - pw_ / 2., h / 2. - ph_ / 2.);
                    if !st.low_gfx { ui::shadow(ax, ay, pw_, ph_, Color::new(c.r, c.g, c.b, 0.2 * t), 36., 0.); }
                    rrect(ax, ay, pw_, ph_, 18., col(ui::CARD, t));
                    rrect_lines(ax, ay, pw_, ph_, 18., 1.5, Color::new(c.r, c.g, c.b, 0.47 * t));
                    if age >= 1. {
                        spaced_c(Face::Mono, "WINNER!", w / 2., ct + 52., 12., 0.3, col(DIM, 1.));
                        let nm = format!("{wname}{} wins!", if p.ai[wi] != 0 { " (AI)" } else { "" });
                        let mut nsz = 34.;
                        while nsz > 16. && spaced_width(Face::Bold, &nm, nsz, 0.04) > cw - 60. { nsz -= 2.; }
                        if !st.low_gfx { let tw = spaced_width(Face::Bold, &nm, nsz, 0.04); ui::text_halo(w / 2. - tw / 2., ct + 104. - nsz * 0.72, tw, nsz * 0.72, c, 14.); } // text-shadow 0 0 28px
                        spaced_c(Face::Bold, &nm, w / 2., ct + 104., nsz, 0.04, c);
                        spaced_c(Face::Mono, "All opponents eliminated", w / 2., ct + 132., 13., 0.04, col(DIM, 1.));
                        // summary panel: winner-coloured border, icon rows, "by <player>" under the chain
                        let (px, py, pw) = (w / 2. - 140., ct + 152., 280.);
                        rrect_lines(px, py, pw, 96., 10., 1., Color::new(c.r, c.g, c.b, 0.4));
                        let row = |icon: u8, l: &str, v: &str, y: f32| {
                            mode_icon(icon, px + 22., y - 4., col(DIM, 1.));
                            draw_spaced(Face::Mono, l, px + 36., y, 13., 0.04, col(DIM, 1.));
                            draw_spaced(Face::Bold, v, px + pw - 16. - spaced_width(Face::Bold, v, 18., 0.06), y + 1., 18., 0.06, col(0xe8e8ff, 1.));
                        };
                        row(12, "Total Turns", &(p.g.turn + 1).to_string(), py + 32.);
                        if p.g.max_combo > 0 {
                            row(13, "Biggest Chain", &format!("{}x", p.g.max_combo), py + 62.);
                            let bi = p.g.max_combo_by.min(p.players.len() - 1);
                            let who = format!("by {}", p.online.as_ref().map_or(NAMES[p.players[bi]].to_string(), |o| o.names[bi].clone()));
                            draw_spaced(Face::Mono, &who, px + pw - 16. - spaced_width(Face::Mono, &who, 13., 0.05), py + 82., 13., 0.05, col(p.color(bi), 1.));
                        } else { row(13, "Biggest Chain", "—", py + 62.); }
                        let ly = ct + 268.;
                        if !online {
                            if button("Rematch", w / 2. - 150., ly, 140., 48., c) { next = Some(Screen::Game(Box::new(Play::new(&setup)))); }
                            if button("Exit", w / 2. + 10., ly, 140., 48., GRAY) { next = Some(Screen::Menu); }
                        } else {
                            let (rbx, rby) = (w / 2. - 150., ly);
                            if p.left_during { // web: greyed out and disabled, a tooltip says why
                                let g = 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
                                rrect(rbx, rby, 140., 48., 9., Color::new(g, g, g, 0.04));
                                rrect_lines(rbx, rby, 140., 48., 9., 1.5, Color::new(g, g, g, 0.14));
                                spaced_c(Face::Bold, "REMATCH", rbx + 70., rby + 24. + 16.3 * 0.36, 16.3, 0.14, Color::new(g, g, g, 0.3));
                            } else if button("Rematch", rbx, rby, 140., 48., c) { p.vote(true); }
                            if button("Exit", w / 2. + 10., ly, 140., 48., GRAY) { p.leave = true; }
                            if p.left_during {
                                let (mx, my) = mouse_position();
                                if mx >= rbx && mx <= rbx + 140. && my >= rby && my <= rby + 48. {
                                    let t = "A player left — rematch unavailable";
                                    let tw = ui::measure_face(Face::Mono, t, 12.).width + 16.;
                                    rrect(mx + 10., my + 20., tw, 24., 4., col(0x0f0f1e, 1.)); rrect_lines(mx + 10., my + 20., tw, 24., 4., 1., col(ui::BORDER, 1.));
                                    draw_text(t, mx + 18., my + 36., 12., col(TEXT, 1.));
                                }
                            }
                            if p.leave {
                                if let Some(n) = &net { n.send(Cmd::Leave { in_game: true, name: st.name.clone() }); }
                                next = Some(Screen::Menu);
                            }
                        }
                    }
                }
            }
        }

        if let Screen::Game(p) = &mut screen {
            // web #rematch-overlay: "X wants a rematch!" with Accept / Decline and a 10 s auto-decline, or "Waiting for all players..."
            ui::block_input(show_settings || exit_ask);
            if p.rematch_ui() {
                let np = p.players.len();
                let (names, me) = { let o = p.online.as_ref().unwrap(); (o.names.clone(), o.me) };
                let votes = net::items(&p.rematch);
                let vote_of = |i: usize, mv: Option<bool>| -> char { if i == me && mv.is_some() { if mv == Some(true) { 'y' } else { 'n' } } else { match votes.get(i).and_then(|x| x.as_str()) { Some("yes") => 'y', Some("no") => 'n', _ => ' ' } } };
                let voting = p.my_vote.is_none();
                let msg = if voting {
                    let pi = votes.iter().position(|x| x == "yes").unwrap_or(0);
                    format!("{} wants a rematch!", names.get(pi).cloned().unwrap_or_else(|| "Someone".into()))
                } else { "Waiting for all players...".to_string() };
                let bw = 320f32.min(w - 20.);
                let lines = wrap_px(Face::Bold, &msg, 15., bw - 64.);
                let msg_h = lines.len() as f32 * 18.;
                let status_h = np as f32 * 20.4;
                let bh = 28. + msg_h + 16. + if voting { 60. } else { 0. } + status_h + 16. + 16. + 28.;
                let (bx, by0) = (w / 2. - bw / 2., h / 2. - bh / 2.);
                draw_rectangle(0., 0., w, h, Color::new(0., 0., 0., 0.7));
                ui::shadow(bx, by0, bw, bh, col(0, 0.6), 40., 0.);
                rrect(bx, by0, bw, bh, 18., col(ui::CARD, 1.));
                rrect_lines(bx, by0, bw, bh, 18., 1., Color::new(1., 1., 1., 0.12));
                let mut y = by0 + 28.;
                for l in &lines { spaced_c(Face::Bold, l, w / 2., y + 14., 15., 0., col(0xe8e8ff, 1.)); y += 18.; }
                y += 16.;
                let mv = p.my_vote;
                let mut act: Option<bool> = None;
                if voting {
                    if button("Accept", w / 2. - 125., y, 120., 44., WHITE) { act = Some(true); }
                    if button("Decline", w / 2. + 5., y, 120., 44., GRAY) { act = Some(false); }
                    y += 60.;
                }
                for i in 0..np {
                    let nw = ui::measure_face(Face::Mono, &names[i], 12.).width;
                    let x0 = w / 2. - (nw + 5. + 13.) / 2.;
                    draw_text(&names[i], x0, y + 14., 12., col(p.color(i), 1.));
                    let (ix, iy, ic) = (x0 + nw + 5. + 6.5, y + 10., col(0x6060a0, 1.));
                    match vote_of(i, mv) {
                        'y' => { draw_line(ix - 4., iy, ix - 1., iy + 3., 1.5, ic); draw_line(ix - 1., iy + 3., ix + 4.5, iy - 3.5, 1.5, ic); }
                        'n' => { draw_line(ix - 4., iy - 4., ix + 4., iy + 4., 1.5, ic); draw_line(ix + 4., iy - 4., ix - 4., iy + 4., 1.5, ic); }
                        _ => mode_icon(0, ix, iy, ic),
                    }
                    y += 20.4;
                }
                y += 16.;
                if voting {
                    let secs = (p.vote_deadline - now).max(0.).ceil() as i32;
                    let t = if secs > 0 { format!("Auto-declining in {secs}s") } else { "Declining...".to_string() };
                    spaced_c(Face::Mono, &t, w / 2., y + 12., 11., 0.05, col(0xff3355, 0.6));
                    if now > p.vote_deadline && act.is_none() { act = Some(false); }
                }
                if let Some(v) = act { p.vote(v); }
            }
            game_toast(&p.toast.0, p.toast.1, now, w / 2., h);
            if let Some(n) = &net { for c in p.cmds.drain(..) { n.send(c); } }
        }
        if let Some(s) = next {
            if matches!(screen, Screen::Game(_)) && matches!(s, Screen::Menu) { setup = Setup::fresh(); } // Exit goes to a clean setup, like the web's goSetup
            leave_ask = false; exit_ask = false; ng_at = None; card_pop.clear(); combo_vis = (0, 0, -10., -10.);
            screen = s;
        }
        ui::block_input(false);
        settings_t = (settings_t + (if show_settings { 1. } else { -1. }) * dt as f32 / 0.18).clamp(0., 1.);
        if settings_t > 0. {
            let (pw, ph) = (460f32.min(w - 20.), 486f32);
            let (px, py) = (w / 2. - pw / 2., ((h - ph) / 2.).max(10.) + (1. - settings_t) * 24.);
            draw_rectangle(0., 0., w, h, Color::new(0., 0., 0., 0.55 * settings_t));
            ui::shadow_off(px, py, pw, ph, col(0, 0.65 * settings_t), 40., 0., 0., 8.);
            card(px, py, pw, ph);
            draw_spaced(ui::Face::Bold, "SETTINGS", px + 24., py + 38., 22., 0.12, col(ui::TEXT, 1.));
            let (lx, rx) = (px + 24., px + pw - 24.);
            let mut y = py + 66.;
            let (dim, text) = (col(ui::DIM, 1.), col(ui::TEXT, 1.));
            let label = |s: &str, y: f32| draw_spaced(ui::Face::Mono, &s.to_uppercase(), lx, y, 11., 0.22, dim);
            let name = |icon: u8, s: &str, y: f32| { mode_icon(icon, lx + 8., y - 6., text); draw_text(s, lx + 28., y, 20., text); };
            label("Audio", y); y += 38.;
            name(5, "Music Volume", y); st.music = ui::slider_at(rx - 190., y - 6., 140., st.music); y += 46.;
            name(6, "SFX Volume", y); st.sfx = ui::slider_at(rx - 190., y - 6., 140., st.sfx); sfx.vol = st.sfx; y += 52.;
            label("Graphics", y); y += 38.;
            name(15, "Fullscreen", y); if toggle(rx - 40., y - 17., st.fullscreen) { st.fullscreen = !st.fullscreen; set_fullscreen(st.fullscreen); } y += 46.;
            name(7, "Low Graphics", y); if toggle(rx - 40., y - 17., st.low_gfx) { st.low_gfx = !st.low_gfx; } y += 46.;
            name(8, "Screen Shake", y); if toggle(rx - 40., y - 17., st.shake) { st.shake = !st.shake; } y += 46.;
            name(9, "Orb Style", y);
            if let Some(k) = ui::segmented(&["Glow", "Flat", "Number"], rx - 240., y - 20., 240., 32., st.skin as usize) { st.skin = k as u8; } y += 52.;
            label("Accessibility", y); y += 38.;
            name(10, "Colorblind Mode", y); if toggle(rx - 40., y - 17., st.colorblind) { st.colorblind = !st.colorblind; }
            let outside = !(px..=px + pw).contains(&mouse_position().0) || !(py..=py + ph).contains(&mouse_position().1);
            let x_hit = button("X", px + pw - 56., py + 12., 40., 36., GRAY);
            if show_settings && (x_hit || is_key_pressed(KeyCode::Escape) || (settings_t > 0.5 && outside && is_mouse_button_pressed(MouseButton::Left))) { show_settings = false; st.save(); }
        }
        if !matches!(&screen, Screen::Intro(i) if i.leaving.is_none()) { music.play(wanted, now); } // music starts on the first tap
        music.tick(now, st.music);
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_glow_is_a_soft_falloff_like_the_web_shadows() {
        let m = glow_alpha_map();
        let n = GLOW_N;
        let at = |d: f32| { let px = (n as f32 - 1.) / 2. + d / (2. * GLOW_HALF / n as f32); m[(n / 2) * n + px.round() as usize] }; // d in orb diameters from the centre
        assert!(at(0.6) > 0.25 && at(0.6) < 0.8, "bright rim just outside the orb: {}", at(0.6));
        assert!(at(1.5) < at(0.6) && at(2.5) < at(1.5), "monotonic falloff");
        assert!(at(2.5) < 0.04, "far field is faint, not a hard disc: {}", at(2.5));
        assert!(m[0] < 0.01 && m[n - 1] < 0.01, "no visible square edge");
    }

    #[test]
    fn screen_shake_is_a_short_fixed_burst_and_respects_the_setting() {
        let mut p = Play::new(&Setup { order: vec![0, 1], ..Setup::fresh() });
        assert_eq!(p.shake_off(1., 40., true), (0., 0.), "idle: no shake");
        p.shake = Some((10., false));
        let (x, y) = p.shake_off(10. + 0.2 * 0.22, 40., true); // 20 % keyframe of the small shake
        assert!((x + 3.).abs() < 0.01 && (y - 2.).abs() < 0.01, "got {x},{y}");
        assert_eq!(p.shake_off(10.1, 40., false), (0., 0.), "setting off");
        assert_eq!(p.shake_off(10.5, 40., true), (0., 0.), "small shake is over after 0.22 s");
        p.shake = Some((10., true));
        assert_ne!(p.shake_off(10.2, 40., true), (0., 0.));
        assert_eq!(p.shake_off(10.4, 40., true), (0., 0.), "large shake is over after 0.32 s");
    }

    #[test]
    fn crit_shake_follows_the_web_keyframes() {
        assert_eq!(crit_shake(0.0), (0., 0.));
        let (x, y) = crit_shake(0.45 * 0.2); // 20 % keyframe
        assert!((x + 2.5).abs() < 0.05 && (y + 1.5).abs() < 0.05, "{x},{y}");
        let (x, y) = crit_shake(0.45 * 0.6);
        assert!((x + 1.5).abs() < 0.05 && (y - 2.0).abs() < 0.05);
        assert!(crit_shake(0.449).0.abs() < 0.2, "loops back to rest");
        for i in 0..200 { let (x, y) = crit_shake(i as f32 * 0.013); assert!(x.abs() <= 2.6 && y.abs() <= 2.6); }
        // it really moves: consecutive 60 fps frames differ by well over a pixel on average
        let moved: f32 = (0..60).map(|i| { let (a, b) = (crit_shake(i as f32 / 60.), crit_shake((i + 1) as f32 / 60.)); (a.0 - b.0).abs() + (a.1 - b.1).abs() }).sum::<f32>() / 60.;
        assert!(moved > 0.8, "average frame-to-frame movement {moved}");
        assert!(pulse(0., 0.55, 0.) < 0.001 && (pulse(0.275, 0.55, 0.) - 1.).abs() < 0.001);
    }

    fn room(timed: bool) -> Value {
        let g = Game::new(6, 6, 2);
        serde_json::json!({
            "config": { "rows": 6, "cols": 6, "numPlayers": 2, "timedMode": timed, "timedSeconds": 60,
                        "playerNames": ["A", "B"], "playerColors": [PALETTE[0], PALETTE[1]] },
            "state": serialize(&g, 1, "host", None, &if timed { vec![60., 60.] } else { vec![] }, None),
        })
    }
    fn room_nr() -> Value {
        let mut g = Game::new(6, 6, 2);
        g.enable_nr(vec![0, 1]);
        serde_json::json!({
            "config": { "rows": 6, "cols": 6, "numPlayers": 2, "timedMode": false, "timedSeconds": 60, "nuclearMode": true,
                        "playerNames": ["A", "B"], "playerColors": [PALETTE[0], PALETTE[1]] },
            "state": serialize(&g, 1, "host", None, &[], None),
        })
    }
    fn settle(p: &mut Play, now: &mut f64, sfx: &mut Sfx) {
        for _ in 0..3000 {
            if matches!(p.phase, Phase::Idle) && p.inbox.is_empty() && p.remote_final.is_none() && p.discs.is_empty() { break; }
            *now += 0.02;
            p.update(*now, 0.02, Rect::new(0., 0., 100., 100.), sfx);
        }
    }
    fn pushes(p: &mut Play) -> Vec<Value> {
        p.cmds.drain(..).filter_map(|c| if let Cmd::Push(v) = c { Some(v) } else { None }).collect()
    }

    #[test]
    fn two_clients_stay_in_sync_through_a_chain_reaction() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let r = room(false);
        let mut host = Play::new_online(&r, 0, "host", true, 0.);
        let mut guest = Play::new_online(&r, 1, "guest", false, 0.);
        // A (0,0); B (0,1); A (0,0) again -> corner explodes, converts B's orb and ends the game
        for (who, (r_, c_)) in [(0, (0, 0)), (1, (0, 1)), (0, (0, 0))] {
            let (mover, other) = if who == 0 { (&mut host, &mut guest) } else { (&mut guest, &mut host) };
            mover.play_move(r_, c_, now, &mut sfx);
            settle(mover, &mut now, &mut sfx);
            let ps = pushes(mover);
            assert_eq!(ps.len(), 1, "one push per move");
            other.inbox.push_back(ps[0].clone());
            settle(other, &mut now, &mut sfx);
            assert_eq!(mover.g.grid, other.g.grid);
            assert_eq!((mover.g.current, mover.g.over), (other.g.current, other.g.over));
        }
        assert!(host.g.over && guest.g.over);
        assert_eq!(host.g.winner(), Some(0));
    }

    #[test]
    fn rematch_overlay_shows_for_proposal_and_wait_but_not_after_a_player_left() {
        let r = room(true);
        let mut p = Play::new_online(&r, 1, "guest", false, 0.);
        assert!(!p.rematch_ui()); // game still running
        p.g.over = true;
        assert!(!p.rematch_ui()); // nobody proposed
        p.on_rematch(serde_json::json!({ "0": "yes" }), 0.);
        assert!(p.rematch_ui()); // "X wants a rematch!" with Accept / Decline
        p.vote(true);
        assert!(p.rematch_ui()); // "Waiting for all players..."
        p.left_during = true;
        assert!(!p.rematch_ui()); // the web closes it when someone leaves
        p.toggle_chat();
        assert!(p.chat_open && p.chat_unread == 0 && p.chat_focus == "chat");
    }

    #[test]
    fn rematch_resets_both_sides_and_clocks() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let r = room(true);
        let mut host = Play::new_online(&r, 0, "host", true, 0.);
        let mut guest = Play::new_online(&r, 1, "guest", false, 0.);
        host.g.over = true; guest.g.over = true; // pretend the game ended
        host.clocks = vec![12., 3.]; guest.clocks = vec![12., 3.];
        // both vote yes: host sees the full set and restarts
        host.vote(true); guest.vote(true);
        let votes = serde_json::json!({ "0": "yes", "1": "yes" });
        guest.on_rematch(votes.clone(), now);
        host.on_rematch(votes, now);
        let st = pushes(&mut host).pop().expect("host pushes the fresh board");
        assert_eq!(st["rematch"], true);
        assert!(!host.g.over);
        assert_eq!(host.clocks, vec![60., 60.]);
        guest.apply_rematch(&st, now);
        assert!(!guest.g.over);
        assert_eq!(guest.clocks, vec![60., 60.]);
        assert!(guest.g.grid.iter().all(|c| c.count == 0));
        settle(&mut guest, &mut now, &mut sfx);
    }

    #[test]
    fn sandbox_cycles_to_a_free_colour_and_scramble_settles() {
        let mut p = nuke_play(vec![0, 1]);
        p.cycle_color(0);
        assert_eq!(p.players, vec![2, 1]); // skips slot 1 (taken)
        assert_eq!(p.g.nr.as_ref().unwrap().chars[0], 2);
        assert_eq!(scramble("NUCLEAR", 1., 0.3), "NUCLEAR");
        assert_eq!(scramble("A B", 0., 0.3).chars().nth(1), Some(' '));
    }

    fn nuke_play(order: Vec<usize>) -> Play {
        let setup = Setup { modes: [1; 8], order, rows: 6, cols: 6, custom: false, timed: 0, nuclear: true, nr_t: -10., grid_t: -10. };
        Play::new(&setup)
    }

    #[test]
    fn nuclear_keeps_ai_slots() {
        let setup = Setup { modes: [2, 3, 0, 0, 0, 0, 0, 0], order: vec![0, 1], rows: 6, cols: 6, custom: false, timed: 0, nuclear: true, nr_t: -10., grid_t: -10. };
        let p = Play::new(&setup);
        assert!(p.g.nr.is_some());
        assert_eq!(p.ai, vec![2, 3]);
    }

    fn charged_nuke_play() -> Play {
        let mut p = nuke_play(vec![0, 1]); // Warhead vs Tsunami
        p.g.grid[0] = game::Cell { owner: 0, count: 1 };
        p.g.grid[6 * 3 + 2] = game::Cell { owner: 1, count: 2 };
        p.g.recount_orbs_for_test();
        p.g.has_moved = vec![true, true];
        p.ai = vec![2, 2];
        p
    }

    #[test]
    fn ai_ability_action_takes_the_human_path() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = charged_nuke_play();
        p.g.nr.as_mut().unwrap().meter[0] = METER_MAX;
        p.ai_act(Some(ai::Action::Ability(nr::Ability::CarpetBomb, Target { cell: Some((3, 0)), ..Default::default() })), now, &mut sfx);
        assert!(!p.fx.is_empty(), "same animation as a human click");
        settle(&mut p, &mut now, &mut sfx);
        assert_eq!(p.g.at(3, 2).count, 1, "enemy lost an orb");
        assert_eq!(p.g.current, 1);
        assert_eq!(p.g.nr.as_ref().unwrap().meter[0], 0);
    }

    #[test]
    fn ai_illegal_action_falls_back_to_an_orb() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = charged_nuke_play(); // meter is empty, so the ability is illegal
        p.ai_act(Some(ai::Action::Ability(nr::Ability::CarpetBomb, Target { cell: Some((3, 0)), ..Default::default() })), now, &mut sfx);
        settle(&mut p, &mut now, &mut sfx);
        assert_eq!(p.g.current, 1, "the turn still moved on");
        assert!(p.g.orbs[0] > 1, "with a normal orb");
    }

    #[test]
    fn ai_vs_ai_nuclear_game_finishes() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = nuke_play(vec![0, 1]);
        p.ai = vec![2, 3];
        for _ in 0..20000 {
            if p.g.over && matches!(p.phase, Phase::Idle) { break; }
            now += 0.05;
            p.update(now, 0.05, Rect::new(0., 0., 100., 100.), &mut sfx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(p.g.over, "AI vs AI should finish");
    }

    /// Runs the frame loop until `done` or a generous number of frames; the AI thinks on another thread, so it also sleeps a little.
    fn run_until(p: &mut Play, now: &mut f64, sfx: &mut Sfx, done: impl Fn(&Play) -> bool) {
        for _ in 0..20000 {
            if done(p) { return; }
            *now += 0.05;
            p.update(*now, 0.05, Rect::new(0., 0., 100., 100.), sfx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the game never reached the expected state");
    }

    #[test]
    fn undo_after_a_nuclear_ai_turn_restores_the_position() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = nuke_play(vec![0, 1]);
        p.ai = vec![0, 2]; // you vs Easy AI
        p.g.nr.as_mut().unwrap().meter[1] = METER_MAX; // the AI will fire its ability when it can
        let (grid, meters) = (p.g.grid.clone(), p.g.nr.as_ref().unwrap().meter.clone());
        p.play_move(0, 0, now, &mut sfx);
        run_until(&mut p, &mut now, &mut sfx, |p| p.g.current == 0 && matches!(p.phase, Phase::Idle) && p.job.is_none() && p.ai_pending.is_none() && p.g.history.len() >= 2);
        p.undo();
        assert_eq!(p.g.current, 0, "back on the human's turn");
        assert_eq!(p.g.grid.iter().map(|c| (c.owner, c.count)).collect::<Vec<_>>(), grid.iter().map(|c| (c.owner, c.count)).collect::<Vec<_>>());
        assert_eq!(p.g.nr.as_ref().unwrap().meter, meters, "meters come back too");
    }

    #[test]
    fn nuclear_ai_games_finish_in_timed_mode_and_low_graphics() {
        for (timed, low) in [(60, false), (0, true), (60, true)] {
            let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
            let setup = Setup { modes: [2, 3, 0, 0, 0, 0, 0, 0], order: vec![0, 1], rows: 6, cols: 6, custom: false, timed, nuclear: true, nr_t: -10., grid_t: -10. };
            let mut p = Play::new(&setup);
            p.low = low;
            run_until(&mut p, &mut now, &mut sfx, |p| p.g.over && matches!(p.phase, Phase::Idle));
            assert!(p.g.over);
        }
    }

    #[test]
    fn nuclear_ability_turn_flows_through_play() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = nuke_play(vec![0, 1]); // Warhead vs Tsunami
        // give both players something on the board and charge Warhead
        p.g.grid[0] = game::Cell { owner: 0, count: 1 };
        p.g.grid[6 * 3 + 2] = game::Cell { owner: 1, count: 2 };
        p.g.recount_orbs_for_test();
        p.g.has_moved = vec![true, true];
        p.g.nr.as_mut().unwrap().meter[0] = METER_MAX;
        assert!(p.g.can_activate(0));
        p.card_click(0, now, &mut sfx); // CarpetBomb needs a target -> enters targeting
        assert!(p.targeting.is_some());
        p.target_click(3, 0, now, &mut sfx); // row 3
        settle(&mut p, &mut now, &mut sfx);
        assert_eq!(p.g.at(3, 2).count, 1, "enemy lost an orb");
        assert_eq!(p.g.current, 1, "ability cost the turn");
        assert!(p.targeting.is_none());
        assert_eq!(p.g.nr.as_ref().unwrap().meter[0], 0);
    }

    #[test]
    fn row_column_and_airstrike_flashes_follow_the_web() {
        let (mut sfx, now) = (Sfx::new(None, 0.), 0.);
        let mut p = nuke_play(vec![0, 1]);
        p.g.grid[0] = game::Cell { owner: 0, count: 1 };
        p.g.grid[6 * 3 + 2] = game::Cell { owner: 1, count: 2 };
        p.g.recount_orbs_for_test();
        p.g.has_moved = vec![true, true];
        p.g.nr.as_mut().unwrap().meter[0] = METER_MAX;
        p.card_click(0, now, &mut sfx);
        p.target_click(3, 0, now, &mut sfx); // Carpet Bomb on row 3
        assert_eq!(p.fx.len(), 1);
        assert!(p.flashes.is_empty(), "no generic ring: the web has its own animation");
        let f = &p.fx[0];
        assert_eq!(f.tint(3, 0, 0.0).map(|t| t.0), Some(0xff3355));
        assert!(f.tint(2, 0, 0.0).is_none(), "only the chosen row flashes");
        assert!(f.tint(3, 1, 0.02).is_none() && f.tint(3, 1, 0.05).is_some(), "cell c starts c x 30 ms late");
        assert!(f.tint(3, 0, 0.6).is_none(), "gone after 0.55 s");
        let (a0, a1) = (f.tint(3, 0, 0.0).unwrap().1, f.tint(3, 0, 0.3).unwrap().1);
        assert!((a0 - 0.55).abs() < 1e-6 && a1 < a0);
        let col_fx = Fx { kind: 1, c: 5, ..Default::default() };
        assert_eq!(col_fx.tint(2, 5, 0.06).map(|t| t.0), Some(0x2a7fff));
        assert!(col_fx.tint(2, 4, 0.06).is_none());
        let air = Fx { kind: 2, r: 1, c: 1, ..Default::default() };
        assert!((air.tint(1, 1, 0.0).unwrap().1 - 0.4).abs() < 1e-6);
        assert!(air.tint(1, 1, 0.36).unwrap().1 < 0.11 && air.tint(0, 1, 0.1).is_none());
    }

    #[test]
    fn single_cell_effects_follow_the_web_keyframes() {
        let ign = Fx { kind: 3, r: 2, c: 2, ..Default::default() };
        let f0 = ign.flash(2, 2, 0.).unwrap();
        assert_eq!((f0.0, f0.3), (0xff6633, false));
        assert!((f0.1 - 0.65).abs() < 1e-6 && (f0.2 - 1.1).abs() < 1e-6, "starts at 65 % and scale 1.1");
        assert!((ign.flash(2, 2, 0.25).unwrap().1 - 0.35).abs() < 1e-6, "35 % at the halfway keyframe");
        assert!(ign.flash(2, 2, 0.5).is_none() && ign.flash(2, 3, 0.1).is_none());
        let emb = Fx { kind: 4, r: 1, c: 1, ..Default::default() };
        assert_eq!(emb.flash_cells().iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), vec![(1, 1), (1, 2), (2, 1), (2, 2)]);
        assert!(emb.flash(1, 1, 0.1).unwrap().3 && !emb.flash(1, 1, 0.3).unwrap().3, "the outline lasts half the flash");
        assert!(emb.flash(2, 2, 0.1).is_none() && emb.flash(2, 2, 0.15).is_some(), "the far corner starts 120 ms late");
        let cor = Fx { kind: 6, r: 0, c: 0, ..Default::default() };
        assert!((cor.flash(0, 0, 0.).unwrap().2 - 0.92).abs() < 1e-6 && cor.flash(0, 0, 0.25).unwrap().2 > 0.97);
        assert_eq!(cor.flash(0, 0, 0.).unwrap().0, 0xaaff33);
    }

    #[test]
    fn ember_flames_and_corrode_drips_pick_the_right_cells() {
        let mut p = nuke_play(vec![0, 1]);
        let cols = p.g.cols;
        p.g.grid[0] = game::Cell { owner: 0, count: 1 };
        p.g.grid[1] = game::Cell { owner: 1, count: 2 };
        p.g.grid[cols] = game::Cell { owner: -1, count: 0 };
        p.g.grid[cols + 1] = game::Cell { owner: 1, count: 1 };
        let g = p.g.grid.clone();
        assert!(p.add_fx(Ability::Ember, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0xff6633, 0, &g, 0.));
        assert!(p.add_fx(Ability::Corrode, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0xaaff33, 0, &g, 0.));
        assert!(p.add_fx(Ability::Ignite, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0xff6633, 0, &g, 0.));
        assert!(p.add_fx(Ability::Infect, Target { cell: Some((0, 1)), second: None, ..Default::default() }, 0xaaff33, 0, &g, 0.));
        assert_eq!(p.fx[0].cells, vec![(0, 0)], "flames only from your own cells");
        assert_eq!(p.fx[1].cells, vec![(0, 1), (1, 1)], "drips only from enemy cells");
        assert!(p.fx[2].cells.is_empty() && p.fx[3].cells.is_empty());
        assert!(!p.add_fx(Ability::Decay, Target { cell: None, second: None, ..Default::default() }, 0, 0, &g, 0.), "other abilities keep the generic ring for now");
    }

    #[test]
    fn area_effects_pick_their_cells_from_the_board_before_the_ability() {
        let mut p = nuke_play(vec![0, 1]);
        let (rows, cols) = (p.g.rows, p.g.cols);
        for c in p.g.grid.iter_mut() { *c = game::Cell { owner: -1, count: 0 }; }
        let set = |p: &mut Play, r: usize, c: usize, owner: i8, count: u8| p.g.grid[r * cols + c] = game::Cell { owner, count };
        set(&mut p, 2, 2, 0, 3); set(&mut p, 1, 2, 0, 1); set(&mut p, 1, 3, 0, 1); // yours
        set(&mut p, 2, 3, 1, 1); set(&mut p, 3, 2, 1, 4); set(&mut p, 5, 5, 1, 2); // theirs
        let g = p.g.grid.clone();
        let delay = |f: &Fx, r: usize, c: usize| f.flashes.iter().find(|x| (x.0, x.1) == (r, c)).map(|x| x.2);
        // Creep claims empty and 1-orb enemy cells next to yours, 40 ms per step from your nearest cell
        assert!(p.add_fx(Ability::Creep, Target { cell: None, second: None, ..Default::default() }, 0x1fd97a, 0, &g, 0.));
        let creep = p.fx.pop().unwrap();
        assert!(delay(&creep, 2, 3).is_some() && delay(&creep, 3, 2).is_none() && delay(&creep, 5, 5).is_none());
        assert!(creep.flashes.iter().all(|f| (f.2 - 0.04).abs() < 1e-6));
        // Pandemic flashes every enemy cell, 45 ms per step from your nearest cell, and bursts from yours
        assert!(p.add_fx(Ability::Pandemic, Target { cell: None, second: None, ..Default::default() }, 0x1fd97a, 0, &g, 0.));
        let pan = p.fx.pop().unwrap();
        assert_eq!(pan.cells.len(), 3);
        assert!((delay(&pan, 2, 3).unwrap() - 0.045).abs() < 1e-6 && (delay(&pan, 5, 5).unwrap() - 0.27).abs() < 1e-6 && delay(&pan, 2, 2).is_none());
        // Undertow: each enemy cell touching yours drains into your weakest neighbour
        assert!(p.add_fx(Ability::Undertow, Target { cell: None, second: None, ..Default::default() }, 0x2a7fff, 0, &g, 0.));
        let ut = p.fx.pop().unwrap();
        assert_eq!(ut.pairs.len(), 2);
        assert!(ut.pairs.contains(&((2, 3), (1, 3))) && ut.pairs.contains(&((3, 2), (2, 2))));
        // Riptide flashes only the edges you hold: none yet, then the whole top row
        assert!(p.add_fx(Ability::Riptide, Target { cell: None, second: None, ..Default::default() }, 0x2a7fff, 0, &g, 0.));
        assert!(p.fx.pop().unwrap().flashes.is_empty());
        set(&mut p, 0, 4, 0, 1);
        let g2 = p.g.grid.clone();
        assert!(p.add_fx(Ability::Riptide, Target { cell: None, second: None, ..Default::default() }, 0x2a7fff, 0, &g2, 0.));
        let rip = p.fx.pop().unwrap();
        assert_eq!(rip.flashes.len(), cols);
        assert!((delay(&rip, 0, 3).unwrap() - 0.054).abs() < 1e-6 && delay(&rip, rows - 1, 0).is_none());
        // Overgrowth: the 3x3 around the target (clipped at the edge), spores from your cells in it or else the target
        assert!(p.add_fx(Ability::Overgrowth, Target { cell: Some((2, 2)), second: None, ..Default::default() }, 0x1fd97a, 0, &g, 0.));
        let og = p.fx.pop().unwrap();
        assert_eq!(og.flashes.len(), 9);
        assert!((delay(&og, 3, 3).unwrap() - 0.05).abs() < 1e-6 && delay(&og, 2, 2) == Some(0.));
        assert_eq!(og.cells.len(), 3);
        assert!(p.add_fx(Ability::Overgrowth, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0x1fd97a, 0, &g, 0.));
        let og = p.fx.pop().unwrap();
        assert_eq!((og.flashes.len(), og.cells.clone()), (4, vec![(0, 0)]));
        assert!(!p.add_fx(Ability::Overgrowth, Target { cell: None, second: None, ..Default::default() }, 0, 0, &g, 0.), "Overgrowth needs a target");
    }

    #[test]
    fn freeze_and_shield_effects_pick_their_cells() {
        let mut p = nuke_play(vec![0, 1]);
        let (rows, cols) = (p.g.rows, p.g.cols);
        for c in p.g.grid.iter_mut() { *c = game::Cell { owner: -1, count: 0 }; }
        let set = |p: &mut Play, r: usize, c: usize, owner: i8, count: u8| p.g.grid[r * cols + c] = game::Cell { owner, count };
        set(&mut p, 3, 3, 0, 1); set(&mut p, 3, 4, 0, 1); set(&mut p, 5, 0, 0, 1); // yours: a pair and a loner
        set(&mut p, 0, 0, 1, 1); set(&mut p, 4, 4, 1, 2); set(&mut p, 1, 1, 1, 3); // theirs: corner at 1 of 2, inner at 2 of 4, inner at 3 of 4
        let g = p.g.grid.clone();
        let delay = |f: &Fx, r: usize, c: usize| f.flashes.iter().find(|x| (x.0, x.1) == (r, c)).map(|x| x.2);
        // Absolute Zero flashes enemy cells one orb from exploding, rippling out from the board's middle
        assert!(p.add_fx(Ability::AbsoluteZero, Target { cell: None, second: None, ..Default::default() }, 0x00b4ff, 0, &g, 0.));
        let az = p.fx.pop().unwrap();
        assert!(delay(&az, 0, 0).is_some() && delay(&az, 1, 1).is_some() && delay(&az, 4, 4).is_none() && delay(&az, 3, 3).is_none());
        let far = ((rows as f32 / 2.) + (cols as f32 / 2.)) * 0.04;
        assert!((delay(&az, 0, 0).unwrap() - far).abs() < 1e-5);
        // Ice Wall and Static Field flash every cell of yours; Static Field adds one arc per neighbouring pair
        assert!(p.add_fx(Ability::IceWall, Target { cell: None, second: None, ..Default::default() }, 0x00ddff, 0, &g, 0.));
        let iw = p.fx.pop().unwrap();
        assert_eq!(iw.flashes.len(), 3);
        assert!((delay(&iw, 3, 3).unwrap() - 0.108).abs() < 1e-6);
        assert!(iw.flash(3, 3, 0.12).unwrap().3 && !iw.flash(3, 3, 0.37).unwrap().3, "the outline lasts half the flash");
        assert!(p.add_fx(Ability::StaticField, Target { cell: None, second: None, ..Default::default() }, 0xffcc00, 0, &g, 0.));
        let sf = p.fx.pop().unwrap();
        assert_eq!((sf.flashes.len(), sf.pairs.clone()), (3, vec![((3, 3), (3, 4))]));
        // Permafrost: the target at once, its neighbours 80 ms later (fewer at a corner)
        assert!(p.add_fx(Ability::Permafrost, Target { cell: Some((1, 1)), second: None, ..Default::default() }, 0x00ddff, 0, &g, 0.));
        let pf = p.fx.pop().unwrap();
        assert_eq!(pf.flashes.len(), 5);
        assert_eq!((delay(&pf, 1, 1), delay(&pf, 1, 2)), (Some(0.), Some(0.08)));
        assert!(p.add_fx(Ability::Permafrost, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0x00ddff, 0, &g, 0.));
        assert_eq!(p.fx.pop().unwrap().flashes.len(), 3);
        assert!(pf.flash(1, 1, 0.3).unwrap().1 < 0.65 && pf.flash(1, 1, 0.61).is_none(), "0.6 s long");
        assert!(!p.add_fx(Ability::Permafrost, Target { cell: None, second: None, ..Default::default() }, 0, 0, &g, 0.), "Permafrost needs a target");
    }

    #[test]
    fn movement_effects_pick_their_cells() {
        let mut p = nuke_play(vec![0, 1]);
        let cols = p.g.cols;
        for c in p.g.grid.iter_mut() { *c = game::Cell { owner: -1, count: 0 }; }
        let set = |p: &mut Play, r: usize, c: usize, owner: i8, count: u8| p.g.grid[r * cols + c] = game::Cell { owner, count };
        set(&mut p, 2, 2, 0, 1); set(&mut p, 2, 3, 0, 1); set(&mut p, 3, 2, 0, 2); // yours
        set(&mut p, 3, 3, 1, 1); set(&mut p, 1, 1, 1, 3); set(&mut p, 5, 5, 1, 1); // theirs
        let g = p.g.grid.clone();
        let has = |f: &Fx, r: usize, c: usize| f.flashes.iter().any(|x| (x.0, x.1) == (r, c));
        // Phantom Step: the destination flashes with the effect, the source on its own timer
        assert!(p.add_fx(Ability::PhantomStep, Target { cell: Some((0, 0)), second: Some((2, 2)), ..Default::default() }, 0xcc44ff, 0, &g, 0.));
        let (dst, src) = (p.fx.pop().unwrap(), p.fx.pop().unwrap());
        assert_eq!((src.kind, dst.kind, dst.pairs.clone()), (17, 16, vec![((2, 2), (0, 0))]));
        assert!(has(&dst, 0, 0) && has(&src, 2, 2) && !has(&dst, 2, 2));
        assert!((dst.flash(0, 0, 0.).unwrap().2 - 0.7).abs() < 1e-6, "the destination pops in from scale 0.7");
        assert!(src.flash(2, 2, 0.39).is_some() && src.flash(2, 2, 0.41).is_none(), "the source fades for 0.4 s");
        // Swap needs both cells and flashes both
        assert!(!p.add_fx(Ability::Swap, Target { cell: Some((0, 0)), second: None, ..Default::default() }, 0, 0, &g, 0.));
        assert!(p.add_fx(Ability::Swap, Target { cell: Some((0, 0)), second: Some((5, 5)), ..Default::default() }, 0xcc44ff, 0, &g, 0.));
        let sw = p.fx.pop().unwrap();
        assert!(has(&sw, 0, 0) && has(&sw, 5, 5) && sw.pairs == vec![((5, 5), (0, 0))]);
        // Void Rift: the 2x2 flashes, yours with the boost look and the rest with the erase look
        assert!(p.add_fx(Ability::VoidRift, Target { cell: Some((2, 2)), second: None, ..Default::default() }, 0xcc44ff, 0, &g, 0.));
        let vr = p.fx.pop().unwrap();
        assert_eq!(vr.flashes.len(), 4);
        assert_eq!(vr.cells, vec![(2, 2), (2, 3), (3, 2)]);
        assert!((vr.flash(2, 2, 0.).unwrap().1 - 0.45).abs() < 1e-6 && (vr.flash(3, 3, 0.08).unwrap().1 - 0.6).abs() < 1e-6, "boost 45 %, erase 60 %");
        assert!((vr.flash(3, 3, 0.08).unwrap().2 - 0.85).abs() < 1e-6, "erase shrinks to 0.85 first");
        assert!(p.add_fx(Ability::VoidRift, Target { cell: Some((5, 5)), second: None, ..Default::default() }, 0, 0, &g, 0.));
        assert_eq!(p.fx.pop().unwrap().flashes.len(), 1, "clipped at the board edge");
        // Encircle flashes enemy cells with one of your cells around them (8 directions), rings at three or more
        assert!(p.add_fx(Ability::Encircle, Target { cell: None, second: None, ..Default::default() }, 0xff6633, 0, &g, 0.));
        let en = p.fx.pop().unwrap();
        assert!(has(&en, 3, 3) && has(&en, 1, 1) && !has(&en, 5, 5) && !has(&en, 2, 2));
        assert_eq!(en.cells, vec![(3, 3)], "(3,3) has three of yours around it, (1,1) only one");
        assert!((en.flash(3, 3, (3 + 3) as f64 * 0.018 + 0.001).unwrap().2 - 1.12).abs() < 0.01);
    }

    #[test]
    fn full_board_effects_follow_the_web() {
        let mut p = nuke_play(vec![0, 1]);
        let cols = p.g.cols;
        for c in p.g.grid.iter_mut() { *c = game::Cell { owner: -1, count: 0 }; }
        let set = |p: &mut Play, r: usize, c: usize, owner: i8, count: u8| p.g.grid[r * cols + c] = game::Cell { owner, count };
        set(&mut p, 0, 0, 0, 1);
        set(&mut p, 1, 1, 1, 3); set(&mut p, 1, 2, 1, 1); set(&mut p, 1, 3, 1, 2); set(&mut p, 4, 4, 1, 1); // theirs
        let g = p.g.grid.clone();
        let delay = |f: &Fx, r: usize, c: usize| f.flashes.iter().find(|x| (x.0, x.1) == (r, c)).map(|x| x.2);
        // Detonation Wave: only enemy cells one orb from exploding, rippling by (r + c) x 18 ms
        assert!(p.add_fx(Ability::DetonationWave, Target::default(), 0xff3355, 0, &g, 0.));
        let dw = p.fx.pop().unwrap();
        assert_eq!(dw.cells, vec![(1, 1)]);
        assert!((delay(&dw, 1, 1).unwrap() - 0.036).abs() < 1e-6 && delay(&dw, 1, 2).is_none());
        // Decay spreads through the connected enemy cells, 55 ms per step, and not to cells that are cut off
        assert!(p.add_fx(Ability::Decay, Target { cell: Some((1, 1)), ..Default::default() }, 0xaaff33, 0, &g, 0.));
        let dc = p.fx.pop().unwrap();
        assert_eq!((delay(&dc, 1, 1), delay(&dc, 1, 2)), (Some(0.), Some(0.055)));
        assert!((delay(&dc, 1, 3).unwrap() - 0.11).abs() < 1e-6 && delay(&dc, 4, 4).is_none() && delay(&dc, 0, 0).is_none());
        assert!(!p.add_fx(Ability::Decay, Target::default(), 0, 0, &g, 0.), "Decay needs a target");
        // Blackout: the hit player's card goes dark, the screen is swept by darkness
        assert!(!p.add_fx(Ability::Blackout, Target::default(), 0, 0, &g, 0.));
        assert!(p.add_fx(Ability::Blackout, Target { player: Some(1), ..Default::default() }, 0xff3355, 0, &g, 0.));
        let bo = p.fx.pop().unwrap();
        assert_eq!((bo.r, bo.c), (1, 0));
        assert!((bo.card_dark(1, 0.).unwrap() - 0.8).abs() < 1e-6 && bo.card_dark(0, 0.).is_none(), "only the hit player's card");
        assert!((bo.card_dark(1, 0.24).unwrap() - 0.95).abs() < 1e-6 && bo.card_dark(1, 0.61).is_none());
        assert!(bo.overlay_alpha(0.).abs() < 1e-6 && (bo.overlay_alpha(0.175) - 0.65).abs() < 1e-4 && (bo.overlay_alpha(0.42) - 0.45).abs() < 1e-4 && bo.overlay_alpha(0.71) == 0.);
    }

    #[test]
    fn nuclear_airstrike_chain_ends_the_ability_turn() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let mut p = nuke_play(vec![0, 1]);
        p.g.grid[6 * 3 + 3] = game::Cell { owner: 1, count: 1 };
        p.g.grid[6 * 5 + 5] = game::Cell { owner: 1, count: 1 }; // keeps player 1 alive
        p.g.grid[0] = game::Cell { owner: 0, count: 1 };
        p.g.recount_orbs_for_test();
        p.g.has_moved = vec![true, true];
        p.g.nr.as_mut().unwrap().meter[0] = METER_MAX;
        p.g.nr.as_mut().unwrap().ability_idx[0] = 1; // Airstrike
        p.card_click(0, now, &mut sfx);
        p.target_click(3, 3, now, &mut sfx);
        settle(&mut p, &mut now, &mut sfx);
        assert_eq!(p.g.at(3, 3).count, 0, "target cell exploded");
        assert!(p.g.max_combo >= 1);
        assert_eq!(p.g.current, 1);
    }

    #[test]
    fn online_nuclear_ability_reaches_the_other_client() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let r = room_nr();
        let mut host = Play::new_online(&r, 0, "host", true, 0.);
        let mut guest = Play::new_online(&r, 1, "guest", false, 0.);
        assert!(host.g.nr.is_some() && guest.g.nr.is_some(), "config.nuclearMode enables the mode");
        // shared position: A has a cell, B has two; A's meter is full
        host.g.grid[0] = game::Cell { owner: 0, count: 1 };
        host.g.grid[6 * 3 + 2] = game::Cell { owner: 1, count: 2 };
        host.g.grid[6 * 3 + 4] = game::Cell { owner: 1, count: 1 };
        host.g.recount_orbs_for_test();
        host.g.has_moved = vec![true, true];
        host.g.nr.as_mut().unwrap().meter[0] = METER_MAX;
        let sync = serialize(&host.g, 2, "host", None, &[], None);
        guest.load_state(&sync);
        assert_eq!(guest.g.nr.as_ref().unwrap().meter[0], METER_MAX);
        host.seq = 2; guest.seq = 2;
        // host activates Carpet Bomb on row 3
        host.card_click(0, now, &mut sfx);
        host.target_click(3, 0, now, &mut sfx);
        settle(&mut host, &mut now, &mut sfx);
        let ps = pushes(&mut host);
        assert_eq!(ps.len(), 1);
        assert!(ps[0]["move"].is_null(), "abilities are state updates, not moves");
        assert_eq!(ps[0]["pendingAbility"]["abilId"], "carpet_bomb");
        assert_eq!(ps[0]["pendingAbility"]["target"]["r"], 3);
        guest.inbox.push_back(ps[0].clone());
        settle(&mut guest, &mut now, &mut sfx);
        assert_eq!(host.g.grid, guest.g.grid);
        assert_eq!(guest.g.current, 1);
        assert_eq!(guest.g.nr.as_ref().unwrap().meter[0], 0);
        assert_eq!(guest.g.nr.as_ref().unwrap().ability_idx[0], 1);
        assert!(!guest.flashes.is_empty() || !guest.fx.is_empty(), "the guest sees the ability");
    }

    #[test]
    fn online_nuclear_chain_replays_with_marks_and_meters_in_sync() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let r = room_nr();
        let mut host = Play::new_online(&r, 0, "host", true, 0.);
        let mut guest = Play::new_online(&r, 1, "guest", false, 0.);
        // a frozen cell and an ignite mark that the replayed chain must respect
        host.g.grid[6 * 2 + 2] = game::Cell { owner: 1, count: 2 };
        host.g.grid[0] = game::Cell { owner: 0, count: 1 };
        host.g.grid[1] = game::Cell { owner: 1, count: 1 };
        host.g.recount_orbs_for_test();
        host.g.has_moved = vec![true, true];
        host.g.nr.as_mut().unwrap().cells[6 * 2 + 2].frozen = 2;
        host.g.nr.as_mut().unwrap().cells[6 * 2 + 2].cryo = true;
        host.g.nr.as_mut().unwrap().cells[6 * 2 + 2].frozen_by = 1;
        guest.load_state(&serialize(&host.g, 2, "host", None, &[], None));
        host.seq = 2; guest.seq = 2;
        host.play_move(0, 0, now, &mut sfx); // corner explodes: converts (0,1)
        settle(&mut host, &mut now, &mut sfx);
        let ps = pushes(&mut host);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0]["move"]["r"], 0);
        guest.inbox.push_back(ps[0].clone());
        settle(&mut guest, &mut now, &mut sfx);
        assert_eq!(host.g.grid, guest.g.grid);
        assert_eq!(host.g.nr.as_ref().unwrap().cells, guest.g.nr.as_ref().unwrap().cells);
        assert_eq!(host.g.nr.as_ref().unwrap().meter, guest.g.nr.as_ref().unwrap().meter);
        assert!(host.g.nr.as_ref().unwrap().meter[0] > 0, "the chain charged the meter");
        assert_eq!(host.g.current, guest.g.current);
    }

    #[test]
    fn nuclear_rematch_resets_meters_and_marks() {
        let now = 0.;
        let r = room_nr();
        let mut host = Play::new_online(&r, 0, "host", true, 0.);
        let mut guest = Play::new_online(&r, 1, "guest", false, 0.);
        for p in [&mut host, &mut guest] {
            p.g.over = true;
            let nr = p.g.nr.as_mut().unwrap();
            nr.meter = vec![80, 40]; nr.ability_idx = vec![2, 1]; nr.cells[5].frozen = 2;
        }
        host.do_rematch(now);
        let st = pushes(&mut host).pop().unwrap();
        assert_eq!(st["nrMeter"], serde_json::json!([0, 0]));
        guest.apply_rematch(&st, now);
        let nr = guest.g.nr.as_ref().unwrap();
        assert_eq!((nr.meter.clone(), nr.ability_idx.clone()), (vec![0, 0], vec![0, 0]));
        assert_eq!(nr.cells[5].frozen, 0);
        assert!(host.g.nr.is_some() && !host.g.over && !guest.g.over);
    }

    #[test]
    fn declined_rematch_is_cleared_and_announced() {
        let mut p = Play::new_online(&room(false), 0, "host", true, 0.);
        p.g.over = true;
        p.on_rematch(serde_json::json!({ "0": "yes", "1": "no" }), 1.);
        assert!(p.toast.0.contains("declined"));
        assert!(p.cmds.iter().any(|c| matches!(c, Cmd::ClearRematch)));
    }

    #[test]
    fn timed_out_player_is_removed_by_that_player_only() {
        let (mut sfx, mut now) = (Sfx::new(None, 0.), 0.);
        let r = room(true);
        let mut me = Play::new_online(&r, 0, "host", true, 0.);   // my clock runs out on my turn
        let mut other = Play::new_online(&r, 1, "guest", false, 0.);
        me.clocks = vec![0.01, 60.];
        other.clocks = vec![0.01, 60.];
        for _ in 0..200 {
            now += 0.02;
            if matches!(me.phase, Phase::Idle) && me.g.over { break; }
            me.update(now, 0.02, Rect::new(0., 0., 100., 100.), &mut sfx);
            if matches!(other.phase, Phase::Idle) { other.update(now, 0.02, Rect::new(0., 0., 100., 100.), &mut sfx); }
            if me.g.over { break; }
        }
        assert!(me.g.eliminated[0] && me.g.over, "player 0 timed out");
        assert!(!other.g.eliminated[0], "the other client waits for the state instead");
        let st = pushes(&mut me).pop().expect("pushes the elimination");
        other.inbox.push_back(st);
        settle(&mut other, &mut now, &mut sfx);
        assert!(other.g.eliminated[0] && other.g.over);
    }
}
