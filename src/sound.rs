//! Synthesised SFX, same recipes as chain-reaction-sfx.js, rendered once into sample buffers.
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStreamHandle, Source};
use std::f32::consts::TAU;
use std::collections::HashMap;
use std::time::Instant;
use crate::nr::Ability;

const SR: u32 = 44100;

fn exp_ramp(a: f32, b: f32, t: f32, dur: f32) -> f32 { a * (b / a).powf((t / dur).clamp(0., 1.)) }
fn tri(p: f32) -> f32 { 2. * (2. * (p - (p + 0.5).floor())).abs() - 1. }

fn place() -> Vec<f32> {
    let n = (SR as f32 * 0.06) as usize;
    let a = { let rc = 1. / (TAU * 6000.); rc / (rc + 1. / SR as f32) }; // one-pole highpass @ 6 kHz
    let (mut px, mut py) = (0., 0.);
    (0..n).map(|i| {
        let t = i as f32 / SR as f32;
        let x: f32 = [205., 310., 412., 518., 723., 989.].iter()
            .map(|f| if (t * f).fract() < 0.5 { 1. } else { -1. }).sum::<f32>() / 6.;
        let y = a * (py + x - px);
        px = x; py = y;
        y * if t < 0.055 { exp_ramp(0.18, 0.0001, t, 0.055) } else { 0. }
    }).collect()
}

fn explode() -> Vec<f32> {
    let n = (SR as f32 * 0.1) as usize;
    let mut phase = 0.;
    (0..n).map(|i| {
        let t = i as f32 / SR as f32;
        phase += TAU * if t < 0.08 { exp_ramp(780., 120., t, 0.08) } else { 120. } / SR as f32;
        let env = if t < 0.005 { 0.32 * t / 0.005 } else { exp_ramp(0.32, 0.0001, t - 0.005, 0.085) };
        phase.sin() * env
    }).collect()
}

fn win() -> Vec<f32> {
    let notes = [523.25f32, 659.25, 783.99, 1046.5];
    let mut out = vec![0f32; (SR as f32 * (0.13 * 3. + 0.62)) as usize];
    for (k, f) in notes.iter().enumerate() {
        let dur = if k == 3 { 0.6 } else { 0.18 };
        let start = (SR as f32 * 0.13 * k as f32) as usize;
        for i in 0..(SR as f32 * dur) as usize {
            let t = i as f32 / SR as f32;
            let env = if t < 0.01 { 0.38 * t / 0.01 } else { exp_ramp(0.38, 0.0001, t - 0.01, dur - 0.01) };
            out[start + i] += (tri(t * f) + (TAU * t * f * 2.).sin()) * env;
        }
    }
    out
}

/// Chat ping: 880 Hz sine, 0.2 s, peak 0.15 (the web's playChatPing).
fn ping() -> Vec<f32> {
    (0..(SR as f32 * 0.2) as usize).map(|i| { let t = i as f32 / SR as f32; (TAU * 880. * t).sin() * exp_ramp(0.15, 0.0001, t, 0.2) }).collect()
}

