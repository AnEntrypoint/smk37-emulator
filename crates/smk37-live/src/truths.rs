use crate::apart::in_a_copy_of_this_process;
use crate::builds::Build;
use crate::cases::BUTTONS;
use crate::faults::Fault;
use crate::flash;
use crate::glass::{Glass, Reader};
use crate::hands::{flat, lets_go, moved_to, touched, Gesture};
use crate::keyboard::{Keyboard, Setup, FRAMES_A_MICROSECOND, WAV_RATE};
use crate::load::Meter;
use crate::midi::LINK;
use crate::partner::{Partner, StandIn};
use crate::picture;
use crate::steps::{Player, Step};
use fm1_core::Bus;
use fm1_soc::smk;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

pub const CHECKS: [&str; 16] = ["missed", "late", "longest", "hangs", "notes", "place", "clock", "back", "same", "writes", "guarded", "key", "pad", "bright", "halt", "glass"];
const OF_ANY_FIRMWARE: [&str; 3] = ["missed", "bright", "halt"];
const ENDS_WITH_THE_HANDS: [&str; 4] = ["back", "key", "pad", "glass"];
const STARTED_MS: u64 = 2000;
const JOINED_MS: u64 = 3200;
const LAMPS_EVERY_MS: u64 = 40;
const GLASS_EVERY_MS: u64 = 20;
const METER_EVERY_US: u64 = 50;
const BRIGHTEST_PAD: u32 = 48;
const LAMP_LIT: f32 = 0.02;
const LAMP_BRIGHT: f32 = 0.34;
const DARK_OF_A_BLINK_MS: u64 = 800;
const SOUNDS_WITH_KEYS: usize = 4;
const FAINT_PAD: u32 = 17;
const TAKES_ENDED_WITHIN: usize = 3;
const BAR_MS: u64 = 4000;
const SLOWEST_BAR_MS: u64 = 6000;
const A_BLOCK_AND_ONE: usize = 33;
const LAMPS_THAT_CHANGE_KEYS: [&str; 5] = ["ARP", "REP", "SEQ", "FB", "KB"];
const KEY_ANSWERS_US: f64 = 6000.0;
const KEY_WATCHED_MS: u64 = 60;
const PAD_ANSWERS_MS: u64 = 60;
const PAD_WATCHED_MS: u64 = 300;
const NEXT_FREE_HINT: u32 = 0x0A0000;
const ONE_PRESS_IN: u64 = 6;
const PAGE_OPENS_AFTER_MS: u64 = 900;
const PAGE_STAYS_MS: u64 = 10_000;
const WRITING_LASTS_MS: u64 = 3000;
const LONGEST_TAIL_MS: u64 = 30_000;
const TAIL_FELT_MS: u64 = 5000;
const TAIL_FALLS_MS: u64 = 20_000;
const TAIL_FALLS_TO: f32 = 0.85;
const QUIET_MS: u64 = 400;
const NOISE_FLOOR: u32 = 30;
const LONG_ENOUGH_TO_HOLD_MS: u64 = 450;
const COMPARED_MS: u64 = 4000;
const SETTLED_MS: u64 = 6000;
const LOUDNESS_MAY_DIFFER: f64 = 1.42;
const PIXELS_MAY_DIFFER: usize = 60;
const LAMPS_MAY_DIFFER: f32 = 0.25;
const COLOUR_SEEN: f64 = 0.1;
const COLOUR_HARDLY_SEEN: f64 = 0.03;
const BEAT_MS: u64 = 500;
const BEATS_OF_THE_LOOP: u64 = 4;
const ROUNDS: usize = 6;
const LAG_REACH: usize = 2600;
const LONGEST_WINDOW: usize = 96_000;
const ALIKE_ABOVE: f32 = 0.9;
const CLOCKS_A_BEAT: usize = 24;
const CLOCK_MAY_DIFFER_US: f64 = 1500.0;
const PLANTED_DELAY_MS: u64 = 80;
const PLANTED_SHIFT_FRAMES: usize = 200;
const FREE_SECTOR: usize = 0xF5000;
const CALIBRATION: usize = 0xC0000;

