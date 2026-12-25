use crate::builds::Build;
use crate::glass::Reader;
use crate::hands::{flat, Gesture, Hands};
use crate::keyboard::Setup;
use crate::shrink::shortest;
use crate::steps::Step;
use crate::truths::{Plant, Rules, Stage, Told, Wish, CHECKS};
use crate::written::as_case;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const OPTIONS: [&str; 5] = ["--glass", "--setup", "--map", "--minutes", "--steps"];
const TRIES: usize = 400;
const LONGEST_FROM_POWER_ON: Duration = Duration::from_secs(60);
const SHRINKING_SECONDS: std::ops::RangeInclusive<u64> = 120..=1200;
const SHARE_OF_THE_TIME_FOR_ONE_FIND: u64 = 5;
const FINDS_SHRUNK_A_PLAY: usize = 3;
const FEW_ENOUGH: usize = 3;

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

pub struct Order<'a> {
    pub build: &'a Build, pub setup: Setup, pub ways: Vec<char>, pub map: Option<String>, pub seed: u64, pub runs: u64, pub seconds: u64, pub minutes: Option<u64>,
    pub players: usize, pub results: &'a Path, pub again: String, pub limit_us: Option<f64>, pub plant: Option<Plant>, pub steps: Option<Vec<Step>>, pub reader: Option<Reader>, pub only: Vec<String>,
}

impl Order<'_> {
    fn patience(&self) -> Duration { Duration::from_secs((self.minutes.unwrap_or(60) * 60 / SHARE_OF_THE_TIME_FOR_ONE_FIND).clamp(*SHRINKING_SECONDS.start(), *SHRINKING_SECONDS.end())) }
    fn rules(&self, way: char, plant: Option<Plant>) -> Rules<'_> { Rules { build: self.build, setup: self.setup, way, limit_us: self.limit_us, plant, folder: self.results, reader: self.reader.clone() } }
}

fn as_steps(rules: &Rules, gestures: &[Gesture]) -> Vec<Step> { flat(gestures).into_iter().map(|s| Step { at_us: s.at_us + rules.starts_us(), words: s.words }).collect() }

fn kept(path: PathBuf, content: String) -> Option<PathBuf> { std::fs::write(&path, content).is_ok().then_some(path) }

fn shrunk(stage: &mut Stage, gestures: &[Gesture], check: &'static str, patience: Duration) -> Vec<Gesture> {
    let (alone, ends) = (Wish::just(check), Instant::now() + if stage.starts_anew() { LONGEST_FROM_POWER_ON } else { patience });
    let first = stage.play(gestures, alone);
    let Some(wrong) = first.wrong.iter().find(|w| w.check == check) else { return gestures.to_vec() };
    let found_at_us = wrong.at_us.checked_sub(stage.starts_us()).filter(|_| check != "halt");
    shortest(gestures.to_vec(), found_at_us, TRIES, |some| Instant::now() < ends && stage.play(some, alone).has(check))
}

fn find(order: &Order, rules: &Rules, stage: &mut Stage, hands: &Hands, seed: u64, gestures: &[Gesture], told: Told) -> Value {
    let mut finds = vec![];
    for (n, wrong) in told.wrong.iter().enumerate() {
        let least = if n < FINDS_SHRUNK_A_PLAY && order.steps.is_none() && std::env::var("SMK37_ONLY").is_err() { shrunk(stage, gestures, wrong.check, order.patience()) } else { gestures.to_vec() };
        let why = if order.steps.is_some() || least.len() == gestures.len() { wrong.why.clone() } else { stage.play(&least, Wish::just(wrong.check)).wrong.into_iter().find(|w| w.check == wrong.check).map_or(wrong.why.clone(), |w| w.why) };
        let name = format!("{}-{seed}-{}", wrong.check, rules.way.to_ascii_lowercase());
        let steps = kept(order.results.join(format!("random-{name}.steps")), crate::steps::write(&as_steps(rules, &least)));
        let case = as_case(&format!("found-{name}"), wrong.check, &least, &hands.names(), rules.way).and_then(|text| kept(order.results.join(format!("random-{name}.case")), text));
        let presses = as_steps(rules, &least).iter().filter(|s| s.words[0] != "velocity").map(|s| format!("{} {}", s.at_us / 1000, s.words.join(" "))).collect::<Vec<_>>();
        finds.push(json!({"check": wrong.check, "at_us": wrong.at_us, "why": why, "gestures": gestures.len(), "shortest": least.len(), "names": least.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), "presses": presses, "steps": steps, "case": case,
            "again_short": format!("{} random --setup {} --steps {}", order.again, rules.way, order.results.join(format!("random-{name}.steps")).display())}));
    }
    json!({"seed": seed, "setup": rules.way.to_string(), "right": told.wrong.is_empty(), "gestures": gestures.len(), "counts": told.counts, "found": finds, "again": format!("{} random --setup {} --seed {seed} --seconds {}", order.again, rules.way, order.seconds)})
}

