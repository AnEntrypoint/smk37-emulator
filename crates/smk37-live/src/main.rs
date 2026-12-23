use fm1_soc::central::Stage;
use fm1_soc::reality::Reality;
use fm1_soc::spiflash::FlashTimes;
use smk37_live::keyboard::{flash_with_modules, Keyboard, Setup};
use smk37_live::page::Page;
use smk37_live::session::{Session, Way};
use std::path::Path;

const USAGE: &str = "smk37 play <package.fwsc> [--modules file] [--flash file] [--page port] [--mc420 host:port] [--interval units] [--worn] [--strict] [--loss share]
smk37 probe <package.fwsc> [--modules file] [--worn] [--strict] [--loss share]
The MC-420's token is read from LAB_TOKEN.";

struct Arguments(Vec<String>);
impl Arguments {
    fn has(&self, name: &str) -> bool { self.0.iter().any(|a| a == name) }
    fn value(&self, name: &str) -> Option<&str> { self.0.iter().position(|a| a == name).and_then(|i| self.0.get(i + 1)).map(|s| s.as_str()) }
    fn number<T: std::str::FromStr>(&self, name: &str, otherwise: T) -> T { self.value(name).and_then(|v| v.parse().ok()).unwrap_or(otherwise) }
    fn file(&self, name: &str) -> Result<Option<Vec<u8>>, String> { self.value(name).map(read).transpose() }
}

fn read(path: &str) -> Result<Vec<u8>, String> { std::fs::read(path).map_err(|e| format!("{path}: {e}")) }

fn started(a: &Arguments) -> Result<Keyboard, String> {
    let package = read(a.0.get(1).ok_or(USAGE)?)?;
    let flash = match (a.value("--flash").filter(|f| Path::new(f).exists()), a.file("--modules")?) {
        (Some(path), _) => Some(read(path)?),
        (None, Some(bundle)) => Some(flash_with_modules(&package, &bundle)?),
        _ => None,
    };
    let worn = a.has("--worn");
    let setup = Setup {
        strict: a.has("--strict"),
        reality: if worn { Reality::worn() } else { Reality::default() },
        flash_times: worn.then_some(FlashTimes::TYPICAL),
        radio: true,
    };
    let mut k = Keyboard::on(&package, flash.as_deref(), setup)?;
    k.m.soc.radio.central.loss = a.number("--loss", 0.0);
    Ok(k)
}

fn play(a: &Arguments) -> Result<(), String> {
    let mut k = started(a)?;
    k.wait(3000)?;
    if let Err(why) = k.bluetooth_visible() { println!("Bluetooth stays off: {why}"); }
    let way = a.value("--mc420").map(|address| Way {
        address: address.into(),
        token: std::env::var("LAB_TOKEN").unwrap_or_default(),
        interval: a.number("--interval", 9),
        mtu: 247,
    });
    let mut page = Page::open(a.number("--page", 8037))?;
    println!("http://127.0.0.1:{}", page.port);
    let mut session = Session::new(k, way);
    loop {
        session.step()?;
        page.serve(&mut session);
    }
}

fn probe(a: &Arguments) -> Result<(), String> {
    let mut k = started(a)?;
    k.wait(5000)?;
    let answer = k.bluetooth_visible()?;
    println!("Bluetooth command answered {answer:02x?}");
    k.m.soc.radio.central.connect(9, 247);
    let mut told = 0;
    for _ in 0..60 {
        k.wait(250)?;
        let central = &k.m.soc.radio.central;
        for line in central.history[told..].iter().take(6) { println!("  {:8.3} s {line}", k.microseconds() as f64 / 1e6); }
        told = central.history.len();
        if central.stage == Stage::Ready { break; }
    }
    println!("stage {:?}, name {:?}, {:?}", k.m.soc.radio.central.stage, k.m.soc.radio.central.name, k.m.soc.radio.counts);
    if k.m.soc.radio.central.stage != Stage::Ready { return Err("no link".into()); }
    k.radio_heard.clear();
    let mut slowest = 0;
    for key in [5u8, 12, 17, 24, 29] {
        k.act(fm1_soc::Action::Vel { us: 5000 });
        let pressed = k.microseconds();
        k.act(fm1_soc::Action::Key { id: key, down: true });
        k.wait(120)?;
        k.act(fm1_soc::Action::Key { id: key, down: false });
        k.wait(120)?;
        for h in std::mem::take(&mut k.radio_heard) {
            println!("  key {key}: {:02x?} after {} us", h.bytes, h.at_us - pressed);
            if h.bytes.get(2).is_some_and(|b| b & 0xF0 == 0x90) { slowest = slowest.max(h.at_us - pressed); }
        }
    }
    k.m.soc.radio.central.to_keyboard.push_back(vec![0x80, 0x80, 0x90, 60, 100]);
    let before = k.m.soc.periph.audio.len();
    k.wait(500)?;
    let loudest = k.m.soc.periph.audio[before..].iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    println!("a note sent by radio: peak {loudest}; slowest key {slowest} us; {:?}", k.m.soc.radio.counts);
    k.wait(20_000)?;
    println!("20 s later: {:?}, {:?}, {:?}", k.m.soc.radio.central.stage, k.m.soc.radio.counts, k.m.soc.radio.central.history.iter().rev().take(12).collect::<Vec<_>>());
    if slowest == 0 { return Err("no key was heard over the radio".into()); }
    if k.m.soc.radio.central.stage != Stage::Ready { return Err("the link did not last".into()); }
    Ok(())
}

fn main() {
    let a = Arguments(std::env::args().skip(1).collect());
    let done = match a.0.first().map(|s| s.as_str()) {
        Some("play") => play(&a),
        Some("probe") => probe(&a),
        _ => Err(USAGE.into()),
    };
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
