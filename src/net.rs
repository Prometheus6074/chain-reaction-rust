//! Firebase Realtime Database over plain REST, on a worker thread. Same `rooms/CODE/...` layout as
//! the web version, so desktop and browser players share rooms. Polling instead of streaming.
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const DB: &str = "https://chainreaction-8485f-default-rtdb.asia-southeast1.firebasedatabase.app";
pub const PALETTE: [&str; 8] = ["#ff3355", "#2a7fff", "#1fd97a", "#ffcc00", "#cc44ff", "#00ddff", "#ff6633", "#aaff33"];

pub enum Cmd {
    Create { rows: usize, cols: usize, players: usize, timed: u32, nuclear: bool, name: String, password: String },
    Join { code: String, password: String, name: String },
    Random { name: String },
    CycleColor,
    Start { count: usize, names: Vec<String>, colors: Vec<String>, state: Value },
    Push(Value),
    Leave { in_game: bool, name: String },
    Chat(Value),
    Vote { idx: usize, yes: bool },
    ClearRematch,
}

pub enum Evt {
    Joined { code: String, slot: usize, host: bool },
    Err(String),
    Room(Value),
    RoomGone,
    GameStart(Value),
    State(Value),
    Disc(Value),
    Chat(Vec<Value>),
    Rematch(Value),
}

pub struct Net { tx: Sender<Cmd>, rx: Receiver<Evt>, pub uid: String }

impl Net {
    pub fn new() -> Net {
        let (tx, wrx) = channel();
        let (wtx, rx) = channel();
        let uid = rand_string(10, "abcdefghijklmnopqrstuvwxyz0123456789");
        let u = uid.clone();
        std::thread::spawn(move || Worker::new(u, wtx).run(wrx));
        Net { tx, rx, uid }
    }
    pub fn send(&self, c: Cmd) { let _ = self.tx.send(c); }
    pub fn poll(&self) -> Option<Evt> { self.rx.try_recv().ok() }
}

/// Apply one Firebase streaming event ({"path": "/a/b", "data": ...}) to a local copy of the node.
pub fn apply_event(tree: &mut Value, kind: &str, ev: &Value) {
    let path: Vec<&str> = ev["path"].as_str().unwrap_or("/").split('/').filter(|s| !s.is_empty()).collect();
    let data = &ev["data"];
    if kind == "patch" {
        if let Some(o) = data.as_object() { for (k, v) in o { let mut p = path.clone(); p.extend(k.split('/').filter(|s| !s.is_empty())); set_path(tree, &p, v.clone()); } }
    } else {
        set_path(tree, &path, data.clone());
    }
}

fn set_path(node: &mut Value, path: &[&str], v: Value) {
    match path.split_first() {
        None => *node = v,
        Some((k, rest)) => {
            if !node.is_object() { *node = json!({}); }
            let o = node.as_object_mut().unwrap();
            if rest.is_empty() && v.is_null() { o.remove(*k); }
            else { set_path(o.entry(k.to_string()).or_insert(Value::Null), rest, v); }
            if o.is_empty() { *node = Value::Null; }
        }
    }
}

/// Streams one node over Server-Sent Events, so no intermediate value is ever missed
/// (the rematch votes are deleted by the web clients a moment after the last "yes").
fn stream_rematch(url: String, tx: Sender<Evt>, stop: Arc<AtomicBool>) {
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new().expect("tls")))
        .timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(90)).build();
    while !stop.load(Ordering::Relaxed) {
        if let Ok(resp) = agent.get(&url).set("Accept", "text/event-stream").call() {
            let mut tree = Value::Null;
            let mut event = String::new();
            for line in BufReader::new(resp.into_reader()).lines() {
                if stop.load(Ordering::Relaxed) { return; }
                let Ok(line) = line else { break };
                if let Some(e) = line.strip_prefix("event:") { event = e.trim().to_string(); }
                else if let Some(d) = line.strip_prefix("data:") {
                    match event.as_str() {
                        "put" | "patch" => {
                            if let Ok(ev) = serde_json::from_str::<Value>(d.trim()) {
                                apply_event(&mut tree, &event, &ev);
                                let _ = tx.send(Evt::Rematch(tree.clone()));
                            }
                        }
                        "cancel" | "auth_revoked" => break,
                        _ => {}
                    }
                }
            }
        }
        for _ in 0..10 { if stop.load(Ordering::Relaxed) { return; } std::thread::sleep(Duration::from_millis(100)); }
    }
}

