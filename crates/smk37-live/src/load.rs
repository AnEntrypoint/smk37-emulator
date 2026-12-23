use crate::builds::Build;
use crate::keyboard::{Keyboard, Setup};
use serde_json::{json, Value};

const PARTS: [&str; 8] = ["lead", "stab", "pad", "bass", "drums", "waiting", "mix", "whole"];
const FULL: [&[u8]; 5] = [&[36, 43], &[60, 67], &[60, 63, 67, 70], &[48, 55, 60, 63, 67], &[36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47]];
const USUAL: [&[u8]; 5] = [&[36], &[], &[60, 63, 67], &[], &[36, 42, 46]];
const CHANGED_CONTROLS: [u8; 4] = [91, 93, 71, 75];
const TIMER_TICKS_A_MICROSECOND: f64 = 24.0;
const WORDS: u32 = 17;
const BEATS: usize = 16;

struct Set { name: &'static str, notes: [&'static [u8]; 5], drums: usize, shift_ms: u64 }
const SETS: [Set; 4] = [
    Set { name: "usual playing", notes: USUAL, drums: 3, shift_ms: 0 },
    Set { name: "everything, 4 drums", notes: FULL, drums: 4, shift_ms: 0 },
    Set { name: "everything, 12 drums", notes: FULL, drums: 12, shift_ms: 0 },
    Set { name: "everything, 12 drums, 3 ms later", notes: FULL, drums: 12, shift_ms: 3 },
];

fn one(build: &Build, set: &Set) -> Result<Value, String> {
    let cost = build.symbol("instrument_cost").ok_or_else(|| format!("{} does not count its time: no \"instrument_cost\"", build.name))?;
    let late = build.symbol("smk_sound").map(|at| at + 4);
    let mut k = Keyboard::on(&build.package, None, Setup::strict(true))?;
    k.wait(2500 + set.shift_ms);
    for channel in 0..5u8 { for control in CHANGED_CONTROLS { k.send(&[0xB0 | channel, control, 90]); } }
    k.wait(200);
    for i in 0..WORDS * 4 { fm1_core::Bus::write8(&mut k.m.soc, cost + i, 0); }
    let (starved, late_before) = (k.starved(), late.map(|at| k.word(at)));
    k.forget();
    for beat in 0..BEATS {
        for (part, notes) in set.notes.iter().enumerate() {
            for &note in if part == 4 { &notes[..set.drums.min(notes.len())] } else { notes } {
                if part < 4 { k.send(&[0x80 | part as u8, note, 0]); }
                k.send(&[0x90 | part as u8, note, 110 - (beat % 4) as u8]);
            }
        }
        k.wait(180);
    }
    let blocks = k.word(cost);
    let parts: serde_json::Map<String, Value> = PARTS.iter().enumerate().map(|(i, name)| {
        let (most, sum) = (k.word(cost + 4 + 4 * i as u32), k.word(cost + 36 + 4 * i as u32));
        (name.to_string(), json!({"mean_us": sum as f64 / TIMER_TICKS_A_MICROSECOND / blocks.max(1) as f64, "most_us": most as f64 / TIMER_TICKS_A_MICROSECOND}))
    }).collect();
    Ok(json!({"set": set.name, "blocks": blocks, "missed": k.starved() - starved, "late": late.map(|at| k.word(at) - late_before.unwrap_or(0)), "loudest": k.loudest(), "parts": parts}))
}

pub fn measure(build: &Build) -> Result<Vec<Value>, String> {
    std::thread::scope(|s| {
        let all: Vec<_> = SETS.iter().map(|set| s.spawn(move || one(build, set))).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|why| Err(crate::reason(why)))).collect()
    })
}

pub fn as_text(sets: &[Value]) -> String {
    let mut out = String::new();
    for set in sets {
        out += &format!("{}: {} blocks, {} missed, loudest {}\n", set["set"].as_str().unwrap_or(""), set["blocks"], set["missed"], set["loudest"]);
        for part in PARTS { out += &format!("  {part:8} mean {:6.0} us, most {:6.0} us\n", set["parts"][part]["mean_us"].as_f64().unwrap_or(0.0), set["parts"][part]["most_us"].as_f64().unwrap_or(0.0)); }
    }
    out
}
