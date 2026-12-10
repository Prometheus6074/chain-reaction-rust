//! Port of ai-worker.js (minimax + alpha-beta, same scoring and quirks).
use crate::game::{neighbors, Game};
use crate::nr::{Ability, Flow, Nr, Target, Targeting};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Longest one decision may search; past it the search stops going deeper and scores with the heuristic, so the AI never hangs.
const BUDGET: Duration = Duration::from_secs(2);

/// Hard fires an ability only when it beats its best orb move by this much. Spending the meter already costs `METER_W`
/// points per meter %, so this is only a small buffer. Tuned by playing Hard vs Easy (0.06 / 1.0 won 98 of 112 games; 0.12 / 3.0 won 92).
const SAVE_MARGIN: f64 = 1.0;
/// Points per meter %: a full meter is worth about 2 orbs.
const METER_W: f64 = 0.06;

/// What the AI wants to do with its turn.
pub enum Action { Place(usize, usize), Ability(Ability, Target) }

struct Ai<'a> {
    me: usize,
    live: &'a Game, // original quirk: positional scoring reads the real board, not the simulated one
    memo: HashMap<Vec<u8>, f64>,
    n_players: usize,
    deadline: Instant,
    fresh: bool, // Nuclear Reaction search: positional scoring reads the position being scored, and cell effects count
}

impl<'a> Ai<'a> {
    fn heuristic(&self, g: &Game) -> f64 {
        if g.eliminated[self.me] { return f64::NEG_INFINITY; }
        if g.eliminated.iter().filter(|e| !**e).count() <= 1 { return f64::INFINITY; }
        let live = if self.fresh { g } else { self.live };
        let shield = self.fresh && g.nr.as_ref().map_or(false, |n| n.static_field[self.me] || n.ice_wall[self.me]); // threats can't capture us
        let mut score = g.orbs[self.me] as f64 * 3.0;
        for r in 0..live.rows {
            for c in 0..live.cols {
                let cell = live.at(r, c);
                if cell.owner != self.me as i8 { continue; }
                let cm = live.crit(r, c);
                if cell.count == cm - 1 { score += 8.0 } else if cell.count + 2 == cm { score += 3.0 }
                for (nr, nc) in neighbors(live.rows, live.cols, r, c) {
                    let n = live.at(nr, nc);
                    if n.owner != -1 && n.owner != self.me as i8 && n.count >= live.crit(nr, nc) - 1 {
                        if !shield { score -= 6.0; }
                    }
                }
            }
        }
        let others: i32 = (0..g.orbs.len())
            .filter(|&i| !g.eliminated[i] && i != self.me)
            .map(|i| g.orbs[i])
            .sum();
        score - others as f64 + 40.0 + g.nr.as_ref().filter(|_| self.fresh).map_or(0.0, |n| self.nr_bonus(g, n))
    }

    /// Nuclear Reaction extras, in orb-score units (me = +, opponents = -): the meter, and what each cell effect is worth.
    fn nr_bonus(&self, g: &Game, nr: &Nr) -> f64 {
        let me = self.me as i8;
        let alive_opp = |q: &usize| *q != self.me && !g.eliminated[*q];
        let mut s = METER_W * (nr.meter[self.me] - (0..g.orbs.len()).filter(alive_opp).map(|q| nr.meter[q]).sum::<i32>()) as f64;
        s += 8.0 * (0..g.orbs.len()).filter(alive_opp).filter(|&q| nr.blackout[q]).count() as f64; // they lose a turn
        s += 2.0 * nr.surge[self.me] as f64; // rounds of Surge left
        for (i, (cell, nc)) in g.grid.iter().zip(&nr.cells).enumerate() {
            let near = cell.owner != -1 && cell.count + 1 >= g.crit(i / g.cols, i % g.cols);
            let mut own = 0.0; // what the effects are worth to the cell's owner
            if nc.frozen > 0 { own += if near { -3.0 } else { 1.0 }; } // frozen: safe from capture, but a ready cell can't fire
            if nc.backdraft >= 0 && nc.backdraft == cell.owner { own += 2.5; } // Ember trap
            if cell.owner == me { s += own } else if cell.owner != -1 { s -= own }
            if nc.infect >= 0 && nc.infect != cell.owner { // its next explosion converts for the infector
                let w = if near { 4.0 } else { 2.0 };
                if nc.infect == me { s += w } else if cell.owner == me { s -= w }
            }
            if nc.ignite > 0 { // explodes in the igniter's colour
                if nc.ignite_owner == me { s += 3.0 } else if cell.owner == me { s -= 3.0 }
            }
        }
        s
    }

