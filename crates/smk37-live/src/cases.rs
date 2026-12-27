use crate::examine::Examination;
use crate::faults::{self, Fault};
use crate::flaws;
use crate::hear::{every, Around, Drum, Reach, Sound, KEPT_AROUND_MS, RATE};
use crate::judge::{asks_for_strikes, reach_in_words, Ears, Judge, Verdict};
use crate::keyboard::*;
use crate::midi::LINK;
use crate::partner::{Partner, Refusal};
use crate::{builds::Build, picture, wav};
use fm1_core::Bus;
use fm1_soc::{smk, Action};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const KNOWN_KEPT: usize = 12;
const LINES: u32 = 6;
const LINE: u32 = 32;
const DIAL: u32 = 26;
const PICTURES_EVERY_MS: u64 = 10;
const NOTED_OVER_MS: u64 = 500;
const PIXELS_ONE_SEES: usize = 12;
const START: u64 = 2000;
const JOINED: u64 = 3200;
const KNOBS: usize = 8;
const TAP_MS: u64 = 60;
const DIAL_SETTLES_MS: u64 = 200;
const QUIET_MS: u64 = 100;
const A_BAR_MS: u64 = 2100;
const STRIKE_ALONE_MS: u64 = 500;
const NOT_KNOWN: &str = "not known";
const TURNS_THE_SOUND: [&str; 5] = ["turn", "dial", "fader", "wheel", "mc"];
const SETUPS: [&str; 5] = ["S", "K", "M", "A", "S>M"];
const WAYS: [&str; 2] = ["cold", "strict"];
const CALM_MS: u64 = 600;
const SHOWN_WITHIN_MS: u64 = 150;
const LIGHT_SEEN_MS: u64 = 60;
const LIGHT_SETTLES_MS: u64 = 40;
const LIGHT_LOOK_MS: u64 = 10;
const CLICKS_SURELY_SEEN: i32 = 12;
const KINDS_OF_CHECKS: [&str; 5] = ["heard", "sent", "lit", "stored", "shown"];
const CLICK_USUALLY_MS: u64 = 30;
const KNOB_USUALLY_WITHIN: f32 = 1.05;
const HALF_A_TENTH: f32 = 0.05;
const CLICKS_OF_A_WRONG_KNOB: i32 = 24;
pub const BUTTONS: [(&str, u8); 18] = [
    ("KB", KNOB_BANK), ("FB", FADER_BANK), ("UNDO", BACK), ("OUT", OUT), ("OCT-", OCTAVE_DOWN), ("OCT+", OCTAVE_UP), ("ARP", ARP), ("REP", NOTE_REPEAT),
    ("SCALE", SCALE), ("CHORD", CHORD), ("GLOBE", GLOBE), ("BT", BT), ("PATCH", PATCH), ("PARA", PARA), ("FX", FX), ("SEQ", SEQ), ("PLAY", PLAY), ("REC", REC),
];

#[derive(Clone)]
pub struct Case { pub name: String, setups: Vec<String>, cold: bool, strict: bool, lines: Vec<String>, uses: HashSet<String> }

fn controls_of(w: &[String]) -> Vec<String> {
    let from = match w[0].as_str() {
        "tap" | "down" | "turn" | "dial" | "fader" | "wheel" => 1,
        "at" => 3,
        "during" if w.get(2).is_some_and(|x| x == "at") => 5,
        "during" => 3,
        "pedal" => return vec!["PEDAL".into()],
        _ => return vec![],
    };
    w.get(from).cloned().into_iter().collect()
}

fn dial_name_of(knob: usize) -> String { if knob < KNOBS { format!("K{}", knob + 1) } else { format!("F{}", knob - KNOBS + 1) } }

struct Caught;

struct Known { shown: u32, drums: Vec<Drum>, base: f32, examine: Option<&'static Examination>, battery: bool, bootloader: Option<&'static [u8]> }

struct Light { line: String, at: u64, until: Option<u64>, acted: u64 }

struct Look { at: u64, pads: [u32; 16], lamps: Vec<f32> }

struct Player<'a> {
    k: Keyboard,
    known: &'a Known,
    package: &'a [u8],
    strict: bool,
    jack: Vec<u8>,
    starts: Vec<u64>,
    began: HashMap<String, u64>,
    partner: Box<dyn Partner>,
    heard: Vec<Vec<u8>>,
    looks: Vec<Look>,
    recordings: HashMap<String, Vec<Sound>>,
    sides: HashMap<String, Sound>,
    line: usize,
    writes_before: usize,
    waiting: usize,
    plant: Option<Planted>,
    planted: HashSet<String>,
    fault: Option<Fault>,
    faults: Vec<Value>,
    flaws: Vec<Value>,
    prints: Vec<Value>,
    around: HashMap<String, Around>,
    calm_since: u64,
    strikes: Vec<Value>,
    as_it_stands: HashMap<(String, String), Drum>,
    turned: HashMap<String, bool>,
    held: Vec<String>,
    not_known: Vec<Problem>,
    pressed: HashMap<String, f32>,
    presses: usize,
    watched: HashMap<String, f32>,
    noted: Vec<(String, i32)>,
    picture: Option<Picture>,
    late: u64,
    dials: Vec<(u64, [i32; 12])>,
    lights: Vec<Light>,
    acted: u64,
    moved: u64,
    problems: Vec<Problem>,
}

struct NotHere(String);

#[derive(Clone, Copy, PartialEq)]
pub enum Planted { Still, All }

pub struct Problem { at: u64, text: String }

pub fn number(w: &str) -> f32 { w.parse().unwrap_or(f32::NAN) }

fn blocks(text: &str) -> Vec<Vec<String>> {
    text.split("\n\n").map(|b| b.lines().filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>()).filter(|b| !b.is_empty()).collect()
}

fn spread(lines: &[String], given: &HashMap<String, Vec<String>>) -> Vec<String> {
    let (mut out, mut at) = (vec![], 0);
    while at < lines.len() {
        let words: Vec<&str> = lines[at].split(' ').collect();
        match words[0] {
            "given" => out.extend(spread(&given[words[1]], given)),
            "repeat" | "each" => {
                let mut depth = 0;
                let end = at + lines[at..].iter().position(|l| {
                    depth += (l.starts_with("repeat ") || l.starts_with("each ")) as i32 - (l == "end") as i32;
                    depth == 0
                }).expect("end");
                let inside = &lines[at + 1..end];
                if words[0] == "repeat" { for _ in 0..number(words[1]) as usize { out.extend(spread(inside, given)); } }
                else { for one in &words[1..] { out.extend(spread(&inside.iter().map(|l| l.replace("EACH", one)).collect::<Vec<_>>(), given)); } }
                at = end;
            }
            _ => out.push(lines[at].clone()),
        }
        at += 1;
    }
    out
}

pub fn words(line: &str) -> Vec<String> {
    let (mut out, mut quoted, mut word) = (vec![], false, String::new());
    for c in line.chars() {
        match c {
            '"' => { quoted = !quoted; word.push(c); }
            ' ' if !quoted => out.push(std::mem::take(&mut word)),
            _ => word.push(c),
        }
    }
    out.push(word);
    out
}

fn dial_index(name: &str) -> usize { name[1..].parse::<usize>().unwrap() - 1 + if name.starts_with('F') { 8 } else { 0 } }

struct Picture { pixels: Vec<[u8; 3]>, moves: Vec<bool> }

impl Picture {
    fn changed(&self, now: &[[u8; 3]]) -> Vec<usize> { (0..now.len()).filter(|&i| !self.moves[i] && now[i] != self.pixels[i]).collect() }
}

fn place_of(pixels: &[usize]) -> String {
    let (x, y) = (|p: &usize| p % picture::SIDE, |p: &usize| p / picture::SIDE);
    let ends = |of: &dyn Fn(&usize) -> usize| (pixels.iter().map(of).min().unwrap_or(0), pixels.iter().map(of).max().unwrap_or(0));
    let ((left, right), (top, bottom)) = (ends(&x), ends(&y));
    if pixels.is_empty() { "nothing else changed".into() } else { format!("{} pixels changed, from {left},{top} to {right},{bottom}", pixels.len()) }
}

impl<'a> Player<'a> {
    fn pixels(&self) -> Vec<[u8; 3]> { picture::screen_rgb(&self.k).chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect() }

    fn note_picture(&mut self, over_ms: u64) {
        let first = self.pixels();
        let mut noted = Picture { moves: vec![false; first.len()], pixels: first };
        for _ in 0..over_ms / PICTURES_EVERY_MS {
            self.pass(PICTURES_EVERY_MS);
            let now = self.pixels();
            for i in noted.changed(&now) { noted.moves[i] = true; }
        }
        self.picture = Some(noted);
    }

    fn picture_line(&mut self, line: &str, w: &[String]) {
        let ms = |word: &str| w.iter().position(|x| x == word).and_then(|i| w.get(i + 1)).map(|n| number(n) as u64);
        if w[1] == "noted" { return self.note_picture(ms("over").unwrap_or(NOTED_OVER_MS)); }
        let Some(noted) = self.picture.take() else { return self.wrong(line, "no \"screen noted\" came before".into()) };
        let changes = w[1] == "changes";
        let until = self.now() + ms("within").unwrap_or(SHOWN_WITHIN_MS);
        let mut pixels = noted.changed(&self.pixels());
        while (pixels.len() >= PIXELS_ONE_SEES) != changes && self.now() < until {
            self.pass(PICTURES_EVERY_MS);
            pixels = noted.changed(&self.pixels());
        }
        self.picture = Some(noted);
        self.check(line, (pixels.len() >= PIXELS_ONE_SEES) == changes, place_of(&pixels));
    }

