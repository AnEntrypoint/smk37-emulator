use crate::builds::Build;
use crate::keyboard::{Keyboard, Setup, FADER_BANK, FX, PATCH};
use fm1_soc::Action;
use serde_json::{json, Value};

const PARTS: [&str; 11] = ["lead", "stab", "pad", "bass", "drums", "waiting", "mix", "whole", "hands", "effects", "far"];
const WITHOUT_HANDS: usize = 8;
const WITHOUT_FAR: usize = 10;
const JOBS: [&str; 6] = ["lead", "stab", "pad", "bass", "drums", "effects"];
const LOOK_US: u64 = 50;
const BLOCK_US: f64 = 32.0 * 1e6 / (24e6 / 544.0);
pub const MOST_SHARE: f64 = 0.5;
const FULL: [&[u8]; 5] = [&[36, 43], &[60, 67], &[60, 63, 67, 70], &[48, 55, 60, 63, 67], &[36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47]];
const USUAL: [&[u8]; 5] = [&[36], &[], &[60, 63, 67], &[], &[36, 42, 46]];
const CHANGED_CONTROLS: [u8; 4] = [91, 93, 71, 75];
const TIMER_TICKS_A_MICROSECOND: f64 = 24.0;
const AT_ONCE: usize = 4;
const BEATS: usize = 16;
const BEATS_BEFORE_THE_NEW_KIT: usize = 4;
const SOUNDS: usize = 4;
const DRUM_KEYS: u8 = 12;
const TURNED_UP: i32 = 40;
const CLOSED: i32 = -40;
const OPEN_AT_THE_TOP: i32 = 40;
const UNTOUCHED: i32 = 0;
const FILTER_KNOB: u8 = 3;
const RESONANCE_KNOB: u8 = 4;
const PHASER_KNOB: u8 = 4;
const KIT_KNOB: u8 = 7;

struct Set { name: &'static str, notes: [&'static [u8]; 5], drums: usize, shift_ms: u64, filter: Option<i32>, new_kit: bool }
const SETS: [Set; 14] = [
    Set { name: "usual playing", notes: USUAL, drums: 3, shift_ms: 0, filter: None, new_kit: false },
    Set { name: "everything, 4 drums", notes: FULL, drums: 4, shift_ms: 0, filter: None, new_kit: false },
    Set { name: "everything, 12 drums", notes: FULL, drums: 12, shift_ms: 0, filter: None, new_kit: false },
    Set { name: "everything, 12 drums, 3 ms later", notes: FULL, drums: 12, shift_ms: 3, filter: None, new_kit: false },
    Set { name: "everything, 12 drums, filter and phaser turned up on every track", notes: FULL, drums: 12, shift_ms: 0, filter: Some(CLOSED), new_kit: false },
    Set { name: "everything, 12 drums, filter and phaser turned up on every track, 3 ms later", notes: FULL, drums: 12, shift_ms: 3, filter: Some(CLOSED), new_kit: false },
    Set { name: "everything, 12 drums, filter and phaser turned up on every track, 7 ms later", notes: FULL, drums: 12, shift_ms: 7, filter: Some(CLOSED), new_kit: false },
    Set { name: "the same with the filter as high-pass", notes: FULL, drums: 12, shift_ms: 0, filter: Some(OPEN_AT_THE_TOP), new_kit: false },
    Set { name: "the same with the filter as high-pass, 3 ms later", notes: FULL, drums: 12, shift_ms: 3, filter: Some(OPEN_AT_THE_TOP), new_kit: false },
    Set { name: "the same with the filter as high-pass, 7 ms later", notes: FULL, drums: 12, shift_ms: 7, filter: Some(OPEN_AT_THE_TOP), new_kit: false },
    Set { name: "the same with the filter in the middle, resonance and phaser up", notes: FULL, drums: 12, shift_ms: 0, filter: Some(UNTOUCHED), new_kit: false },
    Set { name: "the same with the filter in the middle, resonance and phaser up, 3 ms later", notes: FULL, drums: 12, shift_ms: 3, filter: Some(UNTOUCHED), new_kit: false },
    Set { name: "the same with the filter in the middle, resonance and phaser up, 7 ms later", notes: FULL, drums: 12, shift_ms: 7, filter: Some(UNTOUCHED), new_kit: false },
    Set { name: "the same from a change of kit on", notes: FULL, drums: 12, shift_ms: 0, filter: Some(UNTOUCHED), new_kit: true },
];

struct Costs { at: u32, count: usize }