#[derive(Clone, Debug, PartialEq)]
pub enum Plant { Told(&'static str, String), Hand(Fault) }

impl Plant {
    pub fn read(text: &str) -> Result<Plant, String> {
        let (check, control) = text.split_once(' ').ok_or("a planted fault is a check and a control, such as \"writes PAD3\"")?;
        CHECKS.iter().find(|c| **c == check).map(|c| Plant::Told(c, control.into())).map_or_else(|| Fault::read(text).map(Plant::Hand), Ok)
    }
    fn is(&self, check: &str) -> bool { matches!(self, Plant::Told(c, _) if *c == check) }
}

#[derive(Clone)]
pub struct Rules<'a> { pub build: &'a Build, pub setup: Setup, pub way: char, pub limit_us: Option<f64>, pub plant: Option<Plant>, pub folder: &'a Path, pub reader: Option<Reader> }

impl Rules<'_> {
    pub fn linked(&self) -> bool { matches!(self.way, 'M' | 'A') }
    pub fn starts_us(&self) -> u64 { 1000 * (STARTED_MS + if self.linked() { JOINED_MS } else { 0 }) }
    pub fn ours(&self) -> bool { self.build.symbol("smk_sound").is_some() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish { pub only: Option<&'static str>, pub every_press: bool }

impl Wish {
    pub const EVERYTHING: Wish = Wish { only: None, every_press: false };
    pub fn just(check: &'static str) -> Wish { Wish { only: Some(check), every_press: matches!(check, "key" | "pad") } }
    fn wants(&self, checks: &[&str]) -> bool { self.only.is_none_or(|one| checks.contains(&one)) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wrong { pub check: &'static str, pub at_us: u64, pub why: String }

#[derive(Debug, Default)]
pub struct Told { pub wrong: Vec<Wrong>, pub counts: BTreeMap<String, u64> }

impl Told {
    fn as_json(&self) -> String { json!({"wrong": self.wrong.iter().map(|w| json!([w.check, w.at_us, w.why])).collect::<Vec<_>>(), "counts": self.counts}).to_string() }
    fn read(text: &str) -> Option<Told> {
        let all: Value = serde_json::from_str(text).ok()?;
        let wrong = all["wrong"].as_array()?.iter().filter_map(|w| Some(Wrong { check: CHECKS.iter().find(|c| w[0] == **c)?, at_us: w[1].as_u64()?, why: w[2].as_str()?.into() })).collect();
        Some(Told { wrong, counts: all["counts"].as_object()?.iter().filter_map(|(name, n)| Some((name.clone(), n.as_u64()?))).collect() })
    }
    fn halted(why: String) -> Told { Told { wrong: vec![Wrong { check: "halt", at_us: 0, why }], ..Told::default() } }
    pub fn has(&self, check: &str) -> bool { self.wrong.iter().any(|w| w.check == check) }
}

#[derive(Default)]
struct Notes { sounding: BTreeMap<(&'static str, u8, u8), i32>, status: u8, waiting: Option<u8> }

impl Notes {
    fn message(&mut self, port: &'static str, status: u8, note: u8, velocity: u8) {
        let one = (port, status & 15, note);
        match status & 0xF0 {
            0x90 if velocity > 0 => *self.sounding.entry(one).or_default() += 1,
            0x80 | 0x90 => { self.sounding.remove(&one); }
            0xB0 if matches!(note, 120 | 123) => self.sounding.retain(|k, _| (k.0, k.1) != (port, status & 15)),
            _ => {}
        }
    }
    fn jack(&mut self, byte: u8) {
        if byte >= 0xF8 { return; }
        if byte >= 0x80 { (self.status, self.waiting) = (byte, None); return; }
        if !matches!(self.status & 0xF0, 0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0) || self.status == 0 { return; }
        match self.waiting.take() { None => self.waiting = Some(byte), Some(first) => self.message("the jack", self.status, first, byte) }
    }
}

pub struct Stage<'a> {
    pub k: Keyboard,
    rules: &'a Rules<'a>,
    partner: StandIn,
    player: Player,
    meter: Option<Meter>,
    glass: Option<Glass>,
    late_at: Option<u32>,
    missed: u64,
    late: u32,
    idle: u32,
    lamps: Vec<f32>,
    shone: VecDeque<(u64, Vec<f32>)>,
    notes: Notes,
    held: BTreeSet<String>,
    both_octaves_since: Option<u64>,
    page_until: u64,
    writes_seen: usize,
    sum: u64,
    recent: Vec<(u64, u32)>,
    kept: Option<Vec<i16>>,
    clocks: Vec<u64>,
    beats: Vec<u64>,
    fired: bool,
    only: Option<&'static str>,
    begun: bool,
    told: Told,
}

const ENOUGH: &str = "the fault that was looked for is found";

fn strongest(colour: u32) -> u32 { [16, 8, 0].map(|s| colour >> s & 255).into_iter().max().unwrap_or(0) }

const HUES: u8 = 8;

fn other_colours(was: &[f64], is: &[f64]) -> bool {
    was.iter().zip(is).any(|(a, b)| (*a > COLOUR_SEEN && *b < COLOUR_HARDLY_SEEN) || (*b > COLOUR_SEEN && *a < COLOUR_HARDLY_SEEN))
}

fn hue(colour: u32) -> u8 {
    let most = strongest(colour);
    if most < 3 { return 0; }
    [16, 8, 0].iter().enumerate().fold(0, |all, (i, s)| all | (((colour >> s & 255) * 2 > most) as u8) << i)
}

fn lamp(name: &str) -> usize { BUTTONS.iter().find(|b| b.0 == name).map_or(0, |b| b.1 as usize) }

fn remember(shone: &mut VecDeque<(u64, Vec<f32>)>, now: u64, lamps: Vec<f32>) {
    shone.push_back((now, lamps));
    while shone.front().is_some_and(|s| s.0 + DARK_OF_A_BLINK_MS < now) { shone.pop_front(); }
}

fn brightest_of(shone: &VecDeque<(u64, Vec<f32>)>, id: usize) -> f32 { shone.iter().map(|s| s.1[id]).fold(0.0, f32::max) }

impl<'a> Stage<'a> {
    pub fn begin(rules: &'a Rules<'a>) -> Result<Stage<'a>, String> {
        let k = Keyboard::on(&rules.build.package, None, rules.setup)?;
        let mut s = Stage { k, begun: false, rules, partner: StandIn::default(), player: Player::into(rules.folder), meter: rules.limit_us.map(|_| Meter::of(rules.build)).transpose()?, glass: None, late_at: rules.build.symbol("smk_sound").map(|at| at + 4), missed: 0, late: 0, idle: 0, shone: VecDeque::new(), lamps: vec![0.0; smk::NLED], notes: Notes::default(), held: BTreeSet::new(), both_octaves_since: None, page_until: 0, writes_seen: 0, sum: 0, recent: vec![], kept: None, clocks: vec![], beats: vec![], fired: false, only: None, told: Told::default() };
        if rules.linked() { s.partner.join(); }
        s.run_to(rules.starts_us())?;
        s.idle = s.loudest_lately();
        s.begun = true;
        s.missed = s.k.starved();
        s.late = s.late_count();
        if let Some(meter) = &mut s.meter { meter.begin(&mut s.k); }
        if rules.ours() { flash::guard(&mut s.k); }
        s.writes_seen = s.k.writes.len();
        s.told = Told::default();
        if rules.way == 'A' { s.mc("mc clocks-the-ko")?; }
        if rules.linked() { s.mc("mc beats 120")?; }
        if let Some(reader) = &rules.reader { reader.begin()?.look(&mut s.k)?; }
        Ok(s)
    }

    fn mc(&mut self, line: &str) -> Result<(), String> {
        let words: Vec<String> = line.split(' ').map(String::from).collect();
        let now = self.k.microseconds() / 1000;
        self.partner.line(&mut self.k, now, &words).map(|_| ()).map_err(|_| format!("the stand-in does not know \"{line}\""))
    }
    fn late_count(&mut self) -> u32 { self.late_at.map_or(0, |at| self.k.word(at)) }
    fn loudest_lately(&self) -> u32 { let now = self.k.microseconds() / 1000; self.recent.iter().filter(|r| r.0 + QUIET_MS >= now).map(|r| r.1).max().unwrap_or(0) }
    fn brightest(&self, name: &str) -> f32 { brightest_of(&self.shone, lamp(name)) }
    fn planted(&self, check: &str) -> bool { self.fired && self.rules.plant.as_ref().is_some_and(|p| p.is(check)) }
    fn count(&mut self, what: &str) { *self.told.counts.entry(what.into()).or_default() += 1; }
    fn wrong(&mut self, check: &'static str, why: String) {
        if (self.rules.ours() || OF_ANY_FIRMWARE.contains(&check)) && !self.told.has(check) {
            let at_us = self.k.microseconds();
            if self.begun && self.only.is_none() && check != "halt" { let _ = std::fs::write(self.rules.folder.join(format!("random-{check}-{}-{:08x}.png", at_us / 1000, self.sum as u32)), picture::panel(&self.k)); }
            self.told.wrong.push(Wrong { check, at_us, why });
        }
    }

    fn run_to(&mut self, until_us: u64) -> Result<(), String> {
        while self.k.microseconds() < until_us {
            let next = (self.k.microseconds() / 1000 + 1) * 1000;
            let until = next.min(until_us);
            if let Some(mut meter) = self.meter.take() {
                while self.k.microseconds() < until { self.k.run_until((self.k.microseconds() + METER_EVERY_US).min(until))?; meter.look(&mut self.k); }
                self.meter = Some(meter);
            } else { self.k.run_until(until)?; }
            if until == next { self.look(); }
            if self.only.is_some_and(|one| self.told.has(one)) { return Err(ENOUGH.into()); }
        }
        Ok(())
    }
    fn pass(&mut self, ms: u64) -> Result<(), String> { self.run_to(self.k.microseconds() + ms * 1000) }

    fn look(&mut self) {
        let now = self.k.microseconds() / 1000;
        for (at_us, byte) in std::mem::take(&mut self.k.jack_heard) {
            if byte == 0xF8 && self.kept.is_some() { self.clocks.push(at_us); }
            self.notes.jack(byte);
        }
        for heard in std::mem::take(&mut self.k.heard) {
            if heard.bytes.starts_with(&LINK) { self.partner.hear(&mut self.k, &heard.bytes); }
            else if let [status, note, velocity] = heard.bytes[..] { self.partner.note(&mut self.k, &heard.bytes); self.notes.message("USB", status, note, velocity); }
        }
        self.partner.step(&mut self.k, now);
        let sound = self.k.take_sound();
        for v in &sound { self.sum = (self.sum ^ *v as u16 as u64).wrapping_mul(0x100_0000_01B3); }
        self.recent.push((now, sound.iter().map(|v| v.unsigned_abs() as u32).max().unwrap_or(0)));
        if self.recent.len() > 4 * QUIET_MS as usize { self.recent.drain(..2 * QUIET_MS as usize); }
        if let Some(kept) = &mut self.kept { kept.extend(sound); }
        if now % LAMPS_EVERY_MS == 0 {
            let was = std::mem::replace(&mut self.lamps, self.k.m.soc.periph.smk.led_take().to_vec());
            if self.kept.is_some() && was[lamp("GLOBE")] < LAMP_LIT && self.lamps[lamp("GLOBE")] >= LAMP_LIT { self.beats.push(1000 * now); }
            remember(&mut self.shone, now, self.lamps.clone());
        }
        let pads = self.k.pads();
        for colour in pads { self.sum = (self.sum ^ colour as u64).wrapping_mul(0x100_0000_01B3); }
        if let Some(pad) = pads.iter().position(|c| strongest(*c) > BRIGHTEST_PAD) { self.wrong("bright", format!("pad {} shines with {}, more than {BRIGHTEST_PAD}", pad + 1, strongest(pads[pad]))); }
        if self.k.starved() > self.missed { self.wrong("missed", format!("{} blocks came too late for the converter", self.k.starved() - self.missed)); }
        let late = self.late_count().wrapping_sub(self.late);
        if late > 0 && !self.told.has("late") && self.begun { eprintln!("LAB late at {now} ms, held {:?}", self.held); self.states("late"); }
        if late > 0 { self.wrong("late", format!("the firmware counted {late} late blocks")); }
        if let (Some(limit), Some(longest)) = (self.rules.limit_us, self.meter.as_ref().map(Meter::longest_us)) { if longest > limit { self.wrong("longest", format!("a block took {longest:.0} us, more than {limit:.0}")); } }
        self.look_at_the_flash(now);
        if now.is_multiple_of(GLASS_EVERY_MS) { self.look_at_the_glass(); }
    }

    fn look_at_the_glass(&mut self) {
        let Some(mut glass) = self.glass.take() else { return };
        match glass.look(&mut self.k) {
            Ok(wrong) if wrong.is_empty() && !self.planted("glass") => self.glass = Some(glass),
            Ok(wrong) => { eprintln!("LAB glass, held {:?}", self.held); self.states("late");
                for n in 0..60 { self.k.wait(20); let now = glass.look(&mut self.k); let pads: Vec<String> = self.k.pads().iter().map(|c| format!("{c:06x}")).collect(); eprintln!("LAB after {} ms: {} pads {}", 20 * (n + 1), now.map(|w| w.first().cloned().unwrap_or_default().chars().take(110).collect::<String>()).unwrap_or_else(|w| w), pads.join(" ")); }
                self.wrong("glass", if wrong.is_empty() { "a contradiction was planted".into() } else { wrong.join("; ") }); }
            Err(why) => self.wrong("glass", why),
        }
    }

    fn look_at_the_flash(&mut self, now: u64) {
        let both = self.held.contains("OCT-") && self.held.contains("OCT+");
        self.both_octaves_since = if both { self.both_octaves_since.or(Some(now)) } else { None };
        if self.both_octaves_since.is_some_and(|since| now >= since + PAGE_OPENS_AFTER_MS) { self.page_until = now + PAGE_STAYS_MS; }
        let new: Vec<String> = self.k.writes[self.writes_seen..].iter().map(|w| w.sector.map_or("a sector that stayed as it was".into(), |s| format!("{s:#07x}"))).collect();
        self.writes_seen += new.len();
        if !new.is_empty() {
            if now > self.page_until + WRITING_LASTS_MS { self.wrong("writes", format!("written without a wish to store: {}", new.join(", "))); } else { self.count("writes that were asked for"); }
        }
        if let Some(sector) = self.k.touched.iter().next().copied() { self.wrong("guarded", format!("the guarded sector {sector:#07x} was changed")); }
    }

    fn fire(&mut self, control: &str) -> Result<(), String> {
        let rules = self.rules;
        let Some(Plant::Told(check, wanted)) = &rules.plant else { return Ok(()) };
        if control != wanted || self.fired { return Ok(()); }
        self.fired = true;
        match *check {
            "missed" => self.k.m.soc.converter.missed += 1,
            "late" => if let Some(at) = self.late_at { let more = self.k.word(at) + 1; self.k.m.soc.write32(at, more); },
            "longest" => if let Some(meter) = &mut self.meter { meter.pretend(1e6); },
            "writes" | "guarded" => {
                let at_us = self.k.microseconds();
                if *check == "writes" { self.k.writes.push(crate::keyboard::Write { at_us, sector: Some(FREE_SECTOR), operations: 1 }); }
                let flash = &mut self.k.m.soc.flash;
                flash.mem[if *check == "writes" { FREE_SECTOR } else { CALIBRATION }] ^= 1;
                flash.ops += 1;
                flash.revision += 1;
            }
            "bright" => self.k.m.soc.periph.smk.pads[0] = 0x00FF_0000,
            "notes" => self.notes.message("USB", 0x90, 60, 100),
            "halt" => return Err("a halt was planted".into()),
            _ => {}
        }
        Ok(())
    }

    fn step(&mut self, step: &Step) -> Result<(), String> {
        if step.words[0] == "mc" { return self.mc(&step.words.join(" ")); }
        let Some((control, down)) = touched(step) else { return self.player.step(&mut self.k, step) };
        let now = self.k.microseconds() / 1000;
        if down && now <= self.page_until { self.page_until = now + PAGE_STAYS_MS; }
        if lets_go(&control) { if down { self.held.insert(control.clone()); } else { self.held.remove(&control); } }
        if down { self.fire(&control)?; }
        let rules = self.rules;
        match &rules.plant {
            Some(Plant::Told("hangs", wanted)) if *wanted == control && !down => Ok(()),
            Some(Plant::Hand(fault)) => match fault.lets_through(&control, down) { Some(other) => { let moved = moved_to(step, &other); self.player.step(&mut self.k, &moved) } None => Ok(()) },
            _ => self.player.step(&mut self.k, step),
        }
    }

    fn copied(&mut self, work: impl FnOnce(&mut Self) -> Result<String, String>) -> Result<String, String> {
        in_a_copy_of_this_process(|| match { self.glass.take().map(std::mem::forget); work(self) } { Ok(text) => format!("+{text}"), Err(why) => format!("-{why}") }).and_then(|text| if let Some(told) = text.strip_prefix('+') { Ok(told.into()) } else { Err(text[1..].into()) })
    }

    fn sound_with(&mut self, step: Option<&Step>, late: bool, ms: u64) -> Result<Vec<i32>, String> {
        let told = self.copied(|s| {
            s.kept = Some(vec![]);
            s.k.take_sound();
            if late { s.pass(PLANTED_DELAY_MS / 4)?; }
            if let Some(step) = step { s.player.step(&mut s.k, step)?; }
            s.pass(ms)?;
            Ok(s.kept.take().unwrap_or_default().iter().map(i16::to_string).collect::<Vec<_>>().join(" "))
        })?;
        Ok(told.split(' ').filter_map(|v| v.parse().ok()).collect())
    }

    fn pad_with(&mut self, step: Option<&Step>, late: bool, pad: usize) -> Result<Vec<String>, String> {
        let told = self.copied(|s| {
            let mut seen = vec![];
            if let Some(step) = step.filter(|_| !late) { s.player.step(&mut s.k, step)?; }
            for ms in 0..PAD_WATCHED_MS {
                if let Some(step) = step.filter(|_| late && ms == PLANTED_DELAY_MS) { s.player.step(&mut s.k, step)?; }
                s.pass(1)?;
                seen.push((if s.k.pads()[pad] == NEXT_FREE_HINT { 0 } else { s.k.pads()[pad] }).to_string());
            }
            Ok(seen.join(" "))
        })?;
        Ok(told.split(' ').map(String::from).collect())
    }

    fn time_the_answer(&mut self, step: &Step, gap_us: u64) -> Result<(), String> {
        let Some((control, true)) = touched(step) else { return Ok(()) };
        let calm = self.held.iter().all(|h| h.starts_with(['L', 'U'])) && LAMPS_THAT_CHANGE_KEYS.iter().all(|name| self.brightest(name) < LAMP_LIT) && self.k.microseconds() / 1000 > self.page_until;
        if !calm { return Ok(()); }
        let late = |check: &str| matches!(&self.rules.plant, Some(Plant::Told(c, one)) if *c == check && *one == control);
        if let Some(pad) = control.strip_prefix("PAD").and_then(|n| n.parse::<usize>().ok()) {
            let (without, with) = (self.pad_with(None, false, pad - 1)?, self.pad_with(Some(step), late("pad"), pad - 1)?);
            match with.iter().zip(&without).position(|(a, b)| a != b) {
                Some(ms) if ms as u64 >= PAD_ANSWERS_MS => {
                    let colours = |seen: &[String]| { let mut all: Vec<String> = seen.iter().filter_map(|c| c.parse::<u32>().ok()).map(|c| format!("{c:06x}")).collect(); all.dedup(); all.truncate(8); all.join(" ") };
                    self.wrong("pad", format!("the light of {control} answers after {} ms; with the press {}, without {}", ms + 1, colours(&with), colours(&without)));
                }
                Some(_) => self.count("pads that answered in time"),
                None => self.count("pads whose light stayed as it was"),
            }
        } else if step.words[0] == "key" {
            let watched = gap_us / 1000 + KEY_WATCHED_MS;
            let (without, with) = (self.sound_with(None, false, watched)?, self.sound_with(Some(step), late("key"), watched)?);
            match with.iter().zip(&without).position(|(a, b)| a != b) {
                Some(at) => {
                    let after = (at / 2) as f64 / FRAMES_A_MICROSECOND - gap_us as f64;
                    if after > KEY_ANSWERS_US {
                        let loudest = |sound: &[i32]| sound.iter().map(|v| v.abs()).max().unwrap_or(0);
                        let steps: Vec<String> = with.chunks(88).zip(without.chunks(88)).take(60).map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs()).max().unwrap_or(0).to_string()).collect();
                        let there: Vec<String> = without.chunks(88).take(60).map(|a| loudest(a).to_string()).collect();
                        eprintln!("LAB key {control} gap {gap_us} us, held {:?}, apart a ms: {}; without it: {}", self.held, steps.join(" "), there.join(" "));
                        self.states("late");
                        self.wrong("key", format!("{control} sounds {:.1} ms after its second contact; {} loud with it in the first {KEY_WATCHED_MS} ms, {} without, {} apart at most", after / 1000.0, loudest(&with), loudest(&without), with.iter().zip(&without).map(|(a, b)| (a - b).abs()).max().unwrap_or(0)));
                    } else { self.count("keys that answered in time"); }
                }
                None => self.count("keys that changed no sound"),
            }
        }
        Ok(())
    }

    fn hands(&mut self, gestures: &[Gesture], wish: Wish) -> Result<(), String> {
        let from = self.rules.starts_us();
        let mut gap_us = 0;
        for step in flat(gestures) {
            self.run_to(from + step.at_us)?;
            if step.words[0] == "velocity" { gap_us = step.words[1].parse().unwrap_or(0); }
            let check = if step.words[0] == "key" { "key" } else { "pad" };
            let asked = wish.wants(&[check]) && (wish.every_press || (step.at_us / 7).is_multiple_of(ONE_PRESS_IN));
            if asked && self.rules.ours() && !self.told.has(check) { self.time_the_answer(&step, gap_us)?; }
            self.step(&step)?;
        }
        self.pass(20)
    }

    fn tap(&mut self, control: &str) -> Result<(), String> { self.press(control, true)?; self.pass(60)?; self.press(control, false)?; self.pass(100) }
    fn press(&mut self, control: &str, down: bool) -> Result<(), String> {
        let bare = |words: &str| Step { at_us: 0, words: words.split(' ').map(String::from).collect() };
        let shape = if control.starts_with("PAD") { format!("analog 0 {}", 800 * down as u32) } else if control.starts_with(['L', 'U']) && control != "UNDO" { format!("key 0 {}", down as u8) } else { format!("button 0 {}", down as u8) };
        let step = moved_to(&bare(&shape), control);
        self.player.step(&mut self.k, &step)
    }
    fn clear_all(&mut self) -> Result<(), String> {
        self.press("GLOBE", true)?;
        self.pass(LONG_ENOUGH_TO_HOLD_MS)?;
        self.tap("U25")?;
        self.press("GLOBE", false)?;
        self.pass(200)
    }
    fn end_takes(&mut self) -> Result<(), String> {
        self.pass(2 * LAMPS_EVERY_MS)?;
        for _ in 0..TAKES_ENDED_WITHIN {
            if self.lamps[lamp("REC")] < LAMP_BRIGHT { return Ok(()); }
            if self.rules.linked() { self.press("SEQ", true)?; self.pass(LONG_ENOUGH_TO_HOLD_MS)?; }
            self.tap("REC")?;
            if self.rules.linked() { self.press("SEQ", false)?; }
            for _ in 0..BAR_MS / 100 { if self.lamps[lamp("REC")] >= LAMP_BRIGHT { self.pass(100)?; } }
        }
        self.count("takes that did not end");
        Ok(())
    }

    fn look_for_a_while(&mut self) -> Result<String, String> {
        self.pass(SETTLED_MS)?;
        let first = picture::screen_rgb(&self.k);
        let mut moves = vec![false; first.len() / 3];
        let (mut hues, mut lamps) = (vec![BTreeMap::<u8, u32>::new(); smk::NPAD], vec![0f32; smk::NLED]);
        self.kept = Some(vec![]);
        for _ in 0..COMPARED_MS / LAMPS_EVERY_MS {
            self.pass(LAMPS_EVERY_MS)?;
            for (seen, colour) in hues.iter_mut().zip(self.k.pads()) { *seen.entry(if strongest(colour) > FAINT_PAD { hue(colour) } else { 0 }).or_default() += 1; }
            for (all, now) in lamps.iter_mut().zip(&self.lamps) { *all += now * LAMPS_EVERY_MS as f32 / COMPARED_MS as f32; }
            for (i, (now, then)) in picture::screen_rgb(&self.k).chunks_exact(3).zip(first.chunks_exact(3)).enumerate() { if now != then { moves[i] = true; } }
        }
        let sound = self.kept.take().unwrap_or_default();
        let loud = (sound.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / sound.len().max(1) as f64).sqrt();
        let still: Vec<i32> = first.chunks_exact(3).zip(&moves).map(|(p, moves)| if *moves { -1 } else { (p[0] as i32) << 16 | (p[1] as i32) << 8 | p[2] as i32 }).collect();
        let settled: Vec<Vec<f64>> = hues.iter().map(|seen| (0..HUES).map(|hue| f64::from(seen.get(&hue).copied().unwrap_or(0)) * LAMPS_EVERY_MS as f64 / COMPARED_MS as f64).collect()).collect();
        Ok(json!({"hues": settled, "lamps": lamps, "loud": loud, "still": still}).to_string())
    }

    fn clear_and_back(&mut self) -> Result<(), String> {
        self.end_takes()?;
        self.pass(self.page_until.saturating_sub(self.k.microseconds() / 1000) + 500)?;
        if self.k.pads().iter().all(|c| strongest(*c) <= FAINT_PAD) { self.count("clears with nothing to clear"); return Ok(()); }
        let read = |text: String| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string());
        let lost = self.planted("back");
        let stayed = read(self.copied(|s| { s.pass(LONG_ENOUGH_TO_HOLD_MS + 360 + 460)?; s.look_for_a_while() })?)?;
        let back = read(self.copied(|s| { s.clear_all()?; s.pass(300)?; if lost { s.pass(160)?; } else { s.tap("UNDO")?; } s.look_for_a_while() })?)?;
        let mut unlike = vec![];
        for pad in 0..smk::NPAD {
            let of = |one: &Value| (0..HUES as usize).map(|hue| one["hues"][pad][hue].as_f64().unwrap_or(0.0)).collect::<Vec<f64>>();
            if other_colours(&of(&stayed), &of(&back)) { unlike.push(format!("pad {} showed its colours {} of the time and shows them {}", pad + 1, stayed["hues"][pad], back["hues"][pad])); }
        }
        for (name, id) in BUTTONS.iter().filter(|b| !matches!(b.0, "UNDO" | "GLOBE")) {
            let (was, is) = (stayed["lamps"][*id as usize].as_f64().unwrap_or(0.0) as f32, back["lamps"][*id as usize].as_f64().unwrap_or(0.0) as f32);
            if (was - is).abs() > LAMPS_MAY_DIFFER { unlike.push(format!("{name} was lit {was:.2} and is {is:.2}")); }
        }
        let (was, is) = (stayed["loud"].as_f64().unwrap_or(0.0).max(NOISE_FLOOR as f64), back["loud"].as_f64().unwrap_or(0.0).max(NOISE_FLOOR as f64));
        if !(1.0 / LOUDNESS_MAY_DIFFER..LOUDNESS_MAY_DIFFER).contains(&(is / was)) { unlike.push(format!("the sound was {was:.0} loud and is {is:.0}")); }
        let pixel = |of: &Value, i: usize| of["still"][i].as_i64().unwrap_or(-1);
        let pixels = (0..stayed["still"].as_array().map_or(0, Vec::len)).filter(|i| pixel(&stayed, *i) >= 0 && pixel(&back, *i) >= 0 && pixel(&stayed, *i) != pixel(&back, *i)).count();
        if pixels > PIXELS_MAY_DIFFER { unlike.push(format!("{pixels} resting pixels of the screen differ")); }
        if !unlike.is_empty() && std::env::var("SMK37_BACK").is_ok() {
            for (name, clears, wait) in [("stays", false, 0u64), ("back", true, 0)] {
                let v = read(self.copied(|s| {
                    if clears { s.clear_all()?; s.pass(300)?; s.tap("UNDO")?; } else { s.pass(LONG_ENOUGH_TO_HOLD_MS + 360 + 460)?; }
                    s.pass(wait)?;
                    let mut line = String::new();
                    s.states(&name.replace(' ', "_"));
                    for _ in 0..40 { s.pass(100)?; line += &format!("{:x}", s.k.pads().iter().map(|c| strongest(*c)).max().unwrap_or(0) / 16); }
                    let shot = s.look_for_a_while()?;
                    Ok(json!({"look": shot, "line": line}).to_string())
                })?)?;
                let look = read(v["look"].as_str().unwrap_or("{}").to_string())?;
                let lamps: Vec<String> = BUTTONS.iter().map(|(name, id)| (name, look["lamps"][*id as usize].as_f64().unwrap_or(0.0))).filter(|l| l.1 > 0.01).map(|(name, v)| format!("{name}={v:.2}")).collect();
                let pixels = (0..stayed["still"].as_array().map_or(0, Vec::len)).filter(|i| pixel(&stayed, *i) >= 0 && pixel(&look, *i) >= 0 && pixel(&stayed, *i) != pixel(&look, *i)).collect::<Vec<_>>();
                eprintln!("LAB {name}: loud {:.0}, hues {}, lamps {}, pads {}, {} pixels unlike{}", look["loud"].as_f64().unwrap_or(0.0), look["hues"], lamps.join(" "), v["line"], pixels.len(), pixels.first().map_or(String::new(), |i| format!(" x {}..{} y {}..{}", pixels.iter().map(|i| i % 240).min().unwrap_or(0), pixels.iter().map(|i| i % 240).max().unwrap_or(0), i / 240, pixels.last().unwrap_or(&0) / 240)));
            }
        }
        if unlike.is_empty() { self.count("clears that came back the same"); } else { self.wrong("back", format!("after CLEAR ALL and <: {}", unlike.join("; "))); }
        Ok(())
    }

    fn end_what_is_latched(&mut self) -> Result<(), String> {
        self.pass(DARK_OF_A_BLINK_MS)?;
        if self.brightest("REP") >= LAMP_LIT { self.tap("REP")?; }
        let far = self.rules.linked() && self.brightest("BT") >= LAMP_BRIGHT;
        if far { self.tap("BT")?; self.pass(DARK_OF_A_BLINK_MS)?; }
        for _ in 0..SOUNDS_WITH_KEYS {
            if self.brightest("ARP") >= LAMP_BRIGHT { self.tap("ARP")?; self.pass(DARK_OF_A_BLINK_MS)?; }
            if self.brightest("ARP") < LAMP_LIT { break; }
            self.tap("PATCH")?;
            self.pass(DARK_OF_A_BLINK_MS)?;
        }
        if far { self.tap("BT")?; self.pass(DARK_OF_A_BLINK_MS)?; }
        Ok(())
    }

    fn end_and_be_silent(&mut self) -> Result<(), String> {
        self.pass(self.page_until.saturating_sub(self.k.microseconds() / 1000))?;
        self.end_takes()?;
        self.end_what_is_latched()?;
        self.clear_all()?;
        if self.rules.linked() {
            self.pass(DARK_OF_A_BLINK_MS)?;
            if (LAMP_LIT..LAMP_BRIGHT).contains(&self.lamps[lamp("SEQ")]) { self.tap("SEQ")?; self.pass(SLOWEST_BAR_MS)?; }
        }
        self.tap("FX")?;
        for name in ["FB", "KB"] { if self.lamps[lamp(name)] >= LAMP_BRIGHT { self.tap(name)?; } }
        let until = self.k.microseconds() / 1000 + LONGEST_TAIL_MS;
        let quiet = (2 * self.idle).max(NOISE_FLOOR);
        self.pass(QUIET_MS + 100)?;
        while self.loudest_lately() > quiet && self.k.microseconds() / 1000 < until { self.pass(100)?; }
        let left = self.loudest_lately();
        if left > quiet && self.falls()? { self.count("ends in a tail longer than half a minute"); }
        else if left > quiet {
            let lit: Vec<&str> = BUTTONS.iter().filter(|b| self.lamps[b.1 as usize] >= LAMP_LIT).map(|b| b.0).collect();
            self.wrong("hangs", format!("{} s after all was let go and cleared it still sounds, {left} loud; lit are {}", LONGEST_TAIL_MS / 1000, lit.join(" ")));
            self.states("hangs");
            let _ = self.copied(|s| { s.states("0"); s.clear_all()?; s.states("1"); s.tap("BT")?; s.pass(DARK_OF_A_BLINK_MS)?; s.states("2"); s.press("GLOBE", true)?; s.pass(LONG_ENOUGH_TO_HOLD_MS)?; s.states("3"); s.press("U25", true)?; s.pass(60)?; s.states("4"); s.press("U25", false)?; s.pass(100)?; s.press("GLOBE", false)?; s.pass(200)?; s.states("5"); s.tap("BT")?; s.pass(2000)?; s.states("6"); Ok(String::new()) });
            for act in ["nothing"] {
                let told = self.copied(|s| {
                    match act { "nothing" => {}, "clear" => s.clear_all()?, "backplay" => { s.press("UNDO", true)?; s.pass(60)?; s.tap("PLAY")?; s.press("UNDO", false)?; }, name => s.tap(name)? }
                    s.pass(500)?;
                    let rgb = picture::screen_rgb(&s.k);
                    let shot: String = (0..120 * 120).map(|i| { let at = (i / 120 * 2 * 240 + i % 120 * 2) * 3; format!("{:x}", (rgb[at] as u32 + rgb[at + 1] as u32 + rgb[at + 2] as u32) / 3 / 16) }).collect();
                    s.pass(4000)?;
                    let lit: Vec<&str> = BUTTONS.iter().filter(|b| s.lamps[b.1 as usize] >= LAMP_LIT).map(|b| b.0).collect();
                    Ok(format!("{} loud, lit {}, pads {}, SHOT {shot}", s.loudest_lately(), lit.join(" "), s.k.pads().iter().filter(|c| strongest(**c) > FAINT_PAD).count()))
                })?;
                eprintln!("LAB {act}: {told}");
            }
            if self.only.is_none() {
                self.kept = Some(vec![]);
                self.pass(COMPARED_MS)?;
                let _ = std::fs::write(self.rules.folder.join(format!("random-hangs-{:08x}.wav", self.sum as u32)), crate::wav::file(&self.kept.take().unwrap_or_default(), 2, WAV_RATE));
            }
        } else { self.count("ends in silence"); }
        let on: Vec<String> = self.notes.sounding.keys().map(|(port, channel, note)| format!("note {note} on channel {} of {port}", channel + 1)).collect();
        if on.is_empty() { self.count("ends with every note off"); } else { self.wrong("notes", format!("never ended: {}", on.join(", "))); }
        Ok(())
    }

    fn states(&mut self, tag: &str) {
        for name in ["instrument", "rig", "live"] {
            let (Some(at), Some(size)) = (self.rules.build.symbol(name), self.rules.build.size_of(name)) else { eprintln!("LAB no symbol {name}"); continue };
            let bytes: Vec<u8> = (0..size).map(|i| self.k.m.soc.read8(at + i)).collect();
            let _ = std::fs::write(self.rules.folder.join(format!("state-{tag}-{name}.bin")), bytes);
        }
    }

    fn loudest_in(&mut self, for_ms: u64) -> Result<u32, String> {
        let mut most = 0;
        for _ in 0..for_ms / QUIET_MS { self.pass(QUIET_MS)?; most = most.max(self.loudest_lately()); }
        Ok(most)
    }

    fn falls(&mut self) -> Result<bool, String> {
        let first = self.loudest_in(TAIL_FELT_MS)?;
        self.pass(TAIL_FALLS_MS - TAIL_FELT_MS)?;
        Ok((self.loudest_in(TAIL_FELT_MS)? as f32) < first as f32 * TAIL_FALLS_TO)
    }

    fn loop_in_its_place(&mut self) -> Result<(), String> {
        self.press("PAD1", true)?;
        self.pass(60)?;
        self.press("PAD1", false)?;
        self.tap("L1")?;
        self.pass(BEAT_MS * BEATS_OF_THE_LOOP - 160)?;
        self.tap("PAD1")?;
        self.pass(3 * BEAT_MS)?;
        self.clocks.clear();
        self.beats.clear();
        self.kept = Some(vec![]);
        self.pass((ROUNDS as u64 + 2) * BEAT_MS * BEATS_OF_THE_LOOP)?;
        let mut sound: Vec<f32> = self.kept.take().unwrap_or_default().chunks_exact(2).map(|two| two[0] as f32 + two[1] as f32).collect();
        if self.planted("place") { let at = sound.len() / 2; sound.drain(at..at + PLANTED_SHIFT_FRAMES); }
        let (clocks, beats) = (std::mem::take(&mut self.clocks), std::mem::take(&mut self.beats));
        centred(&mut sound);
        if loudest(&sound) <= (2 * self.idle).max(NOISE_FLOOR) as f32 { self.count("loops too soft to be measured"); return Ok(()); }
        let round = (BEAT_MS * BEATS_OF_THE_LOOP * 1000) as f64 * FRAMES_A_MICROSECOND;
        let (length, alike) = best_lag(&sound, round as usize, LAG_REACH);
        if alike < ALIKE_ABOVE { self.count("loops too changed to be measured"); return Ok(()); }
        let (last, _) = best_lag(&sound, ROUNDS * length, LAG_REACH);
        let exactly = last as f64 / ROUNDS as f64;
        for n in 1..ROUNDS {
            let place = (n as f64 * exactly).round() as usize;
            let (lag, alike) = best_lag(&sound, place, LAG_REACH);
            if alike > ALIKE_ABOVE && lag.abs_diff(place) > A_BLOCK_AND_ONE { self.wrong("place", format!("round {n} of the loop comes {} samples from its place, one round has {exactly:.1}", lag as i64 - place as i64)); }
        }
        self.count("loops that were measured");
        let whole = CLOCKS_A_BEAT * beats_in(exactly / FRAMES_A_MICROSECOND, &beats).unwrap_or(BEATS_OF_THE_LOOP as usize);
        if self.rules.way == 'S' || clocks.len() <= whole * (ROUNDS - 1) { return Ok(()); }
        let planted = if self.planted("clock") { 10_000.0 } else { 0.0 };
        let ticked = (clocks[whole * (ROUNDS - 1)] - clocks[0]) as f64 + planted;
        let played = exactly * (ROUNDS - 1) as f64 / FRAMES_A_MICROSECOND;
        self.count("loops measured against the clock");
        if (ticked - played).abs() > CLOCK_MAY_DIFFER_US { self.wrong("clock", format!("{} rounds of the loop last {:.1} ms, their clocks {:.1} ms", ROUNDS - 1, played / 1000.0, ticked / 1000.0)); }
        Ok(())
    }

    fn twice(&mut self, gestures: &[Gesture]) -> Result<(), String> {
        let mut once = |second: bool| self.copied(|s| { s.hands(gestures, Wish::just("same"))?; if second && s.planted("same") { s.sum ^= 1; } Ok(s.sum.to_string()) });
        let (first, second) = (once(false), once(true));
        if first != second { self.wrong("same", "the same presses gave another sound or other lights".into()); } else { self.count("plays that were the same twice"); }
        Ok(())
    }

    fn all(&mut self, gestures: &[Gesture], wish: Wish, alone: bool) -> Result<(), String> {
        if alone && self.rules.ours() && (wish.only == Some("same") || wish.only.is_none() && gestures.len().is_multiple_of(4)) { self.twice(gestures)?; }
        if wish.only == Some("same") { return Ok(()); }
        self.hands(gestures, wish)?;
        if !self.rules.ours() { return self.pass(1000); }
        if alone && wish.wants(&["back"]) { self.clear_and_back()?; }
        if wish.only.is_some_and(|one| ENDS_WITH_THE_HANDS.contains(&one)) { return Ok(()); }
        self.end_and_be_silent()?;
        if wish.wants(&["place", "clock", "missed", "late", "longest"]) { self.loop_in_its_place()?; }
        Ok(())
    }

    fn told_after(&mut self, gestures: &[Gesture], wish: Wish, alone: bool) -> Told {
        self.only = wish.only;
        if let Some(reader) = self.rules.reader.as_ref().filter(|_| wish.wants(&["glass"])) {
            match reader.begin() { Ok(glass) => self.glass = Some(glass), Err(why) => return Told::halted(why) }
        }
        let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.all(gestures, wish, alone))).unwrap_or_else(|why| Err(crate::reason(why)));
        if let Err(why) = end.or_else(|why| if why == ENOUGH { Ok(()) } else { Err(why) }) { self.wrong("halt", why); }
        std::mem::take(&mut self.told)
    }

    pub fn starts_us(&self) -> u64 { self.rules.starts_us() }
    pub fn starts_anew(&self) -> bool { self.rules.setup.examine.is_some() }

    pub fn play(&mut self, gestures: &[Gesture], wish: Wish) -> Told {
        if self.rules.setup.examine.is_some() { return Stage::begin(self.rules).map_or_else(Told::halted, |mut fresh| fresh.told_after(gestures, wish, false)); }
        let told = in_a_copy_of_this_process(|| self.told_after(gestures, wish, true).as_json());
        told.map_or_else(Told::halted, |text| Told::read(&text).unwrap_or_else(|| Told::halted("the play told nothing that can be read".into())))
    }
}

fn centred(sound: &mut [f32]) {
    let middle = sound.iter().sum::<f32>() / sound.len().max(1) as f32;
    for v in sound { *v -= middle; }
}

fn loudest(sound: &[f32]) -> f32 { sound.iter().fold(0.0, |most, v| most.max(v.abs())) }

fn beats_in(round_us: f64, beats: &[u64]) -> Option<usize> {
    let (first, last) = (beats.first()?, beats.last()?);
    if beats.len() < 2 { return None; }
    let one = (last - first) as f64 / (beats.len() - 1) as f64;
    Some((round_us / one).round() as usize).filter(|n| *n > 0)
}

fn best_lag(sound: &[f32], around: usize, reach: usize) -> (usize, f32) {
    let window = sound.len().saturating_sub(around + reach).min(around.max(1)).min(LONGEST_WINDOW);
    if window < 1000 { return (around, 0.0); }
    let start = &sound[..window];
    let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
    let mine = power(start);
    let alike = |lag: usize| { let there = &sound[lag..lag + window]; let theirs = power(there); if mine < 1.0 || theirs < 1.0 { 0.0 } else { start.iter().zip(there).map(|(a, b)| a * b).sum::<f32>() / (mine * theirs).sqrt() } };
    let from = around.saturating_sub(reach);
    (from..=around + reach).map(|lag| (lag, alike(lag))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((around, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_seen_as_good_as_never_is_no_other_picture() {
        assert!(!other_colours(&[0.11, 0.0, 0.89], &[0.09, 0.0, 0.91]) && !other_colours(&[1.0, 0.0], &[1.0, 0.0]));
        assert!(other_colours(&[0.0, 0.0, 1.0], &[1.0, 0.0, 0.0]) && other_colours(&[0.5, 0.0, 0.5], &[0.0, 0.0, 1.0]) && other_colours(&[1.0, 0.0], &[0.8, 0.2]));
    }

    #[test]
    fn a_shifted_round_is_found_to_the_sample() {
        let hit = |at: usize, i: usize| if i >= at { (-((i - at) as f32) / 900.0).exp() * ((i - at) as f32 * 0.03).sin() * 9000.0 } else { 0.0 };
        let sound: Vec<f32> = (0..80_000).map(|i| hit(500, i) + hit(9000, i) + hit(20_503, i) + hit(29_003, i)).collect();
        let (lag, alike) = best_lag(&sound, 20_000, 200);
        assert_eq!(lag, 20_003);
        assert!(alike > 0.99);
        assert_eq!(best_lag(&vec![0.0; 80_000], 20_000, 200).1, 0.0);
    }

    #[test]
    fn a_hiss_beside_the_middle_is_no_loop() {
        let mut sound: Vec<f32> = (0..80_000).map(|i| (i * 7919 % 5) as f32 - 5.0).collect();
        centred(&mut sound);
        assert!(loudest(&sound) < 4.0 && sound.iter().sum::<f32>().abs() < 80.0);
    }

    #[test]
    fn the_beats_of_a_round_are_those_its_lamp_shows() {
        let every = |us: u64| (0..20).map(|n| n * us / 40_000 * 40_000).collect::<Vec<_>>();
        assert_eq!(beats_in(2_000_000.0, &every(500_000)), Some(4));
        assert_eq!(beats_in(2_000_000.0, &every(250_000)), Some(8));
        assert_eq!((beats_in(2_000_000.0, &[]), beats_in(2_000_000.0, &[40_000])), (None, None));
    }

    #[test]
    fn a_note_without_its_end_stays_in_the_book() {
        let mut notes = Notes::default();
        for byte in [0x90, 60, 100, 62, 90, 0xF8, 60, 0] { notes.jack(byte); }
        assert_eq!(notes.sounding.keys().collect::<Vec<_>>(), [&("the jack", 0, 62)]);
        notes.message("USB", 0x91, 40, 1);
        notes.message("USB", 0x81, 40, 0);
        notes.message("the jack", 0xB0, 123, 0);
        assert!(notes.sounding.is_empty());
    }

    #[test]
    fn colours_are_told_apart_and_dim_is_dark() {
        assert_eq!([0x300000, 0x003000, 0x202000, 0x010101, 0].map(hue), [1, 2, 3, 0, 0]);
    }

    #[test]
    fn a_lamp_that_blinks_is_lit_in_its_dark_half_and_one_put_out_is_not() {
        let slowest_half_ms = 60_000 / 40 / 2;
        let mut shone = VecDeque::new();
        for now in (0..8 * slowest_half_ms).step_by(LAMPS_EVERY_MS as usize) {
            remember(&mut shone, now, vec![(now / slowest_half_ms).is_multiple_of(2) as u8 as f32]);
            assert!(brightest_of(&shone, 0) >= LAMP_BRIGHT, "at {now} ms");
        }
        let out = 8 * slowest_half_ms;
        for now in (out..=out + DARK_OF_A_BLINK_MS).step_by(LAMPS_EVERY_MS as usize) { remember(&mut shone, now, vec![0.0]); }
        assert!(brightest_of(&shone, 0) < LAMP_LIT);
    }

    #[test]
    fn a_planted_fault_is_a_check_or_a_hand() {
        assert_eq!(Plant::read("writes PAD3"), Ok(Plant::Told("writes", "PAD3".into())));
        assert_eq!(Plant::read("swallow U5"), Ok(Plant::Hand(Fault::Swallow("U5".into()))));
        assert!(Plant::read("nothing PAD3").is_err() && Plant::read("writes").is_err());
    }

    #[test]
    fn what_a_copy_tells_is_read_back() {
        let told = Told { wrong: vec![Wrong { check: "hangs", at_us: 7, why: "it sounds".into() }], counts: [("x".to_string(), 3)].into() };
        let back = Told::read(&told.as_json()).unwrap();
        assert_eq!((back.wrong, back.counts), (told.wrong, told.counts));
    }
}
