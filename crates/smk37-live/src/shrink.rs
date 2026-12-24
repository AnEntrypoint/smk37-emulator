use crate::hands::{touched, Gesture};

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

pub fn shortest(gestures: Vec<Gesture>, tries: usize, mut still: impl FnMut(&[Gesture]) -> bool) -> Vec<Gesture> {
    let mut tries = Tries { left: tries };
    let kept = fewer(gestures, &mut tries, &mut still);
    let kept = simpler(kept, &mut tries, &mut still);
    let kept = closer(kept, &mut tries, &mut still);
    rounder(kept, &mut tries, &mut still)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hands::{flat, Hands};
    use crate::steps::Step;

    fn presses(some: &[Gesture], control: &str) -> usize { flat(some).iter().filter_map(touched).filter(|t| t.0 == control && t.1).count() }

    #[test]
    fn only_the_guilty_presses_stay_and_their_releases_with_them() {
        let all = Hands::new(None, false).unwrap().play(3, 120);
        let guilty = |some: &[Gesture]| presses(some, "PAD3") > 0 && presses(some, "UNDO") > 0;
        assert!(guilty(&all) && all.len() > 60);
        let least = shortest(all, 400, guilty);
        assert!(least.len() <= 2 && guilty(&least), "{least:?}");
        assert_eq!(flat(&least).iter().filter_map(touched).filter(|t| !t.1).count(), flat(&least).iter().filter_map(touched).filter(|t| t.1).count());
    }

    #[test]
    fn times_become_round_and_gaps_short_when_they_do_not_matter() {
        let one = |at_us: u64, button: u8| Gesture { at_us, name: "key".into(), steps: vec![Step { at_us: 0, words: vec!["button".into(), button.to_string(), "1".into()] }, Step { at_us: 61_234, words: vec!["button".into(), button.to_string(), "0".into()] }] };
        let least = shortest(vec![one(1_234_567, 2), one(9_876_543, 16)], 100, |some| presses(some, "UNDO") * presses(some, "PLAY") == 1);
        assert_eq!(least.iter().map(|g| g.at_us).collect::<Vec<_>>(), [0, 200_000]);
        assert!(least.iter().all(|g| g.steps[1].at_us == 100_000));
    }

    #[test]
    fn nothing_is_tried_more_often_than_allowed() {
        let mut count = 0;
        shortest(Hands::new(None, false).unwrap().play(4, 60), 10, |_| { count += 1; false });
        assert_eq!(count, 10);
    }
}
