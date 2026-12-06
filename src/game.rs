//! Core rules. No UI, no async: the UI calls `place`, then `step` until it returns
//! None (one call = one explosion wave, so it can animate between waves), then `end_turn`.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub owner: i8, // -1 = empty
    pub count: u8,
}

#[derive(Clone)]
pub struct Game {
    pub rows: usize,
    pub cols: usize,
    pub grid: Vec<Cell>,
    pub current: usize,
    pub orbs: Vec<i32>,
    pub has_moved: Vec<bool>,
    pub eliminated: Vec<bool>,
    pub over: bool,
    pub turn: u32,
    pub combo: u32,
    pub max_combo: u32,
    pub max_combo_by: usize, // who made it, for the win summary
    pub(crate) pending: Vec<usize>, // cells that may be unstable, in insertion order
    pub(crate) history: Vec<Snapshot>,
    pub nr: Option<Box<crate::nr::Nr>>, // Nuclear Reaction state (None = classic rules)
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    nr: Option<Box<crate::nr::Nr>>,
    grid: Vec<Cell>,
    current: usize,
    orbs: Vec<i32>,
    has_moved: Vec<bool>,
    eliminated: Vec<bool>,
    turn: u32,
}

pub fn crit(rows: usize, cols: usize, r: usize, c: usize) -> u8 {
    let er = r == 0 || r == rows - 1;
    let ec = c == 0 || c == cols - 1;
    if er && ec { 2 } else if er || ec { 3 } else { 4 }
}

pub fn neighbors(rows: usize, cols: usize, r: usize, c: usize) -> Vec<(usize, usize)> {
    let mut n = Vec::with_capacity(4);
    if r > 0 { n.push((r - 1, c)); }
    if r < rows - 1 { n.push((r + 1, c)); }
    if c > 0 { n.push((r, c - 1)); }
    if c < cols - 1 { n.push((r, c + 1)); }
    n
}

impl Game {
    pub fn new(rows: usize, cols: usize, players: usize) -> Self {
        Game {
            rows, cols,
            grid: vec![Cell { owner: -1, count: 0 }; rows * cols],
            current: 0,
            orbs: vec![0; players],
            has_moved: vec![false; players],
            eliminated: vec![false; players],
            over: false, turn: 0, combo: 0, max_combo: 0, max_combo_by: 0,
            pending: vec![], history: vec![], nr: None,
        }
    }

    #[cfg(test)]
    pub fn recount_orbs_for_test(&mut self) { self.recount_orbs(); }
    pub fn crit(&self, r: usize, c: usize) -> u8 { crit(self.rows, self.cols, r, c) }
    pub fn at(&self, r: usize, c: usize) -> Cell { self.grid[r * self.cols + c] }
    pub fn cell(&self, r: usize, c: usize) -> Cell { self.grid[r * self.cols + c] }
    pub fn winner(&self) -> Option<usize> {
        if !self.over { return None; }
        self.eliminated.iter().position(|e| !e)
    }


    pub fn legal(&self, r: usize, c: usize) -> bool {
        let o = self.cell(r, c).owner;
        !self.over && (o == -1 || o as usize == self.current)
            && self.nr.as_ref().map_or(true, |n| n.cells[r * self.cols + c].frozen == 0)
    }

    pub(crate) fn push_snapshot(&mut self) {
        self.history.push(Snapshot {
            grid: self.grid.clone(), current: self.current, orbs: self.orbs.clone(),
            has_moved: self.has_moved.clone(), eliminated: self.eliminated.clone(), turn: self.turn,
            nr: self.nr.clone(),
        });
    }

    /// Position without Nuclear Reaction state or history (what the AI searches on, like the web version).
    pub fn plain_copy(&self) -> Game { Game { history: vec![], pending: vec![], nr: None, ..self.clone() } }

    /// Place an orb for the current player. Returns false if illegal.
    pub fn place(&mut self, r: usize, c: usize) -> bool {
        if !self.legal(r, c) { return false; }
        self.push_snapshot();
        let p = self.current;
        let i = r * self.cols + c;
        self.grid[i].owner = p as i8;
        self.grid[i].count += 1;
        self.orbs[p] += 1;
        self.has_moved[p] = true;
        self.combo = 0;
        self.pending.clear();
        if self.grid[i].count >= self.crit(r, c) { self.pending.push(i); }
        true
    }

