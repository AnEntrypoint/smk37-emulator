use crate::keyboard::contact_gap_us;
use crate::random::Chance;
use crate::steps::Step;
use fm1_soc::smk;
use std::collections::BTreeMap;

const WEIGHTS: &str = include_str!("hands.tsv");
const USUAL_WEIGHT_OF_A_ROW: u64 = 10;
const BUTTONS: [&str; smk::NBTN] = ["KB", "FB", "UNDO", "OUT", "OCT-", "OCT+", "ARP", "REP", "SCALE", "CHORD", "GLOBE", "BT", "PATCH", "PARA", "FX", "SEQ", "PLAY", "REC"];
const LOW_KEYS: u64 = 12;
const HIGH_KEYS: u64 = 25;
const KNOBS_BEFORE_THE_FADERS: u8 = 8;
const MS: u64 = 1000;
const BETWEEN_TWO_HANDS_US: u64 = 30 * MS;
const LONG_HOLD_MS: u64 = 1100;
const GRID: [u64; 4] = [500, 250, 125, 1000 / 6];
const PHRASES: [(&str, &str); 36] = [
    ("KNOB BANK", "KB"), ("FADER BANK", "FB"), ("NOTE REPEAT", "REP"), ("OCTAVE - and +", "OCT- OCT+"), ("OCTAVE -, +", "OCT- OCT+"),
    ("ARP", "ARP"), ("SCALE", "SCALE"), ("CHORD", "CHORD"), ("GLOBE", "GLOBE"), ("BT", "BT"), ("PATCH", "PATCH"), ("PARA", "PARA"), ("FX", "FX"), ("SEQ", "SEQ"), ("PLAY", "PLAY"), ("REC", "REC"),
    ("<", "UNDO"), (">", "OUT"), ("pad, empty", "PAD1-PAD16"), ("pad, recording", "PAD1-PAD16"), ("pad, playing / muted", "PAD1-PAD16"), ("pad", "PAD1-PAD16"),
    ("drum key", "L1-L12"), ("kick", "L1"), ("low octave", "L1-L12"), ("lowest 12 keys", "L1-L12"), ("low white keys", "L1 L3 L5 L6 L8 L10 L12"), ("low black keys", "L2 L4 L7 L9 L11"),
    ("low C..A", "L1-L10"), ("low G#, A#", "L9 L11"), ("low A#", "L11"), ("low B", "L12"), ("low A", "L10"), ("highest C", "U25"), ("upper 25 keys", "U1-U25"), ("rate keys", "U13-U20"),
];
const MORE_PHRASES: [(&str, &str); 5] = [("upper and low keys", "U1-U25 L1-L12"), ("touch", "K1-K8 PAD1-PAD16 L1-L12"), ("pitch wheel", "PITCH"), ("mod wheel", "MOD"), ("pedal", "PEDAL")];
const FILLING: [&str; 5] = [",", "and", "or", "the", "a"];

fn words(text: &str) -> Vec<String> { text.split(' ').map(String::from).collect() }

fn numbered(control: &str, row: &str) -> Option<u8> { control.strip_prefix(row)?.parse::<u8>().ok()?.checked_sub(1) }

fn key_of(control: &str) -> Option<u8> { numbered(control, "L").or_else(|| numbered(control, "U").map(|k| k + LOW_KEYS as u8)) }

fn analog_of(control: &str) -> Option<u8> {
    match control { "PITCH" => Some(smk::ANALOG_PITCH), "MOD" => Some(smk::ANALOG_MOD), "PEDAL" => Some(smk::ANALOG_PEDAL), _ => numbered(control, "PAD").or_else(|| numbered(control, "F").map(|f| f + smk::ANALOG_FADER0)) }
}

fn button_of(control: &str) -> Option<usize> { BUTTONS.iter().position(|b| *b == control) }

