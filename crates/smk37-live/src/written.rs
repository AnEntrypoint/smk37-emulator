use crate::hands::{flat, touched, Gesture};
use fm1_soc::smk;

const UP_TAKES_MS: u64 = 10;
const PEDAL_TAKES_MS: u64 = 50;
const FADER_TAKES_MS: u64 = 160;
const WHEEL_TAKES_MS: u64 = 200;
const ONE_TURN_WITHIN_MS: u64 = 60;
const LONGEST_NAME: usize = 40;

struct Lines { out: Vec<String>, now_ms: u64 }

impl Lines {
    fn until(&mut self, at_ms: u64) { if at_ms > self.now_ms { self.out.push(format!("wait {}", at_ms - self.now_ms)); self.now_ms = at_ms; } }
    fn put(&mut self, line: String, takes_ms: u64) { self.out.push(line); self.now_ms += takes_ms; }
}

fn verdict(check: &str) -> Option<Vec<&'static str>> {
    let alive = ["tap U13", "listen alive 500", "alive sound"];
    let silent = ["down GLOBE", "wait 450", "tap U25", "up GLOBE", "tap FX", "wait 30000", "listen rest 1000", "rest silent"];
    let back = ["power", "tap PAD1", "wait 440", "repeat 4", "tap L1", "wait 440", "end", "tap PAD1", "wait 2000", "knobs noted", "screen noted over 2100", "down GLOBE", "wait 450", "tap U25", "up GLOBE", "wait 300", "tap UNDO", "wait 2200", "knobs K1-K8 as noted", "screen as noted"];
    let same = ["power", "listen same-first 500", "during same-first tap U1 200", "power", "listen same-second 500", "during same-second tap U1 200", "same-second same as same-first"];
    let place = ["power", "tap PAD1", "wait 440", "repeat 4", "tap L1", "wait 440", "end", "tap PAD1", "wait 2440", "listen place 6000", "place onsets 12 every 500 of drum L1"];
    let answered = ["power", "listen answered 200", "during answered tap U1 200", "answered starts within 6"];
    let pad = ["power", "tap PAD2", "wait 60", "down PAD1", "light PAD1 red", "wait 50", "up PAD1"];
    Some(match check {
        "missed" | "late" | "longest" => ["audio never late"].into_iter().chain(alive).collect(),
        "hangs" | "notes" => silent.into_iter().chain(alive).collect(),
        "writes" | "guarded" => ["writes none"].into_iter().chain(alive).collect(),
        "halt" | "bright" => alive.to_vec(),
        "clock" => vec!["clear", "wait 2000", "jack clocks 96"],
        "key" => answered.to_vec(),
        "pad" => pad.to_vec(),
        "glass" => vec!["screen noted over 2100", "wait 500", "screen as noted"],
        "place" => place.to_vec(),
        "back" => back.to_vec(),
        "same" => same.to_vec(),
        _ => return None,
    })
}

fn turns(steps: &[(u64, u8, i64)], from: usize) -> (usize, i64, u64) {
    let (mut last, mut clicks) = (from, steps[from].2);
    while let Some(next) = steps.get(last + 1).filter(|n| n.1 == steps[from].1 && n.2.signum() == clicks.signum() && n.0 <= steps[last].0 + ONE_TURN_WITHIN_MS) { clicks += next.2; last += 1; }
    (last, clicks, (steps[last].0 - steps[from].0).max(10))
}

