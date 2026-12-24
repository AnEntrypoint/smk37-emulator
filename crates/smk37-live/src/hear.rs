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
    pub fn side(from: &[i16]) -> Sound { Sound(from.chunks_exact(2).map(|s| (s[0] as f32 - s[1] as f32) / 65536.0).collect(), vec![]) }
    pub fn after(before: &[i16], from: &[i16]) -> Sound { Sound(mono(from), mono(&before[before.len().saturating_sub(2 * HEARD_BEFORE)..])) }
    pub fn part(&self, from_ms: f32, to_ms: f32) -> Sound {
        let at = |ms: f32| ((ms * RATE / 1000.0) as usize).min(self.0.len());
        Sound(self.0[at(from_ms)..at(to_ms).max(at(from_ms))].to_vec(), vec![])
    }
    pub fn loudness(&self) -> f32 { db(self.0.iter().map(|s| s * s).sum::<f32>() / self.0.len().max(1) as f32) }
    pub fn peak(&self) -> f32 { self.0.iter().fold(0.0, |p, s| p.max(s.abs())) }
    pub fn silent(&self) -> bool { self.loudness() < SILENT_BELOW_DB }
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
    fn grows_at(&self, at: f32) -> bool { self.part(at, at + LEVEL_OVER_MS).loudness() - self.part(at - LEVEL_OVER_MS, at).loudness() > A_STRIKE_ADDS_DB }
    pub fn louder_starts(&self) -> Vec<f32> { self.onsets().into_iter().filter(|at| self.grows_at(*at)).collect() }
    fn mark(&self, at_ms: f32) -> Vec<f32> {
        let blank = at_ms < 5.0;
        let then = if blank && self.rang_before() { bands(&self.1) } else { bands(&self.part((at_ms - 15.0).max(0.0), at_ms.max(1.0)).0) };
        let blank = blank && !self.rang_before();
        (0..5).flat_map(|k| {
            let now = bands(&self.part(at_ms + 12.0 * k as f32, at_ms + 12.0 * k as f32 + 20.0).0);
            now.iter().zip(&then).map(|(n, t)| (n - if blank { 0.0 } else { *t }).max(0.0).sqrt()).collect::<Vec<_>>()
        }).collect()
    }
    fn lacks_bands_of(&self, at_ms: f32, one: &Sound) -> bool {
        let of = |s: &Sound, at: f32| { let mark = s.mark(at); (0..24).map(|b| db((0..5).map(|k| mark[k * 24 + b] * mark[k * 24 + b]).sum::<f32>())).collect::<Vec<f32>>() };
        let (here, own) = (of(self, at_ms), of(one, one.onsets().first().cloned().unwrap_or(KEPT_AROUND_MS)));
        let top = |s: &[f32]| s.iter().cloned().fold(-120.0, f32::max);
        let strong: Vec<usize> = (0..24).filter(|&b| own[b] > top(&own) - A_BAND_COUNTS_DB).collect();
        let quieter = top(&strong.iter().map(|&b| here[b]).collect::<Vec<_>>()) - top(&own);
        let short = strong.iter().filter(|&&b| here[b] < own[b] + quieter - A_BAND_IS_THERE_DB).count();
        short as f32 > 0.25 * strong.len() as f32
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
    pub fn plain(samples: Vec<f32>) -> Sound { Sound(samples, vec![]) }
    pub fn colour(&self) -> Vec<f32> {
        let parts: Vec<Vec<f32>> = self.0.chunks(WINDOW / 2).enumerate().map(|(i, _)| bands(&self.0[i * WINDOW / 2..(i * WINDOW / 2 + WINDOW).min(self.0.len())])).collect();
        (0..24).map(|b| db(parts.iter().map(|p| p[b]).sum::<f32>() / parts.len().max(1) as f32 + 1e-7)).collect()
    }
    pub fn far_from(&self, other: &Sound) -> f32 {
        self.colour().iter().zip(other.colour()).map(|(a, b)| (a - b).abs()).sum::<f32>() / 24.0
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
        let (levels, fine) = (self.levels(20.0), self.levels(5.0));
        let length = levels.len() as f32 * 20.0;
        if every_ms < 60.0 || length < 2.0 * every_ms { return (vec![], vec![]); }
        let ends = |of: &[f32]| (of.iter().cloned().fold(0.0, f32::min), of.iter().cloned().fold(-90.0, f32::max));
        let trough = |from: f32| {
            let part = |step: f32, count: usize| ((from / step).round() as usize).min(count)..(((from + every_ms) / step).round() as usize).min(count);
            let (least, most) = ends(&levels[part(20.0, levels.len())]);
            let (low, high) = ends(&fine[part(5.0, fine.len())]);
            let below: Vec<usize> = part(5.0, fine.len()).filter(|&i| fine[i] <= (low + high) / 2.0).collect();
            (below.iter().sum::<usize>() as f32 / below.len().max(1) as f32 * 5.0 + 2.5, most - least)
        };
        let start = (trough(0.0).0 + every_ms / 2.0) % every_ms;
        (0..((length - start) / every_ms + 0.01) as usize).map(|i| trough(start + i as f32 * every_ms)).unzip()
    }
    pub fn course_apart(&self, other: &Sound) -> f32 {
        let round: Vec<f32> = other.0.iter().chain(other.0.iter().take((20.0 * RATE / 1000.0) as usize)).cloned().collect();
        let levels = |s: &Sound| s.levels(20.0).into_iter().map(|v| v.max(QUIETEST_DB)).collect::<Vec<f32>>();
        let a = levels(self);
        [0.0, 5.0, 10.0, 15.0].iter().map(|later| {
            let b: Vec<f32> = levels(&Sound(round.clone(), vec![]).part(*later, 1e9)).into_iter().take(a.len()).collect();
            (0..a.len().min(b.len())).map(|shift| a.iter().zip(b.iter().cycle().skip(shift)).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32).fold(f32::MAX, f32::min)
        }).fold(f32::MAX, f32::min)
    }
    pub fn dips_after(&self, kicks: &[f32]) -> Vec<f32> {
        kicks.windows(2).filter(|k| k[1] - k[0] > 340.0).map(|k| self.part(k[1] - 60.0, k[1]).loudness() - self.part(k[0] + 200.0, k[0] + 280.0).loudness()).collect()
    }
    pub fn movement(&self) -> f32 {
        let steps: Vec<f32> = self.0.chunks(2205).map(|c| Sound(c.to_vec(), vec![]).loudness().max(-80.0)).collect();
        let mean = steps.iter().sum::<f32>() / steps.len().max(1) as f32;
        (steps.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / steps.len().max(1) as f32).sqrt()
    }
    pub fn length(&self) -> f32 {
        let levels = self.levels(LENGTH_STEP_MS);
        let top = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or((0, -90.0), |(i, v)| (i, *v));
        let end = levels.iter().rposition(|v| *v > top.1 - LENGTH_ENDS_BELOW_THE_TOP_DB).unwrap_or(top.0);
        (end + 1 - top.0) as f32 * LENGTH_STEP_MS
    }
    fn time_between_strikes(&self) -> Option<f32> {
        let mut gaps: Vec<f32> = self.onsets().windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_by(f32::total_cmp);
        gaps.get(gaps.len() / 2).cloned()
    }
    pub fn measure(&self, what: &str, side: &Sound) -> Option<f32> {
        if self.silent() { return None; }
        match what {
            "level" => Some(self.loudness()),
            "brightness" => Some(self.brightness().log2()),
            "pitch" => self.pitch().map(|hz| 12.0 * hz.log2()),
            "repeats" => Some(self.onsets().len() as f32),
            "time" => self.time_between_strikes(),
            "length" => Some(self.length()),
            "width" => Some(side.loudness() - self.loudness()),
            "movement" => Some(self.movement()),
            _ => None,
        }
    }
    pub fn colour_moves(&self) -> f32 {
        let steps: Vec<f32> = self.0.chunks_exact(8192).map(|c| Sound(c.to_vec(), vec![])).filter(|s| !s.silent()).map(|s| s.brightness().log2()).collect();
        steps.iter().cloned().fold(f32::MIN, f32::max) - steps.iter().cloned().fold(f32::MAX, f32::min)
    }
}

