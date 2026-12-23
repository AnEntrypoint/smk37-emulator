use crate::keyboard::{Keyboard, FRAMES_A_MICROSECOND};
use fm1_soc::Action;
use serde_json::{json, Value};

const TRAVEL_US: u32 = 1000;
const PRESSES: u64 = 32;
const KEYS: [u8; 2] = [0, 24];
const QUIET_FRAMES: usize = 441;
const ABOVE_THE_QUIET: u32 = 24;
const HELD_MS: u64 = 60;
pub const USUAL_LIMIT_MS: f64 = 6.0;

fn frames(k: &Keyboard) -> usize { k.m.soc.periph.audio.len() / 2 }

fn rest(k: &mut Keyboard, ms: u64) -> Result<(), String> { k.run_until(k.microseconds() + ms * 1000) }

fn frames_ahead_of_the_output(k: &mut Keyboard) -> Result<f64, String> {
    let mut least = f64::MAX;
    for _ in 0..400 {
        rest(k, 1)?;
        least = least.min(frames(k) as f64 - FRAMES_A_MICROSECOND * k.microseconds() as f64);
    }
    Ok(least)
}

fn one_press(k: &mut Keyboard, key: u8, ahead: f64) -> Result<Option<f64>, String> {
    let from = frames(k);
    let quiet = k.m.soc.periph.audio[from.saturating_sub(QUIET_FRAMES) * 2..].iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as u32;
    let second_contact = k.act(Action::Key { id: key, down: true }) + TRAVEL_US as u64;
    rest(k, HELD_MS)?;
    k.act(Action::Key { id: key, down: false });
    let sound = k.m.soc.periph.audio[from * 2..].chunks(2).position(|s| s.iter().any(|v| v.unsigned_abs() as u32 > quiet + ABOVE_THE_QUIET));
    Ok(sound.map(|at| (((from + at) as f64 - ahead) / FRAMES_A_MICROSECOND - second_contact as f64) / 1000.0))
}

pub fn measure(k: &mut Keyboard, limit_ms: f64) -> Result<Vec<Value>, String> {
    rest(k, 3000)?;
    let ahead = frames_ahead_of_the_output(k)?;
    k.act(Action::Vel { us: TRAVEL_US });
    KEYS.iter().map(|&key| {
        let mut delays = vec![];
        for turn in 0..PRESSES {
            rest(k, 700 + turn % 7)?;
            delays.extend(one_press(k, key, ahead)?);
        }
        delays.sort_by(f64::total_cmp);
        let (shortest, longest) = (delays.first().copied(), delays.last().copied());
        let right = delays.len() as u64 == PRESSES && longest.is_some_and(|l| l < limit_ms) && shortest.is_some_and(|s| s > 0.0);
        Ok(json!({"key": key + 1, "right": right, "heard": delays.len(), "presses": PRESSES, "limit_ms": limit_ms, "shortest_ms": shortest, "middle_ms": delays.get(delays.len() / 2), "longest_ms": longest, "all_ms": delays}))
    }).collect()
}

pub fn as_text(keys: &[Value]) -> String {
    keys.iter().map(|k| {
        let ms = |name: &str| k[name].as_f64().map_or("-".into(), |v| format!("{v:.2}"));
        format!("{} key {}: from the second contact to sound at the output, shortest {}, middle {}, longest {} ms, limit {}; {} of {} heard\n", if k["right"] == true { "ok  " } else { "FAIL" }, k["key"], ms("shortest_ms"), ms("middle_ms"), ms("longest_ms"), k["limit_ms"], k["heard"], k["presses"])
    }).collect()
}