    /// The position after `turn` plays (r, c), and whose move it is. Nuclear Reaction searches use the real rules.
    fn after(&self, g: &Game, turn: usize, r: usize, c: usize) -> Option<(Game, usize)> {
        if self.fresh {
            let mut s = g.clone();
            s.play_full(r, c).then(|| { let next = s.current; (s, next) })
        } else {
            let s = g.sim_move(turn, r, c);
            let next = s.next_player(turn);
            Some((s, next))
        }
    }

    fn candidates(g: &Game, player: usize, max: usize) -> Vec<(usize, usize)> {
        let mut scored: Vec<(f64, usize, usize)> = vec![];
        for r in 0..g.rows {
            for c in 0..g.cols {
                let cell = g.at(r, c);
                if cell.owner != -1 && cell.owner != player as i8 { continue; }
                if g.nr.as_ref().map_or(false, |n| n.cells[r * g.cols + c].frozen > 0) { continue; }
                let cm = g.crit(r, c);
                let mut s = 0.0;
                if cell.owner == player as i8 { s += 8.0; }
                if cell.count == cm - 1 { s += 30.0 } else if cell.count + 2 == cm { s += 12.0 } else { s += cell.count as f64 * 2.0 }
                for (nr, nc) in neighbors(g.rows, g.cols, r, c) {
                    let n = g.at(nr, nc);
                    if n.owner != -1 && n.owner != player as i8 {
                        s += 3.0;
                        if n.count >= g.crit(nr, nc) - 1 { s += 5.0; s -= 4.0; }
                    }
                }
                scored.push((s, r, c));
            }
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap()); // stable, like JS sort
        scored.into_iter().take(max).map(|(_, r, c)| (r, c)).collect()
    }

    fn key(turn: usize, depth: u32, g: &Game) -> Vec<u8> {
        let mut k = vec![turn as u8, depth as u8];
        k.extend(g.grid.iter().flat_map(|c| [(c.owner + 1) as u8, c.count]));
        if let Some(n) = &g.nr {
            k.extend(n.cells.iter().flat_map(|c| [c.frozen, (c.infect + 1) as u8, (c.backdraft + 1) as u8, c.ignite]));
            k.extend(n.meter.iter().map(|&m| (m / 5) as u8));
        }
        k
    }

    fn minimax(&mut self, g: &Game, turn: usize, depth: u32, mut alpha: f64, mut beta: f64) -> f64 {
        let key = Self::key(turn, depth, g);
        if let Some(&v) = self.memo.get(&key) { return v; }
        if Instant::now() > self.deadline { return self.heuristic(g); }
        let survivors: Vec<usize> = (0..g.orbs.len()).filter(|&i| !g.eliminated[i]).collect();
        let val = if survivors.len() <= 1 {
            if survivors.len() == 1 && survivors[0] == self.me { f64::INFINITY } else { f64::NEG_INFINITY }
        } else if depth == 0 {
            self.heuristic(g)
        } else {
            let moves = Self::candidates(g, turn, 12);
            if moves.is_empty() {
                self.heuristic(g)
            } else if turn == self.me {
                let mut best = f64::NEG_INFINITY;
                for (r, c) in moves {
                    let Some((s, next)) = self.after(g, turn, r, c) else { continue };
                    let v = self.minimax(&s, next, depth - 1, alpha, beta);
                    best = best.max(v);
                    alpha = alpha.max(best);
                    if beta <= alpha { break; }
                }
                best
            } else if self.n_players == 2 {
                let mut worst = f64::INFINITY;
                for (r, c) in moves {
                    let Some((s, next)) = self.after(g, turn, r, c) else { continue };
                    let v = self.minimax(&s, next, depth - 1, alpha, beta);
                    worst = worst.min(v);
                    beta = beta.min(worst);
                    if beta <= alpha { break; }
                }
                worst
            } else {
                // 3+ players: each opponent plays greedily for itself
                let (mut best_v, mut br, mut bc) = (f64::NEG_INFINITY, moves[0].0, moves[0].1);
                for (r, c) in moves {
                    let Some((s, _)) = self.after(g, turn, r, c) else { continue };
                    let opp = Ai { me: turn, live: self.live, memo: HashMap::new(), n_players: 0, deadline: self.deadline, fresh: self.fresh }.heuristic(&s);
                    if opp > best_v { best_v = opp; br = r; bc = c; }
                }
                match self.after(g, turn, br, bc) {
                    Some((s, next)) => self.minimax(&s, next, depth - 1, alpha, beta),
                    None => self.heuristic(g),
                }
            }
        };
        self.memo.insert(key, val);
        val
    }
}