pub fn as_case(name: &str, check: &str, gestures: &[Gesture], rows: &[&str], setup: char) -> Option<String> {
    let judged = verdict(check)?;
    let steps = flat(gestures);
    let mut lines = Lines { out: vec![], now_ms: 0 };
    let (mut skip_until, mut i) = (0, 0);
    while i < steps.len() {
        let step = &steps[i];
        let at_ms = step.at_us / 1000;
        i += 1;
        if i <= skip_until { continue; }
        if step.words[0] == "mc" { lines.until(at_ms); lines.put(step.words.join(" "), 100); continue; }
        let Some((control, down)) = touched(step) else { continue };
        let value: i64 = step.words[2].parse().unwrap_or(0);
        if let Some(fader) = control.strip_prefix('F').filter(|n| n.parse::<u8>().is_ok()) {
            let id = smk::ANALOG_FADER0 as usize + fader.parse::<usize>().unwrap_or(1) - 1;
            let more = steps.get(i).is_some_and(|n| n.words[0] == "analog" && n.words[1] == id.to_string() && n.at_us <= step.at_us + 20_000);
            if !more { lines.until(at_ms.saturating_sub(FADER_TAKES_MS)); lines.put(format!("fader {control} {value}"), FADER_TAKES_MS); }
            continue;
        }
        lines.until(at_ms);
        match step.words[0].as_str() {
            "knob" => {
                let same: Vec<(u64, u8, i64)> = steps[i - 1..].iter().take_while(|s| s.words[0] == "knob").map(|s| (s.at_us / 1000, s.words[1].parse().unwrap_or(0), s.words[2].parse().unwrap_or(0))).collect();
                let (last, clicks, over) = turns(&same, 0);
                skip_until = i + last;
                lines.put(format!("turn {control} {clicks} over {over}"), over);
            }
            _ if control == "PEDAL" => lines.put(format!("pedal {}", if down { "down" } else { "up" }), PEDAL_TAKES_MS),
            _ if control == "PITCH" => lines.put(format!("wheel PITCH {}", if !down { "middle" } else if value > smk::PITCH_REST as i64 { "top" } else { "bottom" }), WHEEL_TAKES_MS),
            _ if control == "MOD" => lines.put(format!("wheel MOD {}", if down { "top" } else { "bottom" }), WHEEL_TAKES_MS),
            _ => lines.put(format!("{} {control}", if down { "down" } else { "up" }), if down { 0 } else { UP_TAKES_MS }),
        }
    }
    let mut covers: Vec<&str> = gestures.iter().map(|g| g.name.as_str()).filter(|n| rows.contains(n)).collect();
    covers.sort();
    covers.dedup();
    if covers.is_empty() { covers.push("upper-25-keys"); }
    let name: String = name.chars().take(LONGEST_NAME).collect();
    Some([format!("case {name}"), format!("covers {}", covers.join(" ")), format!("in {setup}")].into_iter().chain(lines.out).chain(judged.iter().map(|l| l.to_string())).map(|l| l + "\n").collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::Step;

    fn one(at_us: u64, name: &str, steps: &[(u64, &str)]) -> Gesture { Gesture { at_us, name: name.into(), steps: steps.iter().map(|(at_us, text)| Step { at_us: *at_us, words: text.split(' ').map(String::from).collect() }).collect() } }

    #[test]
    fn a_find_becomes_a_case_with_the_same_times() {
        let some = [one(0, "pad", &[(0, "analog 2 800"), (60_000, "analog 2 0")]), one(500_000, "key", &[(0, "velocity 8000"), (0, "key 12 1"), (100_000, "key 12 0")]), one(700_000, "k4", &[(0, "knob 3 1"), (20_000, "knob 3 1"), (40_000, "knob 3 -1")])];
        let case = as_case("found-3", "hangs", &some, &["pad", "k4"], 'S').unwrap();
        assert!(case.starts_with("case found-3\ncovers k4 pad\nin S\ndown PAD3\nwait 60\nup PAD3\nwait 430\ndown U1\nwait 100\nup U1\nwait 90\nturn K4 2 over 20\nwait 20\nturn K4 -1 over 10\n"), "{case}");
        assert!(case.contains("rest silent\ntap U13\n"));
        assert!(as_case("found-3", "nothing-of-a-check", &some, &[], 'S').is_none());
    }

    #[test]
    fn every_check_has_a_verdict_for_a_find() {
        let some = [one(0, "pad", &[(0, "analog 2 800"), (60_000, "analog 2 0")])];
        for check in crate::truths::CHECKS {
            let case = as_case("found-7", check, &some, &[], 'S').unwrap_or_else(|| panic!("{check} has no verdict"));
            assert!(case.starts_with("case found-7\ncovers upper-25-keys\nin S\n"), "{check}: {case}");
        }
        assert!(as_case("found-7", "key", &some, &[], 'S').unwrap().ends_with("answered starts within 6\n"));
        assert!(as_case("found-7", "pad", &some, &[], 'S').unwrap().ends_with("light PAD1 red\nwait 50\nup PAD1\n"));
        assert!(as_case("found-7", "clock", &some, &[], 'S').unwrap().ends_with("clear\nwait 2000\njack clocks 96\n"));
        assert!(as_case("found-7", "back", &some, &[], 'S').unwrap().contains("knobs noted\nscreen noted over 2100\n"));
        assert!(as_case("found-7", "same", &some, &[], 'S').unwrap().contains("same-second same as same-first\n"));
        assert!(as_case("found-7", "place", &some, &[], 'S').unwrap().ends_with("place onsets 12 every 500 of drum L1\n"));
        assert!(as_case("found-7", "glass", &some, &[], 'S').unwrap().ends_with("screen noted over 2100\nwait 500\nscreen as noted\n"));
    }
}
