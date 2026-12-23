use fm1_core::Bus;
use fm1_soc::{smk, Action};
use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};

const MAILBOX: u32 = 0x01C7FD80;
const WORD: &[u8] = b"usb_update_mode";

fn main() {
    let folder = std::env::args().nth(1).expect("a folder with package.fwsc and symbols.txt");
    let build = Build::of(Some(&folder)).unwrap();
    let whole = Keyboard::on(&build.package, None, Setup::default()).unwrap().flash();
    let packed = (build.symbol("_rt_load").expect("_rt_load") - 0x0200_0000 + 0x4000) as usize;
    let mut spoiled = whole.clone();
    for byte in &mut spoiled[packed + 0x200..packed + 0x400] { *byte ^= 0x5A; }
    for (contents, flash) in [("whole", &whole), ("spoiled", &spoiled)] {
        for (name, held) in [("nothing", &[][..]), ("KNOB BANK and REC", &[0u8, 17][..]), ("OCTAVE- and OCTAVE+", &[4, 5][..]), ("FADER BANK", &[1][..])] {
            let mut k = Keyboard::on(&build.package, Some(flash), Setup::default()).unwrap();
            for b in held { k.act(Action::Key { id: smk::BTN0 + b, down: true }); }
            let mut resets = 0;
            let mut after = None;
            while k.microseconds() < 4_000_000 && after.is_none() {
                match k.m.run(1000) { Ok(_) => {} Err(why) => { println!("  {why:?}"); break; } }
                if k.m.soc.resets != resets { resets = k.m.soc.resets; println!("  reset {resets} after {} ms", k.microseconds() / 1000); }
                if (0..WORD.len() as u32).all(|i| k.m.soc.read8(MAILBOX + i) == WORD[i as usize]) { after = Some(k.microseconds() / 1000); }
            }
            println!("{contents} contents, {name} held: download mode after {after:?} ms");
        }
    }
}
