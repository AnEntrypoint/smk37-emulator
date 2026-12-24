use crate::hear::RATE;

const BLOCK: usize = 32;
const LOOKED_AT: usize = 64;
const CLICK_ABOVE_THE_USUAL: f32 = 14.0;
const LEAST_CLICK: f32 = 0.004;
const ALLOWED_AT_A_START_MS: f32 = 15.0;
const ALIKE: f32 = 0.35;
const NEAR_MS: f32 = 70.0;
const FLAT_SAMPLES: usize = 4;
const FLAT_ABOVE: f32 = 0.05;
const CREST: f32 = 2.5 / 32768.0;
const LOUD_AROUND_DB: f32 = -50.0;
const AROUND_A_GAP: usize = 441;
const DEEP_HZ: f32 = 90.0;
const A_CREST_STEPS: i32 = 3;
const SLOPE_OVER: usize = 16;
const BESIDE_A_BLOCK: usize = 8;
const DEEP_SECTIONS: usize = 6;
const DEEP_COUNTS_DB: f32 = -25.0;
const SIDE_AT_MOST_DB: f32 = -20.0;
const SILENT_DB: f32 = -66.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Flaw { pub kind: &'static str, pub at_ms: Vec<f32>, pub text: String }

fn level(of: &[f32]) -> f32 { 10.0 * (of.iter().map(|v| v * v).sum::<f32>() / of.len().max(1) as f32 + 1e-12).log10() }
fn ms(at: usize) -> f32 { at as f32 * 1000.0 / RATE }
fn median(of: &mut [f32]) -> f32 { of.sort_by(f32::total_cmp); if of.is_empty() { 0.0 } else { (of[(of.len() - 1) / 2] + of[of.len() / 2]) / 2.0 } }

fn clicks(channel: &[f32], starts: &[f32]) -> Vec<usize> {
    let at = |i: isize| channel[i.max(0) as usize];
    let sharp: Vec<f32> = (0..channel.len() as isize).map(|i| (at(i) - 3.0 * at(i - 1) + 3.0 * at(i - 2) - at(i - 3)).abs() / 8.0).collect();
    let blocks: Vec<&[f32]> = sharp.chunks_exact(LOOKED_AT).collect();
    let peak: Vec<f32> = blocks.iter().map(|b| b.iter().cloned().fold(0.0, f32::max)).collect();
    let usual: Vec<f32> = blocks.iter().map(|b| median(&mut b.to_vec())).collect();
    let most = |of: &[f32]| of.iter().cloned().fold(0.0, f32::max);
    let part = |of: &[f32], from: usize, to: usize| -> Vec<f32> { of[from.min(of.len())..to.min(of.len())].to_vec() };
    let reach = (NEAR_MS / 1000.0 * RATE / LOOKED_AT as f32).round() as usize;
    (0..blocks.len()).filter(|&b| peak[b] > LEAST_CLICK).filter(|&b| {
        let around = median(&mut part(&usual, b.saturating_sub(6), b + 7)).max(most(&part(&usual, b.saturating_sub(2), b + 3)));
        let others = most(&part(&peak, b.saturating_sub(reach), b.saturating_sub(2))).max(most(&part(&peak, b + 3, b + reach)));
        peak[b] > CLICK_ABOVE_THE_USUAL * (around + 1e-5) && peak[b] >= most(&part(&peak, b.saturating_sub(2), b + 3)) && others <= ALIKE * peak[b]
    }).map(|b| b * LOOKED_AT + blocks[b].iter().position(|v| *v == peak[b]).unwrap_or(0))
        .filter(|&at| starts.iter().all(|s| (s - ms(at)).abs() > ALLOWED_AT_A_START_MS)).collect()
}

fn cut_off(channel: &[f32]) -> Vec<usize> {
    let top = channel.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    if top < FLAT_ABOVE { return vec![]; }
    let mut found = vec![];
    let mut from = 0;
    while from < channel.len() {
        let same = channel[from..].iter().take_while(|v| **v == channel[from]).count();
        let step = |a: usize, b: usize| (channel[a] - channel[b]).abs();
        let (before, after) = (from.checked_sub(1).map_or(0.0, |b| step(from, b)), if from + same < channel.len() { step(from, from + same) } else { 0.0 });
        if same >= FLAT_SAMPLES && channel[from].abs() > 0.98 * top && before.max(after) > CREST { found.push(from); }
        from += same;
    }
    found
}

fn gaps(stereo: &[i16]) -> (Vec<usize>, Vec<usize>) {
    let frames = stereo.len() / 2;
    let frame = |i: usize| (stereo[2 * i], stereo[2 * i + 1]);
    let loud = |from: usize, to: usize| level(&stereo[2 * from..2 * to].iter().map(|v| *v as f32 / 32768.0).collect::<Vec<_>>()) > LOUD_AROUND_DB;
    let long = |same: &dyn Fn(usize) -> bool, first: usize| {
        let (mut found, mut from) = (vec![], first);
        while from < frames {
            let run = (from..frames).take_while(|&i| same(i)).count();
            if run >= BLOCK - 1 && from >= AROUND_A_GAP && from + run + AROUND_A_GAP <= frames && loud(from - AROUND_A_GAP, from) && loud(from + run, from + run + AROUND_A_GAP) { found.push((from, run)); }
            from += run + 1;
        }
        found
    };
    let still = long(&|i| frame(i) == frame(i - 1), 1);
    let change = |from: usize, to: usize| { let (a, b) = (frame(from), frame(to)); [b.0 as i32 - a.0 as i32, b.1 as i32 - a.1 as i32] };
    let broken = |&&(from, run): &&(usize, usize)| {
        let (first, last) = (from - 1, from + run - 1);
        let jumps = change(first - 1, first).into_iter().chain(change(last, last + 1)).any(|step| step.abs() > A_CREST_STEPS);
        let goes_on = change(first - SLOPE_OVER, first).into_iter().zip(change(last, last + SLOPE_OVER)).any(|(into, out)| into.signum() == out.signum() && into.abs().min(out.abs()) > A_CREST_STEPS);
        jumps || goes_on
    };
    let unlike = |i: usize| change(i - 2 * BLOCK, i).into_iter().any(|d| d.abs() > A_CREST_STEPS);
    let put_in = |from: usize, run: usize| (from.saturating_sub(BESIDE_A_BLOCK).max(2 * BLOCK)..from).any(unlike) && (from + run..from + run + BESIDE_A_BLOCK).any(unlike);
    let again = long(&|i| frame(i) == frame(i - 2 * BLOCK), 2 * BLOCK).into_iter().filter(|&(from, run)| run < 4 * BLOCK && loud(from, from + run) && put_in(from, run));
    (still.iter().filter(broken).map(|g| g.0).collect(), again.map(|g| g.0).collect())
}

fn deep(of: &[f32]) -> Vec<f32> {
    let w = std::f32::consts::TAU * DEEP_HZ / RATE;
    (0..DEEP_SECTIONS).fold(of.to_vec(), |x, section| {
        let q = 1.0 / (2.0 * (std::f32::consts::PI * (2 * section + 1) as f32 / (4 * DEEP_SECTIONS) as f32).cos());
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let (b, a0, a1, a2) = ((1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        x.into_iter().map(|v| {
            let y = (b * (v + 2.0 * x1 + x2) - a1 * y1 - a2 * y2) / a0;
            (x2, x1, y2, y1) = (x1, v, y1, y);
            y
        }).collect()
    })
}

pub fn found_in(stereo: &[i16], starts: &[f32]) -> Vec<Flaw> {
    let channel = |c: usize| stereo.iter().skip(c).step_by(2).map(|v| *v as f32 / 32768.0).collect::<Vec<f32>>();
    let (left, right) = (channel(0), channel(1));
    let whole = level(&left).max(level(&right));
    if whole < SILENT_DB { return vec![]; }
    let both = |of: &dyn Fn(&[f32]) -> Vec<usize>| { let mut all = [of(&left), of(&right)].concat(); all.sort(); all.dedup_by(|a, b| a.abs_diff(*b) < LOOKED_AT); all };
    let places = |kind: &'static str, at: Vec<usize>, text: &str| (!at.is_empty()).then(|| { let at_ms: Vec<f32> = at.iter().map(|a| ms(*a)).collect(); Flaw { kind, text: format!("{text} at {at_ms:.0?} ms"), at_ms } });
    let (still, again) = gaps(stereo);
    let (middle, side): (Vec<f32>, Vec<f32>) = left.iter().zip(&right).map(|(l, r)| ((l + r) / 2.0, (l - r) / 2.0)).unzip();
    let (low, low_side) = (level(&deep(&middle)), level(&deep(&side)));
    let wide_below = low.max(low_side) > whole + DEEP_COUNTS_DB && low_side - low > SIDE_AT_MOST_DB;
    [
        places("click", both(&|c| clicks(c, starts)), "a click"),
        places("clipped", both(&|c| cut_off(c)), "cut off"),
        places("dropout", still, "the sound stands still"),
        places("block again", again, "a block is heard twice"),
        wide_below.then(|| Flaw { kind: "wide low end", at_ms: vec![], text: format!("below {DEEP_HZ:.0} Hz the sides are only {:.0} dB under the middle", low - low_side) }),
    ].into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn drawn(left: impl Fn(f32) -> f32, right: impl Fn(f32) -> f32) -> Vec<i16> {
        (0..RATE as usize).flat_map(|i| { let t = i as f32 / RATE; [left(t), right(t)].map(|v| (v * 32767.0) as i16) }).collect()
    }
    fn tone(t: f32) -> f32 { 0.2 * (TAU * 220.0 * t).sin() + 0.1 * (TAU * 663.0 * t).sin() + 0.05 * (TAU * 3170.0 * t).sin() }
    fn noise(t: f32) -> f32 { let x = ((t * RATE).round() as u32).wrapping_mul(2_654_435_761); let x = (x ^ x >> 15).wrapping_mul(0x2C1B_3C6D); ((x ^ x >> 12) & 0xFFFF) as f32 / 65536.0 - 0.5 }
    fn kinds(of: &[i16]) -> Vec<&'static str> { found_in(of, &[]).iter().map(|f| f.kind).collect() }

    #[test]
    fn clean_sounds_have_no_flaw() {
        assert_eq!(kinds(&drawn(tone, tone)), Vec::<&str>::new());
        assert_eq!(kinds(&drawn(|t| 0.3 * noise(t), |t| 0.3 * noise(t))), Vec::<&str>::new());
        assert_eq!(kinds(&drawn(|t| tone(t) * (-t * 9.0).exp(), |t| tone(t) * (-t * 9.0).exp())), Vec::<&str>::new());
        assert_eq!(kinds(&drawn(|_| 0.0, |_| 0.0)), Vec::<&str>::new());
    }

    #[test]
    fn a_jump_is_a_click_unless_something_starts_there() {
        let mut jumped = drawn(tone, tone);
        for v in &mut jumped[44100..44104] { *v = v.saturating_add(9000); }
        let found = found_in(&jumped, &[]);
        assert_eq!(found.iter().map(|f| f.kind).collect::<Vec<_>>(), ["click"]);
        assert!((found[0].at_ms[0] - 500.0).abs() < 2.0, "{found:?}");
        assert!(found_in(&jumped, &[495.0]).is_empty());
        assert!(!found_in(&jumped, &[470.0]).is_empty());
    }

    #[test]
    fn a_missing_block_and_a_block_heard_twice_are_told() {
        let mut silent = drawn(tone, tone);
        silent[2 * 20000..2 * 20040].fill(0);
        assert!(kinds(&silent).contains(&"dropout"));
        let mut again = drawn(tone, tone);
        let old = again[2 * (20000 - 64)..2 * (20000 - 32)].to_vec();
        again[2 * 20000..2 * 20032].copy_from_slice(&old);
        assert!(kinds(&again).contains(&"block again"), "{:?}", kinds(&again));
        assert!(!kinds(&silent).contains(&"block again"));
        let round = |t: f32| 0.02 * (TAU * RATE / 64.0 * t).sin() + 0.0001 * (TAU * 3.0 * t).sin();
        assert!(!kinds(&drawn(round, round)).contains(&"block again"));
        for hz in [30.0, 49.0, 70.0] {
            let slow = |t: f32| 0.008 * (TAU * hz * t).sin();
            assert_eq!(kinds(&drawn(slow, slow)), Vec::<&str>::new(), "{hz}");
            let mut held = drawn(slow, slow);
            let first = 2 * (RATE / hz * 20.0) as usize;
            let kept = held[first];
            held[first..first + 2 * 64].fill(kept);
            assert!(kinds(&held).contains(&"dropout"), "{hz}");
            for (samples, half) in [(32, 0.0), (64, 0.0), (32, 0.5), (64, 0.5)] {
                let at = 2 * (RATE / hz * (20.0 + half)) as usize;
                let mut paused = drawn(slow, slow);
                let last = [paused[at - 2], paused[at - 1]];
                paused.splice(at..at, last.repeat(samples));
                let found = found_in(&paused, &[]);
                assert!(found.len() == 1 && found[0].kind == "dropout" && found[0].at_ms.len() == 1 && (found[0].at_ms[0] - ms(at / 2)).abs() < 1.0, "{hz} {samples} {half}: {found:?}");
            }
        }
        let ends = drawn(|t| if t < 0.5 { tone(t) } else { 0.0 }, |t| if t < 0.5 { tone(t) } else { 0.0 });
        assert!(!kinds(&ends).contains(&"dropout"));
    }

    #[test]
    fn a_flat_top_is_told_and_a_round_one_is_not() {
        let cut = |by: f32| drawn(move |t| (0.9 * (TAU * 220.0 * t).sin()).clamp(-by, by), move |t| (0.9 * (TAU * 220.0 * t).sin()).clamp(-by, by));
        assert!(kinds(&cut(0.6)).contains(&"clipped"));
        assert_eq!(kinds(&cut(1.0)), Vec::<&str>::new());
    }

    #[test]
    fn a_low_end_that_is_not_in_the_middle_is_told() {
        let low = |t: f32| 0.3 * (TAU * 55.0 * t).sin();
        assert_eq!(kinds(&drawn(low, |t| -low(t))), ["wide low end"]);
        assert_eq!(kinds(&drawn(low, |t| 0.5 * low(t))), ["wide low end"]);
        assert_eq!(kinds(&drawn(low, |t| 0.95 * low(t))), Vec::<&str>::new());
        let bass_note = |t: f32| 0.3 * (TAU * 130.8 * t).sin();
        assert_eq!(kinds(&drawn(bass_note, |t| -bass_note(t))), Vec::<&str>::new());
        let lowest = |t: f32| 0.3 * (TAU * 82.4 * t).sin();
        assert_eq!(kinds(&drawn(lowest, |t| -lowest(t))), ["wide low end"]);
        let high = |t: f32| 0.3 * (TAU * 440.0 * t).sin();
        assert_eq!(kinds(&drawn(high, |t| -high(t))), Vec::<&str>::new());
    }
}
