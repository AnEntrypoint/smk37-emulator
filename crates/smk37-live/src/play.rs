use crate::keyboard::{contact_gap_us, Keyboard};
use crate::midi_ports;
use crate::picture::{as_seen, screen_rgb, SIDE};
use crate::right_of_way::Playing;
use crate::session::Session;
use crate::sound_card::SoundCard;
use crate::steps::as_words;
use crate::terminal::{self, Canvas, Cell, Colour, Input, Press, Terminal, NIGHT};
use fm1_soc::{smk, Action};
use std::collections::HashMap;
use std::sync::mpsc::{channel, sync_channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(40);
const TOUCH: u16 = 800;
const VELOCITY: u8 = 100;
const NOTE_WITHOUT_RELEASE: Duration = Duration::from_millis(180);
const PANEL_WIDTH: usize = 66;
const PANEL_HEIGHT: usize = 24;
const KEYS_HEIGHT: usize = 4;
const LOWEST_NOTE: u8 = 48;
const DRUM_CHANNEL: u8 = 9;
const FIRST_DRUM: u8 = 36;
const FADER_STEP: i32 = 32;
const FADER_WIDTH: usize = 16;
const SLOW: f64 = 0.985;
const LAMP: Colour = [255, 96, 64];
const LINE: Colour = [70, 74, 82];
const TEXT: Colour = [205, 208, 214];
const FAINT: Colour = [120, 124, 132];
const CHOSEN: Colour = [255, 214, 90];

const BUTTON_NAMES: [&str; 18] = ["KNOB BANK", "FADER BANK", "<", ">", "OCTAVE-", "OCTAVE+", "ARP", "REPEAT", "SCALE", "CHORD", "GLOBE", "BT", "PATCH", "PARA", "FX", "SEQ", "PLAY", "REC"];
const BUTTON_KEYS: [&str; 18] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "9", "0", "-", "=", "space", "enter"];
const PAD_KEYS: [&str; 16] = ["1", "2", "3", "4", "5", "6", "7", "8", "q", "w", "e", "r", "t", "y", "u", "i"];
const NOTE_KEYS: [&str; 17] = ["z", "s", "x", "d", "c", "v", "g", "b", "h", "n", "j", "m", ",", "l", ".", ";", "/"];
const SLIDERS: [(&str, u8); 7] = [("F1", smk::ANALOG_FADER0), ("F2", smk::ANALOG_FADER0 + 1), ("F3", smk::ANALOG_FADER0 + 2), ("F4", smk::ANALOG_FADER0 + 3), ("PITCH", smk::ANALOG_PITCH), ("MOD", smk::ANALOG_MOD), ("PEDAL", smk::ANALOG_PEDAL)];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Part { Key(u8), Button(u8), Pad(u8), Knob(u8), Slider(usize) }

#[derive(Clone)]
struct Look { screen: Vec<u8>, pads: [u32; 16], lamps: Vec<f32>, down: Vec<Part>, latched: Vec<Part>, sliders: [u16; 7], turned: [i32; 8], chosen: Part, status: String, slow: bool }

#[derive(Clone, Copy)]
struct Place { screen: (usize, usize), panel: usize, keys_row: usize }

impl Place {
    fn of(width: usize, height: usize) -> Place {
        let columns = width.saturating_sub(PANEL_WIDTH + 1).min(120);
        let rows = (columns / 2).min(height.saturating_sub(KEYS_HEIGHT + 3));
        Place { screen: (rows * 2, rows), panel: rows * 2 + 1, keys_row: rows.max(PANEL_HEIGHT.min(height.saturating_sub(KEYS_HEIGHT + 2))) }
    }

    fn rectangle(&self, part: Part) -> (usize, usize, usize, usize) {
        let x = self.panel;
        match part {
            Part::Knob(k) => (x + k as usize * 8, 0, 7, 2),
            Part::Slider(s) => (x + s % 2 * 32, 3 + s / 2, 31, 1),
            Part::Button(b) => (x + b as usize % 6 * 11, 8 + b as usize / 6 * 3, 10, 2),
            Part::Pad(p) => (x + p as usize % 8 * 8, 17 + p as usize / 8 * 4, 7, 3),
            Part::Key(k) => {
                let whites = |k: u8| (0..k).filter(|n| !black(*n)).count();
                if black(k) { (whites(k) * 4 - 1, self.keys_row, 2, 2) } else { (whites(k) * 4, self.keys_row, 3, KEYS_HEIGHT) }
            }
        }
    }

