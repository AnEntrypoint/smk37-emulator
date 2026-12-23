pub const RATE: f32 = 44117.65;
const FRAME: usize = 441;
const STEP: usize = FRAME / 2;
const STEPS_BACK: usize = 3;
const HEARD_BEFORE: usize = STEPS_BACK * STEP;
const WINDOW: usize = 1024;

#[derive(Clone, Default)]
pub struct Sound(pub Vec<f32>, Vec<f32>);

fn db(energy: f32) -> f32 { 10.0 * (energy + 1e-12).log10() }

fn transform(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    let mut size = 2;
    while size <= n {
        let step = -2.0 * std::f64::consts::PI / size as f64;
        for k in 0..size / 2 {
            let (sin, cos) = (step * k as f64).sin_cos();
            let (sin, cos) = (sin as f32, cos as f32);
            for start in (k..n).step_by(size) {
                let other = start + size / 2;
                let (r, i) = (re[other] * cos - im[other] * sin, re[other] * sin + im[other] * cos);
                re[other] = re[start] - r;
                im[other] = im[start] - i;
                re[start] += r;
                im[start] += i;
            }
        }
        size *= 2;
    }
}

fn spectrum(from: &[f32], size: usize) -> Vec<f32> {
    let taken = from.len().min(size).max(1);
    let mut re = vec![0.0; size];
    let mut im = vec![0.0; size];
    for (i, s) in from.iter().take(size).enumerate() {
        re[i] = s * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / taken as f32).cos());
    }
    transform(&mut re, &mut im);
    (0..size / 2).map(|i| re[i] * re[i] + im[i] * im[i]).collect()
}

fn bands(from: &[f32]) -> Vec<f32> {
    let power = spectrum(from, 1024);
    (0..24).map(|b| {
        let edge = |b: i32| 40.0 * 400f32.powf(b as f32 / 24.0);
        let low = (edge(b) * 1024.0 / RATE) as usize;
        let high = ((edge(b + 1) * 1024.0 / RATE) as usize).max(low + 1);
        power[low..high.min(512)].iter().sum::<f32>()
    }).collect()
}

fn mono(from: &[i16]) -> Vec<f32> { from.chunks_exact(2).map(|s| (s[0] as f32 + s[1] as f32) / 65536.0).collect() }

