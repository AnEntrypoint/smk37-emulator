use crate::builds::Build;
use crate::keyboard::Keyboard;
use serde_json::Value;
use std::net::UdpSocket;
use std::time::Duration;

const STATUS_PORT: u16 = 14445;
const LOOPS: usize = 20;
const EMPTY: u8 = 0;
const RECORDS: u8 = 1;
const FINISHING: u8 = 2;
const PLAYS: u8 = 3;
const MUTED: u8 = 4;
const PARTS_OF_MILLISECONDS_TIMES_TEMPO: u64 = 9375;
const PLACE_MAY_BE_OFF_PARTS: f64 = 8.0;
const VOLUME_MAY_BE_OFF: f64 = 0.016;
const TEMPO_MAY_BE_OFF: f64 = 0.11;

#[derive(Clone, Copy)]
pub struct Told { there: u32, state: u32, volume: u32, length: u32, tempo: u32, count: u32, rest: u32, at_ms: u32, start: u32, ms: u32 }

#[derive(Clone, Debug, PartialEq)]
pub struct Loop { pub state: u8, pub volume: f64, pub length: u32, pub place: Option<f64> }

#[derive(Clone, Debug)]
pub struct Side { pub tempo: f64, pub loops: Vec<Loop> }

fn in_words(state: u8) -> &'static str { ["empty", "records", "finishing", "plays", "muted"].get(state as usize).copied().unwrap_or("unknown") }

impl Told {
    pub fn of(build: &Build) -> Option<Told> {
        let at = |name: &str| build.symbol(&format!("told_{name}"));
        Some(Told { there: at("there")?, state: at("state")?, volume: at("volume")?, length: at("length")?, tempo: at("tempo")?, count: at("count")?, rest: at("rest")?, at_ms: at("at_ms")?, start: at("start")?, ms: at("ms")? })
    }

    pub fn read(&self, k: &mut Keyboard) -> Result<Side, String> {
        let mut byte = |at: u32| k.word(at & !3) >> (8 * (at & 3)) & 255;
        if byte(self.there) != 1 { return Err("the keyboard believes no MC-420 is there".into()); }
        let states: Vec<u32> = (0..LOOPS as u32).map(|n| byte(self.state + n)).collect();
        let volumes: Vec<u32> = (0..LOOPS as u32).map(|n| byte(self.volume + n)).collect();
        let mut half = |at: u32| byte(at) | byte(at + 1) << 8;
        let tempo = half(self.tempo);
        let lengths: Vec<u32> = (0..LOOPS as u32).map(|n| half(self.length + 2 * n)).collect();
        let since = k.word(self.ms).wrapping_sub(k.word(self.at_ms)).min(60_000) as u64;
        let now = k.word(self.count).wrapping_add(((k.word(self.rest) as u64 + since * tempo as u64) / PARTS_OF_MILLISECONDS_TIMES_TEMPO) as u32);
        let loops = (0..LOOPS).map(|n| Loop {
            state: states[n] as u8,
            volume: volumes[n] as f64 / 127.0,
            length: lengths[n],
            place: (lengths[n] > 0).then(|| (now.wrapping_sub(k.word(self.start + 4 * n as u32)) as i32).rem_euclid(lengths[n] as i32) as f64),
        }).collect();
        Ok(Side { tempo: tempo as f64 / 10.0, loops })
    }
}

pub fn status(host: &str) -> Result<Value, String> {
    let said = |e: std::io::Error| format!("the MC-420's status: {e}");
    let asker = UdpSocket::bind("0.0.0.0:0").map_err(said)?;
    asker.set_read_timeout(Some(Duration::from_millis(300))).map_err(said)?;
    let mut answer = vec![0; 65536];
    for _ in 0..5 {
        asker.send_to(b"status", (host, STATUS_PORT)).map_err(said)?;
        if let Ok(size) = asker.recv(&mut answer) { return serde_json::from_slice(&answer[..size]).map_err(|e| format!("the MC-420's status: {e}")); }
    }
    Err("the MC-420 does not tell its status".into())
}