    fn at(&self, column: usize, row: usize) -> Option<Part> {
        parts().find(|&part| { let (x, y, w, h) = self.rectangle(part); (x..x + w).contains(&column) && (y..y + h).contains(&row) })
    }
}

fn black(key: u8) -> bool { matches!(key % 12, 1 | 3 | 6 | 8 | 10) }

fn parts() -> impl Iterator<Item = Part> {
    let keys = (0..smk::NKEY as u8).filter(|k| black(*k)).chain((0..smk::NKEY as u8).filter(|k| !black(*k))).map(Part::Key);
    (0..8).map(Part::Knob).chain((0..SLIDERS.len()).map(Part::Slider)).chain((0..18).map(Part::Button)).chain((0..16).map(Part::Pad)).chain(keys)
}

fn mixed(a: Colour, b: Colour, share: f32) -> Colour { std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * share.clamp(0.0, 1.0)) as u8) }

fn draw(c: &mut Canvas, place: Place, look: &Look, pictures: bool) {
    c.clear();
    if !pictures { c.image(0, 0, place.screen.0, place.screen.1, SIDE, &look.screen); }
    for part in parts().collect::<Vec<_>>().into_iter().rev() {
        let (x, y, w, h) = place.rectangle(part);
        let (held, latched) = (look.down.contains(&part), look.latched.contains(&part));
        let name = if part == look.chosen { CHOSEN } else { TEXT };
        match part {
            Part::Knob(k) => {
                let turned = look.turned[k as usize];
                c.text(x, y, &format!("K{} {}", k + 1, ['↑', '↗', '→', '↘', '↓', '↙', '←', '↖'][turned.div_euclid(3).rem_euclid(8) as usize]), name, NIGHT);
                c.text(x, y + 1, &format!("{turned:+}"), FAINT, NIGHT);
            }
            Part::Slider(s) => {
                let value = look.sliders[s];
                let full = value as usize * FADER_WIDTH / 1023;
                c.text(x, y, SLIDERS[s].0, name, NIGHT);
                for i in 0..FADER_WIDTH { c.put(x + 6 + i, y, Cell { sign: if i < full { '█' } else { '─' }, ink: if i < full { TEXT } else { LINE }, paper: NIGHT }); }
                c.text(x + 7 + FADER_WIDTH, y, &format!("{value:4}"), FAINT, NIGHT);
            }
            Part::Button(b) => {
                let paper = mixed([38, 40, 46], LAMP, look.lamps.get(b as usize).copied().unwrap_or(0.0).sqrt());
                c.fill(x, y, w, h, paper);
                c.text(x, y, BUTTON_NAMES[b as usize], if held { CHOSEN } else { [240; 3] }, paper);
                c.text(x, y + 1, &format!("{}{}", BUTTON_KEYS[b as usize], if latched { " held" } else { "" }), mixed(paper, [255; 3], 0.45), paper);
            }
            Part::Pad(p) => {
                let paper = mixed([34, 36, 41], as_seen(look.pads[p as usize]), if look.pads[p as usize] == 0 { 0.0 } else { 1.0 });
                c.fill(x, y, w, h, paper);
                let ink = if paper.iter().map(|v| *v as u32).sum::<u32>() > 380 { [10; 3] } else { [190; 3] };
                c.text(x, y, &format!("{}{}", p + 1, if held { " ●" } else { "" }), ink, paper);
                c.text(x, y + 2, PAD_KEYS[p as usize], ink, paper);
            }
            Part::Key(k) => {
                let paper = if held { CHOSEN } else if black(k) { [28, 28, 32] } else { [214, 214, 208] };
                c.fill(x, y, w, h, paper);
                if let Some(name) = NOTE_KEYS.get(k as usize) { c.text(x + (w - 1) / 2, y + h - 1, name, if black(k) && !held { [170; 3] } else { [40; 3] }, paper); }
            }
        }
    }
    let row = place.keys_row + KEYS_HEIGHT;
    c.text(0, row, &look.status, if look.slow { [255, 90, 70] } else { TEXT }, NIGHT);
    c.text(0, row + 1, "right click holds a part down · wheel or arrows turn · Tab notes this moment · Ctrl-C ends", FAINT, NIGHT);
}

