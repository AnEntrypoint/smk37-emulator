use crate::hands::{lets_go, touched, Gesture};
use crate::steps::Step;

const ROUND_TO_US: [u64; 2] = [50_000, 10_000];
const CLOSE_BEHIND_US: u64 = 100_000;

pub struct Tries { pub left: usize }

impl Tries {
    fn fails(&mut self, some: &[Gesture], still: &mut impl FnMut(&[Gesture]) -> bool) -> bool {
        if self.left == 0 { return false; }
        self.left -= 1;
        still(some)
    }
}

fn fewer(mut kept: Vec<Gesture>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    let mut parts = 2;
    while !kept.is_empty() && tries.left > 0 {
        let size = kept.len().div_ceil(parts);
        let found = (0..kept.len()).step_by(size).rev().find_map(|from| {
            let less: Vec<Gesture> = kept[..from].iter().chain(&kept[(from + size).min(kept.len())..]).cloned().collect();
            tries.fails(&less, still).then_some(less)
        });
        match found {
            Some(less) => { kept = less; parts = parts.saturating_sub(1).max(2); }
            None if size == 1 => break,
            None => parts = (parts * 2).min(kept.len()),
        }
    }
    kept
}

fn simpler(mut kept: Vec<Gesture>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    for i in 0..kept.len() {
        let mut controls: Vec<String> = kept[i].steps.iter().filter_map(touched).map(|t| t.0).collect();
        controls.sort();
        controls.dedup();
        for control in controls.iter().filter(|_| controls.len() > 1) {
            let mut less = kept.clone();
            less[i].steps.retain(|s| touched(s).is_none_or(|t| t.0 != *control));
            if less[i].steps.iter().any(|s| touched(s).is_some()) && tries.fails(&less, still) { kept = less; }
        }
        while kept[i].steps.len() > 1 && kept[i].steps.iter().all(|s| s.words[0] == "knob") {
            let mut less = kept.clone();
            less[i].steps.truncate(kept[i].steps.len() / 2);
            if !tries.fails(&less, still) { break; }
            kept = less;
        }
    }
    kept
}

fn closer(mut kept: Vec<Gesture>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    for i in 0..kept.len() {
        let behind = kept[..i].iter().map(Gesture::ends_at).max().map_or(0, |end| end + CLOSE_BEHIND_US);
        if kept[i].at_us <= behind { continue; }
        let earlier = kept[i].at_us - behind;
        let mut less = kept.clone();
        for one in &mut less[i..] { one.at_us -= earlier; }
        if tries.fails(&less, still) { kept = less; }
    }
    kept
}

fn rounder(kept: Vec<Gesture>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    for to in ROUND_TO_US {
        let round = |us: u64| us.div_ceil(to) * to;
        let mut round_ones = kept.clone();
        for one in &mut round_ones { one.at_us = round(one.at_us); for step in &mut one.steps { step.at_us = round(step.at_us); } }
        if round_ones != kept && tries.fails(&round_ones, still) { return round_ones; }
    }
    kept
}

fn fewer_steps(mut kept: Vec<Gesture>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    let mut i = 0;
    while i < kept.len() && tries.left > 0 {
        let mut j = kept[i].steps.len();
        let mut gone = false;
        while j > 0 && tries.left > 0 {
            j -= 1;
            if kept[i].steps.len() == 1 {
                let mut less = kept.clone();
                less.remove(i);
                if tries.fails(&less, still) { kept = less; gone = true; }
                break;
            }
            let mut less = kept.clone();
            less[i].steps.remove(j);
            if tries.fails(&less, still) { kept = less; }
        }
        if !gone { i += 1; }
    }
    kept
}

fn single_presses(gestures: &[Gesture]) -> Vec<Gesture> {
    let mut out: Vec<Gesture> = vec![];
    for g in gestures {
        let mut open: Vec<(String, usize)> = vec![];
        let (mut strike, mut dial): (Option<Step>, Option<(String, usize)>) = (None, None);
        for step in &g.steps {
            let at_us = g.at_us + step.at_us;
            if step.words[0] == "velocity" { strike = Some(step.clone()); continue; }
            let Some((control, down)) = touched(step) else { out.push(Gesture { at_us, name: g.name.clone(), steps: vec![Step { at_us: 0, words: step.words.clone() }] }); continue };
            let mut put = |out: &mut Vec<Gesture>, i: usize| { let from = out[i].at_us; out[i].steps.push(Step { at_us: at_us - from, words: step.words.clone() }); };
            if !lets_go(&control) {
                if let Some((_, i)) = dial.as_ref().filter(|d| d.0 == control) { put(&mut out, *i); continue; }
                dial = Some((control.clone(), out.len()));
            } else if let Some(i) = open.iter().position(|o| o.0 == control).map(|i| if down { open[i].1 } else { open.remove(i).1 }) { put(&mut out, i); continue; } else { open.push((control.clone(), out.len())); }
            let first = if step.words[0] == "key" { strike.take().map(|s| Step { at_us: 0, words: s.words }) } else { None };
            out.push(Gesture { at_us, name: g.name.clone(), steps: first.into_iter().chain([Step { at_us: 0, words: step.words.clone() }]).collect() });
        }
    }
    out.sort_by_key(|g| g.at_us);
    out
}