fn rand_string(n: usize, chars: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let chars: Vec<char> = chars.chars().collect();
    let stack = 0u8;
    let mut x = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64
        ^ ((&stack as *const u8 as u64) << 17) ^ 0x9E3779B97F4A7C15;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; chars[(x % chars.len() as u64) as usize] }).collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

/// Firebase turns {0:..,1:..} into arrays and sparse ones into objects; read both.
pub fn items(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Object(o) => {
            let max = o.keys().filter_map(|k| k.parse::<usize>().ok()).max().map(|m| m + 1).unwrap_or(0);
            (0..max).map(|i| o.get(&i.to_string()).cloned().unwrap_or(Value::Null)).collect()
        }
        _ => vec![],
    }
}

enum Phase { Idle, Lobby, Game { last_seq: i64, last_disc: i64, last_chat: Option<String>, tick: u32 } }

struct Worker {
    agent: ureq::Agent, tx: Sender<Evt>, uid: String,
    code: String, slot: usize, host: bool, phase: Phase,
    stream_stop: Option<Arc<AtomicBool>>,
}

type R<T> = Result<T, String>;

impl Worker {
    fn new(uid: String, tx: Sender<Evt>) -> Worker {
        let agent = ureq::AgentBuilder::new()
            .tls_connector(Arc::new(native_tls::TlsConnector::new().expect("tls")))
            .timeout(Duration::from_secs(10)).build();
        Worker { agent, tx, uid, code: String::new(), slot: 0, host: false, phase: Phase::Idle, stream_stop: None }
    }