pub const MEASURES: [(&str, &str); 8] = [("level", "dB"), ("brightness", "octaves"), ("pitch", "semitones"), ("repeats", "strikes"), ("time", "ms"), ("length", "ms"), ("width", "dB"), ("movement", "dB")];
const LENGTH_ENDS_BELOW_THE_TOP_DB: f32 = 20.0;
const LENGTH_STEP_MS: f32 = 10.0;

pub const KEPT_AROUND_MS: f32 = 260.0;
const LOOKED_AROUND_MS: f32 = 100.0;
const OFF_THE_GRID_MS: f32 = 10.0;
const ROUND_IS_WHOLE_MS: f32 = 12.0;

const LEVEL_OVER_MS: f32 = 40.0;
const WITHIN_ONE_NOTE_MS: f32 = 100.0;
const QUIETEST_DB: f32 = -60.0;
pub const SILENT_BELOW_DB: f32 = -66.0;
const LAID_OVER_MS: f32 = 120.0;
const LAID_BESIDE_MS: f32 = 22.0;
const SAME_WAVE: f32 = 0.8;
const NOT_THAT_WAVE: f32 = 0.6;
const LEAST_SIZE: f32 = 0.05;
const A_SECOND_STRIKE: f32 = 0.85;
const HEARD_AMONG_OTHERS: f32 = 0.25;
const MOST_STRIKES: usize = 200;
const LEFT_OF_IT_AT_LEAST: f32 = 0.03;
const SURELY_LESS: f32 = 0.5;
const A_BAND_COUNTS_DB: f32 = 16.0;
const A_BAND_IS_THERE_DB: f32 = 12.0;
const FULL_SIZE: std::ops::Range<f32> = 0.6..1.6;
const ABOVE_THE_REST: f32 = 4.0;
const FALLS_ALIKE_DB: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Certainty { Yes, No, Unsure, SomethingStruck }

#[derive(Clone)]
pub struct Drum { pub sound: Sound, after_quiet: Sound, wave: Vec<f32>, repeats: bool, told_after: f32, pub alike_again: f32, turned: bool }