pub fn run(order: &Order) -> Result<Vec<Value>, String> {
    std::fs::create_dir_all(order.results).map_err(|e| format!("{}: {e}", order.results.display()))?;
    let ends = order.minutes.map(|m| Instant::now() + Duration::from_secs(60 * m));
    let ways: Vec<Rules> = order.ways.iter().map(|way| order.rules(*way, order.plant.clone())).collect();
    let players: Vec<u64> = (0..order.players.min(order.runs as usize).max(1) as u64).collect();
    let next = std::sync::atomic::AtomicU64::new(0);
    let all = crate::crew::each(players.len(), &players, |_| -> Result<Vec<Value>, String> {
        let (mut stages, mut out) = (BTreeMap::<usize, Stage>::new(), vec![]);
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n >= order.runs || ends.is_some_and(|end| Instant::now() >= end) { return Ok(out); }
            let (seed, which) = (order.seed + n, ((order.seed + n) % ways.len() as u64) as usize);
            let rules = &ways[which];
            let hands = Hands::new(order.map.as_deref(), rules.linked())?;
            let gestures = match &order.steps {
                Some(steps) => vec![Gesture { at_us: 0, name: "given".into(), steps: steps.iter().map(|s| Step { at_us: s.at_us.saturating_sub(rules.starts_us()), words: s.words.clone() }).collect() }],
                None => hands.play(seed, order.seconds),
            };
            let stage = match stages.entry(which) { std::collections::btree_map::Entry::Occupied(kept) => kept.into_mut(), std::collections::btree_map::Entry::Vacant(empty) => empty.insert(Stage::begin(rules)?) };
            let only: Option<&'static str> = std::env::var("SMK37_ONLY").ok().and_then(|w| CHECKS.iter().copied().find(|c| *c == w));
            let wish = if let Some(check) = only { Wish::just(check) } else if order.steps.is_some() { Wish { every_press: true, ..Wish::EVERYTHING } } else { Wish::EVERYTHING };
            let told = stage.play(&gestures, wish);
            let one = find(order, rules, stage, &hands, seed, &gestures, told);
            eprintln!("{}", line_of(&one));
            out.push(one);
        }
    });
    let mut found = vec![];
    for some in all { found.extend(some??); }
    found.sort_by_key(|f| f["seed"].as_u64());
    Ok(found)
}

fn line_of(one: &Value) -> String {
    let found: Vec<&str> = one["found"].as_array().into_iter().flatten().filter_map(|f| f["check"].as_str()).collect();
    format!("seed {} in {}: {}", one["seed"], one["setup"].as_str().unwrap_or(""), if found.is_empty() { "right".into() } else { found.join(" ") })
}

pub fn as_text(found: &[Value]) -> String {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let (mut out, mut counts) = (String::new(), BTreeMap::<String, u64>::new());
    for play in found {
        for (name, n) in play["counts"].as_object().into_iter().flatten() { *counts.entry(name.clone()).or_default() += n.as_u64().unwrap_or(0); }
        for f in play["found"].as_array().into_iter().flatten() {
            out += &format!("FAIL {} seed {} in {}, at {} ms: {}\n     {} of {} gestures are enough: {}\n     again: {}\n     short: {}\n", text(&f["check"]), play["seed"], text(&play["setup"]), f["at_us"].as_u64().unwrap_or(0) / 1000, text(&f["why"]), f["shortest"], f["gestures"], f["names"].as_array().into_iter().flatten().take(12).map(text).collect::<Vec<_>>().join(", "), text(&play["again"]), text(&f["again_short"]));
            for press in f["presses"].as_array().into_iter().flatten().take(24) { out += &format!("       {}\n", text(press)); }
        }
    }
    for (name, n) in counts { out += &format!("{n:6} {name}\n"); }
    out + &format!("{} of {} random plays were right\n", found.iter().filter(|f| f["right"] == true).count(), found.len())
}

pub fn plants(limited: bool, reads_the_glass: bool) -> Vec<Plant> {
    CHECKS.iter().filter(|c| (limited || **c != "longest") && (reads_the_glass || **c != "glass")).map(|check| Plant::Told(check, if matches!(*check, "hangs" | "key") { "U5" } else { "PAD3" }.into())).collect()
}

fn chosen_plants(limited: bool, reads_the_glass: bool, only: &[String]) -> Result<Vec<Plant>, String> {
    let unknown: Vec<&str> = only.iter().map(String::as_str).filter(|name| !CHECKS.contains(name)).collect();
    if !unknown.is_empty() { return Err(format!("--prove-only: {} is not a check", unknown.join(", "))); }
    Ok(plants(limited, reads_the_glass).into_iter().filter(|plant| only.is_empty() || matches!(plant, Plant::Told(check, _) if only.iter().any(|name| name == check))).collect())
}

