use crate::builds::Build;
use crate::keyboard::{Keyboard, Setup};
use crate::steps::{Player, Step};
use fm1_soc::smk;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const STARTED_US: u64 = 2_000_000;
const BRIGHTEST_PAD: u32 = 48;
const SHORTENINGS: usize = 60;
const BUTTONS: u64 = smk::NBTN as u64;

pub struct Chance(u64);
impl Chance {
    pub fn from(seed: u64) -> Chance { Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03) }
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ z >> 31) % n.max(1)
    }
}

fn hold_us(c: &mut Chance) -> u64 { match c.below(10) { 0..=6 => 20_000 + c.below(180_000), 7 | 8 => 300_000 + c.below(900_000), _ => 1_500_000 + c.below(3_000_000) } }

pub fn gestures(seed: u64, seconds: u64) -> Vec<Step> {
    let mut c = Chance::from(seed);
    let (mut at, mut steps) = (STARTED_US, vec![]);
    let end = STARTED_US + seconds * 1_000_000;
    let mut free = [0u64; smk::NKEY + smk::NBTN + smk::NPAD];
    let mut put = |at_us: u64, text: String| steps.push(Step { at_us, words: text.split(' ').map(String::from).collect() });
    while at < end {
        match c.below(100) {
            0..=24 => {
                let key = c.below(smk::NKEY as u64);
                let until = at + hold_us(&mut c);
                if free[key as usize] < at { put(at, format!("velocity {}", 3300 + c.below(60_000))); put(at, format!("key {key} 1")); put(until, format!("key {key} 0")); free[key as usize] = until; }
            }
            25..=54 => {
                let button = c.below(BUTTONS);
                let (until, slot) = (at + hold_us(&mut c), smk::NKEY + button as usize);
                if free[slot] < at { put(at, format!("button {button} 1")); put(until, format!("button {button} 0")); free[slot] = until; }
            }
            55..=79 => {
                let pad = c.below(smk::NPAD as u64);
                let (until, slot) = (at + hold_us(&mut c), smk::NKEY + smk::NBTN + pad as usize);
                if free[slot] < at { put(at, format!("analog {pad} {}", 250 + c.below(770))); put(until, format!("analog {pad} 0")); free[slot] = until; }
            }
            80..=91 => { let (knob, way) = (c.below(8), if c.below(2) == 0 { 1 } else { -1 }); for i in 0..1 + c.below(12) { put(at + i * 9_000, format!("knob {knob} {way}")); } }
            92..=97 => { let (slider, value) = (smk::ANALOG_FADER0 as u64 + c.below(4), c.below(1024)); put(at, format!("analog {slider} {value}")); }
            _ => { let (wheel, value) = if c.below(2) == 0 { (smk::ANALOG_PITCH, 440 + c.below(200)) } else { (smk::ANALOG_MOD, 440 + c.below(190)) }; put(at, format!("analog {wheel} {value}")); }
        }
        at += if c.below(4) == 0 { c.below(3_000) } else { 15_000 + c.below(400_000) };
    }
    steps.sort_by_key(|s| s.at_us);
    let last = steps.last().map_or(end, |s| s.at_us.max(end)) + 1_000_000;
    steps.push(Step { at_us: last, words: vec!["end".into()] });
    steps
}

fn trouble(build: &Build, setup: Setup, steps: &[Step], folder: &Path) -> Option<String> {
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
        let mut k = Keyboard::on(&build.package, None, setup)?;
        let mut player = Player::into(folder);
        k.run_until(STARTED_US)?;
        let missed = k.starved();
        for step in steps {
            k.run_until(step.at_us)?;
            player.step(&mut k, step)?;
            k.take_sound();
            if k.starved() > missed { return Err(format!("the sound stopped for {} blocks before {} us", k.starved() - missed, k.microseconds())); }
            if let Some(pad) = k.pads().iter().position(|c| [16, 8, 0].iter().any(|s| c >> s & 255 > BRIGHTEST_PAD)) { return Err(format!("pad {} is brighter than {BRIGHTEST_PAD} at {} us", pad + 1, k.microseconds())); }
        }
        Ok(())
    }));
    match run { Ok(Ok(())) => None, Ok(Err(why)) => Some(why), Err(why) => Some(crate::reason(why)) }
}

