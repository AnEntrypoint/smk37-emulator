use fm1_core::Bus;
use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};
use smk37_live::wav;

const STEP_US: u64 = 200;
const WATCHED_US: u64 = 1_500_000;
const PORT_C_OUT: u32 = 0x5_0080;
const CODEC_HEARD: u32 = 1 << 6;
const WORDS: u32 = 128;
const POWER_CONTROL: u32 = 0x1_0000;
const RESTART: u32 = 1 << 4;
const PLAYED_KEYS: [u8; 3] = [12, 16, 19];

fn level(word: u32) -> u32 { ((word << 8) as i32 >> 8).unsigned_abs() }

fn watch(name: &str, k: &mut Keyboard, buffer: u32) -> bool {
    let (began, resets) = (k.microseconds(), k.m.soc.resets);
    let from = k.m.soc.periph.audio.len();
    let (mut heard_at, mut in_buffer, mut played, mut first) = (None, (0, 0), [0u32; 2], None);
    let mut seen = from;
    while k.microseconds() < began + WATCHED_US {
        k.run_until(k.microseconds() + STEP_US).unwrap();
        let now = k.microseconds() - began;
        let open = k.m.soc.read32(PORT_C_OUT) & CODEC_HEARD != 0;
        if open && heard_at.is_none() { heard_at = Some(now); }
        if !open && heard_at.is_some() { println!("  muted again at {now} us"); heard_at = None; }
        let most = (0..WORDS).map(|i| level(k.m.soc.read32(buffer + 4 * i))).max().unwrap();
        if most > in_buffer.0 { in_buffer = (most, now); }
        let sound = &k.m.soc.periph.audio;
        let loudest = sound[seen..].iter().map(|v| v.unsigned_abs() as u32).max().unwrap_or(0);
        seen = sound.len();
        played[open as usize] = played[open as usize].max(loudest);
        if loudest > 0 && first.is_none() { first = Some((now, loudest, open)); }
    }
    let late = k.m.soc.converter.misses.iter().map(|m| k.in_microseconds(m.began)).filter(|&at| at >= began).map(|at| at - began).max();
    println!("{name}: opened at {heard_at:?} us, last late half at {late:?} us, restarts {}", k.m.soc.resets - resets);
    println!("  loudest in 16 bit: while muted {}, once open {}; in 24 bit in the buffer {} at {} us; first sound {first:?}", played[0], played[1], in_buffer.0, in_buffer.1);
    let _ = std::fs::write(format!("/tmp/first-{}.wav", name.replace(' ', "-")), wav::file(&k.m.soc.periph.audio[from & !1..], 2, 44_118));
    played[1] == 0 && late.unwrap_or(0) < heard_at.unwrap_or(0)
}

fn main() {
    let build = Build::of(std::env::args().nth(1).as_deref()).unwrap();
    let buffer = build.symbol("sound_out").unwrap();
    let start = |flash: Option<&[u8]>| Keyboard::on(&build.package, flash, Setup::default()).unwrap();
    let mut silent = watch("first start", &mut start(None), buffer);

    let mut k = start(None);
    k.key(PLAYED_KEYS[0], true);
    watch("a key held from the start", &mut k, buffer);

    let mut k = start(None);
    k.run_until(2_500_000).unwrap();
    for key in PLAYED_KEYS { k.key(key, true); }
    k.wait(400);
    println!("before the restart the loudest is {}", k.loudest());
    let used = k.flash();
    k.m.soc.write32(POWER_CONTROL, RESTART);
    for key in PLAYED_KEYS { k.key(key, false); }
    silent &= watch("restart in the middle of a chord", &mut k, buffer);
    silent &= watch("start with used flash", &mut start(Some(&used)), buffer);
    println!("{}", if silent { "silent" } else { "NOT SILENT" });
}