fn until_found(gestures: Vec<Gesture>, found_at_us: Option<u64>, tries: &mut Tries, still: &mut impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    let Some(end) = found_at_us else { return gestures };
    let before: Vec<Gesture> = gestures.iter().filter(|g| g.at_us <= end).cloned().collect();
    if before.len() < gestures.len() && tries.fails(&before, still) { before } else { gestures }
}

pub fn shortest(gestures: Vec<Gesture>, found_at_us: Option<u64>, tries: usize, mut still: impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    let mut tries = Tries { left: tries };
    let kept = until_found(gestures, found_at_us, &mut tries, &mut still);
    let kept = fewer(kept, &mut tries, &mut still);
    let presses = single_presses(&kept);
    let kept = if presses.len() > kept.len() && tries.fails(&presses, &mut still) { fewer(presses, &mut tries, &mut still) } else { kept };
    let kept = simpler(kept, &mut tries, &mut still);
    let kept = fewer_steps(kept, &mut tries, &mut still);
    let kept = closer(kept, &mut tries, &mut still);
    rounder(kept, &mut tries, &mut still)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hands::{flat, Hands};

    fn presses(some: &[Gesture], control: &str) -> usize { flat(some).iter().filter_map(touched).filter(|t| t.0 == control && t.1).count() }

    fn one(at_us: u64, name: &str, steps: &[(u64, &str)]) -> Gesture { Gesture { at_us, name: name.into(), steps: steps.iter().map(|(at_us, text)| Step { at_us: *at_us, words: text.split(' ').map(String::from).collect() }).collect() } }

    #[test]
    fn only_the_guilty_presses_stay_and_releases_the_fault_needs_with_them() {
        let all = Hands::new(None, false).unwrap().play(3, 120);
        let guilty = |some: &[Gesture]| {
            let seen: Vec<_> = flat(some).iter().filter_map(touched).collect();
            seen.iter().any(|t| t.0 == "PAD3" && t.1) && seen.iter().any(|t| t.0 == "PAD3" && !t.1) && seen.iter().any(|t| t.0 == "UNDO" && t.1)
        };
        assert!(guilty(&all) && all.len() > 60);
        let least = shortest(all, None, 400, guilty);
        assert!(least.len() <= 2 && guilty(&least), "{least:?}");
        assert!(flat(&least).iter().filter_map(touched).all(|t| t.0 == "PAD3" || t.0 == "UNDO"), "{least:?}");
    }

    #[test]
    fn steps_the_fault_does_not_need_go() {
        let two = vec![one(0, "a", &[(0, "analog 2 800"), (60_000, "analog 2 0")]), one(100_000, "b", &[(0, "velocity 8000"), (0, "key 0 1"), (60_000, "key 0 0")])];
        let guilty = |some: &[Gesture]| {
            let seen: Vec<_> = flat(some).iter().filter_map(touched).collect();
            seen.iter().any(|t| t.0 == "PAD3" && t.1) && seen.iter().any(|t| t.0 == "L1" && t.1)
        };
        let least = shortest(two, None, 100, guilty);
        let seen: Vec<_> = flat(&least).iter().filter_map(touched).collect();
        assert_eq!(seen.iter().map(|t| (t.0.as_str(), t.1)).collect::<Vec<_>>(), vec![("PAD3", true), ("L1", true)], "{least:?}");
    }

    #[test]
    fn times_become_round_and_gaps_short_when_they_do_not_matter() {
        let one = |at_us: u64, button: u8| Gesture { at_us, name: "key".into(), steps: vec![Step { at_us: 0, words: vec!["button".into(), button.to_string(), "1".into()] }, Step { at_us: 61_234, words: vec!["button".into(), button.to_string(), "0".into()] }] };
        let least = shortest(vec![one(1_234_567, 2), one(9_876_543, 16)], None, 100, |some| presses(some, "UNDO") * presses(some, "PLAY") == 1 && flat(some).iter().filter_map(touched).filter(|t| !t.1).count() >= 2);
        assert_eq!(least.iter().map(|g| g.at_us).collect::<Vec<_>>(), [0, 200_000]);
        assert!(least.iter().all(|g| g.steps[1].at_us == 100_000));
    }

    #[test]
    fn a_gesture_falls_apart_into_presses_that_keep_their_releases_and_their_times() {
        let all = Hands::new(None, true).unwrap().play(5, 90);
        let apart = single_presses(&all);
        let sorted = |some: &[Gesture]| { let mut steps: Vec<(u64, String)> = flat(some).into_iter().filter(|s| s.words[0] != "velocity").map(|s| (s.at_us, s.words.join(" "))).collect(); steps.sort(); steps };
        assert_eq!(sorted(&all), sorted(&apart));
        assert!(apart.len() > all.len());
        for one in &apart { let downs: i32 = one.steps.iter().filter_map(touched).filter(|t| lets_go(&t.0)).map(|t| if t.1 { 1 } else { -1 }).sum(); assert_eq!(downs, 0, "{one:?}"); }
        let least = shortest(all, Some(80_000_000), 600, |some| presses(some, "L1") > 1);
        assert!(presses(&least, "L1") > 1 && least.iter().all(|g| g.steps.len() <= 3));
    }

    #[test]
    fn nothing_is_tried_more_often_than_allowed() {
        let mut count = 0;
        shortest(Hands::new(None, false).unwrap().play(4, 60), None, 10, |_| { count += 1; false });
        assert_eq!(count, 10);
    }
}