pub fn touched(step: &Step) -> Option<(String, bool)> {
    let n = |i: usize| step.words.get(i).and_then(|w| w.parse::<i64>().ok());
    let (which, value) = (n(1)?, n(2)?);
    Some(match step.words[0].as_str() {
        "key" if which < LOW_KEYS as i64 => (format!("L{}", which + 1), value != 0),
        "key" => (format!("U{}", which + 1 - LOW_KEYS as i64), value != 0),
        "button" => (BUTTONS.get(which as usize)?.to_string(), value != 0),
        "knob" => (format!("K{}", which + 1), true),
        "analog" => match which as u8 {
            pad @ 0..=15 => (format!("PAD{}", pad + 1), value > 0),
            smk::ANALOG_PITCH => ("PITCH".into(), value != smk::PITCH_REST as i64),
            smk::ANALOG_MOD => ("MOD".into(), value != smk::MOD_REST as i64),
            smk::ANALOG_PEDAL => ("PEDAL".into(), value != smk::PEDAL_REST as i64),
            fader => (format!("F{}", fader + 1 - smk::ANALOG_FADER0), true),
        },
        _ => return None,
    })
}

pub fn moved_to(step: &Step, control: &str) -> Step {
    let which = key_of(control).map(u32::from).or_else(|| button_of(control).map(|b| b as u32)).or_else(|| analog_of(control).map(u32::from)).or_else(|| numbered(control, "K").map(u32::from));
    let mut other = step.clone();
    if let Some(which) = which { other.words[1] = which.to_string(); }
    other
}

pub fn lets_go(control: &str) -> bool { control.starts_with("PAD") || key_of(control).is_some() || button_of(control).is_some() || matches!(control, "PITCH" | "MOD" | "PEDAL") }

#[derive(Clone, Debug, PartialEq)]
pub struct Gesture { pub at_us: u64, pub name: String, pub steps: Vec<Step> }

impl Gesture {
    pub fn ends_at(&self) -> u64 { self.at_us + self.steps.iter().map(|s| s.at_us).max().unwrap_or(0) }
    fn controls(&self) -> Vec<String> {
        let mut all: Vec<String> = self.steps.iter().filter_map(touched).map(|t| t.0).collect();
        all.sort();
        all.dedup();
        all
    }
}

pub fn flat(gestures: &[Gesture]) -> Vec<Step> {
    let mut all: Vec<Step> = gestures.iter().flat_map(|g| g.steps.iter().map(|s| Step { at_us: g.at_us + s.at_us, words: s.words.clone() })).collect();
    all.sort_by_key(|s| s.at_us);
    all
}

struct Sheet<'a> { c: &'a mut Chance, at_us: u64, steps: Vec<Step> }