fn shortened(build: &Build, setup: Setup, steps: Vec<Step>, folder: &Path) -> Vec<Step> {
    let (mut kept, mut part, mut tries) = (steps, 2, 0);
    while kept.len() > 1 && tries < SHORTENINGS {
        let size = kept.len().div_ceil(part);
        let found = (0..kept.len()).step_by(size).find_map(|from| {
            tries += 1;
            if tries > SHORTENINGS { return None; }
            let fewer: Vec<Step> = kept[..from].iter().chain(&kept[(from + size).min(kept.len())..]).cloned().collect();
            trouble(build, setup, &fewer, folder).map(|_| fewer)
        });
        match found {
            Some(fewer) => { kept = fewer; part = part.saturating_sub(1).max(2); }
            None if size == 1 => break,
            None => part = (part * 2).min(kept.len()),
        }
    }
    kept
}

pub struct Order<'a> { pub build: &'a Build, pub setup: Setup, pub seed: u64, pub runs: u64, pub seconds: u64, pub players: usize, pub results: &'a Path, pub again: String }

pub fn run(order: &Order) -> Result<Vec<Value>, String> {
    std::fs::create_dir_all(order.results).map_err(|e| format!("{}: {e}", order.results.display()))?;
    let (next, found) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|scope| for _ in 0..order.players.min(order.runs as usize) {
        scope.spawn(|| loop {
            let n = next.fetch_add(1, Ordering::Relaxed) as u64;
            if n >= order.runs { return; }
            let seed = order.seed + n;
            let steps = gestures(seed, order.seconds);
            let count = steps.len();
            let Some(why) = trouble(order.build, order.setup, &steps, order.results) else { found.lock().unwrap().push(json!({"seed": seed, "right": true, "steps": count})); continue };
            let least = shortened(order.build, order.setup, steps, order.results);
            let path = order.results.join(format!("random-{seed}.steps"));
            let kept = std::fs::write(&path, crate::steps::write(&least)).is_ok();
            found.lock().unwrap().push(json!({"seed": seed, "right": false, "why": why, "steps": count, "shortest": least.len(), "file": kept.then_some(path.clone()),
                "again": format!("{} random --seed {seed} --seconds {}", order.again, order.seconds), "again_short": format!("{} listen {}", order.again, path.display())}));
        });
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|f| f["seed"].as_u64());
    Ok(found)
}

pub fn as_text(found: &[Value]) -> String {
    let mut out = String::new();
    for f in found.iter().filter(|f| f["right"] != true) {
        out += &format!("FAIL seed {}: {}\n     {} of {} steps are enough\n     again: {}\n     short: {}\n", f["seed"], f["why"].as_str().unwrap_or(""), f["shortest"], f["steps"], f["again"].as_str().unwrap_or(""), f["again_short"].as_str().unwrap_or(""));
    }
    out + &format!("{} of {} random plays were right\n", found.iter().filter(|f| f["right"] == true).count(), found.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_always_gives_the_same_gestures_in_order_and_lets_everything_go() {
        let steps = gestures(7, 60);
        assert_eq!(steps, gestures(7, 60));
        assert_ne!(steps, gestures(8, 60));
        assert!(steps.windows(2).all(|w| w[0].at_us <= w[1].at_us));
        let count = |end: &str| steps.iter().filter(|s| matches!(s.words[0].as_str(), "key" | "button") && s.words[2] == end).count();
        assert_eq!(count("1"), count("0"));
        assert!(count("1") > 50);
    }
}