    /// Run one explosion wave. Returns the exploded cells (r, c, owner), or None when stable/over.
    pub fn step(&mut self) -> Option<Vec<(usize, usize, usize)>> {
        if self.over { return None; }
        if self.nr.is_some() { return self.step_nr(); }
        let unstable: Vec<usize> = std::mem::take(&mut self.pending)
            .into_iter()
            .filter(|&i| self.grid[i].count >= self.crit(i / self.cols, i % self.cols))
            .collect();
        if unstable.is_empty() { return None; }
        self.combo += 1;
        if self.combo > self.max_combo { self.max_combo = self.combo; self.max_combo_by = self.current; }
        let mut out = vec![];
        for &i in &unstable {
            let (r, c) = (i / self.cols, i % self.cols);
            let owner = self.grid[i].owner as usize;
            let cm = self.crit(r, c);
            out.push((r, c, owner));
            self.grid[i].count -= cm;
            self.orbs[owner] -= cm as i32;
            if self.grid[i].count == 0 { self.grid[i].owner = -1; }
            else if self.grid[i].count >= cm { self.pending.push(i); }
            for (nr, nc) in neighbors(self.rows, self.cols, r, c) {
                let ni = nr * self.cols + nc;
                let n = &mut self.grid[ni];
                if n.owner != -1 && n.owner as usize != owner {
                    self.orbs[n.owner as usize] -= n.count as i32;
                    self.orbs[owner] += n.count as i32;
                }
                n.owner = owner as i8;
                n.count += 1;
                self.orbs[owner] += 1;
                if n.count >= crit(self.rows, self.cols, nr, nc) && !self.pending.contains(&ni) {
                    self.pending.push(ni);
                }
            }
        }
        if self.check_win() { self.pending.clear(); }
        Some(out)
    }

    pub(crate) fn check_win(&mut self) -> bool {
        if !self.has_moved.iter().all(|&m| m) { return false; }
        for i in 0..self.orbs.len() {
            if !self.eliminated[i] && self.orbs[i] <= 0 { self.eliminated[i] = true; self.nr_distribute_meter(i); }
        }
        if self.eliminated.iter().filter(|e| !**e).count() == 1 { self.over = true; }
        self.over
    }

    /// Call after `step` returned None. Advances to the next live player.
    pub fn end_turn(&mut self) {
        if self.nr.is_some() { return self.end_turn_nr(); }
        if self.over || self.check_win() { return; }
        let n = self.orbs.len();
        let mut next = (self.current + 1) % n;
        let mut guard = 0;
        while self.eliminated[next] && guard < n { next = (next + 1) % n; guard += 1; }
        if next <= self.current { self.turn += 1; }
        self.current = next;
    }

    /// Remove a player (timed mode): wipe their orbs, hand over the turn, maybe end the game.
    pub fn eliminate(&mut self, p: usize) {
        if self.over || self.eliminated[p] { return; }
        for i in 0..self.grid.len() {
            if self.grid[i].owner != p as i8 { continue; }
            self.grid[i] = Cell { owner: -1, count: 0 };
            if let Some(nr) = self.nr.as_mut() { // wipe freeze/infect/ember marks, keep the ignite countdown
                let c = nr.cells[i];
                nr.cells[i] = crate::nr::NrCell { ignite: c.ignite, ignite_owner: c.ignite_owner, ..Default::default() };
            }
        }
        self.orbs[p] = 0;
        self.eliminated[p] = true;
        self.nr_distribute_meter(p);
        self.has_moved[p] = true;
        self.pending.clear();
        if self.eliminated.iter().filter(|e| !**e).count() == 1 { self.over = true; return; }
        if self.current == p { self.current = self.next_player(p); }
    }