fn artist(abilities: terminal::Abilities, looks: Receiver<Look>) {
    let (mut size, mut c, mut shown) = ((0, 0), Canvas::new(1, 1), vec![]);
    for look in looks {
        let now = terminal::size();
        if now != size {
            size = now;
            c = Canvas::new(size.0, size.1);
            shown.clear();
            terminal::say("\x1b[0m\x1b[2J");
        }
        let place = Place::of(size.0, size.1);
        draw(&mut c, place, &look, abilities.pictures);
        let mut out = c.changes();
        if abilities.pictures && place.screen.1 > 0 && look.screen != shown {
            out += &terminal::picture(0, 0, place.screen.0, place.screen.1, SIDE, &look.screen);
            shown.clone_from(&look.screen);
        }
        terminal::say(&out);
    }
}

pub struct Hands { down: HashMap<Part, u32>, latched: Vec<Part>, sliders: [u16; 7], turned: [i32; 8], chosen: Part, pointer: Option<(Part, usize)>, releases: Vec<(Instant, Part)>, pub done: String, pub notes: usize }

impl Hands {
    fn new(k: &Keyboard) -> Hands {
        Hands { down: HashMap::new(), latched: vec![], sliders: SLIDERS.map(|s| k.m.soc.periph.smk.analog(s.1)), turned: [0; 8], chosen: Part::Knob(0), pointer: None, releases: vec![], done: String::new(), notes: 0 }
    }

    fn act(&mut self, k: &mut Keyboard, action: Action) {
        if let Some(words) = as_words(&action) { self.done += &format!("{} {words}\n", k.microseconds()); }
        k.act(action);
    }

    fn press(&mut self, k: &mut Keyboard, part: Part, velocity: u8) {
        let count = self.down.entry(part).or_insert(0);
        *count += 1;
        if *count > 1 { return; }
        match part {
            Part::Key(id) => { self.act(k, Action::Vel { us: contact_gap_us(velocity) }); self.act(k, Action::Key { id, down: true }); }
            Part::Button(b) => self.act(k, Action::Key { id: smk::BTN0 + b, down: true }),
            Part::Pad(ch) => self.act(k, Action::Adc { ch, value: if velocity == VELOCITY { TOUCH } else { 200 + velocity as u16 * 6 } }),
            _ => {}
        }
    }

    fn release(&mut self, k: &mut Keyboard, part: Part) {
        let Some(count) = self.down.get_mut(&part) else { return };
        *count -= 1;
        if *count > 0 { return; }
        self.down.remove(&part);
        match part {
            Part::Key(id) => self.act(k, Action::Key { id, down: false }),
            Part::Button(b) => self.act(k, Action::Key { id: smk::BTN0 + b, down: false }),
            Part::Pad(ch) => self.act(k, Action::Adc { ch, value: 0 }),
            _ => {}
        }
    }

    fn turn(&mut self, k: &mut Keyboard, part: Part, clicks: i32) {
        match part {
            Part::Knob(enc) => { self.turned[enc as usize] += clicks; self.act(k, Action::Enc { enc, clicks }); }
            Part::Slider(s) => self.slide(k, s, self.sliders[s] as i32 + clicks * FADER_STEP),
            _ => {}
        }
    }

    fn slide(&mut self, k: &mut Keyboard, slider: usize, value: i32) {
        self.sliders[slider] = value.clamp(0, 1023) as u16;
        self.act(k, Action::Adc { ch: SLIDERS[slider].1, value: self.sliders[slider] });
    }

    fn part_of(name: &str) -> Option<Part> {
        let at = |list: &[&str]| list.iter().position(|n| *n == name).map(|i| i as u8);
        at(&BUTTON_KEYS).map(Part::Button).or(at(&PAD_KEYS).map(Part::Pad)).or(at(&NOTE_KEYS).map(Part::Key))
    }

    fn choose(&mut self, by: i32) {
        let now = match self.chosen { Part::Knob(k) => k as i32, Part::Slider(s) => 8 + s as i32, _ => 0 };
        let next = (now + by).rem_euclid(8 + SLIDERS.len() as i32);
        self.chosen = if next < 8 { Part::Knob(next as u8) } else { Part::Slider(next as usize - 8) };
    }