fn proof_gestures(check: &str, control: &str) -> Vec<Gesture> {
    let press = |name: &str, at_us: u64| {
        let (kind, index, on) = if let Some(p) = name.strip_prefix("PAD").and_then(|n| n.parse::<u32>().ok()) { ("analog", p - 1, "800") } else if let Some(k) = name.strip_prefix('L').and_then(|n| n.parse::<u32>().ok()) { ("key", k - 1, "1") } else { ("key", name.strip_prefix('U').and_then(|n| n.parse::<u32>().ok()).unwrap_or(5) + 11, "1") };
        let mut steps = vec![];
        if kind == "key" { steps.push(Step { at_us: 0, words: vec!["velocity".into(), "8000".into()] }); }
        steps.push(Step { at_us: 0, words: vec![kind.into(), index.to_string(), on.into()] });
        steps.push(Step { at_us: 60_000, words: vec![kind.into(), index.to_string(), "0".into()] });
        Gesture { at_us, name: format!("press {name}"), steps }
    };
    let base = 1_260_000;
    if check == "back" {
        let pad = if control.starts_with("PAD") { control } else { "PAD3" };
        vec![press(pad, base), press("L1", base + 500_000), press(pad, base + 1_000_000)]
    } else {
        vec![press(control, base)]
    }
}

pub fn prove(order: &Order) -> Result<Vec<Value>, String> {
    std::fs::create_dir_all(order.results).map_err(|e| format!("{}: {e}", order.results.display()))?;
    let plants = chosen_plants(order.limit_us.is_some(), order.reader.is_some(), &order.only)?;
    let all = crate::crew::each(order.players, &plants, |plant| -> Result<Value, String> {
        let Plant::Told(check, control) = plant else { return Err("only planted answers are proved here".into()) };
        let way = if *check == "clock" { 'K' } else { order.ways[0] };
        let (sound, broken) = (order.rules(way, None), order.rules(way, Some(plant.clone())));
        let (mut right, mut stage) = (Stage::begin(&sound)?, Stage::begin(&broken)?);
        let gestures = proof_gestures(check, control);
        let alone = Wish::just(check);
        if right.play(&gestures, alone).has(check) { return Ok(json!({"check": check, "right": false, "why": "the check is already wrong without a fault"})); }
        if !stage.play(&gestures, alone).has(check) { return Ok(json!({"check": check, "right": false, "why": "the planted fault is not seen"})); }
        let least = shrunk(&mut stage, &gestures, check, order.patience());
        let guilty = flat(&least).iter().filter_map(crate::hands::touched).any(|t| t.0 == *control && t.1);
        Ok(json!({"check": check, "right": guilty && least.len() <= FEW_ENOUGH, "seed": order.seed, "gestures": gestures.len(), "shortest": least.len(), "names": least.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), "why": if least.len() > FEW_ENOUGH { format!("{} gestures, not {} or fewer", least.len(), FEW_ENOUGH) } else if !guilty { format!("the planted control {control} is gone") } else { String::new() }}))
    });
    all.into_iter().map(|one| one?).collect()
}

pub fn proof_as_text(all: &[Value]) -> String {
    all.iter().map(|p| if p["shortest"].is_null() { format!("FAIL {}: {}\n", p["check"].as_str().unwrap_or(""), p["why"].as_str().unwrap_or("")) } else { format!("{} {}: found with seed {}, {} of {} gestures are enough\n", if p["right"] == true { "ok  " } else { "FAIL" }, p["check"].as_str().unwrap_or(""), p["seed"], p["shortest"], p["gestures"]) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proof_runs_only_the_checks_asked_for() {
        assert_eq!(chosen_plants(true, true, &[]).unwrap().len(), CHECKS.len());
        assert_eq!(chosen_plants(true, true, &["clock".into(), "pad".into()]).unwrap(), vec![Plant::Told("clock", "PAD3".into()), Plant::Told("pad", "PAD3".into())]);
        assert!(chosen_plants(true, true, &["not-a-check".into()]).err().is_some_and(|why| why.contains("not-a-check")));
    }

    #[test]
    fn a_planted_proof_presses_its_control() {
        for (check, control) in [("missed", "PAD3"), ("key", "U5"), ("back", "PAD3"), ("writes", "PAD3")] {
            let gestures = proof_gestures(check, control);
            assert!(gestures.len() <= FEW_ENOUGH, "{check}");
            assert!(flat(&gestures).iter().filter_map(crate::hands::touched).any(|t| t.0 == control && t.1), "{check}");
            assert!(gestures[0].at_us >= 1_000_000, "{check}");
        }
        assert_eq!(proof_gestures("key", "U5")[0].steps[0].words[0], "velocity");
    }
}