    fn new(known: &'a Known, package: &'a [u8], flash: &[u8], strict: bool, partners: &'a (dyn Fn() -> Box<dyn Partner> + Sync)) -> Result<Player<'a>, String> {
        Ok(Player { k: Keyboard::on(package, Some(flash), Setup { strict, radio: partners().by_radio(), examine: known.examine, battery: known.battery, bootloader: known.bootloader, ..Default::default() })?, known, package, strict, jack: vec![], starts: vec![], began: HashMap::new(), partner: partners(), heard: vec![],
            looks: vec![], recordings: HashMap::new(), sides: HashMap::new(), line: 0, writes_before: 0, waiting: 0, plant: None, planted: HashSet::new(), fault: None, faults: vec![], flaws: vec![], prints: vec![], around: HashMap::new(), calm_since: 0, strikes: vec![], as_it_stands: HashMap::new(), turned: HashMap::new(), held: vec![], not_known: vec![], pressed: HashMap::new(), presses: 0, watched: HashMap::new(), noted: vec![], picture: None, late: 0, dials: vec![], lights: vec![], acted: 0, moved: 0, problems: vec![] })
    }
    fn now(&self) -> u64 { self.k.microseconds() / 1000 }
    fn wrong(&mut self, line: &str, why: String) {
        let at = self.now();
        self.problems.push(Problem { at, text: format!("{line}: {why}") });
        if self.fault.is_some() && matches!(self.kind_of(line), "heard" | "sent") { std::panic::resume_unwind(Box::new(Caught)); }
    }
    fn kind_of(&self, line: &str) -> &'static str {
        match line.split(' ').next().unwrap_or("") {
            "radio" | "jack" | "usb" => "sent",
            "light" | "watch" | "pads" => "lit",
            "writes" => "stored",
            one if self.recordings.contains_key(one) => "heard",
            _ => "shown",
        }
    }
    fn lets_through(&self, control: &str, down: bool) -> Option<String> { self.fault.as_ref().map_or(Some(control.into()), |f| f.lets_through(control, down)) }
    fn with_fault(&mut self, case: &Case, fault: &Fault) -> Value {
        let told = crate::apart::in_a_copy_of_this_process(|| {
            (self.plant, self.fault) = (None, Some(fault.clone()));
            let before = self.problems.len();
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.play_on(case))).err().filter(|why| !why.is::<Caught>()).map(crate::reason);
            let by: Vec<Value> = self.problems[before..].iter().map(|p| json!({"kind": self.kind_of(&p.text), "line": p.text, "at_ms": p.at})).collect();
            json!({"by": by, "stopped": stopped}).to_string()
        });
        let told: Value = told.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())).unwrap_or_else(|why| json!({"by": [], "stopped": why}));
        json!({"fault": fault.text(), "caught": told["by"].as_array().is_some_and(|by| !by.is_empty()), "by": told["by"], "stopped": told["stopped"]})
    }
    fn plant_faults(&mut self, case: &Case) {
        let Some(which) = self.plant.filter(|_| self.partner.can_be_copied()) else { return };
        let inside = case.lines[self.line + 1..].iter().take_while(|l| l.starts_with("during "));
        let controls: Vec<String> = std::iter::once(&case.lines[self.line]).chain(inside).flat_map(|l| controls_of(&words(l))).filter(|c| case.uses.contains(c)).collect();
        for control in controls {
            if !self.planted.insert(control.clone()) { continue; }
            for fault in if which == Planted::All { Fault::all_of(&control) } else { Fault::still(&control) } { let done = self.with_fault(case, &fault); self.faults.push(done); }
        }
    }
    fn check(&mut self, line: &str, right: bool, why: String) { if !right { self.wrong(line, why); } }
    fn text(&mut self, at: u32, most: u32) -> String {
        (0..most).map(|i| self.k.m.soc.read8(at + i)).take_while(|b| *b != 0).map(|b| b as char).collect::<String>().trim().to_string()
    }
    fn screen(&mut self) -> String {
        let at = self.known.shown;
        let modes = at + LINES * LINE + 12 * DIAL + 12 * 12;
        let places: Vec<(u32, u32)> = (0..LINES).map(|i| (at + i * LINE, LINE)).chain((0..4).map(|i| (modes + i * 12, 12))).collect();
        places.into_iter().map(|(at, most)| self.text(at, most)).collect::<Vec<_>>().join("\n")
    }
    fn dial_at(&self, i: usize) -> u32 { self.known.shown + LINES * LINE + i as u32 * DIAL }
    fn dial_name(&mut self, i: usize) -> String { let at = self.dial_at(i); self.text(at, 12) }
    fn dial_text(&mut self, i: usize) -> String { let at = self.dial_at(i) + 12; self.text(at, 12) }
    fn dial_value(&mut self, i: usize) -> i32 {
        let at = self.dial_at(i) + 24;
        i16::from_le_bytes([self.k.m.soc.read8(at), self.k.m.soc.read8(at + 1)]) as i32
    }

    fn pass(&mut self, ms: u64) {
        for _ in 0..ms {
            self.k.wait(1);
            let at = self.now();
            for (at_us, byte) in std::mem::take(&mut self.k.jack_heard) {
                if matches!(byte, 0xFA | 0xFB) { self.starts.push(at_us / 1000); }
                self.jack.push(byte);
            }
            for h in std::mem::take(&mut self.k.heard) {
                if h.bytes.starts_with(&LINK) { self.partner.hear(&mut self.k, &h.bytes); } else { self.partner.note(&mut self.k, &h.bytes); self.heard.push(h.bytes); }
            }
            let by_radio = self.partner.step(&mut self.k, at);
            self.heard.extend(by_radio);
            if at % 10 == 0 {
                let lamps = if at % 40 == 0 { self.k.m.soc.periph.smk.led_take().to_vec() } else { self.looks.last().map(|l| l.lamps.clone()).unwrap_or(vec![0.0; 19]) };
                self.looks.push(Look { at, pads: self.k.pads(), lamps });
                let values = std::array::from_fn(|i| self.dial_value(i));
                self.dials.push((at, values));
            }
        }
    }
    fn touch(&mut self, what: &str, down: bool, strength: f32) {
        self.acted = self.now();
        self.moved = self.acted;
        self.calm_since = self.acted;
        self.held.retain(|h| h != what);
        if down { self.held.push(what.into()); }
        self.presses += (down && !what.starts_with(['L', 'U']) || down && what == "UNDO") as usize;
        let Some(what) = self.lets_through(what, down) else { return };
        let what = what.as_str();
        if let Some((_, id)) = BUTTONS.iter().find(|b| b.0 == what) {
            self.k.act(Action::Key { id: smk::BTN0 + id, down });
        } else if let Some(pad) = what.strip_prefix("PAD") {
            self.k.act(Action::Adc { ch: number(pad) as u8 - 1, value: if down { 800 } else { 0 } });
        } else {
            let key = number(&what[1..]) as u8 - 1 + if what.starts_with('U') { 12 } else { 0 };
            if down { self.k.act(Action::Vel { us: (8000.0 * 100.0 / strength) as u32 }); }
            self.k.act(Action::Key { id: key, down });
        }
    }
    fn tap(&mut self, w: &[String]) {
        let (ms, strength) = tap_shape(w);
        self.touch(&w[0], true, strength);
        self.pass(ms);
        self.touch(&w[0], false, strength);
    }
    fn in_a_copy(&mut self, play: impl FnOnce(&mut Self)) -> Vec<i16> {
        let from = self.k.m.soc.periph.audio.len() & !1;
        let heard = crate::apart::in_a_copy_of_this_process(|| {
            play(self);
            self.k.m.soc.periph.audio.iter().skip(from).map(i16::to_string).collect::<Vec<_>>().join(" ")
        });
        heard.unwrap_or_default().split(' ').filter_map(|v| v.parse().ok()).collect()
    }
    fn sound_going_on(&mut self) -> Vec<i16> {
        let ms = KEPT_AROUND_MS as u64 + 2;
        if self.partner.can_be_copied() { return self.in_a_copy(|p| p.pass(ms)); }
        let from = self.k.m.soc.periph.audio.len() & !1;
        self.pass(ms);
        self.k.m.soc.periph.audio[from..].to_vec()
    }
    fn quiet_for(&mut self, ms: u64, within: u64) -> bool {
        let mut quiet = 0;
        (0..within / QUIET_MS).any(|_| {
            let from = self.k.m.soc.periph.audio.len() & !1;
            self.pass(QUIET_MS);
            quiet = if Sound::stereo(&self.k.m.soc.periph.audio[from..]).silent() { quiet + QUIET_MS } else { 0 };
            quiet >= ms
        })
    }
    fn strike_alone(&mut self, key: &str) -> Option<Sound> {
        if !self.partner.can_be_copied() { return None; }
        let frames = (STRIKE_ALONE_MS as f32 * RATE / 1000.0) as usize;
        let heard = self.in_a_copy(|p| {
            p.fault = None;
            for what in std::mem::take(&mut p.held) { p.touch(&what, false, 100.0); p.pass(40); }
            let quiet = p.quiet_for(A_BAR_MS, A_BAR_MS + 300) || { p.tap(&["PLAY".into()]); p.quiet_for(500, 5000) };
            if !quiet { p.k.m.soc.periph.audio.clear(); return; }
            p.touch(key, true, 100.0);
            p.pass(TAP_MS);
            p.touch(key, false, 100.0);
            p.pass(STRIKE_ALONE_MS - TAP_MS + 2);
        });
        (heard.len() >= 2 * frames).then(|| Sound::stereo(&heard[heard.len() - 2 * frames..]))
    }
    fn listen(&mut self, name: &str, ms: u64, during: &[Vec<String>], for_strikes: bool, turned: Option<&[String]>) {
        let calm_before = self.now() >= self.calm_since + CALM_MS;
        let (mut list, mut end) = (vec![], 0u64);
        for d in during {
            let (at, w) = if d[2] == "at" { (number(&d[3]) as u64, &d[5..]) } else { (end, &d[3..]) };
            let (hold, strength) = tap_shape(w);
            if list.is_empty() { self.pressed.insert(name.into(), at as f32 + 0.8 * 1000.0 / strength); }
            list.push((at, w[0].clone(), true, strength));
            list.push((at + hold, w[0].clone(), false, strength));
            end = at + hold;
        }
        list.sort_by_key(|l| l.0);
        let start = self.now();
        self.began.insert(name.into(), start);
        let from = self.k.m.soc.periph.audio.len();
        let mut at = 0;
        for (when, what, down, strength) in list {
            if when > at { self.pass(when - at); at = when; }
            self.touch(&what, down, strength);
        }
        self.pass(ms.saturating_sub(at));
        let (before, heard) = self.k.m.soc.periph.audio.split_at(from & !1);
        let sound = Sound::after(before, heard);
        self.sides.insert(name.into(), Sound::side(heard));
        if self.fault.is_none() {
            let number = self.recordings.get(name).map_or(0, Vec::len);
            self.prints.push(json!({"recording": name, "number": number, "print": crate::prints::print(&Sound::stereo(heard), &self.sides[name])}));
            let starts = Sound::stereo(heard).louder_starts();
            let began = self.began[name];
            self.flaws.extend(flaws::found_in(heard, &starts).into_iter().map(|f| json!({"kind": f.kind, "recording": name, "began_ms": began, "at_ms": f.at_ms, "what": f.text})));
        }
        let to = self.k.m.soc.periph.audio.len();
        self.recordings.entry(name.into()).or_default().push(sound);
        if for_strikes {
            let after = self.sound_going_on();
            let (before, heard) = self.k.m.soc.periph.audio[..to].split_at(from & !1);
            self.around.insert(name.into(), Around::new(before, heard, &after, during.is_empty(), calm_before));
            self.turned.insert(name.into(), turned.is_some());
            for key in turned.unwrap_or_default() {
                let known = &self.known.drums[number(&key[1..]) as usize - 1];
                match self.strike_alone(key) {
                    Some(alone) => { self.as_it_stands.insert((name.into(), key.clone()), Drum::as_it_stands(alone, known)); }
                    None => { self.as_it_stands.remove(&(name.into(), key.clone())); }
                }
            }
        }
    }
    fn once_shown(&mut self, right: impl Fn(&mut Self) -> bool) -> bool {
        loop {
            if right(self) { return true; }
            if self.now() >= self.moved + SHOWN_WITHIN_MS { return false; }
            self.pass(10);
        }
    }
    fn turn(&mut self, knob: usize, clicks: i32, over: u64) {
        for _ in 0..clicks.unsigned_abs() {
            if let Some(knob) = self.lets_through(&dial_name_of(knob), true).map(|name| dial_index(&name)) { self.k.act(Action::Enc { enc: knob as u8, clicks: clicks.signum() }); }
            self.moved = self.now();
            self.calm_since = self.moved;
            self.pass((over / clicks.unsigned_abs() as u64).max(8));
        }
        while (0..KNOBS).any(|enc| self.k.m.soc.periph.knob_turns(enc)) { self.pass(1); self.moved = self.now(); self.calm_since = self.moved; }
    }
    fn dial(&mut self, line: &str, knob: usize, target: &str) {
        let name = dial_name_of(knob);
        if self.lets_through(&name, true) != Some(name) {
            let away = number(target) * 10.0 - self.dial_value(knob) as f32;
            return self.turn(knob, if away < 0.0 { -CLICKS_OF_A_WRONG_KNOB } else { CLICKS_OF_A_WRONG_KNOB }, 400);
        }
        let start = self.now();
        let mut way = 1;
        while self.now() < start + 10_000 {
            if let Some(text) = target.strip_prefix('"') {
                let shown = self.dial_text(knob);
                if shown == text.trim_end_matches('"') { self.pass(DIAL_SETTLES_MS); if self.dial_text(knob) == shown { return; } continue; }
                self.turn(knob, way, 150);
                if self.dial_text(knob) == shown { self.turn(knob, 4 * way, 600); if self.dial_text(knob) == shown { way = -way; } }
            } else {
                let away = number(target) * 10.0 - self.dial_value(knob) as f32;
                if away.abs() <= 10.0 { self.pass(DIAL_SETTLES_MS); if (number(target) * 10.0 - self.dial_value(knob) as f32).abs() <= 10.0 { return; } continue; }
                let far = away.abs() > 80.0;
                self.turn(knob, away.signum() as i32, if far { 25 } else { 100 });
            }
        }
        let (value, text) = (self.dial_value(knob), self.dial_text(knob));
        self.wrong(line, format!("reached only {} \"{text}\"", value as f32 / 10.0));
    }

    fn heard_drum(&self, name: &str, key: &str) -> (&Drum, bool) {
        let now = self.as_it_stands.get(&(name.into(), key.into()));
        (now.unwrap_or(&self.known.drums[number(&key[1..]) as usize - 1]), now.is_some() || !self.turned[name])
    }
    fn strikes_judged(&self, w: &[String]) -> [Verdict; 2] {
        let last = self.recordings[&w[0]].last().cloned().unwrap_or_default();
        let judge = Judge { around: &self.around[&w[0]], last: &last, drum: &|key| self.heard_drum(&w[0], key) };
        [true, false].map(|certain| judge.judge_strikes(w, certain))
    }
    fn judge(&mut self, line: &str, w: &[String]) {
        if asks_for_strikes(w) && self.recordings.get(&w[0]).and_then(|r| r.last()).is_some_and(|s| !s.silent()) {
            let [surely, perhaps] = self.strikes_judged(w);
            if surely.right != perhaps.right {
                let at = self.now();
                self.strikes.push(json!({"line": line, "judged": NOT_KNOWN, "right": null, "also_heard_at": []}));
                return self.not_known.push(Problem { at, text: format!("{line}: not known: by what is surely it: {}; with what may be it: {}", surely.why, perhaps.why) });
            }
            let Verdict { right, why, reach, also } = surely;
            if let Some(reach) = reach { self.strikes.push(json!({"line": line, "judged": reach_in_words(reach), "right": right, "also_heard_at": also})); }
            return self.check(line, right, why);
        }
        let (right, why) = Ears { recordings: &self.recordings, sides: &self.sides, pressed: &self.pressed, base: self.known.base }.judged(w);
        self.check(line, right, why);
    }

    fn jack_notes(&self) -> Vec<[u8; 3]> {
        let clean: Vec<u8> = self.jack.iter().cloned().filter(|b| *b < 0xF8).collect();
        (0..clean.len().saturating_sub(2)).filter(|&i| (0x80..0xA0).contains(&clean[i])).map(|i| [clean[i], clean[i + 1], clean[i + 2]]).collect()
    }
    fn port(&mut self, line: &str, w: &[String]) {
        if matches!((w[0].as_str(), w[1].as_str()), ("radio", "plays" | "releases" | "turns") | ("jack", "plays" | "ends")) { self.once_shown(|p| p.at_the_port(w).0); }
        let (right, why) = self.at_the_port(w);
        self.check(line, right, why);
    }
    fn at_the_port(&self, w: &[String]) -> (bool, String) {
        let one = |i: usize| w.get(i).map(|x| number(x) as u32).unwrap_or(0);
        let notes = self.jack_notes();
        let count = |b: u8| self.jack.iter().filter(|x| **x == b).count();
        let starts = |ch: u32, note: u32, on: bool| notes.iter().filter(|n| (n[0] & 15) as u32 + 1 == ch && n[1] as u32 == note && (n[0] >= 0x90 && n[2] > 0) == on).count();
        let sent = |ch: u32, kind: u8| -> Vec<&Vec<u8>> { self.heard.iter().filter(|m| m.len() == 3 && (m[0] & 15) as u32 + 1 == ch && m[0] & 0xF0 == kind).collect() };
        match (w[0].as_str(), w[1].as_str()) {
            ("jack", "silent") => (self.jack.is_empty(), format!("{:02X?}", &self.jack[..self.jack.len().min(12)])),
            ("jack", "starts") if w.get(2).map_or(false, |x| x == "with") => {
                let kicks = self.around.get(&w[3]).map(|a| Judge { around: a, last: &Sound::default(), drum: &|key| self.heard_drum(&w[3], key) }.kicks()).unwrap_or_default();
                let began = self.began.get(&w[3]).cloned().unwrap_or(0) as f32;
                let starts: Vec<f32> = self.starts.iter().map(|s| *s as f32 - began).collect();
                (starts.iter().any(|s| kicks.iter().any(|k| (s - k).abs() <= 15.0)), format!("starts at {starts:.0?}, kick at {kicks:.0?}"))
            }
            ("jack", "starts") if w.get(2).map_or(false, |x| x == "at") => {
                let away: Vec<i64> = self.starts.iter().map(|s| *s as i64 - self.partner.top() as i64).collect();
                (away.iter().any(|a| a.abs() <= 15), format!("starts {away:?} ms from the top"))
            }
            ("jack", "starts") if w.len() > 2 => (self.starts.len() == one(2) as usize, format!("{} starts", self.starts.len())),
            ("jack", "starts") => (count(0xFA) + count(0xFB) > 0, "no start".into()),
            ("jack", "stops") => (count(0xFC) > 0, "no stop".into()),
            ("jack", "notes") => (notes.is_empty(), format!("{notes:02X?}")),
            ("jack", "clocks") => { let n = count(0xF8) as i32; ((n - one(2) as i32).abs() <= if one(2) == 0 { 0 } else { 2 }, format!("{n} clocks")) }
            ("jack", verb @ ("plays" | "ends")) => ((3..w.len()).all(|i| starts(one(2), one(i), verb == "plays") > 0), format!("{notes:02X?}")),
            ("jack", "counts") => (starts(one(2), one(3), true) == one(4) as usize, format!("{notes:02X?}")),
            ("usb", "silent") => { let loud: Vec<_> = self.heard.iter().filter(|m| m[0] < 0xF0).collect(); (loud.is_empty(), format!("{loud:02X?}")) }
            ("radio", "silent") => { let any: Vec<_> = self.heard.iter().filter(|m| m[0] < 0xF0 && (m[0] & 15) as u32 + 1 == one(3)).collect(); (any.is_empty(), format!("{any:02X?}")) }
            ("radio", "plays") => { let on = sent(one(2), 0x90); (if w[3] == "any" { !on.is_empty() } else { (3..w.len()).all(|i| on.iter().any(|m| m[1] as u32 == one(i) && m[2] > 0)) }, format!("{on:02X?}")) }
            ("radio", "releases") => { let off: Vec<&Vec<u8>> = sent(one(2), 0x80).into_iter().chain(sent(one(2), 0x90).into_iter().filter(|m| m[2] == 0)).collect(); ((3..w.len()).all(|i| off.iter().any(|m| m[1] as u32 == one(i))), format!("{off:02X?}")) }
            ("radio", "turns") => { let cc = sent(one(2), 0xB0); ((3..w.len()).all(|i| cc.iter().any(|m| m[1] as u32 == one(i))), format!("{cc:02X?}")) }
            ("radio", _) => (!sent(one(2), 0xB0).is_empty() || !sent(one(2), 0xE0).is_empty(), "nothing".into()),
            _ => (false, "the runner does not know this line".into()),
        }
    }
    fn usb_gets(&mut self, w: &[String]) {
        match w[2].as_str() {
            "clock" => {
                let (gap, end) = (60000.0 / number(&w[3]) / 24.0, number(&w[5]));
                let mut at = 0.0;
                while at < end { self.k.send(&[0xF8]); let next = at + gap; self.pass(next as u64 - at as u64); at = next; }
            }
            "program" => { for ch in 0..16 { self.k.send(&[0xC0 | ch, number(&w[3]) as u8]); } self.pass(100); }
            _ => for ch in 0..16 { for cc in 0..120 { self.k.send(&[0xB0 | ch, cc, 99]); self.pass(1); } },
        }
    }
    fn mc(&mut self, line: &str, w: &[String]) {
        let at = self.now();
        match self.partner.line(&mut self.k, at, w) {
            Ok(ms) => self.pass(ms),
            Err(Refusal::Wrong(why)) => self.wrong(line, why),
            Err(Refusal::NotHere(why)) => std::panic::panic_any(NotHere(format!("{line}: {why}"))),
        }
    }

    fn knob(&mut self, line: &str, w: &[String]) {
        let i = dial_index(&w[1]);
        let plain = |s: &str| s.trim_matches('"').to_string();
        match w[2].as_str() {
            "named" => { let right = self.once_shown(|p| p.dial_name(i) == plain(&w[3])); let name = self.dial_name(i); self.check(line, right, format!("it says {name}")); }
            "shows" => { let right = self.once_shown(|p| p.dial_text(i) == plain(&w[3])); let text = self.dial_text(i); self.check(line, right, format!("it says {text}")); }
            "is" if w[3] == "still" || w[3] == "moving" => {
                let now = self.now();
                let seen: Vec<i32> = self.dials.iter().filter(|d| d.0 + 2000 > now).map(|d| d.1[i]).collect();
                let moved = seen.iter().max().unwrap_or(&0) - seen.iter().min().unwrap_or(&0);
                self.check(line, (moved > 20) == (w[3] == "moving"), format!("moved {} in the last 2 s", moved as f32 / 10.0));
            }
            "is" => { let within = if w.get(4).is_some_and(|x| x == "within") { number(&w[5]) + HALF_A_TENTH } else { KNOB_USUALLY_WITHIN }; let right = self.once_shown(|p| (p.dial_value(i) as f32 / 10.0 - number(&w[3])).abs() <= within); let v = self.dial_value(i) as f32 / 10.0; self.check(line, right, format!("it is {v}")); }
            _ => {
                self.turn(i, -160, 160 * 8);
                self.pass(200);
                let read = |p: &mut Self| { let t = p.dial_text(i); if w[4].starts_with('"') || !t.is_empty() && number(&t).is_nan() { t } else { format!("{}", p.dial_value(i) / 10) } };
                let mut seen = vec![read(self)];
                for _ in 0..200 { self.turn(i, 1, 120); let v = read(self); if seen.last() != Some(&v) { seen.push(v); } }
                let wanted: Vec<String> = w[4..].iter().map(|x| plain(x)).collect();
                self.check(line, seen == wanted, format!("it went through {seen:?}"));
            }
        }
    }
    fn light(&mut self, light: &Light) {
        let (line, w) = (&light.line, words(&light.line));
        let (from, to) = match light.until {
            Some(until) => (light.at, until.max(light.at + LIGHT_SEEN_MS).min(light.at + 900)),
            None => (light.at.saturating_sub(LIGHT_SEEN_MS).max(light.acted + LIGHT_SETTLES_MS), light.at),
        };
        let lamps_from = if light.until.is_some() { from + 40 } else { from };
        let wanted = w[2].as_str();
        let pads: Vec<usize> = if let Some((a, b)) = w[1].split_once("..") { (number(&a[3..]) as usize - 1..number(&b[3..]) as usize).collect() } else if w[1].starts_with("PAD") { vec![number(&w[1][3..]) as usize - 1] } else { vec![] };
        let seen = |from: u64| self.looks.iter().filter(move |l| l.at >= from && l.at <= to);
        let mut wrong = vec![];
        if pads.is_empty() {
            let id = BUTTONS.iter().find(|b| b.0 == w[1]).unwrap().1 as usize;
            let most = seen(lamps_from).map(|l| l.lamps[id]).fold(0.0, f32::max);
            let least = seen(lamps_from).map(|l| l.lamps[id]).fold(1.0, f32::min);
            let right = match wanted {
                "off" | "dark" => most < 0.02,
                "faint" => (0.02..0.34).contains(&most),
                "blinking" => to - from < 700 || most > 0.02 && least < most / 2.0,
                _ => most >= 0.34,
            };
            if !right { wrong.push(format!("between {least:.2} and {most:.2}")); }
        }
        for pad in pads {
            let now: Vec<u32> = seen(from).map(|l| l.pads[pad]).collect();
            let peak = now.iter().map(|c| strongest(*c)).max().unwrap_or(0);
            let long = to - from >= 700;
            let settled: Vec<&str> = seen(if long { from + 100 } else { from }).map(|l| hue(l.pads[pad])).collect();
            let mut shown: Vec<&str> = settled.clone();
            shown.sort();
            shown.dedup();
            shown.retain(|h| settled.iter().filter(|s| *s == h).count() * 5 >= settled.len());
            let last = seen(from.saturating_sub(500)).map(|l| hue(l.pads[pad])).filter(|h| *h != "dark").last().unwrap_or("dark");
            let only = |wanted: &[&str]| shown.len() == wanted.len() && wanted.iter().all(|h| shown.contains(h));
            let parts: Vec<&str> = wanted.split('-').collect();
            let right = match parts[..] {
                ["dark"] => only(&["dark"]),
                [name] => if long { only(&[name]) } else { last == name },
                [name, "faint"] => (if long { only(&[name]) } else { last == name }) && peak <= 17,
                [name, "blink"] => if long { only(&[name, "dark"]) } else { last == name },
                [is, becomes, "blink"] => if long { only(&[is, becomes]) } else { last == is || last == becomes },
                _ => false,
            };
            if !right { wrong.push(format!("pad {}: {shown:?}, last {last}, at most {peak}", pad + 1)); }
        }
        if !wrong.is_empty() { self.problems.push(Problem { at: from, text: format!("{line}: {}", wrong.join("; ")) }); }
    }

    fn watch(&mut self, line: &str, w: &[String]) {
        let pad = number(&w[1][3..]) as usize - 1;
        let from = self.now();
        self.pass(number(&w[2]) as u64);
        let seen: Vec<(u64, f32)> = self.looks.iter().filter(|l| l.at > from).map(|l| (l.at - from, strongest(l.pads[pad]) as f32)).collect();
        let most = seen.iter().map(|s| s.1).fold(0.0, f32::max);
        let least = seen.iter().map(|s| s.1).fold(255.0, f32::min);
        let mean = seen.iter().map(|s| s.1).sum::<f32>() / seen.len().max(1) as f32;
        let before = self.watched.insert(w[1].clone(), mean);
        let mut peaks = vec![];
        let (mut low, mut armed) = (255.0f32, true);
        let step = (most - least) * 0.4;
        for (at, now) in &seen {
            low = low.min(*now);
            if armed && *now > low + step { peaks.push(*at as f32); armed = false; }
            if !armed && *now < most - step { armed = true; low = *now; }
        }
        let plain = least >= 19.0;
        let right = match w[3].as_str() {
            "steady" => most > 5.0 && most - least <= 1.0,
            "dimmer" => least >= 9.0 && before.map_or(false, |b| mean < b * 0.92),
            "peaks" => plain && most > least * 1.3 && every(&peaks, number(&w[4]) as usize, number(&w[6])),
            _ => plain,
        };
        self.check(line, right, format!("between {least} and {most}, {mean:.0} on average, before {before:?}, peaks at {peaks:.0?}"));
    }

    fn begin(&mut self, case: &Case, setup: &str) {
        for line in &case.lines { if let Some(rest) = line.strip_prefix("preset ") { let w = words(rest); self.k.act(Action::Adc { ch: smk::ANALOG_FADER0 + number(&w[1][1..]) as u8 - 1, value: number(&w[2]) as u16 }); } }
        let linked = matches!(setup, "M" | "A");
        if linked { self.partner.join(); }
        if !case.cold { self.pass(START + if linked { JOINED } else { 0 }); }
    }

    fn play(&mut self, case: &Case) {
        self.late = self.k.starved();
        self.play_on(case);
    }
    fn play_on(&mut self, case: &Case) {
        while self.line < case.lines.len() {
            self.plant_faults(case);
            let line = case.lines[self.line].clone();
            let w = words(&line);
            self.line += 1;
            match w[0].as_str() {
                "preset" => {}
                "wait" => self.pass(number(&w[1]) as u64),
                "beats" => self.pass((number(&w[1]) * 500.0) as u64),
                "tap" => self.tap(&w[1..]),
                "at" => { let gap = 500 - (self.now() % 500); self.pass(gap); self.tap(&w[3..]); }
                "down" => self.touch(&w[1], true, 100.0),
                "up" => { self.touch(&w[1], false, 100.0); self.pass(10); }
                "pedal" if self.lets_through("PEDAL", true).is_none() => self.pass(50),
                "pedal" => { self.k.act(Action::Adc { ch: smk::ANALOG_PEDAL, value: if w[1] == "down" { smk::PEDAL_DOWN } else { smk::PEDAL_REST } }); self.calm_since = self.now(); self.pass(50); }
                "wheel" if self.lets_through(&w[1], true).is_none() => self.pass(200),
                "wheel" => {
                    let wheel = self.lets_through(&w[1], true).unwrap_or_default();
                    let (ch, rest, top, bottom) = if wheel == "PITCH" { (smk::ANALOG_PITCH, smk::PITCH_REST, smk::PITCH_TOP, smk::PITCH_BOTTOM) } else { (smk::ANALOG_MOD, smk::MOD_REST, smk::MOD_TOP, smk::MOD_REST) };
                    self.k.act(Action::Adc { ch, value: match w[2].as_str() { "top" => top, "bottom" => bottom, _ => rest } });
                    self.calm_since = self.now();
                    self.pass(200);
                }
                "turn" => { let (clicks, over) = turn_shape(&w); self.turn(dial_index(&w[1]), clicks, over); }
                "dial" => self.dial(&line, dial_index(&w[1]), &w[2]),
                "fader" if self.lets_through(&w[1], true).is_none() => self.pass(200),
                "fader" => {
                    let fader = self.lets_through(&w[1], true).unwrap_or_default();
                    let ch = smk::ANALOG_FADER0 + number(&fader[1..]) as u8 - 1;
                    let (from, to) = (self.k.m.soc.periph.smk.analog(ch) as i32, number(&w[2]) as i32);
                    for i in 1..=20 { self.k.act(Action::Adc { ch, value: (from + (to - from) * i / 20) as u16 }); self.calm_since = self.now(); self.pass(8); }
                    self.pass(40);
                }
                "fill" => for pad in 1..=16 { let name = format!("PAD{pad}"); self.touch(&name, true, 100.0); self.pass(60); self.touch(&name, false, 100.0); self.tap(&["L7".into()]); self.pass(440); if pad == 16 { self.tap(&["REC".into()]); self.pass(200); } },
                "listen" => {
                    let mut during = vec![];
                    while self.line < case.lines.len() && case.lines[self.line].starts_with("during ") { during.push(words(&case.lines[self.line])); self.line += 1; }
                    let for_strikes = case.lines[self.line..].iter().map(|l| words(l)).any(|l| l[0] == w[1] && asks_for_strikes(&l) || l[0] == "jack" && l.get(2).is_some_and(|x| x == "with") && l.get(3) == w.get(1));
                    let turned = case.lines[..self.line].iter().any(|l| TURNS_THE_SOUND.contains(&words(l)[0].as_str()));
                    let low_keys_are_drums = !case.lines[..self.line].iter().any(|l| l.contains(" OUT") || l.contains(" GLOBE") || l.starts_with("down ") && BUTTONS.iter().any(|b| l[5..].trim() == b.0) && at_is_held(&case.lines[..self.line], l));
                    let drums = if low_keys_are_drums { drums_asked_for(&case.lines[self.line..], &w[1]) } else { vec![] };
                    self.listen(&w[1], number(&w[2]) as u64, &during, for_strikes, turned.then_some(&drums[..]));
                }
                "clear" if w.len() > 1 => self.writes_before = self.k.writes.len(),
                "clear" => { self.jack.clear(); self.starts.clear(); self.heard.clear(); }
                "count" => self.presses = 0,
                "presses" => { let n = self.presses; self.check(&line, n == number(&w[2]) as usize, format!("{n} presses")); }
                "power" => {
                    let flash = self.k.flash();
                    let radio = self.partner.by_radio();
                    self.k = Keyboard::on(self.package, Some(&flash), Setup { strict: self.strict, radio, examine: self.known.examine, battery: self.known.battery, bootloader: self.known.bootloader, ..Default::default() }).expect("the same package started before");
                    self.writes_before = 0;
                    self.partner.keyboard_restarts();
                    self.looks.clear();
                    self.dials.clear();
                    self.pass(START);
                }
                "watch" => self.watch(&line, &w),
                "light" => { let now = self.now(); self.lights.push(Light { line, at: now, until: None, acted: self.acted }); self.waiting += 1; }
                "screen" if matches!(w[1].as_str(), "noted" | "changes" | "as") => self.picture_line(&line, &w),
                "screen" => { let right = self.once_shown(|p| p.screen().contains(w[2].trim_matches('"')) == (w[1] == "has")); let screen = self.screen(); self.check(&line, right, format!("it says {screen:?}")); }
                "knob" => self.knob(&line, &w),
                "knobs" if w[1] == "noted" => self.noted = (0..12).map(|i| (self.dial_text(i), self.dial_value(i))).collect(),
                "knobs" => {
                    let (from, to) = w[1].split_once('-').unwrap_or((&w[1], &w[1]));
                    let changed = |p: &mut Self| (dial_index(from)..=dial_index(to)).filter_map(|i| { let (was, is) = (p.noted.get(i).cloned().unwrap_or_default(), (p.dial_text(i), p.dial_value(i))); (was != is).then(|| format!("{} {:?} {} was {:?} {}", p.dial_name(i), is.0, is.1 as f32 / 10.0, was.0, was.1 as f32 / 10.0)) }).collect::<Vec<_>>();
                    let right = self.once_shown(|p| changed(p).is_empty());
                    let why = changed(self).join("; ");
                    self.check(&line, right, why);
                }
                "writes" => {
                    let done = &self.k.writes[self.writes_before.min(self.k.writes.len())..];
                    let sectors: Vec<usize> = done.iter().filter_map(|d| d.sector).collect();
                    let right = if w[1] == "none" { done.is_empty() } else { sectors.len() <= number(&w[3]) as usize && !sectors.is_empty() };
                    let why = format!("{} flash operations, sectors {sectors:x?}", done.len());
                    self.check(&line, right, why);
                }
                "audio" => { let late = self.k.starved() - self.late; self.check(&line, late == 0, format!("{late} blocks late")); }
                "usb" if w[1] == "gets" => self.usb_gets(&w),
                "jack" | "usb" | "radio" => self.port(&line, &w),
                "mc" => { self.calm_since = self.now(); self.mc(&line, &w) }
                _ => self.judge(&line, &w),
            }
            let now = self.now();
            let first_waiting = self.lights.len() - self.waiting;
            if self.waiting > 0 && now > self.lights[first_waiting].at {
                let rests = matches!(w[0].as_str(), "wait" | "beats" | "listen" | "watch");
                for l in &mut self.lights[first_waiting..] { if rests || l.at < l.acted + LIGHT_SETTLES_MS + LIGHT_LOOK_MS { l.until = Some(now); } }
                self.waiting = 0;
            }
        }
        if self.waiting > 0 {
            self.pass(900);
            let (now, first_waiting) = (self.now(), self.lights.len() - self.waiting);
            for l in &mut self.lights[first_waiting..] { l.until = Some(now); }
        }
        let brightest = self.looks.iter().flat_map(|l| l.pads).map(strongest).max().unwrap_or(0);
        self.check("pads stay at 48 or below", brightest <= 48, format!("{brightest} at most"));
        for light in std::mem::take(&mut self.lights) { self.light(&light); }
    }
}

