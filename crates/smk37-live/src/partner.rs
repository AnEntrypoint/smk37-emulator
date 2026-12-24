use crate::keyboard::Keyboard;
use crate::midi::LINK;

pub enum Refusal { Wrong(String), NotHere(String) }

impl From<String> for Refusal { fn from(why: String) -> Refusal { Refusal::Wrong(why) } }
impl From<&str> for Refusal { fn from(why: &str) -> Refusal { Refusal::Wrong(why.into()) } }

pub trait Partner {
    fn join(&mut self);
    fn hear(&mut self, k: &mut Keyboard, frame: &[u8]);
    fn note(&mut self, _: &mut Keyboard, _: &[u8]) {}
    fn step(&mut self, k: &mut Keyboard, at: u64) -> Vec<Vec<u8>>;
    fn line(&mut self, k: &mut Keyboard, at: u64, words: &[String]) -> Result<u64, Refusal>;
    fn keyboard_restarts(&mut self);
    fn top(&self) -> u64;
    fn by_radio(&self) -> bool { false }
    fn in_real_time(&self) -> bool { false }
    fn can_be_copied(&self) -> bool { false }
}

#[derive(Default)]
pub struct StandIn { on: bool, frames: u8, to_ko: bool, beats: Option<f32>, since: u64, told: u64, asked: bool, top: u64, states: [u8; 20], closing: Option<usize>, live_shapes: bool }

fn seven(v: u32) -> [u8; 2] { [(v & 127) as u8, (v >> 7 & 127) as u8] }
const TAPS_THE_LIVE_SHAPES: [u8; 2] = [0x9F, 124];
fn number(w: &str) -> f32 { w.parse().unwrap_or(f32::NAN) }

impl StandIn {
    fn link(&mut self, k: &mut Keyboard, kind: u8, body: &[u8]) {
        k.send(&[&LINK[..], &[kind], body, &[0xF7]].concat());
        self.frames = (self.frames + (kind != 1) as u8) & 127;
    }
    fn tell_states(&mut self, k: &mut Keyboard) {
        let body: Vec<u8> = self.states.chunks(2).map(|two| two[0] | two[1] << 3).collect();
        self.link(k, 0x1C, &body);
    }
    fn loop_is(&mut self, k: &mut Keyboard, at: usize, state: u8) {
        self.states[at] = state;
        self.tell_states(k);
        if state == 0 { return; }
        let length = seven(if state > 2 { 256 } else { 0 });
        self.link(k, 0x11, &[at as u8, state, 100, length[0], length[1], 0, 0]);
    }
    fn tell_modes(&mut self, k: &mut Keyboard) { self.link(k, 0x21, &[self.live_shapes as u8, 0]); }
    fn tell_time(&mut self, k: &mut Keyboard) {
        let bpm = seven((self.beats.unwrap_or(120.0) * 10.0) as u32);
        let flags = 1 | (self.beats.is_some() as u8) << 3 | (self.to_ko as u8) << 4;
        self.link(k, 0x10, &[flags, bpm[0], bpm[1], 16, 0, 0, 0]);
    }
}

impl Partner for StandIn {
    fn can_be_copied(&self) -> bool { true }
    fn join(&mut self) { self.on = true; self.frames = 0; }
    fn keyboard_restarts(&mut self) { self.frames = 0; self.asked = false; }
    fn top(&self) -> u64 { self.top }
    fn hear(&mut self, k: &mut Keyboard, frame: &[u8]) {
        if !self.on || frame.len() < 11 || frame[5] != 0x41 { return; }
        self.asked = frame[9] & 8 != 0;
        let ours = frame[7] == 21 && frame[8] == 1;
        if !ours { self.frames = 0; }
        let count = self.frames;
        self.link(k, 1, &[0, 21, 1, count, 0]);
        if !ours { self.tell_states(k); self.tell_time(k); self.tell_modes(k); }
    }
    fn note(&mut self, k: &mut Keyboard, message: &[u8]) {
        if self.on && message.starts_with(&TAPS_THE_LIVE_SHAPES) && message.last() != Some(&0) { self.live_shapes = !self.live_shapes; self.tell_modes(k); }
    }
    fn step(&mut self, k: &mut Keyboard, at: u64) -> Vec<Vec<u8>> {
        if at >= self.top { if let Some(pad) = self.closing.take() { self.loop_is(k, pad, 3); } }
        let Some(bpm) = self.beats.filter(|_| self.on && self.asked && at >= self.told + 503) else { return vec![] };
        self.told = at;
        let beat = ((at - self.since) as f64 * bpm as f64 / 60000.0 * 1024.0) as u32 & 0x1FFFF;
        let three = |v: u32| [(v & 127) as u8, (v >> 7 & 127) as u8, (v >> 14 & 127) as u8];
        self.link(k, 0x17, &[three((bpm * 1000.0) as u32), three(beat)].concat());
        vec![]
    }
    fn line(&mut self, k: &mut Keyboard, at: u64, w: &[String]) -> Result<u64, Refusal> {
        match w[1].as_str() {
            "on" => { self.join(); Ok(1500) }
            "off" => { self.on = false; Ok(0) }
            "clocks-the-ko" => { self.to_ko = true; self.tell_time(k); Ok(50) }
            "beats" => { self.beats = Some(number(&w[2])); self.since = at; self.tell_time(k); Ok(0) }
            "loop" => {
                let pad = number(&w[2]) as usize - 1;
                if w[3] == "closes" {
                    let ms = number(&w[5]);
                    let away = seven((ms * self.beats.unwrap_or(120.0) / 60000.0 * 64.0).round() as u32);
                    self.loop_is(k, pad, 2);
                    self.link(k, 0x1F, &[1, pad as u8, away[0], away[1]]);
                    self.top = at + ms as u64;
                    self.closing = Some(pad);
                    return Ok(ms as u64 + 100);
                }
                self.loop_is(k, pad, match w[3].as_str() { "records" => 1, "plays" => 3, "mutes" => 4, _ => 0 });
                Ok(100)
            }
            "sends" => {
                let body: Vec<u8> = w[3..].iter().flat_map(|x| if x.starts_with('"') { x.trim_matches('"').bytes().collect() } else { vec![number(x) as u8] }).collect();
                self.link(k, u8::from_str_radix(&w[2], 16).map_err(|e| e.to_string())?, &body);
                Ok(100)
            }
            "says" => {
                let gone = number(&w[3]) as usize;
                let mut body = [0u8; 12];
                body[4 + gone / 7] |= 1 << (gone % 7);
                self.link(k, 0x1B, &body);
                Ok(100)
            }
            _ => Err("this partner does not know the line".into()),
        }
    }
}
