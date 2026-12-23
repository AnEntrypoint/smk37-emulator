use fm1_soc::check::Checks;
use fm1_soc::faults::{FaultKind, Faults};
use fm1_soc::machine::{Machine, Options};
use std::collections::BTreeMap;
use std::time::Instant;

const INSTRUCTIONS_A_LOOK: u32 = 20_000;
const NOTES_BEGIN_US: u64 = 2_500_000;
const MOST_SHOWN_OF_A_KIND: usize = 40;

fn now_us(m: &Machine) -> u64 { (m.soc.periph.cycles as u128 * 1_000_000 / m.soc.periph.hz as u128) as u64 }

fn keyboard(package: &[u8], jit: bool, seed: Option<u64>, until_us: u64) -> Result<Machine, String> {
    let mut m = Machine::from_package(package, None, &Options { jit, sfc: true, ..Options::default() })?;
    m.soc.flash.jedec = [0xb3, 0x60, 0x14];
    m.soc.usb_plug();
    if let Some(seed) = seed {
        let faults = Faults::from_seed(seed, &FaultKind::ALL, 1_000_000..until_us);
        print!("{faults}");
        faults.apply(&mut m);
    }
    Ok(m)
}

fn play(m: &mut Machine, until_us: u64) -> Result<f64, String> {
    let begun = Instant::now();
    let mut playing = false;
    while now_us(m) < until_us {
        m.run(INSTRUCTIONS_A_LOOK).map_err(|why| format!("stopped at {} us: {why}", now_us(m)))?;
        if !playing && now_us(m) >= NOTES_BEGIN_US {
            playing = true;
            for note in [48, 55, 60, 64] { m.soc.usb.midi_send(&[0x90, note, 100]); }
        }
    }
    Ok(begun.elapsed().as_secs_f64())
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let (Some(package), Some(ms)) = (a.get(1), a.get(2).and_then(|v| v.parse::<u64>().ok())) else { return Err("checked <package.fwsc> <milliseconds> [fault seed]".into()) };
    let seed = a.get(3).and_then(|v| v.parse().ok());
    let bytes = std::fs::read(package).map_err(|e| e.to_string())?;
    let until_us = ms * 1000;
    for (name, jit) in [("compiled", true), ("interpreted", false)] {
        let took = play(&mut keyboard(&bytes, jit, None, until_us)?, until_us)?;
        println!("{name}, no checks: {took:.2} s for {ms} ms");
    }
    let mut m = keyboard(&bytes, false, seed, until_us)?;
    m.check(Checks { stop: false, ..Checks::default() });
    match play(&mut m, until_us) {
        Ok(took) => println!("all checks: {took:.2} s for {ms} ms"),
        Err(why) => println!("{why}"),
    }
    if let Some(f) = m.faults() { for (at, what) in f.happened() { println!("at {at} us {what}"); } }
    let mut kinds = BTreeMap::new();
    for f in m.findings() { *kinds.entry(f.kind).or_insert(0) += 1; }
    println!("findings: {kinds:?}");
    let mut shown = BTreeMap::new();
    for f in m.findings() {
        let n = shown.entry(f.kind).or_insert(0);
        *n += 1;
        if *n <= MOST_SHOWN_OF_A_KIND { println!("{} times: {}", f.times, f.text); }
    }
    for s in m.stacks() {
        println!("stack core {} level {:?} from {:#010x}: {} bytes, deepest at pc {:#010x}, calls {:x?}", s.core, s.interrupt_level, s.from, s.depth(), s.pc, s.calls);
    }
    for i in m.interrupts() { println!("{i:?}"); }
    let covered = m.covered();
    println!("covered: {} bytes in {} pieces", covered.iter().map(|r| r.end - r.start).sum::<u32>(), covered.len());
    Ok(())
}