impl Sound {
    pub fn to_bytes(&self) -> Vec<u8> { [&self.0, &self.1].iter().flat_map(|part| (part.len() as u32).to_le_bytes().into_iter().chain(part.iter().flat_map(|v| v.to_le_bytes()))).collect() }
    pub fn from_bytes(from: &mut &[u8]) -> Option<Sound> {
        let mut part = || {
            let (count, rest) = from.split_first_chunk::<4>()?;
            let (values, rest) = rest.split_at_checked(4 * u32::from_le_bytes(*count) as usize)?;
            *from = rest;
            Some(values.chunks_exact(4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])).collect::<Vec<_>>())
        };
        Some(Sound(part()?, part()?))
    }
    fn rang_before(&self) -> bool { self.1.len() == HEARD_BEFORE && !Sound(self.1.clone(), vec![]).silent() }
    pub fn stereo(from: &[i16]) -> Sound { Sound(mono(from), vec![]) }
    pub fn after(before: &[i16], from: &[i16]) -> Sound { Sound(mono(from), mono(&before[before.len().saturating_sub(2 * HEARD_BEFORE)..])) }
    pub fn part(&self, from_ms: f32, to_ms: f32) -> Sound {
        let at = |ms: f32| ((ms * RATE / 1000.0) as usize).min(self.0.len());
        Sound(self.0[at(from_ms)..at(to_ms).max(at(from_ms))].to_vec(), vec![])
    }
    pub fn loudness(&self) -> f32 { db(self.0.iter().map(|s| s * s).sum::<f32>() / self.0.len().max(1) as f32) }
    pub fn peak(&self) -> f32 { self.0.iter().fold(0.0, |p, s| p.max(s.abs())) }
    pub fn silent(&self) -> bool { self.loudness() < -66.0 }
    fn power(&self) -> (Vec<f32>, f32) {
        let size = self.0.len().next_power_of_two().clamp(8192, 65536);
        (spectrum(&self.0, size), RATE / size as f32)
    }
    pub fn brightness(&self) -> f32 {
        let (power, width) = self.power();
        let sum: f32 = power.iter().skip(1).sum();
        (power.iter().enumerate().skip(1).map(|(i, p)| p * (i as f32 * width).log2()).sum::<f32>() / (sum + 1e-12)).exp2()
    }
    pub fn lows(&self) -> f32 {
        let (power, width) = self.power();
        let edge = (200.0 / width) as usize;
        db(power[1..edge].iter().sum::<f32>()) - db(power[edge..].iter().sum::<f32>())
    }
    pub fn pitch(&self) -> Option<f32> {
        let x = &self.0[..self.0.len().min(13230)];
        let size = (2 * x.len()).next_power_of_two();
        let (mut re, mut im) = (vec![0.0; size], vec![0.0; size]);
        re[..x.len()].copy_from_slice(x);
        transform(&mut re, &mut im);
        for i in 0..size { re[i] = re[i] * re[i] + im[i] * im[i]; im[i] = 0.0; }
        transform(&mut re, &mut im);
        let both: Vec<f32> = std::iter::once(0.0).chain(x.iter().scan(0.0, |s, v| { *s += v * v; Some(*s) })).collect();
        let all = both[x.len()];
        let like: Vec<f32> = (0..x.len() * 3 / 4).map(|lag| 2.0 * re[lag] / size as f32 / (both[x.len() - lag] + all - both[lag] + 1e-9)).collect();
        let start = like.iter().position(|v| *v < 0.0)?;
        let best = like[start..].iter().cloned().fold(0.0, f32::max);
        if best < 0.5 { return None; }
        let lag = (start.max(1)..like.len() - 1).find(|&l| like[l] > 0.92 * best && like[l] >= like[l - 1] && like[l] >= like[l + 1])?;
        let (a, b, c) = (like[lag - 1], like[lag], like[lag + 1]);
        let shift = if (a - 2.0 * b + c).abs() > 1e-9 { 0.5 * (a - c) / (a - 2.0 * b + c) } else { 0.0 };
        Some(RATE / (lag as f32 + shift))
    }
    pub fn has_tone(&self, hz: f32) -> bool {
        if hz < 100.0 {
            let length = self.0.len() as f32 * 1000.0 / RATE;
            return (0..).map(|i| i as f32 * 50.0).take_while(|at| at + 200.0 <= length + 1.0)
                .any(|at| { let s = self.part(at, at + 200.0); !s.silent() && s.pitch().map_or(false, |p| cents(p, hz).abs() < 40.0) });
        }
        let (power, width) = self.power();
        let near = |hz: f32, share: f32| -> f32 {
            let (low, high) = ((hz * (1.0 - share) / width) as usize, (hz * (1.0 + share) / width).ceil() as usize);
            power[low.max(1)..=high.min(power.len() - 1)].iter().cloned().fold(0.0, f32::max)
        };
        let loudest = power.iter().skip(1).cloned().fold(0.0, f32::max);
        let around = near(hz * 0.944, 0.012).max(near(hz * 1.059, 0.012));
        let tone = near(hz, 0.012);
        tone > loudest * 1e-4 && tone > around * 4.0
    }
    pub fn onsets(&self) -> Vec<f32> {
        let step = STEP;
        let count = self.0.len().div_ceil(step).saturating_sub(4);
        let first_frames: Vec<Vec<f32>> = if self.rang_before() {
            let joined = [&self.1[..], &self.0[..self.0.len().min(2 * FRAME)]].concat();
            (0..STEPS_BACK).map(|i| bands(&joined[i * step..(i * step + 2 * FRAME).min(joined.len())])).collect()
        } else { vec![vec![0.0; 24]; STEPS_BACK] };
        let spread: Vec<Vec<f32>> = (0..count).map(|i| bands(&self.0[i * step..(i * step + 2 * FRAME).min(self.0.len())])).collect();
        let loudest = spread.iter().flatten().cloned().fold(0.0, f32::max);
        let rise: Vec<f32> = (0..count).map(|i| {
            let before = if i >= STEPS_BACK { &spread[i - STEPS_BACK] } else { &first_frames[i] };
            spread[i].iter().zip(before).map(|(now, then)| {
                let floor = loudest * 1e-4;
                (db(now + floor) - db(then + floor)).max(0.0)
            }).sum::<f32>() / 24.0
        }).collect();
        let mut found: Vec<f32> = vec![];
        for i in 0..count {
            let window = &rise[i.saturating_sub(6)..(i + 7).min(count)];
            if rise[i] < 2.5 || window.iter().any(|v| *v > rise[i]) { continue; }
            let first = (i.saturating_sub(5)..=i).find(|&k| rise[k] > 0.35 * rise[i]).unwrap_or(i);
            let at = ((first * step + 2 * FRAME) as f32 - FRAME as f32 * 0.6) * 1000.0 / RATE;
            let at = if first == 0 { 0.0 } else { at };
            if found.last().map_or(true, |last| at - last > 25.0) { found.push(at); }
        }
        found
    }
    fn mark(&self, at_ms: f32) -> Vec<f32> {
        let blank = at_ms < 5.0;
        let then = if blank && self.rang_before() { bands(&self.1) } else { bands(&self.part((at_ms - 15.0).max(0.0), at_ms.max(1.0)).0) };
        let blank = blank && !self.rang_before();
        (0..5).flat_map(|k| {
            let now = bands(&self.part(at_ms + 12.0 * k as f32, at_ms + 12.0 * k as f32 + 20.0).0);
            now.iter().zip(&then).map(|(n, t)| (n - if blank { 0.0 } else { *t }).max(0.0).sqrt()).collect::<Vec<_>>()
        }).collect()
    }
    pub fn onsets_like(&self, one: &Sound) -> Vec<f32> {
        let start = one.onsets().first().cloned().unwrap_or(0.0);
        let pattern = one.mark(start);
        let size = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt() + 1e-9;
        self.onsets().into_iter().filter(|&at| {
            let mark = self.mark(at);
            let strong: Vec<usize> = (0..pattern.len()).filter(|&i| pattern[i] > 0.2 * pattern.iter().cloned().fold(0.0, f32::max)).collect();
            let (a, b): (Vec<f32>, Vec<f32>) = strong.iter().map(|&i| (mark[i], pattern[i])).unzip();
            let scale = a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() / (size(&b) * size(&b));
            let alike = a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() / (size(&a) * size(&b));
            alike > 0.8 && scale > 0.2
        }).collect()
    }
    pub fn far_from(&self, other: &Sound) -> f32 {
        let shape = |s: &Sound| -> Vec<f32> {
            let parts: Vec<Vec<f32>> = s.0.chunks(WINDOW / 2).enumerate().map(|(i, _)| bands(&s.0[i * WINDOW / 2..(i * WINDOW / 2 + WINDOW).min(s.0.len())])).collect();
            (0..24).map(|b| db(parts.iter().map(|p| p[b]).sum::<f32>() / parts.len().max(1) as f32 + 1e-7)).collect()
        };
        shape(self).iter().zip(shape(other)).map(|(a, b)| (a - b).abs()).sum::<f32>() / 24.0
    }
    pub fn above(&self, hz: f32) -> f32 {
        let taken = |s: &[f32]| spectrum(s, 8192)[(hz * 8192.0 / RATE).ceil() as usize..].iter().sum::<f32>() * 16.0 / 3.0 / 8192.0 / s.len() as f32;
        let parts: Vec<f32> = if self.0.len() < 8192 { vec![taken(&self.0)] } else { (0..=(self.0.len() - 8192) / 4096).map(|i| taken(&self.0[i * 4096..i * 4096 + 8192])).collect() };
        db(parts.iter().sum::<f32>() / parts.len() as f32)
    }
    fn levels(&self, step_ms: f32) -> Vec<f32> {
        let step = (step_ms * RATE / 1000.0) as usize;
        self.0.chunks_exact(step).map(|c| Sound(c.to_vec(), vec![]).loudness().max(-90.0)).collect()
    }
    pub fn swells(&self, apart_ms: f32) -> Vec<f32> {
        let step = (5.0 * RATE / 1000.0) as usize;
        let joined = Sound([&vec![0.0; (4 * step).saturating_sub(self.1.len())], &self.1[self.1.len().saturating_sub(4 * step)..], &self.0[..]].concat(), vec![]);
        let levels = joined.levels(5.0);
        let mut found: Vec<f32> = vec![];
        for i in 4..levels.len() {
            let at = (i - 4) as f32 * 5.0;
            if levels[i] > -80.0 && levels[i] - levels[i - 4] >= 10.0 && found.last().map_or(true, |last| at - last > 0.4 * apart_ms) { found.push(at); }
        }
        found
    }
    pub fn dips(&self, every_ms: f32) -> (Vec<f32>, Vec<f32>) {
        let levels = self.levels(20.0);
        let round = (every_ms / 20.0).round() as usize;
        let lowest = |from: usize, to: usize| {
            let least = levels[from..to].iter().cloned().fold(0.0, f32::min);
            let there: Vec<usize> = (from..to).filter(|&i| levels[i] < least + 1.0).collect();
            (there.iter().sum::<usize>() as f32 / there.len() as f32 * 20.0 + 10.0, levels[from..to].iter().cloned().fold(-90.0, f32::max) - least)
        };
        if round < 3 || levels.len() < 2 * round { return (vec![], vec![]); }
        let deepest = (lowest(0, round).0 / 20.0) as usize;
        let start = (deepest + round - round / 2) % round;
        (0..(levels.len() - start) / round).map(|i| lowest(start + i * round, start + (i + 1) * round)).unzip()
    }
    pub fn dips_after(&self, kicks: &[f32]) -> Vec<f32> {
        kicks.windows(2).filter(|k| k[1] - k[0] > 340.0).map(|k| self.part(k[1] - 60.0, k[1]).loudness() - self.part(k[0] + 200.0, k[0] + 280.0).loudness()).collect()
    }
    pub fn movement(&self) -> f32 {
        let steps: Vec<f32> = self.0.chunks(2205).map(|c| Sound(c.to_vec(), vec![]).loudness().max(-80.0)).collect();
        let mean = steps.iter().sum::<f32>() / steps.len().max(1) as f32;
        (steps.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / steps.len().max(1) as f32).sqrt()
    }
    pub fn colour_moves(&self) -> f32 {
        let steps: Vec<f32> = self.0.chunks_exact(8192).map(|c| Sound(c.to_vec(), vec![])).filter(|s| !s.silent()).map(|s| s.brightness().log2()).collect();
        steps.iter().cloned().fold(f32::MIN, f32::max) - steps.iter().cloned().fold(f32::MAX, f32::min)
    }
}