impl Sheet<'_> {
    fn put(&mut self, at_us: u64, text: String) { self.steps.push(Step { at_us, words: words(&text) }); }
    fn down(&mut self, control: &str, at_us: u64) {
        if let Some(key) = key_of(control) {
            let velocity = 30 + self.c.below(98) as u8;
            self.put(at_us, format!("velocity {}", contact_gap_us(velocity)));
            self.put(at_us, format!("key {key} 1"));
        } else if let Some(button) = button_of(control) { self.put(at_us, format!("button {button} 1")); }
        else if control == "PEDAL" { self.put(at_us, format!("analog {} {}", smk::ANALOG_PEDAL, smk::PEDAL_DOWN)); }
        else if control == "PITCH" { let to = smk::PITCH_BOTTOM as u64 + self.c.below((smk::PITCH_TOP - smk::PITCH_BOTTOM) as u64 + 1); self.put(at_us, format!("analog {} {to}", smk::ANALOG_PITCH)); }
        else if control == "MOD" { let to = smk::MOD_TOP as u64 + self.c.below((smk::MOD_REST - smk::MOD_TOP) as u64); self.put(at_us, format!("analog {} {to}", smk::ANALOG_MOD)); }
        else if let Some(pad) = numbered(control, "PAD") { let strength = 600 + self.c.below(420); self.put(at_us, format!("analog {pad} {strength}")); }
    }
    fn up(&mut self, control: &str, at_us: u64) {
        if let Some(key) = key_of(control) { self.put(at_us, format!("key {key} 0")); }
        else if let Some(button) = button_of(control) { self.put(at_us, format!("button {button} 0")); }
        else if control == "PEDAL" { self.put(at_us, format!("analog {} {}", smk::ANALOG_PEDAL, smk::PEDAL_REST)); }
        else if control == "PITCH" { self.put(at_us, format!("analog {} {}", smk::ANALOG_PITCH, smk::PITCH_REST)); }
        else if control == "MOD" { self.put(at_us, format!("analog {} {}", smk::ANALOG_MOD, smk::MOD_REST)); }
        else if let Some(pad) = numbered(control, "PAD") { self.put(at_us, format!("analog {pad} 0")); }
    }
    fn tap(&mut self, control: &str, at_us: u64, hold_us: u64) -> u64 { self.down(control, at_us); self.up(control, at_us + hold_us); at_us + hold_us }
    fn ms(&mut self, from: u64, to: u64) -> u64 { (from * MS) + self.c.below((to - from) * MS) }
    fn turn(&mut self, knob: u8, at_us: u64) -> u64 {
        let (way, clicks, apart) = (if self.c.below(2) == 0 { 1 } else { -1 }, 1 + self.c.below(30), self.ms(8, 30));
        for i in 0..clicks { self.put(at_us + i * apart, format!("knob {knob} {way}")); }
        at_us + clicks * apart
    }
    fn slide(&mut self, fader: u8, at_us: u64) -> u64 {
        let (from, to) = (self.c.below(1024) as i64, self.c.below(1024) as i64);
        for i in 1..=12 { self.put(at_us + i as u64 * 8 * MS, format!("analog {fader} {}", from + (to - from) * i / 12)); }
        at_us + 96 * MS
    }
    fn use_it(&mut self, control: &str) {
        self.at_us = if let Some(knob) = numbered(control, "K") { self.turn(knob, self.at_us) }
            else if let Some(fader) = numbered(control, "F") { self.slide(fader + smk::ANALOG_FADER0, self.at_us) }
            else { let hold = if self.c.below(10) == 0 { LONG_HOLD_MS * MS } else { self.ms(40, 400) }; self.tap(control, self.at_us, hold) };
    }
    fn let_go(&mut self, mut held: Vec<String>) {
        while !held.is_empty() {
            let next = self.c.below(held.len() as u64) as usize;
            let control = held.swap_remove(next);
            self.at_us += self.c.below(60 * MS);
            self.up(&control, self.at_us);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verb { Hold, Tap, Twice, Use }

#[derive(Clone, Debug, PartialEq)]
struct Part { verb: Verb, controls: Vec<String>, all: bool, for_ms: u64 }

#[derive(Clone, Debug)]
pub struct Row { pub name: String, pub side: String, ways: Vec<Vec<Part>> }

fn spelled_out(range: &str) -> Vec<String> {
    let split = |one: &str| { let at = one.find(|c: char| c.is_ascii_digit()).unwrap_or(one.len()); (one[..at].to_string(), one[at..].parse::<u32>().unwrap_or(0)) };
    match range.split_once('-').filter(|(from, to)| !from.is_empty() && !to.is_empty() && split(from).1 > 0) {
        Some((from, to)) => { let ((row, first), (_, last)) = (split(from), split(to)); (first..=last).map(|n| format!("{row}{n}")).collect() }
        None => vec![range.into()],
    }
}

fn controls_in(text: &str) -> Option<Vec<String>> {
    let (mut rest, mut out) = (text.trim(), vec![]);
    while !rest.is_empty() {
        let ends = |phrase: &str| rest[phrase.len()..].chars().next().is_none_or(|c| matches!(c, ' ' | ','));
        let longest = PHRASES.iter().chain(&MORE_PHRASES).filter(|(phrase, _)| rest.starts_with(phrase) && ends(phrase)).max_by_key(|(phrase, _)| phrase.len());
        if let Some((phrase, means)) = longest {
            out.extend(means.split(' ').flat_map(spelled_out));
            rest = rest[phrase.len()..].trim_start();
            continue;
        }
        let word = if rest.starts_with(',') { "," } else { rest.split([' ', ',']).next().unwrap_or(rest) };
        let is_dial = word.len() >= 2 && word.starts_with(['K', 'F']) && word[1..].starts_with(|c: char| c.is_ascii_digit());
        if is_dial { out.extend(spelled_out(word)); } else if !FILLING.contains(&word) { return None; }
        rest = rest[word.len()..].trim_start();
    }
    (!out.is_empty()).then_some(out)
}

fn part_of(text: &str, last: bool) -> Option<Part> {
    let (text, for_ms) = match (text.strip_suffix(" 0.35 s"), text.strip_suffix(" for 1 s")) { (Some(text), _) => (text, 420), (_, Some(text)) => (text, LONG_HOLD_MS), _ => (text, 0) };
    let text = text.trim();
    let (verb, rest) = match (text.strip_prefix("hold "), text.strip_prefix("tap or hold ").or_else(|| text.strip_prefix("tap ")).or_else(|| text.strip_prefix("touch "))) {
        (Some(rest), _) => (Verb::Hold, rest),
        (_, Some(rest)) => rest.strip_suffix(" twice").map_or((Verb::Tap, rest), |rest| (Verb::Twice, rest)),
        _ => (if last { Verb::Use } else { Verb::Hold }, text),
    };
    Some(Part { verb, controls: controls_in(rest)?, all: rest.contains("- and +"), for_ms })
}

fn ways_of(text: &str) -> Option<Vec<Vec<Part>>> {
    let (mut ways, mut tail) = (vec![], String::new());
    let whole = text.replace(" and touch it", ", touch the drum key");
    let kept: Vec<&str> = whole.split("; ").enumerate().filter(|(i, part)| *i == 0 || part.starts_with("or ")).map(|(_, part)| part.trim_start_matches("or ")).collect();
    let choices: Vec<&str> = kept.iter().flat_map(|part| part.split(", or ")).collect();
    for choice in choices.into_iter().rev() {
        let choice = match choice.split_once(", then ") { Some((_, then)) => { tail = format!(", then {then}"); choice.to_string() } None => format!("{choice}{tail}") };
        let mut parts = vec![];
        let stages: Vec<&str> = choice.split(", then ").collect();
        for (i, stage) in stages.iter().enumerate() {
            let split = stage.replace(", hold ", "|hold ").replace(", tap ", "|tap ").replace(", touch ", "|touch ");
            let pieces: Vec<&str> = split.split('|').collect();
            for (j, piece) in pieces.iter().enumerate() {
                let mut part = part_of(piece, i + 1 == stages.len() && j + 1 == pieces.len())?;
                if j == 0 && pieces.len() > 1 && !piece.starts_with("hold ") { part.verb = Verb::Tap; }
                parts.push(part);
            }
        }
        ways.push(parts);
    }
    Some(ways)
}

pub fn rows(map: &str) -> Result<Vec<Row>, String> {
    let named = |text: &str| text.to_lowercase().replace(" / ", "-/-").replace(' ', "-");
    map.lines().skip(1).filter(|l| !l.is_empty()).map(|line| {
        let cells: Vec<&str> = line.split('\t').collect();
        let [control, hold, side, .., way] = cells[..] else { return Err(format!("a row of the map is cut short: {line}")) };
        let of_side = match side { "S" => ":s", "M" => ":m", _ => "" };
        let name = format!("{}{}{of_side}", named(control), if hold.is_empty() { String::new() } else { format!("@{}", named(hold)) });
        Ok(Row { ways: ways_of(way).ok_or_else(|| format!("{name}: the way \"{way}\" is not understood"))?, name, side: side.into() })
    }).collect()
}

pub struct Hands { kinds: Vec<(String, u64)>, rows: Vec<(Row, u64)> }

fn drawn<'a, T>(from: &'a [(T, u64)], c: &mut Chance) -> &'a T {
    let mut at = c.below(from.iter().map(|one| one.1).sum());
    for (one, weight) in from { if at < *weight { return one; } at -= weight; }
    &from[0].0
}