fn strongest(c: u32) -> u32 { (c >> 16 & 255).max(c >> 8 & 255).max(c & 255) }

fn hue(c: u32) -> &'static str {
    let most = strongest(c);
    if most < 6 { return "dark"; }
    let share = |shift: u32| (c >> shift & 255) as f32 / most as f32;
    let (r, g, b) = (share(16), share(8), share(0));
    if r > 0.5 && g > 0.5 && b > 0.5 { "white" }
    else if b >= 1.0 { if g > 0.5 { "cyan" } else if r > 0.7 { "magenta" } else if r > 0.25 { "violet" } else { "blue" } }
    else if r >= 1.0 { if b > 0.4 { "magenta" } else if g > 0.4 { "yellow" } else { "red" } }
    else if b > 0.5 { "cyan" } else if r > 0.5 { "yellow" } else { "green" }
}

fn at_is_held(before: &[String], down: &str) -> bool {
    let up = down.replacen("down", "up", 1);
    before.iter().rposition(|l| l == down) > before.iter().rposition(|l| *l == up)
}

pub fn drums_asked_for(lines: &[String], name: &str) -> Vec<String> {
    let mut keys: Vec<String> = lines.iter().map(|l| words(l)).filter(|w| w[0] == name && asks_for_strikes(w) && w[1] != "repeats").flat_map(|w| {
        let drum = w.iter().position(|x| x == "drum").and_then(|i| w.get(i + 1)).cloned();
        let kick = (w.iter().any(|x| x == "at" && w[1] != "onsets" || x == "in" || x == "key")).then(|| "L1".to_string());
        drum.into_iter().chain(kick)
    }).collect();
    keys.sort();
    keys.dedup();
    keys
}

