use crate::bridge::{Mc420, News};
use crate::keyboard::Keyboard;
use fm1_soc::central::Stage;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const SLICE_US: u64 = 1000;
const FORGIVEN_LAG: Duration = Duration::from_millis(60);
const CALL_AGAIN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct Way { pub address: String, pub token: String, pub interval: u16, pub mtu: u16 }

#[derive(Clone, Debug, Default)]
pub struct Pace { pub speed: f64, pub lag_ms: f64, pub time_lost_ms: f64, pub slips: u64 }

pub struct Session {
    pub k: Keyboard,
    pub pace: Pace,
    pub trouble: String,
    pub up: crate::midi::Traffic,
    pub down: crate::midi::Traffic,
    pub links: u64,
    way: Option<Way>,
    link: Option<Mc420>,
    call_at: Instant,
    calling: Option<Receiver<Result<Mc420, String>>>,
    real_zero: Instant,
    emulated_zero: u64,
    window: (Instant, u64, Duration),
}

impl Session {
    pub fn new(k: Keyboard, way: Option<Way>) -> Session {
        let now = Instant::now();
        let at = k.microseconds();
        Session { k, pace: Pace::default(), trouble: String::new(), up: Default::default(), down: Default::default(), links: 0, way, link: None, call_at: now, calling: None, real_zero: now, emulated_zero: at, window: (now, at, Duration::ZERO) }
    }

    pub fn linked(&self) -> bool { self.link.is_some() }
    pub fn counts(&self) -> (u64, u64) { self.link.as_ref().map_or((0, 0), |l| (l.sent, l.received)) }

    pub fn step(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let real_us = self.real_zero.elapsed().as_micros() as u64;
        let ran_us = self.k.microseconds() - self.emulated_zero;
        if ran_us >= real_us + SLICE_US {
            std::thread::sleep(Duration::from_micros(ran_us - real_us - SLICE_US / 2));
        }
        self.k.run_until(self.k.microseconds() + SLICE_US)?;
        self.exchange();
        self.window.2 += started.elapsed();
        let lag = self.real_zero.elapsed().saturating_sub(Duration::from_micros(self.k.microseconds() - self.emulated_zero));
        self.pace.lag_ms = lag.as_secs_f64() * 1000.0;
        if lag > FORGIVEN_LAG {
            self.pace.time_lost_ms += self.pace.lag_ms;
            self.pace.slips += 1;
            self.real_zero = Instant::now();
            self.emulated_zero = self.k.microseconds();
        }
        let since = self.window.0.elapsed();
        if since > Duration::from_secs(1) {
            self.pace.speed = (self.k.microseconds() - self.window.1) as f64 / since.as_micros() as f64;
            self.window = (Instant::now(), self.k.microseconds(), Duration::ZERO);
        }
        Ok(())
    }

    fn exchange(&mut self) {
        let heard = std::mem::take(&mut self.k.radio_heard);
        let central = &mut self.k.m.soc.radio.central;
        let Some(way) = &self.way else { return };
        if !self.k.m.soc.radio.on { return; }
        if self.link.is_none() {
            if self.calling.is_none() && Instant::now() < self.call_at { return; }
            if central.name.is_empty() && central.keyboard_address.is_none() {
                self.trouble = "the keyboard does not advertise yet".into();
                central.connect(way.interval, way.mtu);
                return;
            }
        }
        if central.stage != Stage::Ready {
            if self.link.take().is_some() { self.trouble = "the keyboard left the air".into(); }
            central.connect(way.interval, way.mtu);
            return;
        }
        if self.link.is_none() {
            let Some(answer) = &self.calling else {
                let (give, take) = channel();
                let (way, name) = (way.clone(), central.name.clone());
                std::thread::spawn(move || give.send(Mc420::call(&way.address, &way.token, way.interval, way.mtu, &name)));
                self.calling = Some(take);
                return;
            };
            match answer.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Ok(link)) => { self.link = Some(link); self.links += 1; self.trouble.clear(); }
                Ok(Err(why)) => { self.trouble = why; self.call_at = Instant::now() + CALL_AGAIN; }
                Err(TryRecvError::Disconnected) => self.call_at = Instant::now() + CALL_AGAIN,
            }
            self.calling = None;
            if self.link.is_none() { return; }
        }
        let link = self.link.as_mut().unwrap();
        for h in &heard { self.up.count(&h.bytes); }
        let mut lost = heard.iter().any(|h| link.send(&h.bytes).is_err());
        loop {
            match link.news() {
                News::Packet(packet) => { self.down.count(&packet); central.to_keyboard.push_back(packet) }
                News::Nothing => break,
                News::Closed => { lost = true; break; }
            }
        }
        if lost {
            self.trouble = "the MC-420 ended the link".into();
            self.link = None;
            central.vanish();
        }
    }
}