pub fn every(found: &[f32], count: usize, gap: f32) -> bool {
    if found.len() < count || found.len() > count + 1 { return false; }
    let began_before = found[0] == 0.0 && found.len() > 1;
    let first = if began_before { found[1] - gap } else { found[0] };
    let within = |i: usize| if i == 0 && began_before { 20.0 } else { 10.0 };
    first < gap + 10.0 && found.iter().enumerate().all(|(i, at)| (at - first - gap * i as f32).abs() <= within(i))
}

pub fn at_places(found: &[f32], places: &[f32]) -> bool { places.iter().all(|p| found.iter().any(|f| (f - p).abs() <= 12.0)) }

pub fn cents(a: f32, b: f32) -> f32 { 1200.0 * (a / b).log2() }

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, ms: f32, level: impl Fn(f32) -> f32) -> Sound {
        let mut s = blank(ms);
        for (i, v) in s.0.iter_mut().enumerate() { let t = i as f32 / RATE; *v = 10f32.powf(level(t * 1000.0) / 20.0) * (std::f32::consts::TAU * hz * t).sin(); }
        s
    }

    #[test]
    fn what_lies_above_a_frequency_is_measured_alone() {
        let with = |high: f32| { let mut s = tone(65.4, 700.0, |_| -10.0); add(&mut s, 0.0, &tone(1000.0, 700.0, |_| high)); s };
        assert!((with(-40.0).above(300.0) + 43.0).abs() < 0.2, "{}", with(-40.0).above(300.0));
        let apart = with(-34.0).above(300.0) - with(-40.0).above(300.0);
        assert!(apart > 5.9 && apart < 6.1, "{apart}");
        assert!((with(-34.0).loudness() - with(-40.0).loudness()).abs() < 0.1);
        assert!(tone(65.4, 700.0, |_| -10.0).above(300.0) < -80.0);
        assert!((tone(1000.0, 100.0, |_| -20.0).above(300.0) + 23.0).abs() < 0.3);
    }

    #[test]
    fn a_pumped_sound_dips_in_every_period_and_a_steady_one_does_not() {
        let pumped = |deep: f32, round: f32| tone(262.0, 2100.0, move |ms| -20.0 - deep * (1.0 - (ms + 130.0).rem_euclid(round) / round));
        let judged = |s: &Sound, by: f32| { let (at, deep) = s.dips(500.0); at.len() >= 2 && deep.iter().all(|d| *d >= by) && at.windows(2).all(|p| (p[1] - p[0] - 500.0).abs() <= 40.0) };
        assert!(judged(&pumped(22.5, 500.0), 20.0), "{:?}", pumped(22.5, 500.0).dips(500.0));
        assert!(!judged(&pumped(18.5, 500.0), 20.0));
        assert!(judged(&pumped(21.5, 530.0), 18.0));
        assert!(!judged(&pumped(21.5, 560.0), 18.0));
        assert!(!judged(&tone(262.0, 2100.0, |_| -20.0), 3.0));
        assert!(!judged(&tone(262.0, 2100.0, |ms| if ms > 600.0 && ms < 700.0 { -60.0 } else { -20.0 }), 3.0), "one dip is not a pump");
    }

    #[test]
    fn a_dip_after_each_kick_is_measured_past_its_tail() {
        let ducked = |by: f32| tone(65.4, 2000.0, move |ms| -20.0 - if ms % 500.0 < 300.0 { by } else { 0.0 });
        let kicks = [0.0, 500.0, 1000.0, 1500.0];
        assert_eq!(ducked(6.0).dips_after(&kicks).len(), 3);
        assert!(ducked(6.0).dips_after(&kicks).iter().all(|d| *d > 5.5 && *d < 6.5), "{:?}", ducked(6.0).dips_after(&kicks));
        assert!(ducked(0.0).dips_after(&kicks).iter().all(|d| d.abs() < 0.5));
    }

    #[test]
    fn a_neighbour_is_sought_a_hundredth_wide() {
        let with = |own: f32, beside: f32, size: f32| { let mut s = tone(4000.0 * own, 1200.0, |_| -20.0); add(&mut s, 0.0, &tone(4000.0 * beside, 1200.0, |_| size)); s.has_tone(4000.0) };
        for beside in [0.944, 1.059] {
            for off in [-1.0, 1.0] {
                assert!(!with(1.0, beside * (1.0 + 0.0108 * off), -20.0), "{beside} {off}: inside");
                assert!(with(1.0, beside * (1.0 + 0.0134 * off), -20.0), "{beside} {off}: outside");
            }
        }
        for off in [-1.0, 1.0] {
            assert!(with(1.0 + 0.0108 * off, 0.5, -20.0) && !with(1.0 + 0.0134 * off, 0.5, -20.0), "{off}: the tone itself");
        }
    }

    #[test]
    fn a_hit_is_told_where_it_is() {
        let hit = tone(1000.0, 200.0, |ms| -10.0 - ms * 0.2);
        let off: Vec<f32> = (0..20).map(|i| { let at = 300.0 + 1.37 * i as f32; let mut s = blank(900.0); add(&mut s, at, &hit); let found = s.onsets(); assert_eq!(found.len(), 1, "{found:?}"); found[0] - at }).collect();
        let mean = off.iter().sum::<f32>() / 20.0;
        assert!(mean.abs() < 1.0 && off.iter().all(|o| o.abs() < 4.0), "{mean} {off:?}");
    }

    #[test]
    fn only_the_strong_parts_of_a_hit_must_be_alike() {
        let hit = |high: f32| { let mut s = tone(500.0, 200.0, |_| -20.0); add(&mut s, 0.0, &tone(3000.0, 200.0, |_| -20.0 + 20.0 * high.log10())); s };
        let taken_for = |share: f32| { let mut one = blank(500.0); add(&mut one, 100.0, &hit(share)); let mut other = blank(500.0); add(&mut other, 100.0, &hit(1.6)); other.onsets_like(&one).len() };
        assert_eq!([taken_for(0.17), taken_for(0.235)], [1, 0]);
    }

    #[test]
    fn a_swell_is_ten_decibels_in_twenty_milliseconds() {
        let step = |from: f32, to: f32, over: f32| tone(1000.0, 1000.0, move |ms| from + (to - from) * ((ms - 500.0) / over).clamp(0.0, 1.0)).swells(300.0).iter().filter(|at| **at > 100.0).count();
        assert_eq!([step(-40.0, -29.2, 1.0), step(-40.0, -30.8, 1.0)], [1, 0]);
        assert_eq!([step(-40.0, -28.0, 20.0), step(-40.0, -28.0, 30.0)], [1, 0]);
        assert_eq!([step(-86.0, -75.5, 1.0), step(-91.0, -78.5, 1.0)], [1, 0]);
        let twice = |apart: f32| tone(1000.0, 1000.0, move |ms| if (300.0..320.0).contains(&ms) || (300.0 + apart..320.0 + apart).contains(&ms) { -20.0 } else { -60.0 }).swells(300.0).iter().filter(|at| **at > 100.0).count();
        assert_eq!([twice(135.0), twice(96.0)], [2, 1]);
    }

    #[test]
    fn a_dip_is_as_deep_and_where_it_is() {
        let narrow = tone(1000.0, 1500.0, |ms| if (240.0..282.0).contains(&(ms % 500.0)) { -50.0 } else { -20.0 }).dips(500.0);
        assert!(narrow.1.iter().all(|d| (d - 30.0).abs() < 1.0), "{narrow:?}");
        let brief = tone(1000.0, 1500.0, |ms| if (250.0..267.0).contains(&(ms % 500.0)) { -50.0 } else { -20.0 }).dips(500.0);
        assert!(brief.1.iter().all(|d| *d < 16.0), "{brief:?}");
        let floor = |rest: f32| tone(1000.0, 1500.0, move |ms| { let ms = ms % 500.0; if (200.0..300.0).contains(&ms) { -50.0 } else if (300.0..400.0).contains(&ms) { -50.0 + rest } else { -20.0 } }).dips(500.0).0[0];
        assert!((floor(0.85) - 300.0).abs() < 11.0 && (floor(1.15) - 250.0).abs() < 11.0, "{} {}", floor(0.85), floor(1.15));
        let shaped = tone(1000.0, 1000.0, |ms| if (200.0..280.0).contains(&(ms % 500.0)) { -26.0 } else if ms % 500.0 > 440.0 { -14.0 } else { -20.0 });
        assert!(shaped.dips_after(&[0.0, 500.0]).iter().all(|d| (d - 12.0).abs() < 0.15), "{:?}", shaped.dips_after(&[0.0, 500.0]));
        assert_eq!([shaped.dips_after(&[0.0, 350.0]).len(), shaped.dips_after(&[0.0, 330.0]).len()], [1, 0]);
    }

    #[test]
    fn soft_echoes_repeat_in_time() {
        let echoes = |gap: f32| tone(262.0, 2000.0, move |ms| { let n = (ms / gap).floor(); let into = ms - n * gap; -35.0 - 6.0 * n - if into < 12.0 { 20.0 - into * 1.6 } else if into < 70.0 { 0.0 } else { 40.0 } });
        let found = echoes(375.0).swells(375.0);
        assert!(found.len() >= 4 && found.windows(2).all(|p| (p[1] - p[0] - 375.0).abs() <= 12.0), "{found:?}");
        assert!(echoes(400.0).swells(375.0).windows(2).all(|p| (p[1] - p[0] - 375.0).abs() > 12.0));
        assert!(tone(262.0, 2000.0, |_| -30.0).swells(375.0).len() <= 1);
    }

    fn blank(ms: f32) -> Sound { Sound(vec![0.0; (ms * RATE / 1000.0) as usize], vec![]) }
    fn add(to: &mut Sound, at_ms: f32, what: &Sound) {
        let at = (at_ms * RATE / 1000.0) as usize;
        for (i, s) in what.0.iter().enumerate() { if let Some(t) = to.0.get_mut(at + i) { *t += s; } }
    }
    fn saw(hz: f32, ms: f32, size: f32, harmonics: usize) -> Sound {
        let mut s = blank(ms);
        for (i, v) in s.0.iter_mut().enumerate() {
            let t = i as f32 / RATE;
            for h in 1..=harmonics { *v += size * (std::f32::consts::TAU * hz * h as f32 * t).sin() / h as f32; }
        }
        s
    }
    fn kick() -> Sound {
        let mut s = blank(250.0);
        let mut turn = 0.0;
        for (i, v) in s.0.iter_mut().enumerate() {
            let t = i as f32 / RATE;
            turn += (50.0 + 150.0 * (-t * 60.0).exp()) / RATE;
            *v = 0.6 * (-t * 14.0).exp() * (std::f32::consts::TAU * turn).sin();
        }
        s
    }
    fn hat(seed: u32) -> Sound {
        let (mut s, mut r, mut last) = (blank(60.0), seed, 0.0);
        for (i, v) in s.0.iter_mut().enumerate() {
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (r >> 16) as f32 / 32768.0 - 1.0;
            *v = 0.25 * (noise - last) * (-(i as f32) / RATE * 90.0).exp();
            last = noise;
        }
        s
    }

    #[test]
    fn pitches_are_right_to_a_few_cents() {
        for key in 24..85 {
            let hz = 440.0 * 2f32.powf((key - 69) as f32 / 12.0);
            let heard = saw(hz, 400.0, 0.2, 12).pitch().unwrap();
            assert!(cents(heard, hz).abs() < 15.0, "{hz} heard as {heard}");
        }
        assert!(hat(5).pitch().is_none());
    }

    #[test]
    fn a_beat_is_found_under_a_bass() {
        let mut s = blank(2000.0);
        for i in 0..4 { add(&mut s, 60.0 + 500.0 * i as f32, &kick()); }
        assert!(every(&s.onsets(), 4, 500.0), "{:?}", s.onsets());
        for i in 0..8 { add(&mut s, 60.0 + 250.0 * i as f32, &hat(i)); }
        assert!(every(&s.onsets_like(&kick()), 4, 500.0), "{:?}", s.onsets_like(&kick()));
        assert!(every(&s.onsets_like(&hat(77)), 8, 250.0), "{:?}", s.onsets_like(&hat(77)));
        add(&mut s, 0.0, &saw(65.4, 2000.0, 0.05, 6));
        assert!(every(&s.onsets_like(&kick()), 4, 500.0), "{:?}", s.onsets_like(&kick()));
    }

    #[test]
    fn a_hit_cut_by_the_start_does_not_move_the_others() {
        assert!(every(&[0.0, 508.0, 1011.0, 1510.0], 4, 500.0));
        assert!(!every(&[0.0, 525.0, 1025.0, 1525.0], 4, 500.0));
        assert!(!every(&[0.0, 508.0, 1030.0, 1510.0], 4, 500.0));
    }

    #[test]
    fn a_missing_hit_or_a_late_hit_is_noticed() {
        let mut s = blank(2000.0);
        for i in [0, 1, 3] { add(&mut s, 60.0 + 500.0 * i as f32, &kick()); }
        assert!(!every(&s.onsets(), 4, 500.0));
        add(&mut s, 1085.0, &kick());
        assert!(!every(&s.onsets(), 4, 500.0));
    }

    #[test]
    fn what_rang_before_the_recording_is_no_hit() {
        let whole = saw(65.4, 2400.0, 0.05, 6);
        let cut = (400.0 * RATE / 1000.0) as usize;
        let mut s = Sound(whole.0[cut..].to_vec(), whole.0[cut - HEARD_BEFORE..cut].to_vec());
        assert!(s.onsets().is_empty(), "{:?}", s.onsets());
        for i in 0..4 { add(&mut s, 348.0 + 500.0 * i as f32, &kick()); }
        assert!(every(&s.onsets_like(&kick()), 4, 500.0), "{:?}", s.onsets_like(&kick()));
        let sudden = Sound(whole.0[cut..].to_vec(), vec![0.0; HEARD_BEFORE]);
        assert_eq!(sudden.onsets(), [0.0]);
    }

    #[test]
    fn a_loop_is_the_same_wherever_the_recording_begins() {
        let mut s = blank(6000.0);
        for i in 0..12 { add(&mut s, 500.0 * i as f32, &kick()); }
        for i in 0..24 { add(&mut s, 250.0 * i as f32, &hat(9)); }
        for i in 0..3 { add(&mut s, 200.0 + 2000.0 * i as f32, &saw(65.4, 250.0, 0.2, 12)); }
        let one = s.part(0.0, 2000.0);
        for from in [333.0, 1111.0, 2700.0, 3950.0] { let far = one.far_from(&s.part(from, from + 2000.0)); assert!(far < 1.0, "{from}: {far}"); }
        assert!(one.far_from(&kick()) > 2.5);
    }

    #[test]
    fn tones_of_a_chord() {
        let mut s = blank(600.0);
        for hz in [130.8, 155.6, 196.0] { add(&mut s, 0.0, &saw(hz, 600.0, 0.1, 8)); }
        for hz in [130.8, 155.6, 196.0] { assert!(s.has_tone(hz), "{hz}"); }
        for hz in [146.8, 164.8, 174.6, 220.0] { assert!(!s.has_tone(hz), "{hz}"); }
    }

    #[test]
    fn a_bass_line_is_found_between_kicks() {
        let mut s = blank(2000.0);
        for i in 0..4 {
            add(&mut s, 500.0 * i as f32, &kick());
            add(&mut s, 200.0 + 500.0 * i as f32, &saw(32.7, 250.0, 0.2, 12));
        }
        assert!(s.has_tone(32.7));
        assert!(!s.has_tone(65.4) && !s.has_tone(36.7));
    }

    #[test]
    fn colour_and_loudness_go_the_right_way() {
        let (dull, sharp) = (saw(110.0, 500.0, 0.1, 2), saw(110.0, 500.0, 0.1, 40));
        assert!(sharp.brightness() > dull.brightness() * 1.05);
        assert!(saw(110.0, 500.0, 0.2, 2).loudness() - dull.loudness() > 5.5);
        assert!(saw(800.0, 500.0, 0.1, 4).lows() < dull.lows() - 6.0);
        assert!(blank(300.0).silent() && !dull.silent());
        assert!(dull.far_from(&dull) < 0.5 && dull.far_from(&sharp) > 3.0);
    }
}