fn tap_shape(w: &[String]) -> (u64, f32) {
    let hold = w.get(1).filter(|x| *x != "vel").map(|x| number(x) as u64).unwrap_or(60);
    let strength = w.iter().position(|x| x == "vel").map(|i| number(&w[i + 1])).unwrap_or(100.0);
    (hold, strength)
}

fn turn_shape(w: &[String]) -> (i32, u64) {
    let clicks = number(&w[2]) as i32;
    (clicks, w.get(4).map_or(CLICK_USUALLY_MS * clicks.unsigned_abs() as u64, |ms| number(ms) as u64))
}

pub struct Shelf { cases: Vec<Case>, must: Vec<String> }

const VERBS: [&str; 33] = [
    "preset", "wait", "beats", "tap", "at", "down", "up", "during", "pedal", "wheel", "turn", "dial", "fader", "fill", "listen", "clear", "count", "presses", "power", "watch", "light", "screen", "knob", "knobs", "writes", "audio", "jack", "usb",
    "radio", "mc", "repeat", "each", "end",
];

fn misread(w: &[String]) -> Option<String> {
    let (verb, control) = match w[0].as_str() {
        "at" => ("tap", w.get(3)),
        "during" => ("tap", w.get(if w.get(2).is_some_and(|x| x == "at") { 5 } else { 3 })),
        "listen" => return w.get(1).filter(|name| VERBS.contains(&name.as_str())).map(|name| format!("a recording can't be named {name}, which is a verb: what is asked of it would be done instead of judged")),
        verb => (verb, w.get(1)),
    };
    let there: fn(&str) -> bool = match verb {
        "tap" | "down" | "up" => faults::lets_go,
        "turn" | "dial" => |c| faults::is_one_of(c, &["K", "F"]),
        "fader" => |c| faults::is_one_of(c, &["F"]),
        "wheel" => faults::is_a_wheel,
        _ => return None,
    };
    let control = control.map_or("", String::as_str);
    (!there(control)).then(|| format!("{verb} can't work \"{control}\""))
}