/// Best move for `me`, or None if there is none.
pub fn pick_move(real: &Game, me: usize, hard: bool) -> Option<(usize, usize)> {
    // Nuclear Reaction + Hard searches with the real rules (freezes, traps, Static Field...); Easy and classic keep the web AI,
    // which ignores them and only avoids frozen cells
    let nr_aware = hard && real.nr.is_some();
    let blocked: Vec<bool> = match &real.nr { Some(n) if !nr_aware => n.cells.iter().map(|c| c.frozen > 0).collect(), _ => vec![] };
    let plain = if nr_aware { Game { history: vec![], ..real.clone() } } else { real.plain_copy() };
    let g = &plain;
    let small = g.rows * g.cols <= 49;
    let depth = match (hard, nr_aware, small) { (true, true, true) => 3, (true, true, false) => 2, (true, false, true) => 4, (true, false, false) => 3, (false, _, true) => 2, _ => 1 };
    let mut moves = Ai::candidates(g, me, if hard { 8 } else { 12 });
    if !blocked.is_empty() {
        moves = Ai::candidates(g, me, usize::MAX).into_iter().filter(|&(r, c)| !blocked[r * g.cols + c]).take(if hard { 8 } else { 12 }).collect();
    }
    let mut ai = Ai { me, live: g, memo: HashMap::new(), n_players: g.orbs.len(), deadline: Instant::now() + BUDGET, fresh: nr_aware };
    let mut best = (f64::NEG_INFINITY, *moves.first()?);
    for (r, c) in moves {
        let Some((s, next)) = ai.after(g, me, r, c) else { continue };
        let score = if depth >= 2 {
            ai.minimax(&s, next, depth - 1, f64::NEG_INFINITY, f64::INFINITY)
        } else {
            ai.heuristic(&s)
        };
        if score > best.0 { best = (score, (r, c)); }
    }
    Some(best.1)
}

/// The best `n` items by `key`, highest first.
fn top<T>(mut v: Vec<T>, n: usize, key: impl Fn(&T) -> f64) -> Vec<T> {
    v.sort_by(|a, b| key(b).partial_cmp(&key(a)).unwrap());
    v.truncate(n);
    v
}

/// Cheap "is this cell worth trying": big, near-critical cells and cells touching enemies first.
fn cell_rank(g: &Game, me: usize, (r, c): (usize, usize)) -> f64 {
    let enemies = neighbors(g.rows, g.cols, r, c).into_iter().filter(|&(nr, nc)| { let o = g.at(nr, nc).owner; o != -1 && o != me as i8 }).count();
    g.at(r, c).count as f64 * 2.0 + enemies as f64 * 3.0 - g.crit(r, c) as f64
}

/// Every target worth trying for the ability, at most ~40 (each one is simulated). Pair picks are pruned hard:
/// source cells are your biggest, destinations are the cells where a cell would be closest to exploding.
fn targets(g: &Game, me: usize, a: Ability) -> Vec<Target> {
    const MAX: usize = 40;
    let cell = |(r, c)| Target { cell: Some((r, c)), ..Default::default() };
    let ok = |p: u8, (r, c): (usize, usize)| g.target_valid(a, me, p, r, c);
    let all: Vec<(usize, usize)> = (0..g.rows).flat_map(|r| (0..g.cols).map(move |c| (r, c))).collect();
    let rank = |&p: &(usize, usize)| cell_rank(g, me, p);
    match a.targeting() {
        Targeting::None => vec![Target::default()],
        Targeting::Row => (0..g.rows).filter_map(|r| (0..g.cols).map(|c| (r, c)).find(|&p| ok(1, p))).map(cell).collect(),
        Targeting::Col => (0..g.cols).filter_map(|c| (0..g.rows).map(|r| (r, c)).find(|&p| ok(1, p))).map(cell).collect(),
        Targeting::CellAny | Targeting::CellEnemy => top(all.into_iter().filter(|&p| ok(1, p)).collect(), MAX, rank).into_iter().map(cell).collect(),
        // Blackout: the strongest opponent first, so ties go to the biggest threat
        Targeting::Player => {
            let mut v: Vec<usize> = (0..g.orbs.len()).filter(|&q| q != me && !g.eliminated[q]).collect();
            v.sort_by_key(|&q| -g.orbs[q]);
            v.into_iter().map(|q| Target { player: Some(q), ..Default::default() }).collect()
        }
        Targeting::Cell2Own | Targeting::Cell2Any => {
            // Phantom Step: one of your cells -> an empty cell. Swap: one of your cells <-> any other cell.
            let own = top(all.iter().copied().filter(|&p| ok(1, p) && g.at(p.0, p.1).owner == me as i8).collect(), 4, rank);
            let dest_ok = |p: &(usize, usize)| ok(2, *p) && if a == Ability::Swap { g.at(p.0, p.1).owner != me as i8 } else { true };
            let dests = top(all.iter().copied().filter(dest_ok).collect(), 12, |&(r, c)| if a == Ability::Swap { rank(&(r, c)) } else { -(g.crit(r, c) as f64) * 10.0 + rank(&(r, c)) });
            own.iter().flat_map(|&src| dests.iter().filter(move |&&d| d != src).map(move |&d| Target { cell: Some(d), second: Some(src), player: None })).collect()
        }
    }
}

