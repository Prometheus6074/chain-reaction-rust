//! Game state <-> the JSON the web version reads and writes.
use crate::game::{Cell, Game};
use crate::nr::NrCell;
use crate::net::items;
use serde_json::{json, Value};

pub const TURN_SECS: f64 = 30.0;

/// Firebase server clock minus ours, in ms; i64::MIN until measured (then we trust our own clock).
pub static CLOCK_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Local time at which the turn that began with state `d` runs out: its server write time + TURN_SECS,
/// like the web, so both clients count down to the same moment however long the animation took.
pub fn deadline_from(d: &Value, now: f64) -> f64 {
    let local_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64);
    deadline_at(d, now, local_ms, CLOCK_MS.load(std::sync::atomic::Ordering::Relaxed))
}
fn deadline_at(d: &Value, now: f64, local_ms: i64, clock_ms: i64) -> f64 {
    let Some(ts) = d["ts"].as_i64().filter(|_| clock_ms != i64::MIN) else { return now + TURN_SECS };
    let left = (ts + (TURN_SECS * 1000.) as i64 - local_ms - clock_ms) as f64 / 1000.;
    now + left.clamp(0., TURN_SECS)
}

pub fn serialize(g: &Game, seq: i64, uid: &str, mv: Option<(usize, usize)>, timers: &[f64], ability: Option<&Value>) -> Value {
    let rows: Vec<Value> = (0..g.rows).map(|r| {
        Value::Array((0..g.cols).map(|c| {
            let cell = g.at(r, c);
            match &g.nr {
                Some(nr) => {
                    let n = nr.cells[r * g.cols + c];
                    json!({ "o": cell.owner, "c": cell.count, "fr": n.frozen, "inf": n.infect, "bdr": n.backdraft, "ign": n.ignite,
                            "cry": n.cryo as u8, "fby": n.frozen_by, "igo": n.ignite_owner, "azf": n.abs_zero as u8 })
                }
                None => json!({ "o": cell.owner, "c": cell.count, "fr": 0, "inf": -1, "bdr": -1, "ign": 0, "cry": 0, "fby": -1, "igo": -1, "azf": 0 }),
            }
        }).collect())
    }).collect();
    let mut v = json!({
        "grid": rows, "current": g.current, "orbCount": g.orbs, "hasMoved": g.has_moved,
        "eliminated": g.eliminated, "over": g.over, "turn": g.turn,
        "moveSeq": seq, "writerUid": uid, "ts": { ".sv": "timestamp" },
    });
    if let Some((r, c)) = mv { v["move"] = json!({ "r": r, "c": c }); }
    if !timers.is_empty() { v["playerTimers"] = json!(timers.iter().map(|s| (s * 1000.).round() as i64).collect::<Vec<_>>()); }
    if let Some(nr) = &g.nr {
        v["nrMeter"] = json!(nr.meter);
        v["nrAbilityIdx"] = json!(nr.ability_idx);
        v["nrBlackout"] = json!(nr.blackout);
        v["nrSurge"] = json!(nr.surge);
        v["nrIceWall"] = json!(nr.ice_wall);
        v["nrStaticField"] = json!(nr.static_field);
    }
    if let Some(a) = ability { v["pendingAbility"] = a.clone(); }
    v
}

pub fn load_into(g: &mut Game, d: &Value) {
    let grid: Vec<Cell> = items(&d["grid"]).iter().flat_map(|row| items(row)).map(|c| Cell {
        owner: c["o"].as_i64().unwrap_or(-1) as i8,
        count: c["c"].as_u64().unwrap_or(0) as u8,
    }).collect();
    if grid.len() != g.rows * g.cols { return; }
    let orbs: Vec<i32> = items(&d["orbCount"]).iter().map(|v| v.as_i64().unwrap_or(0) as i32).collect();
    let flags = |k: &str| items(&d[k]).iter().map(|v| v.as_bool().unwrap_or(false)).collect::<Vec<_>>();
    let new_turn = d["turn"].as_u64().unwrap_or(0) as u32;
    let new_round = new_turn > g.turn;
    if g.nr.is_some() {
        let flag = |v: &Value| v.as_bool().unwrap_or(false) || v.as_i64().unwrap_or(0) > 0;
        let cells: Vec<NrCell> = items(&d["grid"]).iter().flat_map(|row| items(row)).map(|c| NrCell {
            frozen: c["fr"].as_u64().unwrap_or(0) as u8,
            infect: c["inf"].as_i64().unwrap_or(-1) as i8,
            backdraft: c["bdr"].as_i64().unwrap_or(-1) as i8,
            ignite: c["ign"].as_u64().unwrap_or(0) as u8,
            cryo: flag(&c["cry"]),
            frozen_by: c["fby"].as_i64().unwrap_or(-1) as i8,
            ignite_owner: c["igo"].as_i64().unwrap_or(-1) as i8,
            abs_zero: flag(&c["azf"]),
            air: -1,
        }).collect();
        let n = orbs.len();
        let ints = |k: &str| { let v: Vec<i64> = items(&d[k]).iter().map(|x| x.as_i64().unwrap_or(0)).collect(); if v.len() == n { Some(v) } else { None } };
        let bools = |k: &str| { let v: Vec<bool> = items(&d[k]).iter().map(|x| x.as_bool().unwrap_or(false)).collect(); if v.len() == n { Some(v) } else { None } };
        let nr = g.nr.as_mut().unwrap();
        if cells.len() == nr.cells.len() { nr.cells = cells; }
        if let Some(v) = ints("nrMeter") { nr.meter = v.iter().map(|&x| x as i32).collect(); }
        if let Some(v) = ints("nrAbilityIdx") { nr.ability_idx = v.iter().map(|&x| x as usize).collect(); }
        if let Some(v) = ints("nrSurge") { nr.surge = v.iter().map(|&x| x as u8).collect(); }
        if let Some(v) = bools("nrBlackout") { nr.blackout = v; }
        if let Some(v) = bools("nrIceWall") { nr.ice_wall = v; }
        if let Some(v) = bools("nrStaticField") { nr.static_field = v; }
        nr.surge_free = false; nr.surge_used = 0;
        if new_round { nr.round_start_orbs = orbs.clone(); } // approximates the web's per-client round snapshot
    }
    g.load(grid, d["current"].as_u64().unwrap_or(0) as usize, orbs, flags("hasMoved"), flags("eliminated"),
        d["over"].as_bool().unwrap_or(false), new_turn);
}