impl Hands {
    pub fn new(map: Option<&str>, linked: bool) -> Result<Hands, String> {
        let weights: BTreeMap<&str, u64> = WEIGHTS.lines().skip(1).filter_map(|l| l.split_once('\t')).map(|(kind, weight)| (kind, weight.parse().unwrap_or(0))).collect();
        let rows: Vec<(Row, u64)> = rows(map.unwrap_or(""))?.into_iter().filter(|r| linked || r.side != "M").map(|r| { let weight = weights.get(format!("row:{}", r.name).as_str()).copied().unwrap_or(USUAL_WEIGHT_OF_A_ROW); (r, weight) }).collect();
        let kinds = weights.into_iter().filter(|(kind, _)| !kind.starts_with("row:") && (*kind != "row" || !rows.is_empty())).map(|(kind, weight)| (kind.to_string(), weight)).collect();
        Ok(Hands { kinds, rows })
    }

    pub fn play(&self, seed: u64, seconds: u64) -> Vec<Gesture> {
        let mut c = Chance::from(seed);
        let (end, mut at_us, mut out) = (seconds * 1000 * MS, 0, Vec::<Gesture>::new());
        let mut free: BTreeMap<String, u64> = BTreeMap::new();
        while at_us < end {
            let one = self.one(at_us, &mut c);
            let controls = one.controls();
            if one.steps.is_empty() || one.ends_at() > end + 4000 * MS || controls.iter().any(|control| free.get(control).is_some_and(|until| *until >= at_us)) { at_us += 20 * MS; continue; }
            let until = one.ends_at();
            for control in controls { free.insert(control, until + 5 * MS); }
            at_us = if c.below(10) < 6 { until + c.below(500 * MS) } else { at_us + 10 * MS + c.below(400 * MS) };
            out.push(one);
        }
        out
    }