pub fn truth(status: &Value) -> Result<Side, String> {
    let all = &status["loopers"];
    let bits = |name: &str| all[name].as_u64().ok_or_else(|| format!("no {name} in the MC-420's status"));
    let (rec, content, play) = (bits("rec")?, bits("content")?, bits("play")?);
    let number = |name: &str, n: usize| all[name][n].as_f64().unwrap_or(f64::NAN);
    let loops = (0..LOOPS).map(|n| {
        let on = |bits: u64| bits >> n & 1 == 1;
        let state = if on(rec) { RECORDS } else if !on(content) { EMPTY } else if on(play) { PLAYS } else { MUTED };
        let whole = number("wraplen", n);
        Loop { state, volume: number("vol", n), length: whole as u32, place: (whole > 4800.0).then(|| number("readpos", n) / whole) }
    }).collect();
    Ok(Side { tempo: status["link"]["bpm"].as_f64().ok_or("no tempo in the MC-420's status")?, loops })
}

pub fn differences(told: &Side, truth: &Side) -> Vec<String> {
    let mut found = vec![];
    for (n, (told, truth)) in told.loops.iter().zip(&truth.loops).enumerate() {
        let state = if told.state == FINISHING { RECORDS } else { told.state };
        if state != truth.state { found.push(format!("loop {} {}, the keyboard believes {}", n + 1, in_words(truth.state), in_words(told.state))); continue; }
        if state != PLAYS && state != MUTED { continue; }
        if told.length == 0 { found.push(format!("the keyboard knows no length of loop {}", n + 1)); continue; }
        if !((told.volume - truth.volume).abs() <= VOLUME_MAY_BE_OFF) { found.push(format!("loop {} volume {:.2}, the keyboard believes {:.2}", n + 1, truth.volume, told.volume)); }
        if let (PLAYS, Some(here), Some(there)) = (state, told.place, truth.place) {
            let length = told.length as f64;
            let apart = (here - there * length + length / 2.0).rem_euclid(length) - length / 2.0;
            if apart.abs() > PLACE_MAY_BE_OFF_PARTS { found.push(format!("loop {} is {:.2} beats apart", n + 1, apart / 64.0)); }
        }
    }
    let sounds = truth.loops.iter().any(|l| l.state != EMPTY);
    if sounds && !((told.tempo - truth.tempo).abs() <= TEMPO_MAY_BE_OFF) { found.push(format!("tempo {:.1}, the keyboard believes {:.1}", truth.tempo, told.tempo)); }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn both() -> (Side, Side) {
        let status = json!({"link": {"bpm": 120.0}, "loopers": {"rec": 2, "content": 5, "play": 1, "vol": vec![1.0; 20], "wraplen": vec![96000; 20], "readpos": vec![24000; 20]}});
        let told = (0..LOOPS).map(|n| Loop { state: [PLAYS, FINISHING, MUTED].get(n).copied().unwrap_or(EMPTY), volume: 1.0, length: 256, place: Some(64.0) }).collect();
        (Side { tempo: 120.0, loops: told }, truth(&status).unwrap())
    }

    #[test]
    fn two_sides_that_agree_differ_in_nothing() {
        let (told, truth) = both();
        assert_eq!(differences(&told, &truth), Vec::<String>::new());
    }

    #[test]
    fn each_wrong_value_is_named_and_a_small_one_is_not() {
        let changed = |change: fn(&mut Side)| { let (mut told, truth) = both(); change(&mut told); differences(&told, &truth).len() };
        assert_eq!([changed(|t| t.loops[0].state = MUTED), changed(|t| t.loops[7].state = PLAYS), changed(|t| t.loops[1].state = PLAYS)], [1, 1, 1]);
        assert_eq!([changed(|t| t.loops[2].volume = 0.99), changed(|t| t.loops[2].volume = 0.98)], [0, 1]);
        assert_eq!([changed(|t| t.loops[0].place = Some(71.5)), changed(|t| t.loops[0].place = Some(72.5))], [0, 1]);
        assert_eq!([changed(|t| t.loops[0].place = Some(56.5)), changed(|t| t.loops[0].place = Some(55.5))], [0, 1]);
        assert_eq!([changed(|t| t.tempo = 120.1), changed(|t| t.tempo = 120.2)], [0, 1]);
        assert_eq!(changed(|t| t.loops[0].length = 0), 1);
    }
}