impl Costs {
    fn of(build: &Build) -> Result<Costs, String> {
        let nothing = || format!("{} does not count its time: no \"instrument_cost\"", build.name);
        let (at, bytes) = (build.symbol("instrument_cost").ok_or_else(nothing)?, build.size_of("instrument_cost").ok_or_else(nothing)?);
        let count = (bytes as usize / 4).saturating_sub(1) / 2;
        if ![WITHOUT_HANDS, WITHOUT_FAR, PARTS.len()].contains(&count) || bytes as usize != 4 * (1 + 2 * count) { return Err(format!("\"instrument_cost\" of {} has {bytes} bytes: smk37 load does not know these parts", build.name)); }
        Ok(Costs { at, count })
    }
    fn names(&self) -> &'static [&'static str] { &PARTS[..self.count] }
    fn blocks(&self, k: &mut Keyboard) -> u32 { k.word(self.at) }
    fn most(&self, k: &mut Keyboard, i: usize) -> u32 { k.word(self.at + 4 * (1 + i) as u32) }
    fn sums(&self, k: &mut Keyboard) -> Vec<u32> { (0..self.count).map(|i| k.word(self.at + 4 * (1 + self.count + i) as u32)).collect() }
    fn clear(&self, k: &mut Keyboard) { for i in 0..4 * (1 + 2 * self.count) as u32 { fm1_core::Bus::write8(&mut k.m.soc, self.at + i, 0); } }
}

fn busy_us(names: &[&str], ticks: &[u32]) -> (f64, Option<f64>) {
    let of = |name: &str| names.iter().position(|n| *n == name).map(|i| ticks[i] as f64 / TIMER_TICKS_A_MICROSECOND);
    let (whole, waiting) = (of("whole").unwrap_or(0.0), of("waiting").unwrap_or(0.0));
    let near = whole - waiting;
    let far = of("far").or_else(|| {
        let jobs: f64 = JOBS.iter().filter_map(|job| of(job)).sum();
        Some((jobs - (near - of("hands")? - of("mix").unwrap_or(0.0))).max(0.0))
    });
    (near, far)
}

const LONGEST: [(&str, &str); 3] = [("whole_us", "whole block"), ("core_0_us", "core 0"), ("core_1_us", "core 1")];

#[derive(Default)]
struct Longest { near: f64, far: Option<f64>, blocks: u32, sums: Vec<u32> }

impl Longest {
    fn look(&mut self, k: &mut Keyboard, costs: &Costs) {
        let blocks = costs.blocks(k);
        if blocks == self.blocks { return; }
        let sums = costs.sums(k);
        if blocks == self.blocks + 1 {
            let ticks: Vec<u32> = sums.iter().zip(&self.sums).map(|(now, then)| now.wrapping_sub(*then)).collect();
            let (near, far) = busy_us(costs.names(), &ticks);
            if near > 520.0 || far.unwrap_or(0.0) > 620.0 { eprintln!("LAB block at {} ms: near {near:.0} far {:.0}: {}", k.microseconds() / 1000, far.unwrap_or(0.0), costs.names().iter().zip(&ticks).filter(|t| *t.1 as f64 / TIMER_TICKS_A_MICROSECOND > 5.0).map(|t| format!("{} {:.0}", t.0, *t.1 as f64 / TIMER_TICKS_A_MICROSECOND)).collect::<Vec<_>>().join(", ")); }
            self.near = self.near.max(near);
            self.far = far.map(|v| v.max(self.far.unwrap_or(0.0)));
        }
        (self.blocks, self.sums) = (blocks, sums);
    }
}

pub struct Meter { costs: Costs, longest: Longest, pretended: f64 }

impl Meter {
    pub fn of(build: &Build) -> Result<Meter, String> { let costs = Costs::of(build)?; Ok(Meter { longest: Longest { sums: vec![0; costs.count], ..Longest::default() }, costs, pretended: 0.0 }) }
    pub fn begin(&mut self, k: &mut Keyboard) { (self.longest, self.pretended) = (Longest { blocks: self.costs.blocks(k), sums: self.costs.sums(k), ..Longest::default() }, 0.0); }
    pub fn look(&mut self, k: &mut Keyboard) { self.longest.look(k, &self.costs); }
    pub fn longest_us(&self) -> f64 { self.longest.near.max(self.longest.far.unwrap_or(0.0)).max(self.pretended) }
    pub fn pretend(&mut self, us: f64) { self.pretended = us; }
}

fn tap(k: &mut Keyboard, button: u8) { k.button(button, true); k.wait(60); k.button(button, false); k.wait(60); }
fn turn(k: &mut Keyboard, knob: u8, clicks: i32) { for _ in 0..clicks.abs() { k.act(Action::Enc { enc: knob, clicks: clicks.signum() }); k.wait(8); } }

