use crate::cases::number;
use crate::hear::{at_places, cents, Around, Certainty, Drum, Reach, Sound, MEASURES, RATE, SILENT_BELOW_DB};
use std::collections::HashMap;

const ROUND_MS: f32 = 2000.0;
const SHORTEST_ROUND_MS: f32 = 1000.0;
const A_COURSE_OF_ITS_OWN_DB: f32 = 2.0;
const SURELY: &[Certainty] = &[Certainty::Yes];
const NOT_EXCLUDED: &[Certainty] = &[Certainty::Yes, Certainty::Unsure];
const POSSIBLY: &[Certainty] = &[Certainty::Yes, Certainty::Unsure, Certainty::SomethingStruck];
const REST_STEP_MS: f32 = 250.0;

fn rests_after(there: &[bool], whole: f32, end: f32) -> (bool, String) {
    let round = there.len();
    let gap = (0..round).map(|i| (0..round).take_while(|n| !there[(i + n) % round]).count()).max().unwrap_or(0) as f32 * REST_STEP_MS;
    let rest = (whole - end).max(0.0);
    (there.iter().any(|t| *t) && gap >= rest - REST_STEP_MS && gap <= rest + 3.0 * REST_STEP_MS, format!("longest rest {gap:.0} of {whole:.0} ms"))
}

fn fits_round(found: &[f32], places: &[f32], length: f32) -> bool {
    found.iter().any(|zero| places.iter().all(|p| found.iter().any(|f| { let off = (f - zero - p).rem_euclid(length); off < 12.0 || off > length - 12.0 })))
}