    fn one(&self, at_us: u64, c: &mut Chance) -> Gesture {
        let kind = drawn(&self.kinds, c).clone();
        let mut name = kind.clone();
        let mut s = Sheet { c, at_us: 0, steps: vec![] };
        let any_key = |s: &mut Sheet| if s.c.below(2) == 0 { format!("L{}", 1 + s.c.below(LOW_KEYS)) } else { format!("U{}", 1 + s.c.below(HIGH_KEYS)) };
        let any_pad = |s: &mut Sheet| format!("PAD{}", 1 + s.c.below(smk::NPAD as u64));
        let any_button = |s: &mut Sheet| BUTTONS[s.c.below(smk::NBTN as u64) as usize].to_string();
        match kind.as_str() {
            "beat" => { let beats = 2 + s.c.below(7); beat(&mut s, beats); }
            "chord" => {
                let (root, shape) = (1 + s.c.below(HIGH_KEYS - 12), [[0, 3, 7], [0, 4, 7], [0, 5, 10], [0, 7, 12]][s.c.below(4) as usize]);
                let held: Vec<String> = shape.iter().map(|step| format!("U{}", root + step)).collect();
                for key in &held { let at = s.c.below(BETWEEN_TWO_HANDS_US); s.down(key, at); }
                s.at_us = BETWEEN_TWO_HANDS_US + s.ms(60, 1800);
                s.let_go(held);
            }
            "roll" => { let (key, apart) = (any_key(&mut s), s.ms(45, 130)); for i in 0..4 + s.c.below(12) { s.tap(&key, i * apart, apart * 6 / 10); } }
            "again" => { let (what, apart) = (if s.c.below(2) == 0 { any_pad(&mut s) } else { any_button(&mut s) }, s.ms(70, 220)); for i in 0..2 + s.c.below(5) { s.tap(&what, i * apart, apart / 2); } }
            "key" => { let key = any_key(&mut s); let hold = s.ms(20, 900); s.tap(&key, 0, hold); }
            "pair" => {
                let first = any_key(&mut s);
                let second = loop { let one = match s.c.below(3) { 0 => any_key(&mut s), 1 => any_button(&mut s), _ => any_pad(&mut s) }; if one != first { break one; } };
                let gap = s.c.below(BETWEEN_TWO_HANDS_US + 1);
                let (early, late) = if s.c.below(2) == 0 { (first, second) } else { (second, first) };
                s.down(&early, 0);
                s.down(&late, gap);
                s.at_us = gap + s.ms(30, 500);
                s.let_go(vec![early, late]);
            }
            "mind" => {
                let what = match s.c.below(3) { 0 => any_key(&mut s), 1 => any_button(&mut s), _ => any_pad(&mut s) };
                let short = s.ms(8, 60);
                s.tap(&what, 0, short);
                if s.c.below(2) == 0 { let (gap, hold) = (s.ms(10, 60), s.ms(20, 300)); s.tap(&what, short + gap, hold); }
            }
            "almost" => { let pad = any_pad(&mut s); let hold = s.ms(1850, 1995); s.tap(&pad, 0, hold); }
            "turned-back" => {
                let (knob, clicks, apart) = (s.c.below(8), 1 + s.c.below(10), s.ms(8, 25));
                for i in 0..2 * clicks { s.put(i * apart, format!("knob {knob} {}", if i < clicks { 1 } else { -1 })); }
            }
            "loop" => {
                let (pad, beats) = (any_pad(&mut s), [2, 4, 4, 8][s.c.below(4) as usize]);
                let first = s.c.below(120 * MS);
                s.tap(&pad, 0, 60 * MS);
                s.at_us = first;
                beat(&mut s, beats);
                let close = first.max(1) + beats * GRID[0] * MS + s.c.below(60 * MS);
                s.tap(&pad, close.max(70 * MS), 60 * MS);
            }
            "pads" => for i in 0..1 + s.c.below(4) { let pad = any_pad(&mut s); let at = i * 200 * MS + s.c.below(90 * MS); s.tap(&pad, at, 60 * MS); },
            "erase" => { let pad = any_pad(&mut s); let hold = s.ms(2050, 2500); s.tap(&pad, 0, hold); }
            "undo" => for i in 0..1 + s.c.below(4) { s.tap("UNDO", i * 180 * MS, 60 * MS); },
            "clear" => {
                s.down("GLOBE", 0);
                s.tap("U25", 60 * MS, 80 * MS);
                s.up("GLOBE", 200 * MS);
                if s.c.below(3) > 0 { let at = s.ms(300, 1500); s.tap("UNDO", at, 60 * MS); }
            }
            "play" => { s.tap("PLAY", 0, 60 * MS); if s.c.below(3) > 0 { let at = s.ms(200, 3000); s.tap("PLAY", at, 60 * MS); } }
            "store" => {
                let gap = s.c.below(BETWEEN_TWO_HANDS_US);
                s.down("OCT-", 0);
                s.down("OCT+", gap);
                s.at_us = LONG_HOLD_MS * MS;
                s.let_go(vec!["OCT-".into(), "OCT+".into()]);
                let (at, which) = (s.at_us + s.c.below(1500 * MS) + 50 * MS, if s.c.below(2) == 0 { "OCT+" } else { "OCT-" });
                s.tap(which, at, 80 * MS);
            }
            _ => { let row = drawn(&self.rows, s.c).clone(); name = row.name.clone(); row_played(&mut s, &row); }
        }
        s.steps.sort_by_key(|step| step.at_us);
        Gesture { at_us, name, steps: s.steps }
    }