fn case_of(b: &[String], given: &HashMap<String, Vec<String>>) -> Result<Case, String> {
    let line = |i: usize| b.get(i).map_or("", String::as_str);
    let refused = |why: String| Err(format!("{}: {why}", line(0)));
    if !line(1).starts_with("covers ") { return refused(format!("the second line must begin with \"covers \", it is \"{}\"", line(1))); }
    let Some(kinds) = line(2).strip_prefix("in ") else { return refused(format!("the third line must begin with \"in \", it is \"{}\"", line(2))) };
    let (ways, setups): (Vec<&str>, Vec<&str>) = kinds.split_whitespace().partition(|k| WAYS.contains(k));
    if let Some(unknown) = setups.iter().find(|s| !SETUPS.contains(s)) { return refused(format!("no set-up is named {unknown}; there are {}", SETUPS.join(", "))); }
    if setups.is_empty() { return refused("it names no set-up".into()); }
    let own: Vec<String> = b.iter().skip(3).filter(|l| !l.starts_with("given ")).cloned().collect();
    let wants = |l: &&String| l.strip_prefix("given ").is_some_and(|name| !given.contains_key(name));
    if let Some(nothing) = b.iter().chain(given.values().flatten()).find(wants) { return refused(format!("\"{nothing}\" is written nowhere")); }
    let lines = spread(&b[3..], given);
    if let Some(why) = lines.iter().find_map(|l| misread(&words(l)).map(|why| format!("\"{l}\": {why}"))) { return refused(why); }
    Ok(Case { name: line(0)[5..].into(), setups: setups.into_iter().map(String::from).collect(), cold: ways.contains(&"cold"), strict: ways.contains(&"strict"), lines, uses: spread(&own, given).iter().flat_map(|l| controls_of(&words(l))).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Case, String> {
        let given = HashMap::from([("beat".to_string(), vec!["tap L1".to_string()])]);
        case_of(&blocks(text)[0], &given)
    }

    #[test]
    fn a_case_as_written_is_read() {
        let case = read("case one\ncovers x\nin S K S>M strict\ngiven beat\nwait 5").unwrap();
        assert_eq!((case.setups.join(" "), case.strict, case.cold, case.lines.join(",")), ("S K S>M".into(), true, false, "tap L1,wait 5".into()));
    }

    #[test]
    fn every_control_can_be_worked_the_way_it_works() {
        let text = "case one\ncovers x\nin S\nwheel MOD top\nwheel PITCH middle\nturn K8 1\nturn F4 1\ndial K1 3\nfader F1 3\ntap PAD16\ndown OCT+\nup OCT+\ntap L12\ntap U25\nat next tap REC\nlisten upward 5\nduring upward tap U1 9\nduring upward at 3 tap L1";
        assert_eq!(read(text).err(), None);
    }

    #[test]
    fn a_case_knows_the_controls_it_works_itself() {
        let case = read("case one\ncovers x\nin S\ngiven beat\neach K1 K4\ndial EACH 50\nend\nfader F2 0\nlisten a 500\nduring a tap U1 200\nduring a at 300 tap PAD2\nat next tap REC\npedal down").unwrap();
        let mut uses: Vec<&str> = case.uses.iter().map(String::as_str).collect();
        uses.sort();
        assert_eq!(uses, ["F2", "K1", "K4", "PAD2", "PEDAL", "REC", "U1"]);
        assert!(case.lines.contains(&"tap L1".to_string()));
    }

    #[test]
    fn only_recordings_that_were_given_and_sound_otherwise_are_told() {
        let print = |level: f64| json!({"silent": false, "measures": {"level": level}, "colour": [level], "course": [level]});
        let given = format!("a[S] x 0\t{}\nb[S] x 0\t{}\n", print(-20.0), print(-20.0));
        let told = other_prints(&given, &[("a[S] x 0".into(), print(-20.0)), ("b[S] x 0".into(), print(-26.0)), ("c[S] x 0".into(), print(-9.0))]);
        assert_eq!(told.len(), 1);
        assert!(told[0].starts_with("b[S] x 0: level -20.00 to -26.00 dB"), "{told:?}");
    }

    #[test]
    fn shares_take_every_run_once_and_end_alike() {
        let seconds: Vec<Option<f64>> = (0..60).map(|i| (i % 7 != 3).then(|| [480.0, 214.0, 30.0, 11.0, 6.0][i % 5])).collect();
        let split = shares(&seconds, 8);
        let mut all: Vec<usize> = split.iter().flatten().copied().collect();
        all.sort();
        assert_eq!(all, (0..60).collect::<Vec<_>>());
        let long: Vec<f64> = split.iter().map(|runs| runs.iter().map(|r| seconds[*r].unwrap_or(150.0)).sum()).collect();
        assert!(long.iter().all(|a| long.iter().all(|b| (a - b).abs() < 220.0)), "{long:?}");
        assert_eq!(shares(&[Some(9.0), Some(5.0), Some(4.0), Some(1.0)], 2), [vec![0, 3], vec![1, 2]]);
        assert_eq!(shares(&[None; 5], 2), [vec![0, 2, 4], vec![1, 3]]);
    }

    #[test]
    fn times_are_read_as_they_are_kept() {
        assert_eq!(times_in("a-case[S>M]\t12.5\nb[K]\t3.0\n"), Ok(HashMap::from([("a-case[S>M]".to_string(), 12.5), ("b[K]".to_string(), 3.0)])));
        assert!(times_in("a-case[S] 12.5").is_err());
    }

    #[test]
    fn a_skipped_name_is_in_no_share() {
        let case = |name: &str| read(&format!("case {name}\ncovers x\nin S K\nwait 5")).unwrap();
        let shelf = Shelf { cases: vec![case("one"), case("an-evening"), case("two")], must: vec![] };
        let names = |skipped: &[&str], share| shelf.chosen(&["all".into()], &skipped.iter().map(|s| s.to_string()).collect::<Vec<_>>(), share, &HashMap::new()).iter().map(|(c, s)| run_name(&c.name, s)).collect::<Vec<_>>();
        assert_eq!(names(&["evening"], None), ["one[S]", "one[K]", "two[S]", "two[K]"]);
        assert_eq!(names(&[], None).len(), 6);
        assert_eq!(names(&["evening"], Some((0, 2))).len() + names(&["evening"], Some((1, 2))).len(), 4);
    }

    #[test]
    fn a_turn_takes_the_time_it_names_or_its_usual_one() {
        assert_eq!(turn_shape(&words("turn K4 -20 over 200")), (-20, 200));
        assert_eq!(turn_shape(&words("turn K4 -3")), (-3, 90));
        assert_eq!(turn_shape(&words("turn K4 1")), (1, 30));
    }

    #[test]
    fn a_fault_one_case_catches_is_no_longer_open() {
        let fault = |name: &str, kind: &str| json!({"fault": name, "by": if kind.is_empty() { json!([]) } else { json!([{"kind": kind, "line": "x"}]) }});
        let all = [fault("exchange U1 U2", ""), fault("exchange U2 U1", "heard"), fault("exchange U3 U4", ""), fault("still K4", "shown"), fault("still K5", ""), fault("still K5", "sent")];
        assert_eq!(caught_by_no_case(all.iter()), ["exchange U3 U4", "still K4"]);
    }

    #[test]
    fn a_fault_that_is_heard_is_told_before_one_that_is_only_shown() {
        let shown = json!({"kind": "shown", "line": "dial K4 5: reached only 0", "at_ms": 5});
        let heard = json!({"kind": "heard", "line": "x darker than a: no", "at_ms": 9});
        assert_eq!(how_it_ended(&json!({"by": [shown, heard]})), "heard, x darker than a: no");
        assert_eq!(how_it_ended(&json!({"by": [shown]})), "shown, dial K4 5: reached only 0");
        assert_eq!(how_it_ended(&json!({"by": []})), "missed");
        assert_eq!(how_it_ended(&json!({"by": [], "stopped": "halted"})), "stopped, halted");
    }

    #[test]
    fn a_case_that_would_play_something_else_is_refused() {
        for (text, told) in [
            ("case one\nin S strict\ngiven beat\nwait 5", "second line"),
            ("case one\ncovers x\ngiven beat\nwait 5", "third line"),
            ("case one\ncovers x", "third line"),
            ("case one\ncovers x\nin S beat\nwait 5", "named beat"),
            ("case one\ncovers x\nin strict\nwait 5", "no set-up"),
            ("case one\ncovers x\nin S\ngiven nothing", "nowhere"),
            ("case one\ncovers x\nin S\nlisten down 300", "named down"),
            ("case one\ncovers x\nin S\nlisten a 300\nup has key U13", "up can't work \"has\""),
            ("case one\ncovers x\nin S\nwheel pitch top", "wheel can't work"),
            ("case one\ncovers x\nin S\ntap K1", "tap can't work"),
            ("case one\ncovers x\nin S\ntap U26", "tap can't work"),
            ("case one\ncovers x\nin S\nfader K1 5", "fader can't work"),
            ("case one\ncovers x\nin S\nturn PAD1 5", "turn can't work"),
            ("case one\ncovers x\nin S\nat next tap MOD", "tap can't work"),
            ("case one\ncovers x\nin S\nduring a at 300 tap F1", "tap can't work"),
        ] {
            let why = read(text).err().unwrap_or_default();
            assert!(why.contains(told), "{text}: {why}");
        }
    }
}

impl Shelf {
    pub fn read(folder: &Path, extra: &[PathBuf]) -> Result<Shelf, String> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.filter_map(|f| f.ok().map(|f| f.path())).filter(|p| p.extension().is_some_and(|e| e == "case")).collect();
        files.sort();
        files.extend(extra.iter().cloned());
        let (mut given, mut cases, mut all) = (HashMap::new(), vec![], vec![]);
        for path in &files { all.extend(blocks(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)); }
        for b in all.iter().filter(|b| b[0].starts_with("given ")) { given.insert(b[0][6..].to_string(), b[1..].to_vec()); }
        for b in all.iter().filter(|b| b[0].starts_with("case ")) {
            cases.push(case_of(b, &given)?);
        }
        let must = std::fs::read_to_string(folder.join("ready.txt")).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        Ok(Shelf { cases, must })
    }

    pub fn trouble_with_ready(&self) -> Option<String> {
        let unknown: Vec<&str> = self.must.iter().filter(|m| !self.cases.iter().any(|c| c.name == **m && !c.setups.is_empty())).map(String::as_str).collect();
        if self.must.is_empty() { return Some("ready.txt names no case that must pass, so all of them passing would prove nothing".into()); }
        (!unknown.is_empty()).then(|| format!("ready.txt names cases that do not exist: {}", unknown.join(", ")))
    }

    pub fn list(&self) -> String { self.cases.iter().map(|c| format!("{} [{}]{}\n", c.name, c.setups.join(" "), if self.must.contains(&c.name) { " must pass" } else { "" })).collect() }

    fn chosen(&self, wanted: &[String], skipped: &[String], share: Option<(usize, usize)>, took: &HashMap<String, f64>) -> Vec<(&Case, &String)> {
        let taken = |name: &String| wanted.iter().any(|w| w == "all" || w == "ready" && self.must.contains(name) || name.contains(w.split('[').next().unwrap_or(w).trim()));
        let setup = |name: &String, s: &String| wanted.iter().filter(|w| w.contains('[')).all(|w| !name.contains(w.split('[').next().unwrap_or("").trim()) || w.contains(&format!("[{s}]")));
        let left = |name: &String| !skipped.iter().any(|part| name.contains(part));
        let runs: Vec<(&Case, &String)> = self.cases.iter().filter(|c| taken(&c.name) && left(&c.name)).flat_map(|c| c.setups.iter().filter(move |s| setup(&c.name, s)).map(move |s| (c, s))).collect();
        let Some((n, of)) = share else { return runs };
        let seconds: Vec<Option<f64>> = runs.iter().map(|(c, s)| took.get(&run_name(&c.name, s)).copied()).collect();
        shares(&seconds, of).swap_remove(n % of).into_iter().map(|i| runs[i]).collect()
    }
}

fn run_name(name: &str, setup: &str) -> String { format!("{name}[{setup}]") }

fn shares(seconds: &[Option<f64>], of: usize) -> Vec<Vec<usize>> {
    let known: Vec<f64> = seconds.iter().flatten().copied().collect();
    let usual = if known.is_empty() { 1.0 } else { known.iter().sum::<f64>() / known.len() as f64 };
    let mut longest_first: Vec<(usize, f64)> = seconds.iter().map(|s| s.unwrap_or(usual)).enumerate().collect();
    longest_first.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut shares: Vec<(f64, Vec<usize>)> = vec![(0.0, vec![]); of];
    for (run, seconds) in longest_first {
        let least = (0..of).min_by(|a, b| shares[*a].0.total_cmp(&shares[*b].0)).unwrap();
        shares[least].0 += seconds;
        shares[least].1.push(run);
    }
    shares.into_iter().map(|(_, runs)| runs).collect()
}

fn times_in(text: &str) -> Result<HashMap<String, f64>, String> {
    text.lines().filter(|l| !l.is_empty()).map(|l| l.split_once('\t').and_then(|(run, seconds)| Some((run.to_string(), seconds.parse().ok()?))).ok_or(format!("\"{l}\" is no line of --keep-times"))).collect()
}

pub struct Order<'a> {
    pub examine: Option<&'static Examination>,
    pub battery: bool,
    pub bootloader: Option<&'static [u8]>,
    pub build: &'a Build,
    pub shelf: &'a Shelf,
    pub wanted: Vec<String>,
    pub skipped: Vec<String>,
    pub share: Option<(usize, usize)>,
    pub by_times: Option<PathBuf>,
    pub keep_times: Option<PathBuf>,
    pub players: usize,
    pub results: PathBuf,
    pub again: String,
    pub partners: &'a (dyn Fn() -> Box<dyn Partner> + Sync),
    pub quiet: bool,
    pub between: Option<String>,
    pub plant: Option<Planted>,
    pub fault: Option<Fault>,
    pub keep_prints: Option<PathBuf>,
    pub given_prints: Option<PathBuf>,
}