pub struct Judge<'a> { pub around: &'a Around, pub last: &'a Sound, pub drum: &'a dyn Fn(&str) -> (&'a Drum, bool) }

impl Judge<'_> {
    fn struck(&self, what: &str, key: &str, counted: &[Certainty]) -> Vec<f32> {
        if what == "drum" {
            let (drum, as_it_stands) = (self.drum)(key);
            return self.around.strikes_of(drum, as_it_stands).into_iter().filter(|s| counted.contains(&s.1)).map(|s| s.0).collect();
        }
        let kicks = self.struck("drum", "L1", if counted == SURELY { NOT_EXCLUDED } else { SURELY });
        self.around.notes().into_iter().filter(|o| kicks.iter().all(|k| (k - o).abs() > 12.0)).collect()
    }
    pub fn kicks(&self) -> Vec<f32> { self.around.inside(&self.struck("drum", "L1", SURELY)) }
    pub fn judge_strikes(&self, w: &[String], certain: bool) -> Verdict {
        let a = self.around;
        let struck = |what: &str, key: &str| self.struck(what, key, if certain { SURELY } else { POSSIBLY });
        let against = |what: &str, key: &str| self.struck(what, key, if certain { NOT_EXCLUDED } else { SURELY });
        let counted = if certain { SURELY } else { NOT_EXCLUDED };
        let told = |found: &[f32], right: Result<(), String>, by_rounds: bool, also: Vec<f32>| {
            let reach = a.reach(by_rounds);
            let others = if also.is_empty() { String::new() } else { format!(", in no named place {also:.0?}") };
            let why = format!("{} heard at {found:.0?} of 0 to {:.0} ms{others}; judged {}", right.as_ref().err().cloned().unwrap_or_default(), a.length(), reach_in_words(reach));
            Verdict { right: right.is_ok(), why, reach: Some(reach), also }
        };
        let plain = |right: bool, why: String| Verdict { right, why, reach: None, also: vec![] };
        let numbers = |from: usize| w[from..].iter().map(|x| number(x)).collect::<Vec<f32>>();
        let since = |found: &[f32], places: &[f32]| found.iter().map(|f| f - places[0]).collect::<Vec<f32>>();
        let old = |right: bool| if right { Ok(()) } else { Err(String::new()) };
        match (w[1].as_str(), w[2].as_str()) {
            ("has", what) if w.get(4).is_some_and(|x| x == "at") => {
                let (places, kicks, found) = (numbers(5), a.inside(&struck("drum", "L1")), struck(what, &w[3]));
                let inside = a.inside(&found);
                let (rounds, zeros) = (a.goes_round(ROUND_MS), if kicks.is_empty() { since(&inside, &places) } else { kicks.clone() });
                let right = if rounds {
                    a.in_places(&found, &zeros, &places, a.length(), 14.0)
                } else {
                    old(kicks.iter().any(|zero| places.iter().all(|p| inside.iter().any(|f| { let off = (f - zero - p).rem_euclid(ROUND_MS); off < 14.0 || off > ROUND_MS - 14.0 })))
                        || kicks.is_empty() && fits_round(&inside, &places.iter().map(|p| p - places[0]).collect::<Vec<_>>(), ROUND_MS))
                };
                let also = if rounds { a.out_of_place(&found, &zeros, &places, a.length(), 14.0) } else { vec![] };
                let verdict = told(&found, right, rounds, also);
                Verdict { why: format!("{}, kick at {kicks:.0?}", verdict.why), ..verdict }
            }
            ("has", "drum") if w.get(4).is_some_and(|x| x == "until") => {
                let found = a.inside(&self.struck("drum", &w[3], counted));
                let there: Vec<bool> = (0..(a.length() / REST_STEP_MS) as usize).map(|i| found.iter().any(|at| (at / REST_STEP_MS) as usize == i)).collect();
                let (right, why) = rests_after(&there, a.length(), number(&w[5]));
                plain(right, format!("{why}, struck at {found:.0?}"))
            }
            ("dips", _) => {
                let kicks = a.inside(&self.struck(&w[5], &w[6], counted));
                let deep = self.last.dips_after(&kicks);
                plain(!deep.is_empty() && deep.iter().all(|d| *d >= number(&w[3])), format!("dips of {deep:.1?} dB, struck at {kicks:.0?}"))
            }
            (verb @ ("has" | "lacks"), what) => {
                let found = a.inside(&if verb == "has" { struck(what, &w[3]) } else { against(what, &w[3]) });
                plain(found.is_empty() == (verb == "lacks"), format!("heard at {found:.0?}"))
            }
            ("onsets", "at") => {
                let (places, found) = (numbers(3), a.strikes());
                let (inside, rounds) = (a.inside(&found), a.goes_round(ROUND_MS));
                let zeros = since(&inside, &places);
                let also = if rounds { a.out_of_place(&found, &zeros, &places, a.length(), 12.0) } else { vec![] };
                let strays: Vec<f32> = also.iter().cloned().filter(|at| a.grows_louder_at(*at)).collect();
                let right = if rounds { a.in_places(&found, &zeros, &places, a.length(), 12.0).and_then(|()| if strays.is_empty() { Ok(()) } else { Err(format!("struck out of place at {strays:.0?}")) }) } else { old(fits_round(&inside, &places, ROUND_MS) || at_places(&inside, &places)) };
                told(&found, right, rounds, also)
            }
            ("repeats", _) => { let found = a.strikes(); told(&found, a.comes_again(&found, number(&w[3])), true, vec![]) }
            ("onsets", count) if w[3] == "in" => {
                let (found, kicks) = (a.inside(&struck("key", "U1")), a.inside(&struck("drum", "L1")));
                let clear = found.iter().all(|f| kicks.iter().all(|k| (f - k).abs() > 60.0));
                plain(clear && (found.len() as f32 - number(count)).abs() <= 1.0, format!("{} notes at {found:.0?}, kick at {kicks:.0?}", found.len()))
            }
            (_, count) => {
                let (found, strays) = if w.len() > 5 { (struck(&w[6], &w[7]), against(&w[6], &w[7])) } else { (a.strikes(), a.strikes()) };
                let (count, gap) = (number(count) as usize, number(&w[4]));
                told(&found, a.steady_but_for(&found, &strays, count, gap), a.is_rounds_of(count, gap), vec![])
            }
        }
    }
}

pub struct Verdict { pub right: bool, pub why: String, pub reach: Option<Reach>, pub also: Vec<f32> }

pub fn reach_in_words(reach: Reach) -> &'static str {
    match reach { Reach::BothEnds => "past both ends", Reach::EndOnly => "past the end only", Reach::RecordingAlone => "on the recording alone" }
}

pub fn asks_for_strikes(w: &[String]) -> bool {
    let word = |i: usize| w.get(i).map_or("", String::as_str);
    word(1) == "onsets" || word(1) == "repeats" && number(word(3)) >= SHORTEST_ROUND_MS || matches!(word(1), "has" | "lacks") && (word(4) == "at" || word(2) == "drum") || word(1) == "dips" && word(4) == "after"
}

fn note_tone(name: &str) -> f32 {
    let split = name.find(|c: char| c.is_ascii_digit()).unwrap_or_else(|| panic!("{name} is no note: write C3 or D#3"));
    let step = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"].iter().position(|n| *n == &name[..split]).unwrap_or_else(|| panic!("{name} is no note: write C3 or D#3"));
    440.0 * 2f32.powf((step as f32 - 9.0) / 12.0 + number(&name[split..]) - 4.0)
}

pub struct Ears<'a> { pub recordings: &'a HashMap<String, Vec<Sound>>, pub sides: &'a HashMap<String, Sound>, pub pressed: &'a HashMap<String, f32>, pub base: f32 }

