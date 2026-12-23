use crate::keyboard::Keyboard;
use crate::pace::Pace;
use crate::tie::{Tie, Way};

const SLICE_US: u64 = 1000;

pub struct Session { pub k: Keyboard, pub pace: Pace, pub tie: Option<Tie> }

impl Session {
    pub fn new(k: Keyboard, way: Option<Way>) -> Session {
        let pace = Pace::from(k.microseconds());
        Session { k, pace, tie: way.map(Tie::new) }
    }

    pub fn linked(&self) -> bool { self.tie.as_ref().is_some_and(Tie::linked) }
    pub fn trouble(&self) -> &str { self.tie.as_ref().map_or("", |t| &t.trouble) }

    pub fn step(&mut self) -> Result<(), String> {
        self.pace.hold_back(self.k.microseconds());
        self.k.run_until(self.k.microseconds() + SLICE_US)?;
        let heard = std::mem::take(&mut self.k.radio_heard);
        if let Some(tie) = &mut self.tie { tie.exchange(&mut self.k.m.soc, heard.iter().map(|h| &h.bytes[..])); }
        self.pace.measure(self.k.microseconds());
        Ok(())
    }
}