impl Order<'_> {
    fn before_each(&self) -> Result<(), String> {
        let Some(command) = &self.between else { return Ok(()) };
        let done = std::process::Command::new("sh").arg("-c").arg(command).status().map_err(|e| format!("{command}: {e}"))?;
        if done.success() { Ok(()) } else { Err(format!("{command}: {done}")) }
    }
}

struct Outcome { name: String, setup: String, left_out: Option<String>, problems: Vec<Problem>, not_known: Vec<Problem>, seen: Vec<PathBuf>, strikes: Vec<Value>, faults: Vec<Value>, flaws: Vec<Value>, prints: Vec<Value>, seconds: f64 }

fn renews_what_it_shows(blank: &Known, order: &Order, flash: &[u8]) -> Result<(), String> {
    let mut p = Player::new(blank, &order.build.package, flash, false, order.partners)?;
    p.pass(START);
    for (knob, clicks) in (0..KNOBS).flat_map(|knob| [(knob, CLICKS_SURELY_SEEN), (knob, -CLICKS_SURELY_SEEN)]) {
        let before = p.dial_text(knob);
        p.turn(knob, clicks, 200);
        p.pass(300);
        if p.dial_text(knob) != before { return Ok(()); }
    }
    Err(format!("{} does not renew \"shown\": no knob changes its text there, so nothing the cases read from the screen would be true", order.build.name))
}