    pub fn names(&self) -> Vec<&str> { self.rows.iter().map(|r| r.0.name.as_str()).collect() }
}

fn beat(s: &mut Sheet, beats: u64) {
    let from = s.at_us;
    let grid = GRID[1 + s.c.below(3) as usize] * MS;
    let (hat, back, bass) = (1 + [6, 8, 9][s.c.below(3) as usize], 1 + [1, 2, 3][s.c.below(3) as usize], s.c.below(3) == 0);
    let mut played: Vec<(u64, String)> = vec![];
    for i in 0..beats * GRID[0] * MS / grid {
        let on_the_beat = i * grid % (GRID[0] * MS) == 0;
        let beat = i * grid / (GRID[0] * MS);
        if on_the_beat && s.c.below(8) > 0 { played.push((i * grid, "L1".into())); }
        if on_the_beat && beat % 2 == 1 { played.push((i * grid, format!("L{back}"))); }
        if s.c.below(3) > 0 { played.push((i * grid, format!("L{hat}"))); }
        if bass && !on_the_beat { played.push((i * grid, "U1".into())); }
    }
    for (at, key) in played { let late = s.c.below(12 * MS); let hold = (grid * 4 / 10).min(70 * MS); s.tap(&key, from + at + late, hold); }
    s.at_us = from + beats * GRID[0] * MS;
}

