//! Nuclear Reaction mode rules: per-cell status effects, chain hooks, meter, round processing and the
//! 24 abilities. Ported from chain-reaction.js (the code is the reference, not the README).
use crate::game::{crit, neighbors, Game};

pub const METER_MAX: i32 = 100;
const METER_PER_COMBO: f64 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NrCell {
    pub frozen: u8,
    pub infect: i8,
    pub backdraft: i8,
    pub ignite: u8,
    pub cryo: bool,
    pub frozen_by: i8,
    pub ignite_owner: i8,
    pub abs_zero: bool,
    pub air: i8, // transient: spread colour override (_airstrikeOwner)
}
impl Default for NrCell {
    fn default() -> Self { NrCell { frozen: 0, infect: -1, backdraft: -1, ignite: 0, cryo: false, frozen_by: -1, ignite_owner: -1, abs_zero: false, air: -1 } }
}

#[derive(Clone, Debug)]
pub struct Nr {
    pub cells: Vec<NrCell>,
    pub chars: Vec<usize>, // character per player = its colour index (0 Warhead .. 7 Venom)
    pub meter: Vec<i32>,
    pub ability_idx: Vec<usize>,
    pub blackout: Vec<bool>,
    pub surge: Vec<u8>,
    pub ice_wall: Vec<bool>,
    pub static_field: Vec<bool>,
    pub surge_free: bool,
    pub surge_used: u8,
    pub round_start_orbs: Vec<i32>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ability {
    CarpetBomb, Airstrike, DetonationWave, Undertow, TidalWave, Riptide, Overgrowth, Creep, Pandemic,
    Surge, StaticField, Blackout, PhantomStep, Swap, VoidRift, Permafrost, IceWall, AbsoluteZero,
    Ignite, Ember, Encircle, Corrode, Infect, Decay,
}
use Ability::*;

pub const CHARS: [(&str, [Ability; 3]); 8] = [
    ("Warhead", [CarpetBomb, Airstrike, DetonationWave]),
    ("Tsunami", [Undertow, TidalWave, Riptide]),
    ("Blight", [Overgrowth, Creep, Pandemic]),
    ("Voltage", [Surge, StaticField, Blackout]),
    ("Phantom", [PhantomStep, Swap, VoidRift]),
    ("Cryo", [Permafrost, IceWall, AbsoluteZero]),
    ("Napalm", [Ignite, Ember, Encircle]),
    ("Venom", [Corrode, Infect, Decay]),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Targeting { None, Row, Col, CellAny, CellEnemy, Cell2Own, Cell2Any, Player }

impl Ability {
    pub fn id(self) -> &'static str {
        match self {
            CarpetBomb => "carpet_bomb", Airstrike => "airstrike", DetonationWave => "detonation_wave", Undertow => "undertow",
            TidalWave => "tidal_wave", Riptide => "riptide", Overgrowth => "overgrowth", Creep => "creep", Pandemic => "pandemic",
            Surge => "surge", StaticField => "static_field", Blackout => "blackout", PhantomStep => "phantom_step", Swap => "swap",
            VoidRift => "void_rift", Permafrost => "permafrost", IceWall => "ice_wall", AbsoluteZero => "absolute_zero",
            Ignite => "ignite", Ember => "ember", Encircle => "encircle", Corrode => "corrode", Infect => "infect", Decay => "decay",
        }
    }
    pub fn from_id(s: &str) -> Option<Ability> {
        CHARS.iter().flat_map(|(_, a)| a.iter().copied()).find(|a| a.id() == s)
    }
    pub fn name(self) -> &'static str {
        match self {
            CarpetBomb => "Carpet Bomb", Airstrike => "Airstrike", DetonationWave => "Detonation Wave", Undertow => "Undertow",
            TidalWave => "Tidal Wave", Riptide => "Riptide", Overgrowth => "Overgrowth", Creep => "Creep", Pandemic => "Pandemic",
            Surge => "Surge", StaticField => "Static Field", Blackout => "Blackout", PhantomStep => "Phantom Step", Swap => "Swap",
            VoidRift => "Void Rift", Permafrost => "Permafrost", IceWall => "Ice Wall", AbsoluteZero => "Absolute Zero",
            Ignite => "Ignite", Ember => "Ember", Encircle => "Encircle", Corrode => "Corrode", Infect => "Infect", Decay => "Decay",
        }
    }
    pub fn targeting(self) -> Targeting {
        match self {
            CarpetBomb => Targeting::Row,
            TidalWave => Targeting::Col,
            Airstrike | Overgrowth | VoidRift | Ignite | Ember | Corrode => Targeting::CellAny,
            Permafrost | Infect | Decay => Targeting::CellEnemy,
            PhantomStep => Targeting::Cell2Own,
            Swap => Targeting::Cell2Any,
            Blackout => Targeting::Player,
            _ => Targeting::None,
        }
    }
    /// Hover hint on a full-meter card (the web's hintMap).
    pub fn blurb(self) -> &'static str {
        match self {
            CarpetBomb => "Click a row to destroy 1 orb from every enemy cell in it",
            Airstrike => "Click any cell to force it to explode in your colour",
            DetonationWave => "Near-critical enemy cells each lose 1 orb and convert to your colour",
            Undertow => "Drains 1 orb from each adjacent enemy and transfers it to your side",
            TidalWave => "Click a column to convert all 1–2 orb enemy cells in it",
            Riptide => "Any edge containing one of your cells is fully claimed",
            Overgrowth => "Click one of your cells to claim empty and boost cells in the 3×3 area",
            Creep => "Claims all empty and 1-orb enemy cells adjacent to your cells",
            Pandemic => "All enemies lose 1 orb; all your cells below critical gain 1",
            Surge => "Activates for 3 rounds — chains of 5+ grant a free extra turn",
            StaticField => "Your cells cannot be captured by enemy chains this turn",
            Blackout => "Click an opponent to skip their next turn and play again",
            PhantomStep => "Teleports one of your cells to any empty cell on the board",
            Swap => "Swaps the contents of any two cells on the board",
            VoidRift => "Erases all enemy orbs and adds +2 to your cells in the 2×2 area",
            Permafrost => "Freezes a target cell and its neighbours for 2 rounds",
            IceWall => "Your cells cannot be captured or frozen this turn",
            AbsoluteZero => "Freezes every near-critical enemy cell for 3 rounds",
            Ignite => "Marks a cell to explode in your colour: 2 rounds if yours, 1 if enemy's",
            Ember => "Marks your cells in the 2×2 area as traps — each repels the next enemy chain",
            Encircle => "Counts Napalm neighbours in all 8 directions and applies effects per count",
            Corrode => "Reduces every enemy cell in the 2×2 area to 1 orb",
            Infect => "Click an enemy cell — when it explodes, the spread converts to your colour",
            Decay => "Click an enemy cell to start a spreading conversion to your colour",
        }
    }
    /// Targeting-bar text while picking a target (the web's `hints`); `phase` is 1 or 2 for two-step abilities.
    pub fn target_hint(self, phase: u8) -> String {
        let t = match self {
            Airstrike => "click any cell to force it to explode in your colour",
            CarpetBomb => "click a row to destroy 1 orb from every enemy cell in it",
            TidalWave => "click a column to convert all 1–2 orb enemy cells in it",
            Overgrowth => "click one of your cells to claim empty and boost your cells in the 3×3 area around it",
            Surge => "activates for 3 rounds. Chains of 5+ grant a free extra turn",
            StaticField => "activates this turn. Your cells cannot be captured by enemy chains",
            Blackout => "click an opponent to skip their next turn and play again",
            PhantomStep if phase == 1 => "click one of your cells to move",
            PhantomStep => "click an empty cell as the destination",
            Swap if phase == 1 => "click the first cell",
            Swap => "click the second cell",
            VoidRift => "click to erase all enemy orbs and add +2 to your cells in the 2×2 area",
            Permafrost => "click an enemy cell to freeze it and its neighbours for 2 rounds",
            IceWall => "activates this turn. Your cells cannot be captured or frozen",
            Ignite => "click a cell to mark it. Explodes in your colour in 2 rounds if yours, 1 if enemy's",
            Ember => "click to mark your cells in the 2×2 area as traps. Each repels the next enemy chain",
            Corrode => "click to reduce every enemy cell in the 2×2 area to 1 orb",
            Infect => "click an enemy cell. When it explodes, the spread converts to your colour",
            Decay => "click an enemy cell to start the spread",
            _ => "select a target",
        };
        format!("{} — {t}", self.name())
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Target { pub cell: Option<(usize, usize)>, pub second: Option<(usize, usize)>, pub player: Option<usize> }

#[derive(PartialEq, Debug)]
pub enum Flow { Chain, Finish, KeepTurn }

fn round_half_up(x: f64) -> i32 { (x + 0.5).floor() as i32 }

impl Game {
    pub fn enable_nr(&mut self, chars: Vec<usize>) {
        let n = self.orbs.len();
        self.nr = Some(Box::new(Nr {
            cells: vec![NrCell::default(); self.rows * self.cols], chars,
            meter: vec![0; n], ability_idx: vec![0; n], blackout: vec![false; n], surge: vec![0; n],
            ice_wall: vec![false; n], static_field: vec![false; n], surge_free: false, surge_used: 0,
            round_start_orbs: vec![0; n],
        }));
    }

    pub fn current_ability(&self, p: usize) -> Option<Ability> {
        let nr = self.nr.as_ref()?;
        Some(CHARS[nr.chars[p] % 8].1[nr.ability_idx[p] % 3])
    }
    pub fn can_activate(&self, p: usize) -> bool {
        self.nr.as_ref().map_or(false, |n| !self.over && p == self.current && n.meter[p] >= METER_MAX)
    }

    fn add_pending(&mut self, i: usize) { if !self.pending.contains(&i) { self.pending.push(i); } }
    fn to_pending_if_crit(&mut self, r: usize, c: usize) {
        if self.at(r, c).count >= self.crit(r, c) { self.add_pending(r * self.cols + c); }
    }
    /// Remove `n` orbs from a cell (clamped), emptying it at zero.
    fn drain(&mut self, r: usize, c: usize, n: u8) {
        let i = r * self.cols + c;
        let n = n.min(self.grid[i].count);
        if self.grid[i].owner >= 0 { self.orbs[self.grid[i].owner as usize] -= n as i32; }
        self.grid[i].count -= n;
        if self.grid[i].count == 0 { self.grid[i].owner = -1; }
    }
    fn alive_after(&self, from: usize) -> usize { self.next_player(from) }

    // ---------- the chain wave ----------
    pub(crate) fn step_nr(&mut self) -> Option<Vec<(usize, usize, usize)>> {
        let unstable: Vec<usize> = std::mem::take(&mut self.pending).into_iter()
            .filter(|&i| self.grid[i].count >= self.crit(i / self.cols, i % self.cols)).collect();
        if unstable.is_empty() { return None; }
        self.combo += 1;
        if self.combo > self.max_combo { self.max_combo = self.combo; self.max_combo_by = self.current; }
        let cur = self.current;
        // meter: scaled by combo depth, x1.5 for the underdog
        {
            let n = self.nr.as_mut().unwrap();
            let snap = if n.round_start_orbs.is_empty() { self.orbs.clone() } else { n.round_start_orbs.clone() };
            let mine = snap[cur];
            let underdog = !self.eliminated[cur] && (0..self.orbs.len()).all(|i| i == cur || self.eliminated[i] || mine < snap[i]);
            let gain = round_half_up(self.combo as f64 * METER_PER_COMBO * if underdog { 1.5 } else { 1.0 });
            n.meter[cur] = (n.meter[cur] + gain).min(METER_MAX);
            // passive Surge: a 5-step chain gives Voltage a free turn (max 2 per turn)
            if self.combo == 5 && n.chars[cur] == 3 && n.surge[cur] > 0 && n.surge_used < 2 {
                n.surge_free = true;
                n.surge_used += 1;
            }
        }
        let (rows, cols) = (self.rows, self.cols);
        let mut out = vec![];
        for &i in &unstable {
            let (r, c) = (i / cols, i % cols);
            let cm = self.crit(r, c);
            let (spread, owner, leave_cryo);
            {
                let n = self.nr.as_mut().unwrap();
                let nc = &mut n.cells[i];
                spread = if nc.air >= 0 { nc.air } else if nc.infect >= 0 { nc.infect } else { self.grid[i].owner } as usize;
                nc.air = -1; nc.infect = -1;
                owner = self.grid[i].owner as usize;
                leave_cryo = nc.cryo;
                nc.cryo = false; nc.abs_zero = false; nc.frozen = 0; nc.frozen_by = -1;
            }
            out.push((r, c, spread));
            self.grid[i].count -= cm;
            self.orbs[owner] -= cm as i32;
            if leave_cryo && self.grid[i].count == 0 {
                self.grid[i].count = 1; self.grid[i].owner = spread as i8; self.orbs[spread] += 1;
            } else if self.grid[i].count == 0 {
                self.grid[i].owner = -1;
            } else if self.grid[i].count >= cm { self.add_pending(i); }

            for (nr_, nc_) in neighbors(rows, cols, r, c) {
                let ni = nr_ * cols + nc_;
                let ncm = crit(rows, cols, nr_, nc_);
                // frozen cells block orbs, except Cryo's own chain which thaws its own frozen cell
                {
                    let n = self.nr.as_mut().unwrap();
                    let cell = &mut n.cells[ni];
                    if cell.frozen > 0 {
                        if cell.cryo && cell.frozen_by == spread as i8 { cell.frozen = 0; cell.frozen_by = -1; cell.abs_zero = false; }
                        else { continue; }
                    }
                }
                let nowner = self.grid[ni].owner;
                let n = self.nr.as_ref().unwrap();
                // Static Field: the orb lands but ownership doesn't change
                if nowner != -1 && nowner as usize != spread && n.static_field[nowner as usize] {
                    self.grid[ni].count += 1; self.orbs[nowner as usize] += 1;
                    if self.grid[ni].count >= ncm { self.add_pending(ni); }
                    continue;
                }
                // Ember trap: repelled, detonates in the owner's colour once
                if n.cells[ni].backdraft >= 0 && n.cells[ni].backdraft == nowner && nowner as usize != spread {
                    self.nr.as_mut().unwrap().cells[ni].backdraft = -1;
                    self.grid[ni].count += 1; self.orbs[nowner as usize] += 1;
                    if self.grid[ni].count >= ncm { self.add_pending(ni); }
                    continue;
                }
                // Ice Wall
                if nowner != -1 && nowner as usize != spread && n.ice_wall[nowner as usize] { continue; }
                // Ignite: the incoming orb is discarded, the cell detonates in the igniter's colour
                if n.cells[ni].ignite > 0 {
                    let io = n.cells[ni].ignite_owner;
                    let fire = if io >= 0 { io } else if nowner >= 0 { nowner } else { spread as i8 };
                    self.nr.as_mut().unwrap().cells[ni].air = fire;
                    if self.grid[ni].count < ncm {
                        let count_owner = if nowner >= 0 { nowner } else { fire };
                        self.orbs[count_owner as usize] += (ncm - self.grid[ni].count) as i32;
                        self.grid[ni].count = ncm;
                        if nowner < 0 { self.grid[ni].owner = count_owner; }
                    }
                    let nn = self.nr.as_mut().unwrap();
                    nn.cells[ni].ignite = 0; nn.cells[ni].ignite_owner = -1;
                    self.add_pending(ni);
                    continue;
                }
                if nowner != -1 && nowner as usize != spread {
                    let cnt = self.grid[ni].count as i32;
                    self.orbs[nowner as usize] -= cnt;
                    self.orbs[spread] += cnt;
                    self.grid[ni].owner = spread as i8;
                } else if nowner == -1 { self.grid[ni].owner = spread as i8; }
                self.grid[ni].count += 1; self.orbs[spread] += 1;
                if self.grid[ni].count >= ncm { self.add_pending(ni); }
            }
        }
        if self.check_win() { self.pending.clear(); }
        Some(out)
    }

    // ---------- meter ----------
    pub(crate) fn nr_distribute_meter(&mut self, dead: usize) {
        if self.nr.is_none() { return; }
        let meter = self.nr.as_ref().unwrap().meter[dead];
        if meter <= 0 { return; }
        self.nr.as_mut().unwrap().meter[dead] = 0;
        let alive: Vec<usize> = (0..self.orbs.len()).filter(|&i| !self.eliminated[i]).collect();
        if alive.is_empty() { return; }
        let max = alive.iter().map(|&i| self.orbs[i]).max().unwrap();
        let below: Vec<usize> = alive.iter().copied().filter(|&i| self.orbs[i] < max).collect();
        let targets = if below.is_empty() { alive } else { below };
        let share = meter / targets.len() as i32;
        if share <= 0 { return; }
        let n = self.nr.as_mut().unwrap();
        for i in targets { n.meter[i] = (n.meter[i] + share).min(METER_MAX); }
    }

    // ---------- turn flow ----------
    /// Normal end of a move (port of the web advanceTurn). After this, `pending` may hold ignite
    /// explosions to run; call `step` until None, then `check_win`.
    pub(crate) fn end_turn_nr(&mut self) {
        if self.over || self.check_win() { return; }
        if self.nr.as_ref().unwrap().surge_free {
            self.nr.as_mut().unwrap().surge_free = false;
            return; // free turn: same player moves again
        }
        let next = self.alive_after(self.current);
        self.nr.as_mut().unwrap().surge_used = 0;
        let new_round = next <= self.current;
        if new_round {
            self.turn += 1;
            self.nr_round_end();
        }
        self.current = next;
        self.nr_turn_start_flags();
        let cur = self.current;
        if self.nr.as_ref().unwrap().blackout[cur] {
            self.nr.as_mut().unwrap().blackout[cur] = false;
            let next2 = self.alive_after(cur);
            let b_new = next2 <= cur;
            if b_new { self.turn += 1; }
            self.current = next2;
            self.nr_process_ignites(b_new || new_round);
            return;
        }
        self.nr_process_ignites(new_round);
    }

    fn nr_turn_start_flags(&mut self) {
        let cur = self.current;
        let n = self.nr.as_mut().unwrap();
        n.ice_wall[cur] = false; n.static_field[cur] = false;
    }

    /// Once per full round: thaw/shatter, Absolute Zero re-freeze, Surge countdown, passive meter.
    fn nr_round_end(&mut self) {
        let (rows, cols) = (self.rows, self.cols);
        self.nr.as_mut().unwrap().round_start_orbs = self.orbs.clone();
        for i in 0..rows * cols {
            let (r, c) = (i / cols, i % cols);
            if self.nr.as_ref().unwrap().cells[i].frozen > 0 {
                let cm = crit(rows, cols, r, c);
                let nc = &mut self.nr.as_mut().unwrap().cells[i];
                nc.frozen -= 1;
                if nc.frozen == 0 {
                    if nc.abs_zero {
                        let shatter = nc.frozen_by;
                        nc.air = shatter;
                        nc.cryo = false; nc.abs_zero = false; nc.frozen_by = -1;
                        nc.ignite = 1; nc.ignite_owner = shatter;
                        if self.grid[i].count < cm {
                            let count_owner = if self.grid[i].owner >= 0 { self.grid[i].owner } else { shatter };
                            self.orbs[count_owner as usize] += (cm - self.grid[i].count) as i32;
                            self.grid[i].count = cm;
                            if self.grid[i].owner < 0 { self.grid[i].owner = count_owner; }
                        }
                    } else { nc.frozen_by = -1; nc.cryo = false; nc.abs_zero = false; }
                }
            }
        }
        // Absolute Zero keeps freezing enemies that climb to critical-1 while a freeze is active
        let active = (0..rows * cols).find(|&i| { let c = &self.nr.as_ref().unwrap().cells[i]; c.frozen > 0 && c.abs_zero }).map(|i| self.nr.as_ref().unwrap().cells[i].frozen_by);
        if let Some(cryo) = active.filter(|&a| a >= 0) {
            for i in 0..rows * cols {
                let (r, c) = (i / cols, i % cols);
                let cell = self.grid[i];
                let nc = &mut self.nr.as_mut().unwrap().cells[i];
                if cell.owner != -1 && cell.owner != cryo && nc.frozen == 0 && cell.count >= crit(rows, cols, r, c) - 1 {
                    nc.frozen = 1; nc.cryo = true; nc.frozen_by = cryo;
                }
            }
        }
        let n = self.nr.as_mut().unwrap();
        for s in n.surge.iter_mut() { if *s > 0 { *s -= 1; } }
        let alive: Vec<i32> = (0..self.orbs.len()).filter(|&i| !self.eliminated[i]).map(|i| self.orbs[i]).collect();
        let avg = if alive.is_empty() { 0.0 } else { alive.iter().sum::<i32>() as f64 / alive.len() as f64 };
        for p in 0..self.orbs.len() {
            if self.eliminated[p] { continue; }
            let bonus = if (self.orbs[p] as f64) < avg { 8 } else { 3 };
            n.meter[p] = (n.meter[p] + bonus).min(METER_MAX);
        }
    }

    /// Ignite marks count down once per full round; at zero's turn they explode.
    fn nr_process_ignites(&mut self, new_round: bool) {
        if !new_round { return; }
        let (rows, cols) = (self.rows, self.cols);
        for i in 0..rows * cols {
            let cm = crit(rows, cols, i / cols, i % cols);
            let nc = &mut self.nr.as_mut().unwrap().cells[i];
            if nc.ignite == 0 { continue; }
            nc.ignite -= 1;
            let fire = if nc.ignite_owner >= 0 { nc.ignite_owner } else { self.grid[i].owner };
            if fire < 0 { continue; }
            nc.air = fire;
            if nc.ignite == 0 { nc.ignite_owner = -1; }
            if self.grid[i].count < cm {
                let count_owner = if self.grid[i].owner >= 0 { self.grid[i].owner } else { fire };
                self.orbs[count_owner as usize] += (cm - self.grid[i].count) as i32;
                self.grid[i].count = cm;
                if self.grid[i].owner < 0 { self.grid[i].owner = count_owner; }
            }
            self.add_pending(i);
        }
    }

    /// Ability turns end differently from move turns: no thaw / Surge countdown / meter bonus (as in the web).
    pub fn finish_ability_turn(&mut self) {
        if self.nr.is_none() || self.over { return; }
        if self.check_win() { return; }
        let mut next = self.alive_after(self.current);
        let mut new_round = next <= self.current;
        if new_round { self.turn += 1; }
        self.current = next;
        self.nr_turn_start_flags();
        let cur = self.current;
        if self.nr.as_ref().unwrap().blackout[cur] {
            self.nr.as_mut().unwrap().blackout[cur] = false;
            next = self.alive_after(cur);
            if next <= cur { self.turn += 1; new_round = true; }
            self.current = next;
            self.nr_turn_start_flags();
        }
        self.nr_process_ignites(new_round);
    }

    // ---------- targeting rules (shared by the UI) ----------
    pub fn target_valid(&self, a: Ability, p: usize, phase: u8, r: usize, c: usize) -> bool {
        let i = r * self.cols + c;
        if self.nr.as_ref().map_or(false, |n| n.cells[i].frozen > 0) { return false; }
        let cell = self.grid[i];
        let mut v = match a.targeting() {
            Targeting::CellAny | Targeting::Row | Targeting::Col | Targeting::Cell2Any => true,
            Targeting::CellEnemy => cell.owner != -1 && cell.owner as usize != p,
            Targeting::Cell2Own => if phase == 1 { cell.owner == p as i8 } else { cell.owner == -1 },
            _ => false,
        };
        if a == Ignite && v { v = cell.owner != -1; }
        if a == Overgrowth && v {
            v = (-1i32..=1).any(|dr| (-1i32..=1).any(|dc| {
                let (r2, c2) = (r as i32 + dr, c as i32 + dc);
                r2 >= 0 && c2 >= 0 && (r2 as usize) < self.rows && (c2 as usize) < self.cols && self.at(r2 as usize, c2 as usize).owner == p as i8
            }));
        }
        if a == Corrode && v {
            v = (0..=1).any(|dr| (0..=1).any(|dc| {
                let (r2, c2) = (r + dr, c + dc);
                r2 < self.rows && c2 < self.cols && { let o = self.at(r2, c2).owner; o != -1 && o != p as i8 }
            }));
        }
        v
    }

    // ---------- abilities ----------
    fn claim(&mut self, r: usize, c: usize, p: usize) { // enemy/empty cell -> p, keeping its orbs (min 1)
        let i = r * self.cols + c;
        if self.grid[i].owner >= 0 { self.orbs[self.grid[i].owner as usize] -= self.grid[i].count as i32; }
        if self.grid[i].count == 0 { self.grid[i].count = 1; }
        self.orbs[p] += self.grid[i].count as i32;
        self.grid[i].owner = p as i8;
    }

    /// Run an ability for the current player. Err = invalid target (nothing changed).
    pub fn activate(&mut self, a: Ability, t: Target) -> Result<Flow, &'static str> {
        let p = self.current;
        if !self.can_activate(p) { return Err("ability not ready"); }
        if self.current_ability(p) != Some(a) { return Err("wrong ability"); }
        let (rows, cols) = (self.rows, self.cols);
        // validate before touching anything
        match a.targeting() {
            Targeting::Row | Targeting::Col | Targeting::CellAny | Targeting::CellEnemy => {
                let (r, c) = t.cell.ok_or("needs a cell")?;
                if r >= rows || c >= cols || !self.target_valid(a, p, 1, r, c) { return Err("invalid target"); }
            }
            Targeting::Cell2Own | Targeting::Cell2Any => {
                let (r, c) = t.cell.ok_or("needs a cell")?;
                let (sr, sc) = t.second.ok_or("needs two cells")?;
                if r >= rows || c >= cols || sr >= rows || sc >= cols { return Err("invalid target"); }
                if !self.target_valid(a, p, 1, sr, sc) || !self.target_valid(a, p, 2, r, c) { return Err("invalid target"); }
            }
            Targeting::Player => {
                let q = t.player.ok_or("needs a player")?;
                if q == p || q >= self.orbs.len() || self.eliminated[q] { return Err("invalid target"); }
            }
            Targeting::None => {}
        }
        self.push_snapshot();
        self.pending.clear();
        let mut flow = Flow::Finish;
        match a {
            Airstrike => {
                let (r, c) = t.cell.unwrap();
                let i = r * cols + c;
                { let nc = &mut self.nr.as_mut().unwrap().cells[i]; nc.infect = -1; nc.backdraft = -1; nc.air = p as i8; }
                if self.grid[i].count == 0 { self.grid[i].count = 1; self.grid[i].owner = p as i8; self.orbs[p] += 1; }
                let cm = self.crit(r, c);
                if self.grid[i].count < cm {
                    let d = cm - self.grid[i].count;
                    self.grid[i].count += d; self.orbs[self.grid[i].owner as usize] += d as i32;
                }
                self.pending.push(i);
                flow = Flow::Chain;
            }
            CarpetBomb => {
                let row = t.cell.unwrap().0;
                for c in 0..cols { let cell = self.at(row, c); if cell.count > 0 && cell.owner != p as i8 { self.drain(row, c, 1); } }
            }
            DetonationWave => {
                for r in 0..rows { for c in 0..cols {
                    let cell = self.at(r, c);
                    if cell.owner != -1 && cell.owner != p as i8 && cell.count == self.crit(r, c) - 1 {
                        let i = r * cols + c;
                        self.orbs[cell.owner as usize] -= cell.count as i32;
                        self.grid[i].count -= 1;
                        if self.grid[i].count == 0 { self.grid[i].owner = -1; }
                        else { self.grid[i].owner = p as i8; self.orbs[p] += self.grid[i].count as i32; }
                    }
                }}
            }
            Undertow => {
                for r in 0..rows { for c in 0..cols {
                    let cell = self.at(r, c);
                    if cell.owner == -1 || cell.owner == p as i8 || cell.count == 0 { continue; }
                    let mut adj: Vec<(usize, usize)> = neighbors(rows, cols, r, c).into_iter().filter(|&(nr_, nc_)| self.at(nr_, nc_).owner == p as i8).collect();
                    if adj.is_empty() { continue; }
                    adj.sort_by_key(|&(nr_, nc_)| self.at(nr_, nc_).count); // stable
                    let (tr, tc) = adj[0];
                    self.drain(r, c, 1);
                    self.grid[tr * cols + tc].count += 1; self.orbs[p] += 1;
                    self.to_pending_if_crit(tr, tc);
                }}
            }
            Riptide => {
                let top = (0..cols).any(|c| self.at(0, c).owner == p as i8);
                let bot = (0..cols).any(|c| self.at(rows - 1, c).owner == p as i8);
                let left = (0..rows).any(|r| self.at(r, 0).owner == p as i8);
                let right = (0..rows).any(|r| self.at(r, cols - 1).owner == p as i8);
                for r in 0..rows { for c in 0..cols {
                    let (it, ib, il, ir) = (r == 0, r == rows - 1, c == 0, c == cols - 1);
                    if !(it || ib || il || ir) { continue; }
                    if !((it && top) || (ib && bot) || (il && left) || (ir && right)) { continue; }
                    if self.at(r, c).owner == p as i8 { continue; }
                    self.claim(r, c, p);
                }}
            }
            TidalWave => {
                let col = t.cell.unwrap().1;
                for r in 0..rows {
                    let cell = self.at(r, col);
                    if cell.owner != -1 && cell.owner != p as i8 && cell.count <= 2 {
                        self.orbs[cell.owner as usize] -= cell.count as i32; self.orbs[p] += cell.count as i32;
                        self.grid[r * cols + col].owner = p as i8;
                    }
                }
            }
            Creep => {
                let targets: Vec<(usize, usize)> = (0..rows * cols).map(|i| (i / cols, i % cols)).filter(|&(r, c)| {
                    let cell = self.at(r, c);
                    (cell.owner == -1 || (cell.owner != p as i8 && cell.count == 1))
                        && neighbors(rows, cols, r, c).iter().any(|&(nr_, nc_)| self.at(nr_, nc_).owner == p as i8)
                }).collect();
                for (r, c) in targets {
                    let i = r * cols + c;
                    if self.grid[i].owner >= 0 && self.grid[i].owner != p as i8 { self.orbs[self.grid[i].owner as usize] -= self.grid[i].count as i32; }
                    self.grid[i].owner = p as i8; self.grid[i].count = 1; self.orbs[p] += 1;
                }
            }
            Overgrowth => {
                let (or, oc) = t.cell.unwrap();
                for dr in -1i32..=1 { for dc in -1i32..=1 {
                    let (r, c) = (or as i32 + dr, oc as i32 + dc);
                    if r < 0 || c < 0 || r as usize >= rows || c as usize >= cols { continue; }
                    let (r, c) = (r as usize, c as usize);
                    let i = r * cols + c;
                    if self.grid[i].owner == p as i8 {
                        if self.grid[i].count < self.crit(r, c) - 1 { self.grid[i].count += 1; self.orbs[p] += 1; }
                    } else if self.grid[i].owner == -1 { self.grid[i].owner = p as i8; self.grid[i].count = 1; self.orbs[p] += 1; }
                }}
            }
            Pandemic => {
                for r in 0..rows { for c in 0..cols {
                    let cell = self.at(r, c);
                    if cell.owner == -1 || cell.owner == p as i8 { continue; }
                    if self.nr.as_ref().unwrap().static_field[cell.owner as usize] {
                        self.grid[r * cols + c].count += 1; self.orbs[cell.owner as usize] += 1;
                        self.to_pending_if_crit(r, c);
                    } else if cell.count > 0 { self.drain(r, c, 1); }
                }}
                for r in 0..rows { for c in 0..cols {
                    let i = r * cols + c;
                    if self.grid[i].owner == p as i8 && self.grid[i].count < self.crit(r, c) - 1 { self.grid[i].count += 1; self.orbs[p] += 1; }
                }}
            }
            Surge => {
                self.nr.as_mut().unwrap().surge[p] = 3;
                self.nr_post_ability(p);
                return Ok(Flow::KeepTurn);
            }
            StaticField => { self.nr.as_mut().unwrap().static_field[p] = true; }
            Blackout => {
                let q = t.player.unwrap();
                let n = self.nr.as_mut().unwrap();
                n.blackout[q] = true; n.surge[p] = 3;
                self.nr_post_ability(p);
                let n = self.nr.as_mut().unwrap();
                n.surge_free = true; n.surge_used += 1;
                return Ok(Flow::KeepTurn);
            }
            PhantomStep => {
                let (dr, dc) = t.cell.unwrap();
                let (sr, sc) = t.second.unwrap();
                let (si, di) = (sr * cols + sc, dr * cols + dc);
                self.grid[di] = self.grid[si];
                self.grid[si].owner = -1; self.grid[si].count = 0;
                let n = self.nr.as_mut().unwrap();
                let (s, d) = (n.cells[si], &mut n.cells[di]);
                d.infect = s.infect; d.backdraft = s.backdraft; d.ignite = s.ignite;
                let s = &mut n.cells[si];
                s.infect = -1; s.backdraft = -1; s.ignite = 0;
                self.to_pending_if_crit(dr, dc);
                if !self.pending.is_empty() { flow = Flow::Chain; }
            }
            Swap => {
                let (br, bc) = t.cell.unwrap();
                let (ar, ac) = t.second.unwrap();
                let (ai, bi) = (ar * cols + ac, br * cols + bc);
                self.grid.swap(ai, bi);
                let n = self.nr.as_mut().unwrap();
                let (ca, cb) = (n.cells[ai], n.cells[bi]);
                n.cells[ai].infect = cb.infect; n.cells[ai].backdraft = cb.backdraft; n.cells[ai].ignite = cb.ignite;
                n.cells[bi].infect = ca.infect; n.cells[bi].backdraft = ca.backdraft; n.cells[bi].ignite = ca.ignite;
                self.recount_orbs();
                self.to_pending_if_crit(ar, ac);
                self.to_pending_if_crit(br, bc);
                if !self.pending.is_empty() { flow = Flow::Chain; }
            }
            VoidRift => {
                let (tr, tc) = t.cell.unwrap();
                for dr in 0..=1 { for dc in 0..=1 {
                    let (r, c) = (tr + dr, tc + dc);
                    if r >= rows || c >= cols { continue; }
                    let i = r * cols + c;
                    let cell = self.grid[i];
                    if cell.owner != -1 && cell.owner != p as i8 {
                        self.orbs[cell.owner as usize] -= cell.count as i32;
                        self.grid[i].count = 0; self.grid[i].owner = -1;
                        let nc = &mut self.nr.as_mut().unwrap().cells[i]; nc.infect = -1; nc.backdraft = -1;
                    } else if cell.owner == p as i8 {
                        self.grid[i].count += 2; self.orbs[p] += 2;
                        self.to_pending_if_crit(r, c);
                    }
                }}
                if !self.pending.is_empty() { flow = Flow::Chain; }
            }
            Permafrost => {
                let (pr, pc) = t.cell.unwrap();
                let mut cells = vec![(pr, pc)];
                cells.extend(neighbors(rows, cols, pr, pc));
                for (r, c) in cells {
                    let i = r * cols + c;
                    if self.grid[i].owner != -1 && self.grid[i].owner != p as i8 {
                        let nc = &mut self.nr.as_mut().unwrap().cells[i];
                        nc.frozen = 2; nc.cryo = true; nc.abs_zero = false; nc.frozen_by = p as i8;
                    }
                }
            }
            IceWall => { self.nr.as_mut().unwrap().ice_wall[p] = true; }
            AbsoluteZero => {
                for r in 0..rows { for c in 0..cols {
                    let i = r * cols + c;
                    let cell = self.grid[i];
                    if cell.owner != -1 && cell.owner != p as i8 && cell.count >= self.crit(r, c) - 1 {
                        let nc = &mut self.nr.as_mut().unwrap().cells[i];
                        nc.frozen = 3; nc.cryo = true; nc.abs_zero = true; nc.frozen_by = p as i8;
                    }
                }}
            }
            Ignite => {
                let (r, c) = t.cell.unwrap();
                let i = r * cols + c;
                let own = self.grid[i].owner == p as i8;
                let nc = &mut self.nr.as_mut().unwrap().cells[i];
                nc.ignite = if own { 2 } else { 1 }; nc.ignite_owner = p as i8;
            }
            Ember => {
                let (ar, ac) = t.cell.unwrap();
                for dr in 0..=1 { for dc in 0..=1 {
                    let (r, c) = (ar + dr, ac + dc);
                    if r >= rows || c >= cols { continue; }
                    if self.at(r, c).owner == p as i8 { self.nr.as_mut().unwrap().cells[r * cols + c].backdraft = p as i8; }
                }}
            }
            Encircle => {
                let mut classes: Vec<(usize, usize, usize)> = vec![]; // (r, c, napalm neighbours)
                for r in 0..rows { for c in 0..cols {
                    let cell = self.at(r, c);
                    if cell.owner == -1 || cell.owner == p as i8 { continue; }
                    let mut n = 0;
                    for dr in -1i32..=1 { for dc in -1i32..=1 {
                        if dr == 0 && dc == 0 { continue; }
                        let (nr_, nc_) = (r as i32 + dr, c as i32 + dc);
                        if nr_ >= 0 && nc_ >= 0 && (nr_ as usize) < rows && (nc_ as usize) < cols && self.at(nr_ as usize, nc_ as usize).owner == p as i8 { n += 1; }
                    }}
                    if n >= 1 { classes.push((r, c, n)); }
                }}
                for &(r, c, n) in classes.iter().filter(|x| x.2 >= 4) { let _ = n; // convert + ignite 2
                    let i = r * cols + c;
                    self.orbs[self.grid[i].owner as usize] -= self.grid[i].count as i32;
                    self.grid[i].owner = p as i8; self.orbs[p] += self.grid[i].count as i32;
                    let nc = &mut self.nr.as_mut().unwrap().cells[i]; nc.ignite = 2; nc.ignite_owner = p as i8;
                }
                for &(r, c, _) in classes.iter().filter(|x| x.2 == 3) {
                    let nc = &mut self.nr.as_mut().unwrap().cells[r * cols + c]; nc.ignite = 1; nc.ignite_owner = p as i8;
                }
                for &(r, c, _) in classes.iter().filter(|x| x.2 == 2) { self.drain(r, c, 2); }
                for &(r, c, _) in classes.iter().filter(|x| x.2 == 1) { self.drain(r, c, 1); }
            }
            Corrode => {
                let (tr, tc) = t.cell.unwrap();
                for dr in 0..=1 { for dc in 0..=1 {
                    let (r, c) = (tr + dr, tc + dc);
                    if r >= rows || c >= cols { continue; }
                    let cell = self.at(r, c);
                    if cell.owner != -1 && cell.owner != p as i8 && cell.count > 1 { self.drain(r, c, cell.count - 1); }
                }}
            }
            Infect => {
                let (r, c) = t.cell.unwrap();
                self.nr.as_mut().unwrap().cells[r * cols + c].infect = p as i8;
            }
            Decay => {
                let (sr, sc) = t.cell.unwrap();
                let si = sr * cols + sc;
                let mut visited = vec![false; rows * cols];
                visited[si] = true;
                self.orbs[self.grid[si].owner as usize] -= self.grid[si].count as i32;
                self.grid[si].owner = p as i8; self.grid[si].count = 2; self.orbs[p] += 2;
                let mut queue = std::collections::VecDeque::from([(sr, sc)]);
                while let Some((cr, cc)) = queue.pop_front() {
                    for (nr_, nc_) in neighbors(rows, cols, cr, cc) {
                        let ni = nr_ * cols + nc_;
                        if visited[ni] { continue; }
                        let o = self.grid[ni].owner;
                        if o == -1 || o == p as i8 { continue; }
                        visited[ni] = true;
                        queue.push_back((nr_, nc_));
                        if self.grid[ni].count == 1 {
                            self.orbs[o as usize] -= 1; self.grid[ni].owner = p as i8; self.grid[ni].count = 2; self.orbs[p] += 2;
                        } else { self.orbs[o as usize] -= 1; self.grid[ni].count -= 1; }
                    }
                }
                for i in 0..rows * cols {
                    if visited[i] && self.grid[i].owner == p as i8 && self.grid[i].count >= self.crit(i / cols, i % cols) { self.add_pending(i); }
                }
                if !self.pending.is_empty() { flow = Flow::Chain; }
            }
        }
        if !self.pending.is_empty() { flow = Flow::Chain; }
        self.nr_post_ability(p);
        Ok(flow)
    }

    fn nr_post_ability(&mut self, p: usize) {
        let n = self.nr.as_mut().unwrap();
        n.ability_idx[p] = (n.ability_idx[p] + 1) % 3;
        n.meter[p] = 0;
        self.check_win();
    }

    pub(crate) fn recount_orbs(&mut self) {
        self.orbs.iter_mut().for_each(|o| *o = 0);
        for c in &self.grid { if c.owner >= 0 { self.orbs[c.owner as usize] += c.count as i32; } }
    }
}