fn place_of_what_is_known(order: &Order) -> Option<PathBuf> {
    let mut mixed = std::hash::DefaultHasher::new();
    std::fs::read(std::env::current_exe().ok()?).ok()?.hash(&mut mixed);
    order.build.package.hash(&mut mixed);
    order.build.symbols.hash(&mut mixed);
    Some(crate::builds::shelf().join("known").join(format!("{:016x}", mixed.finish())))
}

fn keep_what_is_known(order: &Order, base: f32, drums: &[Sound]) {
    let Some(place) = place_of_what_is_known(order) else { return };
    let content = [&base.to_le_bytes()[..], &drums.iter().flat_map(Sound::to_bytes).collect::<Vec<u8>>()].concat();
    let on_the_way = place.with_extension(std::process::id().to_string());
    let _ = std::fs::create_dir_all(place.parent().unwrap_or(&place)).and_then(|()| std::fs::write(&on_the_way, content)).and_then(|()| std::fs::rename(&on_the_way, &place));
    forget_the_oldest(place.parent().unwrap_or(&place));
}

fn forget_the_oldest(folder: &Path) {
    let mut kept: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    kept.sort();
    for (_, path) in kept.iter().rev().skip(KNOWN_KEPT) { let _ = std::fs::remove_file(path); }
}

fn known_already(blank: &Known, order: &Order) -> Option<Known> {
    let content = std::fs::read(place_of_what_is_known(order)?).ok()?;
    let (base, mut rest) = content.split_first_chunk::<4>()?;
    let drums = heard_twice(&(0..24).map(|_| Sound::from_bytes(&mut rest)).collect::<Option<Vec<_>>>()?);
    rest.is_empty().then(|| Known { shown: blank.shown, drums, base: f32::from_le_bytes(*base), examine: order.examine, battery: order.battery, bootloader: order.bootloader })
}

fn heard_twice(heard: &[Sound]) -> Vec<Drum> { heard[..12].iter().zip(&heard[12..]).map(|(once, again)| Drum::new(once.clone(), again)).collect() }

fn learnt(blank: Known, order: &Order, flash: &[u8]) -> Result<Known, String> {
    let mut p = Player::new(&blank, &order.build.package, flash, false, order.partners)?;
    p.pass(START);
    for i in (1..=12).chain(1..=12) { p.pass(900); p.listen("drum", 500, &[words(&format!("during drum tap L{i}"))], false, None); }
    p.pass(900);
    p.listen("bass", 500, &[words("during bass tap U1 450")], false, None);
    let base = p.recordings["bass"][0].part(80.0, 450.0).pitch().unwrap_or(32.7);
    let heard = p.recordings["drum"].clone();
    keep_what_is_known(order, base, &heard);
    let drums = heard_twice(&heard);
    Ok(Known { drums, base, examine: order.examine, battery: order.battery, bootloader: order.bootloader, ..blank })
}

fn evidence(p: &Player, folder: &Path, label: &str) -> Vec<PathBuf> {
    let Some(first) = p.problems.first().or(p.not_known.first()) else { return vec![] };
    let image = folder.join(format!("{label}.png"));
    let sound = folder.join(format!("{label}.wav"));
    let audio = &p.k.m.soc.periph.audio;
    let frame = |ms: u64| ((ms as f64 * 1000.0 * FRAMES_A_MICROSECOND) as usize * 2).min(audio.len());
    let around = &audio[frame(first.at.saturating_sub(2000))..frame(first.at + 1000)];
    let mut kept = vec![];
    if std::fs::write(&image, picture::panel(&p.k)).is_ok() { kept.push(image); }
    if std::fs::write(&sound, wav::file(around, 2, WAV_RATE)).is_ok() { kept.push(sound); }
    kept
}

fn played(case: &Case, setup: &str, known: &Known, flash: &[u8], order: &Order) -> Outcome {
    let began = std::time::Instant::now();
    let label = format!("{}-{setup}", case.name.replace([' ', '/'], "-"));
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut p = Player::new(known, &order.build.package, flash, case.strict, order.partners)?;
        let why = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { p.begin(case, setup); { (p.plant, p.fault) = (order.plant, order.fault.clone()); p.play(case) } })).err();
        Ok::<_, String>(judged(p, why, order, &label))
    }));
    let end = match run {
        Ok(Ok(end)) => end,
        Ok(Err(why)) => End::broken(why),
        Err(why) => End::broken(crate::reason(why)),
    };
    end.of(case, setup, began)
}

#[derive(Default)]
struct End { left_out: Option<String>, problems: Vec<Problem>, not_known: Vec<Problem>, seen: Vec<PathBuf>, strikes: Vec<Value>, faults: Vec<Value>, flaws: Vec<Value>, prints: Vec<Value> }

fn problems(from: &Value) -> Option<Vec<Problem>> {
    from.as_array()?.iter().map(|p| Some(Problem { at: p[0].as_u64()?, text: p[1].as_str()?.into() })).collect()
}

impl End {
    fn broken(why: String) -> End { End { problems: vec![Problem { at: 0, text: why }], ..Default::default() } }
    fn of(self, case: &Case, setup: &str, began: std::time::Instant) -> Outcome {
        Outcome { name: case.name.clone(), setup: setup.into(), left_out: self.left_out, problems: self.problems, not_known: self.not_known, seen: self.seen, strikes: self.strikes, faults: self.faults, flaws: self.flaws, prints: self.prints, seconds: began.elapsed().as_secs_f64() }
    }
    fn to_text(&self) -> String {
        let told = |all: &[Problem]| all.iter().map(|p| json!([p.at, p.text])).collect::<Vec<_>>();
        json!({"left_out": self.left_out, "problems": told(&self.problems), "not_known": told(&self.not_known), "seen": self.seen, "strikes": self.strikes, "faults": self.faults, "flaws": self.flaws, "prints": self.prints}).to_string()
    }
    fn from_text(text: &str) -> Option<End> {
        let v: Value = serde_json::from_str(text).ok()?;
        Some(End {
            left_out: v["left_out"].as_str().map(String::from),
            problems: problems(&v["problems"])?,
            not_known: problems(&v["not_known"])?,
            seen: v["seen"].as_array()?.iter().map(|p| p.as_str().map(PathBuf::from)).collect::<Option<_>>()?,
            strikes: v["strikes"].as_array()?.clone(),
            faults: v["faults"].as_array()?.clone(),
            flaws: v["flaws"].as_array()?.clone(),
            prints: v["prints"].as_array()?.clone(),
        })
    }
}

type Started<'a> = HashMap<(bool, bool), Player<'a>>;

fn starts_like_others(case: &Case, order: &Order) -> bool {
    !case.cold && order.examine.is_none() && order.between.is_none() && !(order.partners)().in_real_time() && !case.lines.iter().any(|l| l.starts_with("preset "))
}

fn played_from_a_start<'a>(started: &mut Started<'a>, case: &Case, setup: &str, known: &'a Known, flash: &[u8], order: &'a Order) -> Outcome {
    if !starts_like_others(case, order) { return played(case, setup, known, flash, order); }
    let began = std::time::Instant::now();
    let label = format!("{}-{setup}", case.name.replace([' ', '/'], "-"));
    let kind = (matches!(setup, "M" | "A"), case.strict);
    if !started.contains_key(&kind) {
        let one = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Player::new(known, &order.build.package, flash, case.strict, order.partners).map(|mut p| { p.begin(case, setup); p })));
        let Ok(Ok(one)) = one else { return played(case, setup, known, flash, order) };
        started.insert(kind, one);
    }
    let answer = crate::apart::in_a_copy_of_this_process(|| {
        let mut p = started.remove(&kind).unwrap();
        let why = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { (p.plant, p.fault) = (order.plant, order.fault.clone()); p.play(case) })).err();
        judged(p, why, order, &label).to_text()
    });
    answer.and_then(|text| End::from_text(&text).ok_or_else(|| "the copy's answer cannot be read".into())).unwrap_or_else(End::broken).of(case, setup, began)
}

fn judged(mut p: Player, why: Option<Box<dyn std::any::Any + Send>>, order: &Order, label: &str) -> End {
    if let Some(NotHere(why)) = why.as_ref().and_then(|w| w.downcast_ref::<NotHere>()) { return End { left_out: Some(why.clone()), ..Default::default() }; }
    if let Some(why) = why.filter(|why| !why.is::<Caught>()) { let at = p.now(); p.problems.insert(0, Problem { at, text: format!("stopped: {}", crate::reason(why)) }); }
    let broken_limits: Vec<Problem> = p.k.m.soc.limits.breaches.iter().map(|b| Problem { at: p.k.in_microseconds(b.at_cycle) / 1000, text: format!("core {} writes to {:#010x}, inside write limit {} that the firmware set for it", b.core, b.addr, b.window) }).collect();
    p.problems.extend(broken_limits);
    p.problems.sort_by_key(|x| x.at);
    let seen = evidence(&p, &order.results, label);
    End { left_out: None, problems: p.problems, not_known: p.not_known, seen, strikes: p.strikes, faults: p.faults, flaws: p.flaws, prints: p.prints }
}

