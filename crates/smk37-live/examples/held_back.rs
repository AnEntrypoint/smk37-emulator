use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};

const PIECE_CYCLES: u64 = 2_000;
const CYCLES_A_MICROSECOND: u64 = 360;
const STRUCK_US: u64 = 2_500_000;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let build = Build::of(Some(&a[1])).unwrap();
    let late = build.symbol("smk_sound").map(|at| at + 4);
    let (mut right, mut apart) = (true, 0);
    for (name, strikes, at_us) in [("silence", false, 3_000_000), ("a loud note", true, 2_600_000), ("its tail", true, 0)] {
        for held_us in [0, 400, 1000, 1600, 3000] {
            let mut k = Keyboard::on(&build.package, None, Setup::default()).unwrap();
            k.run_until(STRUCK_US).unwrap();
            if strikes { k.key(12, true); k.wait(300); k.key(12, false); }
            if at_us > 0 { k.run_until(at_us).unwrap(); } else {
                loop {
                    let from = k.m.soc.periph.audio.len();
                    k.wait(20);
                    let loudest = k.m.soc.periph.audio[from..].iter().map(|v| v.unsigned_abs()).max().unwrap();
                    if loudest < 12 { break; }
                }
            }
            let from = k.m.soc.periph.audio.len();
            let (missed, seen, own) = (k.starved(), k.m.soc.converter.misses.len(), late.map(|at| k.word(at)));
            let until = k.m.soc.periph.cycles + held_us * CYCLES_A_MICROSECOND;
            while k.m.soc.periph.cycles < until { k.m.soc.advance(PIECE_CYCLES.min(until - k.m.soc.periph.cycles)); }
            k.wait(200);
            let loudest = k.m.soc.periph.audio[from..].iter().map(|v| v.unsigned_abs()).max().unwrap();
            let found = k.starved() - missed;
            let words: Vec<String> = k.m.soc.converter.misses[seen..].iter().map(|m| format!("{} of {} words", m.old_words, m.words)).collect();
            right &= (found > 0) == (held_us > 725) || held_us == 400;
            let counted = late.map(|at| k.word(at) - own.unwrap());
            apart += counted.is_some_and(|c| (c > 0) != (found > 0)) as u32;
            println!("{name} (loudest {loudest}), held for {held_us} us: {found} missed {words:?}, the firmware counts {:?}", counted);
        }
    }
    println!("holds in which the firmware's counter and the stores disagree about whether anything was late: {apart}");
    println!("{}", if right { "right" } else { "WRONG" });
}