fn turn_up_every_track(k: &mut Keyboard, filter: i32) {
    for _ in 0..SOUNDS {
        turn(k, FILTER_KNOB, filter);
        turn(k, RESONANCE_KNOB, TURNED_UP);
        k.button(FX, true);
        k.wait(60);
        turn(k, PHASER_KNOB, TURNED_UP);
        k.button(FX, false);
        k.wait(60);
        tap(k, PATCH);
    }
    k.button(FADER_BANK, true);
    k.wait(400);
    for drum in 0..DRUM_KEYS {
        k.key(drum, true);
        k.wait(40);
        k.key(drum, false);
        turn(k, FILTER_KNOB, filter);
    }
    k.button(FADER_BANK, false);
    k.wait(700);
}

fn change_the_kit(k: &mut Keyboard) {
    k.button(PATCH, true);
    k.wait(60);
    turn(k, KIT_KNOB, 1);
    k.button(PATCH, false);
}

fn one(build: &Build, set: &Set, setup: Setup) -> Result<Value, String> {
    let costs = Costs::of(build)?;
    let late = build.symbol("smk_sound").map(|at| at + 4);
    let mut k = Keyboard::on(&build.package, None, setup)?;
    k.wait(2500 + set.shift_ms);
    for channel in 0..5u8 { for control in CHANGED_CONTROLS { k.send(&[0xB0 | channel, control, 90]); } }
    k.wait(200);
    if let Some(filter) = set.filter { turn_up_every_track(&mut k, filter); k.wait(set.shift_ms); }
    costs.clear(&mut k);
    let mut longest = Longest { sums: vec![0; costs.count], ..Longest::default() };
    let (mut starved, mut late_before) = (k.starved(), late.map(|at| k.word(at)));
    k.forget();
    let before = if set.new_kit { BEATS_BEFORE_THE_NEW_KIT } else { 0 };
    for beat in 0..before + BEATS {
        if set.new_kit && beat == before {
            costs.clear(&mut k);
            longest = Longest { sums: vec![0; costs.count], ..Longest::default() };
            (starved, late_before) = (k.starved(), late.map(|at| k.word(at)));
            change_the_kit(&mut k);
        }
        for (part, notes) in set.notes.iter().enumerate() {
            for &note in if part == 4 { &notes[..set.drums.min(notes.len())] } else { notes } {
                if part < 4 { k.send(&[0x80 | part as u8, note, 0]); }
                k.send(&[0x90 | part as u8, note, 110 - (beat % 4) as u8]);
            }
        }
        let until = k.microseconds() + 180_000;
        while k.microseconds() < until { k.run_until((k.microseconds() + LOOK_US).min(until))?; longest.look(&mut k, &costs); }
    }
    let blocks = costs.blocks(&mut k);
    let sums = costs.sums(&mut k);
    let parts: serde_json::Map<String, Value> = costs.names().iter().enumerate().map(|(i, name)| {
        let (most, sum) = (costs.most(&mut k, i), sums[i]);
        (name.to_string(), json!({"mean_us": sum as f64 / TIMER_TICKS_A_MICROSECOND / blocks.max(1) as f64, "most_us": most as f64 / TIMER_TICKS_A_MICROSECOND}))
    }).collect();
    let parts_whole = parts["whole"]["most_us"].clone();
    Ok(json!({"set": set.name, "blocks": blocks, "missed": k.starved() - starved, "late": late.map(|at| k.word(at) - late_before.unwrap_or(0)), "loudest": k.loudest(), "parts": parts, "whole_us": (blocks > 0).then(|| parts_whole), "core_0_us": (blocks > 0).then_some(longest.near), "core_1_us": longest.far, "core_1_is": if costs.count == PARTS.len() { "measured" } else { "worked out" }}))
}

pub fn measure(build: &Build, setup: Setup, names: &[String]) -> Result<Vec<Value>, String> {
    let setup = Setup { strict: true, ..setup };
    let chosen: Vec<&Set> = SETS.iter().filter(|set| names.is_empty() || names.iter().any(|n| set.name.contains(n.as_str()))).collect();
    if chosen.is_empty() { return Err(format!("no set is called so; there are:\n{}", SETS.iter().map(|set| set.name).collect::<Vec<_>>().join("\n"))); }
    std::thread::scope(|s| {
        chosen.chunks(AT_ONCE).flat_map(|some| {
            let all: Vec<_> = some.iter().map(|&set| s.spawn(move || one(build, set, setup))).collect();
            all.into_iter().map(|t| t.join().unwrap_or_else(|why| Err(crate::reason(why)))).collect::<Vec<_>>()
        }).collect()
    })
}