impl Ears<'_> {
    fn key_tone(&self, key: &str) -> f32 { self.base * 2f32.powf((number(&key[1..]) - 1.0) / 12.0) }
    fn has(&self, s: &Sound, what: &str, key: &str) -> bool {
        if what == "note" { s.has_tone(note_tone(key)) } else if what == "key" { s.has_tone(self.key_tone(key)) } else { !s.onsets().is_empty() }
    }
    fn compared(&self, w: &[String], from: f32) -> (bool, String) {
        let unit = MEASURES.iter().find(|m| m.0 == w[1]).map_or("", |m| m.1);
        let cut = |s: &Sound| if from > 0.0 { s.part(from, 1e9) } else { s.clone() };
        let silence_meant = w[1] == "level" && w.ends_with(&["or".into(), "silent".into()]);
        let quiet = if w[2] == "under" { &w[0] } else { &w[3] };
        let of = |name: &String| self.recordings.get(name).and_then(|r| r.last()).map(cut).and_then(|s| if silence_meant && w[2] != "like" && std::ptr::eq(name, quiet) && !s.0.is_empty() && s.silent() { Some(SILENT_BELOW_DB) } else { s.measure(&w[1], &self.sides.get(name).map(cut).unwrap_or_default()) });
        let (Some(now), Some(then)) = (of(&w[0]), of(&w[3])) else { let told = |of: Option<f32>| of.map_or("silent or without a clear value".into(), |v| format!("{v:.2} {unit}")); return (false, format!("{} against {}", told(of(&w[0])), told(of(&w[3])))) };
        let bound = |word: &str| w.iter().position(|x| x == word).and_then(|i| w.get(i + 1)).map(|x| number(x));
        let by = if w[2] == "under" { then - now } else { now - then };
        let right = match w[2].as_str() {
            "like" => bound("within").is_some_and(|within| by.abs() <= within),
            _ => bound("by").is_some_and(|least| by >= least) && bound("to").map_or(true, |most| by <= most),
        };
        (right, format!("{now:.2} against {then:.2} {unit}, {:+.2}", now - then))
    }
    pub fn judged(&self, w: &[String]) -> (bool, String) {
        let all = self.recordings.get(&w[0]).cloned().unwrap_or_default();
        let Some(a) = all.last().cloned() else { return (false, "nothing recorded under this name".into()) };
        let after = |name: &str| w.iter().position(|x| x == name).map(|i| number(&w[i + 1]));
        let from = after("from").unwrap_or(0.0);
        let cut = |s: &Sound| if from > 0.0 { s.part(from, 1e9) } else { s.clone() };
        let other = |i: usize| self.recordings.get(&w[i]).and_then(|r| r.last()).map(|s| cut(s)).unwrap_or_default();
        let s = cut(&a);
        match (w[1].as_str(), w.get(2).map(String::as_str).unwrap_or("")) {
            (what, "over" | "under" | "like") if MEASURES.iter().any(|m| m.0 == what) => self.compared(w, from),
            ("sound", _) => (!s.silent(), format!("{:.0} dB", s.loudness())),
            ("silent", _) => (s.silent(), format!("{:.0} dB", s.loudness())),
            ("never", _) => (s.peak() < 0.999, format!("peak {:.3}", s.peak())),
            ("all-different", _) => {
                let near: Vec<String> = (0..all.len()).flat_map(|i| (0..i).map(move |j| (i, j))).filter(|&(i, j)| all[i].far_from(&all[j]) < 1.5 && all[i].course_apart(&all[j]) < A_COURSE_OF_ITS_OWN_DB).map(|(i, j)| format!("{} and {}", j + 1, i + 1)).collect();
                (near.is_empty(), format!("alike: {near:?}"))
            }
            ("starts", _) => {
                let first = a.0.iter().position(|v| v.abs() > 0.003).map(|i| i as f32 * 1000.0 / RATE);
                let late = first.map(|f| f - self.pressed.get(&w[0]).cloned().unwrap_or(0.0));
                (late.map_or(false, |l| l <= number(&w[3])), format!("{late:?} ms after the key"))
            }
            ("moves", "more") => { let b = other(4); (s.movement() > b.movement() + 1.0, format!("{:.1} against {:.1} dB", s.movement(), b.movement())) }
            ("moves", _) => (s.colour_moves() > 0.15 || s.movement() > 1.5, format!("colour {:.2} octaves, level {:.1} dB", s.colour_moves(), s.movement())),
            ("louder" | "quieter", _) => {
                let level = |s: &Sound| after("above").map_or_else(|| s.loudness(), |hz| s.above(hz));
                let (x, y) = (level(&s), level(&other(3)));
                let by = after("by").unwrap_or(1.0);
                (if w[1] == "louder" { x - y >= by } else { y - x >= by }, format!("{x:.1} against {y:.1} dB"))
            }
            ("brighter" | "darker", _) => { let (x, y) = (s.brightness(), other(3).brightness()); (if w[1] == "brighter" { x > y * 1.05 } else { x < y / 1.05 }, format!("{x:.0} against {y:.0} Hz")) }
            ("thinner", _) => { let (x, y) = (s.lows(), other(3).lows()); (x < y - 3.0, format!("lows {x:.1} against {y:.1} dB")) }
            ("same", _) if s.silent() || other(3).silent() => (false, "silence is not the same as anything".into()),
            ("same", _) => { let far = s.far_from(&other(3)); (far < 2.5, format!("{far:.1} dB apart")) }
            ("differs", _) => { let far = s.far_from(&other(3)); (far > 1.5, format!("{far:.1} dB apart")) }
            ("pitch", "any") => (s.pitch().is_some(), "no pitch".into()),
            ("pitch", wanted) => {
                let base = if w.len() > 4 { other(4).pitch().map(|p| p * 2f32.powf(number(wanted) / 12.0)) } else { Some(number(wanted)) };
                let found = s.pitch();
                (found.zip(base).map_or(false, |(f, b)| cents(f, b).abs() <= 30.0), format!("heard {found:?}, wanted {base:?} Hz"))
            }
            ("in", _) => {
                let root = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"].iter().position(|n| *n == w[3]).unwrap_or(0) as i32;
                let found = s.pitch();
                let note = found.map(|f| (cents(f, 261.63) / 100.0).round() as i32 - root);
                (note.map_or(false, |n| [0, 2, 3, 5, 7, 8, 10].contains(&n.rem_euclid(12))), format!("heard {found:?} Hz"))
            }
            ("onsets", _) => (false, "it is silent".into()),
            ("has", _) if a.silent() => (false, "it is silent".into()),
            (verb @ ("has" | "lacks"), what) => {
                let key = &w[3];
                match w.get(4).map(String::as_str) {
                    Some("until") if verb == "has" => {
                        let end = number(&w[5]);
                        let whole = a.0.len() as f32 * 1000.0 / RATE;
                        let there: Vec<bool> = (0..(whole / REST_STEP_MS) as usize).map(|i| self.has(&a.part(i as f32 * REST_STEP_MS, (i + 1) as f32 * REST_STEP_MS), what, key)).collect();
                        rests_after(&there, whole, end)
                    }
                    _ => { let there = self.has(&a, what, key); (there == (verb == "has"), format!("there: {there}")) }
                }
            }
            ("rises", _) => {
                let over = number(&w[3]);
                let (early, late) = (a.part(20.0, 120.0).loudness(), a.part(over, over + 100.0).loudness());
                (late > early + 3.0, format!("{early:.1} dB at first, {late:.1} dB later"))
            }
            ("repeats", _) => {
                let found = a.onsets();
                let gap = number(&w[3]);
                let swells = a.swells(gap);
                let steady = |found: &[f32], off: f32| found.len() >= 3 && found.windows(2).take(3).all(|p| (p[1] - p[0] - gap).abs() < off);
                (steady(&found, 10.0) || steady(&swells, 12.5), format!("heard at {found:.0?}, level rises at {swells:.0?}"))
            }
            ("dips", _) if w.get(4).is_some_and(|x| x == "after") => (false, "it is silent".into()),
            ("dips", _) => {
                let gap = number(&w[5]);
                let (at, deep) = s.dips(gap);
                (!s.silent() && at.len() >= 2 && deep.iter().all(|d| *d >= number(&w[3])) && at.windows(2).all(|p| (p[1] - p[0] - gap).abs() <= 40.0), format!("dips of {deep:.0?} dB at {at:.0?}"))
            }
            _ => (false, "the runner does not know this line".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{drums_asked_for, words};
    use std::f32::consts::TAU;

    #[test]
    fn a_part_that_ends_is_followed_by_a_rest() {
        let round = |until: usize| (0..16).map(|i| i < until).collect::<Vec<_>>();
        assert!(rests_after(&round(8), 4000.0, 2000.0).0);
        assert!(!rests_after(&round(16), 4000.0, 2000.0).0);
        assert!(!rests_after(&round(0), 4000.0, 2000.0).0);
        assert!(!rests_after(&round(0), 4000.02, 2000.0).0);
        assert!(!rests_after(&round(0), 4003.0, 4000.0).0);
        assert!(rests_after(&round(16), 4003.0, 4000.0).0);
        assert!(rests_after(&round(16), 4000.0, 4000.0).0);
        assert!(!rests_after(&round(8), 4000.0, 4000.0).0);
        assert!(!rests_after(&round(8), 4003.0, 4000.0).0);
        assert!(!rests_after(&round(1), 4003.0, 4000.0).0);
        assert!(!rests_after(&round(2), 4000.0, 2000.0).0);
    }

    const EVERY_ROUND: [f32; 3] = [0.0, 2000.0, 4000.0];
    fn samples(ms: f32) -> usize { (ms * RATE / 1000.0) as usize }
    fn drawn(ms: f32, of: impl Fn(f32) -> f32) -> Vec<i16> { (0..samples(ms)).flat_map(|i| [(of(i as f32 / RATE) * 32767.0) as i16; 2]).collect() }
    fn saw(hz: f32, harmonics: i32, t: f32) -> f32 { (1..=harmonics).map(|h| (TAU * hz * h as f32 * t).sin() / h as f32).sum() }
    fn laid(into: &mut [i16], from_ms: f32, what: &[i16]) { for (to, v) in into[2 * samples(from_ms)..].iter_mut().zip(what) { *to = to.saturating_add(*v); } }
    fn kick() -> Vec<i16> {
        let mut turn = 0.0f32;
        (0..(0.25 * RATE) as usize).flat_map(|i| {
            let t = i as f32 / RATE;
            turn += (50.0 + 150.0 * (-t * 60.0).exp()) / RATE;
            [(18000.0 * (-t * 14.0).exp() * (std::f32::consts::TAU * turn).sin()) as i16; 2]
        }).collect()
    }
    fn blip() -> Vec<i16> { drawn(60.0, |t| 0.3 * saw(1200.0, 6, t) * (-t * 60.0).exp()) }
    fn round_of(kicks: &[f32], blips: &[f32]) -> Vec<i16> {
        let mut played = vec![0i16; 2 * samples(6400.0)];
        for round in EVERY_ROUND {
            for at in kicks { laid(&mut played, round + at, &kick()); }
            for at in blips { laid(&mut played, round + at, &blip()); }
        }
        played
    }
    fn judged_in(played: &[i16], line: &str) -> (Vec<bool>, Vec<f32>) {
        let (from, to) = (2 * samples(1900.0), 2 * samples(3900.0));
        let around = Around::new(&played[..from], &played[from..to], &played[to..], true, true);
        let (one, last) = (Sound::stereo(&kick()), Sound::stereo(&played[from..to]));
        let drum = Drum::new(one.clone(), &one);
        let judge = Judge { around: &around, last: &last, drum: &|_| (&drum, true) };
        let [surely, perhaps] = [true, false].map(|certain| judge.judge_strikes(&words(line), certain));
        (vec![surely.right, perhaps.right], surely.also)
    }
    fn judged(kicks: &[f32], line: &str) -> (Vec<bool>, Vec<f32>) { judged_in(&round_of(kicks, &[]), line) }

    #[test]
    fn a_missing_an_extra_and_a_shifted_strike_are_told() {
        let (whole, missing, extra, shifted) = ([0.0, 500.0, 1000.0, 1500.0], [0.0, 1000.0, 1500.0], [0.0, 500.0, 1000.0, 1250.0, 1500.0], [0.0, 540.0, 1000.0, 1500.0]);
        for line in ["x onsets 4 every 500 of drum L1", "x onsets at 0 500 1000 1500", "x has drum L1 at 0 500 1000 1500"] {
            assert_eq!(judged(&whole, line), (vec![true, true], vec![]), "{line}");
            assert_eq!(judged(&missing, line).0, [false, false], "{line}");
            assert_eq!(judged(&shifted, line).0, [false, false], "{line}");
            let (right, also) = judged(&extra, line);
            assert_eq!(right, [line.contains("has"); 2], "{line}");
            assert_eq!(also.len(), !line.contains("every") as usize, "{line} {also:?}");
        }
        assert_eq!(judged(&whole, "x has drum L1").0, [true, true]);
        assert_eq!(judged(&whole, "x lacks drum L1").0, [false, false]);
        assert_eq!(judged(&[0.0, 500.0], "x has drum L1 until 1000").0, [true, true]);
        assert_eq!(judged(&whole, "x has drum L1 until 1000").0, [false, false]);
    }

    #[test]
    fn a_drum_that_is_missing_never_ends() {
        let around = Around::new(&[0; 20000], &[0; 180000], &[0; 20000], true, true);
        let (one, last) = (Sound::stereo(&kick()), Sound::default());
        let drum = Drum::new(one.clone(), &one);
        let judge = Judge { around: &around, last: &last, drum: &|_| (&drum, true) };
        for line in ["x has drum L1 until 1000", "x dips by 3 after drum L1", "x has drum L1"] { assert!(!judge.judge_strikes(&words(line), false).right, "{line}"); }
        assert!(judge.judge_strikes(&words("x lacks drum L1"), true).right);
    }

    #[test]
    fn lines_on_a_drum_are_all_judged_by_its_wave() {
        for line in ["x dips by 3 after drum L1", "x has drum L1 until 2000", "x has drum L1", "x lacks drum L1", "x onsets 4 every 500 of drum L1"] { assert_eq!((asks_for_strikes(&words(line)), drums_asked_for(&[line.into()], "x")), (true, vec!["L1".to_string()]), "{line}"); }
        for line in ["x onsets at 0 500", "x repeats every 2000", "x has key U1 at 0 500"] { assert!(asks_for_strikes(&words(line)), "{line}"); }
        assert!(!asks_for_strikes(&words("x repeats every 375")));
        assert!(!asks_for_strikes(&words("x dips by 20 every 125")) && !asks_for_strikes(&words("x has key U1 until 2000")));
    }

    #[test]
    fn notes_between_the_kicks_are_counted() {
        let kicks = [0.0, 500.0, 1000.0, 1500.0];
        let line = "x onsets 4 in 16 places without 1 5 9 13 of key U1";
        assert_eq!(judged_in(&round_of(&kicks, &[250.0, 750.0, 1250.0, 1750.0]), line).0, [true, true]);
        assert_eq!(judged_in(&round_of(&kicks, &[250.0, 1250.0]), line).0, [false, false]);
        assert_eq!(judged_in(&round_of(&kicks, &[125.0, 250.0, 375.0, 750.0, 875.0, 1250.0, 1750.0]), line).0, [false, false]);
    }

    #[test]
    fn what_comes_again_and_what_the_kick_pushes_down_is_heard() {
        let kicks = [0.0, 500.0, 1000.0, 1500.0];
        assert_eq!(judged_in(&round_of(&kicks, &[250.0, 1250.0]), "x repeats every 1000").0, [true, true]);
        let mut once = round_of(&kicks, &[]);
        laid(&mut once, 2250.0, &blip());
        laid(&mut once, 2650.0, &blip());
        assert_eq!(judged_in(&once, "x repeats every 1000").0, [false, false]);
        for (deep, right) in [(8.0, true), (0.0, false)] {
            let mut pushed = round_of(&kicks, &[]);
            laid(&mut pushed, 0.0, &drawn(6300.0, |t| 0.1 * saw(262.0, 4, t) * if t % 0.5 < 0.3 { 10f32.powf(-deep / 20.0) } else { 1.0 }));
            assert_eq!(judged_in(&pushed, "x dips by 3 after drum L1").0, [right; 2], "{deep}");
        }
    }

    fn heard(x: &[&[i16]], a: &[i16], line: &str) -> (bool, String) {
        let last = x.last().cloned().unwrap_or_default();
        let recordings = HashMap::from([("x".to_string(), x.iter().map(|s| Sound::stereo(s)).collect()), ("a".to_string(), vec![Sound::stereo(a)])]);
        let sides = HashMap::from([("x".to_string(), Sound::side(last)), ("a".to_string(), Sound::side(a))]);
        Ears { recordings: &recordings, sides: &sides, pressed: &HashMap::from([("x".to_string(), 0.0)]), base: 261.63 }.judged(&words(line))
    }

    #[test]
    fn every_word_has_a_sound_it_passes_and_one_it_fails() {
        let tone = |hz: f32, harmonics: i32, size: f32| drawn(2000.0, move |t| size * saw(hz, harmonics, t));
        let shaped = |level: fn(f32) -> f32| drawn(2000.0, move |t| 0.3 * saw(262.0, 4, t) * level(t));
        let (none, plain, soft, loud) = (drawn(2000.0, |_| 0.0), tone(261.63, 4, 0.1), tone(261.63, 4, 0.03), tone(261.63, 4, 0.3));
        let (dull, bright) = (tone(261.63, 1, 0.1), tone(261.63, 30, 0.1));
        let late = |by: f32| drawn(2000.0, move |t| if t * 1000.0 < by { 0.0 } else { 0.3 * (TAU * 700.0 * t).sin() });
        let trembling = shaped(|t| 0.55 + 0.45 * (TAU * 2.0 * t).sin());
        let pumped = shaped(|t| if t % 0.5 < 0.2 { 0.01 } else { 1.0 });
        let pumped_at = |every: f32, closed: f32, later: f32| drawn(2000.0, move |t| 0.1 * saw(262.0, 30, t) * if (t + later) % every < closed { 0.01 } else { 1.0 });
        let half = shaped(|t| if t < 1.0 { 1.0 } else { 0.0 });
        let rising = shaped(|t| (t * 1.5).min(1.0));
        let blips = |gap: f32| { let mut s = drawn(2000.0, |_| 0.0); for i in 0..(2000.0 / gap) as usize { laid(&mut s, 20.0 + i as f32 * gap, &blip()); } s };
        let bottom = drawn(2000.0, |t| 0.1 * (TAU * 1000.0 * t).sin() + 0.2 * (TAU * 80.0 * t).sin());
        let top = drawn(2000.0, |t| 0.1 * (TAU * 1000.0 * t).sin());
        let table: Vec<(&str, Vec<Vec<i16>>, Vec<Vec<i16>>, Vec<i16>)> = vec![
            ("x sound", vec![plain.clone()], vec![none.clone()], none.clone()),
            ("x silent", vec![none.clone()], vec![plain.clone()], none.clone()),
            ("x never clips", vec![plain.clone()], vec![bright_enough_to_clip()], none.clone()),
            ("x all-different", vec![dull.clone(), bright.clone()], vec![plain.clone(), plain.clone()], none.clone()),
            ("x all-different", vec![pumped_at(0.5, 0.2, 0.0), pumped_at(0.25, 0.1, 0.0)], vec![pumped_at(0.5, 0.2, 0.0), pumped_at(0.5, 0.2, 0.25)], none.clone()),
            ("x starts within 15", vec![late(5.0)], vec![late(40.0)], none.clone()),
            ("x moves more than a", vec![trembling.clone()], vec![plain.clone()], plain.clone()),
            ("x moves", vec![trembling.clone()], vec![plain.clone()], none.clone()),
            ("x louder than a by 6", vec![loud.clone()], vec![soft.clone()], plain.clone()),
            ("x quieter than a by 6", vec![soft.clone()], vec![loud.clone()], plain.clone()),
            ("x louder than a by 6 above 3000", vec![bright.clone()], vec![dull.clone()], plain.clone()),
            ("x brighter than a", vec![bright.clone()], vec![dull.clone()], plain.clone()),
            ("x darker than a", vec![dull.clone()], vec![bright.clone()], plain.clone()),
            ("x thinner than a", vec![top.clone()], vec![bottom.clone()], bottom.clone()),
            ("x same as a", vec![plain.clone()], vec![bright.clone()], plain.clone()),
            ("x same as a", vec![plain.clone()], vec![none.clone()], plain.clone()),
            ("x differs from a", vec![bright.clone()], vec![plain.clone()], plain.clone()),
            ("x pitch any", vec![plain.clone()], vec![none.clone()], none.clone()),
            ("x pitch 261.63", vec![plain.clone()], vec![tone(277.18, 4, 0.1)], none.clone()),
            ("x pitch 12 over a", vec![tone(523.25, 4, 0.1)], vec![plain.clone()], plain.clone()),
            ("x in scale C", vec![plain.clone()], vec![tone(329.63, 4, 0.1)], none.clone()),
            ("x has key U1", vec![plain.clone()], vec![tone(311.13, 4, 0.1)], none.clone()),
            ("x lacks key U1", vec![tone(311.13, 4, 0.1)], vec![plain.clone()], none.clone()),
            ("x has note C4", vec![plain.clone()], vec![tone(311.13, 4, 0.1)], none.clone()),
            ("x has key U1 until 1000", vec![half.clone()], vec![plain.clone()], none.clone()),
            ("x has key U1 until 1000", vec![half.clone()], vec![tone(311.13, 4, 0.1)], none.clone()),
            ("x rises within 500", vec![rising.clone()], vec![plain.clone()], none.clone()),
            ("x repeats every 250", vec![blips(250.0)], vec![blips(300.0)], none.clone()),
            ("x repeats every 41.7", vec![blips(41.7)], vec![blips(62.5)], none.clone()),
            ("x dips by 20 every 500", vec![pumped.clone()], vec![plain.clone()], none.clone()),
            ("x onsets 4 every 500", vec![], vec![none.clone()], none.clone()),
        ];
        for (line, passes, fails, a) in table {
            let of = |all: &[Vec<i16>]| heard(&all.iter().map(|s| &s[..]).collect::<Vec<_>>(), &a, line);
            if !passes.is_empty() { let (right, why) = of(&passes); assert!(right, "{line}: {why}"); }
            let (right, why) = of(&fails);
            assert!(!right, "{line}: {why}");
        }
    }
    fn bright_enough_to_clip() -> Vec<i16> { drawn(200.0, |t| if (TAU * 200.0 * t).sin() > 0.0 { 1.0 } else { -1.0 }) }

    #[test]
    fn a_round_fits_in_the_order_of_its_places() {
        assert!(fits_round(&[100.0, 400.0, 600.0], &[0.0, 300.0, 500.0], 2000.0));
        assert!(fits_round(&[1700.0, 0.0, 200.0], &[0.0, 300.0, 500.0], 2000.0));
        assert!(!fits_round(&[100.0, 300.0, 600.0], &[0.0, 300.0, 500.0], 2000.0));
    }

    #[test]
    fn the_difference_told_has_its_sign() {
        let (loud, soft) = (drawn(500.0, |t| 0.2 * saw(261.63, 1, t)), drawn(500.0, |t| 0.1 * saw(261.63, 1, t)));
        assert!(heard(&[&loud], &soft, "x level over a by 6").1.ends_with("+6.02"), "{}", heard(&[&loud], &soft, "x level over a by 6").1);
        assert!(heard(&[&soft], &loud, "x level under a by 6").1.ends_with("-6.02"));
    }

    #[test]
    fn silence_is_as_loud_as_silence_may_be() {
        let at = |db: f32| drawn(500.0, move |t| 10f32.powf(db / 20.0) * 2f32.sqrt() * (TAU * 261.63 * t).sin());
        let silence = drawn(500.0, |_| 0.0);
        let (tone, faint) = (at(-50.0), at(-60.0));
        for (x, a, line, right) in [
            (&tone, &silence, "over a by 15 or silent", true), (&tone, &silence, "over a by 15", false), (&tone, &silence, "over a by 17 or silent", false),
            (&silence, &tone, "under a by 15 or silent", true), (&silence, &tone, "under a by 15", false), (&silence, &tone, "under a by 17 or silent", false),
            (&faint, &tone, "under a by 6 or silent", true), (&silence, &tone, "over a by -99 or silent", false), (&tone, &silence, "under a by -99 or silent", false),
            (&silence, &silence, "over a by 0 or silent", false), (&silence, &faint, "like a within 20 or silent", false),
        ] { assert_eq!(heard(&[x], a, &format!("x level {line}")).0, right, "{line}"); }
    }

    #[test]
    fn every_measure_keeps_to_its_bounds() {
        let ringing = |per_second: f32| drawn(2000.0, move |t| 0.3 * saw(261.63, 4, t) * (-t * per_second).exp());
        let wide = |share: f32| -> Vec<i16> { drawn(2000.0, |t| 0.1 * saw(261.63, 4, t)).chunks_exact(2).zip(drawn(2000.0, |t| 0.1 * (TAU * 700.0 * t).sin()).chunks_exact(2)).flat_map(|(m, s)| { let s = (s[0] as f32 * share) as i16; [m[0] + s, m[1] - s] }).collect() };
        let blips = |count: usize, gap: f32| { let mut s = drawn(2000.0, |_| 0.0); for i in 0..count { laid(&mut s, 50.0 + i as f32 * gap, &blip()); } s };
        let tone = |hz: f32, harmonics: i32, size: f32| drawn(2000.0, move |t| size * saw(hz, harmonics, t));
        let shaken = |deep: f32| drawn(2000.0, move |t| 0.2 * saw(261.63, 4, t) * (1.0 - deep * (0.5 + 0.5 * (TAU * 2.0 * t).sin())));
        let table = [
            ("level", tone(261.63, 4, 0.2), tone(261.63, 4, 0.1), 5.0, 7.0),
            ("brightness", tone(261.63, 30, 0.1), tone(261.63, 1, 0.1), 0.2, 3.0),
            ("pitch", tone(392.0, 4, 0.1), tone(261.63, 4, 0.1), 6.8, 7.2),
            ("repeats", blips(6, 250.0), blips(2, 250.0), 4.0, 4.0),
            ("time", blips(4, 375.0), blips(4, 250.0), 115.0, 135.0),
            ("time", blips(2, 1700.0), blips(4, 200.0), 1450.0, 1550.0),
            ("length", ringing(3.0), ringing(12.0), 400.0, 800.0),
            ("width", wide(1.0), wide(0.1), 18.0, 22.0),
            ("movement", shaken(0.9), shaken(0.0), 3.0, 9.0),
        ];
        assert!(MEASURES.iter().all(|m| table.iter().any(|t| t.0 == m.0)));
        for (what, more, less, least, most) in &table {
            let said = |x: &[i16], a: &[i16], rest: &str| heard(&[x], a, &format!("x {what} {rest}"));
            let within = format!("by {least} to {most}");
            for (x, a, rest, right) in [(more, less, format!("over a {within}"), true), (less, more, format!("over a {within}"), false), (less, more, format!("under a {within}"), true), (more, less, format!("under a {within}"), false),
                (more, less, format!("over a by {}", most + 1.0), false), (more, less, format!("over a by 0 to {}", least * 0.5), false), (more, more, "like a within 0.1".into(), true), (more, less, format!("like a within {}", least * 0.9), false), (more, less, "over a".into(), false)] {
                let (is, why) = said(x, a, &rest);
                assert_eq!(is, right, "{what} {rest}: {why}");
            }
            assert!(!said(more, &drawn(2000.0, |_| 0.0), &format!("over a {within}")).0, "{what} against silence");
            assert_eq!(said(more, &drawn(2000.0, |_| 0.0), "over a by 0").0, false, "{what} against silence");
        }
    }
}