/// Per-player clocks (seconds) from a state, if it carries them (timed mode).
pub fn timers_from(d: &Value) -> Option<Vec<f64>> {
    let t: Vec<f64> = items(&d["playerTimers"]).iter().map(|v| v.as_f64().unwrap_or(0.) / 1000.).collect();
    if t.is_empty() { None } else { Some(t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_follows_the_server_write_time() {
        let st = json!({ "ts": 100_000 });
        // our clock is 5 s behind the server (clock_ms = +5000); the state was written 10 s ago on the server
        assert!((deadline_at(&st, 50., 105_000, 5_000) - 70.).abs() < 1e-6);
        assert_eq!(deadline_at(&st, 50., 0, i64::MIN), 80., "unmeasured clock: full turn from now");
        assert_eq!(deadline_at(&json!({ "ts": { ".sv": "timestamp" } }), 50., 0, 0), 80., "no usable ts");
        assert_eq!(deadline_at(&st, 50., 1_000_000, 0), 50., "long expired clamps to now");
    }

    #[test]
    fn state_round_trips_through_json() {
        let mut g = Game::new(6, 6, 3);
        g.play(0, 0); g.play(3, 3); g.play(5, 5); g.play(0, 0);
        let json = serialize(&g, 7, "abc", Some((0, 0)), &[90.0, 12.5, 0.0], None);
        // Firebase may hand back objects instead of arrays; emulate by re-parsing text
        let parsed: Value = serde_json::from_str(&json.to_string()).unwrap();
        let mut g2 = Game::new(6, 6, 3);
        load_into(&mut g2, &parsed);
        assert_eq!(g.grid, g2.grid);
        assert_eq!((g.current, g.turn, g.over), (g2.current, g2.turn, g2.over));
        assert_eq!(g.orbs, g2.orbs);
        assert_eq!(parsed["move"]["r"], 0);
        assert_eq!(timers_from(&parsed), Some(vec![90.0, 12.5, 0.0]));
    }

    #[test]
    fn nuclear_state_round_trips_through_json() {
        let mut g = Game::new(8, 8, 3);
        g.enable_nr(vec![5, 6, 7]);
        g.play_full(2, 2); g.play_full(4, 4); g.play_full(6, 6);
        {
            let nr = g.nr.as_mut().unwrap();
            nr.cells[10] = NrCell { frozen: 2, infect: 1, backdraft: 2, ignite: 1, cryo: true, frozen_by: 0, ignite_owner: 1, abs_zero: true, air: -1 };
            nr.meter = vec![40, 100, 7]; nr.ability_idx = vec![0, 2, 1]; nr.surge = vec![0, 3, 0];
            nr.blackout = vec![false, true, false]; nr.ice_wall = vec![true, false, false]; nr.static_field = vec![false, false, true];
        }
        let ab = json!({ "playerIdx": 1, "abilId": "decay", "target": { "r": 1, "c": 2 }, "secondTarget": null });
        let parsed: Value = serde_json::from_str(&serialize(&g, 9, "u", None, &[], Some(&ab)).to_string()).unwrap();
        assert_eq!(parsed["pendingAbility"]["abilId"], "decay");
        let mut g2 = Game::new(8, 8, 3);
        g2.enable_nr(vec![5, 6, 7]);
        load_into(&mut g2, &parsed);
        let (a, b) = (g.nr.as_ref().unwrap(), g2.nr.as_ref().unwrap());
        assert_eq!(a.cells, b.cells);
        assert_eq!((&a.meter, &a.ability_idx, &a.surge), (&b.meter, &b.ability_idx, &b.surge));
        assert_eq!((&a.blackout, &a.ice_wall, &a.static_field), (&b.blackout, &b.ice_wall, &b.static_field));
    }

    #[test]
    fn reads_firebase_sparse_object_form() {
        let v: Value = serde_json::from_str(r#"{"0":{"o":-1},"2":{"o":1}}"#).unwrap();
        let it = items(&v);
        assert_eq!(it.len(), 3);
        assert!(it[1].is_null());
    }
}