impl Drum {
    pub fn new(sound: Sound, again: &Sound) -> Drum {
        let begin = sound.0.iter().position(|v| v.abs() > 0.02 * sound.peak()).unwrap_or(0);
        let wave = sound.0[begin..(begin + (LAID_OVER_MS * RATE / 1000.0) as usize).min(sound.0.len())].to_vec();
        let quiet = vec![0.0; (KEPT_AROUND_MS * RATE / 1000.0) as usize];
        let after_quiet = Sound([&quiet[..], &sound.0[..]].concat(), vec![]);
        let told = after_quiet.onsets().first().map_or(0.0, |at| at - KEPT_AROUND_MS);
        let told_after = told - begin as f32 * 1000.0 / RATE;
        let mut drum = Drum { sound, after_quiet, wave, repeats: true, told_after, alike_again: 0.0, turned: false };
        drum.alike_again = if again.silent() { 0.0 } else { Laid::over(again, &drum).alike.iter().cloned().fold(0.0, f32::max) };
        drum.repeats = drum.alike_again > 0.95;
        drum
    }
    pub fn as_it_stands(sound: Sound, like: &Drum) -> Drum {
        if sound.silent() || sound.peak() < LEFT_OF_IT_AT_LEAST * like.sound.peak() { return like.clone(); }
        let now = Drum::new(sound, &like.sound);
        Drum { turned: now.alike_again < 0.95, repeats: like.repeats, ..now }
    }
    pub fn repeats(&self) -> bool { self.repeats }
    fn falls_by(&self, whole: &Sound, begin_ms: f32) -> f32 {
        let own = |from: f32, to: f32| bands(&Sound(self.wave.clone(), vec![]).part(from, to).0);
        let strongest = own(20.0, 43.0).iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(band, _)| band);
        let level = |from: f32| db(bands(&whole.part(begin_ms + from, begin_ms + from + 23.0).0)[strongest]);
        level(20.0) - level(95.0)
    }
}

struct Laid { size: Vec<f32>, alike: Vec<f32>, usual: f32 }

impl Laid {
    fn over(whole: &Sound, drum: &Drum) -> Laid {
        let (x, t) = (&whole.0, &drum.wave);
        let own = t.iter().map(|v| v * v).sum::<f32>();
        if x.len() < t.len() || own < 1e-6 { return Laid { size: vec![], alike: vec![], usual: 0.0 }; }
        let n = (x.len() + t.len()).next_power_of_two();
        let turned = |from: &[f32]| { let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]); re[..from.len()].copy_from_slice(from); transform(&mut re, &mut im); (re, im) };
        let ((a, b), (c, d)) = (turned(x), turned(t));
        let mut re: Vec<f32> = (0..n).map(|i| a[i] * c[i] + b[i] * d[i]).collect();
        let mut im: Vec<f32> = (0..n).map(|i| a[i] * d[i] - b[i] * c[i]).collect();
        transform(&mut re, &mut im);
        let energy: Vec<f64> = std::iter::once(0.0).chain(x.iter().scan(0.0f64, |sum, v| { *sum += (*v as f64) * (*v as f64); Some(*sum) })).collect();
        let places = x.len() - t.len() + 1;
        let size: Vec<f32> = (0..places).map(|i| re[i] / n as f32 / own).collect();
        let alike = (0..places).map(|i| size[i] * (own / ((energy[i + t.len()] - energy[i]) as f32 + 1e-9)).sqrt()).collect();
        let mut sorted: Vec<f32> = size.iter().step_by(37).map(|v| v.abs()).collect();
        sorted.sort_by(f32::total_cmp);
        let usual = sorted.get(sorted.len() * 7 / 10).cloned().unwrap_or(0.0);
        Laid { size, alike, usual }
    }
    fn best(&self, begin_ms: f32) -> Option<(usize, f32, f32)> {
        let place = |ms: f32| (ms.max(0.0) * RATE / 1000.0) as usize;
        (place(begin_ms - LAID_BESIDE_MS)..place(begin_ms + LAID_BESIDE_MS).min(self.size.len())).max_by(|a, b| self.size[*a].total_cmp(&self.size[*b])).map(|i| (i, self.size[i], self.alike[i]))
    }
    fn is_it(&self, size: f32, alike: f32) -> bool { alike >= SAME_WAVE || FULL_SIZE.contains(&size) && size >= ABOVE_THE_REST * self.usual && alike >= HEARD_AMONG_OTHERS }
    fn places(&self, drum: &Drum) -> Vec<(f32, Certainty)> {
        let wave = &drum.wave;
        let beside = (LAID_BESIDE_MS * RATE / 1000.0) as usize;
        let own = wave.iter().map(|v| v * v).sum::<f32>().max(1e-9);
        let echo: Vec<f32> = (0..wave.len()).map(|lag| wave[lag..].iter().zip(wave).map(|(a, b)| a * b).sum::<f32>() / own).collect();
        let (mut size, mut found, mut bigger) = (self.size.clone(), vec![], vec![]);
        while found.len() < MOST_STRIKES {
            let fits = |i: &usize| size[*i] > LEAST_SIZE && self.is_it(size[*i], self.alike[*i] * size[*i] / self.size[*i].abs().max(1e-6));
            let Some(at) = (0..size.len()).filter(fits).max_by(|a, b| size[*a].total_cmp(&size[*b])) else { break };
            let taken = size[at];
            for i in at.saturating_sub(echo.len() - 1)..(at + echo.len()).min(size.len()) { size[i] -= taken * echo[i.abs_diff(at)]; }
            let end = (at + beside).min(size.len());
            size[at.saturating_sub(beside)..end].fill(0.0);
            let may_be_its_ringing = bigger.iter().any(|&(b, size)| b < at && at - b < 2 * echo.len() && taken < A_SECOND_STRIKE * size);
            bigger.push((at, taken));
            found.push((at as f32 * 1000.0 / RATE + drum.told_after, if may_be_its_ringing { Certainty::Unsure } else { Certainty::Yes }));
        }
        found
    }
}
const A_STRIKE_ADDS_DB: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach { BothEnds, EndOnly, RecordingAlone }

pub struct Around { whole: Sound, lead_ms: f32, length_ms: f32, running: bool, from_ms: f32, to_ms: f32 }

