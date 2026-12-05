//! Port of ai-worker.js (minimax + alpha-beta, same scoring and quirks).
use crate::game::{neighbors, Game};
use std::collections::HashMap;

struct Ai<'a> {
    me: usize,
    live: &'a Game, // original quirk: positional scoring reads the real board, not the simulated one
    memo: HashMap<Vec<u8>, f64>,
    n_players: usize,
}

impl<'a> Ai<'a> {
    fn heuristic(&self, g: &Game) -> f64 {
        if g.eliminated[self.me] { return f64::NEG_INFINITY; }
        if g.eliminated.iter().filter(|e| !**e).count() <= 1 { return f64::INFINITY; }
        let live = self.live;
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
                        score -= 6.0;
                    }
                }
            }
        }
        let others: i32 = (0..g.orbs.len())
            .filter(|&i| !g.eliminated[i] && i != self.me)
            .map(|i| g.orbs[i])
            .sum();
        score - others as f64 + 40.0
    }

    fn candidates(g: &Game, player: usize, max: usize) -> Vec<(usize, usize)> {
        let mut scored: Vec<(f64, usize, usize)> = vec![];
        for r in 0..g.rows {
            for c in 0..g.cols {
                let cell = g.at(r, c);
                if cell.owner != -1 && cell.owner != player as i8 { continue; }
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
        k
    }

    fn minimax(&mut self, g: &Game, turn: usize, depth: u32, mut alpha: f64, mut beta: f64) -> f64 {
        let key = Self::key(turn, depth, g);
        if let Some(&v) = self.memo.get(&key) { return v; }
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
                    let s = g.sim_move(turn, r, c);
                    let v = self.minimax(&s, s.next_player(turn), depth - 1, alpha, beta);
                    best = best.max(v);
                    alpha = alpha.max(best);
                    if beta <= alpha { break; }
                }
                best
            } else if self.n_players == 2 {
                let mut worst = f64::INFINITY;
                for (r, c) in moves {
                    let s = g.sim_move(turn, r, c);
                    let v = self.minimax(&s, s.next_player(turn), depth - 1, alpha, beta);
                    worst = worst.min(v);
                    beta = beta.min(worst);
                    if beta <= alpha { break; }
                }
                worst
            } else {
                // 3+ players: each opponent plays greedily for itself
                let (mut best_v, mut br, mut bc) = (f64::NEG_INFINITY, moves[0].0, moves[0].1);
                for (r, c) in moves {
                    let s = g.sim_move(turn, r, c);
                    let opp = Ai { me: turn, live: self.live, memo: HashMap::new(), n_players: 0 }.heuristic(&s);
                    if opp > best_v { best_v = opp; br = r; bc = c; }
                }
                let s = g.sim_move(turn, br, bc);
                self.minimax(&s, s.next_player(turn), depth - 1, alpha, beta)
            }
        };
        self.memo.insert(key, val);
        val
    }
}

/// Best move for `me`, or None if there is none.
pub fn pick_move(real: &Game, me: usize, hard: bool) -> Option<(usize, usize)> {
    // like the web AI, search ignores Nuclear Reaction rules; it only avoids frozen cells
    let blocked: Vec<bool> = match &real.nr { Some(n) => n.cells.iter().map(|c| c.frozen > 0).collect(), None => vec![] };
    let plain = real.plain_copy();
    let g = &plain;
    let small = g.rows * g.cols <= 49;
    let depth = if hard { if small { 4 } else { 3 } } else if small { 2 } else { 1 };
    let mut moves = Ai::candidates(g, me, if hard { 8 } else { 12 });
    if !blocked.is_empty() {
        moves = Ai::candidates(g, me, usize::MAX).into_iter().filter(|&(r, c)| !blocked[r * g.cols + c]).take(if hard { 8 } else { 12 }).collect();
    }
    let mut ai = Ai { me, live: g, memo: HashMap::new(), n_players: g.orbs.len() };
    let mut best = (f64::NEG_INFINITY, *moves.first()?);
    for (r, c) in moves {
        let s = g.sim_move(me, r, c);
        let score = if depth >= 2 {
            ai.minimax(&s, s.next_player(me), depth - 1, f64::NEG_INFINITY, f64::INFINITY)
        } else {
            ai.heuristic(&s)
        };
        if score > best.0 { best = (score, (r, c)); }
    }
    Some(best.1)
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

    #[test]
    fn ai_takes_a_winning_capture() {
        let mut g = Game::new(6, 6, 2);
        g.play(0, 0);
        g.play(0, 1);
        assert_eq!(pick_move(&g, 0, false), Some((0, 0))); // exploding the corner wipes P1
    }
}