/// Score of a position once the opponent has answered: their best reply among their 6 best-looking moves (5.4: look ahead).
fn after_reply(ai: &Ai, g: &Game) -> f64 {
    if g.over || g.current == ai.me { return ai.heuristic(g); }
    let (mut worst, mut n) = (f64::INFINITY, 0);
    for (r, c) in Ai::candidates(g, g.current, usize::MAX) {
        let mut s = g.clone();
        if !s.play_full(r, c) { continue; }
        worst = worst.min(ai.heuristic(&s));
        n += 1;
        if n == 6 { break; }
    }
    if worst == f64::INFINITY { ai.heuristic(g) } else { worst }
}

/// Score of my best plain orb move, with the opponent's reply (Nuclear Reaction rules).
fn best_orb_score(ai: &Ai, g: &Game, max: usize) -> f64 {
    let (mut best, mut n) = (f64::NEG_INFINITY, 0);
    for (r, c) in Ai::candidates(g, ai.me, usize::MAX) {
        let mut s = g.clone();
        if !s.play_full(r, c) { continue; } // frozen cell
        best = best.max(after_reply(ai, &s));
        n += 1;
        if n == max { break; }
    }
    best
}

/// Easy fires its ability as soon as the meter is full, at a rough target (every 3rd one).
/// Hard fires only when the result clearly beats its best orb move, both judged after the opponent's reply.
fn pick_ability(real: &Game, me: usize, hard: bool) -> Option<Action> {
    if !real.can_activate(me) { return None; }
    let a = real.current_ability(me)?;
    let real = &Game { history: vec![], ..real.clone() }; // simulations don't need the undo history
    let deadline = Instant::now() + BUDGET;
    let ai = Ai { me, live: real, memo: HashMap::new(), n_players: real.orbs.len(), deadline, fresh: true };
    let mut best: Option<(f64, Target)> = None;
    for t in targets(real, me, a).into_iter().step_by(if hard { 1 } else { 3 }) {
        if Instant::now() > deadline { break; }
        let mut g = real.clone();
        let Ok(flow) = g.ability_full(a, t) else { continue };
        // Surge and Blackout keep the turn: the orb move that follows is part of the same play
        let score = if flow == Flow::KeepTurn { best_orb_score(&ai, &g, 8) } else { after_reply(&ai, &g) };
        if best.map_or(true, |b| score > b.0) { best = Some((score, t)); }
    }
    let (score, t) = best?;
    (!hard || score > best_orb_score(&ai, real, 8) + SAVE_MARGIN).then_some(Action::Ability(a, t))
}

