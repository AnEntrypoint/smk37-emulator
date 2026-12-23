use crate::keyboard::Keyboard;
use crate::session::Session;
use crate::tie::Way;
use fm1_soc::central::Stage;

pub fn way(address: &str, interval: u16) -> Way { Way { address: address.into(), token: std::env::var("LAB_TOKEN").unwrap_or_default(), interval, mtu: 247 } }

pub fn meet(mut k: Keyboard, way: Way, seconds: u64) -> Result<(), String> {
    k.wait(3000);
    made_visible(&mut k);
    let mut session = Session::new(k, Some(way));
    let began = std::time::Instant::now();
    while !session.linked() {
        session.step()?;
        if began.elapsed().as_secs() > 60 { return Err(format!("no link within a minute: {}", session.trouble())); }
    }
    println!("linked after {:.1} s", began.elapsed().as_secs_f64());
    let zero = session.k.microseconds();
    let mut beat = 0;
    while session.k.microseconds() < zero + seconds * 1_000_000 {
        session.step()?;
        let due = (session.k.microseconds() - zero) / 250_000;
        if due > beat {
            beat = due;
            let key = 5 + (beat / 2 * 7 % 24) as u8;
            session.k.act(fm1_soc::Action::Vel { us: 5000 });
            session.k.act(fm1_soc::Action::Key { id: key, down: beat % 2 == 0 });
            if beat % 8 == 0 { session.k.act(fm1_soc::Action::Enc { enc: (beat / 8 % 8) as u8, clicks: 1 }); }
        }
    }
    let pace = &session.pace;
    println!("{:.0} % of real speed, {:.0} ms lost in {} slips", pace.speed * 100.0, pace.time_lost_ms, pace.slips);
    for (way, t) in session.tie.iter().flat_map(|tie| [("keyboard to MC-420", &tie.up), ("MC-420 to keyboard", &tie.down)]) {
        println!("{way}: {} packets, {} bytes, {:?}", t.packets, t.bytes, t.kinds);
    }
    println!("{:?}", session.k.m.soc.radio.counts);
    let tie = session.tie.as_ref().ok_or("no way to an MC-420")?;
    if !session.linked() || tie.links != 1 { return Err(format!("the link broke: {} links, {}", tie.links, session.trouble())); }
    if tie.up.of("note") == 0 && tie.up.of("HELLO") == 0 { return Err("no note left the keyboard".into()); }
    if tie.up.of("HELLO") > 0 && tie.down.of("ANNOUNCE") == 0 { return Err("the MC-420 did not answer HELLO".into()); }
    Ok(())
}

fn made_visible(k: &mut Keyboard) {
    match k.bluetooth_visible() {
        Ok(answer) => println!("Bluetooth command answered {answer:02x?}"),
        Err(_) => println!("the firmware takes no Bluetooth command, so it has to advertise by itself"),
    }
}

pub fn probe(mut k: Keyboard) -> Result<(), String> {
    k.wait(5000);
    made_visible(&mut k);
    k.m.soc.radio.central.connect(9, 247);
    let mut told = 0;
    for _ in 0..60 {
        k.wait(250);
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
        k.wait(120);
        k.act(fm1_soc::Action::Key { id: key, down: false });
        k.wait(120);
        for h in std::mem::take(&mut k.radio_heard) {
            println!("  key {key}: {:02x?} after {} us", h.bytes, h.at_us - pressed);
            if h.bytes.get(2).is_some_and(|b| b & 0xF0 == 0x90) { slowest = slowest.max(h.at_us - pressed); }
        }
    }
    k.m.soc.radio.central.to_keyboard.push_back(vec![0x80, 0x80, 0x90, 60, 100]);
    let before = k.m.soc.periph.audio.len();
    k.wait(500);
    let loudest = k.m.soc.periph.audio[before..].iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    println!("a note sent by radio: peak {loudest}; slowest key {slowest} us; {:?}", k.m.soc.radio.counts);
    k.wait(20_000);
    println!("20 s later: {:?}, {:?}, {:?}", k.m.soc.radio.central.stage, k.m.soc.radio.counts, k.m.soc.radio.central.history.iter().rev().take(12).collect::<Vec<_>>());
    if slowest == 0 { return Err("no key was heard over the radio".into()); }
    if k.m.soc.radio.central.stage != Stage::Ready { return Err("the link did not last".into()); }
    Ok(())
}