// ---------- whole-turn drivers: tests and the AI's search use these; the game runs the same steps one by one so it can animate ----------
impl Game {
    /// Run explosion waves until stable.
    pub fn run_waves(&mut self) -> u32 {
        let mut n = 0;
        while self.step().is_some() && n < 2000 { n += 1; }
        n
    }
    /// A complete move without animation, classic or Nuclear Reaction.
    pub fn play_full(&mut self, r: usize, c: usize) -> bool {
        if !self.place(r, c) { return false; }
        self.run_waves();
        self.end_turn();
        if self.nr.is_some() { self.run_waves(); self.check_win(); }
        true
    }
    /// A complete ability turn without animation.
    pub fn ability_full(&mut self, a: Ability, t: Target) -> Result<Flow, &'static str> {
        let flow = self.activate(a, t)?;
        match flow {
            Flow::KeepTurn => {}
            Flow::Chain | Flow::Finish => {
                if flow == Flow::Chain { self.run_waves(); }
                self.finish_ability_turn();
                self.run_waves();
                self.check_win();
            }
        }
        Ok(flow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8x8, 3 players: Warhead (0), Tsunami (1), Blight (2) unless chars given.
    fn game(chars: &[usize]) -> Game {
        let mut g = Game::new(8, 8, chars.len());
        g.enable_nr(chars.to_vec());
        g.has_moved = vec![true; chars.len()];
        g
    }
    fn put(g: &mut Game, r: usize, c: usize, owner: i8, count: u8) {
        g.grid[r * g.cols + c] = crate::game::Cell { owner, count };
        g.recount_orbs();
    }
    fn ready(g: &mut Game, p: usize) { g.current = p; g.nr.as_mut().unwrap().meter[p] = METER_MAX; }
    fn cell(g: &Game, r: usize, c: usize) -> (i8, u8) { let x = g.at(r, c); (x.owner, x.count) }
    fn tgt(r: usize, c: usize) -> Target { Target { cell: Some((r, c)), ..Default::default() } }
    fn total(g: &Game) -> i32 { g.grid.iter().map(|c| c.count as i32).sum() }
    fn consistent(g: &Game) -> bool { g.orbs.iter().sum::<i32>() == total(g) }

    #[test]
    fn carpet_bomb_hits_enemies_in_a_row() {
        let mut g = game(&[0, 1]);
        put(&mut g, 3, 0, 1, 2); put(&mut g, 3, 4, 1, 1); put(&mut g, 3, 5, 0, 2); put(&mut g, 4, 0, 1, 2);
        ready(&mut g, 0);
        g.ability_full(CarpetBomb, tgt(3, 2)).unwrap();
        assert_eq!(cell(&g, 3, 0), (1, 1));
        assert_eq!(cell(&g, 3, 4), (-1, 0));
        assert_eq!(cell(&g, 3, 5), (0, 2));
        assert_eq!(cell(&g, 4, 0), (1, 2));
        assert_eq!(g.current, 1, "ability costs the turn");
        assert_eq!(g.nr.as_ref().unwrap().meter[0], 0);
        assert_eq!(g.nr.as_ref().unwrap().ability_idx[0], 1, "queue advances");
        assert!(consistent(&g));
    }

    #[test]
    fn airstrike_explodes_in_the_users_colour() {
        let mut g = game(&[0, 1]);
        put(&mut g, 4, 4, 1, 1); put(&mut g, 4, 5, 1, 1); put(&mut g, 7, 7, 0, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(Airstrike, tgt(4, 4)).unwrap();
        assert_eq!(cell(&g, 4, 4), (-1, 0));
        assert_eq!(cell(&g, 4, 5).0, 0, "neighbour converted to Warhead");
        assert_eq!(cell(&g, 3, 4), (0, 1));
        assert!(consistent(&g));
    }

    #[test]
    fn detonation_wave_takes_cells_one_short_of_critical() {
        let mut g = game(&[0, 1]);
        put(&mut g, 4, 4, 1, 3); // centre crit 4 -> 3 is crit-1
        put(&mut g, 0, 0, 1, 1); // corner crit 2 -> 1 is crit-1: dies
        put(&mut g, 2, 2, 1, 2);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(DetonationWave, Target::default()).unwrap();
        assert_eq!(cell(&g, 4, 4), (0, 2));
        assert_eq!(cell(&g, 0, 0), (-1, 0));
        assert_eq!(cell(&g, 2, 2), (1, 2));
        assert!(consistent(&g));
    }

    #[test]
    fn undertow_moves_orbs_into_lowest_adjacent_own_cell() {
        let mut g = game(&[1, 0]);
        put(&mut g, 4, 4, 1, 2); put(&mut g, 4, 3, 0, 2); put(&mut g, 3, 4, 0, 1);
        ready(&mut g, 0);
        g.ability_full(Undertow, Target::default()).unwrap();
        assert_eq!(cell(&g, 4, 4), (1, 1));
        assert_eq!(cell(&g, 3, 4), (0, 2), "lowest-count neighbour receives it");
        assert_eq!(cell(&g, 4, 3), (0, 2));
        assert!(consistent(&g));
    }

    #[test]
    fn tidal_wave_converts_small_enemy_cells_in_a_column() {
        let mut g = game(&[1, 0]);
        put(&mut g, 1, 3, 1, 1); put(&mut g, 2, 3, 1, 2); put(&mut g, 3, 3, 1, 3); put(&mut g, 5, 3, 1, 1); put(&mut g, 5, 4, 1, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(TidalWave, tgt(0, 3)).unwrap();
        assert_eq!(cell(&g, 1, 3).0, 0);
        assert_eq!(cell(&g, 2, 3).0, 0);
        assert_eq!(cell(&g, 3, 3).0, 1, "3 orbs is too many");
        assert_eq!(cell(&g, 5, 3).0, 0);
        assert_eq!(cell(&g, 5, 4).0, 1, "other column untouched");
        assert!(consistent(&g));
    }

    #[test]
    fn riptide_claims_edges_where_you_hold_a_cell() {
        let mut g = game(&[1, 0]);
        put(&mut g, 0, 3, 0, 1); put(&mut g, 0, 5, 1, 2);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(Riptide, Target::default()).unwrap();
        for c in 0..8 { assert_eq!(cell(&g, 0, c).0, 0, "top edge claimed"); }
        assert_eq!(cell(&g, 0, 5), (0, 2), "enemy cell keeps its orbs");
        assert_eq!(cell(&g, 0, 0), (0, 1), "empty edge cell gets 1");
        assert_eq!(cell(&g, 7, 3), (-1, 0), "bottom edge: no own cell there");
        assert!(consistent(&g));
    }

    #[test]
    fn overgrowth_needs_an_owned_cell_and_skips_near_critical() {
        let mut g = game(&[2, 0]);
        put(&mut g, 4, 4, 0, 1); put(&mut g, 4, 5, 0, 3); // centre cell crit 4 -> 3 is near-critical
        ready(&mut g, 0);
        assert!(g.activate(Overgrowth, tgt(1, 1)).is_err(), "no owned cell in that 3x3");
        g.ability_full(Overgrowth, tgt(4, 4)).unwrap();
        assert_eq!(cell(&g, 4, 4), (0, 2));
        assert_eq!(cell(&g, 4, 5), (0, 3));
        assert_eq!(cell(&g, 3, 3), (0, 1), "empty cells claimed");
        assert!(consistent(&g));
    }

    #[test]
    fn creep_claims_empty_and_single_orb_enemy_cells_next_to_yours() {
        let mut g = game(&[2, 0]);
        put(&mut g, 4, 4, 0, 2); put(&mut g, 4, 5, 1, 1); put(&mut g, 5, 4, 1, 2);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(Creep, Target::default()).unwrap();
        assert_eq!(cell(&g, 4, 5), (0, 1));
        assert_eq!(cell(&g, 5, 4), (1, 2), "2-orb enemy survives");
        assert_eq!(cell(&g, 3, 4), (0, 1));
        assert_eq!(cell(&g, 0, 0), (-1, 0));
        assert!(consistent(&g));
    }

    #[test]
    fn pandemic_hurts_enemies_but_static_field_absorbs_it() {
        let mut g = game(&[2, 0, 3]);
        put(&mut g, 4, 4, 0, 2); put(&mut g, 2, 2, 1, 1); put(&mut g, 6, 6, 2, 2); put(&mut g, 5, 5, 0, 3);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.nr.as_mut().unwrap().static_field[2] = true;
        g.ability_full(Pandemic, Target::default()).unwrap();
        assert_eq!(cell(&g, 2, 2), (-1, 0), "enemy loses its orb");
        assert_eq!(cell(&g, 6, 6), (2, 3), "Static Field owner gains one");
        assert_eq!(cell(&g, 4, 4), (0, 3), "own cell below near-critical gains");
        assert_eq!(cell(&g, 5, 5), (0, 3), "near-critical own cell is skipped");
        assert!(consistent(&g));
    }

    #[test]
    fn surge_keeps_the_turn_and_grants_a_free_turn_on_a_5_chain() {
        let mut g = game(&[3, 0]);
        ready(&mut g, 0);
        let flow = g.ability_full(Surge, Target::default()).unwrap();
        assert_eq!(flow, Flow::KeepTurn);
        assert_eq!(g.current, 0);
        assert_eq!(g.nr.as_ref().unwrap().surge[0], 3);
        // a long chain: a line of 1-below-critical edge/inner cells
        for c in 0..7 { put(&mut g, 0, c, 0, if c == 0 { 1 } else { 2 }); }
        let before = g.current;
        g.play_full(0, 0);
        assert!(g.max_combo >= 5, "chain of {}", g.max_combo);
        assert_eq!(g.current, before, "free turn: Voltage moves again");
    }

    #[test]
    fn static_field_blocks_conversion_and_blackout_skips_a_player() {
        let mut g = game(&[3, 0, 1]);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(StaticField, Target::default()).unwrap();
        assert!(g.nr.as_ref().unwrap().static_field[0]);
        // blackout
        let mut g = game(&[3, 0, 1]);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        assert!(g.activate(Blackout, Target { player: Some(0), ..Default::default() }).is_err(), "can't target yourself");
        let flow = g.ability_full(Blackout, Target { player: Some(1), ..Default::default() }).unwrap();
        assert_eq!(flow, Flow::KeepTurn);
        assert!(g.nr.as_ref().unwrap().blackout[1]);
        put(&mut g, 0, 0, 0, 0);
        g.play_full(3, 3); // free turn consumed by the move; the turn passes and player 1 is skipped
        assert_eq!(g.current, 0, "free turn first");
        g.play_full(5, 5);
        assert_eq!(g.current, 2, "player 1 was skipped");
    }

    #[test]
    fn phantom_step_and_swap_move_cells() {
        let mut g = game(&[4, 0]);
        put(&mut g, 2, 2, 0, 2); put(&mut g, 5, 5, 1, 1);
        ready(&mut g, 0);
        let t = Target { cell: Some((6, 6)), second: Some((2, 2)), ..Default::default() };
        g.ability_full(PhantomStep, t).unwrap();
        assert_eq!(cell(&g, 6, 6), (0, 2));
        assert_eq!(cell(&g, 2, 2), (-1, 0));
        // swap
        let mut g = game(&[4, 0]);
        put(&mut g, 2, 2, 0, 2); put(&mut g, 5, 5, 1, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(Swap, Target { cell: Some((5, 5)), second: Some((2, 2)), ..Default::default() }).unwrap();
        assert_eq!(cell(&g, 2, 2), (1, 1));
        assert_eq!(cell(&g, 5, 5), (0, 2));
        assert!(consistent(&g));
    }

    #[test]
    fn phantom_step_can_land_on_a_critical_cell_and_chain() {
        let mut g = game(&[4, 0]);
        put(&mut g, 4, 4, 0, 3); // centre cell, 3 orbs
        put(&mut g, 7, 7, 1, 1);
        ready(&mut g, 0);
        g.ability_full(PhantomStep, Target { cell: Some((0, 0)), second: Some((4, 4)), ..Default::default() }).unwrap();
        // corner now holds 3 orbs (crit 2): it exploded
        assert_eq!(cell(&g, 0, 0).1, 1);
        assert_eq!(cell(&g, 0, 1), (0, 1));
        assert!(consistent(&g));
    }

    #[test]
    fn void_rift_erases_enemies_and_boosts_own() {
        let mut g = game(&[4, 0]);
        put(&mut g, 3, 3, 0, 1); put(&mut g, 3, 4, 1, 2); put(&mut g, 4, 3, 1, 1); put(&mut g, 4, 4, 0, 2);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(VoidRift, tgt(3, 3)).unwrap();
        assert_eq!(cell(&g, 3, 4), (-1, 0));
        assert_eq!(cell(&g, 4, 3), (-1, 0));
        assert_eq!(cell(&g, 3, 3), (0, 3));
        assert!(cell(&g, 4, 4).0 == 0 || cell(&g, 4, 4).1 == 0);
        assert!(consistent(&g));
    }

    #[test]
    fn permafrost_freezes_blocks_orbs_and_expires() {
        let mut g = game(&[5, 0, 1]);
        put(&mut g, 4, 4, 1, 2); put(&mut g, 4, 5, 1, 1); put(&mut g, 0, 0, 0, 1); put(&mut g, 7, 7, 2, 1);
        ready(&mut g, 0);
        g.ability_full(Permafrost, tgt(4, 4)).unwrap();
        let nr = g.nr.as_ref().unwrap();
        assert_eq!(nr.cells[4 * 8 + 4].frozen, 2);
        assert_eq!(nr.cells[4 * 8 + 5].frozen, 2, "neighbours freeze too");
        assert!(!g.legal(4, 4) || g.current != 1, "frozen cells can't be clicked");
        g.current = 1;
        assert!(!g.legal(4, 4));
        // another player's chain into the frozen cell is blocked
        put(&mut g, 4, 3, 2, 3);
        g.current = 2;
        g.play_full(4, 3);
        assert_eq!(cell(&g, 4, 4), (1, 2), "frozen cell received nothing");
        assert_eq!(g.at(4, 3).count, 0, "the exploder spread normally elsewhere");
        assert!(consistent(&g));
    }

    #[test]
    fn absolute_zero_freezes_near_critical_enemies_and_they_shatter() {
        let mut g = game(&[5, 0]);
        put(&mut g, 4, 4, 1, 3); put(&mut g, 2, 2, 1, 1); put(&mut g, 0, 0, 0, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(AbsoluteZero, Target::default()).unwrap();
        assert_eq!(g.nr.as_ref().unwrap().cells[4 * 8 + 4].frozen, 3);
        assert_eq!(g.nr.as_ref().unwrap().cells[2 * 8 + 2].frozen, 0);
        // run rounds until it thaws and shatters in Cryo's colour
        for k in 0..12 {
            let me = g.current;
            let cell_to_use = (0..64).map(|i| (i / 8, i % 8)).find(|&(r, c)| g.legal(r, c) && (r, c) != (4, 4)).unwrap();
            let _ = (k, me);
            g.play_full(cell_to_use.0, cell_to_use.1);
            if g.at(4, 4).owner != 1 || g.at(4, 4).count < 3 { break; }
        }
        assert_ne!(cell(&g, 4, 4), (1, 3), "the frozen cell eventually shatters");
        assert!(consistent(&g));
    }

    #[test]
    fn ice_wall_protects_cells_from_conversion() {
        let mut g = game(&[5, 0]);
        put(&mut g, 4, 4, 0, 1); put(&mut g, 4, 5, 1, 3);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(IceWall, Target::default()).unwrap();
        assert!(g.nr.as_ref().unwrap().ice_wall[0]);
        // enemy explodes next to the walled cell
        put(&mut g, 4, 5, 1, 3);
        g.play_full(4, 5); // player 1 adds the 4th orb: explodes
        assert_eq!(g.at(4, 4).owner, 0, "walled cell is not converted");
    }

    #[test]
    fn ignite_detonates_a_cell_at_the_next_round() {
        let mut g = game(&[6, 0]);
        put(&mut g, 4, 4, 1, 1); put(&mut g, 0, 0, 0, 1);
        ready(&mut g, 0);
        g.ability_full(Ignite, tgt(4, 4)).unwrap();
        assert_eq!(g.nr.as_ref().unwrap().cells[4 * 8 + 4].ignite, 1);
        assert!(g.at(4, 4).count == 1);
        // player 1 moves; the round wraps at player 0's turn and the mark fires in Napalm's colour
        g.play_full(7, 7);
        assert_eq!(cell(&g, 4, 4), (-1, 0), "ignited cell exploded");
        assert_eq!(g.at(3, 4).owner, 0, "spread in Napalm's colour");
        assert!(consistent(&g));
    }

    #[test]
    fn ember_repels_and_encircle_classifies_by_neighbours() {
        let mut g = game(&[6, 0]);
        put(&mut g, 4, 4, 0, 1); put(&mut g, 4, 5, 0, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(Ember, tgt(4, 4)).unwrap();
        assert_eq!(g.nr.as_ref().unwrap().cells[4 * 8 + 4].backdraft, 0);
        assert_eq!(g.nr.as_ref().unwrap().cells[4 * 8 + 5].backdraft, 0);
        // encircle: enemy at (3,3) with 4 Napalm neighbours (8-directional) converts + ignites
        let mut g = game(&[6, 0]);
        put(&mut g, 3, 3, 1, 2);
        for (r, c) in [(2, 2), (2, 3), (2, 4), (3, 4)] { put(&mut g, r, c, 0, 1); }
        put(&mut g, 6, 6, 1, 2); put(&mut g, 6, 5, 0, 1); // one neighbour: drains 1
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(Encircle, Target::default()).unwrap();
        assert_eq!(g.at(3, 3).owner, 0);
        assert_eq!(g.nr.as_ref().unwrap().cells[3 * 8 + 3].ignite, 2);
        assert_eq!(cell(&g, 6, 6), (1, 1));
        assert!(consistent(&g));
    }

    #[test]
    fn corrode_infect_and_decay() {
        let mut g = game(&[7, 0]);
        put(&mut g, 3, 3, 1, 3); put(&mut g, 3, 4, 1, 2); put(&mut g, 4, 3, 0, 2);
        ready(&mut g, 0);
        g.ability_full(Corrode, tgt(3, 3)).unwrap();
        assert_eq!(cell(&g, 3, 3), (1, 1));
        assert_eq!(cell(&g, 3, 4), (1, 1));
        assert!(consistent(&g));
        // infect: the next explosion of that cell spreads in Venom's colour
        let mut g = game(&[7, 0]);
        put(&mut g, 4, 4, 1, 3); put(&mut g, 4, 5, 1, 1); put(&mut g, 0, 0, 0, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 1;
        g.ability_full(Infect, tgt(4, 4)).unwrap();
        g.current = 1;
        g.play_full(4, 4); // 4th orb: explodes
        assert_eq!(g.at(4, 5).owner, 0, "neighbour captured by the infector");
        assert!(consistent(&g));
        // decay: converts the chain of enemy cells
        let mut g = game(&[7, 0]);
        put(&mut g, 4, 4, 1, 3); put(&mut g, 4, 5, 1, 1); put(&mut g, 4, 6, 1, 3); put(&mut g, 0, 0, 0, 1);
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 2;
        g.ability_full(Decay, tgt(4, 4)).unwrap();
        assert_eq!(cell(&g, 4, 4), (0, 2));
        assert_eq!(cell(&g, 4, 5), (0, 2));
        assert_eq!(cell(&g, 4, 6), (1, 2), "2+ orb cells just lose one");
        assert!(consistent(&g));
    }

    #[test]
    fn meter_fills_from_chains_and_distributes_on_elimination() {
        let mut g = game(&[0, 1]);
        g.has_moved = vec![true, true];
        put(&mut g, 0, 0, 0, 1); put(&mut g, 0, 1, 1, 1);
        g.current = 0;
        g.play_full(0, 0); // corner explodes: combo 1 -> 4 meter, x1.5 underdog? both equal -> x1
        assert_eq!(g.nr.as_ref().unwrap().meter[0], 4);
        assert!(g.over, "player 1 lost its only orb");
        // desperation meter
        let mut g = game(&[0, 1, 2]);
        put(&mut g, 0, 0, 0, 3); put(&mut g, 1, 1, 1, 1); put(&mut g, 5, 5, 2, 1);
        g.nr.as_mut().unwrap().meter[1] = 40;
        g.orbs = vec![3, 1, 1];
        g.eliminated[1] = false;
        g.orbs[1] = 0; // player 1 has nothing left
        g.check_win();
        assert!(g.eliminated[1]);
        assert_eq!(g.nr.as_ref().unwrap().meter[2], 40 / 1, "all of it goes to the only survivor below the leader");
    }

    #[test]
    fn eliminate_clears_marks_keeps_ignite_and_hands_over_the_meter() {
        let mut g = game(&[0, 1, 2]);
        put(&mut g, 0, 0, 0, 1); put(&mut g, 1, 1, 1, 2); put(&mut g, 5, 5, 2, 1);
        {
            let nr = g.nr.as_mut().unwrap();
            let c = &mut nr.cells[9];
            c.frozen = 2; c.cryo = true; c.frozen_by = 0; c.infect = 0; c.backdraft = 1; c.ignite = 1; c.ignite_owner = 0;
            nr.meter[1] = 40;
        }
        g.eliminate(1);
        let nr = g.nr.as_ref().unwrap();
        let c = nr.cells[9];
        assert_eq!((c.frozen, c.infect, c.backdraft, c.cryo), (0, -1, -1, false));
        assert_eq!((c.ignite, c.ignite_owner), (1, 0));
        assert_eq!((nr.meter[1], nr.meter[0] + nr.meter[2]), (0, 40));
    }

    #[test]
    fn frozen_cells_are_not_legal_targets_for_abilities() {
        let mut g = game(&[5, 0]);
        put(&mut g, 4, 4, 1, 2);
        g.nr.as_mut().unwrap().cells[4 * 8 + 4].frozen = 2;
        ready(&mut g, 0);
        g.nr.as_mut().unwrap().ability_idx[0] = 0;
        assert!(g.activate(Permafrost, tgt(4, 4)).is_err());
    }

    /// Plays hundreds of random Nuclear Reaction games and checks the books never drift.
    #[test]
    fn fuzz_random_games_keep_orb_counts_consistent() {
        let mut seed = 0x1234_5678u32;
        let mut rnd = move |n: usize| { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed as usize) % n };
        for game_no in 0..300 {
            let players = 2 + rnd(3);
            let size = 6 + rnd(3);
            let chars: Vec<usize> = (0..players).map(|_| rnd(8)).collect();
            let mut g = Game::new(size, size, players);
            g.enable_nr(chars);
            for turn in 0..160 {
                if g.over { break; }
                let p = g.current;
                // charge meters often so abilities come up
                if rnd(3) == 0 { g.nr.as_mut().unwrap().meter[p] = METER_MAX; }
                if g.can_activate(p) && rnd(2) == 0 {
                    let a = g.current_ability(p).unwrap();
                    let cells: Vec<(usize, usize)> = (0..size * size).map(|i| (i / size, i % size)).collect();
                    let pick = |rnd: &mut dyn FnMut(usize) -> usize| cells[rnd(cells.len())];
                    let mut t = Target { cell: Some(pick(&mut rnd)), second: Some(pick(&mut rnd)), player: Some((p + 1 + rnd(players - 1)) % players) };
                    if a == PhantomStep { // make the two clicks plausible
                        if let Some(&s) = cells.iter().find(|&&(r, c)| g.at(r, c).owner == p as i8) { t.second = Some(s); }
                        if let Some(&d) = cells.iter().find(|&&(r, c)| g.at(r, c).owner == -1) { t.cell = Some(d); }
                    }
                    if g.ability_full(a, t).is_ok() { assert!(consistent(&g), "game {game_no} turn {turn}: {} broke the books", a.id()); continue; }
                }
                let legal: Vec<(usize, usize)> = (0..size * size).map(|i| (i / size, i % size)).filter(|&(r, c)| g.legal(r, c)).collect();
                if legal.is_empty() { break; }
                let (r, c) = legal[rnd(legal.len())];
                g.play_full(r, c);
                assert!(consistent(&g), "game {game_no} turn {turn}: books drifted after a move");
            }
        }
    }
}