pub fn against(set: &Value, limit_us: f64) -> Vec<String> {
    let mut why = vec![];
    if set["blocks"].as_u64().unwrap_or(0) == 0 { why.push("no block was counted".to_string()); }
    for (count, what) in [("missed", "blocks missed"), ("late", "blocks late")] {
        if let Some(n) = set[count].as_u64().filter(|n| *n > 0) { why.push(format!("{n} {what}")); }
    }
    for (time, what) in LONGEST {
        match set[time].as_f64() {
            None => why.push(format!("{what} not counted")),
            Some(us) if us > limit_us => why.push(format!("{what} over {limit_us:.0} us")),
            _ => {}
        }
    }
    why
}
pub fn fits(set: &Value, limit_us: f64) -> bool { against(set, limit_us).is_empty() }
pub fn usual_limit_us() -> f64 { BLOCK_US * MOST_SHARE }

pub fn as_text(sets: &[Value], limit_us: f64) -> String {
    let mut out = String::new();
    for set in sets {
        out += &format!("{}: {} blocks, {} missed, loudest {}\n", set["set"].as_str().unwrap_or(""), set["blocks"], set["missed"], set["loudest"]);
        let core = |name: &str| set[name].as_f64().map_or("not counted".to_string(), |us| format!("{us:.0} us ({:.0} %)", us * 100.0 / BLOCK_US));
        let why = against(set, limit_us);
        out += &format!("  longest: whole {}, core 0 without waiting {}, core 1 {} ({}): {}\n", core("whole_us"), core("core_0_us"), core("core_1_us"), set["core_1_is"].as_str().unwrap_or(""), if why.is_empty() { format!("within {limit_us:.0} us") } else { format!("WRONG: {}", why.join(", ")) });
        for part in PARTS.iter().filter(|part| !set["parts"][**part].is_null()) { out += &format!("  {part:8} mean {:6.0} us, most {:6.0} us\n", set["parts"][part]["mean_us"].as_f64().unwrap_or(0.0), set["parts"][part]["most_us"].as_f64().unwrap_or(0.0)); }
    }
    let whole = |set: &Value| set["whole_us"].as_f64().unwrap_or(0.0);
    if let Some(heaviest) = sets.iter().max_by(|a, b| whole(a).total_cmp(&whole(b))) { out += &format!("heaviest: {}, {:.0} us of {BLOCK_US:.0}, limit {limit_us:.0}\n", heaviest["set"].as_str().unwrap_or(""), whole(heaviest)); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(us: &[u32]) -> Vec<u32> { us.iter().map(|v| v * TIMER_TICKS_A_MICROSECOND as u32).collect() }

    #[test]
    fn each_core_has_its_own_busy_time() {
        let us = ticks(&[40, 60, 100, 50, 80, 30, 25, 300, 15, 90, 190]);
        assert_eq!(busy_us(&PARTS, &us), (270.0, Some(190.0)));
        assert_eq!(busy_us(&PARTS[..WITHOUT_FAR], &us[..WITHOUT_FAR]), (270.0, Some(190.0)));
        assert_eq!(busy_us(&PARTS[..WITHOUT_HANDS], &us[..WITHOUT_HANDS]), (270.0, None));
    }

    #[test]
    fn half_a_block_is_the_most_for_either_core() {
        assert!((usual_limit_us() - 362.7).abs() < 0.1);
        for (whole, near, far, right) in [(360.0, 360.0, 360.0, true), (365.0, 365.0, 100.0, false), (365.0, 100.0, 365.0, false), (550.0, 350.0, 200.0, false)] {
            assert_eq!(fits(&json!({"blocks": 9, "missed": 0, "late": 0, "whole_us": whole, "core_0_us": near, "core_1_us": far}), usual_limit_us()), right);
        }
    }

    #[test]
    fn what_was_not_counted_or_not_played_is_never_within() {
        let good = json!({"blocks": 9, "missed": 0, "late": 0, "whole_us": 200.0, "core_0_us": 150.0, "core_1_us": 120.0});
        assert!(fits(&good, usual_limit_us()));
        for (name, value) in [("core_0_us", Value::Null), ("core_1_us", Value::Null), ("whole_us", Value::Null), ("blocks", json!(0)), ("missed", json!(1)), ("late", json!(1))] {
            let mut set = good.clone();
            set[name] = value;
            assert!(!fits(&set, usual_limit_us()), "{name}");
        }
    }
}