/// The AI's turn: its ability if it wants it now, else an orb. Debug builds print how long it thought.
pub fn pick_action(real: &Game, me: usize, hard: bool) -> Option<Action> {
    let t = Instant::now();
    let act = pick_ability(real, me, hard).or_else(|| pick_move(real, me, hard).map(|(r, c)| Action::Place(r, c)));
    if cfg!(debug_assertions) {
        let what = match &act { Some(Action::Ability(a, _)) => a.name().to_string(), Some(Action::Place(r, c)) => format!("orb {r},{c}"), None => "nothing".into() };
        eprintln!("ai: {} {what} in {:?}", if hard { "hard" } else { "easy" }, t.elapsed());
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_returns_legal_moves_and_finishes_a_game() {
        let mut g = Game::new(6, 6, 2);
        for t in 0..300 {
            if g.over { break; }
            let m = pick_move(&g, g.current, t % 2 == 0).expect("a move exists");
            assert!(g.legal(m.0, m.1));
            g.play(m.0, m.1);
        }
        assert!(g.over, "AI vs AI should finish");
    }

    /// 8x8 Nuclear Reaction, Warhead (Carpet Bomb) for P0; P0 owns one orb in the corner, P1 one orb alone in row 3.
    fn bomb_game(extra_enemy: bool) -> Game {
        let mut g = Game::new(8, 8, 2);
        g.enable_nr(vec![0, 1]);
        g.has_moved = vec![true, true];
        g.grid[0] = crate::game::Cell { owner: 0, count: 1 };
        g.grid[3 * 8 + 2] = crate::game::Cell { owner: 1, count: 1 };
        if extra_enemy { g.grid[6 * 8 + 6] = crate::game::Cell { owner: 1, count: 1 }; }
        g.recount_orbs_for_test();
        g.nr.as_mut().unwrap().meter[0] = crate::nr::METER_MAX;
        g
    }

    #[test]
    fn easy_fires_a_full_meter() {
        assert!(matches!(pick_action(&bomb_game(true), 0, false), Some(Action::Ability(..))));
    }

    #[test]
    fn hard_saves_the_ability_unless_it_wins() {
        // one enemy orb on the board in row 3: the bomb wipes it out and wins
        assert!(matches!(pick_action(&bomb_game(false), 0, true), Some(Action::Ability(..))));
        // two enemy orbs far apart: the bomb gains nothing over a plain orb
        assert!(matches!(pick_action(&bomb_game(true), 0, true), Some(Action::Place(..))));
    }

    #[test]
    fn ability_without_targets_falls_back_to_an_orb() {
        let mut g = bomb_game(true);
        g.nr.as_mut().unwrap().chars = vec![2, 1]; // Blight: Overgrowth needs one of your cells next to the target
        g.grid[0] = crate::game::Cell { owner: -1, count: 0 }; // ... and now you own nothing
        g.grid[7 * 8 + 7] = crate::game::Cell { owner: 0, count: 1 };
        g.recount_orbs_for_test();
        g.nr.as_mut().unwrap().ability_idx[0] = 0;
        let a = g.current_ability(0).unwrap();
        assert!(!targets(&g, 0, a).is_empty());
        for c in g.nr.as_mut().unwrap().cells.iter_mut() { c.frozen = 2; }
        assert!(targets(&g, 0, a).is_empty());
        assert!(matches!(pick_action(&g, 0, false), Some(Action::Place(..)) | None));
    }

    #[test]
    fn cell_effects_and_meter_change_the_score() {
        let mut g = bomb_game(true);
        g.grid[4 * 8 + 4] = crate::game::Cell { owner: 1, count: 3 }; // an enemy cell one orb from exploding
        g.recount_orbs_for_test();
        let ai = Ai { me: 0, live: &g, memo: HashMap::new(), n_players: 2, deadline: Instant::now() + BUDGET, fresh: true };
        let base = ai.heuristic(&g);
        let mut f = g.clone(); f.nr.as_mut().unwrap().cells[4 * 8 + 4].frozen = 2;
        assert!(ai.heuristic(&f) > base, "freezing a ready enemy cell helps me");
        let mut t = g.clone(); t.nr.as_mut().unwrap().cells[4 * 8 + 4].infect = 0;
        assert!(ai.heuristic(&t) > base, "infecting it helps me");
        let mut m = g.clone(); m.nr.as_mut().unwrap().meter[0] = 0;
        assert!(ai.heuristic(&m) < base, "spending the meter costs");
    }

    #[test]
    fn hard_fires_the_first_ability_of_every_character_sometimes() {
        // an ability queue only advances when it fires, so a first ability Hard never fires would lock the character out
        for a in 0..8usize {
            let b = (a + 1) % 8;
            let mut g = Game::new(8, 8, 2);
            g.enable_nr(vec![a, b]);
            let mut fired = false;
            for _ in 0..40 {
                if g.over || fired { break; }
                if g.current == 0 && g.has_moved.iter().all(|&m| m) {
                    let mut c = g.clone();
                    c.nr.as_mut().unwrap().meter[0] = crate::nr::METER_MAX;
                    fired = matches!(pick_action(&c, 0, true), Some(Action::Ability(..)));
                }
                let (me, m) = (g.current, pick_move(&g, g.current, true));
                match m { Some((r, c)) => { g.play_full(r, c); } None => { let _ = me; break } }
            }
            assert!(fired, "{} never fires its first ability", crate::nr::CHARS[a].0);
        }
    }

    #[test]
    fn every_ability_only_offers_targets_the_game_accepts() {
        for ch in 0..8 {
            for idx in 0..3 {
                let mut g = bomb_game(true);
                g.grid[2 * 8 + 2] = crate::game::Cell { owner: 0, count: 2 };
                g.grid[4 * 8 + 4] = crate::game::Cell { owner: 1, count: 3 };
                g.recount_orbs_for_test();
                let nr = g.nr.as_mut().unwrap();
                nr.chars = vec![ch, 1];
                nr.ability_idx[0] = idx;
                let a = g.current_ability(0).unwrap();
                let ts = targets(&g, 0, a);
                assert!(!ts.is_empty(), "{} has targets", a.name());
                assert!(ts.len() <= 64, "{} stays cheap to search", a.name());
                for t in ts { assert!(g.clone().activate(a, t).is_ok(), "{} accepts {:?}", a.name(), t); }
            }
        }
    }

    #[test]
    fn ai_takes_a_winning_capture() {
        let mut g = Game::new(6, 6, 2);
        g.play(0, 0);
        g.play(0, 1);
        assert_eq!(pick_move(&g, 0, false), Some((0, 0))); // exploding the corner wipes P1
    }
}

#[cfg(test)]
mod balance {
    use super::*;

    /// Every player's orb count matches the board, and nobody owns a cell they have no orbs in.
    fn consistent(g: &Game) -> bool {
        (0..g.orbs.len()).all(|p| g.orbs[p] == g.grid.iter().filter(|c| c.owner == p as i8).map(|c| c.count as i32).sum::<i32>())
    }

    /// Apply the AI's action the way a whole turn runs; panics if the game refuses it.
    fn play(g: &mut Game, act: Action) {
        match act {
            Action::Place(r, c) => assert!(g.play_full(r, c), "illegal orb {r},{c}"),
            Action::Ability(a, t) => assert!(g.ability_full(a, t).is_ok(), "illegal {} {:?}", a.name(), t),
        }
    }

    #[test]
    fn ai_always_picks_a_legal_action() { // 6.1: every colour, every ability slot, both difficulties, real positions
        for a in 0..8usize {
            let mut g = Game::new(8, 8, 2);
            g.enable_nr(vec![a, (a + 1) % 8]);
            for _ in 0..16 {
                if g.over { break; }
                let me = g.current;
                for hard in [false, true] {
                    for idx in 0..3 {
                        let mut c = g.clone();
                        let nr = c.nr.as_mut().unwrap();
                        nr.meter[me] = crate::nr::METER_MAX;
                        nr.ability_idx[me] = idx;
                        match pick_action(&c, me, hard) { Some(act) => play(&mut c, act), None => panic!("no action for an open board") }
                    }
                }
                let (r, c) = pick_move(&g, me, true).unwrap();
                assert!(g.play_full(r, c));
            }
        }
    }

    #[test]
    fn ai_games_finish_with_consistent_orbs_for_all_colours() { // 6.2
        let mut used = 0;
        for a in 0..8usize {
            let mut g = Game::new(6, 6, 3);
            g.enable_nr(vec![a, (a + 3) % 8, (a + 5) % 8]);
            for t in 0..600 {
                if g.over { break; }
                let me = g.current;
                let act = pick_action(&g, me, (t / 3 + me) % 2 == 0).expect("an action exists");
                if matches!(act, Action::Ability(..)) { used += 1; }
                play(&mut g, act);
                assert!(consistent(&g), "orb counts drifted in game {a} at action {t}");
            }
            assert!(g.over, "3-player game {a} should finish");
        }
        assert!(used > 20, "abilities were used ({used})");
    }

    #[test]
    fn hard_clearly_beats_easy() { // 6.3: each character as Hard against the next, from both seats (16 games)
        let (mut wins, mut games) = (0, 0);
        for a in 0..8usize {
            for hard_seat in 0..2 {
                let mut g = Game::new(8, 8, 2);
                g.enable_nr(vec![a, (a + 1) % 8]);
                for _ in 0..500 {
                    if g.over { break; }
                    let me = g.current;
                    let act = pick_action(&g, me, me == hard_seat).expect("an action exists");
                    play(&mut g, act);
                }
                games += 1;
                if g.over && !g.eliminated[hard_seat] { wins += 1; }
            }
        }
        assert!(wins * 4 >= games * 3, "Hard won only {wins} of {games}"); // the full 112-game run wins about 87%
    }
}