    fn url(&self, path: &str) -> String {
        let db = std::env::var("CR_DB").unwrap_or_else(|_| DB.to_string());
        match path.split_once('?') { // ".json" goes before the query string
            Some((p, q)) => format!("{db}/{p}.json?{q}"),
            None => format!("{db}/{path}.json"),
        }
    }
    fn get(&self, path: &str) -> R<Value> {
        let s = self.agent.get(&self.url(path)).call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())?;
        serde_json::from_str(&s).map_err(|e| e.to_string())
    }
    fn put(&self, path: &str, v: &Value) -> R<()> {
        self.agent.put(&self.url(path)).send_string(&v.to_string()).map(|_| ()).map_err(|e| e.to_string())
    }
    fn patch(&self, path: &str, v: &Value) -> R<()> {
        self.agent.request("PATCH", &self.url(path)).send_string(&v.to_string()).map(|_| ()).map_err(|e| e.to_string())
    }
    fn delete(&self, path: &str) -> R<()> {
        self.agent.delete(&self.url(path)).call().map(|_| ()).map_err(|e| e.to_string())
    }
    /// Take a slot only if it is still empty (Firebase conditional write via ETag).
    fn claim(&self, code: &str, slot: usize, name: &str) -> R<bool> {
        let path = format!("rooms/{code}/slots/{slot}");
        let resp = self.agent.get(&self.url(&path)).set("X-Firebase-ETag", "true").call().map_err(|e| e.to_string())?;
        let etag = resp.header("ETag").unwrap_or("null_etag").to_string();
        let body: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if !body.is_null() { return Ok(false); }
        let v = json!({ "uid": self.uid, "joined": true, "name": name, "color": PALETTE[slot] });
        match self.agent.put(&self.url(&path)).set("if-match", &etag).send_string(&v.to_string()) {
            Ok(_) => Ok(true),
            Err(ureq::Error::Status(412, _)) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }

    fn stop_stream(&mut self) { if let Some(s) = self.stream_stop.take() { s.store(true, Ordering::Relaxed); } }
    fn start_rematch_stream(&mut self) {
        self.stop_stream();
        let stop = Arc::new(AtomicBool::new(false));
        self.stream_stop = Some(stop.clone());
        let url = self.url(&format!("rooms/{}/rematch", self.code));
        let tx = self.tx.clone();
        std::thread::spawn(move || stream_rematch(url, tx, stop));
    }

    fn enter_lobby(&mut self, code: String, slot: usize, host: bool) {
        self.code = code.clone(); self.slot = slot; self.host = host; self.phase = Phase::Lobby;
        let _ = self.tx.send(Evt::Joined { code, slot, host });
    }

    fn open_slot(room: &Value) -> Option<usize> {
        let n = room["config"]["numPlayers"].as_u64().unwrap_or(2) as usize;
        let slots = items(&room["slots"]);
        (0..n).find(|&i| slots.get(i).map_or(true, |s| s.is_null()))
    }

    fn handle(&mut self, cmd: Cmd) -> R<()> {
        match cmd {
            Cmd::Create { rows, cols, players, timed, nuclear, name, password } => {
                let code = rand_string(6, "ABCDEFGHJKLMNPQRSTUVWXYZ23456789");
                let mut room = json!({
                    "config": { "rows": rows, "cols": cols, "numPlayers": players, "timedMode": timed > 0, "timedSeconds": if timed > 0 { timed } else { 60 }, "nuclearMode": nuclear },
                    "slots": { "0": { "uid": self.uid, "joined": true, "name": name, "color": PALETTE[0] } },
                    "hostUid": self.uid, "status": "lobby",
                    "hasPassword": !password.is_empty(),
                    "createdAt": { ".sv": "timestamp" },
                });
                if !password.is_empty() { room["password"] = json!(password); }
                self.put(&format!("rooms/{code}"), &room)?;
                self.enter_lobby(code, 0, true);
            }
            Cmd::Join { code, password, name } => {
                let code = code.trim().to_uppercase();
                if code.len() < 4 { return Err("Please enter a valid room code.".into()); }
                let room = self.get(&format!("rooms/{code}"))?;
                if room.is_null() { return Err("Room not found. Check the code and try again.".into()); }
                if room["status"] != "lobby" { return Err("This game has already started.".into()); }
                if room["hasPassword"] == true && room["password"].as_str() != Some(password.as_str()) {
                    return Err("This room needs the right password.".into());
                }
                let slot = Self::open_slot(&room).ok_or("This room is full!")?;
                if !self.claim(&code, slot, &name)? { return Err("Someone took that slot, try again.".into()); }
                self.enter_lobby(code, slot, false);
            }
            Cmd::Random { name } => {
                let rooms = match self.get("rooms?orderBy=%22status%22&equalTo=%22lobby%22") {
                    Ok(v) => v,
                    Err(_) => { // no .indexOn rule: list every code, check statuses in parallel, then fetch the lobbies
                        let codes = self.get("rooms?shallow=true")?;
                        let keys: Vec<String> = codes.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
                        let chunk = (keys.len() / 12).max(1);
                        let lobbies: Vec<String> = std::thread::scope(|s| {
                            let hs: Vec<_> = keys.chunks(chunk).map(|ks| {
                                let w = &*self;
                                s.spawn(move || ks.iter().filter(|k| w.get(&format!("rooms/{k}/status")).map_or(false, |v| v == "lobby")).cloned().collect::<Vec<_>>())
                            }).collect();
                            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
                        });
                        let mut m = serde_json::Map::new();
                        for k in lobbies { if let Ok(r) = self.get(&format!("rooms/{k}")) { m.insert(k, r); } }
                        Value::Object(m)
                    }
                };
                let mut open: Vec<(String, usize)> = vec![];
                if let Some(o) = rooms.as_object() {
                    for (code, room) in o {
                        if room["status"] != "lobby" || room["hasPassword"] == true { continue; }
                        if let Some(s) = Self::open_slot(room) { open.push((code.clone(), s)); }
                    }
                }
                if open.is_empty() { return Err("No public rooms available. Create one!".into()); }
                let (code, slot) = open[(now_ms() as usize) % open.len()].clone();
                if !self.claim(&code, slot, &name)? { return Err("Room was taken, try again!".into()); }
                self.enter_lobby(code, slot, false);
            }
            Cmd::CycleColor => {
                let slots = items(&self.get(&format!("rooms/{}/slots", self.code))?);
                let used: Vec<String> = slots.iter().enumerate()
                    .filter(|(i, s)| *i != self.slot && !s.is_null())
                    .filter_map(|(_, s)| s["color"].as_str().map(String::from)).collect();
                let cur = slots.get(self.slot).and_then(|s| s["color"].as_str()).and_then(|c| PALETTE.iter().position(|p| *p == c)).unwrap_or(self.slot);
                let mut next = (cur + 1) % 8;
                for _ in 0..8 { if used.iter().any(|u| u == PALETTE[next]) { next = (next + 1) % 8 } else { break } }
                self.put(&format!("rooms/{}/slots/{}/color", self.code, self.slot), &json!(PALETTE[next]))?;
            }
            Cmd::Start { count, names, colors, state } => {
                if !self.host { return Ok(()); }
                let seq = state["moveSeq"].as_i64().unwrap_or(1);
                self.patch(&format!("rooms/{}", self.code), &json!({
                    "config/numPlayers": count, "config/playerNames": names, "config/playerColors": colors,
                    "state": state, "status": "playing",
                }))?;
                let _ = seq; // the poll below picks the room up as GameStart like every other client
            }
            Cmd::Push(state) => {
                let seq = state["moveSeq"].as_i64().unwrap_or(0);
                let over = state["over"] == true;
                if let Phase::Game { last_seq, .. } = &mut self.phase { *last_seq = (*last_seq).max(seq); }
                self.put(&format!("rooms/{}/state", self.code), &state)?;
                if over { self.put(&format!("rooms/{}/status", self.code), &json!("over"))?; }
                if state["rematch"] == true { self.put(&format!("rooms/{}/status", self.code), &json!("playing"))?; }
            }
            Cmd::Chat(msg) => {
                self.agent.post(&self.url(&format!("rooms/{}/chat", self.code))).send_string(&msg.to_string()).map_err(|e| e.to_string())?;
            }
            Cmd::Vote { idx, yes } => self.put(&format!("rooms/{}/rematch/{idx}", self.code), &json!(if yes { "yes" } else { "no" }))?,
            Cmd::ClearRematch => { let _ = self.delete(&format!("rooms/{}/rematch", self.code)); }
            Cmd::Leave { in_game, name } => {
                if !self.code.is_empty() {
                    let c = self.code.clone();
                    if in_game {
                        let _ = self.put(&format!("rooms/{c}/disconnected"), &json!({ "playerIndex": self.slot, "name": name, "ts": now_ms() }));
                    } else if self.host {
                        let _ = self.delete(&format!("rooms/{c}"));
                    } else {
                        let _ = self.delete(&format!("rooms/{c}/slots/{}", self.slot));
                    }
                }
                self.stop_stream();
                self.phase = Phase::Idle; self.code.clear();
            }
        }
        Ok(())
    }

    fn poll(&mut self) -> R<()> {
        match &mut self.phase {
            Phase::Idle => {}
            Phase::Lobby => {
                let room = self.get(&format!("rooms/{}", self.code))?;
                if room.is_null() { self.stop_stream(); self.phase = Phase::Idle; let _ = self.tx.send(Evt::RoomGone); return Ok(()); }
                if room["status"] == "playing" && !room["state"].is_null() {
                    let seq = room["state"]["moveSeq"].as_i64().unwrap_or(0);
                    self.phase = Phase::Game { last_seq: seq, last_disc: 0, last_chat: None, tick: 0 };
                    self.start_rematch_stream();
                    let _ = self.tx.send(Evt::GameStart(room));
                } else {
                    let _ = self.tx.send(Evt::Room(room));
                }
            }
            Phase::Game { last_seq, last_disc, tick, .. } => {
                let (ls, ld) = (*last_seq, *last_disc);
                *tick += 1;
                let slow = *tick % 2 == 0; // chat / rematch / disconnects are checked every other poll
                let code = self.code.clone();
                let seq = self.get(&format!("rooms/{code}/state/moveSeq"))?.as_i64().unwrap_or(0);
                if seq > ls {
                    let st = self.get(&format!("rooms/{code}/state"))?;
                    if !st.is_null() {
                        if let Phase::Game { last_seq, .. } = &mut self.phase { *last_seq = seq; }
                        let _ = self.tx.send(Evt::State(st));
                    }
                }
                if !slow { return Ok(()); }
                if let Ok(d) = self.get(&format!("rooms/{code}/disconnected")) {
                    let ts = d["ts"].as_i64().unwrap_or(0);
                    if ts > ld {
                        if let Phase::Game { last_disc, .. } = &mut self.phase { *last_disc = ts; }
                        let _ = self.tx.send(Evt::Disc(d));
                    }
                }
                // chat: only messages newer than the last key we saw ($key is a built-in index)
                let last = if let Phase::Game { last_chat, .. } = &self.phase { last_chat.clone() } else { None };
                let q = match last.as_deref() {
                    None | Some("") => "orderBy=%22%24key%22&limitToLast=80".to_string(),
                    Some(k) => format!("orderBy=%22%24key%22&startAt=%22{k}%22"),
                };
                // chat, rematch and disconnects must never block each other: ignore a failed read, retry next poll
                let chat = self.get(&format!("rooms/{code}/chat?{q}")).unwrap_or(Value::Null);
                if let Some(o) = chat.as_object() {
                    let mut keys: Vec<&String> = o.keys().filter(|k| Some(*k) != last.as_ref()).collect();
                    keys.sort();
                    if let Some(newest) = keys.last().map(|k| (*k).clone()) {
                        let msgs: Vec<Value> = keys.iter().map(|k| o[*k].clone()).collect();
                        if let Phase::Game { last_chat, .. } = &mut self.phase { *last_chat = Some(newest); }
                        let _ = self.tx.send(Evt::Chat(msgs));
                    } else if last.is_none() {
                        if let Phase::Game { last_chat, .. } = &mut self.phase { *last_chat = Some(String::new()); }
                    }
                } else if last.is_none() {
                    if let Phase::Game { last_chat, .. } = &mut self.phase { *last_chat = Some(String::new()); }
                }
            }
        }
        Ok(())
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            let res = match rx.recv_timeout(Duration::from_millis(450)) {
                Ok(c) => self.handle(c),
                Err(RecvTimeoutError::Timeout) => self.poll().map_err(|e| format!("connection: {e}")),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Err(e) = res { let _ = self.tx.send(Evt::Err(e)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_events_rebuild_the_node() {
        let mut t = Value::Null;
        apply_event(&mut t, "put", &json!({"path": "/", "data": null}));
        assert!(t.is_null());
        apply_event(&mut t, "put", &json!({"path": "/1", "data": "yes"}));
        apply_event(&mut t, "patch", &json!({"path": "/", "data": {"0": "yes"}}));
        assert_eq!(items(&t), vec![json!("yes"), json!("yes")]);
        apply_event(&mut t, "put", &json!({"path": "/0", "data": null}));
        assert_eq!(t["1"], "yes");
        apply_event(&mut t, "put", &json!({"path": "/", "data": null}));
        assert!(t.is_null());
    }

    fn wait(net: &Net, f: impl Fn(&Evt) -> bool) -> Evt {
        for _ in 0..80 {
            while let Some(e) = net.poll() {
                if let Evt::Err(m) = &e { panic!("net error: {m}"); }
                if f(&e) { return e; }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timed out waiting for event");
    }

    /// Needs the fake server: python3 tools/fake_rtdb.py 9099 &  then
    /// CR_DB=http://127.0.0.1:9099 cargo test --release -- --ignored
    #[test]
    #[ignore]
    fn host_and_guest_play_through_fake_firebase() {
        let (host, guest) = (Net::new(), Net::new());
        host.send(Cmd::Create { rows: 6, cols: 6, players: 3, timed: 180, nuclear: true, name: "Host".into(), password: "pw".into() });
        let code = match wait(&host, |e| matches!(e, Evt::Joined { .. })) { Evt::Joined { code, .. } => code, _ => unreachable!() };
        guest.send(Cmd::Join { code: code.clone(), password: "bad".into(), name: "Guest".into() });
        assert!(matches!(guest.rx.recv_timeout(Duration::from_secs(5)), Ok(Evt::Err(_))));
        guest.send(Cmd::Join { code: code.clone(), password: "pw".into(), name: "Guest".into() });
        let slot = match wait(&guest, |e| matches!(e, Evt::Joined { .. })) { Evt::Joined { slot, .. } => slot, _ => unreachable!() };
        assert_eq!(slot, 1);
        guest.send(Cmd::CycleColor);
        let room = match wait(&host, |e| matches!(e, Evt::Room(r) if items(&r["slots"]).len() == 2 && r["slots"]["1"]["color"] != PALETTE[1])) { Evt::Room(r) => r, _ => unreachable!() };
        assert_eq!(items(&room["slots"]).len(), 2);
        let g = crate::game::Game::new(6, 6, 2);
        host.send(Cmd::Start { count: 2, names: vec!["Host".into(), "Guest".into()], colors: vec![PALETTE[0].into(), PALETTE[3].into()], state: crate::online::serialize(&g, 1, &host.uid, None, &[], None) });
        wait(&host, |e| matches!(e, Evt::GameStart(_)));
        let room = match wait(&guest, |e| matches!(e, Evt::GameStart(_))) { Evt::GameStart(r) => r, _ => unreachable!() };
        let mut g2 = crate::game::Game::new(6, 6, 2);
        crate::online::load_into(&mut g2, &room["state"]);
        assert_eq!(g2.rows, 6);
        // host moves, guest sees it
        let mut g = g;
        g.play(2, 2);
        host.send(Cmd::Push(crate::online::serialize(&g, 2, &host.uid, Some((2, 2)), &[], None)));
        let st = match wait(&guest, |e| matches!(e, Evt::State(_))) { Evt::State(s) => s, _ => unreachable!() };
        assert_eq!(st["move"]["r"], 2);
        assert_eq!(st["moveSeq"], 2);
        // random join finds a public lobby (the first room has a password and is now playing)
        for i in 0..60 { // old abandoned rooms that sort before the new one
            ureq::put(&format!("{}/rooms/AA{i:02}.json", std::env::var("CR_DB").unwrap())).send_string(r#"{"status":"over"}"#).unwrap();
        }
        let (h2, g2n) = (Net::new(), Net::new());
        h2.send(Cmd::Create { rows: 6, cols: 6, players: 2, timed: 0, nuclear: false, name: "H2".into(), password: String::new() });
        wait(&h2, |e| matches!(e, Evt::Joined { .. }));
        g2n.send(Cmd::Random { name: "Rand".into() });
        match wait(&g2n, |e| matches!(e, Evt::Joined { .. })) { Evt::Joined { slot, host, .. } => { assert_eq!(slot, 1); assert!(!host); } _ => unreachable!() }
        // chat both ways, then rematch votes
        host.send(Cmd::Chat(json!({"playerIndex":0,"name":"Host","color":"#ff3355","text":"hi","ts":1})));
        match wait(&guest, |e| matches!(e, Evt::Chat(_))) { Evt::Chat(m) => assert_eq!(m[0]["text"], "hi"), _ => unreachable!() }
        guest.send(Cmd::Chat(json!({"system":true,"text":"sys"})));
        match wait(&host, |e| matches!(e, Evt::Chat(m) if m.iter().any(|x| x["text"] == "sys"))) { Evt::Chat(_) => {}, _ => unreachable!() }
        // the web deletes the votes right after the last "yes": the host must still see that "yes"
        guest.send(Cmd::Vote { idx: 1, yes: true });
        guest.send(Cmd::ClearRematch);
        match wait(&host, |e| matches!(e, Evt::Rematch(v) if !v.is_null())) { Evt::Rematch(v) => assert_eq!(items(&v)[1], "yes"), _ => unreachable!() }
        wait(&host, |e| matches!(e, Evt::Rematch(v) if v.is_null()));
        guest.send(Cmd::Leave { in_game: true, name: "Guest".into() });
        let d = match wait(&host, |e| matches!(e, Evt::Disc(_))) { Evt::Disc(d) => d, _ => unreachable!() };
        assert_eq!(d["playerIndex"], 1);
    }
}
