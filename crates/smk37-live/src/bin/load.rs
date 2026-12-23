use fm1_core::Bus;
use smk37_live::keyboard::{Keyboard, Setup};

const RAM: std::ops::Range<u32> = 0x01C0_0000..0x01C8_0000;
const METER: u32 = 0x4442_4731;
const HALVES: u32 = 1;
const LATE: u32 = 5;
const LAST_US: u32 = 8;
const LOAD_IN_256THS: u32 = 9;

fn meter(k: &mut Keyboard) -> Option<u32> {
    let soc = &mut k.m.soc;
    RAM.step_by(4).find(|&at| at + 40 < RAM.end && soc.read32(at) == METER && soc.read32(at + 4 * HALVES) > 100)
}

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().collect();
    let [_, package, held, seconds] = &a[..] else { return Err("load <package.fwsc> <notes held> <seconds>".into()) };
    let bytes = std::fs::read(package).map_err(|e| e.to_string())?;
    let (held, seconds): (u8, u64) = (held.parse().map_err(|_| "notes")?, seconds.parse().map_err(|_| "seconds")?);
    let mut k = Keyboard::on(&bytes, None, Setup { strict: true, ..Default::default() })?;
    k.wait(4000)?;
    let at = meter(&mut k).ok_or("this firmware keeps no load meter where Felucca does")?;
    let word = |k: &mut Keyboard, n: u32| k.m.soc.read32(at + 4 * n);
    let tell = |k: &mut Keyboard, what: &str| {
        let (load, last, late) = (word(k, LOAD_IN_256THS), word(k, LAST_US), word(k, LATE));
        println!("{what}: load {:.1} %, last block {last} us, late {late}, loudest {}", load as f64 / 2.56, k.m.soc.periph.audio.iter().rev().take(8000).map(|s| s.unsigned_abs()).max().unwrap_or(0));
    };
    tell(&mut k, "idle");
    k.m.soc.usb.midi_send(&[0xC0, 0]);
    k.wait(300)?;
    for n in 0..held { k.m.soc.usb.midi_send(&[0x90, 48 + n * 3, 100]); }
    for _ in 0..seconds {
        k.wait(1000)?;
        tell(&mut k, &format!("{held} notes held"));
    }
    Ok(())
}