    fn input(&mut self, k: &mut Keyboard, input: Input, place: Place, releases: bool) -> bool {
        match input {
            Input::Closed => return false,
            Input::Key(name, press) => {
                if name == "ctrl-c" { return false; }
                match name.as_str() {
                    "tab" if press == Press::Down => { self.notes += 1; self.done += &format!("{} mark\n", k.microseconds()); }
                    "left" | "right" if press != Press::Up => self.choose(if name == "left" { -1 } else { 1 }),
                    "up" | "down" if press != Press::Up => { let part = self.chosen; self.turn(k, part, if name == "up" { 1 } else { -1 }); }
                    _ => {}
                }
                let Some(part) = Hands::part_of(&name) else { return true };
                match press {
                    Press::Up => self.release(k, part),
                    Press::Again => {}
                    Press::Down if releases => self.press(k, part, VELOCITY),
                    Press::Down => {
                        let until = Instant::now() + NOTE_WITHOUT_RELEASE;
                        if let Some(waiting) = self.releases.iter_mut().find(|r| r.1 == part) { waiting.0 = until; } else { self.press(k, part, VELOCITY); self.releases.push((until, part)); }
                    }
                }
            }
            Input::Mouse { column, row, button, down, moving } => self.mouse(k, place, (column, row), button, down, moving),
        }
        true
    }

    fn mouse(&mut self, k: &mut Keyboard, place: Place, (column, row): (usize, usize), button: u8, down: bool, moving: bool) {
        let under = place.at(column, row);
        if button & 64 != 0 {
            if let Some(part @ (Part::Knob(_) | Part::Slider(_))) = under { self.chosen = part; self.turn(k, part, if button & 1 == 0 { 1 } else { -1 }); }
            return;
        }
        let drag = |x: usize| (column.saturating_sub(x + 6)).min(FADER_WIDTH) as i32 * 1023 / FADER_WIDTH as i32;
        if moving {
            match self.pointer {
                Some((Part::Slider(s), _)) => { let x = place.rectangle(Part::Slider(s)).0; self.slide(k, s, drag(x)); }
                Some((part @ Part::Knob(_), from)) if from != column => { self.turn(k, part, column as i32 - from as i32); self.pointer = Some((part, column)); }
                _ => {}
            }
        } else if !down {
            if let Some((part, _)) = self.pointer.take() { self.release(k, part); }
        } else if let Some(part) = under {
            if matches!(part, Part::Knob(_) | Part::Slider(_)) { self.chosen = part; }
            if button == 2 {
                if let Some(at) = self.latched.iter().position(|p| *p == part) { self.latched.remove(at); self.release(k, part); }
                else if !matches!(part, Part::Knob(_) | Part::Slider(_)) { self.latched.push(part); self.press(k, part, VELOCITY); }
                return;
            }
            self.pointer = Some((part, column));
            if let Part::Slider(s) = part { self.slide(k, s, drag(place.rectangle(part).0)); } else { self.press(k, part, VELOCITY); }
        }
    }

    fn midi(&mut self, k: &mut Keyboard, message: &[u8]) {
        let (kind, channel) = (message[0] & 0xF0, message[0] & 15);
        match (kind, message[1], message[2]) {
            (0x80 | 0x90, note, velocity) => {
                let part = if channel == DRUM_CHANNEL { note.checked_sub(FIRST_DRUM).filter(|p| *p < 16).map(Part::Pad) } else { note.checked_sub(LOWEST_NOTE).filter(|n| *n < smk::NKEY as u8).map(Part::Key) };
                let Some(part) = part else { return };
                if kind == 0x90 && velocity > 0 { self.press(k, part, velocity); } else { self.release(k, part); }
            }
            (0xE0, low, high) => { let bend = ((high as i32) << 7 | low as i32) - 8192; self.slide(k, 4, smk::PITCH_REST as i32 + bend * if bend < 0 { smk::PITCH_REST - smk::PITCH_BOTTOM } else { smk::PITCH_TOP - smk::PITCH_REST } as i32 / 8192); }
            (0xB0, 1, value) => self.slide(k, 5, smk::MOD_REST as i32 - value as i32 * (smk::MOD_REST - smk::MOD_TOP) as i32 / 127),
            (0xB0, 64, value) => self.slide(k, 6, if value >= 64 { 1000 } else { 20 }),
            _ => {}
        }
    }