pub fn run(order: &Order) -> Result<(bool, Value), String> {
    let took = match &order.by_times { None => HashMap::new(), Some(path) => std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| times_in(&text)).map_err(|e| format!("{}: {e}", path.display()))? };
    let runs = order.shelf.chosen(&order.wanted, &order.skipped, order.share, &took);
    if runs.is_empty() { return Err(format!("no case is named {}", order.wanted.join(", "))); }
    let shown = order.build.symbol("shown").ok_or_else(|| format!("{} has no \"shown\", the structure the cases read the screen from", order.build.name))?;
    let blank = Known { shown, drums: vec![], base: 32.7, examine: None, battery: false, bootloader: None };
    std::fs::create_dir_all(&order.results).map_err(|e| format!("{}: {e}", order.results.display()))?;
    if order.between.is_some() { order.before_each()?; }
    let flash = Keyboard::on(&order.build.package, None, Setup::default())?.flash();
    let known = known_already(&blank, order).map_or_else(|| { renews_what_it_shows(&blank, order, &flash)?; learnt(blank, order, &flash) }, Ok)?;
    if !order.quiet { println!("drums that sound twice the same: {}", known.drums.iter().enumerate().map(|(i, d)| format!("L{} {:.3}{}", i + 1, d.alike_again, if d.repeats() { "" } else { " no" })).collect::<Vec<_>>().join(", ")); }
    let (next, outcomes) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|scope| for _ in 0..order.players.min(runs.len()) {
        scope.spawn(|| { let mut started = Started::new(); while let Some((case, setup)) = runs.get(next.fetch_add(1, Ordering::Relaxed)) {
            if let Err(why) = order.before_each() { eprintln!("{why}"); return; }
            let done = played_from_a_start(&mut started, case, setup, &known, &flash, order);
            if !order.quiet { crate::apart::undisturbed(|| tell(&done, order)); }
            outcomes.lock().unwrap().push(done);
        } });
    });
    let mut outcomes = outcomes.into_inner().unwrap();
    outcomes.sort_by(|a, b| (&a.name, &a.setup).cmp(&(&b.name, &b.setup)));
    let left_out = outcomes.iter().filter(|o| o.left_out.is_some()).count();
    if outcomes.len() < runs.len() { return Err(format!("only {} of {} cases were played", outcomes.len(), runs.len())); }
    let wrong = outcomes.iter().filter(|o| !o.problems.is_empty()).count();
    let not_known = outcomes.iter().filter(|o| o.problems.is_empty() && !o.not_known.is_empty()).count();
    let doubtful: usize = outcomes.iter().map(|o| o.not_known.len()).sum();
    let broken = outcomes.iter().filter(|o| (!o.problems.is_empty() || !o.not_known.is_empty() || o.left_out.is_some()) && order.shelf.must.contains(&o.name)).count();
    if !order.quiet { println!("{} of {} played right, {left_out} left out, {not_known} not known ({doubtful} lines); {broken} of those that must pass did not", outcomes.len() - wrong - left_out - not_known, outcomes.len()); }
    let judged = |reach: Reach| outcomes.iter().flat_map(|o| &o.strikes).filter(|s| s["judged"] == reach_in_words(reach)).count();
    let lines = [Reach::BothEnds, Reach::EndOnly, Reach::RecordingAlone].map(|reach| (reach_in_words(reach), judged(reach)));
    if !order.quiet && lines.iter().any(|l| l.1 > 0) { println!("lines on strikes judged {}", lines.map(|(how, n)| format!("{how}: {n}")).join(", ")); }
    let flaws: Vec<&str> = outcomes.iter().flat_map(|o| &o.flaws).filter_map(|f| f["kind"].as_str()).collect();
    let kinds: std::collections::BTreeSet<&str> = flaws.iter().cloned().collect();
    if !order.quiet { println!("flaws in the recordings, told and not yet counted as wrong: {}", if kinds.is_empty() { "none".into() } else { kinds.iter().map(|kind| format!("{kind} {}", flaws.iter().filter(|f| *f == kind).count())).collect::<Vec<_>>().join(", ") }); }
    let other_than_given = match &order.given_prints { None => vec![], Some(path) => other_prints(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?, &prints_of(&outcomes)) };
    if !order.quiet { for one in &other_than_given { println!("not as in the package given last: {one}"); } }
    if let Some(path) = &order.keep_times { std::fs::write(path, outcomes.iter().map(|o| format!("{}\t{:.1}\n", run_name(&o.name, &o.setup), o.seconds)).collect::<String>()).map_err(|e| format!("{}: {e}", path.display()))?; }
    if let Some(path) = &order.keep_prints { std::fs::write(path, prints_of(&outcomes).iter().map(|(place, print)| format!("{place}\t{print}\n")).collect::<String>()).map_err(|e| format!("{}: {e}", path.display()))?; }
    let planted: Vec<String> = outcomes.iter().filter(|o| o.problems.is_empty()).flat_map(|o| &o.faults).map(how_it_ended).collect();
    let ended = |how: &str| planted.iter().filter(|p| p.split(',').next() == Some(how)).count();
    if !order.quiet && !planted.is_empty() { println!("{} planted faults: {}", planted.len(), KINDS_OF_CHECKS.iter().cloned().chain(["missed", "stopped"]).map(|how| format!("{how} {}", ended(how))).collect::<Vec<_>>().join(", ")); }
    let never = caught_by_no_case(outcomes.iter().filter(|o| o.problems.is_empty()).flat_map(|o| &o.faults));
    if !order.quiet && !planted.is_empty() { println!("caught by no case of this run: {}", if never.is_empty() { "none".into() } else { never.join(", ") }); }
    let all = outcomes.iter().map(|o| json!({
        "case": o.name, "setup": o.setup, "right": o.problems.is_empty() && o.not_known.is_empty() && o.left_out.is_none(), "left_out": o.left_out, "seconds": o.seconds,
        "wrong": o.problems.iter().map(|p| json!({"at_ms": p.at, "what": p.text})).collect::<Vec<_>>(),
        "not_known": o.not_known.iter().map(|p| json!({"at_ms": p.at, "what": p.text})).collect::<Vec<_>>(),
        "strikes": o.strikes, "faults": o.faults, "flaws": o.flaws, "evidence": o.seen, "again": again(order, o),
    })).collect::<Vec<_>>();
    let only_ready = order.wanted.iter().any(|w| w == "all" || w == "ready");
    let trouble = order.shelf.trouble_with_ready().filter(|_| only_ready);
    if let Some(why) = trouble.as_ref().filter(|_| !order.quiet) { println!("{why}"); }
    let nothing_played = outcomes.len() == left_out;
    Ok((if only_ready { broken == 0 && trouble.is_none() } else { wrong == 0 && not_known == 0 && !nothing_played }, json!({"trouble": trouble, "build": order.build.name, "played": outcomes.len(), "wrong": wrong, "not_known": not_known, "lines_not_known": doubtful, "must_but_wrong": broken, "other_than_given": other_than_given, "caught_by_no_case": never, "cases": all})))
}

fn prints_of(outcomes: &[Outcome]) -> Vec<(String, Value)> {
    outcomes.iter().flat_map(|o| o.prints.iter().map(move |p| (format!("{}[{}] {} {}", o.name, o.setup, p["recording"].as_str().unwrap_or(""), p["number"]), p["print"].clone()))).collect()
}

fn other_prints(given: &str, now: &[(String, Value)]) -> Vec<String> {
    let given: HashMap<&str, Value> = given.lines().filter_map(|l| l.split_once('\t')).filter_map(|(place, print)| Some((place, serde_json::from_str(print).ok()?))).collect();
    now.iter().filter_map(|(place, print)| { let told = crate::prints::changed(given.get(place.as_str())?, print); (!told.is_empty()).then(|| format!("{place}: {}", told.join(", "))) }).collect()
}

fn caught_by_no_case<'a>(faults: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let mut caught: std::collections::BTreeMap<String, bool> = Default::default();
    for fault in faults {
        let mut words: Vec<&str> = fault["fault"].as_str().unwrap_or("").split(' ').collect();
        if words[0] == "exchange" { words[1..].sort(); }
        let counts = matches!(how_it_ended(fault).split(',').next(), Some("heard" | "sent" | "lit" | "stored"));
        *caught.entry(words.join(" ")).or_default() |= counts;
    }
    caught.into_iter().filter(|(_, caught)| !caught).map(|(fault, _)| fault).collect()
}

fn how_it_ended(fault: &Value) -> String {
    if let Some(why) = fault["stopped"].as_str() { return format!("stopped, {why}"); }
    let by = fault["by"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| by.iter().find(|b| b["kind"] == kind).map(|b| format!("{kind}, {}", b["line"].as_str().unwrap_or("")));
    KINDS_OF_CHECKS.iter().find_map(|kind| of(kind)).unwrap_or_else(|| "missed".into())
}

fn again(order: &Order, o: &Outcome) -> String { format!("{} run '{}[{}]'", order.again, o.name, o.setup) }

fn tell(o: &Outcome, order: &Order) {
    let mut text = format!("{} {} [{}] {:.1} s\n", if o.left_out.is_some() { "left" } else if !o.problems.is_empty() { "FAIL" } else if !o.not_known.is_empty() { "????" } else { "ok  " }, o.name, o.setup, o.seconds);
    if let Some(why) = &o.left_out { text += &format!("       {why}\n"); }
    for p in o.problems.iter().chain(&o.not_known) { text += &format!("       {:>6} ms  {}\n", p.at, p.text); }
    for s in &o.strikes {
        let (judged, also) = (s["judged"].as_str().unwrap_or(""), s["also_heard_at"].as_array().cloned().unwrap_or_default());
        let others = if also.is_empty() { String::new() } else { format!(", also heard in no named place at {:.0?} ms", also.iter().filter_map(Value::as_f64).collect::<Vec<_>>()) };
        if judged != NOT_KNOWN && judged != reach_in_words(Reach::BothEnds) || !others.is_empty() { text += &format!("       {}: judged {judged}{others}\n", s["line"].as_str().unwrap_or("")); }
    }
    if o.problems.is_empty() { for fault in &o.faults { text += &format!("       fault {}: {}\n", fault["fault"].as_str().unwrap_or(""), how_it_ended(fault)); } }
    for flaw in &o.flaws { text += &format!("       flaw in {}: {}\n", flaw["recording"].as_str().unwrap_or(""), flaw["what"].as_str().unwrap_or("")); }
    for path in &o.seen { text += &format!("       {}\n", path.display()); }
    if !o.problems.is_empty() || !o.not_known.is_empty() { text += &format!("       again: {}\n", again(order, o)); }
    print!("{text}");
}