    /// Replace the position with an authoritative one (online sync).
    pub fn load(&mut self, grid: Vec<Cell>, current: usize, orbs: Vec<i32>, has_moved: Vec<bool>, eliminated: Vec<bool>, over: bool, turn: u32) {
        self.grid = grid; self.current = current; self.orbs = orbs; self.has_moved = has_moved;
        self.eliminated = eliminated; self.over = over; self.turn = turn;
        self.pending.clear(); self.history.clear(); self.combo = 0;
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.history.pop() else { return false };
        self.grid = s.grid; self.current = s.current; self.orbs = s.orbs;
        self.has_moved = s.has_moved; self.eliminated = s.eliminated; self.turn = s.turn; self.nr = s.nr;
        self.over = false; self.pending.clear();
        true
    }

    /// Cheap copy of the position after `player` moves at (r, c): no history, no turn advance (AI search).
    pub fn sim_move(&self, player: usize, r: usize, c: usize) -> Game {
        let mut s = Game { history: vec![], pending: vec![], ..self.clone() };
        let i = r * s.cols + c;
        s.grid[i].owner = player as i8;
        s.grid[i].count += 1;
        s.orbs[player] += 1;
        s.has_moved[player] = true;
        if s.grid[i].count >= s.crit(r, c) { s.pending.push(i); }
        let mut guard = 0;
        while s.step().is_some() && guard < 800 { guard += 1; }
        s
    }

    pub fn next_player(&self, from: usize) -> usize {
        let n = self.orbs.len();
        let mut next = (from + 1) % n;
        let mut guard = 0;
        while self.eliminated[next] && guard < n { next = (next + 1) % n; guard += 1; }
        next
    }

    /// Play a whole move without animating (used by tests).
    #[cfg(test)]
    pub fn play(&mut self, r: usize, c: usize) -> bool {
        if !self.place(r, c) { return false; }
        let mut guard = 0;
        while self.step().is_some() && guard < 800 { guard += 1; }
        self.end_turn();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(g: &Game) -> i32 { g.grid.iter().map(|c| c.count as i32).sum() }

    #[test]
    fn crit_masses() {
        assert_eq!(crit(6, 6, 0, 0), 2);
        assert_eq!(crit(6, 6, 0, 3), 3);
        assert_eq!(crit(6, 6, 2, 3), 4);
    }

    #[test]
    fn corner_explodes_and_converts() {
        let mut g = Game::new(6, 6, 2);
        g.play(0, 0); // P0 corner = 1
        g.play(0, 1); // P1 next to it
        g.play(0, 0); // P0 corner = 2 -> explodes into (0,1) and (1,0), converting (0,1)
        assert_eq!(g.cell(0, 0).owner, -1);
        assert_eq!(g.cell(0, 1), Cell { owner: 0, count: 2 });
        assert_eq!(g.cell(1, 0), Cell { owner: 0, count: 1 });
        assert!(g.over); // P1 lost its only orb
        assert_eq!(g.winner(), Some(0));
    }

    #[test]
    fn counts_stay_consistent_and_undo_restores() {
        let mut g = Game::new(6, 6, 3);
        let mut seed = 12345u32;
        for _ in 0..200 {
            if g.over { break; }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let (r, c) = ((seed >> 8) as usize % 6, (seed >> 16) as usize % 6);
            g.play(r, c);
            assert_eq!(g.orbs.iter().sum::<i32>(), total(&g));
        }
        let before = g.grid.clone();
        let mut g2 = g.clone();
        if !g2.over {
            let (r, c) = (0..36).map(|i| (i / 6, i % 6)).find(|&(r, c)| g2.legal(r, c)).unwrap();
            g2.play(r, c);
            g2.undo();
            assert_eq!(g2.grid, before);
        }
    }

    #[test]
    fn eliminate_wipes_orbs_and_passes_turn() {
        let mut g = Game::new(6, 6, 3);
        g.play(0, 0); g.play(5, 5); g.play(2, 2); // P0, P1, P2; now P0 to move
        g.eliminate(0);
        assert_eq!(g.current, 1);
        assert_eq!(g.orbs[0], 0);
        assert_eq!(g.at(0, 0).owner, -1);
        g.eliminate(1);
        assert!(g.over);
        assert_eq!(g.winner(), Some(2));
    }

    #[test]
    fn illegal_move_rejected() {
        let mut g = Game::new(6, 6, 2);
        g.play(3, 3);
        assert!(!g.place(3, 3)); // P1 can't take P0's cell
    }
}