pub struct Sfx { h: Option<OutputStreamHandle>, place: Vec<f32>, explode: Vec<f32>, win: Vec<f32>, ping: Vec<f32>, abil: HashMap<&'static str, Vec<f32>>, last_explode: Instant, pub vol: f32 }

impl Sfx {
    pub fn new(h: Option<OutputStreamHandle>, vol: f32) -> Self {
        Sfx { h, place: place(), explode: explode(), win: win(), ping: ping(), abil: nr_sounds(), last_explode: Instant::now(), vol }
    }
    fn go(&self, s: &[f32]) {
        if let Some(h) = &self.h {
            let _ = h.play_raw(SamplesBuffer::new(1, SR, s.to_vec()).amplify(self.vol).convert_samples());
        }
    }
    pub fn place(&self) { self.go(&self.place) }
    pub fn win(&self) { self.go(&self.win) }
    pub fn ping(&self) { self.go(&self.ping) }
    pub fn ability(&self, a: Ability) { if let Some(b) = self.abil.get(a.id()) { self.go_scaled(b, 0.35) } }
    fn go_scaled(&self, s: &[f32], k: f32) {
        if let Some(h) = &self.h {
            let _ = h.play_raw(SamplesBuffer::new(1, SR, s.to_vec()).amplify(self.vol * k).convert_samples());
        }
    }
    pub fn explode(&mut self) { // one at a time, like the web version
        if self.last_explode.elapsed().as_secs_f32() > 0.1 { self.last_explode = Instant::now(); self.go(&self.explode) }
    }
}

// ---------- Nuclear Reaction ability sounds (ports of chain-reaction-nr-sfx.js) ----------
#[derive(Clone, Copy)]
enum Wave { Sine, Tri, Saw, Square }
#[derive(Clone, Copy)]
enum Filt { Band, Low, High }

struct Mix { buf: Vec<f32>, rng: u32, end: usize }

impl Mix {
    fn new() -> Mix { Mix { buf: vec![0.; (SR as f32 * 1.6) as usize], rng: 0x2545F491, end: 0 } }
    fn rnd(&mut self) -> f32 { self.rng ^= self.rng << 13; self.rng ^= self.rng >> 17; self.rng ^= self.rng << 5; (self.rng as f32 / u32::MAX as f32) * 2. - 1. }
    fn add(&mut self, start: f32, i: usize, v: f32) {
        let k = (start * SR as f32) as usize + i;
        if k < self.buf.len() { self.buf[k] += v; self.end = self.end.max(k + 1); }
    }
    /// Oscillator with attack/decay; `f1` != `f0` sweeps exponentially over attack+decay.
    fn tone(&mut self, t: f32, f0: f32, f1: f32, w: Wave, vol: f32, attack: f32, decay: f32) {
        let dur = attack + decay;
        let n = ((dur + 0.03) * SR as f32) as usize;
        let mut phase = 0f32;
        for i in 0..n {
            let x = i as f32 / SR as f32;
            if x > dur { break; }
            let f = if (f1 - f0).abs() < 1e-3 { f0 } else { f0 * (f1.max(0.01) / f0).powf((x / dur).clamp(0., 1.)) };
            phase += f / SR as f32;
            let p = phase.fract();
            let s = match w { Wave::Sine => (TAU * phase).sin(), Wave::Tri => tri(p), Wave::Saw => 2. * p - 1., Wave::Square => if p < 0.5 { 1. } else { -1. } };
            let env = if x < attack { 0.0001 + (vol - 0.0001) * x / attack.max(1e-6) } else { exp_ramp(vol, 0.0001, x - attack, decay) };
            self.add(t, i, s * env);
        }
    }
    fn noise(&mut self, t: f32, dur: f32, ft: Filt, freq: f32, vol: f32) {
        let n = (dur * SR as f32).ceil() as usize;
        // RBJ biquad like Web Audio (Q = 1; low/high-pass resonance 1 dB)
        let w0 = TAU * freq / SR as f32;
        let (sn, cs) = (w0.sin(), w0.cos());
        let (b0, b1, b2, a0, a1, a2) = match ft {
            Filt::Band => { let a = sn / 2.; (a, 0., -a, 1. + a, -2. * cs, 1. - a) }
            Filt::Low => { let a = sn / (2. * 1.122); ((1. - cs) / 2., 1. - cs, (1. - cs) / 2., 1. + a, -2. * cs, 1. - a) }
            Filt::High => { let a = sn / (2. * 1.122); ((1. + cs) / 2., -(1. + cs), (1. + cs) / 2., 1. + a, -2. * cs, 1. - a) }
        };
        let (b0, b1, b2, a1, a2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);
        let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
        for i in 0..n {
            let x = self.rnd();
            let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1; x1 = x; y2 = y1; y1 = y;
            let env = exp_ramp(vol, 0.0001, i as f32 / SR as f32, dur);
            self.add(t, i, y * env);
        }
    }
    fn done(mut self) -> Vec<f32> { self.buf.truncate(self.end); self.buf }
}

fn nr_sounds() -> HashMap<&'static str, Vec<f32>> {
    use Filt::*; use Wave::*;
    let mut all: HashMap<&'static str, Vec<f32>> = HashMap::new();
    let mut make = |id: &'static str, f: &dyn Fn(&mut Mix)| { let mut m = Mix::new(); f(&mut m); all.insert(id, m.done()); };
    let t = 0.0;
    make("carpet_bomb", &|m| for i in 0..5 { let ti = t + i as f32 * 0.07; m.tone(ti, 110., 35., Sine, 0.45, 0.005, 0.10); m.noise(ti, 0.05, Band, 800. + i as f32 * 100., 0.18); });
    make("airstrike", &|m| { m.tone(t, 1400., 200., Sine, 0.22, 0.01, 0.22); m.tone(t + 0.20, 180., 35., Sine, 0.70, 0.005, 0.28); m.noise(t + 0.20, 0.09, Low, 3000., 0.35); });
    make("detonation_wave", &|m| { m.tone(t, 60., 140., Saw, 0.35, 0.01, 0.16); m.tone(t + 0.14, 140., 40., Sine, 0.50, 0.005, 0.30); m.noise(t, 0.12, Band, 1800., 0.25); m.noise(t + 0.06, 0.18, Low, 600., 0.20); });
    make("undertow", &|m| { m.noise(t, 0.35, Band, 900., 0.26); m.tone(t, 180., 80., Sine, 0.22, 0.02, 0.32); });
    make("tidal_wave", &|m| { m.noise(t, 0.50, Band, 600., 0.30); m.tone(t, 80., 280., Sine, 0.45, 0.04, 0.42); m.tone(t + 0.08, 120., 60., Sine, 0.28, 0.02, 0.38); });
    make("riptide", &|m| { m.noise(t, 0.55, Band, 700., 0.24); m.tone(t, 100., 320., Sine, 0.32, 0.06, 0.50); m.noise(t + 0.48, 0.12, Low, 2000., 0.38); m.tone(t + 0.48, 280., 50., Sine, 0.45, 0.005, 0.18); });
    make("overgrowth", &|m| for (i, f) in [220., 277., 330., 415., 494.].iter().enumerate() { let ti = t + i as f32 * 0.055; m.tone(ti, *f, *f, Sine, 0.17, 0.015, 0.22); m.tone(ti, f * 1.5, f * 1.5, Tri, 0.07, 0.015, 0.18); });
    make("creep", &|m| for i in 0..4 { let (ti, k) = (t + i as f32 * 0.06, i as f32); m.tone(ti, 160. + k * 30., 80. + k * 20., Tri, 0.18, 0.01, 0.14); m.noise(ti, 0.06, Band, 400. + k * 80., 0.10); });
    make("pandemic", &|m| { for f in [110., 131., 165.] { m.tone(t, f, f, Saw, 0.11, 0.02, 0.55); } m.noise(t + 0.05, 0.44, High, 3500., 0.13); m.tone(t, 55., 45., Sine, 0.28, 0.03, 0.50); });
    make("surge", &|m| { for i in 0..6 { m.noise(t + i as f32 * 0.032, 0.025, Band, 2000. + i as f32 * 400., 0.18); } m.tone(t, 300., 1200., Saw, 0.16, 0.04, 0.22); m.tone(t + 0.1, 600., 2400., Square, 0.09, 0.02, 0.12); });
    make("static_field", &|m| { m.noise(t, 0.05, High, 4000., 0.32); m.tone(t + 0.04, 180., 180., Saw, 0.11, 0.01, 0.30); m.tone(t + 0.04, 183., 183., Saw, 0.11, 0.01, 0.30); });
    make("blackout", &|m| { m.noise(t, 0.06, High, 5000., 0.38); m.tone(t, 800., 60., Saw, 0.26, 0.005, 0.35); for i in 0..3 { m.noise(t + 0.08 + i as f32 * 0.05, 0.03, Band, 2500. - i as f32 * 400., 0.16); } });
    make("phantom_step", &|m| { m.tone(t, 600., 100., Sine, 0.28, 0.003, 0.10); m.noise(t, 0.06, Band, 1200., 0.20); m.tone(t + 0.12, 100., 500., Sine, 0.23, 0.005, 0.12); m.noise(t + 0.12, 0.06, Band, 1500., 0.18); m.tone(t + 0.10, 880., 880., Tri, 0.11, 0.01, 0.20); m.tone(t + 0.14, 1108., 1108., Tri, 0.07, 0.01, 0.16); });
    make("swap", &|m| { m.tone(t, 400., 80., Sine, 0.26, 0.004, 0.10); m.noise(t, 0.05, Band, 900., 0.17); m.tone(t + 0.10, 80., 400., Sine, 0.26, 0.004, 0.10); m.noise(t + 0.10, 0.05, Band, 1400., 0.17); });
    make("void_rift", &|m| { m.tone(t, 50., 180., Saw, 0.38, 0.01, 0.38); m.tone(t, 75., 270., Saw, 0.22, 0.01, 0.38); m.tone(t + 0.06, 1600., 400., Sine, 0.13, 0.01, 0.28); m.noise(t + 0.02, 0.28, Band, 600., 0.18); m.noise(t + 0.30, 0.10, Low, 2000., 0.28); });
    make("permafrost", &|m| { for (i, f) in [1200., 1600., 2100., 2800.].iter().enumerate() { m.tone(t + i as f32 * 0.04, *f, *f, Tri, 0.15, 0.005, 0.08); } m.noise(t, 0.28, High, 5000., 0.13); });
    make("ice_wall", &|m| { m.tone(t, 320., 80., Tri, 0.32, 0.005, 0.18); m.tone(t, 2400., 2400., Tri, 0.11, 0.008, 0.22); m.tone(t + 0.02, 3200., 3200., Tri, 0.07, 0.008, 0.18); m.noise(t + 0.05, 0.32, High, 4000., 0.09); });
    make("absolute_zero", &|m| { m.tone(t, 180., 60., Sine, 0.42, 0.01, 0.55); for i in 0..8 { let f = 800. + i as f32 * 220.; m.tone(t + i as f32 * 0.04, f, f, Tri, 0.11, 0.003, 0.06); } m.noise(t + 0.10, 0.50, High, 6000., 0.11); });
    make("ignite", &|m| { m.tone(t, 280., 80., Sine, 0.42, 0.008, 0.18); m.noise(t + 0.02, 0.25, Band, 1200., 0.20); m.noise(t + 0.08, 0.18, High, 3000., 0.13); });
    make("ember", &|m| { m.tone(t, 380., 180., Tri, 0.28, 0.005, 0.12); m.tone(t, 760., 760., Tri, 0.11, 0.005, 0.08); m.noise(t + 0.05, 0.22, Band, 800., 0.13); });
    make("encircle", &|m| { m.noise(t, 0.45, Band, 700., 0.26); m.tone(t, 120., 280., Saw, 0.20, 0.03, 0.42); for i in 0..4 { m.noise(t + i as f32 * 0.07, 0.06, Band, 1500. + i as f32 * 300., 0.15); } });
    make("corrode", &|m| { m.noise(t, 0.30, Band, 2500., 0.28); m.noise(t + 0.05, 0.22, High, 4000., 0.18); for i in 0..4 { let k = i as f32; m.tone(t + k * 0.05, 300. - k * 40., 150. - k * 20., Sine, 0.13, 0.006, 0.06); } });
    make("infect", &|m| { m.tone(t, 200., 70., Sine, 0.30, 0.005, 0.15); m.noise(t, 0.08, Band, 600., 0.20); m.noise(t + 0.06, 0.32, Band, 1800., 0.15); m.tone(t + 0.04, 900., 400., Tri, 0.09, 0.01, 0.25); });
    make("decay", &|m| { m.tone(t, 240., 60., Saw, 0.38, 0.005, 0.22); m.noise(t, 0.10, Low, 2000., 0.26); for i in 0..6 { let (ti, k) = (t + 0.06 + i as f32 * 0.045, i as f32); m.noise(ti, 0.05, Band, 1400. + k * 180., 0.14); m.tone(ti, 180. - k * 15., 60., Sine, 0.11, 0.005, 0.08); } });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_24_ability_sounds_render_cleanly() {
        let s = nr_sounds();
        assert_eq!(s.len(), 24);
        for a in crate::nr::CHARS.iter().flat_map(|(_, abs)| abs.iter()) {
            let b = s.get(a.id()).unwrap_or_else(|| panic!("missing sound for {}", a.id()));
            assert!(b.len() > (SR as f32 * 0.1) as usize && b.len() < (SR as f32 * 1.5) as usize, "{} length {}", a.id(), b.len());
            assert!(b.iter().all(|x| x.is_finite()), "{} has NaN/inf", a.id());
            let peak = b.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.05, "{} is silent (peak {peak})", a.id());
            assert!(peak < 4.0, "{} is far too loud (peak {peak})", a.id());
        }
    }
}
