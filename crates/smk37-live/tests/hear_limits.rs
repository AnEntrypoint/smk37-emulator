#[path = "../src/hear.rs"]
#[allow(dead_code)]
mod hear;
use hear::{at_places, cents, every, Sound, RATE};
use std::f32::consts::TAU;

fn made(ms: f32, at: impl FnMut(f32) -> f32) -> Vec<f32> { (0..(ms * RATE / 1000.0) as usize).map(|i| i as f32 / RATE).map(at).collect() }
fn heard(wave: &[f32]) -> Sound { Sound::stereo(&wave.iter().flat_map(|v| [(v * 32768.0) as i16; 2]).collect::<Vec<_>>()) }
fn sine(hz: f32, size: f32, ms: f32) -> Vec<f32> { made(ms, |t| size * (TAU * hz * t).sin()) }
fn sum(a: &[f32], b: &[f32]) -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a + b).collect() }
fn noise(size: f32, ms: f32) -> Vec<f32> {
    let mut r = 1u32;
    made(ms, |_| { r = r.wrapping_mul(1664525).wrapping_add(1013904223); size * ((r >> 16) as f32 / 32768.0 - 1.0) })
}
fn gained(wave: &[f32], db: f32) -> Vec<f32> { wave.iter().map(|v| v * 10f32.powf(db / 20.0)).collect() }

#[test]
fn loudness_silence_and_channels() {
    assert!((heard(&vec![0.5; 4410]).loudness() + 6.02).abs() < 0.05);
    assert!((Sound::stereo(&[16384, 0].repeat(4410)).loudness() + 12.04).abs() < 0.05);
    let tone = sine(441.0, 2f32.sqrt(), 500.0);
    assert!(heard(&gained(&tone, -68.0)).silent());
    assert!(!heard(&gained(&tone, -64.0)).silent());
}

#[test]
fn hits_may_be_ten_milliseconds_off() {
    for off in [-9.0, 9.0] { assert!(every(&[60.0, 560.0 + off, 1060.0], 3, 500.0), "{off}"); }
    for off in [-11.0, 11.0] { assert!(!every(&[60.0, 560.0 + off, 1060.0], 3, 500.0), "{off}"); }
    assert!(every(&[509.0, 1009.0], 2, 500.0) && !every(&[511.0, 1011.0], 2, 500.0));
    assert!(every(&[0.0, 519.0, 1019.0], 3, 500.0) && !every(&[0.0, 521.0, 1021.0], 3, 500.0));
    assert!(every(&[60.0, 560.0, 1060.0], 2, 500.0) && !every(&[60.0, 560.0, 1060.0, 1560.0], 2, 500.0) && !every(&[60.0], 2, 500.0));
    for off in [-11.0, 11.0] { assert!(at_places(&[100.0 + off], &[100.0]), "{off}"); }
    for off in [-13.0, 13.0] { assert!(!at_places(&[100.0 + off], &[100.0]), "{off}"); }
}

#[test]
fn a_low_tone_may_be_forty_cents_off() {
    let off = |by: f32| heard(&sine(65.4 * 2f32.powf(by / 1200.0), 0.3, 400.0)).has_tone(65.4);
    for by in [-37.0, 0.0, 37.0] { assert!(off(by), "{by}"); }
    for by in [-43.0, 43.0] { assert!(!off(by), "{by}"); }
}

#[test]
fn a_high_tone_stands_out_from_its_neighbours() {
    let line = |n: f32| n * RATE / 65536.0;
    let beside = |other: f32, share: f32| heard(&sum(&sine(line(654.0), 0.1 * share.sqrt(), 1200.0), &sine(line(other), 0.1, 1200.0))).has_tone(line(654.0));
    for other in [617.0, 693.0] { assert!(beside(other, 4.5) && !beside(other, 3.6), "{other}"); }
    let under = |power: f32| heard(&sum(&sine(line(654.0), 0.8 * power.sqrt(), 1200.0), &sine(line(4456.0), 0.8, 1200.0))).has_tone(line(654.0));
    assert!(under(1.12e-4) && !under(0.9e-4));
}

#[test]
fn half_a_likeness_makes_a_pitch() {
    let with = |share: f32| heard(&sum(&sine(220.0, 0.2 * (2.0 * share).sqrt(), 300.0), &noise(0.2 * (3.0 * (1.0 - share)).sqrt(), 300.0))).pitch();
    assert!(with(0.57).is_some() && with(0.95).map_or(false, |p| cents(p, 220.0).abs() < 15.0), "{:?} {:?}", with(0.57), with(0.95));
    assert!(with(0.44).is_none(), "{:?}", with(0.44));
}

#[test]
fn a_quiet_hit_counts_from_a_fifth() {
    let hiss = noise(0.8, 150.0);
    let hit = |size: f32| { let mut wave = vec![0.0; 22000]; for (i, v) in hiss.iter().enumerate() { wave[4400 + i] = size * v; } wave };
    let one = heard(&hit(1.0));
    let after = |size: f32| heard(&[hit(1.0), hit(size)].concat()).onsets_like(&one).len();
    assert_eq!([after(0.235), after(0.17)], [2, 1]);
}

#[test]
fn distances_and_movements_are_in_decibels() {
    let wide = noise(0.3, 1000.0);
    let far = heard(&wide).far_from(&heard(&gained(&wide, -6.0)));
    assert!((far - 6.0).abs() < 0.3, "{far}");
    let steps = |down: f32| {
        let mut wave = sine(441.0, 0.5, 1000.0);
        wave.truncate(2205 * 20);
        for (i, v) in wave.iter_mut().enumerate() { if i / 2205 % 2 == 1 { *v *= down; } }
        heard(&wave).movement()
    };
    assert!((steps(0.25) - 6.02).abs() < 0.1, "{}", steps(0.25));
    assert!((steps(0.0) - (80.0 - 9.03) / 2.0).abs() < 0.2, "{}", steps(0.0));
}

#[test]
fn brightness_is_a_middle_and_lows_end_at_two_hundred() {
    let two = sum(&sine(500.0, 0.2, 1000.0), &sine(2000.0, 0.2, 1000.0));
    let middle = heard(&two).brightness();
    assert!((middle / 1000.0 - 1.0).abs() < 0.02, "{middle}");
    let mut wave = sine(500.0, 0.2, 1000.0);
    wave.extend(sine(1000.0, 0.2, 1000.0));
    let moves = heard(&wave).colour_moves();
    assert!((moves - 1.0).abs() < 0.03, "{moves}");
    let lows = heard(&sum(&sine(100.0, 0.4, 1000.0), &sine(1000.0, 0.2, 1000.0))).lows();
    assert!((lows - 6.02).abs() < 0.1, "{lows}");
    assert!(heard(&sine(185.0, 0.3, 1000.0)).lows() > 20.0 && heard(&sine(215.0, 0.3, 1000.0)).lows() < -20.0);
}