impl Around {
    pub fn new(before: &[i16], heard: &[i16], after: &[i16], running: bool, calm_before: bool) -> Around {
        let ms = |s: &[i16]| (s.len() / 2) as f32 * 1000.0 / RATE;
        let before = &before[before.len().saturating_sub(2 * (KEPT_AROUND_MS * RATE / 1000.0) as usize)..];
        let whole = Sound(mono(&[before, heard, after].concat()), vec![]);
        let known = |s: &[i16]| running && ms(s) >= KEPT_AROUND_MS - 1.0;
        let length_ms = ms(heard);
        Around {
            whole, lead_ms: ms(before), length_ms, running,
            from_ms: if known(before) && calm_before { -LOOKED_AROUND_MS } else { 0.0 },
            to_ms: length_ms + if known(after) { LOOKED_AROUND_MS } else { 0.0 },
        }
    }
    fn seen(&self, found: Vec<f32>) -> Vec<f32> {
        let reach = LOOKED_AROUND_MS + ROUND_IS_WHOLE_MS;
        found.into_iter().map(|at| at - self.lead_ms).filter(|at| (-reach..self.length_ms + reach).contains(at)).collect()
    }
    pub fn strikes(&self) -> Vec<f32> { self.seen(self.whole.onsets()) }
    pub fn notes(&self) -> Vec<f32> {
        let mut found: Vec<f32> = vec![];
        for at in self.strikes() { if self.grows_louder_at(at) || found.last().map_or(true, |last| at - last > WITHIN_ONE_NOTE_MS) { found.push(at); } }
        found
    }
    pub fn strikes_like(&self, one: &Sound) -> Vec<f32> { self.seen(self.whole.onsets_like(one)) }
    pub fn strikes_of(&self, drum: &Drum, as_it_stands: bool) -> Vec<(f32, Certainty)> {
        let laid = drum.repeats.then(|| Laid::over(&self.whole, drum));
        let no = if as_it_stands && !drum.turned { Certainty::No } else { Certainty::Unsure };
        let judged = |at: f32| match &laid {
            None => if self.whole.lacks_bands_of(at, &drum.after_quiet) { no } else { Certainty::Yes },
            Some(laid) => match laid.best(at - drum.told_after) {
                Some((_, size, alike)) if laid.is_it(size, alike) => Certainty::Yes,
                Some((begin, size, alike)) => {
                    let begin = begin as f32 * 1000.0 / RATE;
                    let falls_apart = (drum.falls_by(&self.whole, begin) - drum.falls_by(&Sound(drum.wave.clone(), vec![]), 0.0)).abs();
                    if size < SURELY_LESS || alike < NOT_THAT_WAVE && falls_apart > FALLS_ALIKE_DB { no } else { Certainty::Unsure }
                }
                None => Certainty::Unsure,
            },
        };
        let mut found: Vec<(f32, Certainty)> = laid.iter().flat_map(|laid| laid.places(drum)).collect();
        for at in self.whole.onsets_like(&drum.after_quiet) {
            if found.iter().all(|f| (f.0 - at).abs() > LAID_BESIDE_MS + 5.0) { found.push((at, judged(at))); }
        }
        if drum.turned || !as_it_stands {
            for at in self.whole.onsets() { if found.iter().all(|f| (f.0 - at).abs() > LAID_BESIDE_MS + 5.0) { found.push((at, Certainty::SomethingStruck)); } }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kept = self.seen(found.iter().map(|f| f.0).collect());
        found.into_iter().map(|(at, known)| (at - self.lead_ms, known)).filter(|f| kept.contains(&f.0)).collect()
    }
    pub fn inside(&self, strikes: &[f32]) -> Vec<f32> { strikes.iter().cloned().filter(|at| (0.0..self.length_ms).contains(at)).collect() }

    fn missing(&self, strikes: &[f32], first: f32, gap: f32, off: f32) -> Vec<f32> {
        let begin = ((self.from_ms - first) / gap).ceil() as i32;
        (begin..).map(|i| first + i as f32 * gap).take_while(|at| *at < self.to_ms).filter(|at| strikes.iter().all(|s| (s - at).abs() > off)).collect()
    }

    pub fn steady(&self, strikes: &[f32], count: usize, gap: f32) -> Result<(), String> { self.steady_but_for(strikes, strikes, count, gap) }
    pub fn steady_but_for(&self, strikes: &[f32], strays: &[f32], count: usize, gap: f32) -> Result<(), String> {
        let inside = self.inside(strikes);
        if !self.is_rounds_of(count, gap) {
            let (these, those) = (every(&inside, count, gap), every(&self.inside(strays), count, gap));
            let right = if strays.len() > strikes.len() { these && those } else { these || those };
            return if right { Ok(()) } else { Err(String::new()) };
        }
        let surer = self.inside(if strays.len() < strikes.len() { strays } else { strikes });
        let Some(&first) = surer.first().or(inside.first()) else { return Err("no strike".into()) };
        let extra: Vec<f32> = self.sure(strays).into_iter().filter(|at| {
            let off = (at - first).rem_euclid(gap);
            off.min(gap - off) > OFF_THE_GRID_MS
        }).collect();
        let missing = self.missing(strikes, first, gap, OFF_THE_GRID_MS);
        if extra.is_empty() && missing.is_empty() { Ok(()) } else { Err(format!("missing at {missing:.0?}, out of step at {extra:.0?}")) }
    }

    pub fn in_places(&self, strikes: &[f32], zeros: &[f32], places: &[f32], round: f32, off: f32) -> Result<(), String> {
        let missing = |zero: f32| places.iter().flat_map(|p| self.missing(strikes, zero + p, round, off)).collect::<Vec<f32>>();
        let least = zeros.iter().map(|z| missing(*z)).min_by_key(Vec::len).ok_or("no strike to count from")?;
        if least.is_empty() { Ok(()) } else { Err(format!("missing at {least:.0?}")) }
    }
    pub fn comes_again(&self, strikes: &[f32], gap: f32) -> Result<(), String> {
        let sure = self.sure(strikes);
        if sure.is_empty() || self.length_ms < 2.0 * gap - ROUND_IS_WHOLE_MS { return Err("less than two rounds heard".into()); }
        let there = |at: f32| strikes.iter().any(|s| (s - at).abs() <= ROUND_IS_WHOLE_MS);
        let alone: Vec<f32> = sure.into_iter().filter(|at| [at - gap, at + gap].into_iter().any(|other| (self.from_ms..self.to_ms).contains(&other) && !there(other))).collect();
        if alone.is_empty() { Ok(()) } else { Err(format!("not in every round: {alone:.0?}")) }
    }
    pub fn out_of_place(&self, strikes: &[f32], zeros: &[f32], places: &[f32], round: f32, off: f32) -> Vec<f32> {
        let strays = |zero: f32| self.sure(strikes).into_iter().filter(|at| places.iter().all(|p| { let away = (at - zero - p).rem_euclid(round); away.min(round - away) > off })).collect::<Vec<f32>>();
        let missed = |zero: f32| places.iter().map(|p| self.missing(strikes, zero + p, round, off).len()).sum::<usize>();
        zeros.iter().map(|z| (missed(*z), strays(*z))).min_by_key(|(missed, strays)| (*missed, strays.len())).map(|(_, strays)| strays).unwrap_or_default()
    }
    pub fn grows_louder_at(&self, at: f32) -> bool {
        self.whole.grows_at(at + self.lead_ms)
    }
    pub fn is_rounds_of(&self, count: usize, gap: f32) -> bool { self.running && (count as f32 * gap - self.length_ms).abs() <= ROUND_IS_WHOLE_MS }
    pub fn reach(&self, by_rounds: bool) -> Reach {
        match (by_rounds, self.from_ms < 0.0, self.to_ms > self.length_ms) {
            (true, true, true) => Reach::BothEnds,
            (true, false, true) => Reach::EndOnly,
            _ => Reach::RecordingAlone,
        }
    }
    fn sure(&self, strikes: &[f32]) -> Vec<f32> { strikes.iter().cloned().filter(|at| (self.from_ms..self.to_ms).contains(at)).collect() }
    pub fn length(&self) -> f32 { self.length_ms }
    pub fn goes_round(&self, round: f32) -> bool { self.running && self.length_ms >= round - ROUND_IS_WHOLE_MS }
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
    fn a_silent_trough_is_told_by_its_middle() {
        let gated = tone(262.0, 2000.0, |ms| if (ms + 20.0) % 125.0 < 62.5 { -70.0 - 15.0 * ((ms * 0.37).sin()).abs() } else { -20.0 });
        let (at, deep) = gated.dips(125.0);
        assert!(at.len() >= 14 && deep.iter().all(|d| *d > 40.0) && at.windows(2).all(|p| (p[1] - p[0] - 125.0).abs() <= 6.0), "{at:?}");
    }

    #[test]
    fn shapes_that_differ_only_in_time_are_told_apart_and_the_same_one_begun_later_is_not() {
        let gated = |round: f32, open: f32, late: f32| tone(262.0, 2000.0, move |ms| if (ms + late).rem_euclid(round) < open * round { -20.0 } else { -50.0 });
        let apart = |b: Sound| gated(500.0, 0.5, 0.0).course_apart(&b);
        assert!(apart(gated(500.0, 0.5, 170.0)) < 1.0, "{}", apart(gated(500.0, 0.5, 170.0)));
        assert!(apart(gated(250.0, 0.5, 0.0)) > 5.0 && apart(gated(125.0, 0.5, 30.0)) > 5.0);
    }

    #[test]
    fn a_dip_is_as_deep_and_where_it_is() {
        let narrow = tone(1000.0, 1500.0, |ms| if (240.0..282.0).contains(&(ms % 500.0)) { -50.0 } else { -20.0 }).dips(500.0);
        assert!(narrow.1.iter().all(|d| (d - 30.0).abs() < 1.0), "{narrow:?}");
        let brief = tone(1000.0, 1500.0, |ms| if (250.0..267.0).contains(&(ms % 500.0)) { -50.0 } else { -20.0 }).dips(500.0);
        assert!(brief.1.iter().all(|d| *d < 16.0), "{brief:?}");
        let floor = |rest: f32| tone(1000.0, 1500.0, move |ms| { let ms = ms % 500.0; if (200.0..300.0).contains(&ms) { -50.0 } else if (300.0..400.0).contains(&ms) { -50.0 + rest } else { -20.0 } }).dips(500.0).0[0];
        assert!([0.85, 1.15, 14.0].iter().all(|rest| (floor(*rest) - 300.0).abs() < 4.0) && (floor(16.0) - 250.0).abs() < 4.0, "{} {}", floor(14.0), floor(16.0));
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

    fn bass(hz: f32, ms: f32) -> Sound {
        let mut s = saw(hz, ms, 0.25, 4);
        let end = s.0.len();
        for i in 0..200 { s.0[i] *= i as f32 / 200.0; s.0[end - 1 - i] *= i as f32 / 200.0; }
        s
    }
    fn heard(whole: &Sound, drum: &Drum) -> (usize, usize) {
        let found = cut(whole, 2100.0, 2000.0);
        let strikes: Vec<_> = found.strikes_of(drum, true).into_iter().filter(|s| (0.0..2000.0).contains(&s.0)).collect();
        (strikes.iter().filter(|s| s.1 == Certainty::Yes).count(), strikes.iter().filter(|s| s.1 == Certainty::Unsure).count())
    }

    #[test]
    fn a_drum_is_known_by_its_wave_alone_quieter_and_under_sixteen_notes() {
        let drum = Drum::new(kick(), &kick());
        assert!(drum.repeats());
        let whole = kicks_at((0..12).map(|i| 500.0 * i as f32));
        assert_eq!(heard(&whole, &drum), (4, 0));
        let mut quiet = whole.clone();
        for v in &mut quiet.0 { *v *= 0.2; }
        assert_eq!(heard(&quiet, &drum), (4, 0));
        let mut dense = whole;
        for i in 0..16 { add(&mut dense, 0.0, &saw(65.4 * 2f32.powf(i as f32 * 3.0 / 12.0), 6000.0, 0.03, 8)); }
        assert_eq!(heard(&dense, &drum).0, 4);
        let mut notes = blank(6000.0);
        for i in 0..16 { add(&mut notes, 0.0, &saw(65.4 * 2f32.powf(i as f32 * 3.0 / 12.0), 6000.0, 0.03, 8)); }
        assert_eq!(heard(&notes, &drum).0, 0);
    }

    #[test]
    fn a_bass_in_the_kick_s_places_is_no_kick() {
        let drum = Drum::new(kick(), &kick());
        for hz in [32.7, 41.2, 49.0, 55.0, 65.4, 98.0] {
            let mut s = blank(6000.0);
            for i in 0..12 { add(&mut s, 500.0 * i as f32, &bass(hz, 200.0)); }
            assert_eq!(heard(&s, &drum).0, 0, "{hz}");
        }
    }

    #[test]
    fn a_pumped_bass_has_no_kick_to_dip_after() {
        let drum = Drum::new(kick(), &kick());
        let mut s = blank(6000.0);
        for i in 0..12 { add(&mut s, 500.0 * i as f32 + 300.0, &bass(49.0, 200.0)); }
        let dips = |s: &Sound| { let a = cut(s, 2100.0, 2000.0); let kicks: Vec<f32> = a.strikes_of(&drum, true).into_iter().filter(|k| k.1 == Certainty::Yes).map(|k| k.0).collect(); s.part(2100.0, 4100.0).dips_after(&a.inside(&kicks)) };
        assert!(dips(&s).is_empty());
        for i in 0..12 { add(&mut s, 500.0 * i as f32, &kick()); }
        assert_eq!(dips(&s).len(), 3);
        assert!(dips(&s).iter().all(|d| *d >= 3.0), "{:?}", dips(&s));
    }

    #[test]
    fn a_change_of_colour_inside_a_note_is_no_second_note() {
        let note = |second_louder: f32| {
            let mut s = blank(6000.0);
            for i in 0..12 {
                add(&mut s, 500.0 * i as f32, &bass(262.0, 60.0));
                let mut second = bass(1400.0, 60.0);
                for v in &mut second.0 { *v *= second_louder; }
                add(&mut s, 500.0 * i as f32 + 58.0, &second);
            }
            cut(&s, 1900.0, 2000.0)
        };
        assert!(note(0.8).strikes().len() > note(0.8).notes().len());
        assert_eq!(note(0.8).inside(&note(0.8).notes()).len(), 4);
        assert_eq!(note(2.5).inside(&note(2.5).notes()).len(), 8);
    }

    #[test]
    fn only_a_start_that_gets_louder_is_a_louder_start() {
        let mut s = blank(1500.0);
        add(&mut s, 200.0, &bass(262.0, 300.0));
        let mut second = bass(1400.0, 300.0);
        for v in &mut second.0 { *v *= 0.8; }
        add(&mut s, 498.0, &second);
        add(&mut s, 1000.0, &bass(262.0, 300.0));
        let found = s.louder_starts();
        assert!(found.len() == 2 && (found[0] - 200.0).abs() < 12.0 && (found[1] - 1000.0).abs() < 12.0, "{found:?} of {:?}", s.onsets());
        for (by, grows) in [(1.8, false), (2.2, true), (-6.0, false)] {
            let step = tone(262.0, 400.0, move |ms| if ms < 200.0 { -30.0 } else { -30.0 + by });
            assert_eq!(step.grows_at(200.0), grows, "{by}");
        }
        let short = |ms: f32| tone(262.0, 400.0, move |at| if at < 200.0 || at > 200.0 + ms { -30.0 } else { -22.0 });
        assert!(!short(2.0).grows_at(200.0) && short(12.0).grows_at(200.0));
    }

    #[test]
    fn shapes_are_the_same_wherever_in_a_step_they_begin() {
        let gated = tone(262.0, 2000.0, |ms| if ms % 500.0 < 200.0 { -40.0 } else { -20.0 });
        let later = |ms: f32| { let mut s = gated.clone(); s.0.rotate_left((ms * RATE / 1000.0) as usize); s };
        for ms in [0.0, 5.0, 10.0, 15.0, 20.0, 260.0] { let apart = gated.course_apart(&later(ms)); assert!(apart < 0.3, "{ms}: {apart}"); }
        let steady = tone(262.0, 2000.0, |_| -20.0);
        for (deep, mean) in [(3.0, 1.5), (5.0, 2.5)] {
            let half = tone(262.0, 2000.0, move |ms| if ms < 1000.0 { -20.0 } else { -20.0 - deep });
            let apart = steady.course_apart(&half);
            assert!((apart - mean).abs() < 0.08, "{deep}: {apart}");
        }
    }

    #[test]
    fn a_bass_without_the_hiss_is_no_snare() {
        let snare = |seed: u32| { let mut s = blank(250.0); add(&mut s, 0.0, &hat(seed)); let mut body = saw(210.0, 250.0, 0.35, 2); for (i, v) in body.0.iter_mut().enumerate() { *v *= (-(i as f32) / RATE * 25.0).exp(); } add(&mut s, 0.0, &body); s };
        let drum = Drum::new(snare(5), &snare(6));
        let row = |one: &dyn Fn(u32) -> Sound| { let mut s = blank(6000.0); for i in 0..12 { add(&mut s, 500.0 * i as f32, &one(i)); } s };
        if !drum.repeats() { assert_eq!(heard(&row(&snare), &drum), (4, 0)); }
        for hz in [55.0, 110.0, 206.0] { assert_eq!(heard(&row(&|_| bass(hz, 200.0)), &drum).0, 0, "{hz}"); }
    }

    #[test]
    fn doubt_about_a_strike_leaves_the_line_open_both_ways() {
        let a = cut(&kicks_at((0..12).map(|i| 500.0 * i as f32)), 1900.0, 2000.0);
        let row = [100.0, 600.0, 1100.0, 1600.0];
        let judged = |surely: &[f32], perhaps: &[f32]| (a.steady_but_for(surely, perhaps, 4, 500.0).is_ok(), a.steady_but_for(perhaps, surely, 4, 500.0).is_ok());
        assert_eq!(judged(&row, &row), (true, true));
        assert_eq!(judged(&row, &[36.0, 100.0, 600.0, 1100.0, 1600.0]), (false, true));
        assert_eq!(judged(&[100.0, 1100.0, 1600.0], &row), (false, true));
        assert_eq!(judged(&[100.0, 1100.0, 1600.0], &[100.0, 1100.0, 1600.0]), (false, false));
        assert_eq!(judged(&[36.0, 100.0, 600.0, 1100.0, 1600.0], &[36.0, 100.0, 600.0, 1100.0, 1600.0]), (false, false));
    }

    #[test]
    fn a_drum_that_never_sounds_twice_the_same_is_judged_by_its_colour() {
        let drum = Drum::new(hat(5), &hat(6));
        assert!(!drum.repeats());
        let mut s = blank(6000.0);
        for i in 0..12 { add(&mut s, 500.0 * i as f32, &hat(i)); }
        assert_eq!(heard(&s, &drum), (4, 0));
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

    fn as_played(s: &Sound) -> Vec<i16> { s.0.iter().flat_map(|v| [(v * 32768.0) as i16; 2]).collect() }
    fn cut(whole: &Sound, from_ms: f32, length_ms: f32) -> Around {
        let at = |ms: f32| 2 * (ms * RATE / 1000.0) as usize;
        let all = as_played(whole);
        let (from, to) = (at(from_ms), at(from_ms + length_ms));
        Around::new(&all[..from], &all[from..to], &all[to..to + at(KEPT_AROUND_MS) + 2], true, true)
    }
    fn kicks_at(places: impl Iterator<Item = f32>) -> Sound {
        let mut s = blank(6000.0);
        for at in places { add(&mut s, at, &kick()); }
        s
    }
    fn four(a: &Around) -> Result<(), String> { a.steady(&a.strikes_like(&kick()), 4, 500.0) }
    fn at_four_places(a: &Around) -> Result<(), String> {
        let found = a.strikes_like(&kick());
        a.in_places(&found, &a.inside(&found), &[0.0, 500.0, 1000.0, 1500.0], 2000.0, 14.0)
    }
    const STEPS_OVER_THE_EDGE: std::ops::Range<i32> = -130..130;
    fn over_the_edge(whole: &Sound) -> impl Iterator<Item = (i32, Around)> + '_ { STEPS_OVER_THE_EDGE.filter(|ms| ms.abs() <= 16 || ms % 9 == 0).map(move |ms| (ms, cut(whole, 2000.0 + ms as f32, 2000.0))) }

    #[test]
    fn a_whole_loop_is_right_wherever_it_is_cut() {
        let whole = kicks_at((0..12).map(|i| 500.0 * i as f32));
        let mut wrong_without_the_margin = 0;
        for (ms, a) in over_the_edge(&whole) {
            assert_eq!((four(&a), at_four_places(&a)), (Ok(()), Ok(())), "{ms} {:?}", a.strikes_like(&kick()));
            wrong_without_the_margin += !every(&whole.part(2000.0 + ms as f32, 4000.0 + ms as f32).onsets_like(&kick()), 4, 500.0) as u32;
        }
        assert!(wrong_without_the_margin > 0);
    }

    #[test]
    fn a_kick_missing_in_every_round_is_found_at_every_cut() {
        for gone in 0..4 {
            let whole = kicks_at((0..12).filter(|i| i % 4 != gone).map(|i| 500.0 * i as f32));
            for (ms, a) in over_the_edge(&whole) { assert!(four(&a).is_err() && at_four_places(&a).is_err(), "{gone} {ms}"); }
        }
    }

    #[test]
    fn a_kick_missing_in_one_round_only_is_found_while_it_lies_in_sight() {
        for gone in 4..=8 {
            let whole = kicks_at((0..12).filter(|i| *i != gone).map(|i| 500.0 * i as f32));
            for (ms, a) in over_the_edge(&whole) {
                let at = 500.0 * gone as f32 - 2000.0 - ms as f32;
                if at > -85.0 && at < 2085.0 { assert!(four(&a).is_err() && at_four_places(&a).is_err(), "{gone} {ms}"); }
                if at < -115.0 || at > 2115.0 { assert!(four(&a).is_ok(), "{gone} {ms}"); }
            }
        }
    }

    #[test]
    fn a_round_that_comes_again_is_told_from_one_that_does_not() {
        let round = [0.0, 380.0, 1100.0, 1250.0];
        let played = |gone: Option<usize>| kicks_at((0..12).filter(|i| Some(*i) != gone).map(|i| 2000.0 * (i / 4) as f32 + round[i % 4]));
        for from in [140.0, 380.0, 385.0, 1000.0, 1095.0] {
            let judged = |gone| { let a = cut(&played(gone), from, 4000.0); a.comes_again(&a.strikes_like(&kick()), 2000.0) };
            assert_eq!(judged(None), Ok(()), "{from}");
            for gone in 4..8 { assert!(judged(Some(gone)).is_err(), "{from} {gone}"); }
        }
        assert!(cut(&blank(6000.0), 300.0, 4000.0).comes_again(&[], 2000.0).is_err());
    }

    #[test]
    fn a_doubled_kick_at_the_edge_stays_two() {
        let whole = kicks_at((0..12).flat_map(|i| [500.0 * i as f32, 500.0 * i as f32 + 60.0]).filter(|at| at % 2000.0 < 100.0 || at % 500.0 == 0.0));
        for (ms, a) in over_the_edge(&whole) {
            assert!(four(&a).is_err(), "{ms} {:?}", a.strikes());
            let found = a.strikes();
            let strays = a.out_of_place(&found, &a.inside(&found), &[0.0, 500.0, 1000.0, 1500.0], 2000.0, 12.0);
            assert!(strays.iter().any(|at| a.grows_louder_at(*at)), "{ms} {found:?} {strays:?}");
        }
    }

    #[test]
    fn a_whole_loop_has_nothing_out_of_place_and_a_note_s_end_grows_no_louder() {
        let whole = kicks_at((0..12).map(|i| 500.0 * i as f32));
        for (ms, a) in over_the_edge(&whole) {
            let found = a.strikes_like(&kick());
            assert_eq!(a.out_of_place(&found, &a.inside(&found), &[0.0, 500.0, 1000.0, 1500.0], 2000.0, 12.0), [0.0f32; 0], "{ms}");
        }
        let mut notes = blank(6000.0);
        for i in 0..12 { add(&mut notes, 500.0 * i as f32, &saw(65.4, 170.0, 0.2, 12)); }
        let a = cut(&notes, 2100.0, 2000.0);
        for i in 0..4 { assert!(!a.grows_louder_at(70.0 + 500.0 * i as f32) && a.grows_louder_at(400.0 + 500.0 * i as f32)); }
    }

    #[test]
    fn a_strike_adds_more_than_two_decibels_over_forty_milliseconds() {
        for hz in [262.0, 1000.0] {
            for (step_db, counted) in [(-3.0, false), (0.0, false), (1.8, false), (2.2, true), (6.0, true)] {
                let stepped = tone(hz, 6000.0, |ms| if ms < 3000.0 { -30.0 } else { -30.0 + step_db });
                assert_eq!(cut(&stepped, 2000.0, 2000.0).grows_louder_at(1000.0), counted, "{hz} {step_db}");
            }
            let short = |lasts: f32| cut(&tone(hz, 6000.0, move |ms| if (3000.0..3000.0 + lasts).contains(&ms) { -20.0 } else { -30.0 }), 2000.0, 2000.0).grows_louder_at(1000.0);
            assert_eq!((short(2.0), short(5.0)), (false, true), "{hz}");
        }
    }

    #[test]
    fn how_far_a_line_was_judged_is_told() {
        let quiet = vec![0i16; 2 * RATE as usize];
        let reach = |running, calm, after: usize| Around::new(&quiet, &quiet, &quiet[..after], running, calm).reach(true);
        let all = quiet.len();
        assert_eq!([reach(true, true, all), reach(true, false, all), reach(false, true, all), reach(true, true, 0)], [Reach::BothEnds, Reach::EndOnly, Reach::RecordingAlone, Reach::RecordingAlone]);
        assert_eq!(Around::new(&quiet, &quiet, &quiet, true, true).reach(false), Reach::RecordingAlone);
    }

    #[test]
    fn what_was_done_just_before_or_during_a_recording_asks_nothing_of_its_margins() {
        let begun = as_played(&kicks_at((4..8).map(|i| 500.0 * i as f32 + 30.0)));
        let (from, to) = (2 * (2.0 * RATE) as usize, 2 * (4.0 * RATE) as usize);
        let part = |running, calm| Around::new(&begun[..from], &begun[from..to], &begun[to..], running, calm);
        assert!(four(&part(false, false)).is_ok() && four(&part(true, false)).is_err());
        let goes_on = as_played(&kicks_at((4..12).map(|i| 500.0 * i as f32 + 480.0)));
        let part = |calm| Around::new(&goes_on[..from], &goes_on[from..to], &goes_on[to..], true, calm);
        assert!(four(&part(false)).is_ok() && four(&part(true)).is_err());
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