fn row_played(s: &mut Sheet, row: &Row) {
    let way = &row.ways[s.c.below(row.ways.len() as u64) as usize];
    let mut held: Vec<String> = vec![];
    for (i, part) in way.iter().enumerate() {
        let open: Vec<String> = part.controls.iter().filter(|control| !held.contains(control)).cloned().collect();
        if open.is_empty() { continue; }
        let one = open[s.c.below(open.len() as u64) as usize].clone();
        match part.verb {
            Verb::Hold => {
                for control in if part.all { open } else { vec![one] } { s.down(&control, s.at_us); held.push(control); s.at_us += s.c.below(BETWEEN_TWO_HANDS_US); }
                s.at_us += part.for_ms * MS + s.ms(10, 250);
            }
            Verb::Tap => { let hold = s.ms(40, 140); s.at_us = s.tap(&one, s.at_us, hold) + s.ms(40, 300); }
            Verb::Twice => { let (hold, gap) = (s.ms(40, 110), s.ms(60, 200)); s.tap(&one, s.at_us, hold); s.at_us = s.tap(&one, s.at_us + hold + gap, hold); }
            Verb::Use => for n in 0..1 + s.c.below(3) {
                if n > 0 { s.at_us += s.ms(30, 300); }
                let again = open[s.c.below(open.len() as u64) as usize].clone();
                s.use_it(if n == 0 { &one } else { &again });
            },
        }
        if i + 1 == way.len() { s.at_us += s.ms(10, 200); }
    }
    s.let_go(held);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "control\thold\tside\tjob\trange\tcurve\tdefault\tlight\tscreen\tafter\tway\nK1\t\tboth\tj\tr\tc\td\tl\ts\ta\tK1\nK1-K8\tpad held, or touched under FADER BANK\tS\tj\tr\tc\td\tl\ts\ta\thold the pad, then K1-K8; or hold FADER BANK, touch the pad, then K1-K8\nOCTAVE - and +\theld 1 s\tboth\tj\tr\tc\td\tl\ts\ta\thold OCTAVE - and + for 1 s\nhighest C\tGLOBE\tboth\tj\tr\tc\td\tl\ts\ta\thold GLOBE, then highest C\n";

    #[test]
    fn a_seed_always_gives_the_same_gestures_and_lets_everything_go() {
        let hands = Hands::new(Some(MAP), false).unwrap();
        let (one, again, other) = (hands.play(7, 60), hands.play(7, 60), hands.play(8, 60));
        assert_eq!(one, again);
        assert_ne!(one, other);
        for gesture in &one {
            let mut down: BTreeMap<String, i32> = BTreeMap::new();
            for (control, is_down) in gesture.steps.iter().filter_map(touched).filter(|(control, _)| lets_go(control)) { *down.entry(control).or_default() += if is_down { 1 } else { -1 }; }
            assert!(down.values().all(|n| *n == 0), "{gesture:?}");
            assert!(gesture.steps.windows(2).all(|w| w[0].at_us <= w[1].at_us));
        }
        assert!(flat(&one).windows(2).all(|w| w[0].at_us <= w[1].at_us) && one.len() > 30);
    }

    #[test]
    fn no_control_goes_down_twice_before_it_comes_up() {
        let hands = Hands::new(Some(MAP), true).unwrap();
        for seed in 0..20 {
            let mut down = std::collections::BTreeSet::new();
            for (control, is_down) in flat(&hands.play(seed, 90)).iter().filter_map(touched).filter(|(control, _)| key_of(control).is_some() || button_of(control).is_some()) {
                assert!(if is_down { down.insert(control.clone()) } else { down.remove(&control) }, "{control} in seed {seed}");
            }
        }
    }

    #[test]
    fn the_way_column_is_understood() {
        let count = |way: &str| ways_of(way).unwrap_or_else(|| panic!("{way}")).iter().map(|parts| parts.iter().map(|p| (p.verb, p.controls.len())).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(count("hold GLOBE, then K8, low A"), [[(Verb::Hold, 1), (Verb::Use, 2)]]);
        assert_eq!(count("hold GLOBE, then low G#, A#, then K1"), [[(Verb::Hold, 1), (Verb::Hold, 2), (Verb::Use, 1)]]);
        assert_eq!(count("BT, tap PARA, then K1-K8"), [[(Verb::Tap, 1), (Verb::Tap, 1), (Verb::Use, 8)]]);
        assert_eq!(count("hold the drum key 0.35 s, or hold FADER BANK and touch it, then K1 K2 K4-K8"), [vec![(Verb::Hold, 1), (Verb::Tap, 12), (Verb::Use, 7)], vec![(Verb::Hold, 12), (Verb::Use, 7)]]);
        assert_eq!(count("hold ARP, NOTE REPEAT, SCALE, CHORD, PATCH, FX, SEQ, KNOB BANK, then F1-F4"), [[(Verb::Hold, 8), (Verb::Use, 4)]]);
        assert_eq!(count("tap ARP twice; shortcut of ARP, K1"), [[(Verb::Twice, 1)]]);
        assert_eq!(count("hold KNOB BANK, then FADER BANK, then K4-K8, F4"), [[(Verb::Hold, 1), (Verb::Hold, 1), (Verb::Use, 6)]]);
        assert_eq!(count("hold SEQ, then upper and low keys"), [[(Verb::Hold, 1), (Verb::Use, 37)]]);
        for way in ["hold <, then touch", "tap or hold >", "tap OCTAVE -, +", "pad, playing / muted", "hold PATCH, then low C..A", "hold FX, then low black keys", "pitch wheel", "hold NOTE REPEAT, then K1 K3-K6", "hold NOTE REPEAT, then rate keys", "hold FADER BANK, then pad or drum key"] { assert!(ways_of(way).is_some(), "{way}"); }
        assert!(ways_of("shake the keyboard").is_none());
    }

    #[test]
    fn a_step_can_be_moved_to_another_control() {
        let step = |text: &str| Step { at_us: 5, words: words(text) };
        for (text, control, to, moved) in [("key 0 1", "L1", "L2", "key 1 1"), ("key 12 0", "U1", "U2", "key 13 0"), ("button 17 1", "REC", "PLAY", "button 16 1"), ("knob 3 -1", "K4", "K5", "knob 4 -1"), ("analog 2 800", "PAD3", "PAD4", "analog 3 800"), ("analog 16 9", "F1", "F2", "analog 17 9")] {
            assert_eq!(touched(&step(text)).unwrap().0, control);
            assert_eq!(moved_to(&step(text), to), step(moved));
        }
        assert!(touched(&step("velocity 9000")).is_none() && touched(&step("mc beats 120")).is_none());
    }
}
