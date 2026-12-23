use crate::bridge::{Mc420, News};
use crate::midi::{Traffic, LINK};
use fm1_soc::central::Stage;
use fm1_soc::Soc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const CALL_AGAIN: Duration = Duration::from_secs(2);
const STATES: u8 = 0x1C;
const PLACE_OF_A_LOOP: u8 = 0x11;
pub const LOOPS: usize = 20;

#[derive(Clone, Debug)]
pub struct Way { pub address: String, pub token: String, pub interval: u16, pub mtu: u16 }

pub struct Tie {
    way: Way,
    link: Option<Mc420>,
    call_at: Instant,
    calling: Option<Receiver<Result<Mc420, String>>>,
    pub up: Traffic,
    pub down: Traffic,
    pub links: u64,
    pub loops: Option<[u8; LOOPS]>,
    pub places_told: Vec<usize>,
    pub trouble: String,
}

pub fn loop_states(message: &[u8]) -> Option<[u8; LOOPS]> {
    let body = message.strip_prefix(&LINK)?.strip_prefix(&[STATES])?.get(..LOOPS / 2)?;
    Some(std::array::from_fn(|n| body[n / 2] >> (n % 2 * 3) & 7))
}

impl Tie {
    pub fn new(way: Way) -> Tie {
        Tie { way, link: None, call_at: Instant::now(), calling: None, up: Traffic::default(), down: Traffic::default(), links: 0, loops: None, places_told: vec![], trouble: String::new() }
    }

    pub fn linked(&self) -> bool { self.link.is_some() }
    pub fn counts(&self) -> (u64, u64) { self.link.as_ref().map_or((0, 0), |l| (l.sent, l.received)) }

    pub fn leave(&mut self, soc: &mut Soc) {
        self.link = None;
        self.calling = None;
        self.loops = None;
        soc.radio.central.vanish();
    }

    fn call(&mut self, name: &str) {
        let Some(answer) = &self.calling else {
            if Instant::now() < self.call_at { return; }
            let (give, take) = channel();
            let (way, name) = (self.way.clone(), name.to_string());
            std::thread::spawn(move || give.send(Mc420::call(&way.address, &way.token, way.interval, way.mtu, &name)));
            self.calling = Some(take);
            return;
        };
        match answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(link)) => {
                self.link = Some(link);
                self.links += 1;
                self.trouble.clear();
            }
            Ok(Err(why)) => {
                self.trouble = why;
                self.call_at = Instant::now() + CALL_AGAIN;
            }
            Err(TryRecvError::Disconnected) => self.call_at = Instant::now() + CALL_AGAIN,
        }
        self.calling = None;
    }

    pub fn exchange<'a>(&mut self, soc: &mut Soc, from_keyboard: impl IntoIterator<Item = &'a [u8]>) {
        if !soc.radio.on { return; }
        let central = &mut soc.radio.central;
        if central.stage != Stage::Ready {
            if self.link.take().is_some() {
                self.trouble = "the keyboard left the air".into();
                self.loops = None;
            } else if central.name.is_empty() && central.keyboard_address.is_none() {
                self.trouble = "the keyboard does not advertise yet".into();
            }
            central.connect(self.way.interval, self.way.mtu);
            return;
        }
        if self.link.is_none() {
            let name = central.name.clone();
            self.call(&name);
        }
        let Some(link) = &mut self.link else { return };
        let mut lost = false;
        for packet in from_keyboard {
            self.up.count(packet);
            lost |= link.send(packet).is_err();
        }
        loop {
            match link.news() {
                News::Packet(packet) => {
                    let messages = self.down.count(&packet);
                    if let Some(states) = messages.iter().rev().find_map(|m| loop_states(m)) { self.loops = Some(states); }
                    self.places_told.extend(messages.iter().filter_map(|m| m.strip_prefix(&LINK)?.strip_prefix(&[PLACE_OF_A_LOOP])?.first().map(|n| *n as usize)).filter(|n| *n < LOOPS));
                    central.to_keyboard.push_back(packet);
                }
                News::Nothing => break,
                News::Closed => {
                    lost = true;
                    break;
                }
            }
        }
        if lost {
            self.leave(soc);
            self.trouble = "the MC-420 ended the link".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_loops_share_a_byte() {
        let message = [&LINK[..], &[STATES, 1 | 3 << 3, 4, 0, 0, 0, 0, 0, 0, 0, 2 << 3, 0xF7]].concat();
        let states = loop_states(&message).unwrap();
        assert_eq!((states[0], states[1], states[2], states[19]), (1, 3, 4, 2));
        assert_eq!(loop_states(&message[..9]), None);
    }
}