    fn let_go(&mut self, k: &mut Keyboard) {
        let now = Instant::now();
        let due: Vec<Part> = self.releases.iter().filter(|r| r.0 <= now).map(|r| r.1).collect();
        self.releases.retain(|r| r.0 > now);
        for part in due { self.release(k, part); }
    }
}

pub struct Wishes { pub silent: bool, pub midi: Option<String>, pub seconds: Option<u64> }

pub fn play(session: &mut Session, wishes: &Wishes) -> Result<Hands, String> {
    let playing = Playing::begin();
    let mut touches = 0;
    let mut sound = if wishes.silent { None } else { Some(SoundCard::open()?) };
    let (give_midi, midi) = channel();
    let ports = match midi_ports::listen(wishes.midi.as_deref(), give_midi) { Ok(ports) if ports.is_empty() => "no MIDI keyboard".into(), Ok(ports) => ports.join(", "), Err(why) => why };
    let terminal = if terminal::is_there() { Some(Terminal::take()?) } else { None };
    let abilities = terminal.as_ref().map(|t| t.abilities).unwrap_or_default();
    if terminal.is_none() && wishes.seconds.is_none() { return Err("play needs a terminal; without one give --seconds, or use run, shot or listen".into()); }
    let (give_input, input) = channel();
    if terminal.is_some() { terminal::listen(give_input); }
    let (give_look, looks) = sync_channel::<Look>(1);
    let drawing = terminal.is_some().then(|| std::thread::spawn(move || artist(abilities, looks)));
    let mut hands = Hands::new(&session.k);
    let until = wishes.seconds.map(|s| session.k.microseconds() + s * 1_000_000);
    let mut draw_at = Instant::now();
    let end = 'playing: loop {
        let size = terminal::size();
        let place = Place::of(size.0, size.1);
        loop {
            match input.try_recv() {
                Ok(one) => if !hands.input(&mut session.k, one, place, abilities.releases) { break 'playing Ok(()); },
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        while let Ok(message) = midi.try_recv() { hands.midi(&mut session.k, &message); }
        hands.let_go(&mut session.k);
        if hands.done.len() != touches { touches = hands.done.len(); playing.touched(); }
        if let Err(why) = session.step() { break Err(why); }
        let heard = session.k.take_sound();
        if let Some(card) = &mut sound { card.play(heard); }
        if until.is_some_and(|u| session.k.microseconds() >= u) { break Ok(()); }
        if Instant::now() >= draw_at && drawing.is_some() {
            draw_at = Instant::now() + FRAME;
            let _ = give_look.try_send(look(session, &hands, &ports, abilities.releases));
        }
    };
    drop(give_look);
    if let Some(drawing) = drawing { let _ = drawing.join(); }
    drop(terminal);
    end.map(|_| hands)
}

fn look(session: &mut Session, hands: &Hands, ports: &str, releases: bool) -> Look {
    let pace = &session.pace;
    let slow = pace.speed > 0.0 && pace.speed < SLOW;
    let link = if session.tie.is_none() { String::new() } else if session.linked() { " · MC-420 linked".into() } else { format!(" · MC-420: {}", session.trouble()) };
    let status = format!("{}{:.0} % of real speed, {:.0} ms lost in {} slips · {ports}{link}{}", if slow { "TOO SLOW, sound breaks: " } else { "" }, pace.speed * 100.0, pace.time_lost_ms, pace.slips, if releases { "" } else { " · this terminal hides key releases: notes are short" });
    Look {
        status, slow,
        screen: screen_rgb(&session.k),
        pads: session.k.pads(),
        lamps: session.k.m.soc.periph.smk.led_peek().to_vec(),
        down: hands.down.keys().copied().collect(),
        latched: hands.latched.clone(),
        sliders: hands.sliders,
        turned: hands.turned,
        chosen: hands.chosen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_can_be_reached_with_the_mouse() {
        let place = Place::of(160, 50);
        for part in parts() { let (x, y, _, h) = place.rectangle(part); assert_eq!(place.at(x, if matches!(part, Part::Key(_)) { y + h - 1 } else { y }), Some(part)); }
    }

    #[test]
    fn no_computer_key_has_two_meanings() {
        let mut all: Vec<&str> = BUTTON_KEYS.iter().chain(&PAD_KEYS).chain(&NOTE_KEYS).copied().collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
